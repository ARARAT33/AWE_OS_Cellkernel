#![no_std]

//! Boot-time trust store for AWEOS image verification.
//!
//! The store holds the Ed25519 public keys that the loader is allowed to
//! trust, plus an explicit revocation list. It is fail-closed by contract:
//!
//! - an empty store authenticates nothing;
//! - reserved key ID 0 can never be enrolled or trusted;
//! - all-zero key material is rejected at enrollment;
//! - duplicate key IDs cannot be enrolled, so signature verification can
//!   never become ambiguous through store contents;
//! - revoked key IDs are removed from trust even while still enrolled.
//!
//! Keys come from immutable loader configuration, never from the image being
//! verified. The UEFI adapter does not yet wire this store into the boot
//! path; that integration remains explicit future work.

use crate::security::{Manifest, SignatureBlock, TrustedKey, verify_signed_image};
use awe_boot_protocol::Architecture;

/// Maximum number of simultaneously trusted keys.
pub const TRUST_STORE_CAPACITY: usize = 8;
/// Maximum number of revoked key IDs tracked alongside the store.
pub const REVOCATION_CAPACITY: usize = 16;

/// Fail-closed enrollment and revocation errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrustStoreError {
    /// Key ID 0 is reserved and can never be trusted.
    KeyIdReserved,
    /// The public key bytes are not acceptable key material.
    InvalidKeyMaterial,
    /// A key with this ID is already enrolled.
    DuplicateKeyId,
    /// The store or revocation list is at capacity.
    CapacityExhausted,
    /// The key ID is not enrolled, so it cannot be revoked.
    KeyIdUnknown,
}

/// Typed verification outcome. Distinguishes policy failures (the key was
/// never trusted, or was revoked) from cryptographic rejection, where the
/// manifest and signature checks run but the exact failing check is not
/// attributed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerificationFailure {
    /// The signature names a key ID that is revoked.
    RevokedKeyId,
    /// The signature names a key ID that is not enrolled.
    UntrustedKeyId,
    /// Manifest, digest or strict signature verification rejected the image.
    VerificationRejected,
}

/// Fixed-capacity, insertion-only trust store with explicit revocation.
///
/// This type intentionally does not implement `Clone` or `Copy`: a stale
/// copy must not retain trust after another instance revokes a key.
pub struct BootTrustStore {
    entries: [Option<TrustedKey>; TRUST_STORE_CAPACITY],
    used: usize,
    revoked: [u32; REVOCATION_CAPACITY],
    revoked_len: usize,
}

fn is_zero_key(public_key: &[u8; 32]) -> bool {
    public_key.iter().all(|&byte| byte == 0)
}

impl BootTrustStore {
    /// An empty store. It authenticates nothing until a key is enrolled.
    pub const fn new() -> Self {
        Self {
            entries: [None; TRUST_STORE_CAPACITY],
            used: 0,
            revoked: [0; REVOCATION_CAPACITY],
            revoked_len: 0,
        }
    }

    /// Whether a key ID has an enrollment record, including revoked keys.
    fn contains_enrolled_key_id(&self, key_id: u32) -> bool {
        for entry in &self.entries[..self.used] {
            if let Some(enrolled) = entry {
                if enrolled.key_id == key_id {
                    return true;
                }
            }
        }
        false
    }

    /// Enroll a trusted key. Fails closed on reserved IDs, zero key
    /// material, duplicates (including revoked IDs) and capacity exhaustion.
    pub fn enroll(&mut self, key: TrustedKey) -> Result<(), TrustStoreError> {
        if key.key_id == 0 {
            return Err(TrustStoreError::KeyIdReserved);
        }
        if is_zero_key(&key.public_key) {
            return Err(TrustStoreError::InvalidKeyMaterial);
        }
        if self.contains_enrolled_key_id(key.key_id) {
            return Err(TrustStoreError::DuplicateKeyId);
        }
        if self.used >= TRUST_STORE_CAPACITY {
            return Err(TrustStoreError::CapacityExhausted);
        }
        self.entries[self.used] = Some(key);
        self.used += 1;
        Ok(())
    }

    /// Revoke an enrolled key. The entry stays enrolled but is removed from
    /// trust; a revoked ID can never verify a signature again.
    pub fn revoke(&mut self, key_id: u32) -> Result<(), TrustStoreError> {
        if key_id == 0 {
            return Err(TrustStoreError::KeyIdReserved);
        }
        if !self.contains_enrolled_key_id(key_id) {
            return Err(TrustStoreError::KeyIdUnknown);
        }
        if self.is_revoked(key_id) {
            return Ok(());
        }
        if self.revoked_len >= REVOCATION_CAPACITY {
            return Err(TrustStoreError::CapacityExhausted);
        }
        self.revoked[self.revoked_len] = key_id;
        self.revoked_len += 1;
        Ok(())
    }

