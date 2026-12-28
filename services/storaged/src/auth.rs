//! Authenticated request boundary for the supervised storage service.
//!
//! This module closes the first half of the trusted-storaged-dispatch gate:
//! every request that reaches [`SupervisedStorageService`] through
//! [`AuthenticatedDispatcher`] must carry a valid HMAC-SHA256 tag over a
//! canonical request encoding, under a key held only inside the dispatcher,
//! with a strictly increasing per-session sequence number that rejects
//! replays and reordering. Repeated authentication failures lock the
//! session fail-closed.
//!
//! Honest limits: the dispatcher is still an in-process trusted component,
//! not yet a kernel/supervisor IPC endpoint. It authenticates request
//! content against session keys it was provisioned with; it does not yet
//! derive caller identity from kernel-owned process context, and it does
//! not yet cover network or cross-process transports. The SHA-256 and
//! HMAC implementations are dependency-free and compare tags in constant
//! time only; they are not hardened against other side channels.

use crate::device::{DeviceError, OwnerToken, SectorIo, SECTOR_SIZE};
use crate::service::{ServiceError, SupervisedStorageService};

/// Wire protocol version accepted by this dispatcher.
pub const PROTOCOL_VERSION: u8 = 1;
/// Bounded number of concurrent authenticated sessions.
pub const MAX_SESSIONS: usize = 8;
/// Consecutive authentication failures tolerated before a session locks.
pub const MAX_CONSECUTIVE_FAILURES: usize = 4;
/// Request opcodes.
pub const OP_READ: u8 = 1;
pub const OP_WRITE: u8 = 2;
pub const OP_FLUSH: u8 = 3;
/// Canonical header: version(1) opcode(1) reserved(2) session(4)
/// sequence(8) sector(8) len(4).
pub const HEADER_LEN: usize = 28;
/// Largest accepted request payload (8 sectors).
pub const MAX_PAYLOAD: usize = 8 * SECTOR_SIZE;

/// Authentication and canonical-encoding failures. Every variant is
/// fail-closed: no partial I/O is performed before the request is fully
/// authenticated and validated.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthError {
    /// The request buffer is shorter than the canonical header.
    TooShort,
    /// The request declares an unsupported protocol version.
    BadVersion,
    /// The declared payload length does not match the buffer.
    BadLength,
    /// The encoded session is not open.
    UnknownSession,
    /// The session is locked after repeated authentication failures.
    LockedOut,
    /// The HMAC tag does not match the canonical encoding.
    BadMac,
    /// The sequence number is not strictly greater than the last accepted.
    ReplayedSequence,
    /// The opcode is not one of READ/WRITE/FLUSH.
    UnsupportedOpcode,
    /// The payload length is not a whole number of sectors.
    UnalignedPayload,
    /// A read reply did not fit the caller-provided output buffer.
    ReadBufferMismatch,
    /// A write was attempted on a read-only service grant.
    ReadOnlyService,
    /// The session key was all-zero, which is refused fail-closed.
    ZeroKey,
    /// No session slot is free.
    SessionTableFull,
    /// The underlying supervised service refused the I/O.
    Service(ServiceError),
}

impl From<ServiceError> for AuthError {
    fn from(e: ServiceError) -> Self {
        AuthError::Service(e)
    }
}

/// SHA-256 (FIPS 180-4), dependency-free `no_std` implementation.
pub struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffered: usize,
    length_bits: u64,
}

