# Run 68 — AWEFS bitmap bounds safety and test compilation restoration

**Date:** 2026-12-20  
**Repository:** `ARARAT33/AWE_OS_Cellkernel`  
**Starting main:** `1c38948f6138f80af51841bb09932d5c8b540b39` (Run 67 docs head)  
**Policy:** `main` only; no branch, PR, force-push or history rewrite.

## 1. Baseline

- Confirmed the default branch is `main` at `1c38948`; no other ref was used.
- Run 67 held all source changes because this execution environment has no
  Rust toolchain. This run takes the opposite, CI-validated path: the six
  E0277 test-compilation errors, the two `clippy::chunks_exact_to_as_chunks`
  errors and the Run 67 bitmap bounds defect were fixed in source and pushed
  directly to `main`, with GitHub Actions (rustfmt check, workspace tests,
  strict Clippy, bare-metal builds, QEMU/UEFI smokes) as the validation
  environment. Validation status below is updated only from completed CI
  logs; until then this run makes no tested/validated claim.

## 2. Source changes (`kernel/src/storage/awefs.rs`)

1. **Bitmap bounds safety (Run 67 finding):** the in-memory bitmap is 64
   64-bit words (`BITMAP_WORDS`, now a named module constant) while an
   on-disk bitmap block holds 512 words.
   - `load_bitmap()` no longer indexes the in-memory array for words at or
     beyond `BITMAP_WORDS`; such words are zero padding (any nonzero word
     beyond the managed data region is already rejected as
     `BitmapCorrupt` by the existing validity mask, which also covers all
     out-of-capacity words).
   - `sync_bitmap()` serializes every word not represented in memory as
     zero instead of indexing out of bounds.
2. **Test compilation (six E0277 errors):** all six test-side
   `Result::unwrap_err()` calls were replaced with `.err().expect(...)`
   extraction, avoiding any `Debug` requirement on the device-owning
   `AwefsVolume<FaultyDisk>` success type.
3. **Clippy:** the two `chunks_exact`/`chunks_exact_mut` sites now use
   `as_chunks::<8>()`/`as_chunks_mut::<8>()` (stable on the nightly
   toolchain), satisfying `chunks_exact_to_as_chunks` under `-D warnings`.
4. **Formatting:** import order normalized; the previously flagged long
   test statements were restructured into bound, fmt-friendly forms.
5. **New regression tests:**
   - `nonzero_bitmap_word_beyond_capacity_is_rejected` — a nonzero word in
     the final on-disk bitmap word must fail mount with `BitmapCorrupt`.
   - `bitmap_padding_beyond_capacity_stays_zero_on_disk` — after
     allocate/write, every on-disk word beyond `BITMAP_WORDS` must remain
     zero, and a fresh mount must accept the media.

## 3. Commits

- `c34d1b1` `fix(storage): make AWEFS bitmap bounds-safe and restore test
  compilation (Run 68)` — source and tests, pushed directly to `main`.
- (this commit) Run 68 development log.

## 4. Validation boundary

- This environment has no `cargo`, `rustc`, `rustfmt` or QEMU executable;
  no local build, test or boot was performed and no test count is claimed.
- Validation evidence must come from the push-triggered workflows on the
  Run 68 head: rustfmt check, workspace test compile/run, strict Clippy,
  bare-metal kernel build, and the BIOS/UEFI image smokes. The storage
  crash-injection tests are expected to run for the first time on this head
  (they did not compile on Run 66/67).
- Not yet claimed: any QEMU-level AWEFS I/O proof, `storaged` device
  ownership, GPT discovery, VFS integration, or end-user file management.

## 5. Next acceptance criteria (Run 69)

1. Read the Run 68 CI logs; if anything failed, fix it on `main` and record
   exact errors and final pass state with run IDs.
2. With tests green, record the first workspace test count for this head.
3. Begin the `storaged` exclusive block-device ownership boundary and GPT
   partition selection described in the Run 67 vertical-slice analysis.
4. Only after a QEMU format → write → flush → reboot → remount → read test
   passes may AWEFS be described as a validated block volume; file/directory
   semantics and file-manager integration remain separate gates.