    /// Whether this exact key ID is currently revoked.
    pub fn is_revoked(&self, key_id: u32) -> bool {
        let mut found = false;
        for &revoked in &self.revoked[..self.revoked_len] {
            if revoked == key_id {
                found = true;
            }
        }
        found
    }

    /// The enrolled key for this ID, if it exists and is not revoked.
    pub fn trusted_entry(&self, key_id: u32) -> Option<&TrustedKey> {
        if key_id == 0 || self.is_revoked(key_id) {
            return None;
        }
        let mut found = None;
        for entry in &self.entries[..self.used] {
            if let Some(key) = entry {
                if key.key_id == key_id {
                    found = Some(key);
                }
            }
        }
        found
    }

    /// Number of enrolled (not necessarily still trusted) keys.
    pub fn enrolled_count(&self) -> usize {
        self.used
    }

    /// Snapshot of enrolled, non-revoked keys as a contiguous slice.
    /// Placeholders use the reserved ID 0, which verification rejects, so
    /// they can never satisfy a lookup.
    fn trusted_snapshot(&self) -> ([TrustedKey; TRUST_STORE_CAPACITY], usize) {
        let mut snapshot = [TrustedKey {
            key_id: 0,
            public_key: [0; 32],
        }; TRUST_STORE_CAPACITY];
        let mut count = 0;
        for entry in &self.entries[..self.used] {
            if let Some(key) = entry {
                if !self.is_revoked(key.key_id) {
                    snapshot[count] = *key;
                    count += 1;
                }
            }
        }
        (snapshot, count)
    }

    /// Verify a signed image against this store's trusted keys.
    ///
    /// Policy is checked before cryptography: revoked and unknown key IDs
    /// are rejected without running the verifier.
    pub fn verify_signed_image(
        &self,
        manifest: &Manifest,
        image: &[u8],
        signature: &SignatureBlock,
        architecture: Architecture,
    ) -> Result<(), VerificationFailure> {
        if signature.key_id == 0 {
            return Err(VerificationFailure::UntrustedKeyId);
        }
        if self.is_revoked(signature.key_id) {
            return Err(VerificationFailure::RevokedKeyId);
        }
        if self.trusted_entry(signature.key_id).is_none() {
            return Err(VerificationFailure::UntrustedKeyId);
        }
        let (keys, count) = self.trusted_snapshot();
        if verify_signed_image(manifest, image, signature, &keys[..count], architecture) {
            Ok(())
        } else {
            Err(VerificationFailure::VerificationRejected)
        }
    }
}

