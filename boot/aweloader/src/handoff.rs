#![no_std]

//! Fail-closed secure-handoff contract for the AWEOS boot path.
//!
//! This module defines the only accepted shape of a verified kernel image
//! and the code that turns raw loader-loaded bytes into a validated kernel
//! payload. The contract is verify-before-handoff: no code path exists that
//! hands an unverified payload to the kernel.
//!
//! Image layout (little-endian, fixed offsets):
//!
//! - bytes [0, MANIFEST_WIRE_SIZE): the signed image manifest;
//! - bytes [MANIFEST_WIRE_SIZE, MANIFEST_WIRE_SIZE + SIGNATURE_BLOCK_SIZE):
//!   the detached signature block;
//! - bytes [image_offset, image_offset + image_size): the kernel payload,
//!   whose SHA-256 digest and Ed25519-authenticated manifest are verified
//!   against the immutable boot trust store before handoff.
//!
//! The x86_64 UEFI entry now calls this verifier and, on success, passes
//! the resulting VerifiedImage to the ELF64 load planner. The production
//! trust root remains empty and the current OVMF image has no KERNEL.EWI, so
//! the positive path is not yet exercised in firmware. Nothing here claims
//! end-to-end Secure Boot.

use crate::LoaderState;
use crate::security::{Manifest, SIGNATURE_BLOCK_SIZE, SignatureBlock, parse_signature_block};
use crate::trust::{BootTrustStore, VerificationFailure};
use awe_boot_protocol::{Architecture, BootInfo};

/// Wire size of the manifest header. Must match the in-memory Manifest
/// struct size.
pub const MANIFEST_WIRE_SIZE: usize = 88;

/// Smallest accepted signed image: manifest plus signature block.
pub const MIN_SIGNED_IMAGE_SIZE: usize = MANIFEST_WIRE_SIZE + SIGNATURE_BLOCK_SIZE;

/// Serial marker the UEFI stage must print only after a verified handoff
/// has been prepared. Absence of the marker is the fail-closed signal.
pub const HANDOFF_VERIFIED_MARKER: &[u8] = b"AWEOS:HANDOFF:VERIFIED";

/// Fail-closed handoff errors. Every variant aborts the boot path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandoffFailure {
    /// The image is shorter than the fixed manifest + signature layout.
    LayoutTooShort,
    /// The requested architecture is not accepted by the boot protocol.
    UnsupportedArchitecture,
    /// The manifest magic or header size is wrong for this wire layout.
    ManifestHeaderInvalid,
    /// The signature block does not parse at its fixed offset.
    SignatureBlockInvalid,
    /// Trust or cryptographic verification rejected the image.
    Verification(VerificationFailure),
    /// The verified payload does not describe a usable BootInfo range.
    PayloadRangeInvalid,
    /// The destination loader targets a different architecture.
    LoaderArchitectureMismatch,
    /// The supplied entry point does not match the signed manifest.
    EntryPointMismatch,
    /// The supplied load address is not the address of the verified image slice.
    ImageAddressMismatch,
}

/// A kernel payload that has passed manifest, digest and trust-store
/// verification. It carries no capability beyond what was verified.
#[derive(PartialEq, Eq)]
pub struct VerifiedImage<'image> {
    // Keep the exact verified bytes immutably borrowed for the lifetime of
    // this descriptor. Safe Rust callers cannot mutate or replace the source
    // buffer while a VerifiedImage remains live.
    image: &'image [u8],
    image_offset: u64,
    image_size: u64,
    kernel_entry: u64,
    architecture: Architecture,
}

impl core::fmt::Debug for VerifiedImage<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("VerifiedImage")
            .field("image_offset", &self.image_offset)
            .field("image_size", &self.image_size)
            .field("kernel_entry", &self.kernel_entry)
            .field("architecture", &(self.architecture as u32))
            .finish()
    }
}

impl<'image> VerifiedImage<'image> {
    /// Offset of the verified payload within the loaded image bytes.
    pub const fn image_offset(&self) -> u64 {
        self.image_offset
    }

    /// Length of the verified payload in bytes.
    pub const fn image_size(&self) -> u64 {
        self.image_size
    }

