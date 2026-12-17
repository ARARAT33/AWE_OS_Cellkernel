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

## Current x86_64 UEFI evidence (2026-12-14)

The repository now contains an x86_64 UEFI application that is executed by OVMF from the removable-media fallback path. The current smoke gate validates the entry marker, UEFI pool allocator probe, initial memory-map parsing/normalization and the fail-closed state. The current image does not contain `\\EFI\\AWEOS\\KERNEL.EWI`, and the immutable production trust configuration is empty, so OVMF intentionally stops before the verified-image and ExitBootServices path.

The source includes a bounded signed-image file loader, the Ed25519/SHA-256 `secure_handoff()` call path and a retry-bounded ExitBootServices transaction. Those latter stages are not yet positively exercised in firmware. The transaction's successful path currently halts at `KERNEL_ENTRY_PENDING`; there is no UEFI ELF segment loader or UEFI-to-kernel control transfer. The separate GRUB/Multiboot2 QEMU smoke reaches the kernel's alive marker but is not evidence for the UEFI handoff.

## Design requirement

The common protocol is intentionally tiny. Hardware-specific code belongs in adapters, not in the portable kernel. This permits the same higher layers to run on desktops, servers, phones and embedded boards.

## Validation

A boot target is considered supported only after successful boot and automated smoke tests on a real target or a reproducible emulator. 32/64-bit support means that the corresponding toolchain, ABI, boot entry, pointer width, page-table format and scheduler context are implemented and tested; it is not merely a label in a configuration file.



## UEFI volume discovery evidence — 2026-12-15

The loader accepts a file handle only when UEFI `Open()` returns `EFI_SUCCESS` and a non-null handle. Failed-call output pointers are not treated as owned handles. The volume-scan decision and handle-count validation are in the host-testable `aweloader::volume_scan` library module; seven tests execute under the workspace test harness. Source commit `e4cd0e8` passed all seven CI workflow families.

The OVMF smoke still demonstrates only UEFI entry, allocator and memory-map validation followed by fail-closed rejection because `KERNEL.EWI` is absent and the production trust root is not configured. It does not reach `ExitBootServices` or transfer control to CellKernel. The separate GRUB/Multiboot2 ISO boot result must not be conflated with UEFI handoff.
