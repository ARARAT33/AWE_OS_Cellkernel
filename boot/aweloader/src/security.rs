#![no_std]

use awe_boot_protocol::{AWE_BOOT_VERSION, Architecture, BootInfo};
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }

    let mut difference = 0u8;
    for (&left_byte, &right_byte) in left.iter().zip(right.iter()) {
        difference |= left_byte ^ right_byte;
    }
    difference == 0
}

pub const AWEOS_IMAGE_MAGIC: [u8; 8] = *b"AWEOS001";
pub const AWEOS_MANIFEST_VERSION: u16 = 1;
pub const FLAG_SIGNED: u32 = 1 << 0;
pub const FLAG_RELEASE: u32 = 1 << 1;

pub const SIGNATURE_BLOCK_VERSION: u16 = 1;
pub const SIGNATURE_ALGORITHM_ED25519: u16 = 1;
pub const SIGNATURE_BLOCK_SIZE: usize = 72;

const SIGNED_MANIFEST_DOMAIN: &[u8; 24] = b"AWEOS:IMAGE:MANIFEST:V1\0";
const SIGNED_MANIFEST_PAYLOAD_LEN: usize = 120;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Manifest {
    pub magic: [u8; 8],
    pub version: u16,
    pub header_size: u16,
    pub boot_protocol: u32,
    pub architecture: u32,
    pub flags: u32,
    pub image_offset: u64,
    pub image_size: u64,
    pub kernel_entry: u64,
    pub min_boot_version: u32,
    pub reserved: u32,
    pub image_digest: [u8; 32],
}

/// Detached signature metadata. The 64-byte signature is not included in the
/// signed payload; version, algorithm and key ID are included.
#[derive(Clone, Copy)]
pub struct SignatureBlock {
    pub version: u16,
    pub algorithm: u16,
    pub key_id: u32,
    pub signature: [u8; 64],
}

/// A public key pinned by trusted loader configuration, never by the image.
#[derive(Clone, Copy)]
pub struct TrustedKey {
    pub key_id: u32,
    pub public_key: [u8; 32],
}

/// Parse the fixed 72-byte, little-endian signature-block wire representation.
/// Unsupported versions/algorithms are parsed but rejected by verification.
pub fn parse_signature_block(bytes: &[u8]) -> Option<SignatureBlock> {
    if bytes.len() < SIGNATURE_BLOCK_SIZE {
        return None;
    }

    let version = u16::from_le_bytes([bytes[0], bytes[1]]);
    let algorithm = u16::from_le_bytes([bytes[2], bytes[3]]);
    let key_id = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let mut signature = [0u8; 64];
    signature.copy_from_slice(&bytes[8..SIGNATURE_BLOCK_SIZE]);

    Some(SignatureBlock {
        version,
        algorithm,
        key_id,
        signature,
    })
}

