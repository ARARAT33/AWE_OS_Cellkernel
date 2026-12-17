#![no_std]

//! Public CELL syscall numbers and error codes.
//!
//! Implemented on the live CPL3 entry path (`syscall::cell_dispatch`)
//! for the cell processes: `Yield`, `Exit`, `Spawn`, `Read`,
//! `Write`, `Wait`, `Open`, `Close`, `SpawnPath`, `Stat`,
//! `ReadDir`, `Create`, `Unlink`, `Truncate`, `Seek`, `Mkdir`,
//! `Rmdir`, and `Rename`.
//! Every other known number still fails closed with
//! `ERR_NOT_IMPLEMENTED` until its process/capability/user-memory
//! contract exists.
//!
//! Argument registers: number in RAX, args in RDI, RSI, RDX. Return
//! value in RAX: a non-negative result, or one of the `ERR_*` codes.
//!
//! Capability gating: sensitive syscalls require a per-process
//! capability (see `syscall::ProcessCaps`), checked fail-closed
//! before argument validation or any handler runs — without it the
//! result is `ERR_PERMISSION` and nothing happens. `Spawn`,
//! `SpawnPath`, and `Wait` require the spawn capability; `Create`,
//! `Unlink`, `Truncate`, `Mkdir`, `Rmdir`, `Rename`, and `Write`
//! to a file
//! fd require the filesystem-write capability (`Write` to the
//! console fd 1 is ungated, as are the read-only syscalls,
//! `Yield`, and `Exit`). The bootstrap cell and the serial shell
//! hold all capabilities; a spawned child inherits its parent's
//! set minus spawn, so it can never spawn a grandchild or gain a
//! capability its parent lacked. There is no syscall to request,
//! grant, or drop capabilities.
//!
//! - `Yield() -> ERR_OK`: voluntarily give up the CPU for at least one
//!   scheduler quantum (the caller stays runnable; there is no blocked
//!   state yet), so the other process / kernel threads are dispatched.
//!   Reserved arguments must be zero.
//! - `Exit(status) -> !`: leaves Ring 3 through the kernel exit
//!   continuation, which restores the bootstrap CR3, tears the
//!   caller's process address space down, and reaps its thread.
//! - `Spawn(image_id, argv_ptr, argc) -> pid | ERR_*`: create a second
//!   user process from a kernel-registered embedded ELF image
//!   ([`SPAWN_IMAGE_CHILD`]) under its own per-process CR3 and
//!   scheduler thread. `argv_ptr` points to `argc` pointers to
//!   NUL-terminated strings in the caller's user window; the kernel
//!   validates and copies them (bounded: see `syscall::MAX_ARGC` /
//!   `MAX_ARG_LEN`) and builds the child's initial stack as
//!   `[argc][argv[0]..argv[argc-1]][NULL][strings...]`, so the child
//!   reads argc/argv from `[rsp]` like a SysV process entry. Unknown
//!   image is `ERR_NOT_FOUND`, a bad argv array/string is
//!   `ERR_INVALID_ARGUMENT`/`ERR_PERMISSION`, and spawning while the
//!   child slot is taken by a running or unwaited (zombie) child is
//!   `ERR_BUSY` (before spawn is enabled, `ERR_NOT_IMPLEMENTED`).
//!   PIDs live above the `ERR_*` range ([`PARENT_PID`] /
//!   [`FIRST_CHILD_PID`]) so a pid can never be mistaken for an
//!   error code, are monotonic, and are never reused even though
//!   the process slot is (see `crate::process_slots`). `SpawnPath`
//!   is the by-path form over the ramfs (below); `Spawn` by id is
//!   kept for the registered child image.
//! - `Wait(pid, status_ptr, reserved=0) -> pid | ERR_*`: block until
//!   the caller's spawned child `pid` exits, write its exit status
//!   as a `u64` to `status_ptr` (validated mapped user memory in
//!   the caller, never a kernel pointer), free the child's process
//!   slot for reuse by a later `Spawn`, and return `pid`. An
//!   unknown, already-waited, or other-parent pid is
//!   `ERR_NOT_FOUND`; a bad `status_ptr` is
//!   `ERR_INVALID_ARGUMENT`/`ERR_PERMISSION`; a non-zero reserved
//!   argument is `ERR_INVALID_ARGUMENT`. The block is bounded
//!   (`syscall::WAIT_TICKS`): a child still running at the bound
//!   returns `ERR_BUSY` and may be waited on again. A fault-reaped
//!   child that never called `Exit` reports status 1, never a
//!   fake clean 0.
//! - `Write(fd, buf, len) -> bytes_written | ERR_*`: fd 1 is the
//!   serial console; an fd from `Create` writes the writable ramfs
//!   file at that descriptor's offset (advancing it, zero-filling
//!   any gap, refused whole with `ERR_NO_MEMORY` past the per-file
//!   cap — see `ramfs::MAX_WRITABLE_FILE_BYTES`). Writing a
//!   read-only descriptor (from `Open`) is `ERR_PERMISSION`, a
//!   bogus fd `ERR_INVALID_ARGUMENT`. `buf..buf+len` must lie
//!   entirely inside the caller's user window and `len` is capped
//!   (see `syscall::MAX_WRITE_BYTES`). The kernel copies the bytes
//!   out of user memory before printing/storing; a
//!   kernel/out-of-window buffer is refused with `ERR_PERMISSION`
//!   and never dereferenced.
//! - `Open(path_ptr, 0, 0) -> fd | ERR_*`: open a file from the
//!   ramfs (`crate::ramfs`: embedded read-only base plus writable
//!   `/tmp` overlay) by absolute path, read-only.
//!   `path_ptr` points to a NUL-terminated path in the caller's
//!   user window; the kernel validates/copies it (bounded:
//!   `ramfs::MAX_PATH_LEN`, page-table-walked like `Spawn` argv).
//!   A malformed/traversal path is `ERR_INVALID_ARGUMENT`, an
//!   unknown path `ERR_NOT_FOUND`, a full per-process fd table
//!   `ERR_BUSY`. Returned fds start at `syscall::FIRST_FD` (3) and
//!   are per-process, each with its own file offset.
//! - `Read(fd, buf, len) -> bytes_read | ERR_*`: copy up to `len`
//!   bytes (capped: `syscall::MAX_READ_BYTES`) from the open file's
//!   current offset into `buf`, advancing the offset. `buf..buf+len`
//!   must lie inside the caller's window and be mapped *writable*
//!   user memory (page-table-walked; a kernel, hole, or read-only
//!   buffer is `ERR_PERMISSION` and never written, and the offset
//!   does not advance on any refusal). At end-of-file it returns 0
//!   (EOF), repeatedly; a short count means the file ended. An
//!   unopened/closed/out-of-range fd is `ERR_INVALID_ARGUMENT`.
//!   Note the inherited ABI convention: small `ERR_*` codes share
//!   the return register with byte counts, so a caller tells an
//!   error from a short read by context (EOF 0 is unambiguous).
//! - `Close(fd, 0, 0) -> ERR_OK | ERR_*`: release an open fd; a
//!   bogus or already-closed fd is `ERR_INVALID_ARGUMENT`.
//! - `SpawnPath(path_ptr, argv_ptr, argc) -> pid | ERR_*`: like
//!   `Spawn`, but the program is resolved by absolute ramfs path
//!   (e.g. `/bin/file-reader`) instead of image id. Unknown path is
//!   `ERR_NOT_FOUND`, a malformed/traversal path or a file that is
//!   not a valid ELF64 program is `ERR_INVALID_ARGUMENT`; argv,
//!   slot, pid, and `Wait` semantics are exactly `Spawn`'s.
//! - `Stat(path_ptr, out_ptr, 0) -> ERR_OK | ERR_*`: metadata for a
//!   ramfs path — a regular file, a prefix-derived directory
//!   (`/bin`, `/etc`, `/docs`), `/tmp`, or `/`. Writes the
//!   [`STAT_BYTES`]-byte struct `[size: u64][kind: u64]
//!   [writable: u64][children: u64]` (kind 0 = file, 1 = directory;
//!   see `ramfs::FileKind`) to `out_ptr`, which must be 8-aligned
//!   mapped *writable* user memory (kernel/hole/read-only is
//!   `ERR_PERMISSION`, never written). Unknown path is
//!   `ERR_NOT_FOUND`, malformed/traversal `ERR_INVALID_ARGUMENT`.
//! - `ReadDir(dir_ptr, index, out_ptr) -> ERR_OK | ERR_*`: the
//!   `index`-th immediate child of directory `dir_ptr` (`/`,
//!   `/bin`, `/tmp`, ...), written as the [`DIRENT_BYTES`]-byte
//!   struct `[name: u8[64] NUL-padded][size: u64][kind: u64]
//!   [writable: u64][name_len: u64]` to the same validated writable
//!   `out_ptr` as `Stat`. Past-the-end index is `ERR_NOT_FOUND`
//!   (the EOF signal), a regular file as the directory is
//!   `ERR_INVALID_ARGUMENT`, an unknown directory `ERR_NOT_FOUND`.
//! - `Create(path_ptr, 0, 0) -> fd | ERR_*`: create or truncate a
//!   writable ramfs file under `/tmp/` and return a writable fd
//!   (offset 0, same fd table as `Open`). A path outside `/tmp/`
//!   — including every embedded base file — is `ERR_PERMISSION`:
//!   no syscall can replace a `/bin/*` program. No free overlay
//!   slot or fd is `ERR_BUSY`.
//! - `Unlink(path_ptr, 0, 0) -> ERR_OK | ERR_*`: remove a writable
//!   `/tmp/*` file. Outside `/tmp/` is `ERR_PERMISSION`, unknown
//!   is `ERR_NOT_FOUND`. Descriptors still open on the removed
//!   file fail closed on further `Read`/`Write` (generation
//!   check), even if the slot is reused by a later `Create`.
//! - `Truncate(fd, len, 0) -> ERR_OK | ERR_*`: resize the writable
//!   file behind a `Create` fd to `len` bytes (zero-filling on
//!   growth). A read-only descriptor is `ERR_PERMISSION`, `len`
//!   past the per-file cap is `ERR_NO_MEMORY` (file unchanged), a
//!   bogus fd `ERR_INVALID_ARGUMENT`.
//! - `Seek(fd, delta, whence) -> new_offset | ERR_*`: reposition an
//!   open descriptor (read-only or writable). `delta` is a signed
//!   64-bit value passed in the argument register; `whence` is
//!   [`SEEK_SET`] (from start), [`SEEK_CUR`] (from the descriptor's
//!   current offset), or [`SEEK_END`] (from the file's current
//!   size). Seeking past end-of-file is allowed up to
//!   `ramfs::MAX_FILE_BYTES` (a later `Read` returns EOF; a later
//!   writable `Write` zero-fills the gap, still bounded by the
//!   writable cap). A result before 0, past that bound, an unknown
//!   `whence`, or a bogus fd is `ERR_INVALID_ARGUMENT` and the
//!   offset does not move; a stale (unlinked) descriptor is
//!   `ERR_NOT_FOUND`. Like `Read`, small `ERR_*` codes share the
//!   return register with the offset, so a caller tells an error
//!   from a small offset by context (it knows the offset it asked
//!   for).

