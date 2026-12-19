# Run 66 — AWEFS Run 64 blocker remediation (criteria 1-6)

**Date:** 2026-12-19
**Repository:** `ARARAT33/AWE_OS_Cellkernel`
**Starting main:** `130d0e5abd3829d815e711cf4bef87c22cd8ae99`
**Policy:** `main` only; no branch, PR, force-push or history rewrite.

## 1. Baseline

- Default branch and active ref are both `main`; the exact starting ref was
  `130d0e5a` (Run 65 triage documentation).
- Run 65 established that Run 64's AWEFS source did not compile (E0425 `seq`,
  E0596 mutable-device) and had five correctness findings. This run implements
  the acceptance criteria 1-6 from Run 65; criterion 8 (storaged integration
  and QEMU reboot proof) remains gated on full CI.

## 2. Changes (kernel/src/storage/awefs.rs)

1. **Non-overlapping, versioned superblock.** `SUPERBLOCK_SIZE` is now 72:
   fields end at byte 64, the CRC occupies bytes 64..68, bytes 68..72 stay
   zero and are validated as zero on decode. The stored header length and
   version are both validated. `AWEFS_VERSION` bumped to 2 so Run 64-format
   media can never be mounted. Regression tests: magic bit-flip, field
   bit-flip under the CRC, forged header length with a reseated CRC, and
   unknown version with a reseated CRC.
2. **Persistent allocation bitmap.** `mount` now reads and validates the
   on-disk bitmap before journal replay (`load_bitmap`); any bit outside the
   managed data region fails closed with the new `BitmapCorrupt` error.
   `alloc_block`/`free_block` write their bitmap block back and flush before
   returning, so allocation state is durable before any data write.
   Regression tests: bitmap durability across remount, crash during the
   allocation flush leaves the block free, out-of-region bit rejection.
3. **Writes require allocation.** `write_block` now rejects unallocated
   blocks with `InvalidBlock` like `read_block` already did.
4. **Journal header integrity.** Headers now carry `AWJ1` magic, version,
   length and a CRC over their first 28 bytes. All-zero blocks are free
   slots; any invalid header is cleared durably and counted as
   `cleared_invalid`, never replayed. Regression test: torn journal header is
   cleared, not replayed, and the target keeps its old data.
5. **Compile fixes.** `write_block` now binds `seq` before building the
   header (E0425) and `mount` takes `mut device` (E0596).
6. The `pub use awefs::...` re-export in `kernel/src/storage/mod.rs` was
   reformatted to satisfy `cargo fmt --check`.

## 3. Honest limits

- The execution container has no Rust toolchain: no local fmt, clippy, test
  or compile run happened, and no CI pass is claimed. CI is authoritative.
- AWEFS is still not connected to storaged or the boot GPT scan, and there is
  no QEMU format/write/reboot/remount proof yet. Those remain criterion 8.

## 4. Next run acceptance

1. Read exact-head CI; fix any fmt/clippy/test finding in this diff.
2. When all storage crash tests and workspace CI pass, proceed to criterion
   8: single-owner block-device handle in storaged and a QEMU format -> write
   -> reboot -> remount -> read test.