impl Sha256 {
    pub const fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buffer: [0; 64],
            buffered: 0,
            length_bits: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.length_bits = self.length_bits.wrapping_add((data.len() as u64) * 8);
        if self.buffered > 0 {
            let take = core::cmp::min(64 - self.buffered, data.len());
            self.buffer[self.buffered..self.buffered + take].copy_from_slice(&data[..take]);
            self.buffered += take;
            data = &data[take..];
            if self.buffered == 64 {
                let block = self.buffer;
                Self::compress(&mut self.state, &block);
                self.buffered = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            Self::compress(&mut self.state, &block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffered = data.len();
        }
    }

    pub fn finish(mut self) -> [u8; 32] {
        let bits = self.length_bits;
        let rem = (self.buffered + 1) % 64;
        let zeros = if rem <= 56 { 56 - rem } else { 120 - rem };
        let mut pad = [0u8; 121];
        pad[0] = 0x80;
        self.update(&pad[..1 + zeros]);
        // `buffered` is now exactly 56.
        self.buffer[56..64].copy_from_slice(&bits.to_be_bytes());
        let block = self.buffer;
        Self::compress(&mut self.state, &block);
        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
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
        let mut w = [0u32; 64];
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        let rounds = [a, b, c, d, e, f, g, h];
        for (s, r) in state.iter_mut().zip(rounds.iter()) {
            *s = s.wrapping_add(*r);
        }
    }
}

/// HMAC-SHA256 (RFC 2104) over a single message with a key of any length
/// up to the 64-byte block size (longer keys must be pre-hashed).
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    debug_assert!(key.len() <= 64, "pre-hash keys longer than 64 bytes");
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for (i, k) in key.iter().enumerate() {
        ipad[i] ^= k;
        opad[i] ^= k;
    }
    let mut inner = Sha256::new();
    inner.update(&ipad);
    inner.update(message);
    let inner_tag = inner.finish();
    let mut outer = Sha256::new();
    outer.update(&opad);
    outer.update(&inner_tag);
    outer.finish()
}

/// Constant-time comparison of two 32-byte tags.
fn ct_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// An open authenticated session.
struct Session {
    id: u32,
    _client_id: u64,
    key: [u8; 32],
    last_sequence: u64,
    consecutive_failures: usize,
    locked: bool,
}

/// Result of one authenticated dispatch.
#[derive(Clone, Copy, Debug)]
pub struct DispatchOutcome {
    pub opcode: u8,
    pub sequence: u64,
    /// Sector the request targeted (read/write only, zero for flush).
    pub sector: u64,
    /// Payload length for read/write; always zero for flush.
    pub payload_len: usize,
}

/// The trusted authenticated boundary in front of the supervised storage
/// service. Session keys live only inside this type; requests are accepted
/// only with a valid tag, a fresh strictly-increasing sequence and an
/// unlocked session, and every I/O still passes the supervised service's
/// owner/capability/bounds checks.
pub struct AuthenticatedDispatcher<S: SectorIo> {
    service: SupervisedStorageService<S>,
    sessions: [Option<Session>; MAX_SESSIONS],
    next_session_id: u32,
}

impl<S: SectorIo> AuthenticatedDispatcher<S> {
    /// Wrap the supervised service.
    pub fn new(service: SupervisedStorageService<S>) -> Self {
        Self {
            service,
            sessions: [const { None }; MAX_SESSIONS],
            next_session_id: 1,
        }
    }

    /// Provision a new session. Zero keys are refused fail-closed.
    pub fn open_session(&mut self, client_id: u64, key: &[u8; 32]) -> Result<u32, AuthError> {
        if key.iter().all(|b| *b == 0) {
            return Err(AuthError::ZeroKey);
        }
        let slot = self
            .sessions
            .iter_mut()
            .find(|s| s.is_none())
            .ok_or(AuthError::SessionTableFull)?;
        let id = self.next_session_id;
        self.next_session_id = self.next_session_id.wrapping_add(1).max(1);
        *slot = Some(Session {
            id,
            _client_id,
            key: *key,
            last_sequence: 0,
            consecutive_failures: 0,
            locked: false,
        });
        Ok(id)
    }

    /// Close a session; returns false when the session is unknown.
    pub fn close_session(&mut self, session_id: u32) -> bool {
        match self.slot_of(session_id) {
            Some(slot) => {
                *slot = None;
                true
            }
            None => false,
        }
    }

