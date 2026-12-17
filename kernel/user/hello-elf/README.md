# hello-elf — first ELF64 user program

A real, statically linked ELF64 executable (GNU `as` + `ld`, no libc)
that the kernel ELF loader (`kernel/src/elf.rs`) maps into a
per-process address space and runs at CPL3. It uses only the public
CELL syscall ABI (`Write=8`, `Exit=1`) and self-checks its segments,
`.bss` zero-fill, stack, and refused out-of-window writes; see the
header comment in `hello.S` for the exit-code table.

Layout (see `hello.ld`): ET_EXEC at the user-window base
`0x40000000`, three page-disjoint `PT_LOAD` segments — `.text` R+X,
`.rodata` R, `.data`/`.bss` R+W. The loader supplies one R+W NX
stack page at the top of the 64-page user window.

## Building

The kernel build assembles it automatically (`kernel/build.rs`,
requires GNU binutils `as`/`ld` on PATH, overridable via `AS`/`LD`)
and embeds the resulting ELF with `include_bytes!`. No prebuilt
binary is checked in.

To build and inspect it by hand:

```sh
scripts/build-hello-elf.sh            # writes dist/hello-elf.elf
readelf -lW dist/hello-elf.elf
```
