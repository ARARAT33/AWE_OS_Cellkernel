# Cellkernel boot evidence — 2026-12-17

Local evidence run on Muse's machine (base commit `cb1f6b6`, branch
`feat/boot-evidence-qemu-20261217`). QEMU 8.2.2 user-local install in
`~/workspace/qemu-local/` (no sudo); OVMF 2024.02-2ubuntu0.10 and
GRUB 2.12 obtained the same way (`apt-get install --download-only` +
`dpkg -x`, free archive packages). Reproduce with
`scripts/qemu-boot-smoke.sh` after building the kernel, the
`qemu-debugcon` aweloader, and `python3 scripts/make_images.py`.

## What was broken before this slice (observed, then fixed in place)

1. `aweloader` did not compile on nightly: `#[unsafe(no_mangle)]` sat
   on a `const` (deny-by-default `no_mangle_const_items`). The
   attribute/doc belonged to `efi_main`; moved there.
2. BIOS stage1 (`boot/x86/bios/stage1.s`) could not boot the shipped
   images (serial silent under QEMU for both `aweos-bios.img` and
   `aweos-x86_64.iso`):
   - it copied the raw ELF file to 1 MiB, putting every section one
     page above its linked address, and jumped to a fixed address
     that did not contain `_start`;
   - it issued one INT 13h AH=42h read of 570 sectors, which BIOS
     rejects;
   - it passed the Multiboot2 magic with EBX=0, which `rust_main`
     rejects as an invalid handoff;
   - the ISO builder patched the DAP in 512-byte units, but CD
     INT 13h extended reads address 2048-byte sectors.
   Stage1 is now a small ELF64 PT_LOAD loader (copy `p_filesz` to
   `p_paddr`, zero the BSS tail, jump to `e_entry` with EAX=EBX=0,
   i.e. the kernel's direct-entry fallback path), reads in
   32 KiB chunks, and detects El Torito CD boot (DL >= 0xE0) for
   2048-byte addressing. `STAGE1_FALLBACK` in `scripts/make_images.py`
   was regenerated to match (342 of 510 bytes).
3. UEFI aweloader stopped at `AWEOS:UEFI:BOOT_BLOCKED:ACPI_RSDP_INVALID`:
   `select_rsdp_address` required 8-byte RSDP alignment, but OVMF
   packs the ACPI 1.0/2.0 RSDPs back to back, so the 2.0 RSDP is
   4-aligned (`0x1f77e014` observed). Relaxed to 4-byte alignment
   with a regression test; added debugcon candidate/error markers.

## Observed results (serial/debugcon captured to files)

Smoke script output:

```text
PASS qemu-kernel-direct (serial: .../kernel-serial.log)
PASS bios-stage1-img (serial: .../bios-serial.log)
PASS iso-stage1 (serial: .../iso-serial.log)
PASS uefi-ovmf-fail-closed (debugcon: .../uefi-debug.log)
```

Kernel serial excerpt (identical shape on `-kernel`, BIOS img, ISO;
GRUB ISO differs only in `AWEOS boot: x86_64 Multiboot2 entry` and
`boot-owned physical ranges reserved = 5`):

```text
AWEOS boot: x86_64 Direct/PVH entry
AWEOS: kernel image range supplied to memory manager
AWEOS: boot-owned physical ranges reserved = 3
AWEOS: GDT & TSS initialized
AWEOS: SYSCALL/SYSRET MSRs initialized
AWEOS: IDT & critical IST stacks initialized
AWEOS: Kernel Heap initialized
AWEOS: PCI Bus 0 enumerated
AWEOS: Interrupts & PIC/PIT initialized
AWEOS: preemptive scheduler armed: 3 kernel threads, quantum 50ms
AWEOS: boot protocol validated
AWEOS: kernel state = RUNNING
AWEOS: kernel is alive
AWEOS: Ring 3 deferred: isolated user address spaces are not installed
AWEOS: boot protocol validated
AWEOS: x86_64 bootstrap paging = ACTIVE
AWEOS: kernel state = RUNNING
AWEOS: kernel is alive
AWEOS: [cell:heartbeat] beat 1 @ tick 50
```

Scheduler heartbeats/diagnostics continued until the 10 s timeout
killed QEMU (exit 124, expected for a running kernel).

UEFI/OVMF debugcon (complete log):

```text
AWEOS:UEFI:ENTRY:PASS
AWEOS:UEFI:ACPI:CANDIDATE acpi20=0 rsdp=527949824
AWEOS:UEFI:ACPI:CANDIDATE acpi20=1 rsdp=527949844
AWEOS:UEFI:ACPI:PASS revision=2 rsdp=527949844
AWEOS:UEFI:ALLOCATOR:PASS
AWEOS:UEFI:MEMMAP:PASS descriptors=126 usable=8 regions=126
AWEOS:UEFI:MEMMAP:NORMALIZED usable_bytes=487710720 loader_owned=1 regions=126
AWEOS:UEFI:BOOTINFO:FINAL_MAP_DEFERRED
AWEOS:UEFI:KERNEL:FILE_NOT_FOUND
AWEOS:UEFI:BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED
```

All `.github/workflows/boot-image.yml` UEFI grep assertions pass
against this log. `grub-file --is-x86-multiboot2` accepts the kernel.

## Honest limits

- UEFI path does **not** boot the kernel: no `KERNEL.EWI` in the ESP
  and the production trust root is intentionally empty, so it stops
  fail-closed before ExitBootServices/control transfer. That is the
  designed state, not a boot success claim.
- BIOS stage1 passes no memory map (direct-entry fallback region in
  `kernel-bin`); a real E820 handoff is future work. CD detection
  assumes the SeaBIOS/Bochs El Torito drive number (>= 0xE0).
- QEMU/TCG only; no physical-hardware evidence. Ring 3 is deferred
  (serial line above).

## Tests observed

- `cargo +nightly test -p aweos-kernel --lib` — 668 passed.
- `cargo +nightly test -p aweloader --lib` — 155 passed.
- `python3 -m unittest discover -s tests -p test_uefi_image_builder.py`
  — 4 tests OK.

## UEFI test-trust boot — 2026-12-17 (second slice, same day)

The documented next validation step is now implemented and observed:
a signed `KERNEL.EWI` in the ESP plus an ephemeral **test-only** trust
root boots the kernel under QEMU/OVMF through ExitBootServices and a
real control transfer. This is not production trust. The production
loader (no `test-trust-root` feature) still has the empty trust root
and still stops at `BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED` (re-verified
below); anyone can generate a test key pair, so a test-trust loader
must never ship.

What was added:

- `scripts/sign_kernel_ewi.py` — generates an ephemeral Ed25519 key
  pair in memory, signs the kernel ELF into the KERNEL.EWI layout
  (manifest + signature block + payload at offset 256, canonical
  120-byte message), writes only the public key hex, discards the
  private seed. Pure-stdlib RFC 8032 implementation, verified against
  the RFC test vector in `tests/test_sign_kernel_ewi.py`.
- aweloader `test-trust-root` feature — compiles exactly one ephemeral
  public key from `AWE_TEST_TRUST_PUBLIC_KEY_HEX` (build fails without
  it), announces `TEST_TRUST_ROOT:ACTIVE ... production_trust=0` on
  debugcon and a console warning at entry. Production arrays unchanged.
- `scripts/make_images.py` — optional `kernel_ewi_bytes` places the
  image at `EFI/AWEOS/KERNEL.EWI` in the FAT16 ESP; the default
  production image is unchanged (no KERNEL.EWI).
- Real transfer in `uefi_main.rs` — after verification, plan, and the
  ExitBootServices transaction: interrupts off, segment copy + BSS
  zero via the existing `segment_copy` executor against identity-mapped
  physical memory (destinations already proven conventional in the
  final map), then a compatibility-mode far jump (loader GDT, 32-bit
  code segment) to the kernel `_start` with EAX = UEFI boot magic,
  EBX = BootInfo address, RSP = validated stack top. Entry/BootInfo/
  stack above 4 GiB are rejected before ExitBootServices.
- `kernel-bin` — new UEFI handoff branch: validates the loader
  BootInfo, copies it and the region array into kernel storage, and
  boots from the real UEFI memory map (no fallback region).
- `scripts/qemu-uefi-test-boot.sh` — one-command reproduction
  (build, sign, test-loader build in a separate target dir, ESP,
  OVMF boot, tamper-rejection boot). Artifacts/logs in
  `dist/uefi-test/`.

Observed (QEMU 8.2.2, OVMF, 512 MiB, USB ESP, 20 s timeout):

```text
PASS uefi-test-signed-boot
PASS uefi-tampered-image-rejected
```

Debugcon (complete):

```text
AWEOS:UEFI:ENTRY:PASS
AWEOS:UEFI:TEST_TRUST_ROOT:ACTIVE key_id=2119630849 production_trust=0
AWEOS:UEFI:ACPI:CANDIDATE acpi20=0 rsdp=527949824
AWEOS:UEFI:ACPI:CANDIDATE acpi20=1 rsdp=527949844
AWEOS:UEFI:ACPI:PASS revision=2 rsdp=527949844
AWEOS:UEFI:ALLOCATOR:PASS
AWEOS:UEFI:MEMMAP:PASS descriptors=126 usable=8 regions=126
AWEOS:UEFI:MEMMAP:NORMALIZED usable_bytes=487710720 loader_owned=1 regions=126
AWEOS:UEFI:BOOTINFO:FINAL_MAP_DEFERRED
AWEOS:UEFI:KERNEL:LOADED bytes=296024 cap=16777216
AWEOS:UEFI:KERNEL:VERIFIED payload_bytes=295768 image_bytes=296024
AWEOS:UEFI:KERNEL:PLAN:PASS segments=5 entry_physical=1052672 stack_top=504057856
AWEOS:UEFI:EBS:DONE
AWEOS:UEFI:BOOTINFO:FINAL:PASS regions=129 descriptors=129 state_bytes=6256
AWEOS:UEFI:KERNEL:COPY:PASS steps=5 copied=265547 zeroed=215360
AWEOS:UEFI:KERNEL:TRANSFER:COMPAT entry=1052672 bootinfo=503990280 stack_top=504057856
```

Serial excerpt (kernel reached via UEFI, real memory map:
`boot-owned physical ranges reserved = 4`):

```text
AWEOS WARNING: TEST trust root build (ephemeral key); NOT production trust.
AWEOS boot: x86_64 UEFI entry (aweloader)
AWEOS: kernel image range supplied to memory manager
AWEOS: boot-owned physical ranges reserved = 4
AWEOS: GDT & TSS initialized
AWEOS: SYSCALL/SYSRET MSRs initialized
AWEOS: IDT & critical IST stacks initialized
AWEOS: Kernel Heap initialized
AWEOS: PCI Bus 0 enumerated
AWEOS: Interrupts & PIC/PIT initialized
AWEOS: preemptive scheduler armed: 3 kernel threads, quantum 50ms
AWEOS: boot protocol validated
AWEOS: kernel state = RUNNING
AWEOS: kernel is alive
AWEOS: Ring 3 deferred: isolated user address spaces are not installed
AWEOS: x86_64 bootstrap paging = ACTIVE
AWEOS: kernel state = RUNNING
AWEOS: kernel is alive
AWEOS: [cell:heartbeat] beat 1 @ tick 50
```

Scheduler heartbeats/diagnostics continued until the 20 s timeout
(beat 10 @ tick 9500 in the captured log).

Tamper check (one payload byte flipped, same test loader/ESP layout):
debugcon ends at `AWEOS:UEFI:KERNEL:VERIFY:REJECTED`; no `EBS:DONE`,
no kernel serial output. A `test-trust-root` build without
`AWE_TEST_TRUST_PUBLIC_KEY_HEX` fails to compile (const-eval panic),
so the feature cannot silently produce an unkeyed or default-keyed
loader.

Regression (production artifacts rebuilt, `scripts/qemu-boot-smoke.sh`):

```text
PASS qemu-kernel-direct
PASS bios-stage1-img
PASS iso-stage1
PASS uefi-ovmf-fail-closed
```

with the production UEFI log unchanged (`KERNEL:FILE_NOT_FOUND`,
`BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED`, no TEST_TRUST_ROOT marker).

### Honest limits (UEFI test-trust slice)

- Trust is ephemeral and test-only: the private seed is discarded,
  but anyone can mint a new pair and a matching loader. Production
  key provisioning/rotation/revocation, persistent anti-rollback,
  and hardware UEFI Secure Boot integration do not exist yet. This
  must not be described as end-to-end Secure Boot.
- QEMU/TCG + OVMF only; no physical-hardware evidence. The transfer
  assumes UEFI identity mapping and entry/BootInfo/stack below
  4 GiB (checked, fail-closed). Ring 3 remains deferred.
- The kernel still enters through its 32-bit `_start` (compatibility
  mode) and builds its own page tables; there is no native 64-bit
  UEFI entry contract yet. Framebuffer/GOP, runtime services, and
  ACPI table consumption beyond RSDP discovery are not wired.

### Tests observed (UEFI test-trust slice)

- `cargo +nightly test -p aweos-kernel --lib` — 668 passed.
- `cargo +nightly test -p aweloader --lib` — 155 passed.
- `cargo +nightly test -p aweos-kernel-bin` — 4 passed.
- `python3 -m unittest discover -s tests -p 'test_*.py'` — 10 tests OK
  (image builder incl. KERNEL.EWI ESP placement; signer incl. RFC 8032
  vector and layout contract).

## Ring 3 groundwork regression — 2026-12-17 (WAVE-5)

SYSCALL/SYSRET configuration is now validated fail-closed before any MSR
write (`syscall::validate_syscall_msr_config`: canonical LSTAR handler,
ring-0 kernel CS, ring-3 user CS/SS with SS one descriptor below CS for
SYSRET base+8/base+16 derivation), and `init_msr_syscall` now actually
writes IA32_LSTAR — previously STAR/FMASK were armed while LSTAR kept
its reset value, so a first Ring 3 SYSCALL would have jumped to 0.
FMASK now also clears TF/DF/AC. TSS rsp0 and the syscall kernel stack
top are validated (non-zero, 16-aligned, canonical); boot halts
fail-closed if GDT/TSS or MSR setup is refused. The entry stub halts
instead of pushing through RSP=0 when no kernel stack is installed.
`validate_user_entry` refuses null/kernel-half/non-canonical/misaligned
RIP/RSP before `iretq`. Ring 3 execution itself remains deferred (no
isolated user address spaces yet); known ABI syscall numbers fail closed
with ERR_NOT_IMPLEMENTED in the bootstrap dispatch.

Observed: `cargo +nightly test -p aweos-kernel --lib` — 677 passed
(668 before, +9). Kernel-bin release build for `x86_64-unknown-none`,
aweloader `qemu-debugcon` UEFI build, and `scripts/make_images.py`
succeeded; `scripts/qemu-boot-smoke.sh` — PASS qemu-kernel-direct,
bios-stage1-img, iso-stage1, uefi-ovmf-fail-closed. Serial shows
`GDT & TSS initialized`, `SYSCALL/SYSRET MSRs initialized`,
`kernel state = RUNNING`, and the Ring 3 deferred line, no FATAL.

## Interactive serial console — 2026-12-17

The read-only shell is now wired to boot: a dedicated kernel thread
(boot + heartbeat + diagnostics + console = 4) polls COM1 RX
(`serial_try_read_byte`, LSR data-ready bit; no IRQ path, UART init
still boot/firmware-owned) and feeds the line-editing console. Each
command runs against a fresh snapshot of real scheduler state (PIT
ticks, registered kernel-thread count via new `threads` command). No
process/cell manager is instantiated at boot, so `ps`/`cells` report
an empty snapshot honestly. `exit`/Ctrl-D reopens the console with a
notice (no process to exit to).

Observed under QEMU 8.2.2/TCG (`-serial stdio`, typed commands):
prompt `cell> `, `help` listing, `version` -> CellKernel
(aweos-kernel) 0.2.1, CELL ABI 1.1, `threads` -> kernel threads: 4,
`uptime` -> scheduler ticks: 5380 (uncalibrated), `ps` -> (no
processes in snapshot); heartbeats/diagnostics continued meanwhile.
`cargo +nightly test -p aweos-kernel --lib` — 678 passed (+1).
`scripts/qemu-boot-smoke.sh` gained a permanent
serial-console-interactive check. QEMU/TCG only; no hardware claim,
no keyboard/framebuffer input yet.

## First Ring 3 execution — 2026-12-17 (WAVE-6)

A dedicated kernel thread (`kernel/src/ring3_cell.rs`) now performs the
first real CPL3 execution. It installs a two-page user window into the
active bootstrap tables (`memory::x86_64::install_user_cell`): code
page read-only+executable at 0x4000_0000 (1 GiB), stack page
writable+NX above it, both in the PDPT[1] branch. The kernel identity
branch (PDPT[0], 0..1 GiB) never gains the USER bit, so kernel pages
stay supervisor-only; only PML4[0] gains USER so the CPU can traverse
to PDPT[1]. Install fails closed unless the bootstrap tables are the
live CR3 and EFER.NXE is enabled (NXE is now set with the syscall
MSRs when CPUID advertises NX; the NX stack bit would otherwise be a
reserved-bit fault). The 75-byte position-independent payload reads
its own CS and refuses to continue unless RPL == 3, round-trips a
magic through its user stack, issues the bootstrap HELLO syscall
(0xA0E0) with CS in RDI, verifies the SYSRET return value, then
issues EXIT (0xA0E1) with the stack-proof magic. The entry stub now
passes RDI to the dispatch and, on the exit sentinel, jumps to an
installed kernel exit continuation instead of SYSRET; the
continuation reports the result, re-enables interrupts, and exits the
thread. Known public-ABI syscall numbers still fail closed with
ERR_NOT_IMPLEMENTED.

Observed serial excerpt (identical Ring 3 lines on direct `-kernel`,
BIOS img, and ISO paths; QEMU 8.2.2/TCG, 512 MiB):

```text
AWEOS: preemptive scheduler armed: 5 kernel threads, quantum 50ms
AWEOS: [ring3] user cell thread spawned (first CPL3 execution attempt)
AWEOS: [cell:heartbeat] beat 1 @ tick 50
AWEOS: [ring3] entering CPL3 rip=1073741824 stack_top=1073750016 payload_bytes=75 (code RO+X, stack RW+NX, kernel branch supervisor-only)
AWEOS: [ring3] SYSCALL hello from CPL3 cs=35 (user CS selector), returning to Ring 3 via SYSRET
AWEOS: [ring3] SYSCALL exit: user stack proof ok, leaving Ring 3
AWEOS: [ring3] back in kernel CPL0 result=PASS (1); cell thread exiting, heartbeat continues
AWEOS: [cell:heartbeat] beat 2 @ tick 1150
AWEOS: [cell:diagnostics] switches=44 dispatches(boot/heartbeat/diagnostics)=11/11/11
```

cs=35 is 0x23, the user CS selector the payload read from its own CS
register at CPL3 and passed in RDI; the EXIT line only prints after
the payload verified the HELLO return value back in Ring 3 and
presented the stack-proof magic. Heartbeats, diagnostics, and the
serial console (`threads` now reports 5) continued after the cell
exited. `scripts/qemu-boot-smoke.sh` now requires the three Ring 3
markers on every kernel boot path.

### Tests observed (Ring 3 slice)

- `cargo +nightly test -p aweos-kernel --lib` — 683 passed (678
  before, +5: user-cell plan/W^X, dispatch HELLO/EXIT/FAIL contract,
  entry-stub sentinel sync, payload/window validation).
- Kernel-bin release build (`x86_64-unknown-none`), aweloader
  `qemu-debugcon` UEFI build, and `scripts/make_images.py` succeeded;
  `scripts/qemu-boot-smoke.sh` — PASS qemu-kernel-direct,
  bios-stage1-img, iso-stage1, uefi-ovmf-fail-closed,
  serial-console-interactive.

### Honest limits (Ring 3 slice)

- One bootstrap cell in the shared bootstrap address space, not
  per-process isolation: no ELF loader, no per-process CR3, no
  user-copy/capability checks, and the public syscall ABI is still
  fail-closed. The payload is kernel-copied trusted code.
- The syscall entry remains single-CPU with one global user-RSP slot
  and one exit continuation; SMP and untrusted applications need
  per-CPU/per-process state. No SMEP/SMAP, no guard pages around the
  user window, and a faulting cell would hit the generic exception
  path rather than a process-kill path.
- QEMU/TCG only; no physical-hardware evidence.

## Per-process CR3 + public write/exit + isolation — 2026-12-17 (WAVE-7)

The Ring 3 cell now runs under its own per-process CR3 instead of a
user window in the shared bootstrap tables. `build_process_address_space`
fills dedicated PML4/PDPT/PD tables: kernel identity branch
(PDPT[0], 0..1 GiB, 2 MiB leaves) rebuilt supervisor-only so
SYSCALL/IRQ entry stays reachable, user window only in PDPT[1]
(code RO+X at 0x4000_0000, stack RW+NX; W^X). The scheduler records
a CR3 per thread (bootstrap root for kernel threads, process root
for the cell) and reloads CR3 on timer switches when it changes, so
preempting the CPL3 cell returns heartbeat/console to the bootstrap
root. First public ABI syscalls are dispatched from CPL3:
`Write(fd=1, buf, len)` with the buffer validated to lie entirely
inside the user window and copied into kernel memory before
printing (kernel/out-of-window buffers refused with
ERR_PERMISSION=2, bad fd ERR_INVALID_ARGUMENT=1, cap 256 bytes;
handler also refuses unless the process CR3 is loaded), and
`Exit(status)`, whose continuation restores the bootstrap CR3,
destroys the process tables, and reaps the incarnation. A second
incarnation (isolation probe) then deliberately writes to a
supervisor kernel page (0x10_0000) from CPL3; the user page fault
is handled by reaping the cell instead of halting the kernel.
Other known ABI numbers still fail closed with ERR_NOT_IMPLEMENTED.

Observed serial excerpt (identical Ring 3 lines on direct
`-kernel`, BIOS img, and ISO paths; QEMU 8.2.2/TCG, 512 MiB):

```text
AWEOS: [ring3] user cell thread spawned (per-process CR3, public write/exit)
AWEOS: [cell:heartbeat] beat 1 @ tick 50
AWEOS: [ring3] entering CPL3 phase=public-abi rip=1073741824 stack_top=1073750016 payload_bytes=223 cr3 bootstrap=1470464 process=1482752 (own page tables; kernel branch supervisor-only, code RO+X, stack RW+NX)
AWEOS: [ring3] write(1) from CPL3: hello from CPL3 via public write syscall
AWEOS: [ring3] write returned 42 bytes
AWEOS: [ring3] syscall refused number=8 result=2
AWEOS: [ring3] syscall refused number=8 result=1
AWEOS: [ring3] SYSCALL hello from CPL3 cs=35 (user CS selector), returning to Ring 3 via SYSRET
AWEOS: [ring3] public exit(status=0) write_calls=1 write_bytes=42, leaving Ring 3 for kernel reap
AWEOS: [ring3] reaped cell phase A: public write+exit ok (1 writes, 42 bytes), bootstrap CR3 restored, process tables destroyed; launching isolation probe
AWEOS: [ring3] entering CPL3 phase=isolation-probe rip=1073741824 stack_top=1073750016 payload_bytes=162 cr3 bootstrap=1470464 process=1482752 (own page tables; kernel branch supervisor-only, code RO+X, stack RW+NX)
AWEOS: [ring3] write(1) from CPL3: isolation probe: attempting CPL3 write to kernel page
AWEOS: [ring3] write returned 55 bytes
AWEOS: [ring3] isolation: CPL3 access to kernel page faulted addr=1048576 error=7 (present|write|user); reaping cell, kernel continues
AWEOS: [ring3] back in kernel CPL0 result=PASS (1); cell reaped, bootstrap CR3 restored, heartbeat continues
AWEOS: [cell:heartbeat] beat 2 @ tick 1150
```

bootstrap=1470464 vs process=1482752 are the two distinct PML4
frames. The refused result=2 line is the payload's deliberate
kernel-buffer `Write`; result=1 is its bad-fd `Write`; both return
values are checked in Ring 3 before it proceeds. error=7 is
present|write|user on the supervisor kernel page — the write did
not land, and heartbeats/diagnostics/console continued after the
reap. `scripts/qemu-boot-smoke.sh` now requires these markers on
every kernel boot path.

### Tests observed (per-process CR3 slice)

- `cargo +nightly test -p aweos-kernel --lib` — 687 passed (683
  before, +4: process-table construction/U-S/W^X, scheduler
  per-thread CR3 record/validation, user-fault reap decision,
  isolation target; cell dispatch test now covers Write/Exit).
- Kernel-bin release build (`x86_64-unknown-none`), aweloader
  `qemu-debugcon` UEFI build, and `scripts/make_images.py`
  succeeded; `scripts/qemu-boot-smoke.sh` — PASS
  qemu-kernel-direct, bios-stage1-img, iso-stage1,
  uefi-ovmf-fail-closed, serial-console-interactive.

### Honest limits (per-process CR3 slice)

- One bootstrap process slot with kernel-copied trusted payloads,
  run as two sequential incarnations on one thread: no ELF loader,
  no concurrent processes, no capability checks, no per-process
  kernel stack/TSS rsp0 switching, and the syscall entry remains
  single-CPU with one global user-RSP slot and exit continuation.
- Only `Write` (fd 1, serial, ≤256 B) and `Exit` of the public ABI
  are implemented; the rest fail closed. The placeholder
  `SyscallContext` dispatcher in `syscall/dispatch.rs` still
  rejects everything (no authoritative process context there).
- Kernel identity leaves remain RW+X in both roots (W^X is proven
  for the user window only); no SMEP/SMAP, no guard pages, no PCID.
  A user fault inside the window or from a non-cell context still
  hits the generic halting handler; only out-of-window CPL3 faults
  under the process CR3 are reaped.
- QEMU/TCG only; no physical-hardware evidence.

## Writable ramfs + stat/readdir + shell run — 2026-12-17 (WAVE-12)

The ramfs gained a bounded writable overlay (`/tmp/*` only, 8 files
x 8192 bytes; the embedded base stays read-only and unshadowable),
`Stat` (13) / `ReadDir` (14) / `Create` (15) / `Unlink` (16) /
`Truncate` (17) syscalls, file-fd `Write`, and a serial-shell
`run <path> [args]` command (plus `stat`) that spawns a ramfs ELF
program into the child slot after the boot cell sequence passes,
waits for it, and reports the real exit status. New proof program
`/bin/fs-tool` (`kernel/user/fs-tool/`, assembled by
`kernel/build.rs`, base table now 8 files) exercises the whole
surface from CPL3. Contract: `docs/RAMFS-SPAWN-PATH.md`.

Observed interactive-console serial excerpt (QEMU 8.2.2/TCG,
512 MiB, `scripts/qemu-boot-smoke.sh` console check typing
`run /bin/fs-tool`, then `ls`/`cat`/`stat`, a refused
`run /etc/motd`, and `run /bin/hello-elf`):

```text
AWEOS: [ramfs] mounted base files=8 total_bytes=61435 writable=/tmp max_files=8 max_file_bytes=8192 paths=/bin/hello-elf,/bin/spawn-parent,/bin/spawn-child,/bin/file-reader,/bin/fs-tool,/etc/motd,/etc/awe-release,/docs/readme.txt
AWEOS: [ring3] back in kernel CPL0 result=PASS (1); parent+child reaped, bootstrap CR3 restored, heartbeat continues
AWEOS: [shell] run enabled: shell may run ramfs programs (run <path> [args])
run /bin/fs-tool
AWEOS: [spawn] created child pid=260 path=/bin/fs-tool argc=1 argv0=fs-tool parent_slot=2
AWEOS: [shell] run path=/bin/fs-tool pid=260 argc=1, waiting for exit
AWEOS: [ring3] write(1) from CPL3: fs-tool: writable ramfs + stat/readdir checks
AWEOS: [ramfs] create refused: read-only area path=/etc/motd
AWEOS: [ramfs] create refused: invalid path path=/tmp/../etc/motd
AWEOS: [ramfs] create slot=1 fd=3 path=/tmp/note.txt
AWEOS: [ramfs] write slot=1 fd=3 bytes=26 offset=26
AWEOS: [ramfs] open slot=1 fd=3 path=/tmp/note.txt bytes=26
AWEOS: [ramfs] write refused: read-only fd slot=1 fd=3
AWEOS: [ramfs] read slot=1 fd=3 bytes=26 offset=26
AWEOS: [ring3] write(1) from CPL3: hello from writable ramfs
AWEOS: [ramfs] stat path=/tmp/note.txt size=26 kind=file writable=1 children=0
AWEOS: [ramfs] stat path=/bin size=0 kind=directory writable=0 children=5
AWEOS: [ramfs] stat refused: output not writable user memory
AWEOS: [ramfs] readdir dir=/tmp index=0 name=note.txt size=26 kind=file writable=1
AWEOS: [ramfs] readdir dir=/ index=0 name=bin size=0 kind=directory writable=0
AWEOS: [ramfs] readdir refused: not a directory path=/etc/motd
AWEOS: [ramfs] create slot=1 fd=3 path=/tmp/scratch.txt
AWEOS: [ramfs] truncate slot=1 fd=3 len=3
AWEOS: [ramfs] unlink path=/tmp/scratch.txt
AWEOS: [ramfs] unlink refused: read-only area path=/etc/motd
AWEOS: [ring3] write(1) from CPL3: fs-tool done: create/write/read/stat/readdir/truncate/unlink + refusals verified
AWEOS: [shell] run complete path=/bin/fs-tool pid=260 status=0, slot freed for reuse
run: /bin/fs-tool pid=260 exited status=0
/tmp/note.txt 26 writable
/tmp/note.txt size=26 kind=file writable=1 children=0
run: refused: not an ELF64 program
run: /bin/hello-elf pid=261 exited status=0
```

### Tests observed (WAVE-12 slice)

- `cargo +nightly test -p aweos-kernel --lib` — 723 passed
  (717 before, +6: writable overlay lifecycle, overlay
  fail-closed bounds, stat/readdir unified view, shell stat,
  shell run request validation, console run event/prompt).
- Kernel-bin release build (`x86_64-unknown-none`), aweloader
  `qemu-debugcon` UEFI build, and `python3 scripts/make_images.py`
  succeeded; `scripts/qemu-boot-smoke.sh` — PASS
  qemu-kernel-direct, bios-stage1-img, iso-stage1,
  uefi-ovmf-fail-closed, serial-console-interactive (5/5).

### Honest limits (WAVE-12 slice)

- Writable files only under `/tmp` (8 x 8192 bytes, RAM only, no
  persistence); directories are path prefixes, not objects; no
  seek, permissions/ownership, or capability checks.
- Shell `run` is one program at a time in the single child slot,
  enabled only after the boot cell sequence; a timed-out program
  holds the slot until it exits and a later `run` reaps it.
- QEMU/TCG only; production trust root still empty/fail-closed.

## BIOS stage1 empty-serial fix — 2026-12-17 (branch fix/bios-stage1-serial-20261217)

Symptom: `bios-stage1-img` produced a 0-byte serial log in
repeated smoke runs while direct/console passed. Reproduced
standalone: QEMU exited by itself in ~1 s (exit 0 under
`-no-reboot`, not a timeout), and `iso-stage1` did the same at
investigation time. Root cause, from QEMU `-d int,cpu_reset`:
stage1 enables interrupts for the BIOS disk reads and never
disabled them before entering protected mode, where IDTR still
describes the real-mode IVT (base 0, limit 0x3ff). A PIT timer
IRQ (vector 8, error code 0x42, EFL IF=1) delivered during the
protected-mode PT_LOAD copy dispatched through a garbage gate:
#GP -> #DF -> triple fault, before the kernel printed anything.
It became deterministic once the kernel copy outgrew the 55 ms
PIT period under TCG; earlier empty-log runs were misread as a
load/timeout flake.

Fix in `boot/x86/bios/stage1.s`: `cli` after the disk load,
before A20/GDT/CR0 (kernel entry re-does cli and installs
IDT/PIC before re-enabling); A20 fast-gate write now masks
port 0x92 bit 0 (fast reset). Stage1 also initialises COM1
(38400 8N1, kernel re-inits later) and prints `Booting AWEOS...`
plus `L` (loaded) / `J` (jumping) markers on serial, `E` on
disk error, `!` on bad ELF, so a pre-kernel failure is no
longer an indistinguishable empty log. Stage1 is 438 of the
446 bytes before the MBR partition table; `make_images.py`
now refuses to build a larger stage1, `STAGE1_FALLBACK` was
regenerated (dap offsets 388/396), and the smoke script
requires the stage1 banner on the BIOS/ISO serial logs.

Observed after the fix (images rebuilt with
`python3 scripts/make_images.py`, same kernel binary):

```text
PASS qemu-kernel-direct
PASS bios-stage1-img
PASS iso-stage1
PASS uefi-ovmf-fail-closed
PASS serial-console-interactive
```

BIOS serial log now starts `Booting AWEOS...` / `LJ` then the
kernel banner (15,434 bytes; ISO 15,269). Tests:
`cargo +nightly test -p aweos-kernel --lib` — 759 passed;
`python3 -m unittest discover -s tests -p
test_uefi_image_builder.py` — 11 tests OK (3 new: stage1 fits
446-byte MBR code area + DAP patching, fallback matches
assembled source, oversized stage1 refused).

Honest limits: QEMU/TCG + SeaBIOS only, no physical-hardware
evidence; stage1 still passes no E820 map (direct-entry
fallback); only 8 bytes of MBR code area remain, so further
stage1 growth needs a second stage, not more bytes here.
## WAVE-17 slice: real virtio-blk device path (2026-12-17)

First real device access beyond PCI config space. New
`kernel/src/drivers/virtio_blk_real.rs`: scans bus 0 for a
virtio-blk function (transitional 0x1001 or modern 0x1042), parses
its vendor capabilities with the existing hardened parser, resolves
BARs, identity-maps the common/notify/device MMIO windows into the
bootstrap tables (supervisor-only, cache-disabled, NX 2 MiB leaves
via new `memory::x86_64::map_bootstrap_mmio`), enables memory decode
+ bus mastering with readback, negotiates VIRTIO_F_VERSION_1 only,
programs split queue 0 (16 descriptors, static identity-mapped DMA
page, no MSI-X vector), issues a real VIRTIO_BLK_T_IN read of
sector 0, polls the used ring, and verifies used_id/used_len=513/
status_byte=0 before printing PASS. Every stage fails closed with
`FAILED stage=...` + FAILED status bit; no device prints one
`skipped` line and boot continues. Probe runs from kernel-bin after
`activate_bootstrap_identity_map` (during `kernel_entry` the boot
stub tables are still live), interrupts masked, before the
scheduler threads run.

Real-device findings fixed in place: QEMU's PCI_CFG capability
advertises bar/offset/length all zero, which the capability parser
rejected — zero length is now accepted for PCI_CFG only (it names
no BAR extent), with a regression test; the used ring must be
4-byte aligned or QEMU writes the element 2 bytes early
(compile-time offset asserts now pin desc/avail/used alignment).

Observed serial (QEMU 8.2.2, pc/q35-class pc machine, TCG,
`virtio-blk-pci,disable-legacy=on`, 1 MiB raw image, sector 0 =
`AWE-CELLKERNEL-VIRTIO-BLK-SECTOR0-OK!` + 0xA5 fill, byte-sum
80951):

```
AWEOS: [virtio-blk] found bus=0 device=3 function=0 id=0x1042 common=0xfe000000 notify_bar=0xfe000000 device_cfg=0xfe002000
AWEOS: [virtio-blk] device_features lo=0x30006e54 hi=0x101 status_before=0x3
AWEOS: [virtio-blk] negotiated VERSION_1 device_features_hi=0x101 num_queues=1
AWEOS: [virtio-blk] capacity_sectors=2048 queue_size=16 (device 256) notify=0xfe003000
AWEOS: [virtio-blk] read sector=0 used_id=0 used_len=513 status_byte=0 checksum=80951
AWEOS: [virtio-blk] sector0[0..32]="AWE-CELLKERNEL-VIRTIO-BLK-SECTOR"
AWEOS: [virtio-blk] PASS real device read verified
```

Transitional device (no `disable-legacy`, id=0x1001) reads the same
sector through the modern caps; diskless boot prints
`[virtio-blk] no virtio-blk PCI device present; skipped`.
`scripts/qemu-boot-smoke.sh` gained a sixth check,
`virtio-blk-real-read`, pinning the pattern prefix and checksum.

Honest limits: bus 0 function 0 only; one queue, one outstanding
sector-0 read, polled completion (no IRQ/MSI-X); bootstrap CR3
only (per-process roots do not inherit the MMIO mapping); no
writes, no block layer/filesystem on top yet; QEMU/TCG only.

## WAVE-18 slice: virtio-blk write path + minimal block layer (2026-12-17)

New `kernel/src/drivers/block_layer.rs`: device-independent
bounded FIFO request queue (depth 8) with fail-closed admission —
zero-length, out-of-bounds/overflowing sector ranges, writes to a
read-only device, flush without device support, and queue-full
submissions are refused with typed errors before hardware is
touched; submitted/completed/failed/refused accounting is kept.
`virtio_blk_real` now admits every request through this layer,
negotiates `VIRTIO_BLK_F_FLUSH` when offered (reads
`VIRTIO_BLK_F_RO` to refuse writes honestly), and after the
sector-0 read proves the write path on the last sector: read
original, write known pattern (`VIRTIO_BLK_T_OUT`), flush
(`VIRTIO_BLK_T_FLUSH`), zero the buffer, read back and verify
byte-for-byte, restore the original contents, flush, verify the
restore — net non-destructive. Each completion verifies
used_id/used_len (513 read, 1 write/flush)/status_byte=0.

Observed serial (QEMU 8.2.2, same 1 MiB patterned image):

```
AWEOS: [virtio-blk] negotiated VERSION_1 device_features_hi=0x101 num_queues=1 read_only=0 flush_supported=1
AWEOS: [block] layer capacity_sectors=2048 queue_depth=8 read_only=0 flush_supported=1
AWEOS: [block] refused op=read sector=2048 len=1 reason=out-of-bounds (fail-closed, device untouched)
AWEOS: [virtio-blk] read sector=0 used_id=0 used_len=513 status_byte=0 checksum=80951
AWEOS: [virtio-blk] PASS real device read verified
AWEOS: [virtio-blk] scratch sector=2047 original_checksum=0
AWEOS: [virtio-blk] write sector=2047 used_len=1 status_byte=0 checksum=45389
AWEOS: [virtio-blk] flush status_byte=0
AWEOS: [virtio-blk] readback sector=2047 checksum=45389 match=1
AWEOS: [virtio-blk] flush status_byte=0
AWEOS: [virtio-blk] restore sector=2047 checksum=0 match=1
AWEOS: [block] stats submitted=8 completed=8 failed=0 refused=1 queued=0
AWEOS: [virtio-blk] PASS real device read+write+readback+restore verified
```

Full `scripts/qemu-boot-smoke.sh` observed 6/6 PASS (kernel-direct,
BIOS, ISO, UEFI fail-closed, serial-console, virtio-blk). The
smoke check (renamed `virtio-blk-real-read-write`) also
verifies the image file afterwards: sector-0 pattern intact, last
sector restored to zeros.

Size finding: merging the shell lanes with the virtio-blk lane
pushed the kernel PT_LOAD span to 630784 bytes, past the BIOS
stage1 staging window (0x8000..0x9f000 = 622592 bytes), so
`make_images.py` refused to build BIOS/ISO images at all.
`Cargo.toml` now size-optimizes only `aweos-kernel` and
`aweos-kernel-bin` in release (`opt-level = "s"`, text ~281 KiB
-> ~190 KiB); revisit when stage1 gains a chunked loader.

Honest limits: one outstanding hardware request at a time (queue
admits more than the driver drains), one sector per request,
polled completion, bootstrap CR3 only, boot-time exercise only
(no filesystem/runtime block service yet); a crash between the
pattern write and the restore would leave the last sector
holding the pattern; QEMU/TCG only.
