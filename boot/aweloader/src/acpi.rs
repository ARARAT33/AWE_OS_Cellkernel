//! ACPI table validation as pure logic over byte slices.
//!
//! Nothing in the loader or kernel parsed ACPI before this module:
//! BootInfo carried an `acpi_rsdp` address that the UEFI path never
//! populated or validated. This module is the fail-closed foundation:
//! it validates an RSDP (signature, checksums, revision/length rules,
//! root-table address) and generic SDT headers (signature, bounded
//! length, checksum) without dereferencing any firmware pointer.
//! The UEFI entry path now discovers the RSDP through the firmware
//! configuration table, validates it here, and records the address in
//! BootInfo; XSDT entry walking is validated pure logic over a slice
//! the caller supplies. No table beyond the RSDP is dereferenced by
//! the loader yet, and no ACPI runtime is claimed.

/// RSDP signature, including the trailing space.
pub const RSDP_SIGNATURE: &[u8; 8] = b"RSD PTR ";
/// Size of the ACPI 1.0 RSDP structure.
pub const RSDP_V1_BYTES: usize = 20;
/// Size of the ACPI 2.0+ RSDP structure.
pub const RSDP_V2_BYTES: usize = 36;
/// Size of a generic SDT header.
pub const SDT_HEADER_BYTES: usize = 36;
/// Upper bound accepted for one SDT's declared length. Real tables are
/// far smaller; anything larger is treated as corrupt firmware data.
pub const MAX_SDT_BYTES: usize = 1 << 20;
/// EFI_ACPI_20_TABLE_GUID 8868e871-e4f1-11d3-bc22-0080c73c8881, stored
/// as the firmware lays it out (first three fields little-endian).
pub const ACPI_20_TABLE_GUID: [u8; 16] = [
    0x71, 0xe8, 0x68, 0x88, 0xf1, 0xe4, 0xd3, 0x11, 0xbc, 0x22, 0x00, 0x80, 0xc7, 0x3c, 0x88, 0x81,
];
/// EFI_ACPI_TABLE_GUID eb9d2d30-2d88-11d3-9a16-0090273fc14d (ACPI 1.0).
pub const ACPI_10_TABLE_GUID: [u8; 16] = [
    0x30, 0x2d, 0x9d, 0xeb, 0x88, 0x2d, 0xd3, 0x11, 0x9a, 0x16, 0x00, 0x90, 0x27, 0x3f, 0xc1, 0x4d,
];
/// Bound on XSDT entries the loader will validate. Real firmware lists
/// far fewer tables; more is treated as corrupt.
pub const MAX_XSDT_ENTRIES: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcpiError {
    /// Slice shorter than the structure being validated.
    Truncated,
    /// Signature bytes do not match.
    BadSignature,
    /// Byte-sum checksum is not zero modulo 256.
    BadChecksum,
    /// Revision/length combination is inconsistent.
    BadRevision,
    /// Declared length is out of bounds.
    BadLength,
    /// Root table address is zero or misaligned.
    BadRootAddress,
    /// The same table GUID appears with conflicting addresses, or an
    /// XSDT lists the same table address twice.
    DuplicateTable,
    /// An XSDT entry is zero, misaligned, or over the entry bound.
    BadEntry,
}

/// A validated RSDP. Holding this proves signature and checksum rules
/// passed; it does not prove the root table itself is valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rsdp {
    pub revision: u8,
    /// RSDT physical address (ACPI 1.0 root, always present).
    pub rsdt_address: u32,
    /// XSDT physical address; nonzero only for revision >= 2.
    pub xsdt_address: u64,
}

fn checksum_ok(bytes: &[u8]) -> bool {
    bytes.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)) == 0
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    let mut raw = [0u8; 8];
    raw.copy_from_slice(&bytes[offset..offset + 8]);
    u64::from_le_bytes(raw)
}

