#!/usr/bin/env bash
# Local QEMU boot-evidence smoke for Cellkernel.
#
# Prerequisite artifacts (build first):
#   cargo +nightly build --release -p aweos-kernel-bin --target x86_64-unknown-none
#   cargo +nightly build --release -p aweloader --bin aweloader \
#       --features qemu-debugcon --target x86_64-unknown-uefi
#   python3 scripts/make_images.py
#
# QEMU discovery: $QEMU_BIN if set, else the user-local install in
# ${QEMU_LOCAL:-$HOME/workspace/qemu-local} (see its README), else
# qemu-system-x86_64 from PATH. The UEFI/OVMF check runs only when
# OVMF_CODE_4M.fd/OVMF_VARS_4M.fd are found under $QEMU_LOCAL or
# /usr/share/OVMF; otherwise it reports SKIP (not PASS).
#
# Each kernel path must reach "AWEOS: kernel is alive" on serial and
# complete the Ring 3 cell sequence under its per-process CR3: public
# Write from CPL3, refused kernel-buffer write, HELLO (cs=35), public
# Exit(0) + reap, then the isolation probe faulting on a kernel-page
# write and being reaped, then the ELF64 hello-elf user program
# (loader refuses a bad-magic image, maps its 3 segments, runs it at
# CPL3: rodata + data writes, refused hole write, clean Exit(0)),
# then spawn-parent with kernel-built argv proving Spawn/Wait
# refusals, spawning spawn-child (own CR3/thread) with argv,
# parent/child Write/Yield ticks interleaving, the parent Waiting
# the child (status 0, slot freed), a double wait refused, a
# second child spawned into the reused slot under a fresh pid and
# Waited too, then SpawnPath refusals (unknown/traversal/non-ELF/
# kernel path) and file-reader spawned BY PATH from the ramfs
# (/bin/file-reader, pid 259) proving Open/Read/Close over
# /etc/motd + /etc/awe-release (exact bytes written back, chunked
# reads, EOF, refused kernel/read-only buffers), Waited too, back
# in kernel CPL0 PASS. Tick interleaving order is checked by the parent/child tick
# markers all being present plus the kernel's per-process
# write/yield/switch accounting line, not by exact line order.
# The
# interactive console check additionally types help/version/threads/
# uptime/ps/syscalls/caps/ls into the COM1 shell over -serial stdio and
# requires the real dispatcher answers (prompt, version line,
# kernel-thread count, scheduler ticks, boot supervisor process and kernel-core Cell
# snapshot, the verified /etc/cap-policy table from `caps` plus
# per-program lookups incl. a no-entry /tmp program granted none),
# then `run /bin/fs-tool` (shell spawn+wait of a ramfs
# ELF program proving writable /tmp create/write/read, Stat/
# ReadDir, truncate/unlink and their refusals from CPL3, exit
# status 0 reported by the shell), `ls`/`cat`/`stat` of the
# /tmp/note.txt it leaves behind, shell `rmdir` of the empty
# /tmp/work it leaves (plus a refused `rmdir /tmp`), shell
# `mkdir /tmp/shelldir` + stat + duplicate-mkdir refusal + rmdir
# of it, shell `mv` of /tmp/note.txt to /tmp/renamed.txt, `cat`
# of the new name, `mv` back, refused `mv` to a base path and
# from a missing source, shell `touch /tmp/shellfile.txt` + stat
# + duplicate-touch refusal + touch of the existing note.txt
# refused without truncating it (cat still shows its contents),
# shell `rm` of the touched file + repeat-rm refusal + refused
# `rm /etc/motd` + refused `rm` of a directory (mkdir/rmdir pair
# around it), shell `cp` of /etc/motd and of /tmp/note.txt into
# /tmp (stat/cat prove the copies) + refused repeat `cp`
# (destination exists, unchanged), refused `cp` from a missing
# source, to a base path, and of a directory, shell
# `echo hello redirect > /tmp/echo.txt` + cat, a truncating
# second redirect + cat/stat, refused redirect to a base path,
# append (`>>`) to the existing file + cat/stat (size grows,
# old text kept), append creating a new file + cat, refused
# append to a base path, refused double-operator redirect
# leaving the file unchanged (cat again), a refused
# `run /etc/motd`
# (not an ELF program), and `run /bin/hello-elf` (status 0).
# The virtio-blk check attaches a raw disk whose sector 0 holds a
# known pattern and requires the kernel's real modern-virtio device
# path (capability parse, BAR MMIO, VERSION_1+FLUSH negotiation,
# split queue 0, polled completion) to read it back through the
# block layer (bounded queue, bounds refusal for sector==capacity),
# then write a known pattern to the last sector, flush, read it
# back byte-for-byte, restore the original (zero) sector, flush,
# and verify the restore — used_len/status and exact checksums on
# serial, plus a post-run check that the image on disk really has
# sector 0 intact and the last sector restored to zeros. Diskless
# paths above must instead print the honest skipped line, which the
# kernel-direct log is also checked for below.
# The UEFI path must reach the fail-closed trust-root stop; it does
# NOT transfer control to the kernel (no KERNEL.EWI / trust root).
set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
QEMU_LOCAL="${QEMU_LOCAL:-$HOME/workspace/qemu-local}"
OUT="${1:-$ROOT/dist/qemu-smoke}"
mkdir -p "$OUT"

