# Ramfs (writable /tmp overlay), spawn-by-path, stat/readdir, shell run

Status: implemented and boot-verified under QEMU (kernel-direct,
BIOS image, ISO, interactive serial console) on 2026-12-17.
Filesystem: `kernel/src/ramfs.rs`. Programs proving it from CPL3:
`file-reader` (`kernel/user/file-reader/`), spawned by path as
`/bin/file-reader` by spawn-parent, and `fs-tool`
(`kernel/user/fs-tool/`), run from the serial shell with
`run /bin/fs-tool` (see `docs/SPAWN-ARGV.md` for the spawn/wait
machinery both build on).

## The filesystem

A bounded in-memory filesystem: a fixed read-only base table of
files embedded in the kernel at build time (initramfs-style; the
ELF programs are assembled from `kernel/user/*/` by
`kernel/build.rs`, no prebuilt binaries checked in) plus a bounded
writable overlay under `/tmp/`. Current base contents (8 files):

| Path | Contents |
|---|---|
| `/bin/hello-elf` | ELF64 loader-proof program |
| `/bin/spawn-parent` | ELF64 spawn-parent program |
| `/bin/spawn-child` | ELF64 spawn-child program |
| `/bin/file-reader` | ELF64 ramfs proof program |
| `/bin/fs-tool` | ELF64 writable-ramfs + stat/readdir proof program |
| `/etc/motd` | `hello from ramfs /etc/motd via read syscall\n` (44 bytes) |
| `/etc/awe-release` | `NAME=Cellkernel\nVERSION=wave-11\n` (32 bytes) |
| `/docs/readme.txt` | short description of the ramfs |

Bounds, all enforced by `RamFs::validate_table` at boot (the cell
phase stops fail-closed if the embedded table ever violates one,
and logs `[ramfs] mounted base files=8 total_bytes=...
writable=/tmp max_files=8 max_file_bytes=8192`): at most 16 base
files, 64 KiB per base file, 256 KiB base total, paths at most
63 bytes, no duplicate paths. The writable overlay holds at most
8 files of at most 8192 bytes each, only under `/tmp/` -- the base
table has no `/tmp` file, so the overlay can never shadow an
embedded program or config file, and no syscall can create, write,
truncate, or unlink a base file.

Paths are exact-match only — there is no normalization step.
A well-formed path is absolute, made of `[A-Za-z0-9._-/]`, with no
empty, `.`, or `..` components and no trailing `/`. Relative
paths, traversal (`/etc/../etc/motd`), `//`, backslash, NUL, and
non-ASCII bytes are refused as invalid, never resolved. Base
directories are derived from path prefixes (`/`, `/bin`, `/etc`,
`/docs`, and the always-present writable `/tmp`); under `/tmp`,
`Mkdir` additionally creates real bounded directory objects
(at most 4) that `Stat`/`ReadDir` see even while empty.
No permissions/ownership beyond the read-only
base vs writable `/tmp` split. This is separate from the
storage-service VFS contracts in `kernel/src/storage/` (still
unwired) and from any disk: nothing here persists across reboot.

## ABI (see `kernel/src/syscall/abi.rs`)

- `Open(path_ptr, 0, 0) -> fd | ERR_*` (10): `path_ptr` is a
  NUL-terminated path in the caller's user window, copied and
  validated byte by byte (page-table-walked, so kernel pointers
  and unmapped holes are `ERR_PERMISSION`, never dereferenced;
  over-long paths are `ERR_INVALID_ARGUMENT`). Traversal/malformed
  path: `ERR_INVALID_ARGUMENT`. Unknown path: `ERR_NOT_FOUND`.
  Fds are per-process, allocated from 3 upward, at most 4 open at
  once (`ERR_BUSY` past that), each with its own file offset.
  The fd table is cleared on every process incarnation reset, so
  a respawned child inherits no descriptors.
- `Read(fd, buf, len) -> bytes_read | ERR_*` (7): copies up to
  `len` bytes (cap 256) from the fd's offset into `buf` and
  advances the offset. The destination must lie in the caller's
  window and be mapped *writable* user memory (page-table walk in
  `memory::x86_64::process_user_range_writable_slot`): a kernel,
  hole, or read-only (.text/.rodata) buffer is `ERR_PERMISSION`,
  never written — the kernel copy runs in supervisor mode, where
  an RO user page would not fault, so the writable check is what
  keeps `Read` from overwriting the caller's own code. No refusal
  advances the offset. EOF returns 0, repeatedly; a short count
  means the file ended. Bogus/closed fd or oversized `len`:
  `ERR_INVALID_ARGUMENT`. (Inherited ABI convention: small
  `ERR_*` codes share the return register with byte counts; EOF 0
  is unambiguous, errors are told from short reads by context.)
- `Close(fd, 0, 0) -> ERR_OK | ERR_*` (11): releases the fd;
  bogus/already-closed is `ERR_INVALID_ARGUMENT`. The fd number
  is then reusable by a later `Open`.
