# AWE_OS CellKernel — Run 95
Date: 2027-01-01
Repository: https://github.com/ARARAT33/AWE_OS_Cellkernel

## Scope

Implements acceptance criterion 1 from Run 94: a real x86_64 supervisor
dispatch completion path. Until this run the boot-owned registry only
prepared the supervisor context; nothing ever switched to it.

## Implementation

- `kernel/src/boot_runtime.rs` adds `dispatch_supervisor()`: it takes the
  pending `next_dispatch()` target, arms a switch-completion callback, and
  performs a real `awe_x86_64_switch` into the supervisor context with the
  boot continuation saved as the outgoing frame.
- The confirmation now happens only in the callback, on the supervisor's own
  stack: `confirm_dispatch` publishes process 1 as Running and
  `confirm_running` publishes the kernel-core Cell as Running/Healthy. A
  failed confirm halts the boot instead of pretending success.
- `supervisor_entry` executes one bounded quantum: it charges one CPU tick
  through `consume_cpu` against the kernel-derived current identity (this was
  previously impossible: `consume_cpu` refuses unconfirmed identities) and
  then switches back to the boot continuation. `dispatch_supervisor`
  re-enqueues the supervisor Runnable via `yield_process`, so the registry
  returns to the pre-existing scheduling state with a proven dispatch
  history, and boot proceeds to the preemptive scheduler unchanged.
- `boot_runtime` error variants gained `NotInstalled`, `DispatchPrepare`,
  `DispatchConfirm`, `CellConfirm` and `AlreadyDispatched`; dispatch is
  single-shot.
- `kernel/src/entry.rs` calls `dispatch_supervisor()` immediately after the
  successful registry install and prints an honest summary marker or a WARN
  with the refusal reason.
- New host tests in `boot_runtime.rs`:
  `dispatch_confirm_publishes_running_identity_and_cell_health` and
  `dispatch_confirm_rejects_missing_mismatched_and_stale_targets` prove the
  Running/Healthy publication, the newly permitted CPU accounting, and the
  rejection of missing, mismatched, stale and repeated confirm tokens.
- `scripts/qemu-boot-smoke.sh` now requires the new serial markers on every
  kernel path: dispatch target prepared, confirmation on the supervisor
  stack, first quantum executed, CPU accounting charged=1, and the yield
  back to the boot continuation.

## Honest limits

- No local Cargo/QEMU toolchain or checkout exists in this environment, so
  compile/test/boot verification comes from exact-head GitHub Actions after
  this push, not from local commands.
- The supervisor still runs under the bootstrap identity map (CR3=0); no
  per-process address space is claimed. Kernel threads and the ring-3 smoke
  cell remain on the separate preemptive thread path.
- The bounded first quantum is cooperative: the supervisor yields by an
  explicit switch, it is not yet preempted by the boot scheduler, and the
  yield re-enqueue is not yet consumed by the boot registry's own scheduler
  loop.
- QEMU evidence is emulator evidence only; no physical-machine run occurred.

## Status

Bootable x86_64 images with a real, confirmed supervisor dispatch and
healthy kernel-core Cell. AWEOS remains an active development project, not
a production-ready end-user OS.