if [ -n "${QEMU_BIN:-}" ]; then
    QEMU=("$QEMU_BIN")
elif [ -x "$QEMU_LOCAL/root/usr/bin/qemu-system-x86_64" ]; then
    export LD_LIBRARY_PATH="$QEMU_LOCAL/root/usr/lib/x86_64-linux-gnu:$QEMU_LOCAL/root/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    export QEMU_MODULE_DIR="$QEMU_LOCAL/root/usr/lib/x86_64-linux-gnu/qemu"
    QEMU=("$QEMU_LOCAL/root/usr/bin/qemu-system-x86_64"
          -L "$QEMU_LOCAL/root/usr/share/qemu"
          -L "$QEMU_LOCAL/root/usr/share/seabios")
else
    QEMU=(qemu-system-x86_64)
fi

fail=0
run_kernel() { # name log extra-marker extra-qemu-args...
    local name="$1" log="$2" extra_marker="$3"; shift 3
    # 40s: under parallel TCG load (other agents compiling on
    # this host) the full boot cell sequence is slow. Note the
    # empty BIOS/ISO serial logs seen on 2026-12-17 were NOT a
    # timeout: stage1 entered protected mode with IF=1 and no
    # IDT, so a timer IRQ mid-copy triple-faulted (QEMU exited
    # in ~1s). Fixed by cli before the PM transition; stage1 now
    # also prints "Booting AWEOS..." + L/J markers on COM1, and
    # the BIOS/ISO checks below require that banner so a
    # pre-kernel failure can no longer look like an empty log.
    timeout --signal=TERM --kill-after=2s 40s "${QEMU[@]}" \
        -machine pc,accel=tcg -cpu qemu64 -m 512M "$@" \
        -display none -serial "file:$log" -monitor none -nic none \
        -no-reboot >/dev/null 2>&1
    ok=1
    for marker in "AWEOS: boot runtime installed: supervisor process 1 Runnable, kernel-core cell Starting" \
                  "AWEOS: supervisor dispatch target prepared" \
                  "AWEOS: supervisor process 1 confirmed Running, kernel-core cell Running/Healthy" \
                  "AWEOS: supervisor process 1 executed its first quantum" \
                  "AWEOS: supervisor cpu accounting charged=1" \
                  "AWEOS: supervisor yielded: state Runnable, boot continuation resumed" \
                  "AWEOS: supervisor dispatch target prepared: round 4" \
                  "AWEOS: supervisor process 1 executed quantum 4" \
                  "AWEOS: kernel is alive" \
                  "[ring3] entering CPL3 phase=public-abi" \
                  "[ring3] write(1) from CPL3: hello from CPL3 via public write syscall" \
                  "[ring3] syscall refused number=8 result=2" \
                  "[ring3] SYSCALL hello from CPL3 cs=35" \
                  "[ring3] public exit slot=0 status=0" \
                  "[ring3] reaped cell phase A" \
                  "[ring3] entering CPL3 phase=isolation-probe" \
                  "[ring3] CPL3 page fault addr=1048576 error=7" \
                  "[ring3] isolation probe reaped" \
                  "[elf] malformed image (bad magic) refused by loader" \
                  "[elf] loaded hello-elf: entry=1073741824 segments=3 segment_pages=3" \
                  "[elf] segment va=1073741824" \
                  "flags=R-X" \
                  "flags=RW-" \
                  "[elf] stack va=1073999872 flags=RW- (NX); entering CPL3 phase=elf64-hello" \
                  "[ring3] write(1) from CPL3: hello from ELF64 user program (rodata segment)" \
                  "[ring3] write(1) from CPL3: elf64 user program: data counter=42, bss zeroed, stack ok" \
                  "[ring3] write refused: buffer not mapped user memory" \
                  "[elf] hello-elf exited cleanly status=0" \
                  "[elf] loaded spawn-parent:" \
                  "argc=2" \
                  "entering CPL3 phase=spawn-parent" \
                  "[ring3] write(1) from CPL3: parent: argv verified argc=2 argv0=spawn-parent argv1=phase-d" \
                  "[ring3] syscall refused number=2 result=3" \
                  "[ring3] syscall refused number=2 result=2" \
                  "[ring3] syscall refused number=2 result=1" \
                  "[spawn] refused: argv string not mapped user memory" \
                  "[wait] refused: no such child pid=257" \
                  "[ring3] syscall refused number=9 result=2" \
                  "[ring3] syscall refused number=9 result=1" \
                  "[ring3] write(1) from CPL3: parent: spawn+wait refusals verified" \
                  "[spawn] created child pid=257 image=1 argc=3 argv0=spawn-child argv1=hello-from-parent argv2=42" \
                  "[spawn] refused: child slot already taken" \
                  "[ring3] write(1) from CPL3: parent: spawned child pid=257, second spawn refused busy" \
                  "[ring3] write(1) from CPL3: parent tick 0" \
                  "[ring3] write(1) from CPL3: child: argv verified argc=3 argv1=hello-from-parent argv2=42" \
                  "[ring3] write(1) from CPL3: child tick 0" \
                  "[ring3] write(1) from CPL3: parent tick 3" \
                  "[ring3] write(1) from CPL3: child tick 3" \
                  "[ring3] write(1) from CPL3: parent done" \
                  "[ring3] write(1) from CPL3: child done" \
                  "[wait] waited child pid=257 status=0, slot freed for reuse" \
                  "[spawn] created child pid=258 image=1 argc=3" \
                  "[ring3] write(1) from CPL3: parent: waited child pid=257 status=0, double wait refused, slot reused pid=258" \
                  "[spawn] child reaped pid=258 result=1 status=0 writes=6" \
                  "[wait] waited child pid=258 status=0, slot freed for reuse" \
                  "[ramfs] mounted base files=9" \
                  "[cap-policy] verified /etc/cap-policy sha256=03a9206d053f821ba4199be7f0b378f52f4206845ea932d3e384a313133c6ddc entries=7" \
                  "writable=/tmp max_files=8 max_file_bytes=8192" \
                  "[spawn] refused: path not found path=/no/such/program" \
                  "[spawn] refused: invalid path=/bin/../etc/motd" \
                  "[spawn] refused: not an ELF64 program path=/etc/motd" \
                  "[ring3] syscall refused number=12 result=2" \
                  "[ring3] write(1) from CPL3: parent: spawn-path refusals verified" \
                  "[spawn] created child pid=259 path=/bin/file-reader argc=2 argv0=file-reader argv1=/etc/motd" \
                  "[ring3] write(1) from CPL3: file-reader: argv verified argc=2 argv1=/etc/motd, spawned by path" \
                  "[ramfs] open refused: invalid path=/etc/../etc/motd" \
                  "[ramfs] open refused: not found path=/no/such/file" \
                  "[ramfs] open slot=1 fd=3 path=/etc/motd bytes=44" \
                  "[ramfs] open slot=1 fd=4 path=/etc/awe-release bytes=32" \
                  "[ramfs] read refused: buffer not writable user memory" \
                  "[ramfs] read slot=1 fd=4 bytes=32 offset=32" \
                  "[ramfs] read slot=1 fd=4 bytes=0 offset=32 eof=1" \
                  "[ramfs] read slot=1 fd=3 bytes=16 offset=16" \
                  "[ramfs] read slot=1 fd=3 bytes=28 offset=44" \
                  "[ring3] write(1) from CPL3: hello from ramfs /etc/motd via read syscall" \
                  "[ramfs] read slot=1 fd=3 bytes=0 offset=44 eof=1" \
                  "[ramfs] close slot=1 fd=3" \
                  "[ramfs] read refused: fd not open slot=1 fd=3" \
                  "[ring3] write(1) from CPL3: file-reader done: ramfs open/read/close + EOF + refusals verified" \
                  "[spawn] child reaped pid=259 result=1 status=0 writes=4 write_bytes=211 yields=0 reads=5 read_bytes=76" \
                  "[wait] waited child pid=259 status=0, slot freed for reuse" \
                  "[spawn] parent reaped pid=256 result=1 status=0 writes=11 yields=4" \
                  "[spawn] child reaped pid=257 result=1 status=0 writes=6" \
                  "[spawn] parent+child complete: parent writes=11 yields=4 children_spawned=3 children_waited=3 child_slot_empty=1 child_total_writes=16 child_total_yields=8 last_child writes=4 yields=0 reads=5 read_bytes=76" \
                  "[ring3] back in kernel CPL0 result=PASS" \
                  "[shell] run enabled: shell may run ramfs programs"; do
        grep -qF "$marker" "$log" 2>/dev/null || ok=0
    done
    if [ -n "$extra_marker" ]; then
        grep -qF "$extra_marker" "$log" 2>/dev/null || ok=0
    fi
    if [ "$ok" = 1 ]; then
        echo "PASS $name (serial: $log)"
    else
        echo "FAIL $name (serial: $log)"; fail=1
    fi
}

