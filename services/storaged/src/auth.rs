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
//! not yet cover network or cross-process transports. HMAC-SHA256 uses the same RustCrypto `hmac` and `sha2` crates as
//! `awe-securityd`; this boundary still requires supervisor-derived identity
//! and trusted key provisioning.

use crate::device::{SECTOR_SIZE, SectorIo};
use crate::service::{ServiceError, SupervisedStorageService};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use zeroize::Zeroize;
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
    /// The session is bound to a different trusted caller identity.
    ClientMismatch,
    /// Client identity zero is reserved and cannot own a session.
    InvalidClientId,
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
    /// Reserved header bytes must be zero in protocol version 1.
    NonZeroReserved,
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

type HmacSha256 = Hmac<Sha256>;

/// Use the audited RustCrypto HMAC/SHA-256 implementation shared by the
/// platform's security stack; this wrapper defines only the fixed output type.
#[cfg(test)]
fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

/// Verify a MAC using RustCrypto's constant-time tag verification.
fn verify_hmac_sha256(key: &[u8], data: &[u8], tag: &[u8; 32]) -> bool {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(data);
    mac.verify_slice(tag).is_ok()
}

/// An open authenticated session.
struct Session {
    id: u32,
    client_id: u64,
    key: [u8; 32],
    last_sequence: u64,
    consecutive_failures: usize,
    locked: bool,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

/// Result of one authenticated dispatch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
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