#[repr(u64)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Syscall {
    Yield = 0,
    Exit = 1,
    Spawn = 2,
    IpcSend = 3,
    IpcRecv = 4,
    Map = 5,
    Unmap = 6,
    Read = 7,
    Write = 8,
    Wait = 9,
    Open = 10,
    Close = 11,
    SpawnPath = 12,
    Stat = 13,
    ReadDir = 14,
    Create = 15,
    Unlink = 16,
    Truncate = 17,
    Seek = 18,
    Mkdir = 19,
    Rmdir = 20,
    Rename = 21,
}

// - `Mkdir(path_ptr, 0, 0) -> ERR_OK | ERR_*`: create a real
//   directory object under `/tmp/` (bounded:
//   `ramfs::MAX_WRITABLE_DIRS`). The parent must already be a directory (`/tmp`, a
//   `Mkdir` directory, or a prefix implied by an overlay file):
//   unknown parent `ERR_NOT_FOUND`, file parent
//   `ERR_INVALID_ARGUMENT`. An existing file/directory at the path
//   or no free slot is `ERR_BUSY`; outside `/tmp/` (including base
//   directories) is `ERR_PERMISSION`; malformed/traversal is
//   `ERR_INVALID_ARGUMENT`. The new directory is immediately
//   visible to `Stat` (kind directory, writable) and `ReadDir`
//   even while empty, and files may be `Create`d inside it;
//   `Create` over the directory itself is `ERR_BUSY`.
// - `Rmdir(path_ptr, 0, 0) -> ERR_OK | ERR_*`: remove a
//   `Mkdir`-created directory under `/tmp/`, freeing its slot,
//   but only while it is empty. A directory with files or
//   subdirectories below it (including a merely prefix-implied
//   directory) is `ERR_BUSY`, a regular file at the path
//   `ERR_INVALID_ARGUMENT`, an unknown path `ERR_NOT_FOUND`,
//   anything outside `/tmp/` -- `/tmp` itself and built-in/base
//   directories included -- `ERR_PERMISSION`, and a
//   malformed/traversal path `ERR_INVALID_ARGUMENT`. Nothing
//   changes on any refusal; afterwards `Stat`/`ReadDir` no
//   longer see the directory and the path may be `Mkdir`ed or
//   `Create`d again.
// - `Rename(src_ptr, dst_ptr, 0) -> ERR_OK | ERR_*`: move a
//   writable overlay entry within `/tmp/`. A regular file moves
//   alone, keeping its slot/generation so descriptors already
//   open on it follow it to the new name. A `Mkdir` directory (or
//   a merely prefix-implied directory) moves with its whole
//   subtree: every descendant file/subdirectory path is rewritten
//   under the destination, including across directories, as long
//   as the destination's parent is an existing directory (`/tmp`,
//   a `Mkdir` directory, or a prefix implied by an overlay
//   entry). Nothing is ever overwritten: an existing destination
//   (file, directory, or implied directory; `dst == src`
//   included) is `ERR_BUSY`, a missing source or destination
//   parent `ERR_NOT_FOUND`, a file as destination parent or a
//   directory renamed into its own subtree
//   `ERR_INVALID_ARGUMENT`, either path outside `/tmp/` -- `/tmp`
//   itself and every base file/directory included --
//   `ERR_PERMISSION`, and a malformed/traversal path (or a
//   descendant rewrite past `ramfs::MAX_PATH_LEN`)
//   `ERR_INVALID_ARGUMENT`. Nothing changes on any refusal.