run_kernel "qemu-kernel-direct" "$OUT/kernel-serial.log" "" \
    -kernel "$ROOT/target/x86_64-unknown-none/release/aweos"
run_kernel "bios-stage1-img" "$OUT/bios-serial.log" "Booting AWEOS..." \
    -drive "if=ide,format=raw,file=$ROOT/dist/aweos-bios.img" -boot order=c
# GRUB owns the ISO boot banner; the BIOS stage1 text is not emitted here.
# The shared kernel/Ring 3 milestones below are the ISO boot acceptance evidence.
run_kernel "iso-stage1" "$OUT/iso-serial.log" "" \
    -cdrom "$ROOT/dist/aweos-x86_64.iso" -boot order=d

OVMF_CODE=""; OVMF_VARS=""
for dir in "$QEMU_LOCAL/root/usr/share/OVMF" /usr/share/OVMF /usr/share/edk2/ovmf; do
    if [ -s "$dir/OVMF_CODE_4M.fd" ] && [ -s "$dir/OVMF_VARS_4M.fd" ]; then
        OVMF_CODE="$dir/OVMF_CODE_4M.fd"; OVMF_VARS="$dir/OVMF_VARS_4M.fd"; break
    fi
done
if [ -z "$OVMF_CODE" ]; then
    echo "SKIP uefi-ovmf (OVMF_CODE_4M.fd not found)"
