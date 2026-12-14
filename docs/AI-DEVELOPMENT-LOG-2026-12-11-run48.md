# 2026-12-11 — Run 48: populate the UEFI BootInfo and reserve loader-owned ranges

## Baseline audit

- Resumed from main at b52d807076dbd034509d3167e1691045f6687326 (Run 47 result merged as PR #105 this run). The Run 47 head was validated by all PR workflows with 750 tests passed / 0 failed across 59 test-result binaries before the merge.
- Confirmed the next boot milestone from the Run 46/47 logs: the normalized UEFI memory map was still dropped after serial reporting; BootInfo.memory_regions was not populated and no loader-owned range was reserved.

## Changes (branch feat/uefi-bootinfo-population-2026-12-11)

- Added boot/aweloader/src/boot_info.rs, a host-testable, no_std module that assembles the version-1 AWEOS BootInfo from the validated NormalizedMemoryMap. It copies the bounded snapshot into a 256-region loader-owned array, splits any usable firmware region that contains loader-owned boot-state bytes and marks the covered span RESERVED (regions the firmware already reports as non-usable are untouched), re-checks sorted/non-overlap invariants, and fails closed on capacity, overflow, invariant, or protocol-validation errors.
- Integrated assembly into boot/aweloader/src/uefi_main.rs: the loader now builds a BootInfo over a loader-owned static (regions array + info) and emits AWEOS:UEFI:BOOTINFO:PASS regions=<N> reserved_bytes=<len> descriptors=<D> before the existing fail-closed trust-root check. Assembly failures emit AWEOS:UEFI:BOOTINFO:FAIL with a fail-reason marker and stop the boot.
- Registered the module in boot/aweloader/src/lib.rs.
- Strengthened the OVMF smoke gate in .github/workflows/boot-image.yml to require the new BOOTINFO:PASS marker with a nonzero reserved byte count.

## Test coverage added

- Nine host tests in boot_info.rs: valid assembly and pointer/count agreement, mid-region split with exact before/reserved/after bounds, full containment, non-usable memory untouched, empty/overflowing loader ranges, snapshot capacity, split-capacity exhaustion, idempotent re-assembly, and an empty snapshot with only the loader range.

## Validation state (interim, exact-head CI in progress)

- PR #106 opened for this branch. A rustfmt-only bot commit was applied by the repository formatting workflow after the source commit; the branch head is a formatting-only follow-up of the source commit 1c3cf106c647d2e21da7f7e9070da496499f05b7.
- CI Diagnostics on an interim branch head reported CLIPPY_SELFTEST_EXIT=0 (kernel clippy with the selftest feature passed) and the kernel-bin selftest check completed. An earlier "virtio test step failure" diagnostics comment reported an unavailable test log on that interim head and must be rechecked on this final validation head. The mergeable state returned to clean after the diagnostics-only findings, which is treated as provisional until this final head finishes all workflows.
- No local Rust/QEMU toolchain exists in the automation environment; no local result is claimed. Exact-head Actions runs are still in progress; the OVMF job must show BOOTINFO:PASS in the debug log, and all workflow families must finish success, before the change is considered validated. Do not merge until then.

## Remaining blockers

- The UEFI path still does not load a signed kernel image, call ExitBootServices, or transfer control to CellKernel; the trust root remains empty by design and boot stays fail-closed.
- BootInfo.framebuffer/acpi/device_tree/kernel_base remain zero: no claim of populated platform data.
- Durable VirtIO block I/O and NIC-backed two-node CellNet remain separate milestones.

## Next priorities

1. Validate exact-head CI, then keep or correct the OVMF gate.
2. Implement the firmware file-loading path for a signed kernel image and wire secure_handoff() to the loaded bytes.
3. Design the retry-safe ExitBootServices transaction and the UEFI-to-kernel control transfer against the assembled BootInfo.
