# AWE_OS_CELLKERNEL — Run 87 Engineering Report

Date: 2026-12-29
Repository: [ARARAT33/AWE_OS_Cellkernel](https://github.com/ARARAT33/AWE_OS_Cellkernel)
Branch: `main` only

## 1. Starting state and diagnosis

- Starting documentation head: `0f257eafd2af2b5b6762a6ec096b104ce18e47e0`.
- Starting source commit: `abfb5b878e3fc84d8402458610fefbe363effdf1`.
- The Run 86 source added `services/storaged/src/auth.rs`, but exact-head CI logs showed `error[E0425]` at `auth.rs:281`: the session initializer used `_client_id` although the function parameter was named `client_id`. The same compile error broke the CI Pipeline and Multi-Architecture build; subsequent exact-head runs also failed or were cancelled during the same compile gate.
- The source also had an untested read-wire mismatch: the request builder encoded zero payload length for READ, while the dispatcher required a non-zero length and compared it to the output buffer. The read round-trip and mismatch tests therefore could not pass after compilation was repaired.
- The dispatcher duplicated a handwritten SHA-256/HMAC implementation even though the repository already has the RustCrypto-backed `awe-securityd` HMAC-SHA256 primitive. This conflicted with the repository's own CELLNET architecture rule that cryptographic primitives live in the Security Cell.

## 2. Implemented source repair

Source commit: `f72727c68782271b951730e18becb4076a9f99af`.

Changed files:

- `services/storaged/src/auth.rs`
- `services/storaged/Cargo.toml`
- `Cargo.lock`

Changes:

1. Fixed the session initializer to store the supplied client label as `_client_id: client_id`.
2. Removed the duplicate handwritten SHA-256/HMAC code and reused `awe_securityd::hmac_sha256`, backed by the existing RustCrypto `hmac` and `sha2` crates.
3. Added `zeroize` and clear each session key when its session is closed or dropped.
4. Made READ request semantics explicit: the header length is the requested transfer length, while the request body must be empty. WRITE requires an exact body/declared-length match. FLUSH requires zero length, an empty body and sector zero.
5. Reject non-zero reserved header bytes, oversized requests, oversized declared lengths and non-canonical trailing bodies before device I/O.
6. Prevent session-ID reuse when the 32-bit allocator wraps while older sessions remain open.
7. Added regression tests for canonical header/body validation and session-ID wraparound; retained RFC 4231 HMAC vectors and the existing authentication/permission/replay tests.

## 3. Acceptance criteria

The new source head must pass:

- `cargo check --workspace --all-targets`
- `cargo test --workspace`
- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets -- -D warnings` with the repository's documented lint allowances
- x86_64 kernel and UEFI loader builds
- Bootable Image Pipeline and QEMU VirtIO Runtime
- Cloud Security, Quality, Multi-Architecture and AOSIN workflows

No pass is claimed in this report until the exact new main head's workflow logs confirm it.

## 4. Honest limitations

- The dispatcher is still an in-process Rust component. It does not derive caller identity from kernel-owned process/cell context and is not wired to a supervisor-authenticated IPC endpoint.
- Session-key provisioning remains a trusted in-process operation; there is no boot-time key ceremony, process-bound session issuance or revocation protocol.
- The HMAC primitive is reused from `awe-securityd`, but the dispatcher is not a TLS or remote transport implementation.
- Persistent VFS inode/directory/file semantics and real File Manager enumeration remain incomplete.
- The 128 KiB boot stack's low guard is known intact, but exact high-water is not measured.
- No local Cargo, rustc, rustfmt or QEMU executable is available in this execution environment. Remote GitHub Actions are the validation path. No physical-hardware result is claimed.

## 5. Next objective

After exact-head CI is green, wire the authenticated dispatcher into a supervisor-owned service endpoint using kernel-derived process identity and revocable capabilities. Then prove authenticated write → flush → reboot → authenticated read-back on the same QEMU GPT disk. Continue to persistent VFS metadata/data and service-backed File Manager enumeration.

Do not call the in-process dispatcher a userspace daemon or production IPC. Do not auto-format a disk on ordinary boot.


## 6. CI feedback and follow-up repair

The first remote workspace compile/test attempt on the repaired source exposed a test-only type-bound issue: 17 assertions compared `Result<DispatchOutcome, AuthError>`, but `DispatchOutcome` did not implement `PartialEq`. No new runtime I/O failure was reported; the test crate could not compile because of this missing comparison trait. Added `Eq + PartialEq` to `DispatchOutcome` in follow-up commit `13b2d4ca5e016e907da9ef82f3171a8dfb109b9d`. The first failed run is not counted as a pass. Exact-head CI after this follow-up is still pending.


## 7. No-allocator linkage correction

The next exact-head CI compile found that depending on the entire `awe-securityd` crate pulled its `ed25519-dalek` allocation feature into the `no_std` kernel image, producing `no global memory allocator found but one is required`. The storage boundary therefore now depends directly on the same audited RustCrypto `hmac` 0.13 and `sha2` 0.11 primitives used by `awe-securityd`, with default features disabled; it does not depend on the allocation-heavy service crate. `Cargo.lock` was updated accordingly. `DispatchOutcome` also derives `Eq + PartialEq` so the negative-path result assertions compile. Follow-up source commit: `c0ae93613f3d56ddfd5ab0846d3ffb5e797953ab`. Exact-head CI after this correction is pending.


## 8. RustCrypto trait import correction

The next exact-head compile reached `awe-storaged` and found one remaining API-import error: `Hmac<Sha256>::new_from_slice` is provided by the `KeyInit` trait. Added `KeyInit` to the existing `hmac` imports in source commit `0b152dc91883d5941c9f4cdba026943c7dff0432`. This is a compile-only correction; the previous run is not counted as passing. Exact-head CI is pending.


## 9. Session-capacity regression correction

After the HMAC trait import was fixed, workspace compilation passed on the exact source tree, and the storaged unit suite ran: 40 tests passed and one existing capacity test failed. The test closed one of eight sessions, opened a replacement (filling the table again), then incorrectly expected a second replacement to succeed without freeing another slot. Corrected the test to assert the full-table refusal, close a second original session, and then verify a second fresh ID is allocated without reusing any active or previously allocated ID. Source commit: `d49bd0a8d4b50740615714f07fb71af83096cbf8`. This was a test-expectation bug, not a storage I/O failure. Exact-head CI after this correction is pending.


## 10. Workspace test and formatting feedback

On the exact documentation head `8a7b4278bdfe9d6848ea2dfbe7a511e4024cdaf4`, workspace compilation passed and the complete workspace test step passed after the session-table test correction. The formatting gate then identified rustfmt-only changes in the new dispatcher and its `lib.rs` re-export list. Applied those exact import ordering, line wrapping and export wrapping changes in source commits `19ad93b6f727024ef8f746af2b6411c20855d383` and `b86e1dbf49479f4ced0d9354031bc7a1be88940a`. Exact-head formatting/Clippy and the remaining workflow results are pending.


## 11. Clippy feedback and correction

On the latest code tree, compilation, the full workspace tests and rustfmt passed. Clippy then rejected two nested `if let` blocks in the authenticated dispatcher (`submit` success bookkeeping and `register_failure`) under `collapsible_if`/`collapsible_match`. Replaced both with Rust 2024 let-chain conditions in source commit `60fdfdd50113e4d785f3542fbc5ea076d049fd83`. The earlier Clippy failure is not counted as a pass; exact-head CI is pending.


## 12. Freestanding SHA-2 backend correction

The workspace CI run on the preceding source tree passed compilation, all workspace tests, formatting and Clippy. The separate QEMU VirtIO workflow then failed inside the product-core QEMU boot smoke test because `sha2 0.11.0` attempted to compile its x86 SIMD backend for `x86_64-unknown-none`; rustc/LLVM reported `Do not know how to split the result of this operator`. This is a known freestanding-target/backend mismatch: Rust's `x86_64-unknown-none` target disables vector registers by default, while sha2 supports a portable `sha2_backend="soft"` selection. Added that target-specific cfg to `.cargo/config.toml` in commit `707a683daa2b2f4a98c5f522e81968286538ce01`, preserving the existing linker and relocation flags. The new exact-head QEMU and full CI runs are pending; no boot pass is claimed yet.