else
    cp "$OVMF_VARS" "$OUT/OVMF_VARS.fd"; chmod +w "$OUT/OVMF_VARS.fd"
    timeout --signal=TERM --kill-after=2s 25s "${QEMU[@]}" \
        -machine pc,accel=tcg -cpu qemu64 -m 512M \
        -drive "if=pflash,format=raw,unit=0,readonly=on,file=$OVMF_CODE" \
        -drive "if=pflash,format=raw,unit=1,file=$OUT/OVMF_VARS.fd" \
        -drive "if=none,id=uefi_disk,format=raw,file=$ROOT/dist/aweos-uefi.img" \
        -device qemu-xhci,id=xhci \
        -device usb-storage,drive=uefi_disk,bus=xhci.0,bootindex=1 \
        -net none -display none -serial "file:$OUT/uefi-serial.log" \
        -monitor none -debugcon "file:$OUT/uefi-debug.log" \
        -global isa-debugcon.iobase=0x402 -no-reboot -no-shutdown \
        >/dev/null 2>&1
    ok=1
    for marker in "AWEOS:UEFI:ENTRY:PASS" "AWEOS:UEFI:ACPI:PASS" \
                  "AWEOS:UEFI:ALLOCATOR:PASS" \
                  "AWEOS:UEFI:BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED"; do
        grep -q "$marker" "$OUT/uefi-debug.log" 2>/dev/null || ok=0
    done
    if [ "$ok" = 1 ]; then
        echo "PASS uefi-ovmf-fail-closed (debugcon: $OUT/uefi-debug.log)"
    else
        echo "FAIL uefi-ovmf-fail-closed (debugcon: $OUT/uefi-debug.log)"; fail=1
    fi
