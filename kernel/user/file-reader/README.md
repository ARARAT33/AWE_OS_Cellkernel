# file-reader — ramfs Open/Read/Close proof program

A real, statically linked ELF64 executable (GNU `as` + `ld`, no libc)
stored in the kernel's read-only ramfs at `/bin/file-reader` and
spawned **by path** by spawn-parent via the `SpawnPath` syscall,
with argv `{"file-reader", "/etc/motd"}`.

It verifies its argv, proves `Open` refuses a traversal path
(`ERR_INVALID_ARGUMENT`), an unknown path (`ERR_NOT_FOUND`), and a
kernel path pointer (`ERR_PERMISSION`), and that `Read`/`Close` on
a bogus fd are refused. It then opens `/etc/motd` (fd 3) and
`/etc/awe-release` (fd 4) simultaneously, proves `Read` refuses a
kernel buffer, a read-only (.rodata) buffer, and an oversized
length without advancing the file offset, reads
`/etc/awe-release` fully (exact bytes, then EOF = 0, then `Close`),
reads `/etc/motd` in two chunks (16 + 28 bytes, exact contents,
then EOF), writes both files' contents to the console, closes, and
proves `Read`/`Close` after `Close` are refused. Public CELL ABI
only (`Exit=1`, `Read=7`, `Write=8`, `Open=10`, `Close=11`); see
the header comment in `reader.S` for the exit-code table and
`docs/RAMFS-SPAWN-PATH.md` for the contract.

Layout (see `reader.ld`): ET_EXEC at the user-window base
`0x40000000`, three page-disjoint `PT_LOAD` segments — `.text`
R+X, `.rodata` R, `.data`/`.bss` R+W. The loader supplies one R+W
NX stack page at the top of the 64-page user window, with argc/argv
at its top.

## Building

The kernel build assembles it automatically (`kernel/build.rs`,
requires GNU binutils `as`/`ld` on PATH, overridable via `AS`/`LD`)
and embeds the resulting ELF with `include_bytes!` into the ramfs
table (`kernel/src/ramfs.rs`). No prebuilt binary is checked in.