    /// Kernel entry point declared by the verified manifest.
    pub const fn kernel_entry(&self) -> u64 {
        self.kernel_entry
    }

    /// Architecture the image was verified for.
    pub const fn architecture(&self) -> Architecture {
        self.architecture
    }

    /// Borrow the exact payload bytes covered by the verified digest.
    ///
    /// The returned slice has the same lifetime as the descriptor's source
    /// image. Keeping this descriptor alive therefore keeps the verified
    /// source bytes immutably borrowed until the caller completes handoff.
    pub fn verified_payload(&self) -> Option<&'image [u8]> {
        let start = usize::try_from(self.image_offset).ok()?;
        let size = usize::try_from(self.image_size).ok()?;
        let end = start.checked_add(size)?;
        self.image.get(start..end)
    }
}

/// A one-shot, verified handoff token.
///
/// The token retains both the immutable image bytes and a borrow of the
/// populated loader state. Safe Rust cannot mutate the source image or
/// rewrite the BootInfo while this token is alive. The intended transfer
/// path consumes the token with VerifiedHandoff::transfer.
pub struct VerifiedHandoff<'image, 'loader> {
    image: &'image [u8],
    image_offset: u64,
    image_size: u64,
    kernel_entry: u64,
    loader: &'loader LoaderState,
}

impl<'image, 'loader> VerifiedHandoff<'image, 'loader> {
    /// Borrow the payload bytes whose digest and signature were verified.
    pub fn verified_payload(&self) -> Option<&'image [u8]> {
        let start = usize::try_from(self.image_offset).ok()?;
        let size = usize::try_from(self.image_size).ok()?;
        let end = start.checked_add(size)?;
        self.image.get(start..end)
    }

    /// Entry point authenticated by the signed manifest.
    pub const fn kernel_entry(&self) -> u64 {
        self.kernel_entry
    }

    /// Borrow the exact BootInfo that will be passed to the kernel.
    pub fn boot_info(&self) -> &BootInfo {
        &self.loader.info
    }

    /// Transfer control while the verified image and BootInfo borrows remain
    /// live. This method consumes the token and cannot return on success.
    ///
    /// # Safety
    /// The supplied function pointer must be executable and mapped at the
    /// exact entry address authenticated by the manifest. Loader memory
    /// (including BootInfo and the image buffer) must remain mapped and
    /// readable after the transfer.
    pub unsafe fn transfer(
        self,
        kernel_entry: extern "C" fn(*const BootInfo) -> !,
    ) -> Result<(), HandoffFailure> {
        if kernel_entry as usize as u64 != self.kernel_entry {
            return Err(HandoffFailure::EntryPointMismatch);
        }
        unsafe { crate::handoff(kernel_entry, &self.loader.info) }
    }
}

/// Immutable boot-time trust configuration. Keys and revocations come from
/// loader configuration only, never from the image being verified.
pub struct TrustConfig<'a> {
    pub key_ids: &'a [u32],
    pub public_keys: &'a [[u8; 32]],
    pub revoked_key_ids: &'a [u32],
}

/// The trust configuration could not be turned into a trust store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrustConfigInvalid;

impl TrustConfig<'_> {
    /// Whether every key has an ID and matching key material.
    pub const fn is_well_formed(&self) -> bool {
        self.key_ids.len() == self.public_keys.len()
    }

    /// Build the boot trust store from this immutable configuration.
    /// Fails closed on malformed configuration and on any enrollment or
    /// revocation rejection, so an oversized or inconsistent config can
    /// never silently trust fewer keys than configured.
    pub fn build_store(&self) -> Result<BootTrustStore, TrustConfigInvalid> {
        if !self.is_well_formed() {
            return Err(TrustConfigInvalid);
        }
        let mut store = BootTrustStore::new();
        for (index, &key_id) in self.key_ids.iter().enumerate() {
            let enrolled = crate::security::TrustedKey {
                key_id,
                public_key: self.public_keys[index],
            };
            store.enroll(enrolled).map_err(|_| TrustConfigInvalid)?;
        }
        for &key_id in self.revoked_key_ids {
            store.revoke(key_id).map_err(|_| TrustConfigInvalid)?;
        }
        Ok(store)
    }
}