/// Return the canonical bytes that an image signer must sign.
///
/// Fields are encoded explicitly in little-endian order. This avoids signing
/// Rust struct padding or relying on a compiler-specific in-memory layout.
pub fn manifest_signing_bytes(
    manifest: &Manifest,
    signature: &SignatureBlock,
) -> [u8; SIGNED_MANIFEST_PAYLOAD_LEN] {
    let mut bytes = [0u8; SIGNED_MANIFEST_PAYLOAD_LEN];
    bytes[..SIGNED_MANIFEST_DOMAIN.len()].copy_from_slice(SIGNED_MANIFEST_DOMAIN);

    let mut cursor = SIGNED_MANIFEST_DOMAIN.len();

    bytes[cursor..cursor + 8].copy_from_slice(&manifest.magic);
    cursor += 8;
    bytes[cursor..cursor + 2].copy_from_slice(&manifest.version.to_le_bytes());
    cursor += 2;
    bytes[cursor..cursor + 2].copy_from_slice(&manifest.header_size.to_le_bytes());
    cursor += 2;
    bytes[cursor..cursor + 4].copy_from_slice(&manifest.boot_protocol.to_le_bytes());
    cursor += 4;
    bytes[cursor..cursor + 4].copy_from_slice(&manifest.architecture.to_le_bytes());
    cursor += 4;
    bytes[cursor..cursor + 4].copy_from_slice(&manifest.flags.to_le_bytes());
    cursor += 4;
    bytes[cursor..cursor + 8].copy_from_slice(&manifest.image_offset.to_le_bytes());
    cursor += 8;
    bytes[cursor..cursor + 8].copy_from_slice(&manifest.image_size.to_le_bytes());
    cursor += 8;
    bytes[cursor..cursor + 8].copy_from_slice(&manifest.kernel_entry.to_le_bytes());
    cursor += 8;
    bytes[cursor..cursor + 4].copy_from_slice(&manifest.min_boot_version.to_le_bytes());
    cursor += 4;
    bytes[cursor..cursor + 4].copy_from_slice(&manifest.reserved.to_le_bytes());
    cursor += 4;
    bytes[cursor..cursor + 32].copy_from_slice(&manifest.image_digest);
    cursor += 32;

    bytes[cursor..cursor + 2].copy_from_slice(&signature.version.to_le_bytes());
    cursor += 2;
    bytes[cursor..cursor + 2].copy_from_slice(&signature.algorithm.to_le_bytes());
    cursor += 2;
    bytes[cursor..cursor + 4].copy_from_slice(&signature.key_id.to_le_bytes());

    bytes
}

/// Structural validation only. This function does not authenticate image bytes.
pub fn validate_manifest(m: &Manifest, image_len: u64, arch: Architecture) -> bool {
    if m.magic != AWEOS_IMAGE_MAGIC || m.version != AWEOS_MANIFEST_VERSION {
        return false;
    }
    if m.header_size as usize != core::mem::size_of::<Manifest>() {
        return false;
    }
    if m.boot_protocol != AWE_BOOT_VERSION || m.min_boot_version > AWE_BOOT_VERSION {
        return false;
    }
    if m.flags & FLAG_SIGNED == 0 || m.flags & !(FLAG_SIGNED | FLAG_RELEASE) != 0 {
        return false;
    }
    if m.reserved != 0 || m.image_size == 0 {
        return false;
    }
    let end = match m.image_offset.checked_add(m.image_size) {
        Some(v) => v,
        None => return false,
    };
    end <= image_len && m.architecture == arch as u32
}

/// Verify the declared kernel payload digest and its Ed25519-authenticated
/// manifest using a caller-supplied, trusted keyring.
///
/// The image argument is the complete image byte slice. The digest covers
/// exactly image[image_offset..image_offset + image_size]. The keyring must
/// come from immutable or otherwise authenticated loader configuration;
/// accepting keys from the image itself defeats the trust boundary.
pub fn verify_signed_image(
    manifest: &Manifest,
    image: &[u8],
    signature: &SignatureBlock,
    trusted_keys: &[TrustedKey],
    architecture: Architecture,
) -> bool {
    let Ok(image_len) = u64::try_from(image.len()) else {
        return false;
    };
    if !crate::validate::validate_aweos(manifest, image_len, architecture) {
        return false;
    }
    if signature.version != SIGNATURE_BLOCK_VERSION
        || signature.algorithm != SIGNATURE_ALGORITHM_ED25519
        || signature.key_id == 0
    {
        return false;
    }

    let Ok(start) = usize::try_from(manifest.image_offset) else {
        return false;
    };
    let Ok(size) = usize::try_from(manifest.image_size) else {
        return false;
    };
    let Some(end) = start.checked_add(size) else {
        return false;
    };
    let Some(payload) = image.get(start..end) else {
        return false;
    };

    let digest: [u8; 32] = Sha256::digest(payload).into();
    if !constant_time_eq(&digest, &manifest.image_digest) {
        return false;
    }

    let mut selected_key = None;
    for trusted_key in trusted_keys {
        if trusted_key.key_id == signature.key_id {
            if selected_key.is_some() {
                return false;
            }
            selected_key = Some(trusted_key.public_key);
        }
    }
    let Some(public_key) = selected_key else {
        return false;
    };

    let Ok(verifying_key) = VerifyingKey::from_bytes(&public_key) else {
        return false;
    };
    let signed_bytes = manifest_signing_bytes(manifest, signature);
    let signature = Signature::from_bytes(&signature.signature);
    verifying_key
        .verify_strict(&signed_bytes, &signature)
        .is_ok()
}