fi

# Interactive serial-console check (direct kernel path): drive the
# shell over stdio. Input is delayed so the console thread is
# polling before the first command arrives, and `run` is typed
# only after the boot cell sequence has had time to complete and
# enable it (the kernel-path markers above prove that sequence).
# The pre-`run` delay is generous: on 2026-12-17 under parallel
# compile load the boot sequence was still running when `run
# /bin/fs-tool` was typed at ~12s and the shell honestly refused
# it, cascading into missing /tmp state for every later command.
console_log="$OUT/console-serial.log"
( sleep 4; printf 'help\r'; sleep 1; printf 'version\r'; sleep 1
  printf 'threads\r'; sleep 1; printf 'uptime\r'; sleep 1
  printf 'ps\r'; sleep 1; printf 'cells\r'; sleep 1
  printf 'syscalls\r'; sleep 1
  printf 'caps\r'; sleep 1; printf 'caps /bin/fs-tool\r'; sleep 1
  printf 'caps /tmp/fs-tool\r'; sleep 1
  printf 'ls\r'; sleep 8; printf 'run /bin/fs-tool\r'; sleep 3
  printf 'ls\r'; sleep 1; printf 'cat /tmp/note.txt\r'; sleep 1
  printf 'stat /tmp/note.txt\r'; sleep 1
  printf 'rmdir /tmp/work\r'; sleep 1
  printf 'rmdir /tmp\r'; sleep 1
  printf 'mkdir /tmp/shelldir\r'; sleep 1
  printf 'stat /tmp/shelldir\r'; sleep 1
  printf 'mkdir /tmp/shelldir\r'; sleep 1
  printf 'rmdir /tmp/shelldir\r'; sleep 1
  printf 'mv /tmp/note.txt /tmp/renamed.txt\r'; sleep 1
  printf 'cat /tmp/renamed.txt\r'; sleep 1
  printf 'mv /tmp/renamed.txt /tmp/note.txt\r'; sleep 1
  printf 'mv /tmp/note.txt /etc/x\r'; sleep 1
  printf 'mv /tmp/missing /tmp/x\r'; sleep 1
  printf 'touch /tmp/shellfile.txt\r'; sleep 1
  printf 'stat /tmp/shellfile.txt\r'; sleep 1
  printf 'touch /tmp/shellfile.txt\r'; sleep 1
  printf 'touch /tmp/note.txt\r'; sleep 1
  printf 'cat /tmp/note.txt\r'; sleep 1
  printf 'rm /tmp/shellfile.txt\r'; sleep 1
  printf 'rm /tmp/shellfile.txt\r'; sleep 1
  printf 'rm /etc/motd\r'; sleep 1
  printf 'mkdir /tmp/dirtest\r'; sleep 1
  printf 'rm /tmp/dirtest\r'; sleep 1
  printf 'rmdir /tmp/dirtest\r'; sleep 1
  printf 'cp /etc/motd /tmp/motd-copy.txt\r'; sleep 1
  printf 'stat /tmp/motd-copy.txt\r'; sleep 1
  printf 'cp /tmp/note.txt /tmp/note-copy.txt\r'; sleep 1
  printf 'cat /tmp/note-copy.txt\r'; sleep 1
  printf 'cp /etc/motd /tmp/motd-copy.txt\r'; sleep 1
  printf 'cp /tmp/missing /tmp/x\r'; sleep 1
  printf 'cp /tmp/note.txt /etc/x\r'; sleep 1
  printf 'cp /etc /tmp/etc-copy\r'; sleep 1
  printf 'echo hello redirect > /tmp/echo.txt\r'; sleep 1
  printf 'cat /tmp/echo.txt\r'; sleep 1
  printf 'echo shorter > /tmp/echo.txt\r'; sleep 1
  printf 'cat /tmp/echo.txt\r'; sleep 1
  printf 'stat /tmp/echo.txt\r'; sleep 1
  printf 'echo nope > /etc/motd\r'; sleep 1
  printf 'echo appended >> /tmp/echo.txt\r'; sleep 1
  printf 'cat /tmp/echo.txt\r'; sleep 1
  printf 'stat /tmp/echo.txt\r'; sleep 1
  printf 'echo first >> /tmp/appended.txt\r'; sleep 1
  printf 'cat /tmp/appended.txt\r'; sleep 1
  printf 'echo nope >> /etc/motd\r'; sleep 1
  printf 'echo nope >> /tmp/echo.txt >> /tmp/other.txt\r'; sleep 1
  printf 'cat /tmp/echo.txt\r'; sleep 1
  printf 'stat /tmp/work\r'; sleep 1
  printf 'run /etc/motd\r'; sleep 1
  printf 'run /bin/hello-elf\r'; sleep 2 ) | \
    timeout --signal=TERM --kill-after=2s 80s "${QEMU[@]}" \
        -machine pc,accel=tcg -cpu qemu64 -m 512M \
        -kernel "$ROOT/target/x86_64-unknown-none/release/aweos" \
        -display none -serial stdio -monitor none -nic none \
        -no-reboot >"$console_log" 2>&1
