# Run 54 — 2026-12-14 — kernel-file multi-volume scan fix (main-only)

## Baseline

- Repository: `ARARAT33/AWE_OS_Cellkernel`; target branch: `main` only.
- Baseline head: `3d5a87d0a34883845959a67be025cd8e8f4df608` (Run 53 docs + CI evidence).
- Open PRs #55 and #64 remain untouched. No branch, PR, force push or history rewrite was used.

## What this run changed

Implements priority 1 from the Run 53 source audit: the UEFI loader's
`open_kernel_file` previously returned `FILE_NOT_FOUND` immediately when the
first Simple File System volume lacked `\\EFI\\AWEOS\\KERNEL.EWI`, so on
multi-volume systems a legitimate kernel on a later volume was never seen.

1. `volume_scan_step` (new, pure, host-tested): per-volume decision helper. Only
   a successful open with a non-null handle is accepted; `EFI_FILE_NOT_FOUND`
   and every firmware error now continue the scan. `FILE_NOT_FOUND` is reported
   only after every handle has been checked.
2. `parse_handle_count` (new, pure, host-tested): the LocateHandle answer byte
   count must be non-zero and an exact multiple of the handle size; a truncated
   or oversized answer now fails closed with `LOCATE_SIZE_INVALID` instead of
   silently truncating the volume list.
3. Six new unit tests in `boot/aweloader/src/uefi_main.rs` (`volume_scan_tests`)
   covering accept, not-found-keeps-scanning, firmware-error-keeps-scanning,
   null-handle rejection, and exact/truncated handle-count parsing.

No other loader or kernel source was changed. The EBS transaction, trust root
and fail-closed behavior are unchanged.

## Validation and honesty

- This container has no Cargo/rustc/QEMU toolchain, so no local build, clippy
  or unit-test execution is claimed; CI is pending on the pushed head and no
  pass is claimed in this document.
- The fix is in the unsafe UEFI path: it is covered by pure host tests of the
  decision logic, not by firmware execution; OVMF multi-volume behavior is not
  yet exercised and no boot pass is claimed.

## Next-run priorities (unchanged from Run 53)

1. Positive signed-image OVMF path: CI-only ephemeral Ed25519 key, test-only
   trust-root feature, signed `KERNEL.EWI` at the reserved ESP path.
2. Negative OVMF security cases: unsigned, tampered payload/manifest and
   unknown-key images must be rejected before ExitBootServices.
3. ELF64 `PT_LOAD` planning/copy/zero and the UEFI-to-kernel control transfer,
   only after the verified path executes in OVMF.
4. Then the wider vertical slices: real block persistence, NIC-backed CellNet,
   Ring 3 isolation, AWOSA execution, AYUI hardware integration.
