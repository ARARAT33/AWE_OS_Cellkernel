//! Per-program capability policy manifest (`/etc/cap-policy` in the
//! boot ramfs) with a boot-time integrity check.
//!
//! The manifest names, per program, which [`ProcessCaps`] that
//! program may hold: the embedded `/bin/*` ELF programs by ramfs
//! path, plus the two kernel-side identities that launch programs
//! (`bootstrap`, the slot-0 cell payload, and `shell`, the serial
//! console). One entry per line, `<program> <caps>`, where `<caps>`
//! is `none` or a comma list of `spawn` / `fs-write`. Lines
//! starting with `#` are comments. The parser is fail-closed:
//! unknown capability names, duplicate programs or capabilities,
//! malformed program ids, oversized/non-ASCII input, a missing
//! final newline, or zero entries are all refused whole — there is
//! no partial policy.
//!
//! Integrity: the expected SHA-256 of the manifest bytes is
//! embedded in the kernel image ([`CAP_POLICY_SHA256`]) and is
//! verified *before* the manifest is parsed or applied, at boot
//! (logged on serial by the cell thread) and again on every
//! capability grant ([`granted_caps`]). Any mismatch — or a
//! missing/unparseable manifest, or a program with no entry —
//! grants [`ProcessCaps::EMPTY`]: no program gets capabilities
//! from a manifest that does not verify. Grants are also always
//! intersected with the caller's ceiling (bootstrap/shell set, or
//! a parent's `child_caps`), so the manifest can only ever narrow
//! authority, never widen it past what the launcher already holds.
//!
//! Honest scope: the manifest and its hash are both embedded at
//! kernel build time, so this detects a corrupted or substituted
//! ramfs manifest relative to the kernel image that carries the
//! hash; it is not a signature and does not authenticate whoever
//! built the kernel. Updating the policy means updating the
//! manifest and the embedded hash together (a test pins them to
//! each other). Programs with no entry — e.g. an ELF copied into
//! writable `/tmp` — run with no capabilities.

use crate::ramfs::{BOOT_RAMFS, validate_path};
use crate::syscall::ProcessCaps;

/// Ramfs path of the policy manifest.
pub const CAP_POLICY_PATH: &[u8] = b"/etc/cap-policy";

/// The manifest embedded in the boot ramfs at [`CAP_POLICY_PATH`].
/// Least privilege for the shipped programs: only `spawn-parent`
/// (and the kernel-side `bootstrap`/`shell` identities) may spawn,
/// only programs that mutate `/tmp` get `fs-write`, and the
/// read-only `hello-elf`/`file-reader` get none.
pub const CAP_POLICY_MANIFEST: &[u8] = b"# Cellkernel per-program capability policy v1\n\
bootstrap spawn,fs-write\n\
shell spawn,fs-write\n\
/bin/hello-elf none\n\
/bin/spawn-parent spawn,fs-write\n\
/bin/spawn-child fs-write\n\
/bin/file-reader none\n\
/bin/fs-tool fs-write\n";

/// Embedded SHA-256 of [`CAP_POLICY_MANIFEST`], verified before
/// the manifest is parsed or applied. A unit test pins this to the
/// manifest bytes so the two cannot drift apart silently.
pub const CAP_POLICY_SHA256: [u8; 32] = [
    0x03, 0xa9, 0x20, 0x6d, 0x05, 0x3f, 0x82, 0x1b, 0xa4, 0x19, 0x9b, 0xe7, 0xf0, 0xb3, 0x78, 0xf5,
    0x2f, 0x42, 0x06, 0x84, 0x5e, 0xa9, 0x32, 0xd3, 0xe3, 0x84, 0xa3, 0x13, 0x13, 0x3c, 0x6d, 0xdc,
];

/// Maximum manifest size accepted.
pub const MAX_MANIFEST_BYTES: usize = 4096;
/// Maximum number of program entries.
pub const MAX_POLICY_ENTRIES: usize = 16;

/// Why a manifest was refused. Every variant is fail-closed: the
/// caller grants no capabilities at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CapPolicyError {
    /// SHA-256 of the manifest bytes does not match the embedded
    /// expected hash. Checked before any parsing.
    IntegrityMismatch,
    /// Manifest exceeds [`MAX_MANIFEST_BYTES`].
    TooLarge,
    /// Not printable ASCII lines ending in a final newline
    /// (NUL/CR/control/non-ASCII bytes, or truncated last line).
    Malformed,
    /// A line is not exactly `<program> <caps>` with a known
    /// program-id shape and known, non-duplicated capability names.
    InvalidEntry,
    /// The same program appears twice.
    DuplicateProgram,
    /// More than [`MAX_POLICY_ENTRIES`] entries.
    TooManyEntries,
    /// No entries at all (empty or comments only).
    Empty,
}

