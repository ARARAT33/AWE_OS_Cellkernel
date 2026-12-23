# Run 74 — Repair the storage integration compile gate and reject ambiguous data volumes

**Date:** 2026-12-23  
**Repository:** `ARARAT33/AWE_OS_Cellkernel`  
**Starting main:** `fe6deea486fd5e1d89140128f36bf4b6833c9ae1`  
**Base tree:** `94ac04eeb51e335b1a44a15f84993405d05ece16`  
**Policy:** direct `main` only; no branch creation/use/push, no PR, no force-push, no history rewrite, no ref deletion.

## 1. Exact-main baseline

- `main` is the repository default branch and is currently unprotected; the connected GitHub identity has push permission.
- The recursive tree contains 586 paths, 30 Cargo workspace members plus the root manifest, and 11 workflow definitions.
- Latest source commit was `fe6deea486fd5e1d89140128f36bf4b6833c9ae1` (2026-12-22 20:17:34 UTC).
- The latest seven push-triggered workflow results were mixed: Multi-Architecture Images and AOSIN Installers passed; Quality Gate, CI Pipeline, VirtIO Runtime, Cloud Security Gate and Bootable Image Pipeline failed.
- Failure evidence was read from job logs, not inferred from the red check alone.

## 2. Proven blockers on the starting head

1. `tests/product-core/src/lib.rs` imported the six `awe_storaged` types twice in the same module (Rust E0252).
2. The new AWEFS remount integration test referenced `BLOCK_SIZE` without importing or qualifying it (Rust E0425).
3. `cargo fmt --all -- --check` reported rustfmt diffs in `kernel/src/storage/mod.rs`, `kernel/src/storage/service_device.rs` and `tests/product-core/src/lib.rs`.
4. The Bootable Image Pipeline's exception-injection job stopped while compiling `awe-product-core-tests`; it did not reach the QEMU exception-injection test. This is a compile blocker, not evidence of an exception-handler runtime failure.

## 3. Source changes in this repair

- Removed the duplicate storaged imports and kept the module-level imports already used by the existing exclusive-device tests.
- Qualified the AWEFS test's block-size constant as `aweos_kernel::storage::BLOCK_SIZE`.
- Applied the exact formatting changes reported by rustfmt.
- Changed GPT selection to reject a second AWEOS data partition with `StorageError::InvalidMetadata`. The current single-volume policy must not silently choose one partition based on GPT entry order.
- Added a regression test with two non-overlapping AWEOS-type partitions; the scan must fail closed.
- Corrected Run 73's report to identify its sentinel backend as in-memory. That host test verifies remount and partition-relative boundaries, not real-disk power-loss durability or QEMU reboot persistence.
- Updated `docs/STORAGE_RUNTIME_NEXT_GATE.md` to distinguish implemented source from unproven runtime behavior.

## 4. Acceptance criteria for this repair

- Workspace formatting check passes.
- Workspace compilation and tests pass, including the new duplicate-AWEOS-partition regression test and the AWEFS remount host integration test.
- Workspace Clippy passes.
- The QEMU exception-injection job reaches and completes its actual test rather than failing at Rust compilation.
- All seven push workflow families are inspected on the resulting exact `main` head. A passing workflow is not inferred from a different commit.

## 5. Validation limits at commit time

- This execution container has Git only; `cargo`, `rustc`, `rustfmt` and QEMU are absent. No local build, test, formatting or emulator result is claimed.
- The repair is committed only as a fast-forward child of `main` after source/log inspection. Fresh GitHub Actions results are required before calling it CI-validated.
- No physical hardware was tested.
- Production UEFI trust provisioning, a running storaged process consuming `take_service_storage()`, QEMU GPT partition reboot/remount, crash injection against VirtIO media, persistent inode/directory/file semantics and end-user installation remain incomplete.

## 6. Next objective

After exact-head CI is green, wire the single-shot boot storage handle into a supervised storaged owner, then add a QEMU test that uses the same GPT/VirtIO image across VM restarts and validates format-on-request, write, flush, remount, readback and crash recovery. Do not expose the plain `OwnerToken` to untrusted processes before authenticated kernel/supervisor IPC exists.


## 7. CI repair iteration 1 — exact-head result on `6b27693506835b95e3028f70aa0afe2b488d6725`

The new GitHub Actions run confirmed the formatting repair: the Quality Gate `Check formatting` step and the Cloud Security Gate `Format workspace` step both passed. Compilation then exposed three additional issues in the Run 73 host integration tests:

- Rust E0106: `gpt_test_disk` returned `RamBlockDevice<'_>` while borrowing both `backing` and `entries`; the returned device must be explicitly tied to the backing buffer with a named lifetime.
- Rust E0599: `BlockDevice` was not imported into the product-core test module, so the `write_block` and `block_count` trait methods were not in scope.
- These are source/test compile errors. The QEMU exception-injection job had not yet provided runtime evidence at the time this iteration was prepared.

Iteration 2 adds the explicit `'a` lifetime to `gpt_test_disk` and imports the `BlockDevice` trait. No local Cargo or QEMU run is possible in this execution container; the next exact-main CI run is the validation authority.


## 8. CI repair iteration 2 — exact-head result on `115c3a2a09012275b10cd49aab40bf5924bb5be9`

The named lifetime and `BlockDevice` import fixed compilation. On this head:

- Quality Gate: formatting passed; workspace check passed; workspace tests reported 839 passed and 1 failed.
- CI Pipeline: workspace compilation passed; workspace tests failed on the same single kernel test.
- The failing test was `storage::service_device::tests::bridge_out_of_bounds_and_bad_buffers_fail_closed`: a 256-byte buffer was converted to `len / 512 == 0`, so the zero-sector guard returned `InvalidBlock` before the intended `BufferTooSmall` mismatch check.
- The bridge now uses `div_ceil(SECTOR_SIZE)` only to derive the expected sector count for validation. A zero-length buffer still derives zero sectors and remains `InvalidBlock`; a non-sector-aligned non-empty buffer derives the next sector count and is rejected as `BufferTooSmall` before backend I/O. The test now checks both partial-sector reads and writes.

No successful workspace test result is claimed until a fresh exact-head run passes.


## 9. CI repair iteration 3 — Clippy findings on `f5970e1479ecf34b965e40eab2c2de3942755b29`

The workspace Clippy step is now part of `.github/workflows/ci.yml`. The Quality Gate and Cloud Security Gate both reached Clippy and reported two `unused_mut` errors in the new product-core storage test: the GPT adapter's inner disk was moved into a later adapter and then read through shared references, so neither binding needed to be mutable. Both `let mut disk = gpt_adapter.into_inner()` bindings are changed to `let disk = ...`.

The previous exact-head CI and VirtIO results remain valid for `34927a28`: the workspace check/test/fmt/image build passed, and the VirtIO QEMU runtime job passed. The new Clippy-enabled commit must be validated independently.
