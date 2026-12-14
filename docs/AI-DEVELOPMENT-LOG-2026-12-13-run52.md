# Run 52 - 2026-12-13 - AWEOS UEFI ExitBootServices transaction (main-only)

## Start-of-session audit

- main head at session start: `d214468d` (Run 51 evidence, 2026-12-13) on top of Run 50's
  `0b3f343b` firmware kernel-file loading. Run 51's four commits restored the loader build,
  fixed the Simple File System protocol GUID, the test path case, and the test vec import.
- Branch check: work performed exclusively on `main`; no branches created, no PRs, no force push.
- All prior commits preserved; single additive commit on main.

## Implemented this run: retry-safe ExitBootServices transaction

Run 50/51 documented next priority. Before this run, the verified-kernel path stopped at
`EXIT_BOOT_SERVICES_NOT_IMPLEMENTED`. This run closes that gap:

- New `boot/aweloader/src/exit_boot.rs` (host-testable, no_std):
  - `EXIT_BOOT_MAP_BYTES` (64 KiB) static BSS transaction buffer - never pool memory, so it
    survives the loss of Boot Services and no allocation can invalidate it mid-transaction;
  - `ExitBootError` (8 fail-closed variants) with stable serial reason strings;
  - `descriptor_stride_ok`, `coverage_ok` (every required loader-owned range must be fully
    covered by usable conventional memory in the recaptured map), `accept_recapture`
    (stride + normalization + coverage validation before the point of no return),
    `map_key_changed`;
  - `MAX_EXIT_BOOT_RETRIES = 8` bounded retry contract;
  - 13 unit tests including coverage rejection across usable/reserved boundaries,
    unsorted/overlapping map rejection, lost-coverage rejection, empty-buffer rejection.
- `uefi_main.rs` wiring:
  - new `ExitBootServicesFn` ABI type and `exit_boot_transaction`: recapture the map into the
    static buffer after loader allocations (the firmware file load allocated pool memory),
    validate stride/version/bounds, run `accept_recapture` with the required ranges
    (loader boot state + loaded kernel image bytes), then call ExitBootServices;
    `EFI_INVALID_PARAMETER` (map invalidated under the loader) retries the bounded transaction;
    every other failure is fail-closed with an `AWEOS:UEFI:EBS:FAILED:<reason>` marker;
  - on success: `AWEOS:UEFI:EBS:DONE` + `AWEOS:UEFI:EBS:KERNEL_ENTRY_PENDING` serial markers,
    then a disabled-interrupt halt (`cli; hlt`) - the kernel-entry transfer is the next
    milestone and the loader must never return into firmware after ExitBootServices.

## Honest status

- Written and compile-tested through CI (pending at run end; no pass claimed).
- The verified-kernel path itself remains gated by the empty trust root
  (`BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED`): boot still fails closed before verification and
  before the new transaction until a signing key is provisioned. The transaction code is
  exercised by unit tests, not yet by an OVMF boot with a verified image.
- Not yet done: kernel entry transfer (CR3/entry contract), test-signed KERNEL.EWI in the
  image pipeline to exercise the verified path end-to-end in OVMF.

## Next-run priorities

1. Inspect exact-main CI for this commit; fix any compile/clippy/test findings on main.
2. Produce a test-signed `KERNEL.EWI` + provisioned trust root in the image pipeline so the
   verified path (and therefore the new ExitBootServices transaction) can be exercised in OVMF.
3. Kernel-entry transfer after ExitBootServices: fixed entry contract, BootInfo pointer
   passing, and the first kernel-owned serial marker post-EBS.

## Correction during this run

- The initial Run 52 commit (b8d171ad) accidentally pushed a placeholder body for
  `exit_boot.rs`; commit c581da92 replaced it with the full module in a follow-up additive
  commit on main (no history rewrite). Verified on main: the module carries the full
  implementation and its 14 unit tests, and `uefi_main.rs` wires the transaction.
