#![no_std]

//! Ring 3 syscall entry groundwork (x86_64 SYSCALL/SYSRET).
//!
//! The GDT layout in `arch::x86_64::gdt` is arranged for the architectural
//! selector arithmetic: SYSCALL loads CS=STAR[47:32], SS=that+8; SYSRET
//! loads SS=STAR[63:48]+8, CS=that+16 (RPL forced to 3). Configuration is
//! validated fail-closed by [`validate_syscall_msr_config`] before any MSR
//! is written, so a bad handler address or selector layout can never arm
//! a syscall entry that jumps into nowhere or returns at the wrong
//! privilege. The Ring 3 cells (`crate::ring3_cell`) run on this entry
//! under their own per-process CR3s (slot 0 bootstrap/parent, slot 1
//! the `Spawn`-created child) with a 64-page user window (bootstrap
//! payloads and ELF64-loaded programs). The public ABI syscalls
//! `Yield`, `Exit`, `Spawn`, `Read`, `Write`, `Wait`, `Open`,
//! `Close`, `SpawnPath`, `Stat`, `ReadDir`, `Create`, `Unlink`,
//! `Truncate`, `Seek`, `Mkdir`, `Rmdir`, and `Rename` are dispatched
//! here with
//! validated user buffers
//! (the ramfs ones against `crate::ramfs`, embedded read-only base
//! plus writable `/tmp` overlay);
//! every other known ABI number still fails
//! closed with `ERR_NOT_IMPLEMENTED`. Sensitive syscalls (spawn,
//! filesystem mutation) are gated by the calling process's
//! [`ProcessCaps`], installed per slot by its launcher and checked
//! fail-closed before any handler runs. All per-process dispatch state
//! (exit continuation, write/exit/fault stats, syscall kernel stack)
//! is indexed by process slot: the entry stub selects the slot by the
//! loaded CR3, so a parent parked inside `Yield` on its syscall stack
//! cannot be overwritten by the child's syscalls.

pub mod abi;
pub mod dispatch;

pub use abi::{
    CHILD_PID, DIRENT_BYTES, ERR_BUSY, ERR_INVALID_ARGUMENT, ERR_NO_MEMORY, ERR_NOT_FOUND,
    ERR_NOT_IMPLEMENTED, ERR_OK, ERR_PERMISSION, FIRST_CHILD_PID, PARENT_PID, SEEK_CUR, SEEK_END,
    SEEK_SET, SPAWN_IMAGE_CHILD, STAT_BYTES, Syscall, SyscallResult,
};
pub use dispatch::SyscallContext;

use crate::memory::address::is_canonical_x86_64_48;

pub const IA32_EFER_MSR: u32 = 0xC000_0080;
pub const IA32_STAR_MSR: u32 = 0xC000_0081;
pub const IA32_LSTAR_MSR: u32 = 0xC000_0082;
pub const IA32_FMASK_MSR: u32 = 0xC000_0084;

/// RFLAGS bits cleared on SYSCALL entry: TF (single-step), IF (interrupts
/// stay masked while the single-CPU entry uses its kernel stack), DF
/// (kernel code assumes the SysV direction-flag-clear convention; a user
/// `std` must not leak in), and AC (alignment check).
pub const SYSCALL_FMASK: u64 = 0x100 | 0x200 | 0x400 | 0x4_0000;

/// Reserved only for the early Ring 3-to-kernel round-trip smoke check.
/// It is not part of the public userspace syscall ABI. Argument (RDI)
/// must be the caller's CS selector, so the kernel log proves CPL3.
pub const BOOTSTRAP_HELLO_SYSCALL: u64 = 0xA0E0;
/// Bootstrap cell exit: argument must be [`RING3_STACK_PROOF`], a magic
/// the payload round-trips through its user stack page before exiting.
pub const BOOTSTRAP_EXIT_SYSCALL: u64 = 0xA0E1;
/// Bootstrap cell self-check failure report; argument is a reason code.
pub const BOOTSTRAP_FAIL_SYSCALL: u64 = 0xA0E2;
pub const RING3_STACK_PROOF: u64 = 0xCE11_57AC_600D_0001;
/// Internal dispatch-to-stub signal: do not SYSRET; jump to the
/// installed kernel exit continuation instead. Never a user-visible
/// return value. Must match the literal in `entry.S` (host-tested).
pub const RING3_EXIT_SENTINEL: u64 = 0xA0E1_0000_0000_00E1;

/// Why a SYSCALL/SYSRET configuration was refused. Nothing is programmed
/// into the MSRs when validation fails.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SyscallConfigError {
    /// LSTAR handler is null or non-canonical; SYSCALL would jump there.
    InvalidHandlerAddress,
    /// Kernel CS must be a ring-0 GDT selector (index >= 1, TI=0, RPL=0);
    /// SYSCALL derives kernel SS as CS+8.
    InvalidKernelSelector,
    /// User CS/SS must be ring-3 GDT selectors with SS exactly one
    /// descriptor below CS, matching SYSRET's base+8/base+16 derivation.
    InvalidUserSelectors,
    /// Kernel stack top for the entry stub is null, misaligned, or
    /// non-canonical; SYSCALL does not switch stacks, so the stub loads
    /// this value straight into RSP.
    InvalidKernelStackTop,
}

/// Validated MSR values for SYSCALL/SYSRET entry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SyscallMsrConfig {
    pub star: u64,
    pub lstar: u64,
    pub fmask: u64,
}

const fn is_gdt_selector(selector: u16, rpl: u16) -> bool {
    // Index >= 1 (not the null descriptor), TI=0 (GDT, not LDT), exact RPL.
    selector & 0xfff8 != 0 && selector & 0x0004 == 0 && selector & 0x0003 == rpl
}

/// Validate a SYSCALL/SYSRET configuration and derive the STAR value.
///
/// `user_ss` must sit exactly one GDT descriptor below `user_cs`: SYSRET
/// computes SS=base+8 and CS=base+16 from the single STAR base field, so
/// any other pairing would return to user mode with a stack segment the
/// caller did not intend.
pub const fn validate_syscall_msr_config(
    handler_address: u64,
    kernel_cs: u16,
    user_cs: u16,
    user_ss: u16,
) -> Result<SyscallMsrConfig, SyscallConfigError> {
    if handler_address == 0 || !is_canonical_x86_64_48(handler_address) {
        return Err(SyscallConfigError::InvalidHandlerAddress);
    }
    if !is_gdt_selector(kernel_cs, 0) {
        return Err(SyscallConfigError::InvalidKernelSelector);
    }
    if !is_gdt_selector(user_cs, 3) || !is_gdt_selector(user_ss, 3) {
        return Err(SyscallConfigError::InvalidUserSelectors);
    }
    // Descriptor indices (selector >> 3): SS index + 1 == CS index, and CS
    // index >= 2 so the SYSRET base (CS-16) is not the null descriptor.
    if (user_cs >> 3) < 2 || (user_ss >> 3) + 1 != (user_cs >> 3) {
        return Err(SyscallConfigError::InvalidUserSelectors);
    }
    let sysret_base = user_cs - 16;
    Ok(SyscallMsrConfig {
        star: ((sysret_base as u64) << 48) | ((kernel_cs as u64) << 32),
        lstar: handler_address,
        fmask: SYSCALL_FMASK,
    })
}

/// Validate the kernel stack top the syscall entry stub switches to.
pub const fn validate_kernel_stack_top(stack_top: u64) -> Result<u64, SyscallConfigError> {
    if stack_top == 0 || stack_top & 0xF != 0 || !is_canonical_x86_64_48(stack_top) {
        return Err(SyscallConfigError::InvalidKernelStackTop);
    }
    Ok(stack_top)
}

/// User window of the cell process: the full 64-page window loaded
/// programs (ELF64) and the bootstrap cells live in. Must match
/// `memory::x86_64::USER_WINDOW_BASE..USER_WINDOW_END` (host-tested);
/// spelled out so this pure decision stays arch-independent. Window
/// membership is necessary but not sufficient for `Write`: the
/// bare-metal dispatch additionally walks the process page tables
/// (`memory::x86_64::process_user_range_mapped`) so a buffer in an
/// unmapped hole of the window is refused, never dereferenced.
pub const CELL_USER_WINDOW_BASE: u64 = 0x4000_0000;
pub const CELL_USER_WINDOW_END: u64 = 0x4004_0000;
/// The serial console fd for `Write`.
pub const STDOUT_FD: u64 = 1;
/// Hard cap on one `Write` call; bounds the kernel copy buffer.
pub const MAX_WRITE_BYTES: u64 = 256;
/// First fd `Open` can return (0/1/2 stay reserved; only `Write`
/// to fd 1 exists among them today).
pub const FIRST_FD: u64 = 3;
/// Per-process open-file table size: `Open` past this many
/// simultaneously open ramfs files is `ERR_BUSY`.
pub const MAX_OPEN_FILES: usize = 4;
/// Hard cap on one `Read` call; bounds the kernel copy buffer.
pub const MAX_READ_BYTES: u64 = 256;
/// Hard cap on `Spawn` argument count (including argv[0]).
pub const MAX_ARGC: u64 = 4;
/// Hard cap on one `Spawn` argument's byte length, excluding the NUL.
pub const MAX_ARG_LEN: usize = 31;
/// Ticks a `Yield` waits before returning: just over the scheduler's
/// 50-tick quantum, so at least one full round-robin dispatch of the
/// other runnable threads happens while the caller waits.
pub const YIELD_TICKS: u64 = 60;
/// Largest `ReadDir` index accepted by shape validation; a larger
/// index is `ERR_INVALID_ARGUMENT`, an in-range past-the-end index
/// is `ERR_NOT_FOUND` (the EOF signal).
pub const MAX_READDIR_INDEX: u64 = 64;
/// Bound on one blocking `Wait` call, in PIT ticks (8s at 1000 Hz).
/// A spawned child needs only a few yield quanta to finish, so the
/// bound is far beyond a healthy wait; a child still running at the
/// bound makes `Wait` return `ERR_BUSY` (the caller may retry)
/// instead of parking the parent forever on a wedged child.
pub const WAIT_TICKS: u64 = 8000;

/// Per-process syscall capability set: the authority a cell process
/// holds, checked fail-closed in [`cell_dispatch_authorized`] before
/// any sensitive syscall handler runs. This is deliberately a small
/// closed set (not the general `security::capability` table): each
/// bit gates one syscall family, unknown bits are never granted by
/// the constructors below, and derivation can only ever remove bits.
///
/// * [`Self::SPAWN`] gates `Spawn`, `SpawnPath`, and `Wait` (only a
///   spawner may wait on its child).
/// * [`Self::FS_WRITE`] gates filesystem mutation: `Create`,
///   `Unlink`, `Truncate`, `Mkdir`, `Rmdir`, `Rename`, and `Write`
///   to a file
///   fd. `Write` to the console fd (1) is not gated: every process
///   may print. Read-only syscalls (`Open`, `Read`, `Close`,
///   `Stat`, `ReadDir`, `Seek`), `Yield`, and `Exit` are ungated.
///
/// The serial shell holds [`Self::SHELL`] (all capabilities); a
/// bootstrap launch (slot 0) and every spawned child additionally
/// intersect with the per-program declaration in the ramfs
/// capability manifest (`crate::cap_policy`, `/etc/cap-policy`):
/// unknown program or malformed manifest means [`Self::EMPTY`].
/// A spawned child receives [`Self::child_caps`] of its parent
/// intersected with its declared set: the parent's set minus
/// `SPAWN`, so a child can do the filesystem work it was spawned
/// for but can never spawn (or wait on) a grandchild — no
/// escalation path exists, because the only derivation operations
/// ([`Self::child_caps`], [`Self::derive`]) intersect/remove bits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ProcessCaps(u64);

impl ProcessCaps {
    /// No capabilities: every gated syscall is `ERR_PERMISSION`.
    /// This is the fail-closed default for a fresh/reset slot.
    pub const EMPTY: Self = Self(0);
    /// May `Spawn`/`SpawnPath` a child and `Wait` on it.
    pub const SPAWN: Self = Self(1 << 0);
    /// May mutate the writable ramfs (`Create`/`Unlink`/
    /// `Truncate`/`Mkdir`/`Rmdir`/`Rename`/file-fd `Write`).
    pub const FS_WRITE: Self = Self(1 << 1);
    /// Every capability that exists today.
    pub const ALL: Self = Self(Self::SPAWN.0 | Self::FS_WRITE.0);
    /// Capabilities of the bootstrap cell (process slot 0).
    pub const BOOTSTRAP: Self = Self::ALL;
    /// Capabilities of the serial shell (a kernel console thread,
    /// not a cell process; its `run` children inherit
    /// [`Self::child_caps`] of this, and its `mkdir`/`rmdir`/`mv`
    /// requests are checked against `FS_WRITE`).
    pub const SHELL: Self = Self::ALL;

    pub const fn bits(self) -> u64 {
        self.0
    }

    /// Build a set from raw bits, masking off anything that is not
    /// a known capability (unknown bits are never granted).
    pub(crate) const fn from_bits(bits: u64) -> Self {
        Self(bits & Self::ALL.0)
    }

    pub const fn contains(self, required: Self) -> bool {
        self.0 & required.0 == required.0
    }

    /// Union of two sets (manifest parsing accumulates declared
    /// capabilities this way; granting still goes through
    /// [`Self::derive`]/[`Self::child_caps`] intersection).
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Derive a subset: bits not held by `self` can never appear,
    /// whatever `requested` asks for (no escalation).
    pub const fn derive(self, requested: Self) -> Self {
        Self(self.0 & requested.0)
    }

    /// Capabilities a spawned child inherits from this parent: the
    /// parent's set minus `SPAWN`. A child therefore never holds
    /// more than its parent, and specifically cannot spawn further.
    pub const fn child_caps(self) -> Self {
        Self(self.0 & !Self::SPAWN.0)
    }
}

/// The capability `number`/`args` requires, or `None` if ungated.
/// `Write` is gated only for file fds; the console fd is ungated.
/// Unknown/not-implemented numbers need no capability: they already
/// fail closed in [`cell_dispatch`] itself.
pub const fn required_cap(number: u64, args: [u64; 3]) -> Option<ProcessCaps> {
    if number == Syscall::Spawn as u64
        || number == Syscall::SpawnPath as u64
        || number == Syscall::Wait as u64
    {
        Some(ProcessCaps::SPAWN)
    } else if number == Syscall::Create as u64
        || number == Syscall::Unlink as u64
        || number == Syscall::Truncate as u64
        || number == Syscall::Mkdir as u64
        || number == Syscall::Rmdir as u64
        || number == Syscall::Rename as u64
        || (number == Syscall::Write as u64 && args[0] != STDOUT_FD)
    {
        Some(ProcessCaps::FS_WRITE)
    } else {
        None
    }
}

/// Capability gate: `Ok(())` if `caps` may perform this syscall,
/// else `Err(ERR_PERMISSION)` and the handler must not run (no
/// side effect of any kind has happened yet at this point).
pub const fn authorize_syscall(caps: ProcessCaps, number: u64, args: [u64; 3]) -> Result<(), u64> {
    match required_cap(number, args) {
        Some(required) if !caps.contains(required) => Err(ERR_PERMISSION),
        _ => Ok(()),
    }
}

