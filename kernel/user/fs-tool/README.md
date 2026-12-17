# fs-tool — writable ramfs + Stat/ReadDir proof program

A real, statically linked ELF64 executable (GNU `as` + `ld`, no libc)
stored in the kernel's embedded ramfs base at `/bin/fs-tool`. Run it
from the serial shell with `run /bin/fs-tool` (or spawn it by path).

It proves the writable overlay and metadata syscalls from CPL3:
`Create` refuses a read-only base path, a traversal path, and a
kernel path pointer; creates `/tmp/note.txt` and writes it through
the `Write` syscall on the file fd (kernel-buffer/bogus-fd writes
and an over-cap `Truncate` refused); reopens it read-only (writes
and truncate on that descriptor refused) and reads the exact bytes
back and `Seek`s it (SET/CUR/END, past-EOF EOF read,
negative/unknown-whence/bogus-fd refusals); `Stat`s the writable file, `/etc/motd`, and the `/bin`
directory (unknown/traversal paths and kernel/read-only output
buffers refused); `ReadDir`s `/tmp` and `/` (past-the-end,
file-as-directory, and kernel-pointer refusals); then creates
`/tmp/scratch.txt`, truncates it to 3 bytes, verifies the truncated
contents, unlinks it, and proves `Stat`/`Unlink` after unlink and
`Unlink` of a base file are refused; then `Mkdir`s `/tmp/work`
(again/base-area/unknown-parent/file-parent refusals and `Create`
over the directory refused), creates `/tmp/work/inner.txt` inside
it, and `Stat`/`ReadDir` verify the real directory; then `Rmdir`
refusals (non-empty, regular file, protected `/tmp` and `/bin`,
missing), unlinking the inner file, a successful `Rmdir`,
`Rmdir`/`Stat` after removal refused, and `Mkdir` reusing the
freed slot; then `Rename` refusals (base either side, traversal,
missing source, existing destination, src == dst, missing
destination parent, `/tmp` itself, directory into itself, kernel
pointer, reserved argument), a cross-directory file rename and
back (`Stat` proves the old name gone and the size kept), and a
directory-subtree rename with a child inside and back (the
child's path rewritten with it). `/tmp/note.txt` and the empty
`/tmp/work` are left in place so the shell can `ls`/`cat`/`stat`/
`mv` the file and `rmdir` the directory afterwards. Exit 0 only
if every check passed; each failure exits with a distinct status
(see the header comment in `tool.S`).

Public CELL ABI only (`Exit=1`, `Read=7`, `Write=8`, `Open=10`,
`Close=11`, `Stat=13`, `ReadDir=14`, `Create=15`, `Unlink=16`,
`Truncate=17`, `Seek=18`, `Mkdir=19`, `Rmdir=20`, `Rename=21`); see `kernel/src/syscall/abi.rs` for the contract.

Layout (see `tool.ld`): ET_EXEC at the Cellkernel user-window base
`0x40000000`, three page-disjoint PT_LOAD segments — `.text` R+X,
`.rodata` R, `.data`/`.bss` R+W. The loader supplies one R+W NX
stack page at the top of the 64-page user window, with argc/argv at
its top (`argv[0]` must be `fs-tool`, extra args are ignored).

## Building

The kernel build assembles it automatically (`kernel/build.rs`,
requires GNU binutils `as`/`ld` on PATH, overridable via `AS`/`LD`)
and embeds the resulting ELF with `include_bytes!` into the ramfs
table (`kernel/src/ramfs.rs`). No prebuilt binary is checked in.
