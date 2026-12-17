# spawn-parent — argv + Spawn + Yield + Wait proof program

A real, statically linked ELF64 executable (GNU `as` + `ld`, no libc)
that the kernel ELF loader (`kernel/src/elf.rs`) maps into process
slot 0 and runs at CPL3 as ring3 phase `spawn-parent`, with the
SysV-like initial stack `[argc][argv...][NULL][strings...]` and
argv `{"spawn-parent", "phase-d"}` built by the kernel.

It verifies its own argv, proves `Spawn` refuses an unknown image,
a kernel argv array, an oversized argc, and a kernel argv string,
and `Wait` refuses an unknown pid, a kernel status pointer, and a
non-zero reserved argument. It spawns `spawn-child` (image id 1)
with argv `{"spawn-child", "hello-from-parent", "42"}` expecting
pid 257, proves a second spawn is refused `ERR_BUSY`, alternates
`Write`/`Yield` ticks so parent and child output interleaves under
the scheduler, `Wait`s the child (expecting pid 257 and status 0),
proves a double wait is refused `ERR_NOT_FOUND`, respawns into the
freed slot expecting the fresh pid 258, and `Wait`s that child too.
It then proves `SpawnPath` refuses an unknown path, a traversal
path, a non-ELF ramfs file, and a kernel path pointer, spawns
file-reader **by path** (`/bin/file-reader`, argv
`{"file-reader", "/etc/motd"}`, expecting pid 259), and `Wait`s it
too. Public CELL ABI only (`Yield=0`, `Exit=1`, `Spawn=2`,
`Write=8`, `Wait=9`, `SpawnPath=12`); see the header comment in
`parent.S` for the exit-code table, `docs/SPAWN-ARGV.md` for the
spawn contract, and `docs/RAMFS-SPAWN-PATH.md` for the ramfs.

Layout (see `parent.ld`): ET_EXEC at the user-window base
`0x40000000`, three page-disjoint `PT_LOAD` segments — `.text` R+X,
`.rodata` R, `.data` R+W. The loader supplies one R+W NX stack page
at the top of the 64-page user window, with argc/argv at its top.

## Building

The kernel build assembles it automatically (`kernel/build.rs`,
requires GNU binutils `as`/`ld` on PATH, overridable via `AS`/`LD`)
and embeds the resulting ELF with `include_bytes!`. No prebuilt
binary is checked in.