/// What the cell dispatch decided: return a value to Ring 3 via
/// SYSRET, perform a validated console write, or leave Ring 3 for
/// good through the kernel exit continuation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CellAction {
    Return(u64),
    Write {
        fd: u64,
        buf: u64,
        len: u64,
    },
    Exit {
        success: bool,
        status: u64,
    },
    /// Voluntarily wait out a scheduler quantum (see `YIELD_TICKS`).
    Yield,
    /// Create the child process; the bare-metal handler validates and
    /// copies argv out of the caller's window before building it.
    Spawn {
        image: u64,
        argv: u64,
        argc: u64,
    },
    /// Wait for the caller's spawned child; the bare-metal handler
    /// blocks until it exits, delivers the status, and frees its slot.
    Wait {
        pid: u64,
        status_ptr: u64,
    },
    /// Open a ramfs file by path; the bare-metal handler copies and
    /// validates the path string, then allocates a per-process fd.
    Open {
        path: u64,
    },
    /// Read from an open ramfs fd into a validated user buffer.
    Read {
        fd: u64,
        buf: u64,
        len: u64,
    },
    /// Close an open ramfs fd.
    Close {
        fd: u64,
    },
    /// Create the child process from a ramfs path; the bare-metal
    /// handler resolves the path to an ELF image, validates/copies
    /// argv, and builds it like `Spawn`.
    SpawnPath {
        path: u64,
        argv: u64,
        argc: u64,
    },
    /// Stat a ramfs path into a validated writable user struct.
    Stat {
        path: u64,
        out: u64,
    },
    /// Read one directory entry into a validated writable struct.
    ReadDir {
        dir: u64,
        index: u64,
        out: u64,
    },
    /// Create/truncate a writable `/tmp/*` file; returns a
    /// writable fd from the caller's table.
    Create {
        path: u64,
    },
    /// Remove a writable `/tmp/*` file by path.
    Unlink {
        path: u64,
    },
    /// Resize the writable file behind a `Create` fd.
    Truncate {
        fd: u64,
        len: u64,
    },
    /// Reposition an open fd; `delta` is the signed offset passed
    /// in the argument register, `whence` a `SEEK_*` value. The
    /// handler resolves it against the descriptor's current offset
    /// and the file's real size (`ramfs::seek_offset`).
    Seek {
        fd: u64,
        delta: i64,
        whence: u64,
    },
    /// Create a real directory object under `/tmp/`.
    Mkdir {
        path: u64,
    },
    /// Remove an empty `Mkdir`-created directory under `/tmp/`.
    Rmdir {
        path: u64,
    },
    /// Move a writable overlay entry (file or directory subtree)
    /// within `/tmp/`; both pointers are user path strings.
    Rename {
        src: u64,
        dst: u64,
    },
}

/// Validate a public `Write(fd, buf, len)` request's shape: `fd`
/// is the console (1) or in the openable file range (whether it is
/// actually open and writable is the handler's fd-table lookup).
/// The whole buffer must lie inside the caller's user window: a
/// kernel or out-of-window pointer is refused here and never
/// dereferenced by the kernel copy that follows.
pub const fn validate_write(fd: u64, buf: u64, len: u64) -> Result<(u64, u64, u64), u64> {
    if fd != STDOUT_FD && (fd < FIRST_FD || fd >= FIRST_FD + MAX_OPEN_FILES as u64) {
        return Err(ERR_INVALID_ARGUMENT);
    }
    if len > MAX_WRITE_BYTES {
        return Err(ERR_INVALID_ARGUMENT);
    }
    // Checked end: buf+len must not wrap past the window end.
    let Some(end) = buf.checked_add(len) else {
        return Err(ERR_PERMISSION);
    };
    if buf < CELL_USER_WINDOW_BASE || end > CELL_USER_WINDOW_END {
        return Err(ERR_PERMISSION);
    }
    Ok((fd, buf, len))
}

/// Validate a fixed-size output struct pointer (`Stat`/`ReadDir`):
/// 8-aligned and entirely inside the caller's user window. The
/// handler additionally walks the page tables and requires the
/// pages mapped *writable*, so a kernel/hole/read-only destination
/// is refused and never written.
const fn validate_out_ptr(out: u64, bytes: u64) -> Result<u64, u64> {
    if out & 0x7 != 0 {
        return Err(ERR_INVALID_ARGUMENT);
    }
    let Some(end) = out.checked_add(bytes) else {
        return Err(ERR_PERMISSION);
    };
    if out < CELL_USER_WINDOW_BASE || end > CELL_USER_WINDOW_END {
        return Err(ERR_PERMISSION);
    }
    Ok(out)
}

/// Validate a public `Stat(path_ptr, out_ptr, reserved)` shape.
pub const fn validate_stat(path: u64, out: u64, reserved: u64) -> Result<(u64, u64), u64> {
    if reserved != 0 {
        return Err(ERR_INVALID_ARGUMENT);
    }
    let path = match validate_path_ptr(path) {
        Ok(path) => path,
        Err(error) => return Err(error),
    };
    match validate_out_ptr(out, STAT_BYTES) {
        Ok(out) => Ok((path, out)),
        Err(error) => Err(error),
    }
}

/// Validate a public `ReadDir(dir_ptr, index, out_ptr)` shape.
pub const fn validate_readdir(dir: u64, index: u64, out: u64) -> Result<(u64, u64, u64), u64> {
    if index > MAX_READDIR_INDEX {
        return Err(ERR_INVALID_ARGUMENT);
    }
    let dir = match validate_path_ptr(dir) {
        Ok(dir) => dir,
        Err(error) => return Err(error),
    };
    match validate_out_ptr(out, DIRENT_BYTES) {
        Ok(out) => Ok((dir, index, out)),
        Err(error) => Err(error),
    }
}

/// Validate a public `Truncate(fd, len, reserved)` shape: openable
/// fd, reserved zero, and `len` within the writable per-file cap
/// (past it is `ERR_NO_MEMORY`, file unchanged; whether the fd is
/// open and writable is the handler's lookup).
pub const fn validate_truncate(fd: u64, len: u64, reserved: u64) -> Result<(u64, u64), u64> {
    if reserved != 0 || fd < FIRST_FD || fd >= FIRST_FD + MAX_OPEN_FILES as u64 {
        return Err(ERR_INVALID_ARGUMENT);
    }
    if len > crate::ramfs::MAX_WRITABLE_FILE_BYTES as u64 {
        return Err(ERR_NO_MEMORY);
    }
    Ok((fd, len))
}

/// Validate a public `Seek(fd, delta, whence)` shape: openable fd
/// and a known `SEEK_*` whence. `delta` is signed and unbounded at
/// this layer — whether the resulting offset is in range depends
/// on the descriptor's current offset and the file size, which
/// only the handler knows (`ramfs::seek_offset` refuses out-of-range
/// targets without moving the offset).
pub const fn validate_seek(fd: u64, delta: u64, whence: u64) -> Result<(u64, i64, u64), u64> {
    if fd < FIRST_FD || fd >= FIRST_FD + MAX_OPEN_FILES as u64 {
        return Err(ERR_INVALID_ARGUMENT);
    }
    if whence != SEEK_SET && whence != SEEK_CUR && whence != SEEK_END {
        return Err(ERR_INVALID_ARGUMENT);
    }
    Ok((fd, delta as i64, whence))
}

/// Validate a public `Spawn(image_id, argv_ptr, argc)` request's
/// shape. Only the registered child image exists; the argv pointer
/// array itself must lie entirely inside the caller's user window
/// (the strings it points to are validated one by one by the
/// bare-metal handler, which also walks the caller's page tables so
/// an array/string in an unmapped hole is refused, never read).
pub const fn validate_spawn(image: u64, argv: u64, argc: u64) -> Result<(u64, u64, u64), u64> {
    if image != SPAWN_IMAGE_CHILD {
        return Err(ERR_NOT_FOUND);
    }
    match validate_argv_shape(argv, argc) {
        Ok(()) => Ok((image, argv, argc)),
        Err(error) => Err(error),
    }
}

/// Shared `Spawn`/`SpawnPath` argv-array shape: bounded argc,
/// 8-aligned array entirely inside the caller's user window (the
/// bare-metal handler additionally walks the caller's page tables
/// for the array and every string).
const fn validate_argv_shape(argv: u64, argc: u64) -> Result<(), u64> {
    if argc == 0 || argc > MAX_ARGC {
        return Err(ERR_INVALID_ARGUMENT);
    }
    if argv & 0x7 != 0 {
        return Err(ERR_INVALID_ARGUMENT);
    }
    let Some(end) = argv.checked_add(argc * 8) else {
        return Err(ERR_PERMISSION);
    };
    if argv < CELL_USER_WINDOW_BASE || end > CELL_USER_WINDOW_END {
        return Err(ERR_PERMISSION);
    }
    Ok(())
}

/// A user string pointer (`Open`/`SpawnPath` path) must at least
/// start inside the caller's window; the bare-metal handler walks
/// the page tables byte by byte to the NUL terminator, bounded by
/// `ramfs::MAX_PATH_LEN`, so a string running into a hole or past
/// the bound is refused, never read through.
const fn validate_path_ptr(path: u64) -> Result<u64, u64> {
    if path < CELL_USER_WINDOW_BASE || path >= CELL_USER_WINDOW_END {
        return Err(ERR_PERMISSION);
    }
    Ok(path)
}

/// Validate a public `Open(path_ptr, reserved, reserved)` request's
/// shape. Whether the path names a ramfs file is the bare-metal
/// handler's lookup.
pub const fn validate_open(path: u64, reserved1: u64, reserved2: u64) -> Result<u64, u64> {
    if reserved1 != 0 || reserved2 != 0 {
        return Err(ERR_INVALID_ARGUMENT);
    }
    validate_path_ptr(path)
}

/// Validate a public `Rename(src_ptr, dst_ptr, reserved)`
/// request's shape: both path pointers in-window, reserved zero.
/// Whether the paths name a movable overlay entry and a free
/// destination is the bare-metal handler's overlay check.
pub const fn validate_rename(src: u64, dst: u64, reserved: u64) -> Result<(u64, u64), u64> {
    if reserved != 0 {
        return Err(ERR_INVALID_ARGUMENT);
    }
    let src = match validate_path_ptr(src) {
        Ok(src) => src,
        Err(error) => return Err(error),
    };
    match validate_path_ptr(dst) {
        Ok(dst) => Ok((src, dst)),
        Err(error) => Err(error),
    }
}

/// Validate a public `Read(fd, buf, len)` request's shape: `fd`
/// must be in the openable range (whether it is actually open is
/// the bare-metal handler's fd-table lookup), `len` is capped, and
/// the whole destination buffer must lie inside the caller's user
/// window (the handler additionally walks the page tables and
/// requires the pages mapped *writable*, so a kernel/hole/read-only
/// destination is refused and never written).
pub const fn validate_read(fd: u64, buf: u64, len: u64) -> Result<(u64, u64, u64), u64> {
    if fd < FIRST_FD || fd >= FIRST_FD + MAX_OPEN_FILES as u64 {
        return Err(ERR_INVALID_ARGUMENT);
    }
    if len > MAX_READ_BYTES {
        return Err(ERR_INVALID_ARGUMENT);
    }
    let Some(end) = buf.checked_add(len) else {
        return Err(ERR_PERMISSION);
    };
    if buf < CELL_USER_WINDOW_BASE || end > CELL_USER_WINDOW_END {
        return Err(ERR_PERMISSION);
    }
    Ok((fd, buf, len))
}

/// Validate a public `Close(fd, reserved, reserved)` request's
/// shape (whether `fd` is open is the handler's lookup).
pub const fn validate_close(fd: u64, reserved1: u64, reserved2: u64) -> Result<u64, u64> {
    if reserved1 != 0 || reserved2 != 0 {
        return Err(ERR_INVALID_ARGUMENT);
    }
    if fd < FIRST_FD || fd >= FIRST_FD + MAX_OPEN_FILES as u64 {
        return Err(ERR_INVALID_ARGUMENT);
    }
    Ok(fd)
}

/// Validate a public `SpawnPath(path_ptr, argv_ptr, argc)`
/// request's shape: path pointer in-window plus the shared argv
/// shape. Path resolution (traversal/unknown/non-ELF) is the
/// bare-metal handler's ramfs lookup.
pub const fn validate_spawn_path(path: u64, argv: u64, argc: u64) -> Result<(u64, u64, u64), u64> {
    let path = match validate_path_ptr(path) {
        Ok(path) => path,
        Err(error) => return Err(error),
    };
    match validate_argv_shape(argv, argc) {
        Ok(()) => Ok((path, argv, argc)),
        Err(error) => Err(error),
    }
}

/// Validate a public `Wait(pid, status_ptr, reserved)` request's
/// shape. `pid` must be non-zero (whether it names a child of the
/// caller is the bare-metal handler's allocator lookup), the
/// reserved argument must be zero, and the 8-byte status word must
/// be 8-aligned and lie entirely inside the caller's user window
/// (the handler additionally walks the caller's page tables, so a
/// status pointer into an unmapped hole is refused, never written).
pub const fn validate_wait(pid: u64, status_ptr: u64, reserved: u64) -> Result<(u64, u64), u64> {
    if reserved != 0 || pid == 0 {
        return Err(ERR_INVALID_ARGUMENT);
    }
    if status_ptr & 0x7 != 0 {
        return Err(ERR_INVALID_ARGUMENT);
    }
    let Some(end) = status_ptr.checked_add(8) else {
        return Err(ERR_PERMISSION);
    };
    if status_ptr < CELL_USER_WINDOW_BASE || end > CELL_USER_WINDOW_END {
        return Err(ERR_PERMISSION);
    }
    Ok((pid, status_ptr))
}