console_ok=1
for marker in "cell> " "commands (exit/run/touch/rm/mkdir/rmdir/mv/cp/echo>/>> only request" \
              "CellKernel (aweos-kernel)" \
              "scheduler ticks:" \
              "PID STATE CPU_BUDGET MEM_BUDGET IPC_BUDGET" \
              "1 runnable 18446744073709551611 18446744073709551615 18446744073709551615" \
              "CELL KIND PROCESS STATE HEALTH FAILURES" \
              "1 kernel-core 1 running healthy 0" \
              "13 stat implemented" "17 truncate implemented" \
              "21 rename implemented" \
              "cap-policy /etc/cap-policy sha256=03a9206d053f821ba4199be7f0b378f52f4206845ea932d3e384a313133c6ddc integrity=verified entries=7" \
              "shell granted: spawn,fs-write" \
              "/bin/spawn-parent spawn,fs-write fs-write" \
              "/bin/fs-tool policy=fs-write effective=fs-write" \
              "/tmp/fs-tool policy=no-entry effective=none" \
              "/bin/fs-tool" \
              "[shell] run path=/bin/fs-tool pid=260" \
              "[ramfs] create slot=1 fd=3 path=/tmp/note.txt" \
              "[ramfs] write slot=1 fd=3 bytes=26 offset=26" \
              "[ramfs] stat path=/tmp/note.txt size=26 kind=file writable=1" \
              "[ramfs] readdir dir=/tmp index=0 name=note.txt" \
              "[ramfs] truncate slot=1 fd=3 len=3" \
              "[ramfs] unlink path=/tmp/scratch.txt" \
              "fs-tool done: create/write/read/seek/stat/readdir/truncate/unlink/mkdir/rmdir/rename + refusals verified" \
              "run: /bin/fs-tool pid=260 exited status=0" \
              "/tmp/note.txt 26 writable" \
              "hello from writable ramfs" \
              "/tmp/note.txt size=26 kind=file writable=1 children=0 caps=none" \
              "[ramfs] mkdir path=/tmp/work" \
              "[ramfs] rmdir refused: directory not empty path=/tmp/work" \
              "[ramfs] rmdir path=/tmp/work" \
              "[ramfs] rename refused: destination exists src=/tmp/note.txt dst=/tmp/work" \
              "[ramfs] rename src=/tmp/note.txt dst=/tmp/work/note.txt" \
              "[ramfs] rename src=/tmp/work/note.txt dst=/tmp/note.txt" \
              "[ramfs] rename src=/tmp/work dst=/tmp/moved" \
              "[ramfs] rename src=/tmp/moved dst=/tmp/work" \
              "rmdir: removed /tmp/work" \
              "rmdir: refused: protected (only empty /tmp Mkdir directories) path=/tmp" \
              "mkdir: created /tmp/shelldir" \
              "/tmp/shelldir size=0 kind=directory writable=1 children=0 caps=none" \
              "mkdir: refused: already exists path=/tmp/shelldir" \
              "rmdir: removed /tmp/shelldir" \
              "mv: moved /tmp/note.txt -> /tmp/renamed.txt" \
              "mv: moved /tmp/renamed.txt -> /tmp/note.txt" \
              "mv: refused: protected (only within /tmp) src=/tmp/note.txt dst=/etc/x" \
              "mv: refused: no such source or destination parent src=/tmp/missing dst=/tmp/x" \
              "touch: created /tmp/shellfile.txt" \
              "/tmp/shellfile.txt size=0 kind=file writable=1 children=0 caps=none" \
              "touch: refused: already exists (left unchanged) path=/tmp/shellfile.txt" \
              "touch: refused: already exists (left unchanged) path=/tmp/note.txt" \
              "rm: removed /tmp/shellfile.txt" \
              "rm: refused: no such file path=/tmp/shellfile.txt" \
              "rm: refused: protected (only under /tmp) path=/etc/motd" \
              "mkdir: created /tmp/dirtest" \
              "rm: refused: is a directory (use rmdir) path=/tmp/dirtest" \
              "rmdir: removed /tmp/dirtest" \
              "cp: copied /etc/motd -> /tmp/motd-copy.txt bytes=44" \
              "/tmp/motd-copy.txt size=44 kind=file writable=1 children=0 caps=none" \
              "cp: copied /tmp/note.txt -> /tmp/note-copy.txt bytes=26" \
              "cp: refused: destination exists (left unchanged) src=/etc/motd dst=/tmp/motd-copy.txt" \
              "cp: refused: no such source or destination parent src=/tmp/missing dst=/tmp/x" \
              "cp: refused: protected (destination only under /tmp) src=/tmp/note.txt dst=/etc/x" \
              "cp: refused: source is a directory, or destination parent is not a directory src=/etc dst=/tmp/etc-copy" \
              "echo: wrote /tmp/echo.txt bytes=15" \
              "hello redirect" \
              "echo: wrote /tmp/echo.txt bytes=8" \
              "/tmp/echo.txt size=8 kind=file writable=1 children=0 caps=none" \
              "echo: refused: protected (only under /tmp) path=/etc/motd" \
              "echo: appended /tmp/echo.txt bytes=9 size=17" \
              "shorter" \
              "appended" \
              "/tmp/echo.txt size=17 kind=file writable=1 children=0 caps=none" \
              "echo: appended /tmp/appended.txt bytes=6 size=6" \
              "first" \
              "error: invalid redirect (echo [text...] > <path> or >> <path>)" \
              "child_caps=2 policy=fs-write" \
              "error: no such file (try 'ls')" \
              "run: refused: not an ELF64 program" \
              "run: /bin/hello-elf pid=261 exited status=0"; do
    grep -qF "$marker" "$console_log" 2>/dev/null || console_ok=0