/// Validate an RSDP at the start of `bytes`.
///
/// Rules (ACPI specification): signature `RSD PTR `, the first 20 bytes
/// checksum to zero, revision 0 means ACPI 1.0 (RSDT only), while revision 2 or later
/// requires a declared length of at least 36 covering the extended fields;
/// the full declared structure checksums to zero, and the root table
/// address actually used (XSDT for revision 2 or later, else RSDT) is
/// nonzero and 4-byte aligned (8-byte for XSDT entries' table itself is
/// firmware-guaranteed; we require 4 as the conservative floor).
pub fn validate_rsdp(bytes: &[u8]) -> Result<Rsdp, AcpiError> {
    if bytes.len() < RSDP_V1_BYTES {
        return Err(AcpiError::Truncated);
    }
    if &bytes[..8] != RSDP_SIGNATURE {
        return Err(AcpiError::BadSignature);
    }
    if !checksum_ok(&bytes[..RSDP_V1_BYTES]) {
        return Err(AcpiError::BadChecksum);
    }
    let revision = bytes[15];
    let rsdt_address = read_u32(bytes, 16);
    if revision == 0 {
        if rsdt_address == 0 || rsdt_address & 0x3 != 0 {
            return Err(AcpiError::BadRootAddress);
        }
        return Ok(Rsdp {
            revision,
            rsdt_address,
            xsdt_address: 0,
        });
    }
    if revision < 2 {
        // Revision 1 was never assigned by the ACPI specification.
        return Err(AcpiError::BadRevision);
    }
    if bytes.len() < RSDP_V2_BYTES {
        return Err(AcpiError::Truncated);
    }
    let length = read_u32(bytes, 20) as usize;
    if length < RSDP_V2_BYTES || length > bytes.len() {
        return Err(AcpiError::BadLength);
    }
    if !checksum_ok(&bytes[..length]) {
        return Err(AcpiError::BadChecksum);
    }
    let xsdt_address = read_u64(bytes, 24);
    if xsdt_address == 0 || xsdt_address & 0x3 != 0 {
        return Err(AcpiError::BadRootAddress);
    }
    Ok(Rsdp {
        revision,
        rsdt_address,
        xsdt_address,
    })
}

/// A validated SDT header. `length` is the table's total declared size,
/// already proven within the supplied slice and MAX_SDT_BYTES.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SdtHeader {
    pub signature: [u8; 4],
    pub length: usize,
    pub revision: u8,
}

/// Validate a generic SDT at the start of `bytes`, optionally requiring
/// an exact 4-byte signature (e.g. `XSDT`, `APIC`, `FACP`).
pub fn validate_sdt(bytes: &[u8], expected: Option<&[u8; 4]>) -> Result<SdtHeader, AcpiError> {
    if bytes.len() < SDT_HEADER_BYTES {
        return Err(AcpiError::Truncated);
    }
    let mut signature = [0u8; 4];
    signature.copy_from_slice(&bytes[..4]);
    if signature.iter().any(|byte| !byte.is_ascii_graphic()) {
        return Err(AcpiError::BadSignature);
    }
    if let Some(expected) = expected
        && &signature != expected
    {
        return Err(AcpiError::BadSignature);
    }
    let length = read_u32(bytes, 4) as usize;
    if !(SDT_HEADER_BYTES..=MAX_SDT_BYTES).contains(&length) || length > bytes.len() {
        return Err(AcpiError::BadLength);
    }
    if !checksum_ok(&bytes[..length]) {
        return Err(AcpiError::BadChecksum);
    }
    Ok(SdtHeader {
        signature,
        length,
        revision: bytes[8],
    })
}

/// Number of 8-byte XSDT entries after the header, or None when the
/// validated length cannot hold a whole number of entries.
pub const fn xsdt_entry_count(header: &SdtHeader) -> Option<usize> {
    if header.length < SDT_HEADER_BYTES {
        return None;
    }
    let body = header.length - SDT_HEADER_BYTES;
    if body % 8 != 0 {
        return None;
    }
    Some(body / 8)
}

/// Select the RSDP address from UEFI configuration-table entries
/// `(vendor_guid, vendor_table_address)`. ACPI 2.0+ is preferred over
/// 1.0. Absence is `Ok(None)` (ACPI is optional); a present entry with
/// a zero/misaligned address or conflicting duplicates fails closed,
/// because silently ignoring corrupt firmware tables would hand the
/// kernel a BootInfo that disagrees with firmware.
pub fn select_rsdp_address(entries: &[([u8; 16], u64)]) -> Result<Option<u64>, AcpiError> {
    let mut acpi20: Option<u64> = None;
    let mut acpi10: Option<u64> = None;
    for (guid, address) in entries {
        let slot = if guid == &ACPI_20_TABLE_GUID {
            &mut acpi20
        } else if guid == &ACPI_10_TABLE_GUID {
            &mut acpi10
        } else {
            continue;
        };
        // 4-byte alignment is the floor: OVMF packs the ACPI 1.0 and
        // 2.0 RSDPs consecutively, so the 2.0 RSDP can sit at a
        // 4-aligned (not 8-aligned) address (observed 0x1f77e014
        // under OVMF 2024.02/QEMU 8.2.2). The structure is only ever
        // read through unaligned byte accesses.
        if *address == 0 || address & 0x3 != 0 {
            return Err(AcpiError::BadRootAddress);
        }
        match slot {
            Some(existing) if *existing != *address => {
                return Err(AcpiError::DuplicateTable);
            }
            _ => *slot = Some(*address),
        }
    }
    Ok(acpi20.or(acpi10))
}

