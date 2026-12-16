# Run 57 engineering report — 2026-12-16

## Baseline and repository discipline

- Resumed from exact main head af01da6da64ee99fec53494850ac67546f592703 after Run 56.
- Recursive tree: 513 paths, not truncated. Rust workspace: 30 members.
- Inspected the full tree and workspace manifests, boot/UEFI source, ELF planner, memory/process/syscall/IPC/cell code, VirtIO/storage/network services, AWOSA/app admission, AYUI and sample apps, image builders, installer workflows, project status/readiness, roadmap and previous run reports.
- Used only the remote main ref. No local checkout or local Rust/QEMU toolchain was available. Existing open PRs #55 and #64 were not modified. No branch was checked out or pushed; no PR, force push, history rewrite or ref deletion occurred.

## CI diagnosis and recovery

The Run 56 main head had four failing workflow families. The exact logs showed:
- rustfmt drift in boot/aweloader/src/kernel_image.rs;
- a minimal ELF test fixture used file offset 120 while its entry address had low 12 bits 176, correctly triggering the ELF congruence check;
- a non-readable-segment test used a single program header but retained a file offset intended for a two-header fixture, so its declared file range exceeded the test image by 56 bytes.

The test fixtures were corrected without changing the ELF planner's production validation. The one-header permission fixture now uses its own table-end offset and disables alignment only because alignment is not the property under test. The minimal valid fixture uses FIXTURE_OFFSET, preserving the ELF congruence invariant.

The first corrected code checkpoint, ab4173c4c67fae0a30fb445560c8237808ecb6d4, passed all seven workflow families. The aweloader suite reported 119 passed and the kernel suite 503 passed.

## Verified ELF planning integration

The next Run 56 priority was completed in source:

- kernel_image.rs now exposes plan_verified_kernel(), which accepts only a VerifiedImage. It rejects non-x86_64 architecture, obtains the exact payload slice covered by the verified digest, calls the bounded ELF64 ET_EXEC/PT_LOAD planner and requires the ELF entry point to equal the signed manifest entry point.
- uefi_main.rs invokes the planner only after secure_handoff() succeeds. Invalid payload range, unsupported architecture, entry mismatch and invalid ELF all return a fail-closed EFI status before ExitBootServices. The success marker reports segment count and bounded memory footprint.
- The planner is validation-only. It does not allocate destination frames, copy segment bytes, establish page permissions, create a stack, build page tables or transfer control.
- handoff.rs gained three integration tests using a correctly signed test payload: valid signed ELF plans successfully; a signed but malformed ELF is rejected; a signed manifest whose entry differs from the ELF entry is rejected.
- The test fixture refactor preserves the original signed-image test payload behavior. The test ELF has one RX PT_LOAD segment with matching file-offset/virtual-address page offsets and a bounded file range.
- Follow-up corrections fixed the Rust ELF magic byte escape, UEFI debug newline escapes, module-level documentation ordering and one rustfmt line-wrap. The final code head is d478ef9354929ee96240d31f388ad02d0d93f29b.

## Exact-head validation

All seven workflow families passed on code head d478ef9354929ee96240d31f388ad02d0d93f29b:

| Workflow | Run ID | Result |
|---|---:|---|
| CI Pipeline | 49832202967 | success |
| Quality Gate | 49832202872 | success |
| Bootable Image Pipeline | 49832202816 | success |
| VirtIO Runtime | 49832202912 | success |
| Multi-Architecture Images | 49832202845 | success |
| Cloud Security Gate | 49832202910 | success |
| AOSIN Cross-Platform Installers | 49832202914 | success |

Quality Gate reported 122 aweloader tests and 503 kernel tests passing. Workspace formatting, workspace check/tests/Clippy and the x86_64 UEFI target check/Clippy passed. The exception-injection self-test and cloud release contract also passed.

### Boot/runtime evidence and limits

- OVMF: UEFI ENTRY, ALLOCATOR and MEMMAP markers passed. The memory map had 114 descriptors and normalized usable bytes 487,288,832. The ESP has no KERNEL.EWI and the production trust arrays are empty, so OVMF emitted KERNEL:FILE_NOT_FOUND and BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED. BOOTINFO:FINAL_MAP_DEFERRED was present and EBS:DONE was absent. The new planner was not reached by this firmware run. The diagnostic QEMU process ended at its configured 20-second timeout after the required markers; the workflow passed.
- GRUB/Multiboot2 ISO: QEMU reached the kernel-alive marker. This is separate from UEFI handoff.
- VirtIO: QEMU exposed the VirtIO block transport and booted the kernel. This does not prove block request/completion, read-after-write, flush, filesystem persistence or physical hardware compatibility.
- Multi-Architecture Images: workflow artifact build passed; this is not evidence of ARM64 or RISC-V runtime support.
- AOSIN: Linux and Windows GUI/CLI installer artifacts built; this is not an OS disk-install test.

## Source-audit findings that still block a usable OS

- kernel/src/syscall/dispatch.rs returns ERR_NOT_IMPLEMENTED for all nine known syscalls. This is intentionally fail-closed but means no real syscall-driven user process execution.
- Address-space code remains bounded metadata and user-range validation, not a live user address-space switch or hardware-enforced cell/process isolation.
- services/storaged explicitly states it does not perform device I/O, durable filesystem writes or copy-on-write snapshots.
- services/netd maintains interface/socket/firewall tables but has no demonstrated NIC packet datapath; services/cellnetd is transport-neutral and does not open sockets.
- AYUI has framebuffer/compositor primitives, but the inspected file manager uses five static entries and a preset mounted flag, while the terminal returns canned command responses. These apps are not connected to real storage, process execution, display or input paths.
- initd/appd registries and package admission contracts are not proof of a native executable loader or live service supervision.

## Next priorities

1. Produce a CI-only signed KERNEL.EWI with an ephemeral signing key and test-only trust root; never commit a private key or weaken the production trust policy. Under OVMF, prove the valid image path through successful ExitBootServices and reject unsigned, tampered, unknown-key and rollback images.
2. Implement bounded physical segment allocation/copy, permission-aware page mappings, stack setup and BootInfo ownership. Validate the kernel entry ABI and control transfer in QEMU.
3. Continue with live CR3/address-space activation, authoritative syscall dispatch, durable VirtIO storage, NIC-backed networking, native service loading and real display/input integration.
