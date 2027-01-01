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

## Implemented: boot-owned registry and shell snapshot (not process dispatch)

New module `kernel/src/boot_runtime.rs`, registered from `kernel/src/lib.rs`:

- `install_boot_runtime()` initializes one statically allocated, fixed-capacity `ProcessManager`/`CellManager` pair. It registers supervisor process 1 with a prepared kernel context and dedicated 4 KiB supervisor stack, binds the kernel-core Cell, admits it and calls `begin_start`.
- The resulting process state is **Runnable**, not Running. The Cell is **Starting**, with health Unknown. This installation path does not call `next_dispatch` or `confirm_dispatch`; `boot_current_process_id()` therefore remains `None` until a real architecture switch is completed.
- Installation is single-shot and lock-protected. The managers and snapshot buffers are statically allocated so the large bounded registries are not materialized as boot-stack temporaries.
- Read-only accessors expose the boot registry, scheduler tick count and bounded process/cell snapshots.
- `kernel/src/entry.rs` installs the registry **before** `preemptive::start`. QEMU later confirms the serial marker `supervisor process 1 Runnable, kernel-core cell Starting`.
- The serial console's `ps`/`cells` snapshot reads this registry. This proves boot-time registration and observability, not process execution or service supervision.
- Eight host tests cover absent-runtime behavior, single-shot installation, Runnable/not-current supervisor state, Starting/Unknown kernel-core Cell state, refusal of CPU accounting without confirmed identity, duplicate-cell refusal, snapshot totals and capability-contract constants.

## Not established (honest limits)

- Nothing context-switches into the supervisor context yet. The prepared supervisor entry is not executing; the boot ProcessManager has no current process identity. Kernel threads and the Ring 3 smoke cell still use the separate preemptive kernel-thread path.
- Per-process CR3/address-space switching is not integrated with this boot registry; the supervisor context still uses CR3 0 (bootstrap identity map).
- Process budgets and Cell quotas remain unlimited; no production resource policy is enforced.
- The Run 91 teardown hook has no production installer, the boot-published supervised storage object has no userspace consumer, and storaged is not a separately scheduled userspace process.
- The authenticated storage dispatcher remains an in-process component; trusted cross-address-space IPC and key provisioning are absent.
- VFS inode/name/journal metadata remains in-memory; persistent file bytes and service-backed File Manager enumeration are not established.
- Run 94's exact-head QEMU evidence confirms the registry-install marker and the separate block-storage/boot paths, but does not prove that the supervisor context ran. All seven exact-head workflow families passed; production UEFI trust remains empty/fail-closed and no physical hardware was tested.

## Next objective

1. Connect the boot ProcessManager to the real x86_64 context-switch completion path. A process may become Running and its Cell Healthy only after the selected context is actually executing; add QEMU evidence for supervisor entry, current identity, accounting and exit.
2. Integrate per-process address spaces, CR3 switching and validated user-copy before exposing general cross-address-space service IPC.
3. Turn the supervisor into a bounded service loop and launch storaged as a separate least-privilege Cell that consumes the exclusive AWEOS partition handle.
4. Provision storage session keys from a trusted security component, connect the HMAC dispatcher through bounded/versioned authenticated IPC, install teardown revocation and test stop/fault/restart cleanup in QEMU.
5. Persist VFS inode, directory, name, permission, size, generation and file-data records on AWEFS with atomic transactions and crash recovery.
6. Replace File Manager fixed entries and hard-coded mounted state with service-backed list/create/read/write/rename/unlink.
7. Prove create -> flush -> reboot -> remount -> exact read/list/rename/unlink on the same GPT image.
8. Measure boot-stack high-water without weakening the 4 KiB guard.