/// Pure cell dispatch decision, shared by the bare-metal entry and
/// host tests. Public `Yield`/`Exit`/`Spawn`/`Read`/`Write`/`Wait`/
/// `Open`/`Close`/`SpawnPath`/`Stat`/`ReadDir`/`Create`/`Unlink`/
/// `Truncate`/`Seek`/`Mkdir`/`Rmdir`/`Rename` are implemented
/// for the cell processes; other known ABI numbers fail closed with
/// ERR_NOT_IMPLEMENTED until their contracts exist; unknown numbers
/// are invalid. No argument is ever interpreted as a kernel pointer:
/// HELLO's argument must be the user CS selector, bootstrap EXIT's
/// the stack-proof magic, and `Write` buffers are window-validated.
pub const fn cell_dispatch(number: u64, args: [u64; 3]) -> CellAction {
    if number == BOOTSTRAP_HELLO_SYSCALL {
        // Must equal arch::x86_64::gdt::USER_CODE_SELECTOR (host-tested).
        if args[0] == 0x23 {
            CellAction::Return(ERR_OK)
        } else {
            CellAction::Return(ERR_PERMISSION)
        }
    } else if number == BOOTSTRAP_EXIT_SYSCALL {
        let success = args[0] == RING3_STACK_PROOF;
        CellAction::Exit {
            success,
            status: if success { 0 } else { 1 },
        }
    } else if number == BOOTSTRAP_FAIL_SYSCALL {
        CellAction::Exit {
            success: false,
            status: args[0],
        }
    } else if number == Syscall::Write as u64 {
        match validate_write(args[0], args[1], args[2]) {
            Ok((fd, buf, len)) => CellAction::Write { fd, buf, len },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::Exit as u64 {
        CellAction::Exit {
            success: args[0] == 0,
            status: args[0],
        }
    } else if number == Syscall::Yield as u64 {
        // Reserved arguments must be zero; a future flags argument
        // must not be silently ignored today.
        if args[0] == 0 && args[1] == 0 && args[2] == 0 {
            CellAction::Yield
        } else {
            CellAction::Return(ERR_INVALID_ARGUMENT)
        }
    } else if number == Syscall::Spawn as u64 {
        match validate_spawn(args[0], args[1], args[2]) {
            Ok((image, argv, argc)) => CellAction::Spawn { image, argv, argc },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::Wait as u64 {
        match validate_wait(args[0], args[1], args[2]) {
            Ok((pid, status_ptr)) => CellAction::Wait { pid, status_ptr },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::Open as u64 {
        match validate_open(args[0], args[1], args[2]) {
            Ok(path) => CellAction::Open { path },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::Read as u64 {
        match validate_read(args[0], args[1], args[2]) {
            Ok((fd, buf, len)) => CellAction::Read { fd, buf, len },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::Close as u64 {
        match validate_close(args[0], args[1], args[2]) {
            Ok(fd) => CellAction::Close { fd },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::SpawnPath as u64 {
        match validate_spawn_path(args[0], args[1], args[2]) {
            Ok((path, argv, argc)) => CellAction::SpawnPath { path, argv, argc },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::Stat as u64 {
        match validate_stat(args[0], args[1], args[2]) {
            Ok((path, out)) => CellAction::Stat { path, out },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::ReadDir as u64 {
        match validate_readdir(args[0], args[1], args[2]) {
            Ok((dir, index, out)) => CellAction::ReadDir { dir, index, out },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::Create as u64 {
        // Same shape as Open: in-window path, reserved args zero.
        match validate_open(args[0], args[1], args[2]) {
            Ok(path) => CellAction::Create { path },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::Unlink as u64 {
        match validate_open(args[0], args[1], args[2]) {
            Ok(path) => CellAction::Unlink { path },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::Truncate as u64 {
        match validate_truncate(args[0], args[1], args[2]) {
            Ok((fd, len)) => CellAction::Truncate { fd, len },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::Seek as u64 {
        match validate_seek(args[0], args[1], args[2]) {
            Ok((fd, delta, whence)) => CellAction::Seek { fd, delta, whence },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::Mkdir as u64 {
        match validate_open(args[0], args[1], args[2]) {
            Ok(path) => CellAction::Mkdir { path },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::Rmdir as u64 {
        match validate_open(args[0], args[1], args[2]) {
            Ok(path) => CellAction::Rmdir { path },
            Err(error) => CellAction::Return(error),
        }
    } else if number == Syscall::Rename as u64 {
        match validate_rename(args[0], args[1], args[2]) {
            Ok((src, dst)) => CellAction::Rename { src, dst },
            Err(error) => CellAction::Return(error),
        }
    } else if number <= Syscall::Rename as u64 {
        // Syscall discriminants are the contiguous range 0..=Rename.
        CellAction::Return(ERR_NOT_IMPLEMENTED)
    } else {
        CellAction::Return(ERR_INVALID_ARGUMENT)
    }
}

/// [`cell_dispatch`] with the per-process capability gate applied
/// first: a gated syscall without its capability returns
/// `ERR_PERMISSION` before any argument validation or handler runs,
/// so a denied call has no side effect and leaks nothing about
/// whether its arguments would have been valid. The bare-metal
/// entry dispatches exclusively through this wrapper, with the
/// calling slot's installed [`ProcessCaps`].
pub const fn cell_dispatch_authorized(
    caps: ProcessCaps,
    number: u64,
    args: [u64; 3],
) -> CellAction {
    match authorize_syscall(caps, number, args) {
        Ok(()) => cell_dispatch(number, args),
        Err(error) => CellAction::Return(error),
    }
}

/// Single-argument view kept for the bootstrap handshake callers.
pub const fn bootstrap_dispatch(number: u64, argument: u64) -> CellAction {
    cell_dispatch(number, [argument, 0, 0])
}

/// Whether a page fault came from Ring 3 code and may be handled
/// by reaping the cell instead of halting the kernel. Requires the
/// CPU-reported user-mode bit and a Ring 3 CS; a supervisor fault
/// is never reapable through this path. The fault address no longer
/// matters: a loaded program faulting inside its own window (write
/// to its RO text, dereference of an unmapped hole) is exactly as
/// reapable as the isolation probe touching a kernel page — in
/// both cases only the cell dies. The caller additionally requires
/// the process CR3 to be loaded.
pub const fn user_fault_reapable(error_code: u64, cs: u64, _fault_address: u64) -> bool {
    error_code & 0x04 != 0 && cs & 0x3 == 3
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
core::arch::global_asm!(include_str!("entry.S"));

/// Number of process slots with syscall state; must match
/// `memory::x86_64::PROCESS_SLOTS` (the entry stub hard-codes two
/// slots, selected by comparing the loaded CR3 against
/// `AWE_PROC_CR3`).
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub const SYSCALL_SLOTS: usize = 2;

/// Per-slot CR3 values the entry stub matches the loaded CR3
/// against. Zero (not installed) never matches a real process root,
/// and a syscall from any other root halts fail-closed in the stub.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
#[unsafe(no_mangle)]
pub static mut AWE_PROC_CR3: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];

/// Per-slot saved user RSP (SYSCALL does not switch stacks).
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
#[unsafe(no_mangle)]
pub static mut AWE_SYSCALL_USER_RSP: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];

/// Per-slot syscall kernel stack tops. Separate stacks are what make
/// `Yield` safe: a process parked inside its yield handler keeps its
/// saved syscall frame on its own stack while the other process makes
/// syscalls on the other stack.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
#[unsafe(no_mangle)]
pub static mut AWE_SYSCALL_KERNEL_STACK_TOP: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];

/// Entry-stub scratch (user RAX/R10/R11 while it selects the slot).
/// Only touched with IF masked before the frame is pushed onto the
/// per-slot kernel stack, so the other process overwriting it during
/// a yield cannot corrupt a parked syscall.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
#[unsafe(no_mangle)]
pub static mut AWE_SYSCALL_SCRATCH: [u64; 3] = [0; 3];

/// Per-slot kernel exit continuations: on EXIT/FAIL the entry stub
/// loads that slot's RSP and jumps to its RIP instead of SYSRET.
/// Zero means "not installed" and the stub halts fail-closed.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
#[unsafe(no_mangle)]
pub static mut AWE_RING3_EXIT_RSP: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
#[unsafe(no_mangle)]
pub static mut AWE_RING3_EXIT_RIP: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];

/// Outcome recorded by the dispatch before the stub jumps to the exit
/// continuation, per slot: 0 = not exited, 1 = clean exit, 2 = failure.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut RING3_EXIT_RESULT: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut RING3_EXIT_STATUS: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut RING3_WRITE_CALLS: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut RING3_WRITE_BYTES: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut RING3_YIELD_CALLS: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut RING3_READ_CALLS: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut RING3_READ_BYTES: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut RING3_FILE_WRITE_CALLS: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut RING3_FILE_WRITE_BYTES: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];

/// One open ramfs file in a process's fd table: which store it
/// refers to (base table index, or writable slot + generation),
/// this descriptor's own offset, and whether it may write (only
/// `Create` descriptors may; `Open` descriptors are read-only).
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
#[derive(Clone, Copy)]
struct OpenFile {
    file: crate::ramfs::FileRef,
    offset: usize,
    writable: bool,
}

/// Per-slot fd tables (`FIRST_FD + position` is the fd). Cleared on
/// every incarnation reset, so a respawned child never inherits a
/// previous incarnation's descriptors or offsets.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut OPEN_FILES: [[Option<OpenFile>; MAX_OPEN_FILES]; SYSCALL_SLOTS] =
    [[None; MAX_OPEN_FILES]; SYSCALL_SLOTS];

/// Per-slot installed [`ProcessCaps`] bits. Zero (`EMPTY`) is the
/// fail-closed default: a slot that was never granted capabilities
/// (or was just reset for a new incarnation) can perform no gated
/// syscall until its launcher installs a set with [`set_slot_caps`].
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut SLOT_CAPS: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];

/// Capabilities currently installed for `slot` (`EMPTY` for an
/// out-of-range slot, fail-closed).
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn slot_caps(slot: usize) -> ProcessCaps {
    if slot < SYSCALL_SLOTS {
        // SAFETY: single CPU; written by the slot's launcher with IF
        // masked, read in the syscall entry with IF masked.
        ProcessCaps(unsafe { SLOT_CAPS[slot] })
    } else {
        ProcessCaps::EMPTY
    }
}

/// Install `caps` for `slot`'s next incarnation. Called by the
/// launcher right after [`reset_ring3_cell_state`] (which clears
/// caps to `EMPTY`) and before the slot enters Ring 3: bootstrap
/// launches install [`ProcessCaps::BOOTSTRAP`], child creation
/// installs the parent's [`ProcessCaps::child_caps`]. There is no
/// syscall that changes a running process's caps.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn set_slot_caps(slot: usize, caps: ProcessCaps) {
    if slot < SYSCALL_SLOTS {
        // SAFETY: single CPU, IF masked at every call site.
        unsafe { SLOT_CAPS[slot] = caps.bits() }
    }
}
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut RING3_FAULT_SEEN: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut RING3_FAULT_ADDRESS: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut RING3_FAULT_ERROR: [u64; SYSCALL_SLOTS] = [0; SYSCALL_SLOTS];

/// Exit result recorded for `slot` (0 for an out-of-range slot).
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn ring3_exit_result(slot: usize) -> u64 {
    // SAFETY: single CPU; written in the syscall entry with IF masked
    // (or the fault handler), read by the exit continuation.
    if slot < SYSCALL_SLOTS {
        unsafe { RING3_EXIT_RESULT[slot] }
    } else {
        0
    }
}

/// Exit status recorded for `slot`'s current incarnation.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn ring3_exit_status(slot: usize) -> u64 {
    if slot < SYSCALL_SLOTS {
        unsafe { RING3_EXIT_STATUS[slot] }
    } else {
        0
    }
}

/// (calls, bytes) of successful public `Write` syscalls `slot`'s
/// current incarnation has made.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn ring3_write_stats(slot: usize) -> (u64, u64) {
    if slot < SYSCALL_SLOTS {
        unsafe { (RING3_WRITE_CALLS[slot], RING3_WRITE_BYTES[slot]) }
    } else {
        (0, 0)
    }
}

/// Successful public `Yield` syscalls `slot`'s current incarnation
/// has made (scheduling evidence: each one waited out a quantum).
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn ring3_yield_calls(slot: usize) -> u64 {
    if slot < SYSCALL_SLOTS {
        unsafe { RING3_YIELD_CALLS[slot] }
    } else {
        0
    }
}

/// (calls, bytes) of successful public `Read` syscalls `slot`'s
/// current incarnation has made (EOF reads count as calls with
/// zero bytes; refused reads count as neither).
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn ring3_read_stats(slot: usize) -> (u64, u64) {
    if slot < SYSCALL_SLOTS {
        unsafe { (RING3_READ_CALLS[slot], RING3_READ_BYTES[slot]) }
    } else {
        (0, 0)
    }
}

/// (calls, bytes) of successful file `Write` syscalls (writable
/// ramfs fds only, not the console) `slot`'s current incarnation
/// has made.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn ring3_file_write_stats(slot: usize) -> (u64, u64) {
    if slot < SYSCALL_SLOTS {
        unsafe { (RING3_FILE_WRITE_CALLS[slot], RING3_FILE_WRITE_BYTES[slot]) }
    } else {
        (0, 0)
    }
}

/// Recorded user fault for `slot`'s incarnation: (address, error
/// code), or `None` if that process has not faulted.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn ring3_fault(slot: usize) -> Option<(u64, u64)> {
    unsafe {
        if slot < SYSCALL_SLOTS && RING3_FAULT_SEEN[slot] != 0 {
            Some((RING3_FAULT_ADDRESS[slot], RING3_FAULT_ERROR[slot]))
        } else {
            None
        }
    }
}

/// Record a reaped user fault for `slot` (called from the page-fault
/// handler with IF masked) so its exit continuation can verify it.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn record_ring3_fault(slot: usize, address: u64, error_code: u64) {
    if slot >= SYSCALL_SLOTS {
        return;
    }
    unsafe {
        RING3_FAULT_SEEN[slot] = 1;
        RING3_FAULT_ADDRESS[slot] = address;
        RING3_FAULT_ERROR[slot] = error_code;
        RING3_EXIT_RESULT[slot] = 1;
    }
}

/// Clear `slot`'s per-incarnation dispatch state before launching it.
/// The other slot's state is untouched, so spawning the child does
/// not erase the parent's write/exit accounting.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn reset_ring3_cell_state(slot: usize) {
    if slot >= SYSCALL_SLOTS {
        return;
    }
    unsafe {
        RING3_EXIT_RESULT[slot] = 0;
        RING3_EXIT_STATUS[slot] = 0;
        RING3_WRITE_CALLS[slot] = 0;
        RING3_WRITE_BYTES[slot] = 0;
        RING3_YIELD_CALLS[slot] = 0;
        RING3_READ_CALLS[slot] = 0;
        RING3_READ_BYTES[slot] = 0;
        RING3_FILE_WRITE_CALLS[slot] = 0;
        RING3_FILE_WRITE_BYTES[slot] = 0;
        OPEN_FILES[slot] = [None; MAX_OPEN_FILES];
        // Fail closed: a new incarnation holds no capabilities
        // until its launcher installs them (set_slot_caps), so a
        // respawned child can never inherit a previous
        // incarnation's authority by accident.
        SLOT_CAPS[slot] = ProcessCaps::EMPTY.bits();
        RING3_FAULT_SEEN[slot] = 0;
        RING3_FAULT_ADDRESS[slot] = 0;
        RING3_FAULT_ERROR[slot] = 0;
    }
}

/// Installed exit continuation for `slot` as (rsp, rip), if any.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn ring3_exit_continuation(slot: usize) -> Option<(u64, u64)> {
    unsafe {
        if slot < SYSCALL_SLOTS && AWE_RING3_EXIT_RSP[slot] != 0 && AWE_RING3_EXIT_RIP[slot] != 0 {
            Some((AWE_RING3_EXIT_RSP[slot], AWE_RING3_EXIT_RIP[slot]))
        } else {
            None
        }
    }
}

/// Install `slot`'s exit continuation and publish its CR3 to the
/// entry stub's slot selector. Fails closed: invalid values (or an
/// out-of-range slot) leave the previous state untouched.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn set_ring3_exit_continuation(
    slot: usize,
    rsp: u64,
    rip: u64,
) -> Result<(), SyscallConfigError> {
    if slot >= SYSCALL_SLOTS {
        return Err(SyscallConfigError::InvalidHandlerAddress);
    }
    // RSP must look like a just-called function frame: 16-aligned top - 8.
    if rsp == 0 || rsp & 0xF != 8 || !is_canonical_x86_64_48(rsp) {
        return Err(SyscallConfigError::InvalidKernelStackTop);
    }
    if rip == 0 || !is_canonical_x86_64_48(rip) {
        return Err(SyscallConfigError::InvalidHandlerAddress);
    }
    // SAFETY: called by the owning cell thread / spawn handler before
    // the slot enters Ring 3; IF masked or single-threaded bring-up.
    unsafe {
        AWE_PROC_CR3[slot] = crate::memory::x86_64::process_cr3_slot(slot);
        AWE_RING3_EXIT_RSP[slot] = rsp;
        AWE_RING3_EXIT_RIP[slot] = rip;
    }
    Ok(())
}

/// Handler for the public `Spawn` syscall, registered by
/// `crate::ring3_cell` (which owns the embedded images, frames, and
/// child thread). Arguments: (image_id, argv_ptr, argc, parent_slot);
/// returns the child pid or an `ERR_*` code. Until a handler is
/// registered, `Spawn` fails closed with `ERR_NOT_IMPLEMENTED`.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub type SpawnHandler = fn(u64, u64, u64, usize) -> u64;

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut SPAWN_HANDLER: Option<SpawnHandler> = None;

/// Register the `Spawn` handler. Called once by the cell thread
/// before any process can spawn; the handler itself decides when
/// spawning is enabled.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn set_spawn_handler(handler: SpawnHandler) {
    // SAFETY: single CPU, called before Ring 3 spawn is enabled.
    unsafe { SPAWN_HANDLER = Some(handler) }
}

/// Handler for the public `Wait` syscall, registered by
/// `crate::ring3_cell` (which owns the slot allocator). Arguments:
/// (pid, status_ptr, parent_slot); returns the waited pid or an
/// `ERR_*` code. Until a handler is registered, `Wait` fails
/// closed with `ERR_NOT_IMPLEMENTED`.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub type WaitHandler = fn(u64, u64, usize) -> u64;

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut WAIT_HANDLER: Option<WaitHandler> = None;

/// Register the `Wait` handler. Called once by the cell thread
/// before any process can wait; the handler itself decides when
/// waiting is enabled.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn set_wait_handler(handler: WaitHandler) {
    // SAFETY: single CPU, called before Ring 3 spawn is enabled.
    unsafe { WAIT_HANDLER = Some(handler) }
}

/// Handler for the public `SpawnPath` syscall, registered by
/// `crate::ring3_cell` (which owns the child slot/thread; the image
/// itself is resolved from `crate::ramfs`). Arguments:
/// (path_ptr, argv_ptr, argc, parent_slot); returns the child pid
/// or an `ERR_*` code. Until a handler is registered, `SpawnPath`
/// fails closed with `ERR_NOT_IMPLEMENTED`.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub type SpawnPathHandler = fn(u64, u64, u64, usize) -> u64;

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut SPAWN_PATH_HANDLER: Option<SpawnPathHandler> = None;

/// Register the `SpawnPath` handler. Called once by the cell thread
/// before any process can spawn; the handler itself decides when
/// spawning is enabled.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn set_spawn_path_handler(handler: SpawnPathHandler) {
    // SAFETY: single CPU, called before Ring 3 spawn is enabled.
    unsafe { SPAWN_PATH_HANDLER = Some(handler) }
}

/// Copy a NUL-terminated path string out of `slot`'s user window
/// into `out`, returning its byte length. Fail-closed, like the
/// `Spawn` argv copy: every byte is page-table-walked before it is
/// read (kernel pointers and unmapped holes are `ERR_PERMISSION`,
/// never dereferenced), the path is bounded by
/// `ramfs::MAX_PATH_LEN` (longer is `ERR_INVALID_ARGUMENT`), and
/// bytes must be printable ASCII (the ramfs path grammar itself is
/// checked by `ramfs::validate_path` at lookup). Runs with IF
/// masked under the caller's CR3.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn copy_user_path(
    slot: usize,
    path_ptr: u64,
    out: &mut [u8; crate::ramfs::MAX_PATH_LEN],
) -> Result<usize, u64> {
    let mut len = 0usize;
    loop {
        if len > crate::ramfs::MAX_PATH_LEN {
            return Err(ERR_INVALID_ARGUMENT);
        }
        let byte_va = path_ptr.wrapping_add(len as u64);
        // SAFETY: IF masked, caller's CR3 loaded; the walk refuses
        // holes/out-of-window before any dereference.
        if !unsafe { crate::memory::x86_64::process_user_range_mapped_slot(slot, byte_va, 1) } {
            return Err(ERR_PERMISSION);
        }
        // SAFETY: byte_va just validated mapped user memory.
        let byte = unsafe { (byte_va as *const u8).read() };
        if byte == 0 {
            return Ok(len);
        }
        if !(0x20..=0x7e).contains(&byte) || len == crate::ramfs::MAX_PATH_LEN {
            return Err(ERR_INVALID_ARGUMENT);
        }
        out[len] = byte;
        len += 1;
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
unsafe extern "C" {
    fn awe_syscall_entry();
}

/// Return the address programmed into LSTAR for the syscall entry.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn entry_address() -> u64 {
    awe_syscall_entry as *const () as usize as u64
}

/// Dedicated per-slot syscall kernel stacks. Neither aliases the
/// boot kernel stack / TSS rsp0: once `Yield` parks a process inside
/// its syscall handler, a timer IRQ taken from the other process at
/// CPL3 pushes its frame at rsp0, which must not overwrite the
/// parked process's saved syscall frame.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
#[repr(C, align(16))]
struct SyscallStack([u8; 16384]);
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut SYSCALL_STACKS: [SyscallStack; SYSCALL_SLOTS] =
    [const { SyscallStack([0; 16384]) }; SYSCALL_SLOTS];

/// Install both slots' syscall kernel stack tops. Called once during
/// boot before the syscall MSRs are armed and userspace is entered;
/// fails closed if a computed top is invalid.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn install_syscall_stacks() -> Result<(), SyscallConfigError> {
    for slot in 0..SYSCALL_SLOTS {
        // Each stack is 16384 bytes; offset arithmetic avoids
        // indexing the mutable static.
        let top =
            (core::ptr::addr_of_mut!(SYSCALL_STACKS) as u64 + (slot as u64 + 1) * 16384) & !0xF;
        let top = validate_kernel_stack_top(top)?;
        // SAFETY: single-CPU boot, before any Ring 3 execution.
        unsafe {
            AWE_SYSCALL_KERNEL_STACK_TOP[slot] = top;
        }
    }
    Ok(())
}

/// Map a ramfs refusal to its public `ERR_*` code.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn ramfs_error_code(error: crate::ramfs::RamFsError) -> u64 {
    use crate::ramfs::RamFsError;
    match error {
        RamFsError::InvalidPath | RamFsError::NotDirectory | RamFsError::InvalidSeek => {
            ERR_INVALID_ARGUMENT
        }
        RamFsError::NotFound => ERR_NOT_FOUND,
        RamFsError::ReadOnly => ERR_PERMISSION,
        RamFsError::TooLarge => ERR_NO_MEMORY,
        RamFsError::Full | RamFsError::AlreadyExists | RamFsError::NotEmpty => ERR_BUSY,
        RamFsError::InvalidTable => ERR_NOT_IMPLEMENTED,
    }
}

/// Public `Write` implementation: copy the validated user buffer
/// into kernel memory, then print it to the serial console (fd 1)
/// or store it into the writable ramfs file behind a `Create` fd
/// at that descriptor's offset. Runs
/// with IF masked on the caller's per-slot syscall kernel stack
/// under its per-process CR3; the buffer VA is only interpreted
/// after both the window validation in [`validate_write`] and the
/// CR3/slot check here, so a kernel pointer (or the other process's
/// same-VA page) can never be dereferenced through this path.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn dispatch_write(slot: usize, fd: u64, buf: u64, len: u64) -> u64 {
    use crate::arch::x86_64::{serial_write_byte, serial_write_str, serial_write_u64};
    use crate::memory::x86_64::{current_cr3, process_cr3_slot};

    if current_cr3() != process_cr3_slot(slot) {
        // Buffer VAs only mean this process's pages under its own root.
        serial_write_str("AWEOS: [ring3] write refused: not under process CR3\r\n");
        return ERR_PERMISSION;
    }
    // SAFETY: IF masked on the syscall stack, this slot's CR3 loaded
    // (checked above), so its tables are stable during the walk.
    if !unsafe { crate::memory::x86_64::process_user_range_mapped_slot(slot, buf, len) } {
        // Inside the window but not actually mapped (hole between
        // ELF segments): refuse instead of faulting in the kernel.
        serial_write_str("AWEOS: [ring3] write refused: buffer not mapped user memory\r\n");
        return ERR_PERMISSION;
    }
    let len = len as usize;
    let mut kernel_buf = [0u8; MAX_WRITE_BYTES as usize];
    // SAFETY: buf..buf+len was validated inside the user window,
    // which this process root maps present+user (code RO, stack RW);
    // single CPU with IF masked, so the mapping cannot change during
    // the copy. No SMAP is enabled, so the supervisor read is legal.
    unsafe {
        core::ptr::copy_nonoverlapping(buf as *const u8, kernel_buf.as_mut_ptr(), len);
    }
    if fd != STDOUT_FD {
        // File write: the descriptor must be open and writable
        // (a `Create` fd); a read-only `Open` descriptor, a bogus
        // fd, and a stale generation (unlinked/recreated file) all
        // fail closed and advance nothing.
        let position = (fd - FIRST_FD) as usize;
        // SAFETY: IF masked, single CPU; see dispatch_open.
        let table = unsafe { &mut *core::ptr::addr_of_mut!(OPEN_FILES[slot]) };
        let Some(open) = table[position] else {
            serial_write_str("AWEOS: [ramfs] write refused: fd not open slot=");
            serial_write_u64(slot as u64);
            serial_write_str(" fd=");
            serial_write_u64(fd);
            serial_write_str("\r\n");
            return ERR_INVALID_ARGUMENT;
        };
        let crate::ramfs::FileRef::Writable(index, generation) = open.file else {
            serial_write_str("AWEOS: [ramfs] write refused: read-only fd slot=");
            serial_write_u64(slot as u64);
            serial_write_str(" fd=");
            serial_write_u64(fd);
            serial_write_str("\r\n");
            return ERR_PERMISSION;
        };
        if !open.writable {
            serial_write_str("AWEOS: [ramfs] write refused: read-only fd slot=");
            serial_write_u64(slot as u64);
            serial_write_str(" fd=");
            serial_write_u64(fd);
            serial_write_str("\r\n");
            return ERR_PERMISSION;
        }
        // SAFETY: IF masked, single CPU; global overlay contract.
        let written = crate::ramfs::with_global_writable(|overlay| {
            overlay.write_at(index, generation, open.offset, &kernel_buf[..len])
        });
        let written = match written {
            Ok(written) => written,
            Err(error) => {
                serial_write_str("AWEOS: [ramfs] write refused: ");
                serial_write_str(match error {
                    crate::ramfs::RamFsError::TooLarge => "file size cap",
                    _ => "stale fd",
                });
                serial_write_str(" slot=");
                serial_write_u64(slot as u64);
                serial_write_str(" fd=");
                serial_write_u64(fd);
                serial_write_str("\r\n");
                return ramfs_error_code(error);
            }
        };
        table[position] = Some(OpenFile {
            file: open.file,
            offset: open.offset + written,
            writable: true,
        });
        // SAFETY: IF masked, single CPU; continuation reads these.
        unsafe {
            RING3_FILE_WRITE_CALLS[slot] += 1;
            RING3_FILE_WRITE_BYTES[slot] += written as u64;
        }
        serial_write_str("AWEOS: [ramfs] write slot=");
        serial_write_u64(slot as u64);
        serial_write_str(" fd=");
        serial_write_u64(fd);
        serial_write_str(" bytes=");
        serial_write_u64(written as u64);
        serial_write_str(" offset=");
        serial_write_u64((open.offset + written) as u64);
        serial_write_str("\r\n");
        return written as u64;
    }
    serial_write_str("AWEOS: [ring3] write(1) from CPL3: ");
    for byte in &kernel_buf[..len] {
        serial_write_byte(*byte);
    }
    if len == 0 || kernel_buf[len - 1] != b'\n' {
        serial_write_str("\r\n");
    }
    // SAFETY: IF masked, single CPU; continuation reads these.
    unsafe {
        RING3_WRITE_CALLS[slot] += 1;
        RING3_WRITE_BYTES[slot] += len as u64;
    }
    serial_write_str("AWEOS: [ring3] write returned ");
    serial_write_u64(len as u64);
    serial_write_str(" bytes\r\n");
    len as u64
}

/// Public `Open` implementation: copy/validate the path out of the
/// caller's window, resolve it in the ramfs (base or writable
/// overlay, read-only descriptor either way), and allocate
/// the lowest free fd in the caller's table (offset 0). Runs with
/// IF masked on the caller's per-slot syscall kernel stack under
/// its per-process CR3.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn dispatch_open(slot: usize, path_ptr: u64) -> u64 {
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};
    use crate::ramfs::{MAX_PATH_LEN, RamFsError, global_view};

    let mut path_buf = [0u8; MAX_PATH_LEN];
    let path_len = match copy_user_path(slot, path_ptr, &mut path_buf) {
        Ok(len) => len,
        Err(error) => {
            serial_write_str("AWEOS: [ramfs] open refused: path not mapped user memory\r\n");
            return error;
        }
    };
    let path = &path_buf[..path_len];
    // SAFETY: IF masked, single CPU; global overlay contract.
    let view = global_view();
    let (file, data_len) = match view.lookup_ref(path) {
        Ok(file) => (file, view.lookup(path).map(|data| data.len()).unwrap_or(0)),
        Err(RamFsError::InvalidPath) => {
            serial_write_str("AWEOS: [ramfs] open refused: invalid path=");
            // SAFETY: path bytes validated printable ASCII by the copy.
            serial_write_str(unsafe { core::str::from_utf8_unchecked(path) });
            serial_write_str("\r\n");
            return ERR_INVALID_ARGUMENT;
        }
        Err(_) => {
            serial_write_str("AWEOS: [ramfs] open refused: not found path=");
            // SAFETY: path bytes validated printable ASCII by the copy.
            serial_write_str(unsafe { core::str::from_utf8_unchecked(path) });
            serial_write_str("\r\n");
            return ERR_NOT_FOUND;
        }
    };
    // SAFETY: IF masked, single CPU; only this slot's syscalls and
    // its incarnation reset touch this table.
    let table = unsafe { &mut *core::ptr::addr_of_mut!(OPEN_FILES[slot]) };
    let Some(position) = table.iter().position(|entry| entry.is_none()) else {
        serial_write_str("AWEOS: [ramfs] open refused: fd table full slot=");
        serial_write_u64(slot as u64);
        serial_write_str("\r\n");
        return ERR_BUSY;
    };
    table[position] = Some(OpenFile {
        file,
        offset: 0,
        writable: false,
    });
    let fd = FIRST_FD + position as u64;
    serial_write_str("AWEOS: [ramfs] open slot=");
    serial_write_u64(slot as u64);
    serial_write_str(" fd=");
    serial_write_u64(fd);
    serial_write_str(" path=");
    // SAFETY: path bytes validated printable ASCII by the copy.
    serial_write_str(unsafe { core::str::from_utf8_unchecked(path) });
    serial_write_str(" bytes=");
    serial_write_u64(data_len as u64);
    serial_write_str("\r\n");
    fd
}

/// Public `Read` implementation: copy up to `len` bytes from the
/// open file's offset into the caller's buffer and advance the
/// offset, returning the byte count (0 at EOF). The destination
/// must be mapped *writable* user memory in the caller
/// (page-table-walked), so a kernel/hole/read-only buffer is
/// refused, never written, and no refusal advances the offset.
/// Runs with IF masked under the caller's CR3.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn dispatch_read(slot: usize, fd: u64, buf: u64, len: u64) -> u64 {
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};
    use crate::memory::x86_64::{current_cr3, process_cr3_slot};
    use crate::ramfs::global_view;

    if current_cr3() != process_cr3_slot(slot) {
        serial_write_str("AWEOS: [ramfs] read refused: not under process CR3\r\n");
        return ERR_PERMISSION;
    }
    let position = (fd - FIRST_FD) as usize;
    // SAFETY: IF masked, single CPU; see dispatch_open.
    let table = unsafe { &mut *core::ptr::addr_of_mut!(OPEN_FILES[slot]) };
    let Some(open) = table[position] else {
        serial_write_str("AWEOS: [ramfs] read refused: fd not open slot=");
        serial_write_u64(slot as u64);
        serial_write_str(" fd=");
        serial_write_u64(fd);
        serial_write_str("\r\n");
        return ERR_INVALID_ARGUMENT;
    };
    // SAFETY: IF masked, this slot's CR3 loaded (checked above), so
    // its tables are stable during the walk.
    if !unsafe { crate::memory::x86_64::process_user_range_writable_slot(slot, buf, len) } {
        serial_write_str("AWEOS: [ramfs] read refused: buffer not writable user memory\r\n");
        return ERR_PERMISSION;
    }
    let mut kernel_buf = [0u8; MAX_READ_BYTES as usize];
    // SAFETY: IF masked, single CPU; global overlay contract.
    let count =
        match global_view().read_ref(open.file, open.offset, &mut kernel_buf[..len as usize]) {
            Ok(count) => count,
            Err(_) => {
                // Stale generation: the file was unlinked (and possibly
                // recreated) after this descriptor was opened.
                serial_write_str("AWEOS: [ramfs] read refused: stale fd\r\n");
                return ERR_NOT_FOUND;
            }
        };
    if count > 0 {
        // SAFETY: buf..buf+count was validated inside the user
        // window and mapped writable user memory above; single CPU
        // with IF masked, so the mapping cannot change during the
        // copy. No SMAP/SMEP concern for a data copy.
        unsafe {
            core::ptr::copy_nonoverlapping(kernel_buf.as_ptr(), buf as *mut u8, count);
        }
    }
    table[position] = Some(OpenFile {
        file: open.file,
        offset: open.offset + count,
        writable: open.writable,
    });
    // SAFETY: IF masked, single CPU; continuation reads these.
    unsafe {
        RING3_READ_CALLS[slot] += 1;
        RING3_READ_BYTES[slot] += count as u64;
    }
    serial_write_str("AWEOS: [ramfs] read slot=");
    serial_write_u64(slot as u64);
    serial_write_str(" fd=");
    serial_write_u64(fd);
    serial_write_str(" bytes=");
    serial_write_u64(count as u64);
    serial_write_str(" offset=");
    serial_write_u64((open.offset + count) as u64);
    if count == 0 && len > 0 {
        serial_write_str(" eof=1");
    }
    serial_write_str("\r\n");
    count as u64
}

/// Public `Close` implementation: release the caller's fd. A bogus
/// or already-closed fd fails closed. Runs with IF masked under
/// the caller's CR3.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn dispatch_close(slot: usize, fd: u64) -> u64 {
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};

    let position = (fd - FIRST_FD) as usize;
    // SAFETY: IF masked, single CPU; see dispatch_open.
    let table = unsafe { &mut *core::ptr::addr_of_mut!(OPEN_FILES[slot]) };
    if table[position].take().is_none() {
        serial_write_str("AWEOS: [ramfs] close refused: fd not open slot=");
        serial_write_u64(slot as u64);
        serial_write_str(" fd=");
        serial_write_u64(fd);
        serial_write_str("\r\n");
        return ERR_INVALID_ARGUMENT;
    }
    serial_write_str("AWEOS: [ramfs] close slot=");
    serial_write_u64(slot as u64);
    serial_write_str(" fd=");
    serial_write_u64(fd);
    serial_write_str("\r\n");
    ERR_OK
}

/// Copy a path argument out of the caller's window for the
/// create/unlink/stat/readdir handlers, logging the refusal the
/// same way `Open` does. `verb` is the log prefix word.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn copy_path_arg(
    slot: usize,
    path_ptr: u64,
    verb: &str,
    path_buf: &mut [u8; crate::ramfs::MAX_PATH_LEN],
) -> Result<usize, u64> {
    use crate::arch::x86_64::serial_write_str;
    match copy_user_path(slot, path_ptr, path_buf) {
        Ok(len) => Ok(len),
        Err(error) => {
            serial_write_str("AWEOS: [ramfs] ");
            serial_write_str(verb);
            serial_write_str(" refused: path not mapped user memory\r\n");
            Err(error)
        }
    }
}

/// Log a ramfs refusal with the offending path and return its code.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn refuse_path(verb: &str, reason: &str, path: &[u8], error: crate::ramfs::RamFsError) -> u64 {
    use crate::arch::x86_64::serial_write_str;
    serial_write_str("AWEOS: [ramfs] ");
    serial_write_str(verb);
    serial_write_str(" refused: ");
    serial_write_str(reason);
    serial_write_str(" path=");
    // SAFETY: path bytes validated printable ASCII by the copy.
    serial_write_str(unsafe { core::str::from_utf8_unchecked(path) });
    serial_write_str("\r\n");
    ramfs_error_code(error)
}

/// Public `Create` implementation: create/truncate a writable
/// `/tmp/*` file and allocate the lowest free fd as a writable
/// descriptor (offset 0). The fd table is checked first so a full
/// table refuses with `ERR_BUSY` without truncating an existing
/// file the caller then could not write. Runs with IF masked.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn dispatch_create(slot: usize, path_ptr: u64) -> u64 {
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};
    use crate::ramfs::{FileRef, MAX_PATH_LEN, RamFsError, with_global_writable};

    let mut path_buf = [0u8; MAX_PATH_LEN];
    let path_len = match copy_path_arg(slot, path_ptr, "create", &mut path_buf) {
        Ok(len) => len,
        Err(error) => return error,
    };
    let path = &path_buf[..path_len];
    // SAFETY: IF masked, single CPU; see dispatch_open.
    let table = unsafe { &mut *core::ptr::addr_of_mut!(OPEN_FILES[slot]) };
    let Some(position) = table.iter().position(|entry| entry.is_none()) else {
        serial_write_str("AWEOS: [ramfs] create refused: fd table full slot=");
        serial_write_u64(slot as u64);
        serial_write_str("\r\n");
        return ERR_BUSY;
    };
    // SAFETY: IF masked, single CPU; global overlay contract.
    let created = with_global_writable(|overlay| overlay.create(path));
    let (index, generation) = match created {
        Ok(created) => created,
        Err(error @ RamFsError::InvalidPath) => {
            return refuse_path("create", "invalid path", path, error);
        }
        Err(error @ RamFsError::ReadOnly) => {
            return refuse_path("create", "read-only area", path, error);
        }
        Err(error) => return refuse_path("create", "overlay full", path, error),
    };
    table[position] = Some(OpenFile {
        file: FileRef::Writable(index, generation),
        offset: 0,
        writable: true,
    });
    let fd = FIRST_FD + position as u64;
    serial_write_str("AWEOS: [ramfs] create slot=");
    serial_write_u64(slot as u64);
    serial_write_str(" fd=");
    serial_write_u64(fd);
    serial_write_str(" path=");
    // SAFETY: path bytes validated printable ASCII by the copy.
    serial_write_str(unsafe { core::str::from_utf8_unchecked(path) });
    serial_write_str("\r\n");
    fd
}