done
# Kernel-thread count is 5 before the spawn phase creates the child
# thread and 6 after; which one the console sees depends on TCG
# timing, so either is accepted here (the kernel-path markers above
# prove the spawn itself).
grep -qE "kernel threads: [56]" "$console_log" 2>/dev/null || console_ok=0
if [ "$console_ok" = 1 ]; then
    echo "PASS serial-console-interactive (serial: $console_log)"
else
    echo "FAIL serial-console-interactive (serial: $console_log)"; fail=1
fi

# Real virtio-blk device check (direct kernel path + patterned disk).
virtio_img="$OUT/virtio-blk.img"
python3 - "$virtio_img" <<'PYEOF2'
import sys
pattern = b"AWE-CELLKERNEL-VIRTIO-BLK-SECTOR0-OK!"
sector = pattern + bytes([0xA5]) * (512 - len(pattern))
with open(sys.argv[1], "wb") as f:
    f.write(sector + bytes(512 * 2047))
PYEOF2
timeout --signal=TERM --kill-after=2s 40s "${QEMU[@]}" \
    -machine pc,accel=tcg -cpu qemu64 -m 512M \
    -kernel "$ROOT/target/x86_64-unknown-none/release/aweos" \
    -drive "if=none,id=vblk,format=raw,file=$virtio_img" \
    -device virtio-blk-pci,drive=vblk,disable-legacy=on \
    -display none -serial "file:$OUT/virtio-blk-serial.log" \
    -monitor none -nic none -no-reboot >/dev/null 2>&1
