# 2026-12-12 — Run 49: harden UEFI BootInfo reservations and validate the OVMF path

## Baseline and repository audit

- Resumed PR #106 on branch feat/uefi-bootinfo-population-2026-12-11. The base main head was b52d807076dbd034509d3167e1691045f6687326; the PR remained open and unmerged.
- Inspected the latest commits, branches, open pull requests, workflow runs/jobs, previous Run 48 report, PROJECT_STATUS.md, PRODUCT_READINESS.md, the Rust workspace, UEFI boot path, boot protocol, kernel memory reservation, process/scheduler, cell runtime, IPC/capabilities, networking, CellNet, storage, driver, AWOSA/package and AYUI modules.
- Confirmed that the local cell runtime is a bounded lifecycle/IPC manager bound to ProcessManager processes; it does not create per-cell address spaces or prove memory isolation. The preemptive scheduler remains single-CPU ring-0 kernel-thread scheduling. The syscall dispatcher rejects all known operations as NOT_IMPLEMENTED until authoritative process, capability and user-memory contexts exist.
- Confirmed that the UEFI application still intentionally stops before loading or transferring control to a kernel because no immutable production trust root is provisioned. The GRUB/Multiboot2 ISO path is a separate x86_64 kernel boot path.
- Confirmed the broader runtime limits: CellNet has authenticated/encrypted protocol state machines but no proven NIC/socket multi-node transport; storaged has bounded metadata/cache contracts but no durable device I/O or filesystem persistence; AWOSA remains a small format contract rather than a complete service runtime; AYUI has a software framebuffer/compositor foundation, not a hardware-backed native desktop. ARM64/RISC-V image/runtime support is not proven.

## Source changes on the existing PR branch

- Hardened boot/aweloader/src/boot_info.rs:
  - Round loader-owned byte ranges outwards to 4 KiB UEFI pages before reserving them.
  - Require the complete page-rounded range to be covered by contiguous validated firmware descriptors; holes or unmapped ranges now fail closed.
  - Convert overlapping USABLE and RECLAIMABLE spans to RESERVED so later reclamation cannot release live loader state.
  - Preserve already RESERVED firmware descriptors and reject an MMIO overlap.
  - Revalidate nonempty ranges, overflow, known region kinds, reserved-field values, sorted order and non-overlap before publishing BootInfo.
  - Add Default for BootRegions and derive the capacity from the UEFI normalized-map limit.
- Fixed test assumptions in boot_info.rs:
  - An empty normalized map now uses NormalizedMemoryMap::empty() rather than passing an invalid zero-byte firmware buffer through the parser.
  - The exact 256-region limit is tested as accepted; parser-level overflow is already covered by the UEFI normalizer tests.
  - The split-capacity case now uses adjacent descriptors and partial first/last page overlaps to exercise the actual 256-slot output bound.
  - Added tests for outward page rounding, adjacent-descriptor coverage, map holes, uncovered ranges, reclaimable memory, MMIO rejection and exact-capacity acceptance.
- Fixed boot/aweloader/src/uefi_main.rs:
  - Access the immutable static wrapper through UnsafeCell::get() instead of addr_of_mut! on an immutable static, fixing the exact E0596 compiler error from the UEFI target build.
  - Map the new typed loader-range errors to the fail-closed UEFI diagnostic marker.
- No existing code was deleted. No force push, branch deletion, merge, or default-branch write was performed.

## Exact CI/runtime evidence observed before the documentation commit

- UEFI loader check: passed on source head afd3e909a7d23e4f30bc5c2274d54d7efc3e2200 after the UnsafeCell access correction.
- CI Diagnostics: kernel-selftest Clippy exit 0, kernel-bin selftest check exit 0, and cargo test --workspace --all-targets exit 0 on the same code/workflow attempt.
- Bootable Image Pipeline: passed. OVMF executed the EFI application and emitted:
  - AWEOS:UEFI:ENTRY:PASS
  - AWEOS:UEFI:ALLOCATOR:PASS
  - AWEOS:UEFI:MEMMAP:PASS descriptors=115 usable=12 regions=115 (a second boot trace observed 114 descriptors/regions)
  - AWEOS:UEFI:BOOTINFO:PASS regions=115 reserved_bytes=6256 descriptors=115 (the second trace reported 114 regions and the same 6256 reserved bytes)
  - AWEOS:UEFI:BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED
- The 20-second QEMU exit status 124 was expected: the UEFI application deliberately stops at the empty trust-root gate. The markers prove UEFI application entry, allocator probe, normalized memory-map capture and BootInfo assembly; they do not prove signed kernel loading, ExitBootServices, or UEFI-to-kernel handoff.
- The separate GRUB ISO QEMU smoke reported ISO Boot Successful! The exception-injection QEMU self-test passed 1/1.
- The workflow named Multi-Architecture Images completed successfully, but its current artifact builder still produces only x86_64 BIOS/UEFI variants. This is not ARM64 or RISC-V validation.
- The safe-branch integration audit passed.
- The workspace Quality Gate, main CI Pipeline, Cloud Security Gate and VirtIO Runtime attempts on the pre-rustfmt source head failed at cargo fmt --all -- --check because uefi_main.rs had one line-wrap mismatch. Their later build/test steps were skipped; these failures are not test failures. The rustfmt-fix workflow applied formatting-only commit 715e592a14581148548836c144b04dc13d7df939.
- The current PR head after that formatter commit is 715e592a14581148548836c144b04dc13d7df939. The formatter-created head requires a new user-authored commit to trigger fresh exact-head workflow validation. Therefore no all-checks-passed or merge-ready claim is made in this report.

## Changed files

- boot/aweloader/src/boot_info.rs
- boot/aweloader/src/uefi_main.rs
- docs/AI-DEVELOPMENT-LOG-2026-12-12-run49.md
- docs/AI-DEVELOPMENT-LOG.md

## Remaining blockers

- The UEFI path does not yet load a signed kernel from firmware storage, provision a production immutable trust root, call secure_handoff() on the loaded bytes, execute a retry-safe ExitBootServices transaction, or transfer control to CellKernel.
- BootInfo framebuffer, ACPI RSDP, device-tree and kernel image fields are not populated by this milestone.
- The BootInfo pointer/descriptor storage is prepared in loader-owned static memory and reserved in the map, but the kernel has not yet consumed this UEFI handoff.
- No production Ring 3 process isolation, CR3/TLB activation, SMP scheduler, durable filesystem, NIC-backed multi-node CellNet, or ARM64/RISC-V runtime is established.

## Next priorities

1. Re-run every PR workflow on the current formatted/documented head and inspect the exact-head results; do not merge if any required job is failed, skipped unexpectedly, or action_required.
2. Preserve the OVMF marker assertions and verify the BootInfo map/reservation behavior remains stable on the new exact head.
3. Implement bounded UEFI Simple File System kernel-image loading, then verify the exact loaded bytes with the existing signed-image handoff contract and an intentionally provisioned test trust root.
4. Design and test the retry-safe ExitBootServices memory-map/key transaction; only then add the architecture-specific transfer into CellKernel.
5. Keep kernel process isolation, real VirtIO block I/O/flush, NIC-backed two-node CellNet, AWOSA runtime execution, AYUI hardware integration and architecture ports as separate evidence-gated milestones.
