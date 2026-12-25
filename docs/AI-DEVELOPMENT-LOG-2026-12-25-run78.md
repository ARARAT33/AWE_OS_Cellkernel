# Run 78 — isolate boot-time storage scratch from the VirtIO DMA page

**Date:** 2026-12-25  
**Repository:** `ARARAT33/AWE_OS_Cellkernel`  
**Starting main:** `97dd990f3667302592dc7ddad3f01cbce73c7f67`  
**Policy:** direct `main` only; no branch creation, checkout, PR, force-push or history rewrite.

## 1. Repository and CI audit

- Audited the recursive main tree (591 paths), root Cargo workspace (30 members plus the root manifest), all 11 workflow definitions, the boot entry, linker/stack declarations, VirtIO DMA layout and request path, GPT partition ownership, AWEFS bitmap/journal code, storaged owner, CI workflow and the previous Run 77 report.
- The latest Run 77 [VirtIO Runtime workflow](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51812122810) reached the real GPT AWEOS partition and passed first-VM format/write/flush, but the separately booted second VM failed at AWEFS mount with `bitmap-corrupt`.
- The `main` branch endpoint reported `protected=false`; the GitHub integration has admin/push permission. Its branch-protection detail endpoint is not readable by the integration, so the write uses an expected-head fast-forward lease rather than assuming permissions.

## 2. Root-cause evidence and diagnostic

The failed workflow artifact was downloaded and inspected rather than treating the mount error as an AWEFS-format bug:

- The superblock magic and CRC were valid; the expected payload and journal data were present in the AWEOS partition.
- The persisted bitmap block contained nonzero data beyond the valid bitmap words. The bytes matched the live VirtIO split-ring descriptor records and their DMA addresses, explaining the `bitmap-corrupt` rejection on the second boot.
- The format-test kernel ELF placed the 4 KiB VirtIO DMA page at `0x187000` and the boot stack at `0x18b000` with a declared size of only 64 KiB. The 4 KiB AWEFS bitmap scratch buffer is stack-local. This strongly indicates that the large boot-time storage call path exhausted the old stack budget and overlapped the adjacent DMA page; the new 64 KiB-boundary canary reports whether that budget is crossed, while the low-end canary detects overflow of the enlarged stack.

This is a boot-stack/DMA-isolation diagnosis, not evidence that AWEFS journal persistence is complete.

## 3. Changes in this checkpoint

- Increased the x86_64 boot stack to 128 KiB and made the assembly stack-top expression derive from the shared constant.
- Reserved a 4 KiB low-end stack canary plus a 4 KiB sentinel at the former 64 KiB budget boundary. The low-end canary fails closed; the legacy-boundary sentinel reports `legacy64k=WITHIN` or `legacy64k=EXCEEDED` after supervised storage bring-up.
- Added a unit test for the stack/guard budget.
- Marked the feature-gated QEMU format/remount test entrypoints `#[inline(never)]` so their large scratch frames do not inflate the storage-owner caller.
- Strengthened the VirtIO Runtime workflow: raw boot, GPT boot, format and remount runs require post-storage stack-guard evidence; a guard failure terminates the test early.
- Updated project status, product readiness, architecture, roadmap, storage gate and development log.

## 4. Acceptance criteria and validation status

The fix is not considered validated until the exact new main head completes all of these:

1. `cargo fmt --all -- --check` passes.
2. `cargo test --workspace --all-targets` passes.
3. The QEMU raw VirtIO and GPT boots print the intact stack-guard marker.
4. VM 1 prints `FORMAT_WRITE_FLUSH PASS`; VM 2, using the same disk image, prints `REMOUNT_READBACK PASS` and the guard marker.
5. The AWEFS payload matches all 4096 expected bytes, the allocation bit remains set, and bytes outside the AWEOS partition remain unchanged.
6. The primary and backup GPT metadata remain valid.

No local Rust toolchain, rustfmt or QEMU is installed in the execution container; a local Git clone also failed because outbound GitHub DNS/network access is unavailable. No local build or emulator result is claimed. Exact-head GitHub Actions validation is pending. No physical hardware was tested.

## 5. Remaining work

After this QEMU gate is green, the next storage objective is crash injection at each journal flush boundary, followed by a bounded authenticated service dispatcher and persistent VFS inode/directory/file operations. The AWEFS boot path remains explicit-test-only; normal boot must never auto-format a disk. Production Secure Boot trust provisioning, complete userspace, native desktop, network stack, installer/update/recovery and physical-hardware validation remain open.