/// Public `Unlink` implementation: remove a writable `/tmp/*`
/// file. Base/outside-`/tmp` paths are `ERR_PERMISSION`, unknown
/// paths `ERR_NOT_FOUND`. Runs with IF masked.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn dispatch_unlink(slot: usize, path_ptr: u64) -> u64 {
    use crate::arch::x86_64::serial_write_str;
    use crate::ramfs::{MAX_PATH_LEN, RamFsError, with_global_writable};

    let mut path_buf = [0u8; MAX_PATH_LEN];
    let path_len = match copy_path_arg(slot, path_ptr, "unlink", &mut path_buf) {
        Ok(len) => len,
        Err(error) => return error,
    };
    let path = &path_buf[..path_len];
    // SAFETY: IF masked, single CPU; global overlay contract.
    match with_global_writable(|overlay| overlay.unlink(path)) {
        Ok(()) => {
            serial_write_str("AWEOS: [ramfs] unlink path=");
            // SAFETY: path bytes validated printable ASCII by the copy.
            serial_write_str(unsafe { core::str::from_utf8_unchecked(path) });
            serial_write_str("\r\n");
            ERR_OK
        }
        Err(error @ RamFsError::InvalidPath) => refuse_path("unlink", "invalid path", path, error),
        Err(error @ RamFsError::ReadOnly) => refuse_path("unlink", "read-only area", path, error),
        Err(error) => refuse_path("unlink", "not found", path, error),
    }
}