    /// Open (including locked) session count.
    pub fn open_sessions(&self) -> usize {
        self.sessions.iter().filter(|s| s.is_some()).count()
    }

    /// Locked sessions stay in the table until explicitly closed.
    pub fn locked_sessions(&self) -> usize {
        self.sessions
            .iter()
            .filter(|s| matches!(s, Some(sess) if sess.locked))
            .count()
    }

    pub const fn service(&self) -> &SupervisedStorageService<S> {
        &self.service
    }

    /// Consume the dispatcher and hand the supervised service back.
    pub fn into_service(self) -> SupervisedStorageService<S> {
        self.service
    }

    fn slot_of(&mut self, session_id: u32) -> Option<&mut Option<Session>> {
        self.sessions
            .iter_mut()
            .find(|s| matches!(s, Some(sess) if sess.id == session_id))
    }

    /// Authenticate and dispatch one canonical request.
    ///
    /// `request` is the canonical encoding
    /// `version|opcode|reserved(2)|session(4)|sequence(8)|sector(8)|len(4)|payload(len)`,
    /// all multi-byte fields big-endian. `mac` is HMAC-SHA256 over the
    /// whole buffer under the session key. `read_out` receives read data
    /// and is ignored for write/flush.
    pub fn submit(
        &mut self,
        request: &[u8],
        mac: &[u8; 32],
        read_out: &mut [u8],
    ) -> Result<DispatchOutcome, AuthError> {
        if request.len() < HEADER_LEN {
            return Err(AuthError::TooShort);
        }
        if request[0] != PROTOCOL_VERSION {
            return Err(AuthError::BadVersion);
        }
        let opcode = request[1];
        let session_id =
            u32::from_be_bytes([request[4], request[5], request[6], request[7]]);
        let sequence = u64::from_be_bytes([
            request[8], request[9], request[10], request[11], request[12], request[13],
            request[14], request[15],
        ]);
        let sector = u64::from_be_bytes([
            request[16], request[17], request[18], request[19], request[20], request[21],
            request[22], request[23],
        ]);
        let len =
            u32::from_be_bytes([request[24], request[25], request[26], request[27]]) as usize;
        let payload = request[HEADER_LEN..]
            .get(..len)
            .ok_or(AuthError::BadLength)?;

        let (key, last_sequence) = match self.slot_of(session_id) {
            Some(slot) => match slot {
                Some(sess) if !sess.locked => (sess.key, sess.last_sequence),
                Some(_) => return Err(AuthError::LockedOut),
                None => return Err(AuthError::UnknownSession),
            },
            None => return Err(AuthError::UnknownSession),
        };

        let expected = hmac_sha256(&key, request);
        if !ct_eq(&expected, mac) {
            self.register_failure(session_id);
            return Err(AuthError::BadMac);
        }
        if sequence == 0 || sequence <= last_sequence {
            self.register_failure(session_id);
            return Err(AuthError::ReplayedSequence);
        }

        let owner = self.service.owner();
        let outcome = match opcode {
            OP_READ => {
                if len == 0 || !len.is_multiple_of(SECTOR_SIZE) {
                    return Err(AuthError::UnalignedPayload);
                }
                if len != read_out.len() {
                    return Err(AuthError::ReadBufferMismatch);
                }
                self.service.read(owner, sector, read_out)?;
                DispatchOutcome {
                    opcode,
                    sequence,
                    sector,
                    payload_len: len,
                }
            }
            OP_WRITE => {
                if len == 0 || !len.is_multiple_of(SECTOR_SIZE) {
                    return Err(AuthError::UnalignedPayload);
                }
                if self.service.read_only() {
                    return Err(AuthError::ReadOnlyService);
                }
                self.service.write(owner, sector, payload)?;
                DispatchOutcome {
                    opcode,
                    sequence,
                    sector,
                    payload_len: len,
                }
            }
            OP_FLUSH => {
                if len != 0 {
                    return Err(AuthError::BadLength);
                }
                self.service.flush(owner)?;
                DispatchOutcome {
                    opcode,
                    sequence,
                    sector: 0,
                    payload_len: 0,
                }
            }
            _ => return Err(AuthError::UnsupportedOpcode),
        };

        if let Some(slot) = self.slot_of(session_id) {
            if let Some(sess) = slot {
                sess.last_sequence = sequence;
                sess.consecutive_failures = 0;
            }
        }
        Ok(outcome)
    }

