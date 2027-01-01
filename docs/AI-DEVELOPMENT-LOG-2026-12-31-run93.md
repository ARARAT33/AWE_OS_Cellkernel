# AWE_OS CellKernel — Run 93

## Post-run source and CI reconciliation — 2027-01-01

**Correction to the initial Run 93 wording:** the current `main` source does not dispatch the supervisor or mark the kernel-core Cell Running. `install_boot_runtime()` registers process 1, admits the Cell and calls `begin_start`; the process is Runnable and the Cell is Starting. There is no production `next_dispatch`/`confirm_dispatch` call in this function. The current tests explicitly assert Runnable/Starting and no current process identity before a real architecture switch. The module documentation also states that the supervisor context is prepared but not dispatched.

The current `kernel/src/entry.rs` installs the registry before `preemptive::start`. This supersedes the initial description that installation happened after the scheduler was armed. Follow-up commits `9c1b0418` and `a9b2bc16` made these lifecycle/order corrections; later formatting/test-import commits preserved them.

Exact-head CI on `401fe9b3f01e08edeff71360b9ec2eac9da16648` subsequently passed all seven workflow families. QEMU logs show `supervisor process 1 Runnable, kernel-core cell Starting`, not Running/Healthy. The new registry and shell snapshot are real, but actual supervisor execution, current-process identity and userspace service supervision remain unproven.

The original Run 93 implementation section below should therefore be read as a record of the initial implementation intent, not as current runtime evidence. This correction preserves the historical entry and records the source-backed state.

---

Date: 2026-12-31
Repository: https://github.com/ARARAT33/AWE_OS_Cellkernel

## Validated source revision

- Starting `main`: `4bd07c5b931332d7a40be9ecda613e9c9b9a1fa9` (Run 92 docs, all seven workflow families PASS on 777d5bf1).
- Source commits this run (all direct to main, no branches, no PRs, no force push):
  - `b21c3643` — new `kernel/src/boot_runtime.rs` + module registration in lib.rs.
  - `c2b02be6` — boot/runtime wiring in `kernel/src/entry.rs`.
- No local Rust toolchain in the run environment; CI is the authority. No pass is claimed for these heads at run end.

## Repository audit

Starting from the Run 92 report, this run reviewed the boot entry path, the process/cell managers, the shell snapshot model and the serial console thread. It confirmed the Run 92 finding that the authoritative `ProcessManager`/`CellManager` existed only inside harnesses and selftests, and that the console `ps`/`cells` commands reported an honest but empty snapshot.

## Implemented: gate item 1 (and part of item 2)

New module `kernel/src/boot_runtime.rs`, `boot_runtime`:

- `install_boot_runtime()` builds one authoritative runtime: registers the supervisor process (id 1, unlimited budget) with a context that points at real kernel code (a supervisor idle entry) and a dedicated 4 KiB stack on the target; binds a kernel-core Cell to it with the `REQUIRED_RUNTIME_CAPABILITIES` contract; then drives the genuine lifecycle chain Created -> register/admit/begin_start (process queued Runnable) -> `next_dispatch` -> `confirm_dispatch` (process Running, manager current identity set) -> cell `confirm_running` (cell Running, health Healthy).
- Install is single-shot (first installer wins, later calls return `BootRuntimeError::AlreadyInstalled`), behind a lock-protected static slot; every reader takes the same lock.
- Read-only accessors: `boot_current_process_id()` (identity from the confirmed dispatch path, not caller input), `boot_scheduler_ticks()`, `boot_cell_descriptor()` and `with_runtime_snapshot()` (fixed static snapshot buffers, capacities reported as totals).
- `kernel_entry` installs the runtime after the preemptive scheduler is armed and reports the result on serial (`boot runtime installed: supervisor process 1 Running, kernel-core cell Running`, or a WARN with the error name).
- The serial console thread now builds its shell snapshot from the real boot runtime, so `ps`/`cells` list the supervisor process and kernel-core cell with real state; when the runtime is absent the console still reports the honest empty snapshot.
- 8 new host tests: absent-runtime behavior, single-shot install, supervisor Running + current identity, kernel-core cell Running/Healthy, CPU accounting requires the confirmed current identity, duplicate-cell refusal, snapshot totals within capacity, capability-contract sanity.

## Not established (honest limits)

- Nothing context-switches into the supervisor context yet; kernel threads and the ring-3 cell still run on the preemptive scheduler. The supervisor context is a valid registered identity, not a scheduled thread.
- CR3 stays 0 (bootstrap identity map) until per-process address spaces are wired into this runtime.
- Budgets and quotas are unlimited; no resource policy yet.
- The teardown hook (Run 91) is still not installed by this module; storaged remains boot-owned, not a supervised userspace Cell.
- No QEMU evidence yet for the new serial lines; the existing workflows must confirm boot stability on the new heads.

## Next objective

1. Read exact-head CI on `c2b02be6`; fix any fmt/clippy/test findings.
2. Add a VirtIO/QEMU assertion requiring the new `boot runtime installed` serial evidence in the boot smoke matrix.
3. Gate item 4: consume `take_supervised_storage_service()` from a supervised cell with a least-privilege DeviceGrant, provision keys from a trusted component and install the teardown hook.
4. Gate item 6: durable VFS inode/directory/name/permission records on AWEFS with crash recovery; then real File Manager enumeration (item 7) and the create -> flush -> reboot -> remount proof (item 8).
5. Gate item 9: boot-stack high-water measurement without weakening the 4 KiB guard.
