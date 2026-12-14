# AWE_OS CellKernel — Development Log, Run 21 (2026-11-28)

## Audit and continuation

- Resumed the existing PR #91 on `feat/root-preactivation-validation-2026-11-27`, read the Run 20 log, current `main` state, the kernel memory/page-table implementation, QEMU self-test, and CI workflows.
- PR #91 remained open and unmerged. The first bot-authored Run 20 head had Actions runs marked `action_required` with zero jobs; no tests were run on that head. A subsequent owner-authored commit caused the full PR workflows to execute.
- The repository's scheduled branch-integration audit is audit-only here; repository auto-merge is disabled. No merge or force push was attempted.

## Work performed

### 1. Wire full-root validation into the live QEMU probe

- Updated `kernel/src/memory/table_arena.rs`.
- The kernel-selftest probe builds an unpublished kernel-half root with `KernelPageTableBuilder` over `OwnedTableFrames` and the real `PhysicalTablePool` backed by the reserved `TableArena`.
- After installation succeeds, `RootValidator::validate(root, &access)` validates that exact root before the separate hardware-shaped `leaf_entry` readback.
- A successful walk emits `validation=PASS` with table/leaf counts. A rejection emits `validation=FAIL error=<stable-code>` and skips readback. An installation failure is reported as `validation=SKIP install-failed`.
- Validation success or failure still flows through the existing ownership transfer and reverse-order release of every unpublished frame.

### 2. Make the QEMU regression gate prove ordering

- Updated `tests/product-core/src/lib.rs`.
- The exception-injection test requires the `validation=PASS` serial marker, asserts that it appears before the kernel-root readback result, and still requires the final kernel-root probe PASS marker.

### 3. Correct issues exposed by real CI

- The first compilation run found an invalid test import (`KERNEL_MAP_BASE` is not exported; the test now aliases `DIRECT_MAP_BASE`) and two `assert_eq!` checks that required `RootValidator` itself to implement `Debug` and `PartialEq`. Replaced those checks with `matches!`; no production API traits were added just to satisfy tests.
- The self-test Clippy gate flagged the root-validator module's numbered doc list. Rewrote it as a concise contract paragraph rather than suppressing the lint.
- The first complete kernel test run reported **480 passed / 3 failed**. The failures were incorrect test expectations for duplicate-table diagnostic levels and the fact that a PTE constructor masks low address bits. Corrected the duplicate-level expectations, replaced the impossible unaligned-PTE fixture with a zero-child-frame fixture, and made the unreadable-backend expectation match the actual fail-closed `MemoryUnreadable` result.
- The next run reported **482 passed / 1 failed**; the remaining zero-child-frame expectation was corrected to the child level reported by the validator.

## Exact-head validation

Code head validated: `d43d0c16219b0ae917c4c1822a46222c34e2d3f8` (2026-11-28).

- Workspace CI: **669 passed / 0 failed across 57 test targets**; the kernel crate had **483 passed / 0 failed**.
- All **14** root-validator unit tests passed, including valid-root traversal, user-half rejection, USER/HUGE rejection, W^X checks, planned-region checks, shared/cyclic table detection, unreadable/zero child rejection, and budget enforcement.
- The AWEOS Quality Gate, CI Pipeline, Clippy report, CI Diagnostics, Cloud Security Gate, Cloud Release Contract, UEFI loader validation, bootable-image smoke test, QEMU exception-injection self-test, VirtIO runtime, multi-architecture image build, and all four AOSIN Linux/Windows CLI/GUI installer jobs completed successfully.
- The QEMU exception-injection test passed **1/1**. Its updated assertion requires the root-validation marker before readback, so the probe was exercised in the QEMU self-test build rather than only compiled.
- The VirtIO workflow passed its storage/driver contract tests, kernel/ELF build, block-transport detection, and QEMU boot with a VirtIO block device.
- The multi-architecture workflow passed its image build. This is build evidence only; it is not ARM64 or RISC-V runtime evidence.
- The CI Pipeline's workspace test log recorded **669 passed / 0 failed**. The final code head had 16 successful check-runs.

## Files changed

- `kernel/src/memory/table_arena.rs`
- `kernel/src/memory/root_validation.rs`
- `tests/product-core/src/lib.rs`
- `docs/AI-DEVELOPMENT-LOG.md`
- `docs/AI-DEVELOPMENT-LOG-2026-11-28-run21.md`


- After the Run 21 log files were committed, documentation-only PR head `bf0426877756a8124a53c29f1342abfa5e872847` also completed all **16/16** check-runs successfully. No Rust source changed after the validated code head.

## Safety boundary and remaining work

- No CR3 write, page-table publication, TLB invalidation/shootdown, Ring 3 entry, or production per-process isolation was added.
- The QEMU probe's root is never activated and all allocated page-table frames are returned to the arena.
- The local automation container has no Rust/QEMU toolchain; exact-head validation came from the repository's GitHub Actions runners. No local test result is claimed.
- The successful QEMU exception test does not prove CR3 activation, TLB correctness, user-mode isolation, or real-device networking/storage.

## Next-run priorities

1. Design the CR3 switch and TLB invalidation/shootdown contract, including SMP ordering and rollback on activation failure.
2. Define per-process root ownership, kernel-half sharing policy, and teardown/reclamation rules before any root is published.
3. Add QEMU tests for activation, switching, and teardown; keep Ring 3 disabled until those runtime gates pass.
4. Continue with checked user-copy over a verified physical backend, then durable VirtIO block request/completion/flush and NIC-backed two-node CellNet transport.