pub fn validate_boot_info(info: &BootInfo, arch: Architecture) -> bool {
    awe_boot_protocol::validate(info)
        && info.architecture == arch
        && info.kernel_size != 0
        && info.kernel_base.checked_add(info.kernel_size).is_some()
}

/// Reports only whether the manifest requests a signature. It is not proof
/// that a signature was parsed, a digest matched, or a trusted key verified.
pub fn signature_required(m: &Manifest) -> bool {
    m.flags & FLAG_SIGNED != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn valid_manifest() -> Manifest {
        Manifest {
            magic: AWEOS_IMAGE_MAGIC,
            version: AWEOS_MANIFEST_VERSION,
            header_size: core::mem::size_of::<Manifest>() as u16,
            boot_protocol: AWE_BOOT_VERSION,
            architecture: Architecture::X86_64 as u32,
            flags: FLAG_SIGNED,
            image_offset: 128,
            image_size: 64,
            kernel_entry: 0xffff_8000_0000_1000,
            min_boot_version: AWE_BOOT_VERSION,
            reserved: 0,
            image_digest: [0; 32],
        }
    }

    fn signed_fixture() -> (Manifest, Vec<u8>, SignatureBlock, TrustedKey) {
        let mut image = vec![0u8; 256];
        for (index, byte) in image[128..192].iter_mut().enumerate() {
            *byte = (index as u8).wrapping_add(1);
        }

        let mut manifest = valid_manifest();
        manifest.image_digest = Sha256::digest(&image[128..192]).into();

        let signing_key = SigningKey::from_bytes(&[0x42; 32]);
        let unsigned_block = SignatureBlock {
            version: SIGNATURE_BLOCK_VERSION,
            algorithm: SIGNATURE_ALGORITHM_ED25519,
            key_id: 7,
            signature: [0; 64],
        };
        let signed_bytes = manifest_signing_bytes(&manifest, &unsigned_block);
        let signature = signing_key.sign(&signed_bytes).to_bytes();
        let signature_block = SignatureBlock {
            signature,
            ..unsigned_block
        };
        let trusted_key = TrustedKey {
            key_id: 7,
            public_key: *signing_key.verifying_key().as_bytes(),
        };

        (manifest, image, signature_block, trusted_key)
    }

    #[test]
    fn manifest_validation_accepts_a_well_formed_v1_header() {
        assert!(validate_manifest(
            &valid_manifest(),
            256,
            Architecture::X86_64
        ));
    }

    #[test]
    fn manifest_validation_rejects_bad_header_and_reserved_fields() {
        let mut manifest = valid_manifest();
        manifest.header_size -= 1;
        assert!(!validate_manifest(&manifest, 256, Architecture::X86_64));

        let mut manifest = valid_manifest();
        manifest.reserved = 1;
        assert!(!validate_manifest(&manifest, 256, Architecture::X86_64));

        let mut manifest = valid_manifest();
        manifest.flags |= 1 << 8;
        assert!(!validate_manifest(&manifest, 256, Architecture::X86_64));
    }

    #[test]
    fn manifest_validation_rejects_unsigned_and_out_of_range_images() {
        let mut manifest = valid_manifest();
        manifest.flags = 0;
        assert!(!validate_manifest(&manifest, 256, Architecture::X86_64));

        let mut manifest = valid_manifest();
        manifest.image_offset = u64::MAX - 8;
        assert!(!validate_manifest(&manifest, 256, Architecture::X86_64));

        let mut manifest = valid_manifest();
        manifest.image_offset = 224;
        assert!(!validate_manifest(&manifest, 256, Architecture::X86_64));
    }

    #[test]
    fn signature_block_parser_requires_the_complete_wire_record() {
        let (_, _, signature, _) = signed_fixture();
        let mut encoded = [0u8; SIGNATURE_BLOCK_SIZE];
        encoded[0..2].copy_from_slice(&signature.version.to_le_bytes());
        encoded[2..4].copy_from_slice(&signature.algorithm.to_le_bytes());
        encoded[4..8].copy_from_slice(&signature.key_id.to_le_bytes());
        encoded[8..].copy_from_slice(&signature.signature);

        let parsed = parse_signature_block(&encoded).unwrap();
        assert_eq!(parsed.version, SIGNATURE_BLOCK_VERSION);
        assert_eq!(parsed.algorithm, SIGNATURE_ALGORITHM_ED25519);
        assert_eq!(parsed.key_id, 7);
        assert_eq!(parsed.signature, signature.signature);
        assert!(parse_signature_block(&encoded[..SIGNATURE_BLOCK_SIZE - 1]).is_none());
    }

    #[test]
    fn signed_image_verification_accepts_a_valid_digest_and_trusted_signature() {
        let (manifest, image, signature, trusted_key) = signed_fixture();
        assert!(verify_signed_image(
            &manifest,
            &image,
            &signature,
            &[trusted_key],
            Architecture::X86_64,
        ));
    }

    #[test]
    fn signed_image_verification_rejects_payload_metadata_and_signature_tampering() {
        let (manifest, mut image, signature, trusted_key) = signed_fixture();
        image[128] ^= 1;
        assert!(!verify_signed_image(
            &manifest,
            &image,
            &signature,
            &[trusted_key],
            Architecture::X86_64,
        ));

        let (mut manifest, image, signature, trusted_key) = signed_fixture();
        manifest.kernel_entry = 0xffff_8000_0000_2000;
        assert!(!verify_signed_image(
            &manifest,
            &image,
            &signature,
            &[trusted_key],
            Architecture::X86_64,
        ));

        let (manifest, image, mut signature, trusted_key) = signed_fixture();
        signature.signature[0] ^= 1;
        assert!(!verify_signed_image(
            &manifest,
            &image,
            &signature,
            &[trusted_key],
            Architecture::X86_64,
        ));
    }

    #[test]
    fn signed_image_verification_rejects_untrusted_ambiguous_and_unsupported_keys() {
        let (manifest, image, signature, trusted_key) = signed_fixture();
        let mut unknown_key = signature;
        unknown_key.key_id = 8;
        assert!(!verify_signed_image(
            &manifest,
            &image,
            &unknown_key,
            &[trusted_key],
            Architecture::X86_64,
        ));

        assert!(!verify_signed_image(
            &manifest,
            &image,
            &signature,
            &[trusted_key, trusted_key],
            Architecture::X86_64,
        ));

        let mut unsupported = signature;
        unsupported.version += 1;
        assert!(!verify_signed_image(
            &manifest,
            &image,
            &unsupported,
            &[trusted_key],
            Architecture::X86_64,
        ));

        let mut unsupported = signature;
        unsupported.algorithm += 1;
        assert!(!verify_signed_image(
            &manifest,
            &image,
            &unsupported,
            &[trusted_key],
            Architecture::X86_64,
        ));
    }

    #[test]
    fn signed_image_verification_rejects_wrong_architecture_and_missing_signature_flag() {
        let (manifest, image, signature, trusted_key) = signed_fixture();
        assert!(!verify_signed_image(
            &manifest,
            &image,
            &signature,
            &[trusted_key],
            Architecture::Aarch64,
        ));

        let mut unsigned = manifest;
        unsigned.flags = 0;
        assert!(!verify_signed_image(
            &unsigned,
            &image,
            &signature,
            &[trusted_key],
            Architecture::X86_64,
        ));
    }

    #[test]
    fn boot_info_validation_uses_the_shared_protocol_invariants() {
        let mut info = BootInfo::empty(Architecture::X86_64);
        info.kernel_base = 0x1000;
        info.kernel_size = 0x2000;
        assert!(validate_boot_info(&info, Architecture::X86_64));

        info.kernel_base = u64::MAX - 0xff;
        assert!(!validate_boot_info(&info, Architecture::X86_64));
    }
}
