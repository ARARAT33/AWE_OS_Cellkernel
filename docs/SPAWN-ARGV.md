# Spawn/Wait syscalls, argv passing, slot reuse, and the second user process

Status: implemented and boot-verified under QEMU (kernel-direct, BIOS
image, ISO) on 2026-12-17. Programs: `spawn-parent`
(`kernel/user/spawn-parent/`) and `spawn-child`
(`kernel/user/spawn-child/`), real static ELF64 executables assembled
from source by GNU `as`/`ld` during the kernel build
(`kernel/build.rs`); no prebuilt binaries are checked in.

## What runs at boot

After the public-ABI, isolation-probe, and hello-elf phases, the
Ring 3 cell thread launches **spawn-parent** in process slot 0 with a
kernel-built argv `{"spawn-parent", "phase-d"}`. The parent verifies
its argv, proves the `Spawn`/`Wait` refusals below, then spawns
**spawn-child** with argv `{"spawn-child", "hello-from-parent", "42"}`
(pid 257). Parent and child alternate `Write`/`Yield` ticks (4 each),
so their output interleaves in the serial log. The parent then
`Wait`s the child — blocking until it exits, receiving status 0 —
proves a double wait is refused, spawns a second child into the
freed slot (fresh pid 258; the slot is reused, the pid never is),
and `Wait`s that one too. It then proves `SpawnPath` refusals and
spawns **file-reader** by path from the ramfs
(`/bin/file-reader`, pid 259), which proves `Open`/`Read`/`Close`
over `/etc/motd` + `/etc/awe-release`, and `Wait`s it too before
exiting. The kernel then prints
per-process write/yield/read accounting (including cumulative
child totals across all three incarnations) plus scheduler
switch/dispatch
counts and the final PASS line. The boot smoke
(`scripts/qemu-boot-smoke.sh`) requires all of these markers on
every kernel path.

## ABI (see `kernel/src/syscall/abi.rs`)

- `Yield() -> ERR_OK` (0): wait out at least one scheduler quantum
  (60 PIT ticks vs the 50-tick quantum) with interrupts enabled, so
  the round-robin dispatches the other process and kernel threads.
  The caller stays Runnable — there is no blocked state yet.
  Reserved arguments must be zero.
- `Spawn(image_id, argv_ptr, argc) -> pid | ERR_*` (2): create the
  child process from a kernel-registered embedded ELF image
  (image 1 = spawn-child; `SpawnPath` (12) is the by-path form
  over the ramfs — see `docs/RAMFS-SPAWN-PATH.md`). Returns the
  child pid (first child 257, parent is 256,
  PIDs start above the `ERR_*` range so they cannot alias an
  error; pids are monotonic and never reused).
- `Wait(pid, status_ptr, reserved=0) -> pid | ERR_*` (9): block
  until the caller's spawned child `pid` exits, write its exit
  status as a `u64` to `status_ptr`, free the child's process
  slot for reuse, and return `pid`. The block is bounded
  (`WAIT_TICKS` = 8000 PIT ticks); a child still running at the
  bound returns `ERR_BUSY` and may be waited on again. A
  fault-reaped child that never called `Exit` reports status 1,
  never a fake clean 0.
- Initial stack for every ELF process is SysV-like:
  `[argc][argv[0]..argv[argc-1]][NULL][padding][strings...]` at the
  top of the stack page, RSP 16-byte aligned
  (`ring3_cell::build_argv_stack`, host-tested).

## Fail-closed validation

- Unknown image: `ERR_NOT_FOUND`. `argc` outside 1..=4 or unaligned
  argv array: `ERR_INVALID_ARGUMENT`. Argv array outside the user
  window: `ERR_PERMISSION` (pure dispatch, `syscall::validate_spawn`).
- The spawn handler additionally page-table-walks the parent's
  tables: the argv array and every string byte must be mapped user
  memory in the parent, so kernel pointers and unmapped holes are
  refused (`ERR_PERMISSION`), never dereferenced. Strings must be
  1..=31 printable-ASCII bytes, NUL-terminated within the bound.
- Spawn/Wait are enabled only during the spawn-parent phase
  (`ERR_NOT_IMPLEMENTED` before) and only slot 0 may spawn/wait.
  The child slot lifecycle is Empty → Running → Zombie → (Wait) →
  Empty (`kernel/src/process_slots.rs`, host-tested): spawning
  while a child is running or an unwaited zombie is `ERR_BUSY`, so
  an exit status cannot be overwritten by the next incarnation.
  Build/thread-table failures return `ERR_NO_MEMORY`, roll the
  allocation back, and leave no child thread behind (the burned
  pid is not recycled).
- `Wait` refusals: unknown / already-waited / other-parent pid is
  `ERR_NOT_FOUND`; zero pid, non-zero reserved, or unaligned
  status pointer is `ERR_INVALID_ARGUMENT`; a status pointer
  outside the caller's window or in an unmapped hole is
  `ERR_PERMISSION` and is never written (the zombie is kept, so
  the parent can retry with a valid pointer).
- The calling slot is derived from the loaded CR3 in the syscall
  entry stub, never from a user argument; a syscall from an unknown
  root halts fail-closed in the stub.

## Two-process machinery

- `memory::x86_64` now has two process slots, each with its own
  PML4/PDPT/PD tables, ELF frame pool, and exit-continuation stack.
  Parent and child map the same user VAs to different frames under
  different CR3s; the scheduler records each thread's CR3 and
  reloads it on timer switches.
- All syscall dispatch state is per-slot (exit continuation,
  write/yield/exit/fault stats, saved user RSP, syscall kernel
  stack). Separate syscall stacks are load-bearing: `Yield` parks a
  process inside its syscall handler, so the other process's
  syscalls — and CPL3 timer IRQ frames at TSS rsp0 — must not
  overwrite the parked frame. The syscall stacks therefore also do
  not alias the boot/TSS-rsp0 stack.
- A CPL3 page fault reaps only the faulting slot (identified by
  CR3); the other process keeps running. A fault-reaped child
  becomes a zombie with status 1 for its parent's `Wait`.
- Slot reuse also reuses the exited child's scheduler thread slot
  (`preemptive::spawn` recycles `Exited` slots, never the boot
  slot, and resets the dispatch count), so repeated spawn/wait
  cycles do not consume a fresh thread slot each time.
- Implementation note: the `hlt` in the yield wait must not be
  `nomem` asm — with `nomem` the compiler hoisted the tick-counter
  load out of the loop and the yield spun forever on a cached tick
  while heartbeat advanced (observed in QEMU, then fixed).

## Honest limits

Two process slots (one spawnable), not general multi-process
scheduling: only slot 0 may spawn/wait and only its own children,
`Wait` polls the allocator while parked on the parent's syscall
stack (no wait queue / blocked state yet; `Yield` likewise waits
out a quantum), the ramfs is embedded read-only (no disk/writes;
see `docs/RAMFS-SPAWN-PATH.md`), no capability checks, no IPC
between parent and
child, and the serial shell `ps` snapshot is still not wired to
the process slots. Kernel identity leaves remain RW+X; W^X
applies to the user window.