/// Validate an XSDT slice end to end: header, bounded whole entries,
/// every entry nonzero, 4-byte aligned, and listed at most once.
/// Returns the entry count. The tables entries point at are not
/// dereferenced or validated here.
pub fn validate_xsdt(bytes: &[u8]) -> Result<usize, AcpiError> {
    let header = validate_sdt(bytes, Some(b"XSDT"))?;
    let count = xsdt_entry_count(&header).ok_or(AcpiError::BadLength)?;
    if count > MAX_XSDT_ENTRIES {
        return Err(AcpiError::BadEntry);
    }
    for index in 0..count {
        let entry = xsdt_entry(bytes, index).ok_or(AcpiError::BadEntry)?;
        if entry == 0 || entry & 0x3 != 0 {
            return Err(AcpiError::BadEntry);
        }
        for earlier in 0..index {
            if xsdt_entry(bytes, earlier) == Some(entry) {
                return Err(AcpiError::DuplicateTable);
            }
        }
    }
    Ok(count)
}

/// The `index`-th XSDT entry address, or None when out of range.
///
/// Bounds are checked against the table's *declared* length, not just
/// the slice length: a caller may hand over a slice longer than the
/// table (e.g. a whole firmware page), and bytes past the declared
/// length are not XSDT entries — returning them would let trailing
/// firmware data pose as a table address. A declared length that is
/// truncated, oversized, or leaves a ragged partial entry also yields
/// None. This accessor does not verify the checksum; callers must
/// still run `validate_xsdt` before trusting entries.
pub fn xsdt_entry(bytes: &[u8], index: usize) -> Option<u64> {
    if bytes.len() < SDT_HEADER_BYTES {
        return None;
    }
    let declared = read_u32(bytes, 4) as usize;
    if !(SDT_HEADER_BYTES..=MAX_SDT_BYTES).contains(&declared) || declared > bytes.len() {
        return None;
    }
    if (declared - SDT_HEADER_BYTES) % 8 != 0 {
        return None;
    }
    let offset = SDT_HEADER_BYTES.checked_add(index.checked_mul(8)?)?;
    let end = offset.checked_add(8)?;
    if end > declared {
        return None;
    }
    Some(read_u64(bytes, offset))
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec;
    use std::vec::Vec;

    fn fix_checksum(bytes: &mut [u8], checksum_offset: usize) {
        bytes[checksum_offset] = 0;
        let sum = bytes.iter().fold(0u8, |acc, byte| acc.wrapping_add(*byte));
        bytes[checksum_offset] = 0u8.wrapping_sub(sum);
    }

    fn rsdp_v2() -> Vec<u8> {
        let mut bytes = vec![0u8; RSDP_V2_BYTES];
        bytes[..8].copy_from_slice(RSDP_SIGNATURE);
        bytes[9..15].copy_from_slice(b"AWEOS ");
        bytes[15] = 2;
        bytes[16..20].copy_from_slice(&0x000f_0000u32.to_le_bytes());
        bytes[20..24].copy_from_slice(&(RSDP_V2_BYTES as u32).to_le_bytes());
        bytes[24..32].copy_from_slice(&0x000f_1000u64.to_le_bytes());
        // Extended checksum covers the whole structure; the v1 checksum
        // byte at offset 8 covers the first 20 bytes. Fix v1 first,
        // then the extended byte at offset 32.
        fix_checksum(&mut bytes[..RSDP_V1_BYTES], 8);
        fix_checksum(&mut bytes, 32);
        bytes
    }

    #[test]
    fn valid_rsdp_v2_is_accepted() {
        let rsdp = validate_rsdp(&rsdp_v2()).unwrap();
        assert_eq!(rsdp.revision, 2);
        assert_eq!(rsdp.rsdt_address, 0x000f_0000);
        assert_eq!(rsdp.xsdt_address, 0x000f_1000);
    }

    #[test]
    fn rsdp_rejects_bad_signature_and_checksum() {
        let mut bytes = rsdp_v2();
        bytes[0] = b'X';
        assert_eq!(validate_rsdp(&bytes), Err(AcpiError::BadSignature));
        let mut bytes = rsdp_v2();
        bytes[10] ^= 0xff;
        assert_eq!(validate_rsdp(&bytes), Err(AcpiError::BadChecksum));
        assert_eq!(validate_rsdp(&bytes[..10]), Err(AcpiError::Truncated));
    }

    #[test]
    fn rsdp_v1_uses_rsdt_and_rejects_revision_one() {
        let mut bytes = vec![0u8; RSDP_V1_BYTES];
        bytes[..8].copy_from_slice(RSDP_SIGNATURE);
        bytes[15] = 0;
        bytes[16..20].copy_from_slice(&0x000f_0000u32.to_le_bytes());
        fix_checksum(&mut bytes, 8);
        let rsdp = validate_rsdp(&bytes).unwrap();
        assert_eq!(rsdp.xsdt_address, 0);
        bytes[15] = 1;
        fix_checksum(&mut bytes, 8);
        assert_eq!(validate_rsdp(&bytes), Err(AcpiError::BadRevision));
    }

    #[test]
    fn rsdp_rejects_zero_or_misaligned_root_and_bad_length() {
        let mut bytes = rsdp_v2();
        bytes[24..32].copy_from_slice(&0u64.to_le_bytes());
        fix_checksum(&mut bytes, 32);
        assert_eq!(validate_rsdp(&bytes), Err(AcpiError::BadRootAddress));
        let mut bytes = rsdp_v2();
        bytes[20..24].copy_from_slice(&20u32.to_le_bytes());
        fix_checksum(&mut bytes, 32);
        assert_eq!(validate_rsdp(&bytes), Err(AcpiError::BadLength));
    }

    fn sdt(signature: &[u8; 4], body_bytes: usize) -> Vec<u8> {
        let length = SDT_HEADER_BYTES + body_bytes;
        let mut bytes = vec![0u8; length];
        bytes[..4].copy_from_slice(signature);
        bytes[4..8].copy_from_slice(&(length as u32).to_le_bytes());
        bytes[8] = 1;
        fix_checksum(&mut bytes, 9);
        bytes
    }

    #[test]
    fn valid_xsdt_header_and_entry_count() {
        let bytes = sdt(b"XSDT", 24);
        let header = validate_sdt(&bytes, Some(b"XSDT")).unwrap();
        assert_eq!(header.length, SDT_HEADER_BYTES + 24);
        assert_eq!(xsdt_entry_count(&header), Some(3));
        assert_eq!(
            validate_sdt(&bytes, Some(b"APIC")),
            Err(AcpiError::BadSignature)
        );
    }

    #[test]
    fn sdt_rejects_bad_length_checksum_and_ragged_entries() {
        let mut bytes = sdt(b"XSDT", 8);
        bytes[4..8].copy_from_slice(&((MAX_SDT_BYTES + 1) as u32).to_le_bytes());
        assert_eq!(validate_sdt(&bytes, None), Err(AcpiError::BadLength));
        let mut bytes = sdt(b"XSDT", 8);
        bytes[20] ^= 0xff;
        assert_eq!(validate_sdt(&bytes, None), Err(AcpiError::BadChecksum));
        let bytes = sdt(b"XSDT", 12);
        let header = validate_sdt(&bytes, None).unwrap();
        assert_eq!(xsdt_entry_count(&header), None);
        assert_eq!(validate_sdt(&bytes[..20], None), Err(AcpiError::Truncated));
    }

    #[test]
    fn rsdp_selection_prefers_acpi20_and_allows_absence() {
        let other = [0xaa; 16];
        assert_eq!(select_rsdp_address(&[]), Ok(None));
        assert_eq!(select_rsdp_address(&[(other, 0x1000)]), Ok(None));
        let entries = [
            (ACPI_10_TABLE_GUID, 0x000f_0000),
            (other, 0x2000),
            (ACPI_20_TABLE_GUID, 0x000f_1000),
        ];
        assert_eq!(select_rsdp_address(&entries), Ok(Some(0x000f_1000)));
        // Identical duplicates are harmless; conflicting ones are not.
        let dup = [(ACPI_20_TABLE_GUID, 0x1000), (ACPI_20_TABLE_GUID, 0x1000)];
        assert_eq!(select_rsdp_address(&dup), Ok(Some(0x1000)));
        let conflict = [(ACPI_20_TABLE_GUID, 0x1000), (ACPI_20_TABLE_GUID, 0x2000)];
        assert_eq!(
            select_rsdp_address(&conflict),
            Err(AcpiError::DuplicateTable)
        );
        assert_eq!(
            select_rsdp_address(&[(ACPI_20_TABLE_GUID, 0)]),
            Err(AcpiError::BadRootAddress)
        );
        assert_eq!(
            select_rsdp_address(&[(ACPI_10_TABLE_GUID, 0x1002)]),
            Err(AcpiError::BadRootAddress)
        );
        // A 4-aligned (not 8-aligned) RSDP is accepted: OVMF packs
        // the 1.0/2.0 RSDPs back to back (20-byte 1.0 structure).
        assert_eq!(
            select_rsdp_address(&[(ACPI_20_TABLE_GUID, 0x1f77_e014)]),
            Ok(Some(0x1f77_e014))
        );
    }

    fn xsdt_with_entries(entries: &[u64]) -> Vec<u8> {
        let mut bytes = sdt(b"XSDT", entries.len() * 8);
        for (index, entry) in entries.iter().enumerate() {
            let offset = SDT_HEADER_BYTES + index * 8;
            bytes[offset..offset + 8].copy_from_slice(&entry.to_le_bytes());
        }
        fix_checksum(&mut bytes, 9);
        bytes
    }

    #[test]
    fn xsdt_walk_validates_entries() {
        let bytes = xsdt_with_entries(&[0x1000, 0x2000, 0x3000]);
        assert_eq!(validate_xsdt(&bytes), Ok(3));
        assert_eq!(xsdt_entry(&bytes, 1), Some(0x2000));
        assert_eq!(xsdt_entry(&bytes, 3), None);
        assert_eq!(validate_xsdt(&xsdt_with_entries(&[])), Ok(0));
    }

    #[test]
    fn xsdt_entry_is_bounded_by_declared_length_not_slice_length() {
        // Slice longer than the declared table: trailing bytes that
        // look like another entry must not be returned as one.
        let mut bytes = xsdt_with_entries(&[0x1000, 0x2000]);
        bytes.extend_from_slice(&0x3000u64.to_le_bytes());
        assert_eq!(xsdt_entry(&bytes, 0), Some(0x1000));
        assert_eq!(xsdt_entry(&bytes, 1), Some(0x2000));
        assert_eq!(xsdt_entry(&bytes, 2), None);
        // Declared length beyond the slice, ragged declared length,
        // and a huge index all fail closed instead of reading on.
        let mut bad = xsdt_with_entries(&[0x1000]);
        bad[4..8].copy_from_slice(&((SDT_HEADER_BYTES + 16) as u32).to_le_bytes());
        assert_eq!(xsdt_entry(&bad, 0), None);
        let mut ragged = xsdt_with_entries(&[0x1000]);
        ragged[4..8].copy_from_slice(&((SDT_HEADER_BYTES + 4) as u32).to_le_bytes());
        assert_eq!(xsdt_entry(&ragged, 0), None);
        assert_eq!(xsdt_entry(&bytes, usize::MAX), None);
        assert_eq!(xsdt_entry(&bytes[..20], 0), None);
    }

    #[test]
    fn xsdt_walk_rejects_zero_misaligned_and_duplicate_entries() {
        assert_eq!(
            validate_xsdt(&xsdt_with_entries(&[0x1000, 0])),
            Err(AcpiError::BadEntry)
        );
        assert_eq!(
            validate_xsdt(&xsdt_with_entries(&[0x1002])),
            Err(AcpiError::BadEntry)
        );
        assert_eq!(
            validate_xsdt(&xsdt_with_entries(&[0x1000, 0x1000])),
            Err(AcpiError::DuplicateTable)
        );
        // A non-XSDT table is rejected by signature, not walked.
        assert_eq!(
            validate_xsdt(&sdt(b"APIC", 8)),
            Err(AcpiError::BadSignature)
        );
    }
}