- `Stat(path_ptr, out_ptr, 0) -> ERR_OK | ERR_*` (13): writes the
  32-byte struct `[size][kind: 0=file, 1=directory][writable]
  [children]` (four `u64`s) to `out_ptr`, which must be 8-aligned
  mapped *writable* user memory (kernel/hole/read-only is
  `ERR_PERMISSION`, never written). Files, prefix directories,
  `/tmp`, and `/` stat successfully; unknown is `ERR_NOT_FOUND`,
  traversal `ERR_INVALID_ARGUMENT`.
- `ReadDir(dir_ptr, index, out_ptr) -> ERR_OK | ERR_*` (14): the
  `index`-th immediate child of the directory, as the 96-byte
  struct `[name: u8[64] NUL-padded][size][kind][writable]
  [name_len]`, to the same validated writable output.
  Past-the-end is `ERR_NOT_FOUND` (EOF), a file as directory is
  `ERR_INVALID_ARGUMENT`, unknown directory `ERR_NOT_FOUND`.
- `Create(path_ptr, 0, 0) -> fd | ERR_*` (15): create or truncate
  a writable `/tmp/*` file, returning a writable fd (offset 0).
  Outside `/tmp/` (including every base file) is
  `ERR_PERMISSION`; no free overlay slot/fd is `ERR_BUSY`.
- `Write(fd, buf, len)` (8) on a `Create` fd stores the bytes at
  the descriptor offset (advancing it, zero-filling gaps); past
  the 8192-byte cap the write is refused whole with
  `ERR_NO_MEMORY`. Writing a read-only `Open` descriptor is
  `ERR_PERMISSION`.
- `Unlink(path_ptr, 0, 0) -> ERR_OK | ERR_*` (16): remove a
  writable `/tmp/*` file; outside `/tmp/` is `ERR_PERMISSION`,
  unknown `ERR_NOT_FOUND`. Still-open descriptors fail closed on
  further I/O (slot-generation check), even after slot reuse.
- `Truncate(fd, len, 0) -> ERR_OK | ERR_*` (17): resize a
  `Create` fd's file (zero-fill on growth); read-only descriptor
  `ERR_PERMISSION`, over-cap `ERR_NO_MEMORY` (unchanged).
- `Seek(fd, delta, whence) -> new_offset | ERR_*` (18): reposition
  an open descriptor; `delta` is signed, `whence` is SEEK_SET=0 /
  SEEK_CUR=1 / SEEK_END=2 (END measures from the file's current
  size). Past-EOF is allowed up to 65536 (later `Read` is EOF, a
  writable `Write` zero-fills the gap within its cap); a target
  before 0 / past the bound, unknown whence, or bogus fd is
  `ERR_INVALID_ARGUMENT` with the offset unmoved; a stale
  (unlinked) descriptor is `ERR_NOT_FOUND`.
- `Mkdir(path_ptr, 0, 0) -> ERR_OK | ERR_*` (19): create a real
  directory object under `/tmp/` (max 4); the parent must already
  be a directory (`/tmp`, a `Mkdir` directory, or a prefix implied
  by an overlay file). Existing file/directory or no free slot is
  `ERR_BUSY`, outside `/tmp/` `ERR_PERMISSION`, unknown parent
  `ERR_NOT_FOUND`, file parent `ERR_INVALID_ARGUMENT`.
- `Rmdir(path_ptr, 0, 0) -> ERR_OK | ERR_*` (20): remove a
  `Mkdir`-created directory under `/tmp/`, only while empty.
  Non-empty (incl. prefix-implied directories) is `ERR_BUSY`, a
  regular file `ERR_INVALID_ARGUMENT`, unknown `ERR_NOT_FOUND`,
  outside `/tmp/` (incl. `/tmp` itself and base directories)
  `ERR_PERMISSION`.
- `Rename(src_ptr, dst_ptr, 0) -> ERR_OK | ERR_*` (21): move a
  writable overlay entry within `/tmp/`, never overwriting. A
  file moves alone, keeping its slot/generation so open
  descriptors follow it; a `Mkdir` or prefix-implied directory
  moves with its whole subtree (every descendant path rewritten,
  cross-directory included) when the destination parent is an
  existing directory. Existing destination (incl. `dst == src`)
  is `ERR_BUSY`, missing source/destination parent
  `ERR_NOT_FOUND`, file destination parent or a directory into
  its own subtree `ERR_INVALID_ARGUMENT`, either path outside
  `/tmp/` (incl. `/tmp` itself and base entries)
  `ERR_PERMISSION`, malformed/traversal or a descendant rewrite
  past 63 bytes `ERR_INVALID_ARGUMENT`. Nothing changes on any
  refusal. Like `Create`/`Unlink`/`Truncate`/`Mkdir`/`Rmdir` and
  file-fd `Write`, it requires the per-process filesystem-write
  capability (`ERR_PERMISSION` before any handler runs without
  it; bootstrap cell and shell hold all capabilities, spawned
  children inherit theirs minus spawn).
