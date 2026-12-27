# AWE_OS_CELLKERNEL — Run 84 engineering report

**Date:** 2026-12-27
**Repository:** https://github.com/ARARAT33/AWE_OS_Cellkernel
**Main at audit start:** 12a77ea318f2fdf1ea604e9b3aa1db7814093e95
**Run type:** exact-main audit and implementation of Run 83 acceptance-gate A items 1-2

## Executive result

Run 83's next acceptance gate (section 6A) asked for two additional QEMU crash
boundaries beyond the existing journal-flush crash: a crash after the second
(data-write) flush, and an interruption of the recovery mount's journal-clear
flush. This run implemented both as feature-gated guest test modes wired into
the VirtIO Runtime workflow, committed directly to main.

No pass is claimed in this run: the execution environment has no Cargo, rustc,
rustfmt, or QEMU, so validation happens on GitHub Actions on the exact pushed
head. CI was still pending at run end.

## Main-only Git procedure

The remote main ref was read before the write (head 12a77ea3, the Run 83
documentation checkpoint). All changes were committed directly to main in a
single commit; no branch, PR, merge, force-push or history rewrite was used.

## Source changes

- **kernel/src/drivers/virtio_blk_real.rs**
  - The single-purpose `CrashAfterJournalFlush` wrapper was generalized to
    `CrashAtFlush`: it counts completed flushes and stops the guest only when
    the configured flush index is reached, printing
    `CRASH_BOUNDARY PASS stage=<stage>` first. The existing journal-flush mode
    keeps identical behavior (trigger at flush 1 after the two journal writes).
  - New `qemu-storage-crash-dataflush-test` mode: mounts the cleanly persisted
    volume, verifies the old payload, and writes the replacement payload. The
    guest stops after flush 2 — the durable data-write flush — so the journal
    record is committed and the replacement data is on the media, but the
    journal slot is still pending.
  - New `qemu-storage-crash-clearflush-test` mode: mounts a volume left with a
    pending record by the journal-flush crash writer. The recovery mount itself
    replays the record (flush 1) and clears the journal slot (flush 2); the
    guest stops immediately after the journal-clear flush succeeds, exactly
    like a power loss between the data flush and the journal clear.
  - The mode-conflict compile_error guard, shared cfg lists, the boot dispatch
    and the no-test fallback were extended to the two new features.
- **kernel/Cargo.toml, kernel-bin/Cargo.toml**: added the two CI-only features.
- **.github/workflows/virtio-runtime.yml**: after the existing crash/recovery
  sequence, the workflow now (1) clones a fresh GPT image, runs the data-flush
  crash writer, SIGKILLs QEMU at the `stage=data-flush` marker and boots a
  fresh recovery VM requiring `CRASH_RECOVERY PASS replayed=1`; (2) clones
  another fresh image, leaves a pending record with the journal-flush crash
  writer, runs the recovery-clear-flush VM (killed at
  `stage=recovery-clear-flush`) and boots a final recovery VM requiring
  `CRASH_RECOVERY PASS replayed=1`. Host-side verification checks both new
  images for: AWEFS superblock CRC, fully cleared journal headers, retained
  allocation bit, exact recovered payload bytes, and unchanged bytes outside
  the granted AWEOS partition. New ISOs, images and serial logs are published
  in the workflow artifacts.

## Honest limits

- Host FaultyDisk tests (Run 81) and QEMU evidence remain separate claims; the
  new QEMU sequences reuse the existing recovery-test kernel for assertions.
- A host SIGKILL of QEMU can leave the last device write either durable or
  pending; the acceptance criterion is convergence: the next recovery mount
  must reach the exact committed payload and a clean journal, which both new
  sequences assert in the guest and on the host.
- CI on the exact pushed head was pending at run end; no compile, test, boot or
  crash-recovery pass is claimed by this report. The main development log
  (docs/AI-DEVELOPMENT-LOG.md) remains too large to push inline from this
  environment; this dated run log is the authoritative entry for Run 84.

## Next objectives (Run 83 gate B-E, in order)

1. Read exact-head CI; fix any fmt/clippy/test finding.
2. Boot-stack high-water measurement (replace the legacy64k sentinel
   inference with a measured scan on the heaviest storage boot path).
3. Trusted storaged request boundary: kernel-derived caller identity,
   versioned envelopes, unforgeable revocable capabilities, supervised
   restart behavior, negative tests.
4. Persistent VFS inode/dir/file records on AWEFS, then File Manager wiring.