/// Public `Mkdir` implementation: create a real directory object
/// under `/tmp/`. Outside `/tmp/` is `ERR_PERMISSION`, an existing
/// file/directory or no free slot `ERR_BUSY`, unknown parent
/// `ERR_NOT_FOUND`, file parent `ERR_INVALID_ARGUMENT`. Runs with
/// IF masked.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn dispatch_mkdir(slot: usize, path_ptr: u64) -> u64 {
    use crate::arch::x86_64::serial_write_str;
    use crate::ramfs::{MAX_PATH_LEN, RamFsError, with_global_writable};

    let mut path_buf = [0u8; MAX_PATH_LEN];
    let path_len = match copy_path_arg(slot, path_ptr, "mkdir", &mut path_buf) {
        Ok(len) => len,
        Err(error) => return error,
    };
    let path = &path_buf[..path_len];
    // SAFETY: IF masked, single CPU; global overlay contract.
    match with_global_writable(|overlay| overlay.mkdir(path)) {
        Ok(()) => {
            serial_write_str("AWEOS: [ramfs] mkdir path=");
            // SAFETY: path bytes validated printable ASCII by the copy.
            serial_write_str(unsafe { core::str::from_utf8_unchecked(path) });
            serial_write_str("\r\n");
            ERR_OK
        }
        Err(error @ RamFsError::InvalidPath) => refuse_path("mkdir", "invalid path", path, error),
        Err(error @ RamFsError::ReadOnly) => refuse_path("mkdir", "read-only area", path, error),
        Err(error @ RamFsError::AlreadyExists) => {
            refuse_path("mkdir", "already exists", path, error)
        }
        Err(error @ RamFsError::NotDirectory) => {
            refuse_path("mkdir", "parent not a directory", path, error)
        }
        Err(error) => refuse_path("mkdir", "not found/full", path, error),
    }
}

/// Public `Rmdir` implementation: remove an empty
/// `Mkdir`-created directory under `/tmp/`, freeing its slot.
/// Non-empty is `ERR_BUSY`, a regular file `ERR_INVALID_ARGUMENT`,
/// unknown `ERR_NOT_FOUND`, outside `/tmp/` (including `/tmp`
/// itself and base directories) `ERR_PERMISSION`. Runs with IF
/// masked.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn dispatch_rmdir(slot: usize, path_ptr: u64) -> u64 {
    use crate::arch::x86_64::serial_write_str;
    use crate::ramfs::{MAX_PATH_LEN, RamFsError, with_global_writable};

    let mut path_buf = [0u8; MAX_PATH_LEN];
    let path_len = match copy_path_arg(slot, path_ptr, "rmdir", &mut path_buf) {
        Ok(len) => len,
        Err(error) => return error,
    };
    let path = &path_buf[..path_len];
    // SAFETY: IF masked, single CPU; global overlay contract.
    match with_global_writable(|overlay| overlay.rmdir(path)) {
        Ok(()) => {
            serial_write_str("AWEOS: [ramfs] rmdir path=");
            // SAFETY: path bytes validated printable ASCII by the copy.
            serial_write_str(unsafe { core::str::from_utf8_unchecked(path) });
            serial_write_str("\r\n");
            ERR_OK
        }
        Err(error @ RamFsError::InvalidPath) => refuse_path("rmdir", "invalid path", path, error),
        Err(error @ RamFsError::ReadOnly) => refuse_path("rmdir", "read-only area", path, error),
        Err(error @ RamFsError::NotEmpty) => {
            refuse_path("rmdir", "directory not empty", path, error)
        }
        Err(error @ RamFsError::NotDirectory) => {
            refuse_path("rmdir", "not a directory", path, error)
        }
        Err(error) => refuse_path("rmdir", "not found", path, error),
    }
}

/// Public `Rename` implementation: move a writable overlay entry
/// (file, or a `Mkdir`/prefix-implied directory with its whole
/// subtree) within `/tmp/`, never overwriting an existing
/// destination. Either path outside `/tmp/` (including `/tmp`
/// itself and base entries) is `ERR_PERMISSION`, an existing
/// destination `ERR_BUSY`, a missing source or destination parent
/// `ERR_NOT_FOUND`, a directory into its own subtree or a file as
/// destination parent `ERR_INVALID_ARGUMENT`. Runs with IF masked.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn dispatch_rename(slot: usize, src_ptr: u64, dst_ptr: u64) -> u64 {
    use crate::arch::x86_64::serial_write_str;
    use crate::ramfs::{MAX_PATH_LEN, RamFsError, with_global_writable};

    let mut src_buf = [0u8; MAX_PATH_LEN];
    let src_len = match copy_path_arg(slot, src_ptr, "rename", &mut src_buf) {
        Ok(len) => len,
        Err(error) => return error,
    };
    let mut dst_buf = [0u8; MAX_PATH_LEN];
    let dst_len = match copy_path_arg(slot, dst_ptr, "rename", &mut dst_buf) {
        Ok(len) => len,
        Err(error) => return error,
    };
    let src = &src_buf[..src_len];
    let dst = &dst_buf[..dst_len];
    // Log a refusal with both paths and return its code.
    let refuse = |reason: &str, error: RamFsError| -> u64 {
        serial_write_str("AWEOS: [ramfs] rename refused: ");
        serial_write_str(reason);
        serial_write_str(" src=");
        // SAFETY: path bytes validated printable ASCII by the copy.
        serial_write_str(unsafe { core::str::from_utf8_unchecked(src) });
        serial_write_str(" dst=");
        // SAFETY: path bytes validated printable ASCII by the copy.
        serial_write_str(unsafe { core::str::from_utf8_unchecked(dst) });
        serial_write_str("\r\n");
        ramfs_error_code(error)
    };
    // SAFETY: IF masked, single CPU; global overlay contract.
    match with_global_writable(|overlay| overlay.rename(src, dst)) {
        Ok(()) => {
            serial_write_str("AWEOS: [ramfs] rename src=");
            // SAFETY: path bytes validated printable ASCII by the copy.
            serial_write_str(unsafe { core::str::from_utf8_unchecked(src) });
            serial_write_str(" dst=");
            // SAFETY: path bytes validated printable ASCII by the copy.
            serial_write_str(unsafe { core::str::from_utf8_unchecked(dst) });
            serial_write_str("\r\n");
            ERR_OK
        }
        Err(error @ RamFsError::InvalidPath) => refuse("invalid path", error),
        Err(error @ RamFsError::ReadOnly) => refuse("read-only area", error),
        Err(error @ RamFsError::AlreadyExists) => refuse("destination exists", error),
        Err(error @ RamFsError::NotDirectory) => refuse("parent not a directory", error),
        Err(error) => refuse("not found", error),
    }
}

/// Public `Truncate` implementation: resize the writable file
/// behind a `Create` fd. A read-only descriptor is
/// `ERR_PERMISSION`; the length cap was shape-validated. Runs with
/// IF masked.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn dispatch_truncate(slot: usize, fd: u64, len: u64) -> u64 {
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};
    use crate::ramfs::{FileRef, with_global_writable};

    let position = (fd - FIRST_FD) as usize;
    // SAFETY: IF masked, single CPU; see dispatch_open.
    let table = unsafe { &mut *core::ptr::addr_of_mut!(OPEN_FILES[slot]) };
    let Some(open) = table[position] else {
        serial_write_str("AWEOS: [ramfs] truncate refused: fd not open slot=");
        serial_write_u64(slot as u64);
        serial_write_str(" fd=");
        serial_write_u64(fd);
        serial_write_str("\r\n");
        return ERR_INVALID_ARGUMENT;
    };
    let FileRef::Writable(index, generation) = open.file else {
        serial_write_str("AWEOS: [ramfs] truncate refused: read-only fd slot=");
        serial_write_u64(slot as u64);
        serial_write_str(" fd=");
        serial_write_u64(fd);
        serial_write_str("\r\n");
        return ERR_PERMISSION;
    };
    if !open.writable {
        serial_write_str("AWEOS: [ramfs] truncate refused: read-only fd slot=");
        serial_write_u64(slot as u64);
        serial_write_str(" fd=");
        serial_write_u64(fd);
        serial_write_str("\r\n");
        return ERR_PERMISSION;
    }
    // SAFETY: IF masked, single CPU; global overlay contract.
    match with_global_writable(|overlay| overlay.truncate(index, generation, len as usize)) {
        Ok(()) => {
            serial_write_str("AWEOS: [ramfs] truncate slot=");
            serial_write_u64(slot as u64);
            serial_write_str(" fd=");
            serial_write_u64(fd);
            serial_write_str(" len=");
            serial_write_u64(len);
            serial_write_str("\r\n");
            ERR_OK
        }
        Err(error) => {
            serial_write_str("AWEOS: [ramfs] truncate refused: stale fd slot=");
            serial_write_u64(slot as u64);
            serial_write_str(" fd=");
            serial_write_u64(fd);
            serial_write_str("\r\n");
            ramfs_error_code(error)
        }
    }
}

/// Public `Seek` implementation: reposition an open descriptor
/// (read-only or writable) against its current offset and the
/// file's real current size, returning the new offset. A bogus fd
/// or an out-of-range target is `ERR_INVALID_ARGUMENT` with the
/// offset unmoved; a stale (unlinked) writable descriptor is
/// `ERR_NOT_FOUND`, exactly like its reads. Runs with IF masked.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn dispatch_seek(slot: usize, fd: u64, delta: i64, whence: u64) -> u64 {
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};
    use crate::ramfs::{global_view, seek_offset};

    let position = (fd - FIRST_FD) as usize;
    // SAFETY: IF masked, single CPU; see dispatch_open.
    let table = unsafe { &mut *core::ptr::addr_of_mut!(OPEN_FILES[slot]) };
    let Some(open) = table[position] else {
        serial_write_str("AWEOS: [ramfs] seek refused: fd not open slot=");
        serial_write_u64(slot as u64);
        serial_write_str(" fd=");
        serial_write_u64(fd);
        serial_write_str("\r\n");
        return ERR_INVALID_ARGUMENT;
    };
    // SAFETY: IF masked, single CPU; global overlay contract.
    let size = match global_view().size_ref(open.file) {
        Ok(size) => size,
        Err(error) => {
            serial_write_str("AWEOS: [ramfs] seek refused: stale fd slot=");
            serial_write_u64(slot as u64);
            serial_write_str(" fd=");
            serial_write_u64(fd);
            serial_write_str("\r\n");
            return ramfs_error_code(error);
        }
    };
    match seek_offset(open.offset, size, delta, whence) {
        Ok(offset) => {
            table[position] = Some(OpenFile {
                file: open.file,
                offset,
                writable: open.writable,
            });
            serial_write_str("AWEOS: [ramfs] seek slot=");
            serial_write_u64(slot as u64);
            serial_write_str(" fd=");
            serial_write_u64(fd);
            serial_write_str(" offset=");
            serial_write_u64(offset as u64);
            serial_write_str("\r\n");
            offset as u64
        }
        Err(error) => {
            serial_write_str("AWEOS: [ramfs] seek refused: out of range slot=");
            serial_write_u64(slot as u64);
            serial_write_str(" fd=");
            serial_write_u64(fd);
            serial_write_str("\r\n");
            ramfs_error_code(error)
        }
    }
}

/// Validate that a `Stat`/`ReadDir` output struct destination is
/// mapped writable user memory in the caller; refuse (never write)
/// kernel/hole/read-only destinations.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn validate_out_writable(slot: usize, out: u64, bytes: u64, verb: &str) -> Result<(), u64> {
    use crate::arch::x86_64::serial_write_str;
    use crate::memory::x86_64::{current_cr3, process_cr3_slot};

    if current_cr3() != process_cr3_slot(slot) {
        serial_write_str("AWEOS: [ramfs] ");
        serial_write_str(verb);
        serial_write_str(" refused: not under process CR3\r\n");
        return Err(ERR_PERMISSION);
    }
    // SAFETY: IF masked, this slot's CR3 loaded (checked above), so
    // its tables are stable during the walk.
    if !unsafe { crate::memory::x86_64::process_user_range_writable_slot(slot, out, bytes) } {
        serial_write_str("AWEOS: [ramfs] ");
        serial_write_str(verb);
        serial_write_str(" refused: output not writable user memory\r\n");
        return Err(ERR_PERMISSION);
    }
    Ok(())
}