/// A parsed, verified policy: fixed-capacity program → caps table
/// borrowing the manifest bytes it was parsed from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CapPolicy<'a> {
    entries: [Option<(&'a [u8], ProcessCaps)>; MAX_POLICY_ENTRIES],
    count: usize,
}

impl<'a> CapPolicy<'a> {
    /// Number of program entries.
    pub const fn entry_count(&self) -> usize {
        self.count
    }

    /// The `index`-th entry in manifest order, for read-only
    /// surfaces (the shell `caps` command). Only ever available on
    /// a policy that already passed [`verify_and_parse`], so an
    /// unverified manifest's contents are never displayed as policy.
    pub fn entry_at(&self, index: usize) -> Option<(&'a [u8], ProcessCaps)> {
        self.entries.get(index).copied().flatten()
    }

    /// Capabilities the policy allows `program`, or `None` if the
    /// program has no entry (fail-closed: no entry, no caps).
    pub fn caps_for(&self, program: &[u8]) -> Option<ProcessCaps> {
        self.entries[..self.count]
            .iter()
            .find_map(|entry| match entry {
                Some((id, caps)) if *id == program => Some(*caps),
                _ => None,
            })
    }
}

/// Verify `manifest` against `expected_sha256`, and only then parse
/// it. The integrity check runs first: a tampered manifest is
/// refused as [`CapPolicyError::IntegrityMismatch`] without its
/// contents ever being interpreted as policy.
pub fn verify_and_parse<'a>(
    manifest: &'a [u8],
    expected_sha256: &[u8; 32],
) -> Result<CapPolicy<'a>, CapPolicyError> {
    if manifest.len() > MAX_MANIFEST_BYTES {
        return Err(CapPolicyError::TooLarge);
    }
    if !constant_time_eq(&sha256(manifest), expected_sha256) {
        return Err(CapPolicyError::IntegrityMismatch);
    }
    parse(manifest)
}

/// Parse a manifest (no integrity check; callers that apply policy
/// must go through [`verify_and_parse`] or [`granted_caps`]).
/// Fail-closed on any deviation from the documented format.
pub fn parse(manifest: &[u8]) -> Result<CapPolicy<'_>, CapPolicyError> {
    if manifest.len() > MAX_MANIFEST_BYTES {
        return Err(CapPolicyError::TooLarge);
    }
    if manifest.is_empty() || manifest[manifest.len() - 1] != b'\n' {
        return Err(CapPolicyError::Malformed);
    }
    if manifest
        .iter()
        .any(|&byte| byte != b'\n' && !(0x20..=0x7e).contains(&byte))
    {
        return Err(CapPolicyError::Malformed);
    }
    let mut policy = CapPolicy {
        entries: [None; MAX_POLICY_ENTRIES],
        count: 0,
    };
    for line in manifest[..manifest.len() - 1].split(|&byte| byte == b'\n') {
        if line.is_empty() || line[0] == b'#' {
            continue;
        }
        let mut fields = line.split(|&byte| byte == b' ');
        let (Some(program), Some(caps), None) = (fields.next(), fields.next(), fields.next())
        else {
            return Err(CapPolicyError::InvalidEntry);
        };
        if !valid_program_id(program) {
            return Err(CapPolicyError::InvalidEntry);
        }
        let caps = parse_caps(caps)?;
        if policy.caps_for(program).is_some() {
            return Err(CapPolicyError::DuplicateProgram);
        }
        if policy.count == MAX_POLICY_ENTRIES {
            return Err(CapPolicyError::TooManyEntries);
        }
        policy.entries[policy.count] = Some((program, caps));
        policy.count += 1;
    }
    if policy.count == 0 {
        return Err(CapPolicyError::Empty);
    }
    Ok(policy)
}

/// A program id is a kernel-side identity (`bootstrap`, `shell`) or
/// an embedded program path under `/bin/` (a well-formed ramfs
/// path). Anything else — relative paths, traversal, `/tmp`
/// programs, other directories — cannot be granted capabilities.
fn valid_program_id(program: &[u8]) -> bool {
    program == b"bootstrap"
        || program == b"shell"
        || (program.starts_with(b"/bin/") && validate_path(program).is_ok())
}

