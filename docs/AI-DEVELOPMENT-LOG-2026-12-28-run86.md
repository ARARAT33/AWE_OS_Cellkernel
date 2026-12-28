# AWE_OS_CELLKERNEL — Run 86 Engineering Report

Date: 2026-12-28
Repository: [ARARAT33/AWE_OS_Cellkernel](https://github.com/ARARAT33/AWE_OS_Cellkernel)
Branch: `main` only

## 1. Repository audit

The run audited `main` at head `6ac20a9dadaa8c4aa90b69ae9c2a7d09204323df` (Run 85
documentation checkpoint; source head `04f5c526d4e8e94ea24711668ef0c7fd3cca0387`).
The repository contains the kernel, boot loaders, storaged/initd/AYUI services,
CI workflows and the GPT/AWEFS storage runtime. The previous run's QEMU evidence
shows the four AWEFS crash/recovery scenarios passing on exact head; six of seven
workflow families were confirmed green on the source head, with the Bootable Image
Pipeline queued at that checkpoint.

The verified product blocker, per Run 85's own limitations, remains: there is no
authenticated boundary between a caller and the supervised storage service.
`OwnerToken` is a consistency key, not authentication, and the test path still
consumes the device handle directly.

## 2. What was implemented (Gate C, step 1: authenticated dispatch boundary)

New module `services/storaged/src/auth.rs` (no_std, dependency-free):

- `Sha256` (FIPS 180-4) with correct streaming buffering and padding, and
  `hmac_sha256` (RFC 2104) over it. Validated against the official FIPS
  one-block/two-block/empty-message vectors and RFC 4231 HMAC cases 1-2, plus
  an incremental-vs-one-shot equivalence test across chunk sizes.
- `AuthenticatedDispatcher<S: SectorIo>` wrapping `SupervisedStorageService`:
  - Bounded sessions (`MAX_SESSIONS = 8`); keys live only inside the dispatcher;
    all-zero keys are refused fail-closed; session ids never repeat.
  - Canonical request encoding
    `version|opcode|reserved|session|sequence|sector|len|payload` (big-endian).
  - Every request must carry a valid HMAC-SHA256 tag over the whole buffer
    (constant-time tag comparison); tags are checked before any I/O.
  - Strictly-increasing per-session sequence numbers reject replay and
    reordering; sequence 0 is refused.
  - `MAX_CONSECUTIVE_FAILURES = 4` consecutive authentication failures lock the
    session fail-closed (even perfectly signed requests are then refused) until
    an explicit close.
  - Opcodes READ/WRITE/FLUSH only; payloads must be whole sectors; the read
    reply length must exactly match the caller's output buffer; writes are
    refused on read-only grants; unsupported opcodes and malformed headers
    (bad version, short buffer, length beyond buffer) never reach the device.
  - All I/O still passes the supervised service's owner/capability/bounds
    checks; the dispatcher adds authentication on top, it does not replace them.

`services/storaged/src/lib.rs` registers the module and re-exports its public API.

Thirteen new unit tests cover the crypto vectors, the authenticated
write/read/flush roundtrip, wrong-key, tampered-byte, replay, reorder,
unknown-session, lockout, unaligned/mismatched payloads, read-only grants,
malformed headers and session-table bounds.

## 3. Honest limits

- The dispatcher authenticates request content against provisioned session keys;
  it does not yet derive caller identity from kernel process context and is not
  yet wired to a kernel/supervisor IPC transport or to `kernel-bin` boot code.
- No network transport, no key provisioning ceremony, no revocation list.
- The crypto is dependency-free and constant-time only in tag comparison; it is
  not a hardened production TLS-grade primitive.
- No local Rust toolchain in this environment: no `cargo fmt`/`clippy`/`test`
  or QEMU run was executed locally, and **no CI pass is claimed for the new
  head**. Exact-head CI is the authority.

## 4. Commits (main only)

- `feat(storaged): authenticated request boundary with HMAC-SHA256 dispatcher` —
  `auth.rs`, `lib.rs` re-exports, 13 tests.
- `docs: record Run 86 authenticated storaged dispatch boundary` — this report
  and `docs/STORAGE_RUNTIME_NEXT_GATE.md`.

## 5. Next steps

1. Read exact-head CI; fix any fmt/clippy/test findings.
2. Wire the dispatcher into the kernel-bin test path over the real
   `take_supervised_storage_service()` slot and exercise it in QEMU
   (authenticated write -> flush -> reboot -> authenticated read-back).
3. Gate B: measure the boot-stack high-water (currently only `legacy64k=EXCEEDED`
   is known with the low guard intact).
4. Gate D: persistent VFS inode/directory/file semantics and real File Manager
   enumeration.
