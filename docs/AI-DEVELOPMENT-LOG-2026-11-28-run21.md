# AWE_OS CellKernel — Development Log, Run 21 (2026-11-28)

## Audit of prior state

- Resumed PR #91, branch `feat/root-preactivation-validation-2026-11-27`, starting head `5480ff95f521857f691d2d8ff8e1ff4803c9e97a`.
- Read `docs/AI-DEVELOPMENT-LOG-2026-11-27-run20.md`, the current project-state documents, the kernel memory modules, the QEMU self-test path, and the relevant workflow definitions.
- PR #91 was open and unmerged. Its nine PR workflow runs were all reported as `action_required`; inspected runs had no jobs. This is not evidence of a pass or a code failure. The API did not expose the exact approval-policy reason.
- The scheduled branch-integration audit on `main` succeeded, but it only audits branches/PRs. Repository auto-merge is disabled and no merge was attempted.

## Work performed

### Full root validation is now part of the QEMU probe

- Updated `kernel/src/memory/table_arena.rs`.
- The kernel-selftest probe first builds the root using `KernelPageTableBuilder` over `OwnedTableFrames` and the real `PhysicalTablePool` backed by the reserved `TableArena`.
- Once installation succeeds, `RootValidator::validate(root, &access)` walks that exact root before the probe performs its separate `leaf_entry` readback.
- Successful validation emits `validation=PASS` with table and leaf counts.
- A rejected root emits `validation=FAIL error=<stable-code>`; readback is skipped. An installation failure emits `validation=SKIP install-failed`.
- The existing ownership-transfer and reverse-order frame-release path remains in place for both validation success and validation failure. The root is never activated or published.

### QEMU integration assertion

- Updated `tests/product-core/src/lib.rs`.
- The QEMU exception-injection integration test now requires the `validation=PASS` marker, verifies that it precedes the kernel-root readback result marker, and still requires the overall kernel-root probe PASS marker.
- The 13 host tests added with Run 20 remain the validator's host regression suite; this run did not execute them.

## Files changed

- `kernel/src/memory/table_arena.rs`
- `tests/product-core/src/lib.rs`
- `docs/AI-DEVELOPMENT-LOG.md`
- `docs/AI-DEVELOPMENT-LOG-2026-11-28-run21.md`

## Validation

- **Not run:** `cargo`, `rustc` and QEMU are not installed in this execution environment.
- **Not run:** outbound GitHub clone/network access is unavailable in the local container.
- **Remote CI pending:** PR workflow runs for the Run 20 head returned `action_required` and zero jobs. No tests or QEMU job executed, so no green status is claimed for this change.
- Static review confirms the validator is invoked before readback and that the existing release path still runs after validation errors. This is source inspection, not runtime evidence.

## Explicit limits

- No CR3 write or page-table activation.
- No TLB invalidation/shootdown.
- No Ring 3 entry or production per-process isolation.
- No claim of a production direct map or retained global page-table allocator.
- The QEMU test remains a self-test-only probe over the proven bootstrap identity window.

## Next-run priorities

1. Obtain the repository's required GitHub Actions approval/authorization and run all PR checks on the exact updated head.
2. Resolve any compile, formatting, Clippy, host-test or QEMU failures revealed by those runs.
3. After the validation probe is green, design the CR3/TLB activation and table ownership/teardown contract with explicit failure paths and QEMU isolation tests.
4. Keep Ring 3 disabled until those runtime checks pass.