/// `Seek` whence: `delta` is absolute from the start of the file.
pub const SEEK_SET: u64 = 0;
/// `Seek` whence: `delta` is relative to the descriptor's offset.
pub const SEEK_CUR: u64 = 1;
/// `Seek` whence: `delta` is relative to the file's current size.
pub const SEEK_END: u64 = 2;

/// Size of the `Stat` output struct: four `u64` words
/// (size, kind, writable, children).
pub const STAT_BYTES: u64 = 32;
/// Size of the `ReadDir` output struct: 64-byte NUL-padded name
/// plus four `u64` words (size, kind, writable, name_len).
pub const DIRENT_BYTES: u64 = 96;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SyscallResult {
    pub value: u64,
    pub error: u64,
}

pub const ERR_OK: u64 = 0;
pub const ERR_INVALID_ARGUMENT: u64 = 1;
pub const ERR_PERMISSION: u64 = 2;
pub const ERR_NOT_FOUND: u64 = 3;
pub const ERR_BUSY: u64 = 4;
pub const ERR_NO_MEMORY: u64 = 5;
/// The syscall number is recognized, but its runtime contract is not ready.
pub const ERR_NOT_IMPLEMENTED: u64 = 6;

/// The one spawnable-by-id embedded image: the spawn-child ELF64
/// program (`kernel/user/spawn-child/`, also `/bin/spawn-child` in
/// the ramfs). `SpawnPath` spawns any ELF program in the ramfs by
/// path; this id form is kept for the registered child image.
pub const SPAWN_IMAGE_CHILD: u64 = 1;

/// PID of the bootstrap cell / spawn parent (process slot 0). PIDs
/// start at 256 so they never alias the small `ERR_*` codes returned
/// in the same register.
pub const PARENT_PID: u64 = 256;
/// PID of the first process created by `Spawn` (process slot 1),
/// returned to the parent on success. Later incarnations in the
/// reused slot get `FIRST_CHILD_PID + 1`, `+ 2`, ... — slot reuse
/// never reuses a pid.
pub const FIRST_CHILD_PID: u64 = 257;
/// Backwards-compatible alias for [`FIRST_CHILD_PID`].
pub const CHILD_PID: u64 = FIRST_CHILD_PID;