- `SpawnPath(path_ptr, argv_ptr, argc) -> pid | ERR_*` (12):
  `Spawn` by ramfs path instead of image id. The path string is
  copied/validated like `Open`'s; unknown path is
  `ERR_NOT_FOUND`, traversal/malformed path or a file that is not
  a valid ELF64 program (checked with the real loader parser,
  before any slot/pid is allocated) is `ERR_INVALID_ARGUMENT`.
  Argv validation/copy, the slot allocator, monotonic pids, and
  `Wait` are exactly `Spawn`'s. Only slot 0 may spawn, and only
  during the spawn-parent phase (`ERR_NOT_IMPLEMENTED` before).

## What runs at boot

After spawn-parent has spawned/waited spawn-child twice by image
id (pids 257, 258), it proves the `SpawnPath` refusals (unknown
path, traversal, non-ELF `/etc/motd`, kernel path pointer), then
spawns `/bin/file-reader` by path with argv
`{"file-reader", "/etc/motd"}` (pid 259) and `Wait`s it.
file-reader verifies its argv, proves `Open` traversal/unknown/
kernel-pointer refusals and bogus-fd `Read`/`Close` refusals,
opens `/etc/motd` (fd 3) and `/etc/awe-release` (fd 4) at once,
proves `Read` refuses kernel/read-only/oversized destinations
without advancing the offset, reads `/etc/awe-release` fully
(exact bytes, EOF, close), reads `/etc/motd` in 16+28-byte chunks
(exact bytes, EOF, close), writes both files' contents to the
console, and proves `Read`/`Close` after `Close` are refused —
exiting 0 only if every check passed. The kernel logs every
open/read/close with slot/fd/bytes/offset, the child's read
accounting (5 reads incl. 2 EOF, 76 bytes), and the final PASS
only after all three children were spawned and waited. The boot
smoke (`scripts/qemu-boot-smoke.sh`) requires these markers on
every kernel path.

## Shell `run`

After the boot cell sequence passes (child slot empty again), the
serial shell accepts `run <path> [args]` (at most 3 args, spawn
ABI bounds; `argv[0]` is the path basename). The shell dispatcher
only validates and requests; the console thread spawns the ELF
program into the child slot under a shell parent identity (fresh
monotonic pid), waits bounded by `WAIT_TICKS`, and prints the real
exit status (`run: /bin/fs-tool pid=260 exited status=0`) or the
honest refusal (boot sequence not complete, not an ELF program,
slot busy). Before the sequence completes, `run` refuses instead
of disturbing boot pid/slot accounting. `ls` lists base + writable
files (writable ones marked), `cat` prints text files from either
store, `stat <path>` prints the same metadata as the syscall,
`mkdir <path>` / `rmdir <path>` create/remove `Mkdir` directories
under `/tmp`, and `mv <src> <dst>` renames a file/directory within
`/tmp` (never overwriting) -- for all three the dispatcher only
requests; the console thread checks the shell's filesystem-write
capability, performs the operation on the live overlay, and
prints the real outcome (`mkdir: created ...`, `rmdir: removed
...`, `mv: moved <src> -> <dst>`) or the honest refusal.

`run /bin/fs-tool` is the writable-ramfs proof: from CPL3 it
creates/writes/reads/seeks `/tmp/note.txt`, stats it plus `/etc/motd`
and `/bin`, readdirs `/tmp` and `/`, creates/truncates/unlinks
`/tmp/scratch.txt`, `Mkdir`s `/tmp/work` (real directory object,
max 4 under `/tmp`, parent must already be a directory) with a
file inside it, `Rmdir`s it once emptied (non-empty/file/
protected/missing refusals, slot reuse proven), `Rename`s a file
cross-directory and back and the `/tmp/work` directory subtree
(with child) and back (base/traversal/missing/existing-
destination/missing-parent/into-itself/kernel-pointer/reserved
refusals), and verifies the refusal table (read-only
base, traversal, kernel pointers, read-only descriptors/output
buffers, over-cap truncate, stat/unlink after unlink) -- exiting
0 only if all of it held, leaving `/tmp/note.txt` for the shell
to `ls`/`cat`/`stat` and an empty `/tmp/work` for shell `rmdir`. The QEMU smoke's interactive console check
requires these markers.

## Honest limits

Embedded base + RAM overlay only: no disk/block device, no
persistence across reboot, writable files only under `/tmp`
(8 files x 8192 bytes, plus 4 `Mkdir` directories; base
directories are path prefixes), no
permissions/ownership, 4 fds per process, 256-byte read/write caps.
Filesystem-mutating syscalls (`Create`/`Unlink`/`Truncate`/
`Mkdir`/`Rmdir`/`Rename`, file-fd `Write`) require the calling
process's filesystem-write capability; read-only syscalls and
console `Write` are ungated. `SpawnPath` keeps the
spawn phase/slot restrictions, and shell `run` is one program at
a time in the single child slot. Two process slots total, as
before.
