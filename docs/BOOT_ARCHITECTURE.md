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

## Current x86_64 UEFI handoff state (2026-12-17)

The UEFI source now contains a full signed-image handoff path at the code level:

1. UEFI entry and bounded volume/file discovery locate a KERNEL.EWI candidate.
2. secure_handoff() validates the signed container and yields a VerifiedImage; the production trust arrays remain empty, while the test-trust-root feature is test-only.
3. plan_verified_kernel() accepts only the verified payload and validates x86_64 ELF64 ET_EXEC / PT_LOAD headers, segment bounds/alignment/non-overlap, W^X and manifest/ELF entry-point agreement.
4. The transfer plan reserves the kernel segments and stack guard. The loader obtains the final firmware memory map and performs the retry-safe ExitBootServices transaction.
5. The physical-memory backend copies segment bytes and zeroes BSS, then the x86 compatibility transfer enters the kernel bootstrap path.

The positive test harness `scripts/qemu-uefi-test-boot.sh` is now invoked by the Bootable Image Pipeline. It builds a separate test loader with an ephemeral public key; the production loader artifact is not given that key. On OVMF the valid image reports:

- `KERNEL:VERIFIED` and `PLAN:PASS segments=5`, with entry at physical `0x101000`;
- `EBS:DONE` and `BOOTINFO:FINAL:PASS regions=116 descriptors=116`;
- `KERNEL:COPY:PASS steps=5 copied=531981 zeroed=864288`;
- `KERNEL:TRANSFER:COMPAT`, followed by the serial markers `AWEOS boot: x86_64 UEFI entry`, `kernel state = RUNNING` and `kernel is alive`.

The same harness flips a byte in the signed payload and requires `KERNEL:VERIFY:REJECTED` before `EBS:DONE`; the tampered serial log contains no kernel-entry/alive marker. The test trust root reports `production_trust=0`. This validates AWEOS's own test-image signature gate, not firmware Secure Boot or a provisioned production key.

The extended `scripts/qemu-boot-smoke.sh` is also run by CI and passes direct kernel boot, BIOS stage1, GRUB/Multiboot2 ISO, production UEFI fail-closed, interactive serial-shell/RAMFS operations and VirtIO block read/write/flush/readback/restore. The production OVMF path still requires `KERNEL:FILE_NOT_FOUND` / `TRUST_ROOT_NOT_CONFIGURED` and must not reach `EBS:DONE`.

The x86_64 boot path is therefore emulator-tested through a positive test-signed UEFI handoff and a separate production fail-closed path. Production trust arrays remain empty; no physical UEFI hardware or firmware Secure Boot configuration has been tested.

## Design requirement

The common protocol is intentionally tiny. Hardware-specific code belongs in adapters, not in the portable kernel. This permits the same higher layers to run on desktops, servers, phones and embedded boards.

## Validation

A boot target is considered supported only after successful boot and automated smoke tests on a real target or a reproducible emulator. 32/64-bit support means that the corresponding toolchain, ABI, boot entry, pointer width, page-table format and scheduler context are implemented and tested; it is not merely a label in a configuration file.



## Historical UEFI volume discovery evidence — 2026-12-15

The loader accepts a file handle only when UEFI `Open()` returns `EFI_SUCCESS` and a non-null handle. Failed-call output pointers are not treated as owned handles. The volume-scan decision and handle-count validation are in the host-testable `aweloader::volume_scan` library module; seven tests execute under the workspace test harness. Source commit `e4cd0e8` passed all seven CI workflow families.

The OVMF smoke still demonstrates only UEFI entry, allocator and memory-map validation followed by fail-closed rejection because `KERNEL.EWI` is absent and the production trust root is not configured. It does not reach `ExitBootServices` or transfer control to CellKernel. The separate GRUB/Multiboot2 ISO boot result must not be conflated with UEFI handoff.