impl Default for BootTrustStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use sha2::{Digest, Sha256};

    fn trusted_fixture(key_id: u32, seed: u8) -> (TrustedKey, SigningKey) {
        let signing_key = SigningKey::from_bytes(&[seed; 32]);
        (
            TrustedKey {
                key_id,
                public_key: *signing_key.verifying_key().as_bytes(),
            },
            signing_key,
        )
    }

    fn signed_image_fixture(
        signing_key: &SigningKey,
        key_id: u32,
    ) -> (Manifest, [u8; 256], SignatureBlock) {
        let mut image = [0u8; 256];
        for (index, byte) in image[128..192].iter_mut().enumerate() {
            *byte = (index as u8).wrapping_add(1);
        }
        let manifest = Manifest {
            magic: crate::security::AWEOS_IMAGE_MAGIC,
            version: crate::security::AWEOS_MANIFEST_VERSION,
            header_size: core::mem::size_of::<Manifest>() as u16,
            boot_protocol: awe_boot_protocol::AWE_BOOT_VERSION,
            architecture: Architecture::X86_64 as u32,
            flags: crate::security::FLAG_SIGNED,
            image_offset: 128,
            image_size: 64,
            kernel_entry: 0xffff_8000_0000_1000,
            min_boot_version: 0,
            reserved: 0,
            image_digest: Sha256::digest(&image[128..192]).into(),
        };
        let unsigned_block = SignatureBlock {
            version: crate::security::SIGNATURE_BLOCK_VERSION,
            algorithm: crate::security::SIGNATURE_ALGORITHM_ED25519,
            key_id,
            signature: [0; 64],
        };
        let signed_bytes = crate::security::manifest_signing_bytes(&manifest, &unsigned_block);
        let signature_block = SignatureBlock {
            signature: signing_key.sign(&signed_bytes).to_bytes(),
            ..unsigned_block
        };
        (manifest, image, signature_block)
    }

    #[test]
    fn empty_store_authenticates_nothing() {
        let store = BootTrustStore::new();
        let (key, signing_key) = trusted_fixture(7, 0x42);
        let (manifest, image, signature) = signed_image_fixture(&signing_key, 7);
        assert_eq!(store.enrolled_count(), 0);
        assert_eq!(
            store.verify_signed_image(&manifest, &image, &signature, Architecture::X86_64),
            Err(VerificationFailure::UntrustedKeyId)
        );
        let _ = key;
    }

    #[test]
    fn enrollment_rejects_reserved_ids_zero_keys_and_duplicates() {
        let mut store = BootTrustStore::new();
        assert_eq!(
            store.enroll(TrustedKey {
                key_id: 0,
                public_key: [1; 32]
            }),
            Err(TrustStoreError::KeyIdReserved)
        );
        assert_eq!(
            store.enroll(TrustedKey {
                key_id: 5,
                public_key: [0; 32]
            }),
            Err(TrustStoreError::InvalidKeyMaterial)
        );

        let (key, _) = trusted_fixture(5, 0x11);
        assert_eq!(store.enroll(key), Ok(()));
        assert_eq!(store.enroll(key), Err(TrustStoreError::DuplicateKeyId));
    }

    #[test]
    fn enrollment_fails_closed_at_capacity() {
        let mut store = BootTrustStore::new();
        for index in 0..TRUST_STORE_CAPACITY {
            let (key, _) = trusted_fixture((index as u32) + 1, (index as u8) + 1);
            assert_eq!(store.enroll(key), Ok(()));
        }
        let (extra, _) = trusted_fixture(200, 0xEE);
        assert_eq!(store.enroll(extra), Err(TrustStoreError::CapacityExhausted));
        assert_eq!(store.enrolled_count(), TRUST_STORE_CAPACITY);
    }

    #[test]
    fn verification_accepts_enrolled_keys_and_reports_typed_failures() {
        let mut store = BootTrustStore::new();
        let (key, signing_key) = trusted_fixture(7, 0x42);
        store.enroll(key).unwrap();
        let (manifest, image, signature) = signed_image_fixture(&signing_key, 7);
        assert_eq!(
            store.verify_signed_image(&manifest, &image, &signature, Architecture::X86_64),
            Ok(())
        );

        // Unknown key ID.
        let (_, other_key) = trusted_fixture(9, 0x99);
        let (manifest_b, image_b, signature_b) = signed_image_fixture(&other_key, 9);
        assert_eq!(
            store.verify_signed_image(&manifest_b, &image_b, &signature_b, Architecture::X86_64),
            Err(VerificationFailure::UntrustedKeyId)
        );

        // Reserved key ID never trusts.
        let mut reserved = signature;
        reserved.key_id = 0;
        assert_eq!(
            store.verify_signed_image(&manifest, &image, &reserved, Architecture::X86_64),
            Err(VerificationFailure::UntrustedKeyId)
        );

        // Tampered payload is a cryptographic rejection, not a policy error.
        let mut tampered = image;
        tampered[128] ^= 1;
        assert_eq!(
            store.verify_signed_image(&manifest, &tampered, &signature, Architecture::X86_64),
            Err(VerificationFailure::VerificationRejected)
        );
    }

    #[test]
    fn revocation_removes_trust_until_re_enrollment_is_impossible() {
        let mut store = BootTrustStore::new();
        let (key, signing_key) = trusted_fixture(7, 0x42);
        store.enroll(key).unwrap();
        let (manifest, image, signature) = signed_image_fixture(&signing_key, 7);
        assert_eq!(
            store.verify_signed_image(&manifest, &image, &signature, Architecture::X86_64),
            Ok(())
        );

        assert_eq!(store.revoke(0), Err(TrustStoreError::KeyIdReserved));
        assert_eq!(store.revoke(8), Err(TrustStoreError::KeyIdUnknown));
        assert_eq!(store.revoke(7), Ok(()));
        assert!(store.is_revoked(7));
        // Re-revoking is idempotent and still succeeds.
        assert_eq!(store.revoke(7), Ok(()));
        assert_eq!(
            store.verify_signed_image(&manifest, &image, &signature, Architecture::X86_64),
            Err(VerificationFailure::RevokedKeyId)
        );
        // Revoked IDs cannot be re-enrolled while their entry remains.
        assert_eq!(store.enroll(key), Err(TrustStoreError::DuplicateKeyId));
    }

    #[test]
    fn revocation_never_re_enables_a_revoked_id_via_snapshot() {
        let mut store = BootTrustStore::new();
        let (key_a, signing_a) = trusted_fixture(1, 0x0A);
        let (key_b, signing_b) = trusted_fixture(2, 0x0B);
        store.enroll(key_a).unwrap();
        store.enroll(key_b).unwrap();
        let (manifest_a, image_a, signature_a) = signed_image_fixture(&signing_a, 1);
        let (manifest_b, image_b, signature_b) = signed_image_fixture(&signing_b, 2);

        store.revoke(1).unwrap();
        assert_eq!(
            store.verify_signed_image(&manifest_a, &image_a, &signature_a, Architecture::X86_64),
            Err(VerificationFailure::RevokedKeyId)
        );
        assert_eq!(
            store.verify_signed_image(&manifest_b, &image_b, &signature_b, Architecture::X86_64),
            Ok(())
        );
    }
}