/// Parse the manifest from the fixed wire offset.
fn parse_manifest_at_offset(image: &[u8]) -> Option<Manifest> {
    let bytes = image.get(..MANIFEST_WIRE_SIZE)?;
    let read_u16 = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let read_u32 =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let read_u64 = |at: usize| {
        let mut raw = [0u8; 8];
        raw.copy_from_slice(&bytes[at..at + 8]);
        u64::from_le_bytes(raw)
    };

    let mut magic = [0u8; 8];
    magic.copy_from_slice(&bytes[..8]);
    let mut image_digest = [0u8; 32];
    image_digest.copy_from_slice(&bytes[56..88]);

    Some(Manifest {
        magic,
        version: read_u16(8),
        header_size: read_u16(10),
        boot_protocol: read_u32(12),
        architecture: read_u32(16),
        flags: read_u32(20),
        image_offset: read_u64(24),
        image_size: read_u64(32),
        kernel_entry: read_u64(40),
        min_boot_version: read_u32(48),
        reserved: read_u32(52),
        image_digest,
    })
}

/// Parse the signature block from its fixed wire offset.
fn parse_signature_at_offset(image: &[u8]) -> Option<SignatureBlock> {
    let start = MANIFEST_WIRE_SIZE;
    let end = start.checked_add(SIGNATURE_BLOCK_SIZE)?;
    parse_signature_block(image.get(start..end)?)
}

/// Verify a complete loaded image and, only on success, produce the
/// verified kernel payload descriptor.
///
/// All rejection paths are typed and none returns a partially verified
/// payload. The verification order is policy first (trust store), then
/// structure, so revoked or untrusted keys never reach cryptographic work.
pub fn secure_handoff<'image>(
    image: &'image [u8],
    architecture: Architecture,
    store: &BootTrustStore,
) -> Result<VerifiedImage<'image>, HandoffFailure> {
    if !architecture.is_supported() {
        return Err(HandoffFailure::UnsupportedArchitecture);
    }
    if image.len() < MIN_SIGNED_IMAGE_SIZE {
        return Err(HandoffFailure::LayoutTooShort);
    }
    let manifest = parse_manifest_at_offset(image).ok_or(HandoffFailure::ManifestHeaderInvalid)?;
    if manifest.header_size as usize != MANIFEST_WIRE_SIZE {
        return Err(HandoffFailure::ManifestHeaderInvalid);
    }
    let signature =
        parse_signature_at_offset(image).ok_or(HandoffFailure::SignatureBlockInvalid)?;

    // The fixed wire format reserves the manifest and signature block.
    // A signed payload must never alias either metadata region.
    if manifest.image_offset < MIN_SIGNED_IMAGE_SIZE as u64 {
        return Err(HandoffFailure::PayloadRangeInvalid);
    }

    store
        .verify_signed_image(&manifest, image, &signature, architecture)
        .map_err(HandoffFailure::Verification)?;

    manifest
        .image_offset
        .checked_add(manifest.image_size)
        .filter(|&end| end <= image.len() as u64)
        .ok_or(HandoffFailure::PayloadRangeInvalid)?;

    Ok(VerifiedImage {
        image,
        image_offset: manifest.image_offset,
        image_size: manifest.image_size,
        kernel_entry: manifest.kernel_entry,
        architecture,
    })
}

