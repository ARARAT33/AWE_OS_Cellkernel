# AWE_OS CellKernel — Run 96
Date: 2027-01-02
Repository: https://github.com/ARARAT33/AWE_OS_Cellkernel

## Exact-main audit

The repository default branch is `main`; the inspected `refs/heads/main` head is `f870c3b1709611842941ec1be0549cb2f78c34f8`. No alternate branch or pull request was used. The full recursive tree contains 611 entries. The current source includes the Run 95 x86_64 supervisor-dispatch work and its follow-up safety/test fixes.

Run 95 source sequence:
- `aaf2ba3` added a real one-shot x86_64 supervisor switch with target-stack completion acknowledgement.
- `c4e1885` corrected CPU-accounting result handling and formatting.
- `02452d3` removed a duplicate import.
- `b182eb9` corrected the pending dispatch token read to use `Option<DispatchTarget>` and added an empty-slot regression test.
- `304a0b0` validates the saved boot continuation frame before the supervisor switches back.
- `f870c3b` updates the QEMU shell snapshot expectation to reflect the one charged CPU tick.

## Exact-head CI

All seven push-triggered workflow families completed successfully on `f870c3b`:

- [CI Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323095993)
- [Quality Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323096427)
- [Cloud Security](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323095971)
- [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323096130)
- [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323095956)
- [Multi-Architecture Images](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323096028)
- [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323095959)

The exact-head CI logs report 869 kernel tests, 155 product-core tests, 43 storaged tests and 5 kernel-bin tests passing. Workspace compilation, formatting and Clippy passed. The UEFI loader check/Clippy passed. All four AOSIN Linux/Windows GUI/CLI installer build jobs passed; this is build evidence, not disk-installation evidence.

## QEMU and storage evidence

The exact-head Bootable Image Pipeline passed kernel-direct, BIOS stage-1, ISO stage-1, OVMF fail-closed, interactive serial console, real VirtIO block read/write/restore, ephemeral test-signed UEFI handoff and tampered-image rejection. The signed-UEFI key is ephemeral CI test trust only; the production trust root remains empty and fail-closed.

The exact-head VirtIO Runtime job passed real VirtIO block read/write/readback/restore; AWEFS format/write/flush and same-disk reboot/remount/readback; controlled crash boundaries after journal flush and data flush; recovery-clear-flush interruption and subsequent convergence. The clear-flush recovery marker was `replayed=0 cleared_invalid=0`; host-side checks confirmed the image converged with the expected payload and clean journal. These are controlled QEMU process-kill/reboot tests, not physical power-loss tests.

The 128 KiB boot stack's 4 KiB guard remains intact. The legacy 64 KiB boundary is still exceeded (`legacy64k=EXCEEDED`); exact high-water has not been measured.

## Run 95 runtime result, now verified at exact main

`kernel/src/boot_runtime.rs` now obtains the exact pending `DispatchTarget`, validates and attaches a completion callback, and calls the x86_64 `awe_x86_64_switch` backend. The callback on the supervisor's own stack acknowledges `confirm_dispatch` and the kernel-core Cell's `confirm_running`. The supervisor executes one bounded quantum, charges one CPU tick against the confirmed current identity, validates the saved boot continuation frame, switches back, and is re-enqueued Runnable.

QEMU logs contain the target-prepared, target-stack Running/Healthy confirmation, first-quantum, `charged=1`, and yield-back markers. The shell snapshot expects process 1's CPU budget to be `u64::MAX - 1`, matching the one charged tick.

This is a real x86_64 context switch and one cooperative supervisor quantum. It is not yet a continuously running service manager or general process scheduler: `DISPATCH_EXECUTED` makes this boot dispatch single-shot, the yielded queue entry is not consumed by a boot ProcessManager scheduling loop, and the supervisor uses bootstrap CR3=0. The existing Ring 3/ELF smoke path has limited per-process address-space tests; that does not integrate the boot ProcessManager with per-process CR3 switching. Process/Cell budgets and quotas are still unlimited.

## Remaining verified product blockers

- General ProcessManager scheduling loop, repeated dispatch, outgoing-context persistence and per-process CR3/TLB integration are not complete.
- The process teardown hook is not installed by the production boot path.
- No production userspace storaged process consumes the supervised storage service; StorageGateway remains test-only and authenticated dispatch is not cross-address-space kernel IPC.
- VFS inode/directory/name/permission metadata and file bytes are not durably integrated with AWEFS; File Manager remains fixed-entry/hard-coded.
- initd does not yet prove process-backed service supervision; netd is not NIC-backed; cellnetd remains transport-neutral.
- AYUI has no verified hardware display/input session; AOSIN build artifacts do not prove safe disk installation/update/recovery.
- Production UEFI trust, physical power-loss behavior and physical hardware compatibility remain unvalidated.

## Local validation boundary

The execution container has Git only; Cargo, rustc, rustfmt, QEMU, NASM and grub-mkrescue are absent, and there is no local checkout. Therefore this run made no new kernel runtime-logic change. Validation claims above are taken from exact-head GitHub Actions logs and QEMU smoke outputs, not local commands. The documentation update also corrects a stale serial-console comment in `kernel/src/entry.rs`.

## Next acceptance gate

1. Replace the one-shot boot probe with a bounded, repeatable ProcessManager dispatch loop that persists the outgoing frame into the authoritative ProcessContext and consumes the re-enqueued runnable target. A failed backend switch must cancel the exact pending token and preserve queue state.
2. Integrate per-process CR3 with the process switch boundary. Validate root-frame ownership, kernel supervisor mappings, user-only mappings, W^X, TLB invalidation/PCID policy and checked user-copy before launching service Cells.
3. Launch initd and storaged as real supervised processes with explicit capabilities and finite resource budgets.
4. Provision authenticated storaged session keys from trusted securityd state, connect bounded versioned cross-address-space IPC, and install teardown revocation.
5. Persist VFS metadata and file data on AWEFS; connect File Manager list/create/read/write/rename/unlink and prove same-disk reboot persistence.
6. Measure stack high-water without weakening the 4 KiB guard; keep NIC-backed networking, hardware AYUI, safe install/update/recovery, production UEFI trust and physical validation as separate gates.

AWEOS is still not a production-ready end-user OS. Kernel compilation and QEMU boot are necessary evidence, not completion.