/// `none`, or a comma list of `spawn`/`fs-write`, each at most once.
fn parse_caps(field: &[u8]) -> Result<ProcessCaps, CapPolicyError> {
    if field == b"none" {
        return Ok(ProcessCaps::EMPTY);
    }
    let mut bits = ProcessCaps::EMPTY;
    for name in field.split(|&byte| byte == b',') {
        let cap = match name {
            b"spawn" => ProcessCaps::SPAWN,
            b"fs-write" => ProcessCaps::FS_WRITE,
            _ => return Err(CapPolicyError::InvalidEntry),
        };
        if bits.contains(cap) {
            return Err(CapPolicyError::InvalidEntry);
        }
        bits = ProcessCaps::from_bits(bits.bits() | cap.bits());
    }
    Ok(bits)
}

/// Capabilities to actually grant `program` under `ceiling`,
/// decided from an explicit manifest + expected hash (the pure
/// core of [`granted_caps`], so tampering is testable): integrity
/// mismatch, unparseable manifest, or no entry all yield
/// [`ProcessCaps::EMPTY`]; a verified entry is intersected with
/// `ceiling` so policy can only narrow authority.
pub fn granted_caps_from(
    manifest: &[u8],
    expected_sha256: &[u8; 32],
    program: &[u8],
    ceiling: ProcessCaps,
) -> ProcessCaps {
    match verify_and_parse(manifest, expected_sha256) {
        Ok(policy) => match policy.caps_for(program) {
            Some(caps) => ceiling.derive(caps),
            None => ProcessCaps::EMPTY,
        },
        Err(_) => ProcessCaps::EMPTY,
    }
}

/// Capabilities to grant `program` under `ceiling` from the boot
/// ramfs manifest at [`CAP_POLICY_PATH`], verified against the
/// embedded [`CAP_POLICY_SHA256`] on every grant. A missing or
/// tampered manifest grants nothing to anyone.
pub fn granted_caps(program: &[u8], ceiling: ProcessCaps) -> ProcessCaps {
    match BOOT_RAMFS.lookup(CAP_POLICY_PATH) {
        Ok(manifest) => granted_caps_from(manifest, &CAP_POLICY_SHA256, program, ceiling),
        Err(_) => ProcessCaps::EMPTY,
    }
}

/// The boot ramfs manifest at [`CAP_POLICY_PATH`], verified
/// against the embedded [`CAP_POLICY_SHA256`] and parsed, for
/// read-only surfaces (boot log, shell `caps`). On any error the
/// caller must present the refusal, never the manifest contents:
/// [`granted_caps`] grants nothing to any program in that state.
pub fn verified_policy() -> Result<CapPolicy<'static>, CapPolicyError> {
    let manifest = BOOT_RAMFS
        .lookup(CAP_POLICY_PATH)
        .map_err(|_| CapPolicyError::Empty)?;
    verify_and_parse(manifest, &CAP_POLICY_SHA256)
}

/// Boot-time integrity verdict for the serial log: the verified
/// entry count, or why the manifest was refused (in which case
/// [`granted_caps`] grants nothing to any program).
pub fn boot_policy_status() -> Result<usize, CapPolicyError> {
    verified_policy().map(|policy| policy.entry_count())
}

impl CapPolicyError {
    /// Short honest label for logs and the shell `caps` surface.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IntegrityMismatch => "integrity mismatch (sha256)",
            Self::TooLarge => "manifest too large",
            Self::Malformed => "manifest malformed",
            Self::InvalidEntry => "invalid policy entry",
            Self::DuplicateProgram => "duplicate program entry",
            Self::TooManyEntries => "too many policy entries",
            Self::Empty => "manifest missing or empty",
        }
    }
}

/// Constant-time equality for digest comparison (no early exit on
/// the first differing byte).
fn constant_time_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for index in 0..32 {
        diff |= a[index] ^ b[index];
    }
    diff == 0
}