virtio_ok=1
for marker in "[virtio-blk] found bus=0" "id=0x1042" \
              "[virtio-blk] negotiated VERSION_1" \
              "[virtio-blk] capacity_sectors=2048" \
              "[virtio-blk] read sector=0 used_id=0 used_len=513 status_byte=0 checksum=80951" \
              '[virtio-blk] sector0[0..32]="AWE-CELLKERNEL-VIRTIO-BLK-SECTOR"' \
              "[virtio-blk] PASS real device read verified" \
              "[block] layer capacity_sectors=2048 queue_depth=8 read_only=0 flush_supported=1" \
              "[block] refused op=read sector=2048 len=1 reason=out-of-bounds (fail-closed, device untouched)" \
              "[virtio-blk] scratch sector=2047 original_checksum=0" \
              "[virtio-blk] write sector=2047 used_len=1 status_byte=0 checksum=45389" \
              "[virtio-blk] flush status_byte=0" \
              "[virtio-blk] readback sector=2047 checksum=45389 match=1" \
              "[virtio-blk] restore sector=2047 checksum=0 match=1" \
              "[block] stats submitted=8 completed=8 failed=0 refused=1 queued=0" \
              "[virtio-blk] PASS real device read+write+readback+restore verified" \
              "AWEOS: kernel is alive"; do
    grep -qF "$marker" "$OUT/virtio-blk-serial.log" 2>/dev/null || virtio_ok=0
done
# The image on disk must be net unchanged: sector 0 pattern intact,
# last sector restored to zeros after the write exercise.
python3 - "$virtio_img" <<'PYEOF3' || virtio_ok=0
import sys
data = open(sys.argv[1], "rb").read()
pattern = b"AWE-CELLKERNEL-VIRTIO-BLK-SECTOR0-OK!"
assert data[:len(pattern)] == pattern, "sector0 pattern damaged"
assert data[-512:] == bytes(512), "last sector not restored"
PYEOF3
# The diskless kernel-direct boot must honestly report the skip.
grep -qF "[virtio-blk] no virtio-blk PCI device present; skipped" \
    "$OUT/kernel-serial.log" 2>/dev/null || virtio_ok=0
if [ "$virtio_ok" = 1 ]; then
    echo "PASS virtio-blk-real-read-write (serial: $OUT/virtio-blk-serial.log)"
else
    echo "FAIL virtio-blk-real-read-write (serial: $OUT/virtio-blk-serial.log)"; fail=1
fi

exit "$fail"