    fn register_failure(&mut self, session_id: u32) {
        if let Some(slot) = self.slot_of(session_id) {
            if let Some(sess) = slot {
                sess.consecutive_failures += 1;
                if sess.consecutive_failures >= MAX_CONSECUTIVE_FAILURES {
                    sess.locked = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{DeviceCapabilities, ExclusivePartitionDevice, PartitionBounds};

    struct FakeDevice {
        data: [u8; 64 * SECTOR_SIZE],
    }

    impl FakeDevice {
        fn new() -> Self {
            Self {
                data: [0u8; 64 * SECTOR_SIZE],
            }
        }
    }

    impl SectorIo for FakeDevice {
        fn capacity_sectors(&self) -> u64 {
            64
        }

        fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), DeviceError> {
            if out.is_empty()
                || !out.len().is_multiple_of(SECTOR_SIZE)
                || sector * SECTOR_SIZE as u64 + out.len() as u64 > self.data.len() as u64
            {
                return Err(DeviceError::OutOfBounds);
            }
            let base = sector as usize * SECTOR_SIZE;
            out.copy_from_slice(&self.data[base..base + out.len()]);
            Ok(())
        }

        fn write_sectors(&mut self, sector: u64, data: &[u8]) -> Result<(), DeviceError> {
            if data.is_empty()
                || !data.len().is_multiple_of(SECTOR_SIZE)
                || sector * SECTOR_SIZE as u64 + data.len() as u64 > self.data.len() as u64
            {
                return Err(DeviceError::OutOfBounds);
            }
            let base = sector as usize * SECTOR_SIZE;
            self.data[base..base + data.len()].copy_from_slice(data);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), DeviceError> {
            Ok(())
        }
    }

    const OWNER: OwnerToken = OwnerToken::new(0xA1E0);
    const KEY: [u8; 32] = [7u8; 32];

    fn full_caps() -> DeviceCapabilities {
        DeviceCapabilities::READ
            .union(DeviceCapabilities::WRITE)
            .union(DeviceCapabilities::FLUSH)
    }

    fn bounds() -> PartitionBounds {
        PartitionBounds::new(8, 32, 64).expect("bounds")
    }

    fn dispatcher() -> AuthenticatedDispatcher<FakeDevice> {
        let handle = ExclusivePartitionDevice::new(FakeDevice::new(), bounds(), full_caps(), OWNER)
            .expect("handle");
        let service = SupervisedStorageService::new(handle, OWNER, 0x5354_4F52_564F_4C31)
            .expect("service");
        AuthenticatedDispatcher::new(service)
    }

    /// Fixed-capacity canonical request builder for `no_std` tests.
    struct RequestBuf {
        data: [u8; HEADER_LEN + MAX_PAYLOAD],
        len: usize,
    }

    impl RequestBuf {
        fn new(
            opcode: u8,
            session: u32,
            sequence: u64,
            sector: u64,
            payload: &[u8],
        ) -> Self {
            let mut buf = Self {
                data: [0; HEADER_LEN + MAX_PAYLOAD],
                len: 0,
            };
            buf.push(PROTOCOL_VERSION);
            buf.push(opcode);
            buf.push(0);
            buf.push(0);
            buf.extend(&session.to_be_bytes());
            buf.extend(&sequence.to_be_bytes());
            buf.extend(&sector.to_be_bytes());
            buf.extend(&(payload.len() as u32).to_be_bytes());
            buf.extend(payload);
            buf
        }

        fn push(&mut self, b: u8) {
            self.data[self.len] = b;
            self.len += 1;
        }

        fn extend(&mut self, bytes: &[u8]) {
            for b in bytes {
                self.push(*b);
            }
        }

        fn as_slice(&self) -> &[u8] {
            &self.data[..self.len]
        }
    }

    fn sign(request: &[u8]) -> [u8; 32] {
        hmac_sha256(&KEY, request)
    }

    fn hex(bytes: &[u8]) -> [u8; 64] {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut out = [0u8; 64];
        for (i, b) in bytes.iter().enumerate() {
            out[i * 2] = DIGITS[(b >> 4) as usize];
            out[i * 2 + 1] = DIGITS[(b & 0xF) as usize];
        }
        out
    }

    fn assert_hex(value: [u8; 32], expected: &str) {
        let encoded = hex(&value);
        let expected_bytes = expected.as_bytes();
        assert_eq!(&encoded[..], expected_bytes, "digest mismatch");
    }

    #[test]
    fn sha256_matches_fips_vectors() {
        let mut h = Sha256::new();
        h.update(b"abc");
        assert_hex(
            h.finish(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        );
        let mut h = Sha256::new();
        h.update(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq");
        assert_hex(
            h.finish(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        );
        // Empty message covers the buffered == 0 padding path.
        let mut h = Sha256::new();
        assert_hex(
            h.finish(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        );
        // Official two-block FIPS vector crossing several absorption
        // boundaries (127 bytes: two full message blocks plus padding).
        let mut h = Sha256::new();
        h.update(b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu");
        assert_hex(
            h.finish(),
            "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1",
        );
    }

    #[test]
    fn incremental_update_matches_one_shot() {
        let message = [0xA5u8; 300];
        for chunk in [1usize, 7, 63, 64, 65, 128, 300] {
            let mut h = Sha256::new();
            for piece in message.chunks(chunk) {
                h.update(piece);
            }
            let mut reference = Sha256::new();
            reference.update(&message);
            assert_eq!(h.finish(), reference.finish(), "chunk {chunk}");
        }
    }

    #[test]
    fn hmac_matches_rfc4231_case1_and_case2() {
        assert_hex(
            hmac_sha256(&[0x0b; 20], b"Hi There"),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7",
        );
        assert_hex(
            hmac_sha256(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
        );
    }

    #[test]
    fn zero_key_sessions_are_refused() {
        let mut d = dispatcher();
        assert_eq!(d.open_session(1, &[0u8; 32]), Err(AuthError::ZeroKey));
        assert_eq!(d.open_sessions(), 0);
    }

    #[test]
    fn authenticated_roundtrip_writes_reads_and_flushes() {
        let mut d = dispatcher();
        let sid = d.open_session(0x1122, &KEY).expect("session");
        assert_eq!(d.open_sessions(), 1);
        let mut payload = [0u8; SECTOR_SIZE];
        payload[..8].copy_from_slice(&0x5EED_u64.to_be_bytes());
        let req = RequestBuf::new(OP_WRITE, sid, 1, 3, &payload);
        d.submit(req.as_slice(), &sign(req.as_slice()), &mut [])
            .expect("authenticated write");
        let req = RequestBuf::new(OP_READ, sid, 2, 3, &[]);
        let mut out = [0u8; SECTOR_SIZE];
        let outcome = d
            .submit(req.as_slice(), &sign(req.as_slice()), &mut out)
            .expect("read");
        assert_eq!(outcome.opcode, OP_READ);
        assert_eq!(outcome.sequence, 2);
        assert_eq!(outcome.sector, 3);
        assert_eq!(outcome.payload_len, SECTOR_SIZE);
        assert_eq!(&out[..8], &0x5EED_u64.to_be_bytes());
        let req = RequestBuf::new(OP_FLUSH, sid, 3, 0, &[]);
        d.submit(req.as_slice(), &sign(req.as_slice()), &mut [])
            .expect("flush");
    }

    #[test]
    fn wrong_key_mac_is_rejected() {
        let mut d = dispatcher();
        let sid = d.open_session(1, &KEY).expect("session");
        let req = RequestBuf::new(OP_READ, sid, 1, 0, &[]);
        assert_eq!(
            d.submit(req.as_slice(), &[9u8; 32], &mut []),
            Err(AuthError::BadMac)
        );
    }

    #[test]
    fn tampered_request_is_rejected() {
        let mut d = dispatcher();
        let sid = d.open_session(1, &KEY).expect("session");
        let req = RequestBuf::new(OP_WRITE, sid, 1, 2, &[0xAB; SECTOR_SIZE]);
        let mac = sign(req.as_slice());
        let mut mutated = [0u8; HEADER_LEN + SECTOR_SIZE];
        mutated[..req.as_slice().len()].copy_from_slice(req.as_slice());
        let last = req.as_slice().len() - 1;
        mutated[last] ^= 1;
        assert_eq!(
            d.submit(&mutated[..req.as_slice().len()], &mac, &mut []),
            Err(AuthError::BadMac)
        );
    }

    #[test]
    fn replayed_and_reordered_sequences_are_rejected() {
        let mut d = dispatcher();
        let sid = d.open_session(1, &KEY).expect("session");
        let req = RequestBuf::new(OP_FLUSH, sid, 5, 0, &[]);
        let mac = sign(req.as_slice());
        d.submit(req.as_slice(), &mac, &mut []).expect("first");
        assert_eq!(
            d.submit(req.as_slice(), &mac, &mut []),
            Err(AuthError::ReplayedSequence)
        );
        let req = RequestBuf::new(OP_FLUSH, sid, 4, 0, &[]);
        assert_eq!(
            d.submit(req.as_slice(), &sign(req.as_slice()), &mut []),
            Err(AuthError::ReplayedSequence)
        );
        // A valid next sequence is still accepted after rejections that
        // did not lock the session.
        let req = RequestBuf::new(OP_FLUSH, sid, 6, 0, &[]);
        d.submit(req.as_slice(), &sign(req.as_slice()), &mut [])
            .expect("sequence 6 accepted");
    }

    #[test]
    fn unknown_session_is_rejected() {
        let mut d = dispatcher();
        let req = RequestBuf::new(OP_FLUSH, 999, 1, 0, &[]);
        assert_eq!(
            d.submit(req.as_slice(), &sign(req.as_slice()), &mut []),
            Err(AuthError::UnknownSession)
        );
    }

    #[test]
    fn repeated_failures_lock_the_session_fail_closed() {
        let mut d = dispatcher();
        let sid = d.open_session(1, &KEY).expect("session");
        let req = RequestBuf::new(OP_FLUSH, sid, 1, 0, &[]);
        for i in 0..MAX_CONSECUTIVE_FAILURES {
            let _ = i;
            assert_eq!(
                d.submit(req.as_slice(), &[1u8; 32], &mut []),
                Err(AuthError::BadMac)
            );
        }
        // Even a perfectly signed request is refused after lockout.
        let req = RequestBuf::new(OP_FLUSH, sid, 2, 0, &[]);
        assert_eq!(
            d.submit(req.as_slice(), &sign(req.as_slice()), &mut []),
            Err(AuthError::LockedOut)
        );
        assert_eq!(d.locked_sessions(), 1);
        assert_eq!(d.open_sessions(), 1);
        assert!(d.close_session(sid));
        assert!(!d.close_session(sid));
        assert_eq!(d.open_sessions(), 0);
    }

    #[test]
    fn unaligned_and_mismatched_payloads_are_rejected() {
        let mut d = dispatcher();
        let sid = d.open_session(1, &KEY).expect("session");
        let req = RequestBuf::new(OP_WRITE, sid, 1, 0, &[0u8; 100]);
        assert_eq!(
            d.submit(req.as_slice(), &sign(req.as_slice()), &mut []),
            Err(AuthError::UnalignedPayload)
        );
        let req = RequestBuf::new(OP_READ, sid, 2, 0, &[]);
        let mut small = [0u8; SECTOR_SIZE];
        assert_eq!(
            d.submit(req.as_slice(), &sign(req.as_slice()), &mut small),
            Err(AuthError::ReadBufferMismatch)
        );
    }

    #[test]
    fn read_only_service_refuses_authenticated_writes() {
        let caps = DeviceCapabilities::READ.union(DeviceCapabilities::FLUSH);
        let handle = ExclusivePartitionDevice::new(FakeDevice::new(), bounds(), caps, OWNER)
            .expect("handle");
        let service = SupervisedStorageService::new(handle, OWNER, 0x5354_4F52_564F_4C31)
            .expect("service");
        let mut d = AuthenticatedDispatcher::new(service);
        let sid = d.open_session(1, &KEY).expect("session");
        let req = RequestBuf::new(OP_WRITE, sid, 1, 0, &[0u8; SECTOR_SIZE]);
        assert_eq!(
            d.submit(req.as_slice(), &sign(req.as_slice()), &mut []),
            Err(AuthError::ReadOnlyService)
        );
        // Writes do not consume the sequence; reads still work.
        let req = RequestBuf::new(OP_READ, sid, 1, 0, &[]);
        let mut out = [0u8; SECTOR_SIZE];
        d.submit(req.as_slice(), &sign(req.as_slice()), &mut out)
            .expect("read ok");
    }

    #[test]
    fn bad_version_short_and_oversized_requests_are_rejected() {
        let mut d = dispatcher();
        let sid = d.open_session(1, &KEY).expect("session");
        let req = RequestBuf::new(OP_FLUSH, sid, 1, 0, &[]);
        let mac = sign(req.as_slice());
        let mut bad_version = [0u8; HEADER_LEN];
        bad_version.copy_from_slice(req.as_slice());
        bad_version[0] = 99;
        assert_eq!(
            d.submit(&bad_version, &mac, &mut []),
            Err(AuthError::BadVersion)
        );
        assert_eq!(d.submit(&[], &mac, &mut []), Err(AuthError::TooShort));
        // Declared length beyond the buffer is a BadLength refusal.
        let mut over = [0u8; HEADER_LEN];
        over.copy_from_slice(req.as_slice());
        over[24..28].copy_from_slice(&u32::MAX.to_be_bytes());
        let mac_over = sign(&over);
        assert_eq!(
            d.submit(&over, &mac_over, &mut []),
            Err(AuthError::BadLength)
        );
    }

    #[test]
    fn unsupported_opcode_is_rejected_without_state_change() {
        let mut d = dispatcher();
        let sid = d.open_session(1, &KEY).expect("session");
        let req = RequestBuf::new(0x7F, sid, 1, 0, &[]);
        assert_eq!(
            d.submit(req.as_slice(), &sign(req.as_slice()), &mut []),
            Err(AuthError::UnsupportedOpcode)
        );
        // Sequence 1 is still fresh for the next real request.
        let req = RequestBuf::new(OP_FLUSH, sid, 1, 0, &[]);
        d.submit(req.as_slice(), &sign(req.as_slice()), &mut [])
            .expect("flush after rejected opcode");
    }

    #[test]
    fn session_table_is_bounded_and_ids_stay_unique() {
        let mut d = dispatcher();
        let mut ids = [0u32; MAX_SESSIONS];
        for (i, id) in ids.iter_mut().enumerate() {
            *id = d.open_session(i as u64, &KEY).expect("session");
        }
        assert_eq!(d.open_session(99, &KEY), Err(AuthError::SessionTableFull));
        assert!(d.close_session(ids[0]));
        assert!(d.open_session(99, &KEY).is_ok());
        // Session ids never repeat within this dispatcher.
        let fresh = d.open_session(100, &KEY).expect("reused slot");
        assert!(!ids.contains(&fresh));
    }
}