impl<'image> VerifiedImage<'image> {
    /// Populate BootInfo and return a one-shot token that retains the
    /// immutable image borrow until the verified transfer is consumed.
    ///
    /// image_load_address must be the identity-mapped physical address of
    /// this exact image slice. This prevents verifying one buffer and
    /// handing off a different buffer. On every error loader state is unchanged.
    pub fn apply_to<'loader>(
        self,
        loader: &'loader mut LoaderState,
        image_load_address: u64,
    ) -> Result<VerifiedHandoff<'image, 'loader>, HandoffFailure> {
        if !self.architecture.is_supported() {
            return Err(HandoffFailure::UnsupportedArchitecture);
        }
        if loader.info.architecture != self.architecture {
            return Err(HandoffFailure::LoaderArchitectureMismatch);
        }
        if self.image_size == 0 || self.verified_payload().is_none() {
            return Err(HandoffFailure::PayloadRangeInvalid);
        }

        let image_pointer = self.image.as_ptr() as usize as u64;
        if image_load_address != image_pointer {
            return Err(HandoffFailure::ImageAddressMismatch);
        }

        let base = image_pointer
            .checked_add(self.image_offset)
            .ok_or(HandoffFailure::PayloadRangeInvalid)?;
        base.checked_add(self.image_size)
            .ok_or(HandoffFailure::PayloadRangeInvalid)?;

        loader.set_kernel_payload(base, self.image_size);
        Ok(VerifiedHandoff {
            image: self.image,
            image_offset: self.image_offset,
            image_size: self.image_size,
            kernel_entry: self.kernel_entry,
            loader,
        })
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::security::{
        AWEOS_IMAGE_MAGIC, AWEOS_MANIFEST_VERSION, FLAG_SIGNED, SIGNATURE_ALGORITHM_ED25519,
        SIGNATURE_BLOCK_VERSION, TrustedKey, manifest_signing_bytes,
    };
    use ed25519_dalek::{Signer, SigningKey};
    use sha2::{Digest, Sha256};
    use std::vec;
    use std::vec::Vec;

    const PAYLOAD_OFFSET: u64 = 256;
    const PAYLOAD_SIZE: u64 = 64;

    fn signing_key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    fn encode_manifest(manifest: &Manifest) -> [u8; MANIFEST_WIRE_SIZE] {
        let mut bytes = [0u8; MANIFEST_WIRE_SIZE];
        bytes[..8].copy_from_slice(&manifest.magic);
        bytes[8..10].copy_from_slice(&manifest.version.to_le_bytes());
        bytes[10..12].copy_from_slice(&manifest.header_size.to_le_bytes());
        bytes[12..16].copy_from_slice(&manifest.boot_protocol.to_le_bytes());
        bytes[16..20].copy_from_slice(&manifest.architecture.to_le_bytes());
        bytes[20..24].copy_from_slice(&manifest.flags.to_le_bytes());
        bytes[24..32].copy_from_slice(&manifest.image_offset.to_le_bytes());
        bytes[32..40].copy_from_slice(&manifest.image_size.to_le_bytes());
        bytes[40..48].copy_from_slice(&manifest.kernel_entry.to_le_bytes());
        bytes[48..52].copy_from_slice(&manifest.min_boot_version.to_le_bytes());
        bytes[52..56].copy_from_slice(&manifest.reserved.to_le_bytes());
        bytes[56..88].copy_from_slice(&manifest.image_digest);
        bytes
    }

    fn encode_signature_block(signature: &SignatureBlock) -> [u8; SIGNATURE_BLOCK_SIZE] {
        let mut bytes = [0u8; SIGNATURE_BLOCK_SIZE];
        bytes[0..2].copy_from_slice(&signature.version.to_le_bytes());
        bytes[2..4].copy_from_slice(&signature.algorithm.to_le_bytes());
        bytes[4..8].copy_from_slice(&signature.key_id.to_le_bytes());
        bytes[8..].copy_from_slice(&signature.signature);
        bytes
    }

    /// Build the default signed test payload plus its trust store.
    fn signed_image_fixture(seed: u8, key_id: u32) -> (Vec<u8>, BootTrustStore, SigningKey) {
        let payload: Vec<u8> = (0..PAYLOAD_SIZE as usize)
            .map(|index| (index as u8).wrapping_add(3))
            .collect();
        signed_image_with_payload(seed, key_id, &payload, 0xffff_8000_0000_1000)
    }

    /// Sign an arbitrary payload so integration tests can distinguish
    /// signature validity from executable-format validity.
    fn signed_image_with_payload(
        seed: u8,
        key_id: u32,
        payload: &[u8],
        kernel_entry: u64,
    ) -> (Vec<u8>, BootTrustStore, SigningKey) {
        let signing = signing_key(seed);
        let mut image = vec![0u8; PAYLOAD_OFFSET as usize + payload.len()];
        image[PAYLOAD_OFFSET as usize..].copy_from_slice(payload);

        let manifest = Manifest {
            magic: AWEOS_IMAGE_MAGIC,
            version: AWEOS_MANIFEST_VERSION,
            header_size: MANIFEST_WIRE_SIZE as u16,
            boot_protocol: awe_boot_protocol::AWE_BOOT_VERSION,
            architecture: Architecture::X86_64 as u32,
            flags: FLAG_SIGNED,
            image_offset: PAYLOAD_OFFSET,
            image_size: payload.len() as u64,
            kernel_entry,
            min_boot_version: 0,
            reserved: 0,
            image_digest: Sha256::digest(&image[PAYLOAD_OFFSET as usize..]).into(),
        };
        let unsigned_block = SignatureBlock {
            version: SIGNATURE_BLOCK_VERSION,
            algorithm: SIGNATURE_ALGORITHM_ED25519,
            key_id,
            signature: [0; 64],
        };
        let signed_bytes = manifest_signing_bytes(&manifest, &unsigned_block);
        let block = SignatureBlock {
            signature: signing.sign(&signed_bytes).to_bytes(),
            ..unsigned_block
        };

        let mut wire = Vec::new();
        wire.extend_from_slice(&encode_manifest(&manifest));
        wire.extend_from_slice(&encode_signature_block(&block));
        wire.extend_from_slice(&image[MANIFEST_WIRE_SIZE + SIGNATURE_BLOCK_SIZE..]);

        let mut store = BootTrustStore::new();
        store
            .enroll(TrustedKey {
                key_id,
                public_key: *signing.verifying_key().as_bytes(),
            })
            .unwrap();
        (wire, store, signing)
    }

    const ELF_TEST_ENTRY: u64 = 0xffff_ffff_8010_00b0;

    fn elf64_kernel_payload() -> Vec<u8> {
        let mut payload = vec![0u8; 0x2000];
        payload[..4].copy_from_slice(b"\x7fELF");
        payload[4] = 2; // ELFCLASS64
        payload[5] = 1; // little-endian
        payload[6] = 1; // ELF version
        payload[16..18].copy_from_slice(&2u16.to_le_bytes()); // ET_EXEC
        payload[18..20].copy_from_slice(&62u16.to_le_bytes()); // EM_X86_64
        payload[24..32].copy_from_slice(&ELF_TEST_ENTRY.to_le_bytes());
        payload[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
        payload[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
        payload[56..58].copy_from_slice(&1u16.to_le_bytes()); // e_phnum

        let ph = &mut payload[64..120];
        ph[0..4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
        ph[4..8].copy_from_slice(&5u32.to_le_bytes()); // PF_R | PF_X
        ph[8..16].copy_from_slice(&176u64.to_le_bytes());
        ph[16..24].copy_from_slice(&ELF_TEST_ENTRY.to_le_bytes());
        ph[24..32].copy_from_slice(&ELF_TEST_ENTRY.to_le_bytes());
        ph[32..40].copy_from_slice(&0x1000u64.to_le_bytes());
        ph[40..48].copy_from_slice(&0x1000u64.to_le_bytes());
        ph[48..56].copy_from_slice(&0x1000u64.to_le_bytes());
        payload
    }

    #[test]
    fn signed_elf_payload_is_planned_only_after_verification() {
        let payload = elf64_kernel_payload();
        let (image, store, _) = signed_image_with_payload(0x42, 7, &payload, ELF_TEST_ENTRY);
        let verified = secure_handoff(&image, Architecture::X86_64, &store).unwrap();
        let plan = crate::kernel_image::plan_verified_kernel(&verified).unwrap();

        assert_eq!(plan.entry(), ELF_TEST_ENTRY);
        assert_eq!(plan.segments().len(), 1);
        assert_eq!(plan.total_memory(), 0x1000);
        assert!(plan.segments()[0].executable);
        assert!(!plan.segments()[0].writable);
    }

    #[test]
    fn signed_but_malformed_elf_is_rejected_by_the_load_planner() {
        let payload = vec![0xA5; 0x2000];
        let (image, store, _) = signed_image_with_payload(0x42, 7, &payload, ELF_TEST_ENTRY);
        let verified = secure_handoff(&image, Architecture::X86_64, &store).unwrap();

        assert_eq!(
            crate::kernel_image::plan_verified_kernel(&verified),
            Err(crate::kernel_image::VerifiedKernelPlanError::InvalidImage(
                crate::kernel_image::KernelImageError::BadMagic
            ))
        );
    }

    #[test]
    fn signed_manifest_entry_must_match_the_elf_entry() {
        let payload = elf64_kernel_payload();
        let (image, store, _) = signed_image_with_payload(0x42, 7, &payload, ELF_TEST_ENTRY + 1);
        let verified = secure_handoff(&image, Architecture::X86_64, &store).unwrap();

        assert_eq!(
            crate::kernel_image::plan_verified_kernel(&verified),
            Err(crate::kernel_image::VerifiedKernelPlanError::EntryPointMismatch)
        );
    }

    #[test]
    fn a_correctly_signed_image_is_verified_and_applied() {
        let (image, store, _) = signed_image_fixture(0x42, 7);
        let verified = secure_handoff(&image, Architecture::X86_64, &store).unwrap();
        assert_eq!(verified.image_offset(), PAYLOAD_OFFSET);
        assert_eq!(verified.image_size(), PAYLOAD_SIZE);
        assert_eq!(verified.kernel_entry(), 0xffff_8000_0000_1000);

        let mut loader = LoaderState::new(Architecture::X86_64);
        let image_load_address = image.as_ptr() as usize as u64;
        let handoff = verified.apply_to(&mut loader, image_load_address).unwrap();
        assert_eq!(
            handoff.boot_info().kernel_base,
            image_load_address + PAYLOAD_OFFSET
        );
        assert_eq!(handoff.boot_info().kernel_size, PAYLOAD_SIZE);
        assert_eq!(
            handoff.verified_payload(),
            Some(&image[PAYLOAD_OFFSET as usize..])
        );
    }

    #[test]
    fn secure_handoff_rejects_unsupported_architectures_before_verification() {
        let (image, store, _) = signed_image_fixture(0x42, 7);
        for architecture in [Architecture::X86, Architecture::Arm, Architecture::RiscV32] {
            assert_eq!(
                secure_handoff(&image, architecture, &store),
                Err(HandoffFailure::UnsupportedArchitecture)
            );
        }
    }

    #[test]
    fn verified_handoff_rejects_an_entrypoint_not_bound_to_the_signed_manifest() {
        extern "C" fn unexpected_entry(_: *const BootInfo) -> ! {
            loop {
                core::hint::spin_loop();
            }
        }

        let (image, store, _) = signed_image_fixture(0x42, 7);
        let verified = secure_handoff(&image, Architecture::X86_64, &store).unwrap();
        let mut loader = LoaderState::new(Architecture::X86_64);
        let image_load_address = image.as_ptr() as usize as u64;
        let handoff = verified.apply_to(&mut loader, image_load_address).unwrap();
        assert_eq!(handoff.kernel_entry(), 0xffff_8000_0000_1000);
        assert_eq!(
            unsafe { handoff.transfer(unexpected_entry) },
            Err(HandoffFailure::EntryPointMismatch)
        );
    }

    #[test]
    fn verified_image_retains_an_immutable_borrow_of_the_verified_payload() {
        let (image, store, _) = signed_image_fixture(0x42, 7);
        let verified = secure_handoff(&image, Architecture::X86_64, &store).unwrap();
        assert_eq!(
            verified.verified_payload(),
            Some(&image[PAYLOAD_OFFSET as usize..])
        );
    }

    #[test]
    fn tampered_payload_manifest_and_signature_are_rejected() {
        // Payload tampering breaks the digest.
        let (mut image, store, _) = signed_image_fixture(0x42, 7);
        let last = image.len() - 1;
        image[last] ^= 1;
        assert_eq!(
            secure_handoff(&image, Architecture::X86_64, &store),
            Err(HandoffFailure::Verification(
                VerificationFailure::VerificationRejected
            ))
        );

        // Manifest tampering changes the signed bytes, so the signature no
        // longer verifies.
        let (mut image, store, _) = signed_image_fixture(0x42, 7);
        image[40] ^= 1; // kernel_entry byte inside the signed region
        assert_eq!(
            secure_handoff(&image, Architecture::X86_64, &store),
            Err(HandoffFailure::Verification(
                VerificationFailure::VerificationRejected
            ))
        );

        // Signature tampering is rejected by strict Ed25519 verification.
        let (mut image, store, _) = signed_image_fixture(0x42, 7);
        let sig_byte = MANIFEST_WIRE_SIZE + 8;
        image[sig_byte] ^= 1;
        assert_eq!(
            secure_handoff(&image, Architecture::X86_64, &store),
            Err(HandoffFailure::Verification(
                VerificationFailure::VerificationRejected
            ))
        );
    }

    #[test]
    fn untrusted_revoked_and_empty_store_keys_fail_before_crypto() {
        // The store only trusts key 7; key 9 is unknown and must be
        // rejected by policy before any cryptographic work.
        let (image, store, _) = signed_image_fixture(0x42, 7);
        let mut forged = image.clone();
        // key_id lives at bytes 4..8 of the signature block.
        forged[MANIFEST_WIRE_SIZE + 4] = 9;
        assert_eq!(
            secure_handoff(&forged, Architecture::X86_64, &store),
            Err(HandoffFailure::Verification(
                VerificationFailure::UntrustedKeyId
            ))
        );

        // A revoked key is rejected as revoked, not as untrusted.
        let (image, mut store, _) = signed_image_fixture(0x42, 7);
        store.revoke(7).unwrap();
        assert_eq!(
            secure_handoff(&image, Architecture::X86_64, &store),
            Err(HandoffFailure::Verification(
                VerificationFailure::RevokedKeyId
            ))
        );

        // An empty store authenticates nothing.
        let (image, _, _) = signed_image_fixture(0x42, 7);
        let empty = BootTrustStore::new();
        assert_eq!(
            secure_handoff(&image, Architecture::X86_64, &empty),
            Err(HandoffFailure::Verification(
                VerificationFailure::UntrustedKeyId
            ))
        );
    }

    #[test]
    fn short_images_bad_headers_and_bad_signature_layouts_are_rejected() {
        let (image, store, _) = signed_image_fixture(0x42, 7);
        assert_eq!(
            secure_handoff(
                &image[..MIN_SIGNED_IMAGE_SIZE - 1],
                Architecture::X86_64,
                &store
            ),
            Err(HandoffFailure::LayoutTooShort)
        );

        // Wrong manifest magic: a cryptographic rejection through the same
        // typed path as any other verification failure.
        let mut bad = image.clone();
        bad[0] = b'X';
        assert_eq!(
            secure_handoff(&bad, Architecture::X86_64, &store),
            Err(HandoffFailure::Verification(
                VerificationFailure::VerificationRejected
            ))
        );

        // Wrong declared header size for this wire layout.
        let mut bad = image.clone();
        bad[10] = 1;
        assert_eq!(
            secure_handoff(&bad, Architecture::X86_64, &store),
            Err(HandoffFailure::ManifestHeaderInvalid)
        );
    }

    #[test]
    fn payload_ranges_outside_the_image_are_rejected() {
        let (mut image, store, _) = signed_image_fixture(0x42, 7);
        // image_offset lives at manifest bytes 24..32; move it past the
        // end. The tampered manifest is also a cryptographic rejection,
        // because the signed manifest bytes no longer match the signature.
        let offset_bytes = (PAYLOAD_OFFSET + 4096).to_le_bytes();
        image[24..32].copy_from_slice(&offset_bytes);
        assert_eq!(
            secure_handoff(&image, Architecture::X86_64, &store),
            Err(HandoffFailure::Verification(
                VerificationFailure::VerificationRejected
            ))
        );
    }

    #[test]
    fn payload_must_start_after_manifest_and_signature() {
        let signing = signing_key(0x33);
        let manifest = Manifest {
            magic: AWEOS_IMAGE_MAGIC,
            version: AWEOS_MANIFEST_VERSION,
            header_size: MANIFEST_WIRE_SIZE as u16,
            boot_protocol: awe_boot_protocol::AWE_BOOT_VERSION,
            architecture: Architecture::X86_64 as u32,
            flags: FLAG_SIGNED,
            image_offset: 0,
            image_size: 8,
            kernel_entry: 0xffff_8000_0000_1000,
            min_boot_version: 0,
            reserved: 0,
            image_digest: Sha256::digest(AWEOS_IMAGE_MAGIC).into(),
        };
        let unsigned_block = SignatureBlock {
            version: SIGNATURE_BLOCK_VERSION,
            algorithm: SIGNATURE_ALGORITHM_ED25519,
            key_id: 7,
            signature: [0; 64],
        };
        let signature = SignatureBlock {
            signature: signing
                .sign(&manifest_signing_bytes(&manifest, &unsigned_block))
                .to_bytes(),
            ..unsigned_block
        };

        let mut image = Vec::new();
        image.extend_from_slice(&encode_manifest(&manifest));
        image.extend_from_slice(&encode_signature_block(&signature));
        image.extend_from_slice(&[0u8; 8]);

        let mut store = BootTrustStore::new();
        store
            .enroll(TrustedKey {
                key_id: 7,
                public_key: *signing.verifying_key().as_bytes(),
            })
            .unwrap();

        // Prove the fixture is cryptographically valid: only the handoff
        // layout policy must reject its metadata-overlapping payload.
        assert_eq!(
            store.verify_signed_image(&manifest, &image, &signature, Architecture::X86_64),
            Ok(())
        );
        assert_eq!(
            secure_handoff(&image, Architecture::X86_64, &store),
            Err(HandoffFailure::PayloadRangeInvalid)
        );
    }

    #[test]
    fn verified_payload_requires_exact_buffer_address_and_matching_loader() {
        let (image, store, _) = signed_image_fixture(0x42, 7);

        // Verifying one byte buffer must not authorize a different load address.
        let mut wrong_address = LoaderState::new(Architecture::X86_64);
        let verified = secure_handoff(&image, Architecture::X86_64, &store).unwrap();
        assert!(matches!(
            verified.apply_to(&mut wrong_address, 0x0010_0000),
            Err(HandoffFailure::ImageAddressMismatch)
        ));
        assert_eq!(wrong_address.info.kernel_base, 0);
        assert_eq!(wrong_address.info.kernel_size, 0);

        // A verified image cannot be applied to a loader for another target.
        let mut wrong_architecture = LoaderState::new(Architecture::Aarch64);
        let verified = secure_handoff(&image, Architecture::X86_64, &store).unwrap();
        let image_load_address = image.as_ptr() as usize as u64;
        assert!(matches!(
            verified.apply_to(&mut wrong_architecture, image_load_address),
            Err(HandoffFailure::LoaderArchitectureMismatch)
        ));
        assert_eq!(wrong_architecture.info.kernel_base, 0);
        assert_eq!(wrong_architecture.info.kernel_size, 0);
    }

    #[test]
    fn trust_configs_build_fail_closed() {
        let signing = signing_key(0x11);
        let well_formed = TrustConfig {
            key_ids: &[7],
            public_keys: &[*signing.verifying_key().as_bytes()],
            revoked_key_ids: &[],
        };
        assert!(well_formed.is_well_formed());
        assert!(well_formed.build_store().is_ok());

        let mismatched = TrustConfig {
            key_ids: &[7],
            public_keys: &[],
            revoked_key_ids: &[],
        };
        assert!(!mismatched.is_well_formed());
        assert_eq!(mismatched.build_store().err(), Some(TrustConfigInvalid));

        let revoked_unknown = TrustConfig {
            key_ids: &[7],
            public_keys: &[*signing.verifying_key().as_bytes()],
            revoked_key_ids: &[9],
        };
        assert_eq!(
            revoked_unknown.build_store().err(),
            Some(TrustConfigInvalid)
        );
    }

    #[test]
    fn trust_config_end_to_end_accepts_and_revokes() {
        let signing = signing_key(0x42);
        let config = TrustConfig {
            key_ids: &[7],
            public_keys: &[*signing.verifying_key().as_bytes()],
            revoked_key_ids: &[],
        };
        let store = config.build_store().unwrap();
        let (image, _, _) = signed_image_fixture(0x42, 7);
        assert!(secure_handoff(&image, Architecture::X86_64, &store).is_ok());

        let revoked_config = TrustConfig {
            key_ids: &[7],
            public_keys: &[*signing.verifying_key().as_bytes()],
            revoked_key_ids: &[7],
        };
        let revoked_store = revoked_config.build_store().unwrap();
        assert_eq!(
            secure_handoff(&image, Architecture::X86_64, &revoked_store),
            Err(HandoffFailure::Verification(
                VerificationFailure::RevokedKeyId
            ))
        );
    }
}
