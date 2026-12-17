# spawn-child — the Spawn-created second process

A real, statically linked ELF64 executable (GNU `as` + `ld`, no libc)
registered as spawn image id 1. The `Spawn` syscall
(`kernel/src/ring3_cell.rs`) loads it into process slot 1 under its
own per-process CR3 and scheduler thread, building its initial stack
as `[argc][argv...][NULL][strings...]` from the argv the parent
passed, expected here as `{"spawn-child", "hello-from-parent", "42"}`.

It verifies argc/argv exactly (including the NULL terminator), then
alternates `Write`/`Yield` ticks so its output interleaves with the
parent's under the scheduler — the second-process scheduling proof.
Public CELL ABI only (`Yield=0`, `Exit=1`, `Write=8`); see the
header comment in `child.S` for the exit-code table and
`docs/SPAWN-ARGV.md` for the contract.

Layout (see `child.ld`): ET_EXEC at the user-window base
`0x40000000`, three page-disjoint `PT_LOAD` segments — `.text` R+X,
`.rodata` R, `.data` R+W. The loader supplies one R+W NX stack page
at the top of the 64-page user window, with argc/argv at its top.

## Building

The kernel build assembles it automatically (`kernel/build.rs`,
requires GNU binutils `as`/`ld` on PATH, overridable via `AS`/`LD`)
and embeds the resulting ELF with `include_bytes!`. No prebuilt
binary is checked in.