/// SHA-256 (FIPS 180-4), implemented here because the kernel has
/// no crypto dependency. Pinned to the standard test vectors in
/// the unit tests below.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    // Padded length: data + 0x80 + zeros + 8-byte length, multiple of 64.
    let padded_len = (data.len() + 9).div_ceil(64) * 64;
    let mut block = [0u8; 64];
    for chunk_start in (0..padded_len).step_by(64) {
        for (index, byte) in block.iter_mut().enumerate() {
            let pos = chunk_start + index;
            *byte = if pos < data.len() {
                data[pos]
            } else if pos == data.len() {
                0x80
            } else if pos >= padded_len - 8 {
                (bit_len >> (8 * (padded_len - 1 - pos))) as u8
            } else {
                0
            };
        }
        let mut w = [0u32; 64];
        for index in 0..16 {
            w[index] = u32::from_be_bytes([
                block[index * 4],
                block[index * 4 + 1],
                block[index * 4 + 2],
                block[index * 4 + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = w[index - 15].rotate_right(7)
                ^ w[index - 15].rotate_right(18)
                ^ (w[index - 15] >> 3);
            let s1 = w[index - 2].rotate_right(17)
                ^ w[index - 2].rotate_right(19)
                ^ (w[index - 2] >> 10);
            w[index] = w[index - 16]
                .wrapping_add(s0)
                .wrapping_add(w[index - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h) = (
            state[0], state[1], state[2], state[3], state[4], state[5], state[6], state[7],
        );
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[index])
                .wrapping_add(w[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(value);
        }
    }
    let mut digest = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(digest: &[u8; 32]) -> [u8; 64] {
        let mut out = [0u8; 64];
        for (index, byte) in digest.iter().enumerate() {
            out[index * 2] = b"0123456789abcdef"[(byte >> 4) as usize];
            out[index * 2 + 1] = b"0123456789abcdef"[(byte & 0xf) as usize];
        }
        out
    }

    #[test]
    fn sha256_matches_standard_vectors() {
        assert_eq!(
            &hex(&sha256(b""))[..],
            b"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            &hex(&sha256(b"abc"))[..],
            b"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 56-byte vector: padding spills into a second block.
        assert_eq!(
            &hex(&sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            ))[..],
            b"248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn embedded_manifest_verifies_and_parses() {
        // The ramfs copy is the manifest constant, byte for byte.
        assert_eq!(
            BOOT_RAMFS.lookup(CAP_POLICY_PATH).unwrap(),
            CAP_POLICY_MANIFEST
        );
        // The embedded hash pins the manifest (drift fails here).
        assert_eq!(sha256(CAP_POLICY_MANIFEST), CAP_POLICY_SHA256);
        let policy = verify_and_parse(CAP_POLICY_MANIFEST, &CAP_POLICY_SHA256)
            .expect("shipped manifest must verify");
        assert_eq!(policy.entry_count(), 7);
        assert_eq!(boot_policy_status(), Ok(7));
        assert_eq!(policy.caps_for(b"bootstrap"), Some(ProcessCaps::ALL));
        assert_eq!(policy.caps_for(b"shell"), Some(ProcessCaps::ALL));
        assert_eq!(policy.caps_for(b"/bin/hello-elf"), Some(ProcessCaps::EMPTY));
        assert_eq!(
            policy.caps_for(b"/bin/spawn-parent"),
            Some(ProcessCaps::ALL)
        );
        assert_eq!(
            policy.caps_for(b"/bin/spawn-child"),
            Some(ProcessCaps::FS_WRITE)
        );
        assert_eq!(
            policy.caps_for(b"/bin/file-reader"),
            Some(ProcessCaps::EMPTY)
        );
        assert_eq!(
            policy.caps_for(b"/bin/fs-tool"),
            Some(ProcessCaps::FS_WRITE)
        );
        // No entry: no caps, even for plausible program paths.
        assert_eq!(policy.caps_for(b"/bin/nope"), None);
        assert_eq!(policy.caps_for(b"/tmp/fs-tool"), None);
    }

    #[test]
    fn tampered_manifest_is_rejected_and_grants_nothing() {
        // Flip one byte: hello-elf `none` -> `none` with a changed
        // letter, and separately an escalation edit that would give
        // file-reader spawn if it were ever parsed.
        let mut flipped = [0u8; 256];
        flipped[..CAP_POLICY_MANIFEST.len()].copy_from_slice(CAP_POLICY_MANIFEST);
        let flipped = &mut flipped[..CAP_POLICY_MANIFEST.len()];
        let pos = flipped.windows(4).position(|w| w == b"none").unwrap();
        flipped[pos] = b'N';
        assert_eq!(
            verify_and_parse(flipped, &CAP_POLICY_SHA256),
            Err(CapPolicyError::IntegrityMismatch)
        );
        let escalated: &[u8] = b"# Cellkernel per-program capability policy v1\n\
bootstrap spawn,fs-write\n\
shell spawn,fs-write\n\
/bin/hello-elf spawn,fs-write\n\
/bin/spawn-parent spawn,fs-write\n\
/bin/spawn-child fs-write\n\
/bin/file-reader spawn\n\
/bin/fs-tool fs-write\n";
        assert_eq!(
            verify_and_parse(escalated, &CAP_POLICY_SHA256),
            Err(CapPolicyError::IntegrityMismatch)
        );
        // Fail-closed grant: nobody gets anything from a tampered
        // manifest, whatever the ceiling.
        for program in [
            &b"bootstrap"[..],
            b"shell",
            b"/bin/spawn-parent",
            b"/bin/fs-tool",
        ] {
            assert_eq!(
                granted_caps_from(escalated, &CAP_POLICY_SHA256, program, ProcessCaps::ALL),
                ProcessCaps::EMPTY,
                "{program:?} must get no caps from a tampered manifest"
            );
        }
        // Truncation and a wrong expected hash are also refused.
        assert_eq!(
            verify_and_parse(
                &CAP_POLICY_MANIFEST[..CAP_POLICY_MANIFEST.len() - 1],
                &CAP_POLICY_SHA256
            ),
            Err(CapPolicyError::IntegrityMismatch)
        );
        assert_eq!(
            verify_and_parse(CAP_POLICY_MANIFEST, &[0u8; 32]),
            Err(CapPolicyError::IntegrityMismatch)
        );
    }

    #[test]
    fn valid_manifest_grants_are_intersected_with_ceiling() {
        // Policy narrows: hello-elf/file-reader get none even under
        // an all-caps ceiling; unknown programs get none.
        assert_eq!(
            granted_caps(b"/bin/hello-elf", ProcessCaps::ALL),
            ProcessCaps::EMPTY
        );
        assert_eq!(
            granted_caps(b"/bin/unknown", ProcessCaps::ALL),
            ProcessCaps::EMPTY
        );
        assert_eq!(
            granted_caps(b"/tmp/fs-tool", ProcessCaps::ALL),
            ProcessCaps::EMPTY
        );
        // Ceiling narrows: spawn-parent under a child ceiling loses
        // SPAWN; fs-tool under an empty ceiling gets nothing.
        assert_eq!(
            granted_caps(b"/bin/spawn-parent", ProcessCaps::ALL.child_caps()),
            ProcessCaps::FS_WRITE
        );
        assert_eq!(
            granted_caps(b"/bin/fs-tool", ProcessCaps::EMPTY),
            ProcessCaps::EMPTY
        );
        assert_eq!(
            granted_caps(b"/bin/spawn-child", ProcessCaps::ALL.child_caps()),
            ProcessCaps::FS_WRITE
        );
        assert_eq!(
            granted_caps(b"bootstrap", ProcessCaps::ALL),
            ProcessCaps::ALL
        );
        assert_eq!(granted_caps(b"shell", ProcessCaps::ALL), ProcessCaps::ALL);
    }

    #[test]
    fn parser_fails_closed_on_malformed_manifests() {
        // Each case is hash-valid for its own bytes (verify passes)
        // so the refusal is the parser's, not the integrity check's.
        for (manifest, error) in [
            (&b""[..], CapPolicyError::Malformed),
            (b"# only a comment\n", CapPolicyError::Empty),
            (b"/bin/x spawn", CapPolicyError::Malformed), // no final newline
            (b"/bin/x spawn\r\n", CapPolicyError::Malformed),
            (b"/bin/x root\n", CapPolicyError::InvalidEntry),
            (b"/bin/x spawn,spawn\n", CapPolicyError::InvalidEntry),
            (b"/bin/x none,spawn\n", CapPolicyError::InvalidEntry),
            (b"/bin/x \n", CapPolicyError::InvalidEntry),
            (b"/bin/x  spawn\n", CapPolicyError::InvalidEntry),
            (b"/bin/x spawn extra\n", CapPolicyError::InvalidEntry),
            (b"relative spawn\n", CapPolicyError::InvalidEntry),
            (b"/tmp/x spawn\n", CapPolicyError::InvalidEntry),
            (b"/etc/x spawn\n", CapPolicyError::InvalidEntry),
            (b"/bin/../etc/x spawn\n", CapPolicyError::InvalidEntry),
            (
                b"/bin/x spawn\n/bin/x fs-write\n",
                CapPolicyError::DuplicateProgram,
            ),
        ] {
            assert_eq!(
                verify_and_parse(manifest, &sha256(manifest)),
                Err(error),
                "manifest {manifest:?}"
            );
            assert_eq!(
                granted_caps_from(manifest, &sha256(manifest), b"/bin/x", ProcessCaps::ALL),
                ProcessCaps::EMPTY
            );
        }
        // A minimal valid manifest parses and grants exactly itself.
        let minimal: &[u8] = b"/bin/x fs-write\n";
        assert_eq!(
            granted_caps_from(minimal, &sha256(minimal), b"/bin/x", ProcessCaps::ALL),
            ProcessCaps::FS_WRITE
        );
    }
}