    /// Provision a session for a trusted, non-zero client identity.
    /// Zero keys are refused fail-closed; callers must not supply client IDs
    /// from untrusted request payloads.
    pub fn open_session(&mut self, client_id: u64, key: &[u8; 32]) -> Result<u32, AuthError> {
        if client_id == 0 {
            return Err(AuthError::InvalidClientId);
        }
        if key.iter().all(|b| *b == 0) {
            return Err(AuthError::ZeroKey);
        }
        let slot_index = self
            .sessions
            .iter()
            .position(Option::is_none)
            .ok_or(AuthError::SessionTableFull)?;
        let mut id = self.next_session_id;
        let mut unique = false;
        for _ in 0..=MAX_SESSIONS {
            if id != 0
                && !self
                    .sessions
                    .iter()
                    .any(|entry| matches!(entry, Some(session) if session.id == id))
            {
                unique = true;
                break;
            }
            id = id.wrapping_add(1).max(1);
        }
        if !unique {
            return Err(AuthError::SessionTableFull);
        }
        self.next_session_id = id.wrapping_add(1).max(1);
        self.sessions[slot_index] = Some(Session {
            id,
            client_id,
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
    /// `client_id` must come from a trusted kernel/supervisor caller context,
    /// never from an untrusted request field. The session is bound to that
    /// identity before the request MAC or storage operation is considered.
    /// `request` is the canonical encoding
    /// `version|opcode|reserved(2)|session(4)|sequence(8)|sector(8)|len(4)|payload(len)`,
    /// all multi-byte fields big-endian. `mac` is HMAC-SHA256 over the
    /// whole buffer under the session key. `read_out` receives read data
    /// and is ignored for write/flush.
    pub fn submit(
        &mut self,
        client_id: u64,
        request: &[u8],
        mac: &[u8; 32],
        read_out: &mut [u8],
    ) -> Result<DispatchOutcome, AuthError> {
        if client_id == 0 {
            return Err(AuthError::InvalidClientId);
        }
        if request.len() < HEADER_LEN {
            return Err(AuthError::TooShort);
        }
        if request[0] != PROTOCOL_VERSION {
            return Err(AuthError::BadVersion);
        }
        let opcode = request[1];
        let session_id = u32::from_be_bytes([request[4], request[5], request[6], request[7]]);
        let sequence = u64::from_be_bytes([
            request[8],
            request[9],
            request[10],
            request[11],
            request[12],
            request[13],
            request[14],
            request[15],
        ]);
        let sector = u64::from_be_bytes([
            request[16],
            request[17],
            request[18],
            request[19],
            request[20],
            request[21],
            request[22],
            request[23],
        ]);
        let len = u32::from_be_bytes([request[24], request[25], request[26], request[27]]) as usize;
        let body = &request[HEADER_LEN..];
        if request[2] != 0 || request[3] != 0 {
            return Err(AuthError::NonZeroReserved);
        }
        if request.len() > HEADER_LEN + MAX_PAYLOAD || len > MAX_PAYLOAD {
            return Err(AuthError::BadLength);
        }

        let (valid_mac, last_sequence) = match self
            .sessions
            .iter()
            .filter_map(Option::as_ref)
            .find(|sess| sess.id == session_id)
        {
            Some(sess) if sess.locked => return Err(AuthError::LockedOut),
            Some(sess) if sess.client_id != client_id => return Err(AuthError::ClientMismatch),
            Some(sess) => (
                verify_hmac_sha256(&sess.key, request, mac),
                sess.last_sequence,
            ),
            None => return Err(AuthError::UnknownSession),
        };
        if !valid_mac {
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
                if !body.is_empty() {
                    return Err(AuthError::BadLength);
                }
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
                if body.len() != len {
                    return Err(AuthError::BadLength);
                }
                if len == 0 || !len.is_multiple_of(SECTOR_SIZE) {
                    return Err(AuthError::UnalignedPayload);
                }
                if self.service.read_only() {
                    return Err(AuthError::ReadOnlyService);
                }
                self.service.write(owner, sector, body)?;
                DispatchOutcome {
                    opcode,
                    sequence,
                    sector,
                    payload_len: len,
                }
            }
            OP_FLUSH => {
                if len != 0 || !body.is_empty() || sector != 0 {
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

        if let Some(slot) = self.slot_of(session_id)
            && let Some(sess) = slot
        {
            sess.last_sequence = sequence;
            sess.consecutive_failures = 0;
        }
        Ok(outcome)
    }

    fn register_failure(&mut self, session_id: u32) {
        if let Some(slot) = self.slot_of(session_id)
            && let Some(sess) = slot
        {
            sess.consecutive_failures += 1;
            if sess.consecutive_failures >= MAX_CONSECUTIVE_FAILURES {
                sess.locked = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{
        DeviceCapabilities, DeviceError, ExclusivePartitionDevice, OwnerToken, PartitionBounds,
    };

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
        let service =
            SupervisedStorageService::new(handle, OWNER, 0x5354_4F52_564F_4C31).expect("service");
        AuthenticatedDispatcher::new(service)
    }

    /// Fixed-capacity canonical request builder for `no_std` tests.
    struct RequestBuf {
        data: [u8; HEADER_LEN + MAX_PAYLOAD],
        len: usize,
    }

    impl RequestBuf {
        fn new(opcode: u8, session: u32, sequence: u64, sector: u64, payload: &[u8]) -> Self {
            Self::with_len(opcode, session, sequence, sector, payload.len(), payload)
        }

        fn read(session: u32, sequence: u64, sector: u64, len: usize) -> Self {
            Self::with_len(OP_READ, session, sequence, sector, len, &[])
        }

        fn with_len(
            opcode: u8,
            session: u32,
            sequence: u64,
            sector: u64,
            declared_len: usize,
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
            buf.extend(&(declared_len as u32).to_be_bytes());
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
    fn zero_client_ids_are_refused() {
        let mut d = dispatcher();
        assert_eq!(d.open_session(0, &KEY), Err(AuthError::InvalidClientId));
        assert_eq!(
            d.submit(0, &[], &[0u8; 32], &mut []),
            Err(AuthError::InvalidClientId)
        );
        assert_eq!(d.open_sessions(), 0);
    }

    #[test]
    fn session_is_bound_to_client_identity() {
        let mut d = dispatcher();
        let sid = d.open_session(0x1122, &KEY).expect("session");
        let req = RequestBuf::new(OP_FLUSH, sid, 1, 0, &[]);
        let mac = sign(req.as_slice());
        assert_eq!(
            d.submit(0x3344, req.as_slice(), &mac, &mut []),
            Err(AuthError::ClientMismatch)
        );
        assert_eq!(d.locked_sessions(), 0);
        d.submit(0x1122, req.as_slice(), &mac, &mut [])
            .expect("the bound client remains authorized");
    }

    #[test]
    fn authenticated_roundtrip_writes_reads_and_flushes() {
        let mut d = dispatcher();
        let sid = d.open_session(1, &KEY).expect("session");
        assert_eq!(d.open_sessions(), 1);
        let mut payload = [0u8; SECTOR_SIZE];
        payload[..8].copy_from_slice(&0x5EED_u64.to_be_bytes());
        let req = RequestBuf::new(OP_WRITE, sid, 1, 3, &payload);
        d.submit(1, req.as_slice(), &sign(req.as_slice()), &mut [])
            .expect("authenticated write");
        let req = RequestBuf::read(sid, 2, 3, SECTOR_SIZE);
        let mut out = [0u8; SECTOR_SIZE];
        let outcome = d
            .submit(1, req.as_slice(), &sign(req.as_slice()), &mut out)
            .expect("read");
        assert_eq!(outcome.opcode, OP_READ);
        assert_eq!(outcome.sequence, 2);
        assert_eq!(outcome.sector, 3);
        assert_eq!(outcome.payload_len, SECTOR_SIZE);
        assert_eq!(&out[..8], &0x5EED_u64.to_be_bytes());
        let req = RequestBuf::new(OP_FLUSH, sid, 3, 0, &[]);
        d.submit(1, req.as_slice(), &sign(req.as_slice()), &mut [])
            .expect("flush");
    }

    #[test]
    fn wrong_key_mac_is_rejected() {
        let mut d = dispatcher();
        let sid = d.open_session(1, &KEY).expect("session");
        let req = RequestBuf::read(sid, 1, 0, SECTOR_SIZE);
        assert_eq!(
            d.submit(1, req.as_slice(), &[9u8; 32], &mut []),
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
            d.submit(1, &mutated[..req.as_slice().len()], &mac, &mut []),
            Err(AuthError::BadMac)
        );
    }

    #[test]
    fn replayed_and_reordered_sequences_are_rejected() {
        let mut d = dispatcher();
        let sid = d.open_session(1, &KEY).expect("session");
        let req = RequestBuf::new(OP_FLUSH, sid, 5, 0, &[]);
        let mac = sign(req.as_slice());
        d.submit(1, req.as_slice(), &mac, &mut []).expect("first");
        assert_eq!(
            d.submit(1, req.as_slice(), &mac, &mut []),
            Err(AuthError::ReplayedSequence)
        );
        let req = RequestBuf::new(OP_FLUSH, sid, 4, 0, &[]);
        assert_eq!(
            d.submit(1, req.as_slice(), &sign(req.as_slice()), &mut []),
            Err(AuthError::ReplayedSequence)
        );
        // A valid next sequence is still accepted after rejections that
        // did not lock the session.
        let req = RequestBuf::new(OP_FLUSH, sid, 6, 0, &[]);
        d.submit(1, req.as_slice(), &sign(req.as_slice()), &mut [])
            .expect("sequence 6 accepted");
    }

    #[test]
    fn unknown_session_is_rejected() {
        let mut d = dispatcher();
        let req = RequestBuf::new(OP_FLUSH, 999, 1, 0, &[]);
        assert_eq!(
            d.submit(1, req.as_slice(), &sign(req.as_slice()), &mut []),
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
                d.submit(1, req.as_slice(), &[1u8; 32], &mut []),
                Err(AuthError::BadMac)
            );
        }
        // Even a perfectly signed request is refused after lockout.
        let req = RequestBuf::new(OP_FLUSH, sid, 2, 0, &[]);
        assert_eq!(
            d.submit(1, req.as_slice(), &sign(req.as_slice()), &mut []),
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
            d.submit(1, req.as_slice(), &sign(req.as_slice()), &mut []),
            Err(AuthError::UnalignedPayload)
        );
        let req = RequestBuf::read(sid, 2, 0, SECTOR_SIZE);
        let mut small = [0u8; SECTOR_SIZE / 2];
        assert_eq!(
            d.submit(1, req.as_slice(), &sign(req.as_slice()), &mut small),
            Err(AuthError::ReadBufferMismatch)
        );
    }

    #[test]
    fn read_only_service_refuses_authenticated_writes() {
        let caps = DeviceCapabilities::READ.union(DeviceCapabilities::FLUSH);
        let handle = ExclusivePartitionDevice::new(FakeDevice::new(), bounds(), caps, OWNER)
            .expect("handle");
        let service =
            SupervisedStorageService::new(handle, OWNER, 0x5354_4F52_564F_4C31).expect("service");
        let mut d = AuthenticatedDispatcher::new(service);
        let sid = d.open_session(1, &KEY).expect("session");
        let req = RequestBuf::new(OP_WRITE, sid, 1, 0, &[0u8; SECTOR_SIZE]);
        assert_eq!(
            d.submit(1, req.as_slice(), &sign(req.as_slice()), &mut []),
            Err(AuthError::ReadOnlyService)
        );
        // Writes do not consume the sequence; reads still work.
        let req = RequestBuf::read(sid, 1, 0, SECTOR_SIZE);
        let mut out = [0u8; SECTOR_SIZE];
        d.submit(1, req.as_slice(), &sign(req.as_slice()), &mut out)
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
            d.submit(1, &bad_version, &mac, &mut []),
            Err(AuthError::BadVersion)
        );
        assert_eq!(d.submit(1, &[], &mac, &mut []), Err(AuthError::TooShort));
        // Declared length beyond the buffer is a BadLength refusal.
        let mut over = [0u8; HEADER_LEN];
        over.copy_from_slice(req.as_slice());
        over[24..28].copy_from_slice(&u32::MAX.to_be_bytes());
        let mac_over = sign(&over);
        assert_eq!(
            d.submit(1, &over, &mac_over, &mut []),
            Err(AuthError::BadLength)
        );
    }

    #[test]
    fn unsupported_opcode_is_rejected_without_state_change() {
        let mut d = dispatcher();
        let sid = d.open_session(1, &KEY).expect("session");
        let req = RequestBuf::new(0x7F, sid, 1, 0, &[]);
        assert_eq!(
            d.submit(1, req.as_slice(), &sign(req.as_slice()), &mut []),
            Err(AuthError::UnsupportedOpcode)
        );
        // Sequence 1 is still fresh for the next real request.
        let req = RequestBuf::new(OP_FLUSH, sid, 1, 0, &[]);
        d.submit(1, req.as_slice(), &sign(req.as_slice()), &mut [])
            .expect("flush after rejected opcode");
    }

    #[test]
    fn canonical_encoding_rejects_reserved_and_trailing_bytes() {
        let mut d = dispatcher();
        let sid = d.open_session(1, &KEY).expect("session");

        let req = RequestBuf::new(OP_FLUSH, sid, 1, 0, &[]);
        let mut reserved = [0u8; HEADER_LEN];
        reserved.copy_from_slice(req.as_slice());
        reserved[2] = 1;
        assert_eq!(
            d.submit(1, &reserved, &sign(&reserved), &mut []),
            Err(AuthError::NonZeroReserved)
        );

        let mut trailing = [0u8; HEADER_LEN + 1];
        trailing[..HEADER_LEN].copy_from_slice(req.as_slice());
        assert_eq!(
            d.submit(1, &trailing, &sign(&trailing), &mut []),
            Err(AuthError::BadLength)
        );

        let read_with_body = RequestBuf::with_len(OP_READ, sid, 1, 0, SECTOR_SIZE, &[0]);
        assert_eq!(
            d.submit(
                1,
                read_with_body.as_slice(),
                &sign(read_with_body.as_slice()),
                &mut [0u8; SECTOR_SIZE]
            ),
            Err(AuthError::BadLength)
        );
    }

    #[test]
    fn session_id_allocator_skips_active_ids_after_wrap() {
        let mut d = dispatcher();
        let first = d.open_session(1, &KEY).expect("first session");
        assert_eq!(first, 1);
        d.next_session_id = u32::MAX;
        let last = d.open_session(2, &KEY).expect("last id");
        assert_eq!(last, u32::MAX);
        let after_wrap = d.open_session(3, &KEY).expect("skip active id");
        assert_eq!(after_wrap, 2);
        assert_ne!(after_wrap, first);
        assert_ne!(after_wrap, last);
    }

    #[test]
    fn session_table_is_bounded_and_ids_stay_unique() {
        let mut d = dispatcher();
        let mut ids = [0u32; MAX_SESSIONS];
        for (i, id) in ids.iter_mut().enumerate() {
            *id = d.open_session(i as u64 + 1, &KEY).expect("session");
        }
        assert_eq!(d.open_session(99, &KEY), Err(AuthError::SessionTableFull));
        assert!(d.close_session(ids[0]));
        let replacement = d.open_session(99, &KEY).expect("reused slot");
        // Session ids never repeat within this dispatcher, even when a slot
        // is reused while the other original sessions remain active.
        assert!(!ids.contains(&replacement));
        assert_eq!(d.open_sessions(), MAX_SESSIONS);
        assert_eq!(d.open_session(100, &KEY), Err(AuthError::SessionTableFull));
        assert!(d.close_session(ids[1]));
        let fresh = d.open_session(100, &KEY).expect("second reused slot");
        assert!(!ids.contains(&fresh));
        assert_ne!(fresh, replacement);
    }
}