/// Public `Stat` implementation: resolve the path in the unified
/// ramfs view and write the 32-byte metadata struct to the
/// validated writable output. Runs with IF masked.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn dispatch_stat(slot: usize, path_ptr: u64, out: u64) -> u64 {
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};
    use crate::ramfs::{FileKind, MAX_PATH_LEN, RamFsError, global_view};

    if let Err(error) = validate_out_writable(slot, out, STAT_BYTES, "stat") {
        return error;
    }
    let mut path_buf = [0u8; MAX_PATH_LEN];
    // The root path "/" is one byte; copy_user_path accepts it and
    // the ramfs stat validates the directory grammar.
    let path_len = match copy_path_arg(slot, path_ptr, "stat", &mut path_buf) {
        Ok(len) => len,
        Err(error) => return error,
    };
    let path = &path_buf[..path_len];
    // SAFETY: IF masked, single CPU; global overlay contract.
    let stat = match global_view().stat(path) {
        Ok(stat) => stat,
        Err(error @ RamFsError::InvalidPath) => {
            return refuse_path("stat", "invalid path", path, error);
        }
        Err(error) => return refuse_path("stat", "not found", path, error),
    };
    let words = [
        stat.size as u64,
        stat.kind as u64,
        u64::from(stat.writable),
        stat.children as u64,
    ];
    // SAFETY: out..out+32 validated mapped writable user memory
    // above, 8-aligned by shape validation; IF masked, single CPU.
    unsafe {
        core::ptr::copy_nonoverlapping(words.as_ptr(), out as *mut u64, words.len());
    }
    serial_write_str("AWEOS: [ramfs] stat path=");
    // SAFETY: path bytes validated printable ASCII by the copy.
    serial_write_str(unsafe { core::str::from_utf8_unchecked(path) });
    serial_write_str(" size=");
    serial_write_u64(stat.size as u64);
    serial_write_str(if stat.kind == FileKind::Directory {
        " kind=directory"
    } else {
        " kind=file"
    });
    serial_write_str(" writable=");
    serial_write_u64(u64::from(stat.writable));
    serial_write_str(" children=");
    serial_write_u64(stat.children as u64);
    serial_write_str("\r\n");
    ERR_OK
}

/// Public `ReadDir` implementation: write the `index`-th immediate
/// child of the directory as the 96-byte entry struct to the
/// validated writable output. Past-the-end is `ERR_NOT_FOUND`.
/// Runs with IF masked.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn dispatch_readdir(slot: usize, dir_ptr: u64, index: u64, out: u64) -> u64 {
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};
    use crate::ramfs::{FileKind, MAX_PATH_LEN, RamFsError, global_view};

    if let Err(error) = validate_out_writable(slot, out, DIRENT_BYTES, "readdir") {
        return error;
    }
    let mut path_buf = [0u8; MAX_PATH_LEN];
    let path_len = match copy_path_arg(slot, dir_ptr, "readdir", &mut path_buf) {
        Ok(len) => len,
        Err(error) => return error,
    };
    let path = &path_buf[..path_len];
    // SAFETY: IF masked, single CPU; global overlay contract.
    let entry = match global_view().readdir(path, index as usize) {
        Ok(entry) => entry,
        Err(error @ RamFsError::InvalidPath) => {
            return refuse_path("readdir", "invalid path", path, error);
        }
        Err(error @ RamFsError::NotDirectory) => {
            return refuse_path("readdir", "not a directory", path, error);
        }
        Err(error) => return refuse_path("readdir", "not found", path, error),
    };
    let mut struct_buf = [0u8; DIRENT_BYTES as usize];
    struct_buf[..entry.name().len()].copy_from_slice(entry.name());
    let words = [
        entry.size as u64,
        entry.kind as u64,
        u64::from(entry.writable),
        entry.name().len() as u64,
    ];
    for (offset, word) in words.iter().enumerate() {
        struct_buf[64 + offset * 8..64 + offset * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    // SAFETY: out..out+96 validated mapped writable user memory
    // above, 8-aligned by shape validation; IF masked, single CPU.
    unsafe {
        core::ptr::copy_nonoverlapping(struct_buf.as_ptr(), out as *mut u8, struct_buf.len());
    }
    serial_write_str("AWEOS: [ramfs] readdir dir=");
    // SAFETY: path bytes validated printable ASCII by the copy.
    serial_write_str(unsafe { core::str::from_utf8_unchecked(path) });
    serial_write_str(" index=");
    serial_write_u64(index);
    serial_write_str(" name=");
    // SAFETY: entry names come from validated ramfs paths (ASCII).
    serial_write_str(unsafe { core::str::from_utf8_unchecked(entry.name()) });
    serial_write_str(" size=");
    serial_write_u64(entry.size as u64);
    serial_write_str(if entry.kind == FileKind::Directory {
        " kind=directory"
    } else {
        " kind=file"
    });
    serial_write_str(" writable=");
    serial_write_u64(u64::from(entry.writable));
    serial_write_str("\r\n");
    ERR_OK
}

/// Public `Yield` implementation: wait out at least one scheduler
/// quantum with interrupts enabled, so the timer round-robin
/// dispatches the other process and the kernel threads before this
/// process writes again. The caller stays Runnable (there is no
/// blocked state yet) and parks in `hlt` on its own per-slot syscall
/// stack; when the timer switches away and back, the saved frame
/// resumes this loop. Interrupts are masked again before returning,
/// restoring the entry stub's IF-masked invariant for SYSRET.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn dispatch_yield(slot: usize) -> u64 {
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};
    use crate::scheduler::preemptive;

    // SAFETY: IF masked on entry, single CPU.
    let count = unsafe {
        RING3_YIELD_CALLS[slot] += 1;
        RING3_YIELD_CALLS[slot]
    };
    serial_write_str("AWEOS: [ring3] yield slot=");
    serial_write_u64(slot as u64);
    serial_write_str(" count=");
    serial_write_u64(count);
    serial_write_str(" (waiting out a scheduler quantum)\r\n");

    let target = preemptive::ticks().wrapping_add(YIELD_TICKS);
    // Signed wrapping difference: correct even across a tick-counter
    // wrap, as long as the wait is far below 2^63 ticks.
    while target.wrapping_sub(preemptive::ticks()) as i64 > 0 {
        // SAFETY: enabling interrupts inside the syscall is the
        // point of Yield; this process's frame/stack are its own
        // (per-slot syscall stack), and the scheduler saves/restores
        // the full frame + CR3 across switches. `hlt` wakes on the
        // next IRQ; the loop re-checks the tick target. The asm
        // deliberately has no `nomem`: the IRQ handler and scheduler
        // mutate memory (the tick counter) while we wait, and a
        // `nomem` hlt lets the compiler hoist the tick load out of
        // the loop and wait forever on a cached value (observed in
        // QEMU: yield spun with a frozen tick while heartbeat
        // advanced).
        unsafe {
            crate::arch::x86_64::boot::enable_interrupts();
            core::arch::asm!("hlt", options(nostack, preserves_flags));
            crate::arch::x86_64::boot::disable_interrupts();
        }
    }
    serial_write_str("AWEOS: [ring3] yield return slot=");
    serial_write_u64(slot as u64);
    serial_write_str("\r\n");
    ERR_OK
}

/// Cell syscall handler: bootstrap handshake plus the public ABI
/// syscalls (`Yield`, `Exit`, `Spawn`, `Read`, `Write`, `Wait`,
/// `Open`, `Close`, `SpawnPath`, `Stat`, `ReadDir`, `Create`,
/// `Unlink`, `Truncate`, `Seek`, `Mkdir`, `Rmdir`, `Rename`) for
/// the two
/// per-process-CR3 cells. The calling slot is derived from the
/// loaded CR3 — never from a user argument — and a syscall from an
/// unknown root is refused. Sensitive syscalls are additionally
/// gated by the calling slot's installed [`ProcessCaps`]
/// ([`cell_dispatch_authorized`]): without the capability the call
/// is `ERR_PERMISSION` before any handler runs. Runs on the
/// caller's per-slot syscall kernel stack with IF masked by FMASK
/// (except inside `Yield`, which deliberately re-enables it), so
/// serial lines cannot interleave.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
#[unsafe(no_mangle)]
pub extern "C" fn awe_syscall_dispatch_entry(number: u64, arg0: u64, arg1: u64, arg2: u64) -> u64 {
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};

    let Some(slot) =
        crate::memory::x86_64::process_slot_of_cr3(crate::memory::x86_64::current_cr3())
    else {
        serial_write_str("AWEOS: [ring3] syscall refused: unknown process CR3 number=");
        serial_write_u64(number);
        serial_write_str("\r\n");
        return ERR_PERMISSION;
    };

    // Capability gate first (inside cell_dispatch_authorized): a
    // denied sensitive syscall is ERR_PERMISSION with no handler
    // run and no side effect; the refusal is logged below like
    // every other refused syscall.
    match cell_dispatch_authorized(slot_caps(slot), number, [arg0, arg1, arg2]) {
        CellAction::Return(ERR_OK) => {
            // HELLO with argument == user CS: the payload read its own
            // CS in Ring 3 and passed it in RDI, so this line is the
            // serial evidence that CPL3 code executed and trapped here.
            serial_write_str("AWEOS: [ring3] SYSCALL hello from CPL3 cs=");
            serial_write_u64(arg0);
            serial_write_str(" (user CS selector), returning to Ring 3 via SYSRET\r\n");
            ERR_OK
        }
        CellAction::Return(result) => {
            serial_write_str("AWEOS: [ring3] syscall refused number=");
            serial_write_u64(number);
            serial_write_str(" result=");
            serial_write_u64(result);
            serial_write_str("\r\n");
            result
        }
        CellAction::Write { fd, buf, len } => dispatch_write(slot, fd, buf, len),
        CellAction::Open { path } => dispatch_open(slot, path),
        CellAction::Read { fd, buf, len } => dispatch_read(slot, fd, buf, len),
        CellAction::Close { fd } => dispatch_close(slot, fd),
        CellAction::Stat { path, out } => dispatch_stat(slot, path, out),
        CellAction::ReadDir { dir, index, out } => dispatch_readdir(slot, dir, index, out),
        CellAction::Create { path } => dispatch_create(slot, path),
        CellAction::Unlink { path } => dispatch_unlink(slot, path),
        CellAction::Truncate { fd, len } => dispatch_truncate(slot, fd, len),
        CellAction::Seek { fd, delta, whence } => dispatch_seek(slot, fd, delta, whence),
        CellAction::Mkdir { path } => dispatch_mkdir(slot, path),
        CellAction::Rmdir { path } => dispatch_rmdir(slot, path),
        CellAction::Rename { src, dst } => dispatch_rename(slot, src, dst),
        CellAction::SpawnPath { path, argv, argc } => {
            // SAFETY: IF masked, single CPU; handler registered once
            // by the cell thread before spawn is enabled.
            let handler = unsafe { SPAWN_PATH_HANDLER };
            match handler {
                Some(handler) => handler(path, argv, argc, slot),
                None => {
                    serial_write_str(
                        "AWEOS: [spawn] refused: no spawn-path handler registered\r\n",
                    );
                    ERR_NOT_IMPLEMENTED
                }
            }
        }
        CellAction::Yield => dispatch_yield(slot),
        CellAction::Wait { pid, status_ptr } => {
            // SAFETY: IF masked, single CPU; handler registered once
            // by the cell thread before spawn is enabled. The handler
            // may block (interrupts enabled) like Yield, on this
            // slot's own syscall stack, and restores IF masked.
            let handler = unsafe { WAIT_HANDLER };
            match handler {
                Some(handler) => handler(pid, status_ptr, slot),
                None => {
                    serial_write_str("AWEOS: [wait] refused: no wait handler registered\r\n");
                    ERR_NOT_IMPLEMENTED
                }
            }
        }
        CellAction::Spawn { image, argv, argc } => {
            // SAFETY: IF masked, single CPU; handler registered once
            // by the cell thread before spawn is enabled.
            let handler = unsafe { SPAWN_HANDLER };
            match handler {
                Some(handler) => handler(image, argv, argc, slot),
                None => {
                    serial_write_str("AWEOS: [spawn] refused: no spawn handler registered\r\n");
                    ERR_NOT_IMPLEMENTED
                }
            }
        }
        CellAction::Exit { success, status } => {
            // SAFETY: IF masked, single CPU; continuation reads this.
            unsafe {
                RING3_EXIT_RESULT[slot] = if success { 1 } else { 2 };
                RING3_EXIT_STATUS[slot] = status;
            }
            if number == Syscall::Exit as u64 {
                serial_write_str("AWEOS: [ring3] public exit slot=");
                serial_write_u64(slot as u64);
                serial_write_str(" status=");
                serial_write_u64(status);
                serial_write_str(" write_calls=");
                serial_write_u64(ring3_write_stats(slot).0);
                serial_write_str(" write_bytes=");
                serial_write_u64(ring3_write_stats(slot).1);
                serial_write_str(", leaving Ring 3 for kernel reap\r\n");
            } else if success {
                serial_write_str(
                    "AWEOS: [ring3] SYSCALL exit: user stack proof ok, leaving Ring 3\r\n",
                );
            } else {
                serial_write_str("AWEOS: [ring3] SYSCALL exit: FAILURE reported by cell\r\n");
            }
            RING3_EXIT_SENTINEL
        }
    }
}

