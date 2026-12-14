# Run 50 — 2026-12-12: firmware kernel-file loading wired to the secure-handoff contract

## Audit at run start

- main head: 12cff6cf (merge of PR #106, Run 49: UEFI BootInfo population and loader-owned page reservations; 18/18 checks validated on head 05fdaba before merge).
- Work is done directly on main per the standing directive; no branches, no PRs, no history rewrite, no force push.
- Run 49's documented next priorities were: (2) implement the firmware file-loading path for a signed kernel image and wire secure_handoff() to the loaded bytes, (3) design the retry-safe ExitBootServices transaction. This run implements (2).

## Changes (direct commits to main)

- New boot/aweloader/src/firmware_load.rs: firmware-agnostic, host-testable, no_std kernel-image loading.
  - SequentialImageSource trait: sequential reads with Ok(0) as end of file; firmware failures must be errors, never silent truncation.
  - load_kernel_image reads in 64 KiB chunks, caps the image fail-closed at 16 MiB, and rejects empty results and results smaller than the smallest signed image (MANIFEST_WIRE_SIZE + SIGNATURE_BLOCK_SIZE).
  - utf16_path converts the reserved ASCII path \EFI\AWEOS\KERNEL.EWI into a bounded NUL-terminated UTF-16 string, rejecting empty, non-ASCII, embedded-NUL and oversized paths.
  - 7 host tests: exact bytes across chunk boundaries, empty file, undersized file, over-cap rejection, exact-cap acceptance, read-error propagation, path conversion.
- boot/aweloader/src/uefi_main.rs: the UEFI entry now opens the reserved kernel image on the EFI System Partition through the Simple File System protocol (LocateHandle by protocol -> HandleProtocol -> OpenVolume -> Open) and loads it with the shared module. Outcomes are serial-marked AWEOS:UEFI:KERNEL:LOADED / KERNEL:FILE_NOT_FOUND / KERNEL:LOAD_FAILED:<reason>. Loading bytes executes nothing; the empty-trust-root gate still stops the boot. When a trust root is provisioned, the loaded bytes must pass secure_handoff(): a verified image prints KERNEL:VERIFIED and stops with BOOT_BLOCKED:EXIT_BOOT_SERVICES_NOT_IMPLEMENTED; a rejected image stops with KERNEL:VERIFY:REJECTED and EFI_SECURITY_VIOLATION. EFI file handles and root directories are closed after use; the unimplemented final block now reports BOOT_BLOCKED:NO_VERIFIED_IMAGE.
- boot/aweloader/src/lib.rs: registered firmware_load.

## Test coverage

- 7 new host tests in firmware_load.rs; existing handoff, trust and boot_info suites are unchanged and still cover verification and BootInfo assembly.

## Validation state

- No local Rust/QEMU toolchain in the automation environment; no local result claimed. Exact-head Actions runs are pending on the new main commit. The OVMF job must still show BOOTINFO:PASS; it may now additionally show KERNEL:FILE_NOT_FOUND because the CI image does not ship KERNEL.EWI. No pass claimed at run end.

## Honest limits

- No trust root is provisioned: the loader exercises the file-loading path mechanically but cannot yet verify and boot a real kernel; boot remains fail-closed.
- KERNEL.EWI is not yet produced by the image pipeline, so OVMF runs exercise the not-found path only.
- ExitBootServices and the actual control transfer remain unimplemented (next milestone).
- File loading allocates from the UEFI pool allocator, which invalidates the captured memory map; the future ExitBootServices transaction must recapture the map immediately before ExitBootServices.
- x86_64 only; no ARM64/RISC-V loader changes.
