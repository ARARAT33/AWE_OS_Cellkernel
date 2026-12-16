# AWEOS Universal Boot Architecture

AWEOS does not use one magical boot binary for every machine. It uses a common boot protocol with small architecture-specific entry adapters.

## Target families

| Family | 32-bit | 64-bit | Initial target |
|---|---:|---:|---|
| x86 | yes | yes | BIOS/UEFI PCs |
| ARM | yes | yes | embedded/mobile/boards |
| RISC-V | yes | yes | boards/SoCs |

## Common boot contract

The boot stage provides:

- kernel image and module locations
- memory map
- CPU topology
- firmware/device-tree information
- framebuffer when available
- random seed when firmware supplies one
- boot command line
- verified-image metadata

The kernel then performs architecture-specific CPU, MMU and interrupt setup.

## Boot stages

```text
Firmware
  -> AWE Boot Adapter
  -> image verification
  -> memory map / hardware description
  -> architecture entry
  -> CellKernel early init
  -> SMP / MMU / interrupts
  -> init service
```

## Current x86_64 UEFI evidence (2026-12-16)

The x86_64 UEFI application executes from the removable-media fallback path under OVMF. The smoke validates UEFI entry, the pool allocator probe and initial memory-map parsing/normalization. The image has no KERNEL.EWI and the immutable production trust configuration is empty, so the firmware run stops at the expected fail-closed result.

The source path now calls secure_handoff() and, after successful verification, plan_verified_kernel(). That planner accepts only x86_64 ELF64 ET_EXEC images, validates PT_LOAD bounds, permissions, alignment/congruence, W^X, overlap and the signed-manifest/ELF entry match. Host integration tests cover a valid signed ELF, a signed malformed payload and an entry mismatch. It is a plan only: there is no segment copy, page-table mapping, stack construction or control transfer.

The current OVMF log reports ENTRY:PASS, ALLOCATOR:PASS, MEMMAP:PASS (114 descriptors; normalized usable bytes 487,288,832), KERNEL:FILE_NOT_FOUND and BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED. It requires BOOTINFO:FINAL_MAP_DEFERRED and absence of EBS:DONE. Therefore the verified-image planner and successful ExitBootServices path are not exercised in firmware. The separate GRUB/Multiboot2 QEMU smoke reaches the kernel-alive marker but is not evidence of UEFI handoff.

## Design requirement

The common protocol is intentionally tiny. Hardware-specific code belongs in adapters, not in the portable kernel. This permits the same higher layers to run on desktops, servers, phones and embedded boards.

## Validation

A boot target is considered supported only after successful boot and automated smoke tests on a real target or a reproducible emulator. 32/64-bit support means that the corresponding toolchain, ABI, boot entry, pointer width, page-table format and scheduler context are implemented and tested; it is not merely a label in a configuration file.



## UEFI volume discovery evidence — 2026-12-15

The loader accepts a file handle only when UEFI `Open()` returns `EFI_SUCCESS` and a non-null handle. Failed-call output pointers are not treated as owned handles. The volume-scan decision and handle-count validation are in the host-testable `aweloader::volume_scan` library module; seven tests execute under the workspace test harness. Source commit `e4cd0e8` passed all seven CI workflow families.

The OVMF smoke still demonstrates only UEFI entry, allocator and memory-map validation followed by fail-closed rejection because `KERNEL.EWI` is absent and the production trust root is not configured. It does not reach `ExitBootServices` or transfer control to CellKernel. The separate GRUB/Multiboot2 ISO boot result must not be conflated with UEFI handoff.