/// Validate, then configure the x86_64 MSRs for SYSCALL/SYSRET fast entry.
///
/// On validation failure no MSR is touched and the caller must not enter
/// Ring 3. On non-bare-metal targets only validation runs (host tests).
///
/// # Safety
/// `handler_address` must be the real syscall entry stub, the selectors
/// must name the loaded GDT's kernel/user descriptors, and a validated
/// kernel stack top must be installed before Ring 3 can execute SYSCALL.
pub unsafe fn init_msr_syscall(
    syscall_handler_address: u64,
    kernel_cs: u16,
    user_cs: u16,
    user_ss: u16,
) -> Result<SyscallMsrConfig, SyscallConfigError> {
    let config = validate_syscall_msr_config(syscall_handler_address, kernel_cs, user_cs, user_ss)?;
    #[cfg(all(target_arch = "x86_64", target_os = "none"))]
    unsafe {
        use crate::arch::x86_64::{read_msr, write_msr};
        // Enable SCE (System Call Extension) in EFER, preserving LME.
        // Also enable NXE when CPUID advertises NX (leaf 0x80000001
        // EDX.20): the Ring 3 stack leaf carries the NX bit, which is a
        // reserved-bit fault while NXE is clear. Existing entries have
        // NX=0, so enabling NXE changes nothing for kernel pages.
        let mut efer = read_msr(IA32_EFER_MSR) | 1;
        let max_ext = core::arch::x86_64::__cpuid(0x8000_0000).eax;
        if max_ext >= 0x8000_0001 && core::arch::x86_64::__cpuid(0x8000_0001).edx & (1 << 20) != 0 {
            efer |= 1 << 11;
        }
        write_msr(IA32_EFER_MSR, efer);
        write_msr(IA32_STAR_MSR, config.star);
        // LSTAR is the SYSCALL target RIP. This write was missing: STAR
        // and FMASK were armed while LSTAR kept its reset value, so the
        // first SYSCALL from Ring 3 would have jumped to address 0.
        write_msr(IA32_LSTAR_MSR, config.lstar);
        write_msr(IA32_FMASK_MSR, config.fmask);
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arch::x86_64::gdt::{KERNEL_CODE_SELECTOR, USER_CODE_SELECTOR, USER_DATA_SELECTOR};

    const HANDLER: u64 = 0xffff_8000_0010_0000;

    #[test]
    fn current_gdt_layout_validates_and_derives_star() {
        let config = validate_syscall_msr_config(
            HANDLER,
            KERNEL_CODE_SELECTOR,
            USER_CODE_SELECTOR,
            USER_DATA_SELECTOR,
        )
        .expect("shipped GDT layout must be syscall-ready");
        // SYSCALL: CS=0x08, SS=0x10. SYSRET base 0x13: SS=0x1b, CS=0x23.
        assert_eq!(config.star, (0x13u64 << 48) | (0x08u64 << 32));
        assert_eq!(config.lstar, HANDLER);
        // TF | IF | DF | AC masked on entry.
        assert_eq!(config.fmask, 0x4_0700);
    }

    #[test]
    fn invalid_handler_fails_closed() {
        for handler in [0, 0x0000_8000_0000_0000, 0xffff_7fff_ffff_fff0] {
            assert_eq!(
                validate_syscall_msr_config(
                    handler,
                    KERNEL_CODE_SELECTOR,
                    USER_CODE_SELECTOR,
                    USER_DATA_SELECTOR
                ),
                Err(SyscallConfigError::InvalidHandlerAddress)
            );
        }
    }

    #[test]
    fn invalid_kernel_selector_fails_closed() {
        for kernel_cs in [0x0000u16, 0x000b, 0x000c, 0x0003] {
            assert_eq!(
                validate_syscall_msr_config(
                    HANDLER,
                    kernel_cs,
                    USER_CODE_SELECTOR,
                    USER_DATA_SELECTOR
                ),
                Err(SyscallConfigError::InvalidKernelSelector),
                "kernel_cs={kernel_cs:#x}"
            );
        }
    }

    #[test]
    fn invalid_user_selectors_fail_closed() {
        // RPL 0 user selectors, LDT selector, SS not directly below CS,
        // and CS too low for a non-null SYSRET base.
        for (user_cs, user_ss) in [
            (0x20u16, 0x18u16),
            (0x27, 0x1f),
            (0x23, 0x13),
            (0x23, 0x23),
            (0x0b, 0x03),
        ] {
            assert_eq!(
                validate_syscall_msr_config(HANDLER, KERNEL_CODE_SELECTOR, user_cs, user_ss),
                Err(SyscallConfigError::InvalidUserSelectors),
                "user_cs={user_cs:#x} user_ss={user_ss:#x}"
            );
        }
    }

    #[test]
    fn kernel_stack_top_validation_fails_closed() {
        assert_eq!(
            validate_kernel_stack_top(0x0000_0000_0090_0000),
            Ok(0x90_0000)
        );
        for top in [0, 0x9001, 0x0000_8000_0000_0000] {
            assert_eq!(
                validate_kernel_stack_top(top),
                Err(SyscallConfigError::InvalidKernelStackTop)
            );
        }
    }

    #[test]
    fn cell_dispatch_write_exit_and_fail_closed() {
        // HELLO only succeeds with the real user CS selector as proof
        // the caller ran at CPL3; the literal must match the GDT.
        assert_eq!(USER_CODE_SELECTOR, 0x23);
        assert_eq!(
            bootstrap_dispatch(BOOTSTRAP_HELLO_SYSCALL, USER_CODE_SELECTOR as u64),
            CellAction::Return(ERR_OK)
        );
        for arg in [0, KERNEL_CODE_SELECTOR as u64, 0x1b] {
            assert_eq!(
                bootstrap_dispatch(BOOTSTRAP_HELLO_SYSCALL, arg),
                CellAction::Return(ERR_PERMISSION)
            );
        }
        // Bootstrap EXIT succeeds only with the stack-proof magic.
        assert_eq!(
            bootstrap_dispatch(BOOTSTRAP_EXIT_SYSCALL, RING3_STACK_PROOF),
            CellAction::Exit {
                success: true,
                status: 0
            }
        );
        assert_eq!(
            bootstrap_dispatch(BOOTSTRAP_EXIT_SYSCALL, 0),
            CellAction::Exit {
                success: false,
                status: 1
            }
        );
        assert_eq!(
            bootstrap_dispatch(BOOTSTRAP_FAIL_SYSCALL, 7),
            CellAction::Exit {
                success: false,
                status: 7
            }
        );
        // Public Exit: status 0 is clean, anything else is failure.
        assert_eq!(
            cell_dispatch(Syscall::Exit as u64, [0, 0, 0]),
            CellAction::Exit {
                success: true,
                status: 0
            }
        );
        assert_eq!(
            cell_dispatch(Syscall::Exit as u64, [3, 0, 0]),
            CellAction::Exit {
                success: false,
                status: 3
            }
        );
        // Public Write: valid fd + in-window buffer is dispatched.
        assert_eq!(
            CELL_USER_WINDOW_BASE,
            crate::memory::x86_64::USER_WINDOW_BASE
        );
        assert_eq!(CELL_USER_WINDOW_END, crate::memory::x86_64::USER_WINDOW_END);
        assert_eq!(
            cell_dispatch(Syscall::Write as u64, [1, CELL_USER_WINDOW_BASE, 32]),
            CellAction::Write {
                fd: 1,
                buf: CELL_USER_WINDOW_BASE,
                len: 32
            }
        );
        // Bad fd and oversized length are invalid arguments.
        for args in [
            [0, CELL_USER_WINDOW_BASE, 1],
            [9, CELL_USER_WINDOW_BASE, 1],
            [1, CELL_USER_WINDOW_BASE, MAX_WRITE_BYTES + 1],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::Write as u64, args),
                CellAction::Return(ERR_INVALID_ARGUMENT),
                "args={args:?}"
            );
        }
        // Kernel / out-of-window / wrapping buffers are refused with
        // ERR_PERMISSION and never dereferenced.
        for args in [
            [1, 0x10_0000, 8],
            [1, 0, 8],
            [1, CELL_USER_WINDOW_END, 1],
            [1, CELL_USER_WINDOW_END - 4, 8],
            [1, u64::MAX - 3, 8],
            [1, CELL_USER_WINDOW_BASE - 1, 1],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::Write as u64, args),
                CellAction::Return(ERR_PERMISSION),
                "args={args:?}"
            );
        }
        // Yield: only with all reserved arguments zero.
        assert_eq!(
            cell_dispatch(Syscall::Yield as u64, [0, 0, 0]),
            CellAction::Yield
        );
        for args in [[1, 0, 0], [0, 1, 0], [0, 0, 1]] {
            assert_eq!(
                cell_dispatch(Syscall::Yield as u64, args),
                CellAction::Return(ERR_INVALID_ARGUMENT),
                "args={args:?}"
            );
        }
        // Spawn: registered image + in-window aligned argv array.
        assert_eq!(
            cell_dispatch(
                Syscall::Spawn as u64,
                [SPAWN_IMAGE_CHILD, CELL_USER_WINDOW_BASE + 0x2000, 3]
            ),
            CellAction::Spawn {
                image: SPAWN_IMAGE_CHILD,
                argv: CELL_USER_WINDOW_BASE + 0x2000,
                argc: 3
            }
        );
        // Unknown image is NOT_FOUND, whatever the other args are.
        for image in [0, 2, 99, u64::MAX] {
            assert_eq!(
                cell_dispatch(Syscall::Spawn as u64, [image, CELL_USER_WINDOW_BASE, 1]),
                CellAction::Return(ERR_NOT_FOUND),
                "image={image}"
            );
        }
        // argc bounds and argv alignment are invalid arguments.
        for args in [
            [SPAWN_IMAGE_CHILD, CELL_USER_WINDOW_BASE, 0],
            [SPAWN_IMAGE_CHILD, CELL_USER_WINDOW_BASE, MAX_ARGC + 1],
            [SPAWN_IMAGE_CHILD, CELL_USER_WINDOW_BASE + 4, 1],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::Spawn as u64, args),
                CellAction::Return(ERR_INVALID_ARGUMENT),
                "args={args:?}"
            );
        }
        // Kernel / out-of-window / wrapping argv arrays are refused
        // with ERR_PERMISSION and never dereferenced.
        for args in [
            [SPAWN_IMAGE_CHILD, 0x10_0000, 1],
            [SPAWN_IMAGE_CHILD, 0, 1],
            [SPAWN_IMAGE_CHILD, CELL_USER_WINDOW_END - 8, 2],
            [SPAWN_IMAGE_CHILD, CELL_USER_WINDOW_END, 1],
            [SPAWN_IMAGE_CHILD, u64::MAX - 7, 1],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::Spawn as u64, args),
                CellAction::Return(ERR_PERMISSION),
                "args={args:?}"
            );
        }
        // PIDs never alias the small ERR_* codes.
        const {
            assert!(PARENT_PID > ERR_NOT_IMPLEMENTED && FIRST_CHILD_PID > ERR_NOT_IMPLEMENTED);
        }
        assert_ne!(PARENT_PID, FIRST_CHILD_PID);
        assert_eq!(CHILD_PID, FIRST_CHILD_PID);
        // Wait: a pid + aligned in-window status word is dispatched.
        assert_eq!(
            cell_dispatch(
                Syscall::Wait as u64,
                [FIRST_CHILD_PID, CELL_USER_WINDOW_BASE + 0x2000, 0]
            ),
            CellAction::Wait {
                pid: FIRST_CHILD_PID,
                status_ptr: CELL_USER_WINDOW_BASE + 0x2000
            }
        );
        // Zero pid, non-zero reserved, unaligned status: invalid.
        for args in [
            [0, CELL_USER_WINDOW_BASE, 0],
            [FIRST_CHILD_PID, CELL_USER_WINDOW_BASE, 1],
            [FIRST_CHILD_PID, CELL_USER_WINDOW_BASE + 4, 0],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::Wait as u64, args),
                CellAction::Return(ERR_INVALID_ARGUMENT),
                "args={args:?}"
            );
        }
        // Kernel / out-of-window / wrapping status words are refused
        // with ERR_PERMISSION and never written.
        for args in [
            [FIRST_CHILD_PID, 0x10_0000, 0],
            [FIRST_CHILD_PID, 0, 0],
            [FIRST_CHILD_PID, CELL_USER_WINDOW_BASE - 8, 0],
            [FIRST_CHILD_PID, CELL_USER_WINDOW_END, 0],
            [FIRST_CHILD_PID, u64::MAX - 7, 0],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::Wait as u64, args),
                CellAction::Return(ERR_PERMISSION),
                "args={args:?}"
            );
        }
        // Open: in-window path pointer, reserved args zero.
        assert_eq!(
            cell_dispatch(Syscall::Open as u64, [CELL_USER_WINDOW_BASE + 0x2000, 0, 0]),
            CellAction::Open {
                path: CELL_USER_WINDOW_BASE + 0x2000
            }
        );
        for args in [[CELL_USER_WINDOW_BASE, 1, 0], [CELL_USER_WINDOW_BASE, 0, 1]] {
            assert_eq!(
                cell_dispatch(Syscall::Open as u64, args),
                CellAction::Return(ERR_INVALID_ARGUMENT),
                "args={args:?}"
            );
        }
        // Kernel / out-of-window path pointers are refused with
        // ERR_PERMISSION and never dereferenced.
        for path in [
            0,
            0x10_0000,
            CELL_USER_WINDOW_BASE - 1,
            CELL_USER_WINDOW_END,
        ] {
            assert_eq!(
                cell_dispatch(Syscall::Open as u64, [path, 0, 0]),
                CellAction::Return(ERR_PERMISSION),
                "path={path:#x}"
            );
        }
        // Read: openable fd + in-window buffer within the cap.
        assert_eq!(
            cell_dispatch(
                Syscall::Read as u64,
                [FIRST_FD, CELL_USER_WINDOW_BASE + 0x2000, 64]
            ),
            CellAction::Read {
                fd: FIRST_FD,
                buf: CELL_USER_WINDOW_BASE + 0x2000,
                len: 64
            }
        );
        assert_eq!(
            cell_dispatch(
                Syscall::Read as u64,
                [
                    FIRST_FD + MAX_OPEN_FILES as u64 - 1,
                    CELL_USER_WINDOW_BASE,
                    MAX_READ_BYTES
                ]
            ),
            CellAction::Read {
                fd: FIRST_FD + MAX_OPEN_FILES as u64 - 1,
                buf: CELL_USER_WINDOW_BASE,
                len: MAX_READ_BYTES
            }
        );
        // Reserved/console/bogus fds and oversized lengths are invalid.
        for args in [
            [0, CELL_USER_WINDOW_BASE, 1],
            [1, CELL_USER_WINDOW_BASE, 1],
            [2, CELL_USER_WINDOW_BASE, 1],
            [FIRST_FD + MAX_OPEN_FILES as u64, CELL_USER_WINDOW_BASE, 1],
            [99, CELL_USER_WINDOW_BASE, 1],
            [FIRST_FD, CELL_USER_WINDOW_BASE, MAX_READ_BYTES + 1],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::Read as u64, args),
                CellAction::Return(ERR_INVALID_ARGUMENT),
                "args={args:?}"
            );
        }
        // Kernel / out-of-window / wrapping read destinations are
        // refused with ERR_PERMISSION and never written.
        for args in [
            [FIRST_FD, 0x10_0000, 8],
            [FIRST_FD, 0, 8],
            [FIRST_FD, CELL_USER_WINDOW_END, 1],
            [FIRST_FD, CELL_USER_WINDOW_END - 4, 8],
            [FIRST_FD, u64::MAX - 3, 8],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::Read as u64, args),
                CellAction::Return(ERR_PERMISSION),
                "args={args:?}"
            );
        }
        // Close: openable fd, reserved args zero.
        assert_eq!(
            cell_dispatch(Syscall::Close as u64, [FIRST_FD, 0, 0]),
            CellAction::Close { fd: FIRST_FD }
        );
        for args in [
            [0, 0, 0],
            [1, 0, 0],
            [99, 0, 0],
            [FIRST_FD, 1, 0],
            [FIRST_FD, 0, 1],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::Close as u64, args),
                CellAction::Return(ERR_INVALID_ARGUMENT),
                "args={args:?}"
            );
        }
        // SpawnPath: in-window path + argv shape like Spawn.
        assert_eq!(
            cell_dispatch(
                Syscall::SpawnPath as u64,
                [
                    CELL_USER_WINDOW_BASE + 0x1000,
                    CELL_USER_WINDOW_BASE + 0x2000,
                    2
                ]
            ),
            CellAction::SpawnPath {
                path: CELL_USER_WINDOW_BASE + 0x1000,
                argv: CELL_USER_WINDOW_BASE + 0x2000,
                argc: 2
            }
        );
        for args in [
            [CELL_USER_WINDOW_BASE, CELL_USER_WINDOW_BASE, 0],
            [CELL_USER_WINDOW_BASE, CELL_USER_WINDOW_BASE, MAX_ARGC + 1],
            [CELL_USER_WINDOW_BASE, CELL_USER_WINDOW_BASE + 4, 1],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::SpawnPath as u64, args),
                CellAction::Return(ERR_INVALID_ARGUMENT),
                "args={args:?}"
            );
        }
        for args in [
            [0x10_0000, CELL_USER_WINDOW_BASE, 1],
            [0, CELL_USER_WINDOW_BASE, 1],
            [CELL_USER_WINDOW_END, CELL_USER_WINDOW_BASE, 1],
            [CELL_USER_WINDOW_BASE, 0x10_0000, 1],
            [CELL_USER_WINDOW_BASE, CELL_USER_WINDOW_END - 8, 2],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::SpawnPath as u64, args),
                CellAction::Return(ERR_PERMISSION),
                "args={args:?}"
            );
        }
        // Every other known ABI number still fails closed.
        for number in [
            Syscall::IpcSend,
            Syscall::IpcRecv,
            Syscall::Map,
            Syscall::Unmap,
        ] {
            assert_eq!(
                cell_dispatch(number as u64, [0; 3]),
                CellAction::Return(ERR_NOT_IMPLEMENTED),
                "{number:?}"
            );
        }
        // Stat: in-window path + aligned in-window output struct.
        assert_eq!(
            cell_dispatch(
                Syscall::Stat as u64,
                [
                    CELL_USER_WINDOW_BASE + 0x1000,
                    CELL_USER_WINDOW_BASE + 0x2000,
                    0
                ]
            ),
            CellAction::Stat {
                path: CELL_USER_WINDOW_BASE + 0x1000,
                out: CELL_USER_WINDOW_BASE + 0x2000
            }
        );
        for args in [
            [CELL_USER_WINDOW_BASE, CELL_USER_WINDOW_BASE, 1],
            [CELL_USER_WINDOW_BASE, CELL_USER_WINDOW_BASE + 4, 0],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::Stat as u64, args),
                CellAction::Return(ERR_INVALID_ARGUMENT),
                "args={args:?}"
            );
        }
        // Kernel / out-of-window / wrapping stat paths and outputs
        // are refused with ERR_PERMISSION and never dereferenced.
        for args in [
            [0x10_0000, CELL_USER_WINDOW_BASE, 0],
            [CELL_USER_WINDOW_BASE, 0x10_0000, 0],
            [CELL_USER_WINDOW_BASE, CELL_USER_WINDOW_END - 16, 0],
            [CELL_USER_WINDOW_BASE, u64::MAX - 7, 0],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::Stat as u64, args),
                CellAction::Return(ERR_PERMISSION),
                "args={args:?}"
            );
        }
        // ReadDir: in-window dir + bounded index + output struct.
        assert_eq!(
            cell_dispatch(
                Syscall::ReadDir as u64,
                [
                    CELL_USER_WINDOW_BASE + 0x1000,
                    3,
                    CELL_USER_WINDOW_BASE + 0x2000
                ]
            ),
            CellAction::ReadDir {
                dir: CELL_USER_WINDOW_BASE + 0x1000,
                index: 3,
                out: CELL_USER_WINDOW_BASE + 0x2000
            }
        );
        for args in [
            [
                CELL_USER_WINDOW_BASE,
                MAX_READDIR_INDEX + 1,
                CELL_USER_WINDOW_BASE,
            ],
            [CELL_USER_WINDOW_BASE, 0, CELL_USER_WINDOW_BASE + 4],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::ReadDir as u64, args),
                CellAction::Return(ERR_INVALID_ARGUMENT),
                "args={args:?}"
            );
        }
        for args in [
            [0x10_0000, 0, CELL_USER_WINDOW_BASE],
            [CELL_USER_WINDOW_BASE, 0, 0x10_0000],
            [CELL_USER_WINDOW_BASE, 0, CELL_USER_WINDOW_END - 64],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::ReadDir as u64, args),
                CellAction::Return(ERR_PERMISSION),
                "args={args:?}"
            );
        }
        // Create/Unlink: same shape as Open.
        assert_eq!(
            cell_dispatch(
                Syscall::Create as u64,
                [CELL_USER_WINDOW_BASE + 0x1000, 0, 0]
            ),
            CellAction::Create {
                path: CELL_USER_WINDOW_BASE + 0x1000
            }
        );
        assert_eq!(
            cell_dispatch(
                Syscall::Unlink as u64,
                [CELL_USER_WINDOW_BASE + 0x1000, 0, 0]
            ),
            CellAction::Unlink {
                path: CELL_USER_WINDOW_BASE + 0x1000
            }
        );
        for number in [
            Syscall::Create,
            Syscall::Unlink,
            Syscall::Mkdir,
            Syscall::Rmdir,
        ] {
            assert_eq!(
                cell_dispatch(number as u64, [CELL_USER_WINDOW_BASE, 1, 0]),
                CellAction::Return(ERR_INVALID_ARGUMENT)
            );
            assert_eq!(
                cell_dispatch(number as u64, [0x10_0000, 0, 0]),
                CellAction::Return(ERR_PERMISSION)
            );
        }
        assert_eq!(
            cell_dispatch(
                Syscall::Mkdir as u64,
                [CELL_USER_WINDOW_BASE + 0x1000, 0, 0]
            ),
            CellAction::Mkdir {
                path: CELL_USER_WINDOW_BASE + 0x1000
            }
        );
        assert_eq!(
            cell_dispatch(
                Syscall::Rmdir as u64,
                [CELL_USER_WINDOW_BASE + 0x1000, 0, 0]
            ),
            CellAction::Rmdir {
                path: CELL_USER_WINDOW_BASE + 0x1000
            }
        );
        // Rename: two in-window path pointers, reserved zero.
        assert_eq!(
            cell_dispatch(
                Syscall::Rename as u64,
                [
                    CELL_USER_WINDOW_BASE + 0x1000,
                    CELL_USER_WINDOW_BASE + 0x2000,
                    0
                ]
            ),
            CellAction::Rename {
                src: CELL_USER_WINDOW_BASE + 0x1000,
                dst: CELL_USER_WINDOW_BASE + 0x2000
            }
        );
        assert_eq!(
            cell_dispatch(
                Syscall::Rename as u64,
                [CELL_USER_WINDOW_BASE, CELL_USER_WINDOW_BASE, 1]
            ),
            CellAction::Return(ERR_INVALID_ARGUMENT)
        );
        for args in [
            [0x10_0000, CELL_USER_WINDOW_BASE, 0],
            [CELL_USER_WINDOW_BASE, 0x10_0000, 0],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::Rename as u64, args),
                CellAction::Return(ERR_PERMISSION),
                "args={args:?}"
            );
        }
        // Truncate: openable fd + in-cap length; past the cap is
        // ERR_NO_MEMORY, bogus fd/reserved are invalid.
        assert_eq!(
            cell_dispatch(Syscall::Truncate as u64, [FIRST_FD, 128, 0]),
            CellAction::Truncate {
                fd: FIRST_FD,
                len: 128
            }
        );
        assert_eq!(
            cell_dispatch(
                Syscall::Truncate as u64,
                [
                    FIRST_FD,
                    crate::ramfs::MAX_WRITABLE_FILE_BYTES as u64 + 1,
                    0
                ]
            ),
            CellAction::Return(ERR_NO_MEMORY)
        );
        for args in [[0, 0, 0], [1, 0, 0], [99, 0, 0], [FIRST_FD, 0, 1]] {
            assert_eq!(
                cell_dispatch(Syscall::Truncate as u64, args),
                CellAction::Return(ERR_INVALID_ARGUMENT),
                "args={args:?}"
            );
        }
        // Write to a file fd in the openable range is dispatched
        // (whether it is open/writable is the handler's lookup);
        // reserved fds 0/2 stay invalid.
        assert_eq!(
            cell_dispatch(
                Syscall::Write as u64,
                [FIRST_FD, CELL_USER_WINDOW_BASE + 0x2000, 16]
            ),
            CellAction::Write {
                fd: FIRST_FD,
                buf: CELL_USER_WINDOW_BASE + 0x2000,
                len: 16
            }
        );
        for fd in [0, 2, FIRST_FD + MAX_OPEN_FILES as u64] {
            assert_eq!(
                cell_dispatch(Syscall::Write as u64, [fd, CELL_USER_WINDOW_BASE, 1]),
                CellAction::Return(ERR_INVALID_ARGUMENT),
                "fd={fd}"
            );
        }
        // Seek: openable fd + known whence; delta is signed bits.
        assert_eq!(
            cell_dispatch(Syscall::Seek as u64, [FIRST_FD, (-4i64) as u64, SEEK_CUR]),
            CellAction::Seek {
                fd: FIRST_FD,
                delta: -4,
                whence: SEEK_CUR
            }
        );
        assert_eq!(
            cell_dispatch(Syscall::Seek as u64, [FIRST_FD, 0, SEEK_END]),
            CellAction::Seek {
                fd: FIRST_FD,
                delta: 0,
                whence: SEEK_END
            }
        );
        for args in [
            [0, 0, SEEK_SET],
            [1, 0, SEEK_SET],
            [99, 0, SEEK_SET],
            [FIRST_FD, 0, 3],
        ] {
            assert_eq!(
                cell_dispatch(Syscall::Seek as u64, args),
                CellAction::Return(ERR_INVALID_ARGUMENT),
                "args={args:?}"
            );
        }
        assert_eq!(
            cell_dispatch(22, [0; 3]),
            CellAction::Return(ERR_INVALID_ARGUMENT)
        );
        assert_eq!(
            cell_dispatch(u64::MAX, [0; 3]),
            CellAction::Return(ERR_INVALID_ARGUMENT)
        );
    }

    #[test]
    fn user_fault_reap_decision_fails_closed() {
        // CPL3 write to a supervisor kernel page: P|W|U, user CS.
        assert!(user_fault_reapable(
            0x07,
            USER_CODE_SELECTOR as u64,
            0x10_0000
        ));
        // CPL3 fault inside its own window (RO text write P|W|U, or
        // hole dereference U only): the loaded program dies, the
        // kernel reaps it — equally reapable.
        assert!(user_fault_reapable(
            0x07,
            USER_CODE_SELECTOR as u64,
            CELL_USER_WINDOW_BASE
        ));
        assert!(user_fault_reapable(
            0x04,
            USER_CODE_SELECTOR as u64,
            CELL_USER_WINDOW_BASE + 0x8000
        ));
        // Supervisor fault or kernel CS: never reapable through this
        // path (generic handler keeps control).
        assert!(!user_fault_reapable(
            0x03,
            USER_CODE_SELECTOR as u64,
            0x10_0000
        ));
        assert!(!user_fault_reapable(
            0x07,
            KERNEL_CODE_SELECTOR as u64,
            0x10_0000
        ));
    }

    #[test]
    fn entry_stub_sentinel_matches_dispatch() {
        // The asm stub compares RAX against a literal; keep it in sync
        // with RING3_EXIT_SENTINEL or EXIT would SYSRET back to Ring 3.
        let stub = include_str!("entry.S");
        assert!(
            stub.contains("0xA0E10000000000E1"),
            "entry.S must compare against RING3_EXIT_SENTINEL"
        );
        assert_eq!(RING3_EXIT_SENTINEL, 0xA0E1_0000_0000_00E1);
    }

    #[test]
    fn capability_gate_denies_sensitive_syscalls_without_cap() {
        // A process with no capabilities: every gated syscall is
        // ERR_PERMISSION, decided before argument validation (the
        // args below are otherwise well-formed in-window values).
        let none = ProcessCaps::EMPTY;
        let path = CELL_USER_WINDOW_BASE;
        for (number, args) in [
            (Syscall::Spawn as u64, [SPAWN_IMAGE_CHILD, path, 1]),
            (Syscall::SpawnPath as u64, [path, path + 0x100, 1]),
            (Syscall::Wait as u64, [FIRST_CHILD_PID, path, 0]),
            (Syscall::Create as u64, [path, 0, 0]),
            (Syscall::Unlink as u64, [path, 0, 0]),
            (Syscall::Mkdir as u64, [path, 0, 0]),
            (Syscall::Rmdir as u64, [path, 0, 0]),
            (Syscall::Rename as u64, [path, path + 0x100, 0]),
            (Syscall::Truncate as u64, [FIRST_FD, 0, 0]),
            // Write to a file fd is gated; console fd is not (below).
            (Syscall::Write as u64, [FIRST_FD, path, 1]),
        ] {
            assert_eq!(
                cell_dispatch_authorized(none, number, args),
                CellAction::Return(ERR_PERMISSION),
                "syscall {number} must be denied without its capability"
            );
            assert_eq!(authorize_syscall(none, number, args), Err(ERR_PERMISSION));
        }
        // Even malformed gated calls report permission, not argument
        // errors: the gate runs first and leaks nothing.
        assert_eq!(
            cell_dispatch_authorized(none, Syscall::Mkdir as u64, [0, 9, 9]),
            CellAction::Return(ERR_PERMISSION)
        );
        assert_eq!(
            cell_dispatch_authorized(none, Syscall::Rename as u64, [0, 0, 9]),
            CellAction::Return(ERR_PERMISSION)
        );
    }

    #[test]
    fn capability_gate_allows_with_cap_and_leaves_ungated_open() {
        let path = CELL_USER_WINDOW_BASE;
        // Bootstrap/shell hold everything: gated calls reach the
        // normal dispatch decision.
        for caps in [ProcessCaps::BOOTSTRAP, ProcessCaps::SHELL] {
            assert_eq!(
                cell_dispatch_authorized(caps, Syscall::Mkdir as u64, [path, 0, 0]),
                CellAction::Mkdir { path }
            );
            assert_eq!(
                cell_dispatch_authorized(caps, Syscall::Rmdir as u64, [path, 0, 0]),
                CellAction::Rmdir { path }
            );
            assert_eq!(
                cell_dispatch_authorized(caps, Syscall::Rename as u64, [path, path + 0x100, 0]),
                CellAction::Rename {
                    src: path,
                    dst: path + 0x100
                }
            );
            assert_eq!(
                cell_dispatch_authorized(caps, Syscall::Create as u64, [path, 0, 0]),
                CellAction::Create { path }
            );
            assert!(matches!(
                cell_dispatch_authorized(caps, Syscall::Spawn as u64, [SPAWN_IMAGE_CHILD, path, 1]),
                CellAction::Spawn { .. }
            ));
        }
        // FS_WRITE alone does not imply SPAWN, and vice versa.
        assert_eq!(
            cell_dispatch_authorized(
                ProcessCaps::FS_WRITE,
                Syscall::Spawn as u64,
                [SPAWN_IMAGE_CHILD, path, 1]
            ),
            CellAction::Return(ERR_PERMISSION)
        );
        assert_eq!(
            cell_dispatch_authorized(ProcessCaps::SPAWN, Syscall::Mkdir as u64, [path, 0, 0]),
            CellAction::Return(ERR_PERMISSION)
        );
        assert_eq!(
            cell_dispatch_authorized(
                ProcessCaps::SPAWN,
                Syscall::Rename as u64,
                [path, path + 0x100, 0]
            ),
            CellAction::Return(ERR_PERMISSION)
        );
        // Ungated syscalls work with no capabilities at all,
        // including console Write; file-fd Write does not.
        let none = ProcessCaps::EMPTY;
        assert_eq!(
            cell_dispatch_authorized(none, Syscall::Write as u64, [STDOUT_FD, path, 1]),
            CellAction::Write {
                fd: STDOUT_FD,
                buf: path,
                len: 1
            }
        );
        assert_eq!(
            cell_dispatch_authorized(none, Syscall::Open as u64, [path, 0, 0]),
            CellAction::Open { path }
        );
        assert_eq!(
            cell_dispatch_authorized(none, Syscall::Yield as u64, [0, 0, 0]),
            CellAction::Yield
        );
        assert!(matches!(
            cell_dispatch_authorized(none, Syscall::Exit as u64, [0, 0, 0]),
            CellAction::Exit { success: true, .. }
        ));
    }

    #[test]
    fn child_caps_are_subset_and_cannot_escalate_via_spawn() {
        // Bootstrap child: keeps FS_WRITE (fs-tool work), loses
        // SPAWN, so Spawn/SpawnPath/Wait are denied in the child.
        let child = ProcessCaps::BOOTSTRAP.child_caps();
        assert!(child.contains(ProcessCaps::FS_WRITE));
        assert!(!child.contains(ProcessCaps::SPAWN));
        let path = CELL_USER_WINDOW_BASE;
        assert_eq!(
            cell_dispatch_authorized(child, Syscall::Spawn as u64, [SPAWN_IMAGE_CHILD, path, 1]),
            CellAction::Return(ERR_PERMISSION),
            "child must not spawn a grandchild"
        );
        assert_eq!(
            cell_dispatch_authorized(child, Syscall::Mkdir as u64, [path, 0, 0]),
            CellAction::Mkdir { path },
            "child keeps the filesystem-write capability it was spawned with"
        );
        assert_eq!(
            cell_dispatch_authorized(child, Syscall::Rename as u64, [path, path + 0x100, 0]),
            CellAction::Rename {
                src: path,
                dst: path + 0x100
            },
            "child keeps rename under the same filesystem-write capability"
        );
        // Grandchild derivation (if it were ever reached) only
        // shrinks further; derive() can never add a bit back.
        assert_eq!(child.child_caps(), child);
        assert_eq!(
            child.derive(ProcessCaps::ALL),
            child,
            "requesting ALL cannot escalate past what is held"
        );
        assert_eq!(
            ProcessCaps::EMPTY.derive(ProcessCaps::ALL),
            ProcessCaps::EMPTY
        );
        assert_eq!(
            ProcessCaps::FS_WRITE.derive(ProcessCaps::SPAWN),
            ProcessCaps::EMPTY
        );
        // Subset invariant for every representable set.
        for bits in 0..=ProcessCaps::ALL.bits() {
            let caps = ProcessCaps(bits);
            assert_eq!(caps.child_caps().bits() & !caps.bits(), 0);
            assert_eq!(caps.derive(ProcessCaps::ALL).bits() & !caps.bits(), 0);
        }
    }

    #[test]
    fn init_msr_syscall_validates_before_programming() {
        // Host build: validation runs, MSR writes are compiled out.
        let ok = unsafe {
            init_msr_syscall(
                HANDLER,
                KERNEL_CODE_SELECTOR,
                USER_CODE_SELECTOR,
                USER_DATA_SELECTOR,
            )
        };
        assert!(ok.is_ok());
        let bad = unsafe {
            init_msr_syscall(
                0,
                KERNEL_CODE_SELECTOR,
                USER_CODE_SELECTOR,
                USER_DATA_SELECTOR,
            )
        };
        assert_eq!(bad, Err(SyscallConfigError::InvalidHandlerAddress));
    }
}
