//! Bounded, allocation-free shell command dispatcher for the CELL OS userland.
//!
//! The boot path wires this to the COM1 serial console
//! ([`crate::console`]) from a dedicated kernel thread; a future
//! userspace shell cell can reuse it once the syscall dispatcher is
//! real. A caller supplies one raw input line, a read-only
//! [`ShellSnapshot`] of kernel state, and a fixed output buffer.
//!
//! Honesty rules, matching the syscall dispatcher's fail-closed style:
//!
//! * No command mutates kernel state directly. `ps`/`cells` render
//!   exactly the descriptors in the caller-supplied snapshot; if the
//!   snapshot was truncated, the output says how many entries were not
//!   shown instead of pretending the list is complete. `ls`/`cat`/`stat`/
//!   `wc`/`grep` browse the snapshot's ramfs view (embedded read-only
//!   base plus writable `/tmp` overlay); `wc` counts the real bytes
//!   (lines = newline bytes, words = maximal non-ASCII-whitespace
//!   runs), so it also works on binary files, and a directory is
//!   refused rather than counted as empty. `grep <pattern> <path>`
//!   prints the lines containing the literal, case-sensitive pattern
//!   (no regex, no flags); like `cat` it refuses non-text files
//!   rather than dumping raw bytes, and every rejection happens
//!   before any output is written.
//! * `touch <path>` / `rm <path>` / `mkdir <path>` /
//!   `rmdir <path>` / `mv <src> <dst>` / `cp <src> <dst>` only
//!   return [`ShellAction::TouchRequested`] /
//!   [`ShellAction::RmRequested`] / [`ShellAction::MkdirRequested`]
//!   / [`ShellAction::RmdirRequested`] /
//!   [`ShellAction::RenameRequested`] /
//!   [`ShellAction::CopyRequested`] with the validated path(s);
//!   the caller creates/removes/moves/copies the entry in the live
//!   overlay (the same operations the `Create`/`Unlink`/`Mkdir`/
//!   `Rmdir`/`Rename` syscalls perform — except `touch`, which uses
//!   the overlay's create-new operation and never truncates an
//!   existing file the way `Create` does, and `cp`, which has no
//!   syscall and copies through the overlay's copy operation,
//!   never overwriting) and reports the real outcome.
//! * `echo [text...] > <path>` / `echo [text...] >> <path>`
//!   only return [`ShellAction::WriteRequested`] with the
//!   validated path, the exact bytes plain `echo` would have
//!   printed (text plus one trailing newline), and whether to
//!   append; the caller creates/truncates (`>`, the overlay's
//!   write-file operation) or creates/appends (`>>`, the
//!   overlay's append-file operation) the real overlay file,
//!   only under `/tmp/`, and reports the real outcome. The
//!   operator must be a standalone token: `echo a>b` and
//!   `echo a>>b` still print verbatim, and a second operator
//!   fails closed instead of being reinterpreted.
//! * `exit` only returns [`ShellAction::ExitRequested`]; it does not claim
//!   any process exited. Likewise `run <path> [args]` only returns
//!   [`ShellAction::RunRequested`] with the validated path/argv; the
//!   caller spawns the ELF program, waits for it, and reports the real
//!   exit status. This module never claims a program ran.
//! * `caps [program]` reports the real capability policy: it
//!   re-verifies `/etc/cap-policy` against the embedded SHA-256
//!   (via `cap_policy::verified_policy`) and renders the verified
//!   entries plus the effective grant each program would actually
//!   receive (bootstrap/shell under their own ceilings, `/bin/*`
//!   as a shell-run child whose `spawn` is dropped by
//!   `child_caps`). If verification fails it says so and shows no
//!   entries: an unverified manifest is never displayed as policy,
//!   and every grant is `none` in that state. A program with no
//!   entry (e.g. an ELF under writable `/tmp`) is reported as
//!   `no-entry` with effective `none`, never invented caps.
//! * `syscalls` reports the real ABI numbers and the real dispatch status
//!   (`write`/`exit` implemented for the Ring 3 cell process; the rest
//!   fail closed as not implemented).
//! * `uptime` reports scheduler ticks and states that the tick duration is
//!   not calibrated, rather than inventing a wall-clock duration.
//! * Parsing fails closed: oversized input, invalid UTF-8, control
//!   characters, unknown commands, and unexpected arguments are errors,
//!   never silently reinterpreted. Command names are case-sensitive.

use crate::cap_policy::{CAP_POLICY_PATH, CAP_POLICY_SHA256, granted_caps, verified_policy};
use crate::cell::{
    CELL_ABI_MAJOR, CELL_ABI_MINOR, CellDescriptor, CellHealth, CellKind, CellState,
};
use crate::process::{ProcessDescriptor, ProcessState};
use crate::ramfs::{FileKind, FsView, MAX_PATH_LEN, RamFsError, boot_view, validate_path};
use crate::syscall::{ProcessCaps, Syscall};

/// Maximum accepted input line length in bytes, including any trailing
/// newline. Longer input is rejected whole, never truncated into a
/// different command.
pub const MAX_SHELL_LINE: usize = 256;

/// What the caller should do after a successful command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellAction {
    /// Nothing further; present the output and prompt again.
    None,
    /// The user asked to leave the shell. No process has been exited by
    /// this module; the caller decides whether and how to act.
    ExitRequested,
    /// The user asked to run a ramfs program. Nothing has been spawned
    /// by this module; the caller spawns it, waits, and reports the
    /// real exit status (or the honest refusal).
    RunRequested(RunRequest),
    /// The user asked to create an empty file. Nothing has been
    /// created by this module; the caller performs the create-new
    /// against the live overlay (never truncating an existing
    /// file) and reports the real outcome.
    TouchRequested(TouchRequest),
    /// The user asked to remove a file. Nothing has been removed
    /// by this module; the caller performs the `Unlink` against
    /// the live overlay and reports the real outcome.
    RmRequested(RmRequest),
    /// The user asked to create a directory. Nothing has been
    /// created by this module; the caller performs the `Mkdir`
    /// against the live overlay and reports the real outcome.
    MkdirRequested(MkdirRequest),
    /// The user asked to remove a directory. Nothing has been
    /// removed by this module; the caller performs the `Rmdir`
    /// against the live overlay and reports the real outcome.
    RmdirRequested(RmdirRequest),
    /// The user asked to rename an overlay entry. Nothing has been
    /// moved by this module; the caller performs the `Rename`
    /// against the live overlay and reports the real outcome.
    RenameRequested(RenameRequest),
    /// The user asked to copy a file into the overlay. Nothing
    /// has been copied by this module; the caller performs the
    /// copy against the live overlay (never overwriting) and
    /// reports the real outcome.
    CopyRequested(CopyRequest),
    /// The user asked to redirect `echo` output into a file
    /// (`>` truncates, `>>` appends; see
    /// [`WriteRequest::append`]). Nothing has been written by
    /// this module; the caller writes/appends the file in the
    /// live overlay (only under `/tmp/`) and reports the real
    /// outcome.
    WriteRequested(WriteRequest),
}

/// A validated `touch <path>` request: one well-formed absolute
/// ramfs path. Whether it can be created (path free, under
/// `/tmp/`) is the caller's live overlay check, reported honestly
/// there — exactly like [`MkdirRequest`]. An existing file is
/// refused, never truncated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TouchRequest {
    path: [u8; MAX_PATH_LEN],
    path_len: usize,
}

impl TouchRequest {
    pub fn path(&self) -> &[u8] {
        &self.path[..self.path_len]
    }
}

/// A validated `rm <path>` request: one well-formed absolute
/// ramfs path. Whether it names a removable overlay file (vs a
/// directory/missing/protected path) is the caller's live overlay
/// check, reported honestly there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RmRequest {
    path: [u8; MAX_PATH_LEN],
    path_len: usize,
}

impl RmRequest {
    pub fn path(&self) -> &[u8] {
        &self.path[..self.path_len]
    }
}

/// A validated `mkdir <path>` request: one well-formed absolute
/// ramfs path. Whether it can be created (parent exists, path free,
/// under `/tmp/`) is the caller's live overlay check, reported
/// honestly there — exactly like [`RmdirRequest`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MkdirRequest {
    path: [u8; MAX_PATH_LEN],
    path_len: usize,
}

impl MkdirRequest {
    pub fn path(&self) -> &[u8] {
        &self.path[..self.path_len]
    }
}

/// A validated `rmdir <path>` request: one well-formed absolute
/// ramfs path. Whether it names an empty `Mkdir` directory (vs a
/// non-empty/file/missing/protected path) is the caller's live
/// overlay check, reported honestly there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RmdirRequest {
    path: [u8; MAX_PATH_LEN],
    path_len: usize,
}

impl RmdirRequest {
    pub fn path(&self) -> &[u8] {
        &self.path[..self.path_len]
    }
}

/// A validated `mv <src> <dst>` request: two well-formed absolute
/// ramfs paths. Whether `src` names a movable overlay entry and
/// `dst` is free with an existing parent directory is the caller's
/// live overlay check, reported honestly there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenameRequest {
    src: [u8; MAX_PATH_LEN],
    src_len: usize,
    dst: [u8; MAX_PATH_LEN],
    dst_len: usize,
}

impl RenameRequest {
    pub fn src(&self) -> &[u8] {
        &self.src[..self.src_len]
    }

    pub fn dst(&self) -> &[u8] {
        &self.dst[..self.dst_len]
    }
}

/// A validated `cp <src> <dst>` request: two well-formed absolute
/// ramfs paths. Whether `src` names a copyable regular file
/// (base or overlay, within the overlay per-file cap) and `dst`
/// is a free path under `/tmp/` with an existing parent
/// directory is the caller's live overlay check, reported
/// honestly there. An existing destination is refused, never
/// overwritten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyRequest {
    src: [u8; MAX_PATH_LEN],
    src_len: usize,
    dst: [u8; MAX_PATH_LEN],
    dst_len: usize,
}

impl CopyRequest {
    pub fn src(&self) -> &[u8] {
        &self.src[..self.src_len]
    }

    pub fn dst(&self) -> &[u8] {
        &self.dst[..self.dst_len]
    }
}

/// A validated `echo [text...] > <path>` /
/// `echo [text...] >> <path>` request: one well-formed
/// absolute ramfs path plus the exact content bytes (the echo
/// text verbatim plus one trailing newline, at most one shell
/// line). Whether the path can be written (under `/tmp/`,
/// parent directory exists, not a directory, overlay not
/// full, resulting size within the per-file cap) is the
/// caller's live overlay check, reported honestly there.
/// With `append` false an existing overlay file is truncated;
/// with `append` true it is appended to (created if absent)
/// and never truncated. A path outside `/tmp/` is refused,
/// never overwritten or appended to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteRequest {
    path: [u8; MAX_PATH_LEN],
    path_len: usize,
    content: [u8; MAX_SHELL_LINE],
    content_len: usize,
    append: bool,
}

impl WriteRequest {
    pub fn path(&self) -> &[u8] {
        &self.path[..self.path_len]
    }

    pub fn content(&self) -> &[u8] {
        &self.content[..self.content_len]
    }

    /// True for `>>` (create-or-append), false for `>`
    /// (create-or-truncate).
    pub fn append(&self) -> bool {
        self.append
    }
}

/// A validated `run <path> [args]` request: the ramfs path plus the
/// argv to launch with (`argv[0]` is the path basename, matching the
/// `SpawnPath` convention the `/bin/*` programs expect). Bounds match
/// the spawn ABI: at most 4 argv entries of at most 31 printable
/// ASCII bytes each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunRequest {
    path: [u8; MAX_PATH_LEN],
    path_len: usize,
    argv: [[u8; 31]; 4],
    argv_lens: [usize; 4],
    argc: usize,
}

impl RunRequest {
    pub fn path(&self) -> &[u8] {
        &self.path[..self.path_len]
    }

    pub fn argc(&self) -> usize {
        self.argc
    }

    pub fn arg(&self, index: usize) -> &[u8] {
        if index < self.argc {
            &self.argv[index][..self.argv_lens[index]]
        } else {
            &[]
        }
    }
}

/// Why a command line was rejected. On error the output buffer holds no
/// complete result and must not be presented as one; render [`Self::as_str`]
/// (or your own localized text) instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellError {
    /// Input exceeded [`MAX_SHELL_LINE`] bytes.
    InputTooLong,
    /// Input was not valid UTF-8.
    InvalidUtf8,
    /// Input contained a control character (tab separators and one trailing
    /// CR/LF line ending are the only exceptions).
    InvalidCharacter,
    /// The command name is not part of the surface. Names are case-sensitive.
    UnknownCommand,
    /// `help` was given a topic that is not a known command.
    UnknownHelpTopic,
    /// A command that takes no arguments (or `help`, which takes at most
    /// one) was given extra input.
    UnexpectedArguments,
    /// The result did not fit the caller's output buffer. The buffer holds
    /// a prefix only; it is not a complete result.
    OutputTooSmall,
    /// A single-path command (`cat`/`stat`/`wc`/`touch`/`rm`/
    /// `mkdir`/`rmdir`) was given no path, or more than one.
    MissingPath,
    /// `mv` was given other than exactly two paths.
    MissingMovePaths,
    /// `cp` was given other than exactly two paths.
    MissingCopyPaths,
    /// `grep` was given other than exactly a pattern and a path, or
    /// the pattern is empty / flag-like (flags are not supported).
    MissingGrepArgs,
    /// `echo ... >` / `echo ... >>` redirect is malformed:
    /// missing/extra path token, or a second redirect
    /// operator.
    InvalidRedirect,
    /// Path is not a well-formed absolute ramfs path.
    InvalidPath,
    /// Path is well-formed but no such file exists.
    NoSuchFile,
    /// File exists but is not printable UTF-8 text (e.g. an ELF
    /// program); dumping raw bytes to the console would be garbage
    /// (`cat`/`grep`).
    NotText,
    /// Path exists but is a directory, not a file
    /// (`run`/`wc`/`grep`).
    IsDirectory,
    /// `run` argument (or the program basename used as argv[0]) is
    /// not 1..=31 printable ASCII bytes, or there are too many.
    InvalidArgument,
}

impl ShellError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InputTooLong => "input line too long",
            Self::InvalidUtf8 => "input is not valid UTF-8",
            Self::InvalidCharacter => "input contains a control character",
            Self::UnknownCommand => "unknown command (try 'help')",
            Self::UnknownHelpTopic => "unknown help topic (try 'help')",
            Self::UnexpectedArguments => "unexpected arguments",
            Self::OutputTooSmall => "output buffer too small",
            Self::MissingPath => "needs exactly one path (try 'ls')",
            Self::MissingMovePaths => "needs exactly two paths: mv <src> <dst>",
            Self::MissingCopyPaths => "needs exactly two paths: cp <src> <dst>",
            Self::MissingGrepArgs => "needs a pattern and a path: grep <pattern> <path> (no flags)",
            Self::InvalidRedirect => "invalid redirect (echo [text...] > <path> or >> <path>)",
            Self::InvalidPath => "invalid path (absolute ramfs path, no '..')",
            Self::NoSuchFile => "no such file (try 'ls')",
            Self::NotText => "file is not printable text (binary)",
            Self::IsDirectory => "path is a directory, not a file (try 'ls')",
            Self::InvalidArgument => {
                "invalid run argument (printable ASCII, at most 31 bytes, at most 3 args)"
            }
        }
    }
}

/// Read-only view of kernel state for one command invocation.
///
/// Build the descriptor slices with
/// `ProcessManager::descriptors_snapshot` / `CellManager::descriptors_snapshot`
/// and pass the totals those calls return, so truncated listings are
/// reported as truncated. `scheduler_ticks` is the process manager's
/// scheduler tick count (`ProcessManager::scheduler_ticks`).
#[derive(Clone, Copy)]
pub struct ShellSnapshot<'a> {
    pub processes: &'a [Option<ProcessDescriptor>],
    pub process_total: usize,
    pub cells: &'a [Option<CellDescriptor>],
    pub cell_total: usize,
    pub scheduler_ticks: u64,
    /// Registered ring-0 kernel threads (scheduler table occupancy).
    /// Kernel threads are not processes; `ps` stays process-only.
    pub kernel_threads: usize,
    /// Ramfs view the `ls`/`cat`/`stat`/`wc`/`grep`/`run` commands browse:
    /// embedded read-only base plus the writable `/tmp` overlay.
    /// This is the same filesystem the Open/Read/Create/Stat/
    /// ReadDir/SpawnPath syscalls use.
    pub ramfs: FsView<'a>,
}

impl<'a> ShellSnapshot<'a> {
    /// An empty snapshot: no processes, no cells, zero ticks. Commands
    /// report exactly that instead of inventing entries.
    pub const fn empty() -> Self {
        Self {
            processes: &[],
            process_total: 0,
            cells: &[],
            cell_total: 0,
            scheduler_ticks: 0,
            kernel_threads: 0,
            ramfs: boot_view(),
        }
    }
}

/// Fixed-capacity output sink. Writes that do not fit set the truncated
/// flag instead of overflowing or silently dropping the tail;
/// [`execute`] turns that into [`ShellError::OutputTooSmall`].
pub struct ShellOutput<'a> {
    buffer: &'a mut [u8],
    len: usize,
    truncated: bool,
}

impl<'a> ShellOutput<'a> {
    pub fn new(buffer: &'a mut [u8]) -> Self {
        Self {
            buffer,
            len: 0,
            truncated: false,
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.buffer[..self.len]
    }

    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    fn write_str(&mut self, text: &str) {
        let bytes = text.as_bytes();
        let available = self.buffer.len() - self.len;
        if bytes.len() > available {
            self.buffer[self.len..].copy_from_slice(&bytes[..available]);
            self.len = self.buffer.len();
            self.truncated = true;
        } else {
            self.buffer[self.len..self.len + bytes.len()].copy_from_slice(bytes);
            self.len += bytes.len();
        }
    }

    fn write_u64(&mut self, mut value: u64) {
        // 20 decimal digits cover u64::MAX.
        let mut digits = [0u8; 20];
        let mut count = 0;
        loop {
            digits[count] = b'0' + (value % 10) as u8;
            count += 1;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        digits[..count].reverse();
        // Digits are ASCII by construction; keep the conversion total.
        if let Ok(text) = core::str::from_utf8(&digits[..count]) {
            self.write_str(text);
        }
    }
}

const COMMANDS: &[(&str, &str)] = &[
    ("help", "help [command] - list commands or describe one"),
    (
        "echo",
        "echo [text...] [> <path> | >> <path>] - print text, or write it to a /tmp file (> truncates, >> appends)",
    ),
    ("version", "version - kernel and CELL ABI version"),
    ("ps", "ps - processes in the current snapshot"),
    ("cells", "cells - cells in the current snapshot"),
    (
        "syscalls",
        "syscalls - syscall ABI numbers and dispatch status",
    ),
    (
        "caps",
        "caps [program] - verified /etc/cap-policy grants (fail-closed)",
    ),
    (
        "threads",
        "threads - registered ring-0 kernel threads (not processes)",
    ),
    (
        "uptime",
        "uptime - scheduler ticks (not calibrated wall time)",
    ),
    (
        "uname",
        "uname - system identification: kernel name, version, architecture",
    ),
    (
        "meminfo",
        "meminfo - kernel thread/process/cell counts and scheduler ticks",
    ),
    (
        "compat",
        "compat - OS compatibility engines: linux, windows, macos, android",
    ),
    (
        "ls",
        "ls - list ramfs files with sizes (base read-only, /tmp writable)",
    ),
    ("cat", "cat <path> - print a text file from the ramfs"),
    (
        "stat",
        "stat <path> - ramfs metadata (size, kind, writable, children)",
    ),
    (
        "wc",
        "wc <path> - count lines, words, and bytes of a ramfs file",
    ),
    (
        "grep",
        "grep <pattern> <path> - print lines containing the literal pattern (no regex/flags)",
    ),
    (
        "run",
        "run <path> [args] - run a ramfs ELF program and wait for it",
    ),
    (
        "touch",
        "touch <path> - create an empty file under /tmp (never truncates)",
    ),
    (
        "rm",
        "rm <path> - remove a file under /tmp (directories: rmdir)",
    ),
    ("mkdir", "mkdir <path> - create a directory under /tmp"),
    (
        "rmdir",
        "rmdir <path> - remove an empty Mkdir directory under /tmp",
    ),
    (
        "mv",
        "mv <src> <dst> - rename a file/directory within /tmp (never overwrites)",
    ),
    (
        "cp",
        "cp <src> <dst> - copy a file into /tmp (never overwrites)",
    ),
    ("exit", "exit - ask the caller to leave the shell"),
];

/// Execute one command line against a read-only snapshot.
///
/// `line` is raw input bytes; one trailing `\n` and an optional preceding
/// `\r` are treated as the line ending. An empty or whitespace-only line is
/// a successful no-op ([`ShellAction::None`], no output).
pub fn execute(
    line: &[u8],
    snapshot: &ShellSnapshot<'_>,
    output: &mut ShellOutput<'_>,
) -> Result<ShellAction, ShellError> {
    if line.len() > MAX_SHELL_LINE {
        return Err(ShellError::InputTooLong);
    }
    let text = core::str::from_utf8(line).map_err(|_| ShellError::InvalidUtf8)?;
    let text = text.strip_suffix('\n').unwrap_or(text);
    let text = text.strip_suffix('\r').unwrap_or(text);
    if text.chars().any(|c| c.is_control() && c != '\t') {
        return Err(ShellError::InvalidCharacter);
    }

    let text = trim_separators(text);
    if text.is_empty() {
        return Ok(ShellAction::None);
    }
    let (command, rest) = match text.find([' ', '\t']) {
        Some(index) => (&text[..index], trim_separators(&text[index..])),
        None => (text, ""),
    };

    let action = match command {
        "help" => {
            write_help(rest, output)?;
            ShellAction::None
        }
        "echo" => match parse_echo(rest)? {
            Some(request) => ShellAction::WriteRequested(request),
            None => {
                output.write_str(rest);
                output.write_str("\n");
                ShellAction::None
            }
        },
        "version" => {
            require_no_arguments(rest)?;
            output.write_str("CellKernel (aweos-kernel) ");
            output.write_str(env!("CARGO_PKG_VERSION"));
            output.write_str(", CELL ABI ");
            output.write_u64(CELL_ABI_MAJOR as u64);
            output.write_str(".");
            output.write_u64(CELL_ABI_MINOR as u64);
            output.write_str("\n");
            ShellAction::None
        }
        "ps" => {
            require_no_arguments(rest)?;
            write_processes(snapshot, output);
            ShellAction::None
        }
        "cells" => {
            require_no_arguments(rest)?;
            write_cells(snapshot, output);
            ShellAction::None
        }
        "syscalls" => {
            require_no_arguments(rest)?;
            write_syscalls(output);
            ShellAction::None
        }
        "caps" => {
            write_caps(rest, output)?;
            ShellAction::None
        }
        "threads" => {
            require_no_arguments(rest)?;
            output.write_str("kernel threads: ");
            output.write_u64(snapshot.kernel_threads as u64);
            output.write_str(" (ring-0, shared kernel address space; not processes)\n");
            ShellAction::None
        }
        "uptime" => {
            require_no_arguments(rest)?;
            output.write_str("scheduler ticks: ");
            output.write_u64(snapshot.scheduler_ticks);
            output.write_str(" (tick duration not calibrated; not wall-clock uptime)\n");
            ShellAction::None
        }
        "uname" => {
            require_no_arguments(rest)?;
            output.write_str("AWEOS CellKernel ");
            output.write_str(env!("CARGO_PKG_VERSION"));
            output.write_str(" ");
            output.write_str(if cfg!(target_arch = "x86_64") {
                "x86_64"
            } else if cfg!(target_arch = "aarch64") {
                "aarch64"
            } else {
                "unknown"
            });
            output.write_str(" bare-metal\n");
            ShellAction::None
        }
        "meminfo" => {
            require_no_arguments(rest)?;
            output.write_str("kernel threads: ");
            output.write_u64(snapshot.kernel_threads as u64);
            output.write_str(", processes: ");
            output.write_u64(snapshot.process_total as u64);
            output.write_str(", cells: ");
            output.write_u64(snapshot.cell_total as u64);
            output.write_str("\nscheduler ticks: ");
            output.write_u64(snapshot.scheduler_ticks);
            output.write_str("\n");
            ShellAction::None
        }
        "compat" => {
            require_no_arguments(rest)?;
            output.write_str("OS compatibility engines:\n");
            output.write_str("  linux   ELF64 + POSIX syscalls   [parsed, dispatch mapped]\n");
            output.write_str("  windows PE32+ + NT/Win32 syscalls [parsed, dispatch mapped]\n");
            output.write_str("  macos   Mach-O64 + Darwin/BSD    [parsed, dispatch mapped]\n");
            output.write_str("  android DEX/APK + Binder IPC     [parsed, binder emulated]\n");
            output.write_str("  wlin    cross-runtime bridge      [shared handle table]\n");
            output.write_str("Unimplemented syscalls fail closed with ENOSYS/ERR_NOT_IMPLEMENTED.\n");
            ShellAction::None
        }
        "ls" => {
            require_no_arguments(rest)?;
            write_files(snapshot, output);
            ShellAction::None
        }
        "cat" => {
            write_file_contents(snapshot, rest, output)?;
            ShellAction::None
        }
        "stat" => {
            write_stat(snapshot, rest, output)?;
            ShellAction::None
        }
        "wc" => {
            write_counts(snapshot, rest, output)?;
            ShellAction::None
        }
        "grep" => {
            write_grep_matches(snapshot, rest, output)?;
            ShellAction::None
        }
        "run" => ShellAction::RunRequested(parse_run(snapshot, rest)?),
        "touch" => ShellAction::TouchRequested(parse_touch(rest)?),
        "rm" => ShellAction::RmRequested(parse_rm(rest)?),
        "mkdir" => ShellAction::MkdirRequested(parse_mkdir(rest)?),
        "rmdir" => ShellAction::RmdirRequested(parse_rmdir(rest)?),
        "mv" => ShellAction::RenameRequested(parse_mv(rest)?),
        "cp" => ShellAction::CopyRequested(parse_cp(rest)?),
        "exit" => {
            require_no_arguments(rest)?;
            ShellAction::ExitRequested
        }
        _ => return Err(ShellError::UnknownCommand),
    };

    if output.is_truncated() {
        return Err(ShellError::OutputTooSmall);
    }
    Ok(action)
}

fn trim_separators(text: &str) -> &str {
    text.trim_matches(|c| c == ' ' || c == '\t')
}

fn require_no_arguments(rest: &str) -> Result<(), ShellError> {
    if rest.is_empty() {
        Ok(())
    } else {
        Err(ShellError::UnexpectedArguments)
    }
}

fn write_help(topic: &str, output: &mut ShellOutput<'_>) -> Result<(), ShellError> {
    if topic.is_empty() {
        output.write_str(
            "commands (exit/run/touch/rm/mkdir/rmdir/mv/cp/echo>/>> only request; the caller acts):\n",
        );
        for (_, usage) in COMMANDS {
            output.write_str("  ");
            output.write_str(usage);
            output.write_str("\n");
        }
        return Ok(());
    }
    if topic.contains([' ', '\t']) {
        return Err(ShellError::UnexpectedArguments);
    }
    match COMMANDS.iter().find(|(name, _)| *name == topic) {
        Some((_, usage)) => {
            output.write_str(usage);
            output.write_str("\n");
            Ok(())
        }
        None => Err(ShellError::UnknownHelpTopic),
    }
}

fn write_processes(snapshot: &ShellSnapshot<'_>, output: &mut ShellOutput<'_>) {
    output.write_str("PID STATE CPU_BUDGET MEM_BUDGET IPC_BUDGET\n");
    let mut shown = 0usize;
    for process in snapshot.processes.iter().flatten() {
        output.write_u64(process.id.0);
        output.write_str(" ");
        output.write_str(process_state_name(process.state));
        output.write_str(" ");
        output.write_u64(process.budget.cpu_ticks);
        output.write_str(" ");
        output.write_u64(process.budget.memory_bytes);
        output.write_str(" ");
        output.write_u64(process.budget.ipc_messages);
        output.write_str("\n");
        shown += 1;
    }
    write_listing_tail(shown, snapshot.process_total, "processes", output);
}

fn write_cells(snapshot: &ShellSnapshot<'_>, output: &mut ShellOutput<'_>) {
    output.write_str("CELL KIND PROCESS STATE HEALTH FAILURES\n");
    let mut shown = 0usize;
    for cell in snapshot.cells.iter().flatten() {
        output.write_u64(cell.id().0);
        output.write_str(" ");
        output.write_str(cell_kind_name(cell.kind()));
        output.write_str(" ");
        output.write_u64(cell.process().0);
        output.write_str(" ");
        output.write_str(cell_state_name(cell.state()));
        output.write_str(" ");
        output.write_str(cell_health_name(cell.health()));
        output.write_str(" ");
        output.write_u64(cell.failures() as u64);
        output.write_str("\n");
        shown += 1;
    }
    write_listing_tail(shown, snapshot.cell_total, "cells", output);
}

/// A listing must never look complete when it is not, and an empty snapshot
/// must say so instead of showing a bare header.
fn write_listing_tail(shown: usize, total: usize, noun: &str, output: &mut ShellOutput<'_>) {
    if shown == 0 && total == 0 {
        output.write_str("(no ");
        output.write_str(noun);
        output.write_str(" in snapshot)\n");
    } else if total > shown {
        output.write_str("(");
        output.write_u64((total - shown) as u64);
        output.write_str(" more ");
        output.write_str(noun);
        output.write_str(" not shown; snapshot buffer too small)\n");
    }
}

fn write_files(snapshot: &ShellSnapshot<'_>, output: &mut ShellOutput<'_>) {
    output.write_str("PATH BYTES\n");
    let mut index = 0usize;
    while let Some(entry) = snapshot.ramfs.entry_at(index) {
        index += 1;
        // Ramfs paths are validated ASCII by construction.
        if let Ok(path) = core::str::from_utf8(entry.path()) {
            output.write_str(path);
        }
        output.write_str(" ");
        output.write_u64(entry.size as u64);
        if entry.writable {
            output.write_str(" writable");
        }
        output.write_str("\n");
    }
    output.write_str("(");
    output.write_u64(snapshot.ramfs.file_count() as u64);
    output.write_str(" files, ");
    output.write_u64(snapshot.ramfs.total_bytes() as u64);
    output.write_str(" bytes; embedded read-only base + writable /tmp)\n");
}

fn map_ramfs_error(error: RamFsError) -> ShellError {
    match error {
        RamFsError::InvalidPath => ShellError::InvalidPath,
        RamFsError::NotDirectory => ShellError::IsDirectory,
        _ => ShellError::NoSuchFile,
    }
}

fn write_stat(
    snapshot: &ShellSnapshot<'_>,
    rest: &str,
    output: &mut ShellOutput<'_>,
) -> Result<(), ShellError> {
    if rest.is_empty() || rest.contains([' ', '\t']) {
        return Err(ShellError::MissingPath);
    }
    let stat = snapshot
        .ramfs
        .stat(rest.as_bytes())
        .map_err(map_ramfs_error)?;
    output.write_str(rest);
    output.write_str(" size=");
    output.write_u64(stat.size as u64);
    output.write_str(if stat.kind == FileKind::Directory {
        " kind=directory"
    } else {
        " kind=file"
    });
    output.write_str(" writable=");
    output.write_u64(u64::from(stat.writable));
    output.write_str(" children=");
    output.write_u64(stat.children as u64);
    // Verified capability-policy entry for this path (ported from
    // the cap-policy-manifest branch's stat surface, now backed by
    // the SHA-256-verified manifest): no entry, or an unverified
    // manifest, shows `none` — exactly what a launch would grant.
    output.write_str(" caps=");
    output.write_str(match verified_policy() {
        Ok(policy) => caps_name(
            policy
                .caps_for(rest.as_bytes())
                .unwrap_or(ProcessCaps::EMPTY),
        ),
        Err(_) => "none",
    });
    output.write_str("\n");
    Ok(())
}

/// Render `wc <path>`: line/word/byte counts of the real ramfs
/// file contents in the snapshot (base or `/tmp` overlay), in one
/// bounded pass with no allocation. Lines are newline bytes (a
/// final unterminated line is not counted, as in POSIX `wc`);
/// words are maximal runs of non-ASCII-whitespace bytes. Binary
/// files are counted honestly, not refused — only the counts are
/// shown, never raw bytes. Read-only like `cat`/`stat`: it
/// mutates nothing and needs no `fs-write` capability. Fail
/// closed before writing any output: other than exactly one path
/// token (flags such as `wc -l <path>` included) is
/// [`ShellError::MissingPath`], a malformed path is
/// [`ShellError::InvalidPath`], a missing file is
/// [`ShellError::NoSuchFile`], and a directory is
/// [`ShellError::IsDirectory`], never counted as an empty file.
fn write_counts(
    snapshot: &ShellSnapshot<'_>,
    rest: &str,
    output: &mut ShellOutput<'_>,
) -> Result<(), ShellError> {
    if rest.is_empty() || rest.contains([' ', '\t']) {
        return Err(ShellError::MissingPath);
    }
    let stat = snapshot
        .ramfs
        .stat(rest.as_bytes())
        .map_err(map_ramfs_error)?;
    if stat.kind == FileKind::Directory {
        return Err(ShellError::IsDirectory);
    }
    let data = snapshot
        .ramfs
        .lookup(rest.as_bytes())
        .map_err(map_ramfs_error)?;
    let mut lines = 0u64;
    let mut words = 0u64;
    let mut in_word = false;
    for &byte in data {
        if byte == b'\n' {
            lines += 1;
        }
        if matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
            in_word = false;
        } else if !in_word {
            in_word = true;
            words += 1;
        }
    }
    output.write_str(rest);
    output.write_str(" lines=");
    output.write_u64(lines);
    output.write_str(" words=");
    output.write_u64(words);
    output.write_str(" bytes=");
    output.write_u64(data.len() as u64);
    output.write_str("\n");
    Ok(())
}

/// Render `grep <pattern> <path>`: the lines of the real ramfs
/// file (base or `/tmp` overlay) that contain `pattern` as a
/// literal, case-sensitive substring — no regex, no flags, no
/// allocation. A line is the bytes between `\n` separators; a
/// final unterminated line still counts and is printed with a
/// trailing newline, as `cat` does. No match (or an empty file)
/// is success with no output. Read-only like `cat`/`wc`: it
/// mutates nothing and needs no `fs-write` capability.
///
/// Fail closed atomically — zero bytes are written on any
/// rejection, including when the matches would not fit the
/// output buffer: other than exactly two tokens, an empty
/// pattern, or a flag-like pattern (`grep -i <path>`; flags such
/// as `grep -i foo <path>` are three tokens) is
/// [`ShellError::MissingGrepArgs`], a malformed path is
/// [`ShellError::InvalidPath`], a missing file is
/// [`ShellError::NoSuchFile`], a directory is
/// [`ShellError::IsDirectory`], and a non-text file is
/// [`ShellError::NotText`] (same printable-text rule as `cat`,
/// checked before any line is printed, so a binary file never
/// yields a partial dump). The pattern is a single token, so it
/// cannot contain a space or tab.
fn write_grep_matches(
    snapshot: &ShellSnapshot<'_>,
    rest: &str,
    output: &mut ShellOutput<'_>,
) -> Result<(), ShellError> {
    let mut tokens = rest.split([' ', '\t']).filter(|t| !t.is_empty());
    let (Some(pattern), Some(path), None) = (tokens.next(), tokens.next(), tokens.next()) else {
        return Err(ShellError::MissingGrepArgs);
    };
    if pattern.is_empty() || pattern.starts_with('-') {
        return Err(ShellError::MissingGrepArgs);
    }
    let stat = snapshot
        .ramfs
        .stat(path.as_bytes())
        .map_err(map_ramfs_error)?;
    if stat.kind == FileKind::Directory {
        return Err(ShellError::IsDirectory);
    }
    let data = snapshot
        .ramfs
        .lookup(path.as_bytes())
        .map_err(map_ramfs_error)?;
    // Same rule as `cat`: only printable UTF-8 text (plus \n/\t)
    // goes to the console, verified for the whole file first.
    let text = core::str::from_utf8(data).map_err(|_| ShellError::NotText)?;
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(ShellError::NotText);
    }
    // First pass only measures: if every matching line (plus its
    // newline) does not fit the remaining output buffer, refuse
    // whole instead of presenting a truncated prefix as matches.
    let mut needed = 0usize;
    for line in grep_lines(text) {
        if line.contains(pattern) {
            needed = needed
                .checked_add(line.len() + 1)
                .ok_or(ShellError::OutputTooSmall)?;
        }
    }
    if needed > output.buffer.len() - output.len {
        return Err(ShellError::OutputTooSmall);
    }
    for line in grep_lines(text) {
        if line.contains(pattern) {
            output.write_str(line);
            output.write_str("\n");
        }
    }
    Ok(())
}

/// Iterate the lines of `text`: segments between `\n` separators,
/// with a final unterminated segment yielded as a line and no
/// phantom empty line after a trailing `\n`. An empty file has
/// no lines; a file that is exactly `"\n"` has one empty line.
fn grep_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    core::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        match rest.find('\n') {
            Some(index) => {
                let (line, tail) = rest.split_at(index);
                rest = &tail[1..];
                Some(line)
            }
            None => {
                let line = rest;
                rest = "";
                Some(line)
            }
        }
    })
}

/// Parse and validate `run <path> [args]`: the path must name an
/// existing ramfs file (a directory is refused here; whether the
/// file is a valid ELF program is the caller's loader check, which
/// reports the refusal honestly), and argv must fit the spawn ABI
/// bounds. Nothing is spawned here.
fn parse_run(snapshot: &ShellSnapshot<'_>, rest: &str) -> Result<RunRequest, ShellError> {
    let mut tokens = rest.split([' ', '\t']).filter(|t| !t.is_empty());
    let Some(path) = tokens.next() else {
        return Err(ShellError::MissingPath);
    };
    let stat = snapshot
        .ramfs
        .stat(path.as_bytes())
        .map_err(map_ramfs_error)?;
    if stat.kind == FileKind::Directory {
        return Err(ShellError::IsDirectory);
    }
    let basename = path.rsplit('/').next().unwrap_or(path);
    let mut request = RunRequest {
        path: [0; MAX_PATH_LEN],
        path_len: path.len(),
        argv: [[0; 31]; 4],
        argv_lens: [0; 4],
        argc: 1,
    };
    if path.len() > MAX_PATH_LEN {
        return Err(ShellError::InvalidPath);
    }
    request.path[..path.len()].copy_from_slice(path.as_bytes());
    let push_arg = |request: &mut RunRequest, arg: &str| -> Result<(), ShellError> {
        if request.argc > 4 || arg.is_empty() || arg.len() > 31 {
            return Err(ShellError::InvalidArgument);
        }
        if !arg.bytes().all(|byte| (0x20..=0x7e).contains(&byte)) {
            return Err(ShellError::InvalidArgument);
        }
        let index = request.argc - 1;
        request.argv[index][..arg.len()].copy_from_slice(arg.as_bytes());
        request.argv_lens[index] = arg.len();
        Ok(())
    };
    // argv[0] is the basename, then up to three user arguments.
    push_arg(&mut request, basename)?;
    for arg in tokens {
        if request.argc >= 4 {
            return Err(ShellError::InvalidArgument);
        }
        request.argc += 1;
        push_arg(&mut request, arg)?;
    }
    Ok(request)
}

/// Validate the single path argument of `touch`/`rm`/`mkdir`/
/// `rmdir`: exactly one well-formed absolute ramfs path, copied
/// into a fixed buffer. Existence/emptiness/protection are the
/// caller's live-overlay decision; nothing is created or removed
/// here.
fn parse_single_path(rest: &str) -> Result<([u8; MAX_PATH_LEN], usize), ShellError> {
    if rest.is_empty() || rest.contains([' ', '\t']) {
        return Err(ShellError::MissingPath);
    }
    parse_path_token(rest)
}

/// Validate one path token and copy it into a fixed buffer.
fn parse_path_token(token: &str) -> Result<([u8; MAX_PATH_LEN], usize), ShellError> {
    if token.len() > MAX_PATH_LEN || validate_path(token.as_bytes()).is_err() {
        return Err(ShellError::InvalidPath);
    }
    let mut path = [0; MAX_PATH_LEN];
    path[..token.len()].copy_from_slice(token.as_bytes());
    Ok((path, token.len()))
}

/// Parse and validate `touch <path>` (see [`parse_single_path`]).
fn parse_touch(rest: &str) -> Result<TouchRequest, ShellError> {
    let (path, path_len) = parse_single_path(rest)?;
    Ok(TouchRequest { path, path_len })
}

/// Parse and validate `rm <path>` (see [`parse_single_path`]).
/// Flags are not supported: `rm -rf /` is two tokens and fails
/// closed as [`ShellError::MissingPath`], never a recursive delete.
fn parse_rm(rest: &str) -> Result<RmRequest, ShellError> {
    let (path, path_len) = parse_single_path(rest)?;
    Ok(RmRequest { path, path_len })
}

/// Parse and validate `mkdir <path>` (see [`parse_single_path`]).
fn parse_mkdir(rest: &str) -> Result<MkdirRequest, ShellError> {
    let (path, path_len) = parse_single_path(rest)?;
    Ok(MkdirRequest { path, path_len })
}

/// Parse and validate `rmdir <path>` (see [`parse_single_path`]).
fn parse_rmdir(rest: &str) -> Result<RmdirRequest, ShellError> {
    let (path, path_len) = parse_single_path(rest)?;
    Ok(RmdirRequest { path, path_len })
}

/// Validate the two path arguments of `mv`/`cp`: exactly two
/// well-formed absolute ramfs paths, copied into fixed buffers.
/// Existence/protection/overwrite checks are the caller's
/// live-overlay decision; nothing is moved or copied here.
/// Flags are not supported: `cp -r <src> <dst>` is three tokens
/// and fails closed as `missing`, never a recursive copy.
fn parse_two_paths(
    rest: &str,
    missing: ShellError,
) -> Result<([u8; MAX_PATH_LEN], usize, [u8; MAX_PATH_LEN], usize), ShellError> {
    let mut tokens = rest.split([' ', '\t']).filter(|t| !t.is_empty());
    let (Some(src_token), Some(dst_token), None) = (tokens.next(), tokens.next(), tokens.next())
    else {
        return Err(missing);
    };
    let (src, src_len) = parse_path_token(src_token)?;
    let (dst, dst_len) = parse_path_token(dst_token)?;
    Ok((src, src_len, dst, dst_len))
}

/// Parse and validate `mv <src> <dst>` (see [`parse_two_paths`]).
fn parse_mv(rest: &str) -> Result<RenameRequest, ShellError> {
    let (src, src_len, dst, dst_len) = parse_two_paths(rest, ShellError::MissingMovePaths)?;
    Ok(RenameRequest {
        src,
        src_len,
        dst,
        dst_len,
    })
}

/// Parse and validate `cp <src> <dst>` (see [`parse_two_paths`]).
fn parse_cp(rest: &str) -> Result<CopyRequest, ShellError> {
    let (src, src_len, dst, dst_len) = parse_two_paths(rest, ShellError::MissingCopyPaths)?;
    Ok(CopyRequest {
        src,
        src_len,
        dst,
        dst_len,
    })
}

/// Parse `echo`'s rest: plain text prints verbatim (`Ok(None)`);
/// a standalone `>` token turns it into a truncate-redirect
/// request and a standalone `>>` token into an append-redirect
/// request, each carrying the text before the operator
/// (verbatim, trailing separators trimmed) plus one trailing
/// newline -- exactly what plain `echo` would have printed.
/// Fail-closed: a second redirect operator (either kind), a
/// missing path, or tokens after the path are
/// [`ShellError::InvalidRedirect`]; a malformed path is
/// [`ShellError::InvalidPath`]. An operator glued to other
/// characters (`a>b`, `a>>b`, `2>`) is ordinary text, so
/// existing plain-echo behavior is preserved. Nothing is
/// written here; existence/protection/full/cap checks are the
/// caller's live-overlay decision.
fn parse_echo(rest: &str) -> Result<Option<WriteRequest>, ShellError> {
    // Find the standalone `>` / `>>` token, if any, with its
    // byte range and append flag.
    let mut operator: Option<(usize, usize, bool)> = None;
    let mut offset = 0usize;
    for token in rest.split([' ', '\t']) {
        let start = offset;
        offset += token.len() + 1;
        if token.is_empty() {
            continue;
        }
        if token == ">" || token == ">>" {
            if operator.is_some() {
                return Err(ShellError::InvalidRedirect);
            }
            operator = Some((start, start + token.len(), token == ">>"));
        }
    }
    let Some((op_start, op_end, append)) = operator else {
        return Ok(None);
    };
    let text = trim_separators(&rest[..op_start]);
    let after = trim_separators(&rest[op_end..]);
    if after.is_empty() || after.contains([' ', '\t']) {
        return Err(ShellError::InvalidRedirect);
    }
    let (path, path_len) = parse_path_token(after)?;
    let mut request = WriteRequest {
        path,
        path_len,
        content: [0; MAX_SHELL_LINE],
        content_len: text.len() + 1,
        append,
    };
    // text is part of one bounded line, so text + newline fits.
    request.content[..text.len()].copy_from_slice(text.as_bytes());
    request.content[text.len()] = b'\n';
    Ok(Some(request))
}

fn write_file_contents(
    snapshot: &ShellSnapshot<'_>,
    rest: &str,
    output: &mut ShellOutput<'_>,
) -> Result<(), ShellError> {
    if rest.is_empty() || rest.contains([' ', '\t']) {
        return Err(ShellError::MissingPath);
    }
    let data = snapshot
        .ramfs
        .lookup(rest.as_bytes())
        .map_err(map_ramfs_error)?;
    // Only printable UTF-8 text (plus \n/\t) goes to the console; an ELF
    // program or other binary is reported, never dumped raw.
    let text = core::str::from_utf8(data).map_err(|_| ShellError::NotText)?;
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(ShellError::NotText);
    }
    output.write_str(text);
    if !text.ends_with('\n') {
        output.write_str("\n");
    }
    Ok(())
}

/// Render one capability set exactly as the manifest spells it:
/// `none`, `spawn`, `fs-write`, or `spawn,fs-write`.
fn caps_name(caps: ProcessCaps) -> &'static str {
    match (
        caps.contains(ProcessCaps::SPAWN),
        caps.contains(ProcessCaps::FS_WRITE),
    ) {
        (true, true) => "spawn,fs-write",
        (true, false) => "spawn",
        (false, true) => "fs-write",
        (false, false) => "none",
    }
}

/// Effective grant for `program` on the paths the shell user can
/// actually reach: `bootstrap`/`shell` under their own ceilings,
/// anything else as a shell-run child (the shell's granted caps
/// with `spawn` dropped by `child_caps`, then intersected with the
/// verified policy entry). No entry, or an unverified manifest,
/// is `none` — this is `cap_policy::granted_caps`, the same
/// function every real grant site calls, not a display copy.
fn effective_caps(program: &[u8], shell_granted: ProcessCaps) -> ProcessCaps {
    if program == b"bootstrap" {
        granted_caps(program, ProcessCaps::BOOTSTRAP)
    } else if program == b"shell" {
        shell_granted
    } else {
        granted_caps(program, shell_granted.child_caps())
    }
}

fn write_caps(rest: &str, output: &mut ShellOutput<'_>) -> Result<(), ShellError> {
    if rest.contains([' ', '\t']) {
        return Err(ShellError::UnexpectedArguments);
    }
    // The manifest is re-verified on every invocation, exactly as
    // on every real grant; a refusal is reported, never papered
    // over with the unverified contents.
    let shell_granted = granted_caps(b"shell", ProcessCaps::SHELL);
    match verified_policy() {
        Err(error) => {
            output.write_str("cap-policy ");
            if let Ok(path) = core::str::from_utf8(CAP_POLICY_PATH) {
                output.write_str(path);
            }
            output.write_str(" integrity=FAIL reason=");
            output.write_str(error.as_str());
            output.write_str(" (fail-closed: every program is granted none)\n");
            output.write_str("shell granted: ");
            output.write_str(caps_name(shell_granted));
            output.write_str("\n");
            if !rest.is_empty() {
                output.write_str(rest);
                output.write_str(" policy=unverified effective=");
                output.write_str(caps_name(effective_caps(rest.as_bytes(), shell_granted)));
                output.write_str("\n");
            }
        }
        Ok(policy) => {
            output.write_str("cap-policy ");
            if let Ok(path) = core::str::from_utf8(CAP_POLICY_PATH) {
                output.write_str(path);
            }
            output.write_str(" sha256=");
            for byte in CAP_POLICY_SHA256 {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                let pair = [HEX[(byte >> 4) as usize], HEX[(byte & 0x0f) as usize]];
                if let Ok(text) = core::str::from_utf8(&pair) {
                    output.write_str(text);
                }
            }
            output.write_str(" integrity=verified entries=");
            output.write_u64(policy.entry_count() as u64);
            output.write_str("\n");
            output.write_str("shell granted: ");
            output.write_str(caps_name(shell_granted));
            output.write_str(" (policy shell entry under SHELL ceiling)\n");
            if rest.is_empty() {
                output.write_str("PROGRAM POLICY EFFECTIVE\n");
                let mut index = 0usize;
                while let Some((program, policy_caps)) = policy.entry_at(index) {
                    index += 1;
                    if let Ok(program) = core::str::from_utf8(program) {
                        output.write_str(program);
                    }
                    output.write_str(" ");
                    output.write_str(caps_name(policy_caps));
                    output.write_str(" ");
                    output.write_str(caps_name(effective_caps(program, shell_granted)));
                    output.write_str("\n");
                }
                output.write_str(
                    "(effective: bootstrap/shell under own ceiling; /bin/* as shell-run child, spawn dropped; no-entry programs get none)\n",
                );
            } else {
                output.write_str(rest);
                output.write_str(" policy=");
                match policy.caps_for(rest.as_bytes()) {
                    Some(policy_caps) => output.write_str(caps_name(policy_caps)),
                    None => output.write_str("no-entry"),
                }
                output.write_str(" effective=");
                output.write_str(caps_name(effective_caps(rest.as_bytes(), shell_granted)));
                output.write_str("\n");
            }
        }
    }
    Ok(())
}

fn write_syscalls(output: &mut ShellOutput<'_>) {
    // Numbers come from the ABI enum itself so this listing cannot drift
    // from the real assignments. Dispatch status mirrors the live
    // `syscall::cell_dispatch`: yield/exit/spawn/read/write/wait/open/
    // close/spawn-path/stat/readdir/create/unlink/truncate/seek/mkdir/
    // rmdir/rename run for the
    // per-process-CR3 cell; ipc/map/unmap fail closed until their
    // contracts exist.
    let calls = [
        (Syscall::Yield, "yield", true),
        (Syscall::Exit, "exit", true),
        (Syscall::Spawn, "spawn", true),
        (Syscall::IpcSend, "ipc-send", false),
        (Syscall::IpcRecv, "ipc-recv", false),
        (Syscall::Map, "map", false),
        (Syscall::Unmap, "unmap", false),
        (Syscall::Read, "read", true),
        (Syscall::Write, "write", true),
        (Syscall::Wait, "wait", true),
        (Syscall::Open, "open", true),
        (Syscall::Close, "close", true),
        (Syscall::SpawnPath, "spawn-path", true),
        (Syscall::Stat, "stat", true),
        (Syscall::ReadDir, "readdir", true),
        (Syscall::Create, "create", true),
        (Syscall::Unlink, "unlink", true),
        (Syscall::Truncate, "truncate", true),
        (Syscall::Seek, "seek", true),
        (Syscall::Mkdir, "mkdir", true),
        (Syscall::Rmdir, "rmdir", true),
        (Syscall::Rename, "rename", true),
    ];
    for (call, name, implemented) in calls {
        output.write_u64(call as u64);
        output.write_str(" ");
        output.write_str(name);
        if implemented {
            output.write_str(" implemented for Ring 3 cell process\n");
        } else {
            output.write_str(" recognized; dispatch not implemented (fails closed)\n");
        }
    }
    output.write_str("bootstrap hello is reserved for the Ring 3 smoke check, not public ABI\n");
}

const fn process_state_name(state: ProcessState) -> &'static str {
    match state {
        ProcessState::Created => "created",
        ProcessState::Runnable => "runnable",
        ProcessState::Running => "running",
        ProcessState::Blocked => "blocked",
        ProcessState::Exited => "exited",
    }
}

const fn cell_kind_name(kind: CellKind) -> &'static str {
    match kind {
        CellKind::KernelCore => "kernel-core",
        CellKind::Memory => "memory",
        CellKind::Process => "process",
        CellKind::Scheduler => "scheduler",
        CellKind::Driver => "driver",
        CellKind::Storage => "storage",
        CellKind::Network => "network",
        CellKind::Security => "security",
        CellKind::Service => "service",
        CellKind::UserInterface => "user-interface",
        CellKind::Application => "application",
        CellKind::Virtualization => "virtualization",
    }
}

const fn cell_state_name(state: CellState) -> &'static str {
    match state {
        CellState::Declared => "declared",
        CellState::Admitted => "admitted",
        CellState::Starting => "starting",
        CellState::Running => "running",
        CellState::Stopping => "stopping",
        CellState::Stopped => "stopped",
        CellState::Failed => "failed",
        CellState::Quarantined => "quarantined",
    }
}

const fn cell_health_name(health: CellHealth) -> &'static str {
    match health {
        CellHealth::Unknown => "unknown",
        CellHealth::Healthy => "healthy",
        CellHealth::Degraded => "degraded",
        CellHealth::Unresponsive => "unresponsive",
        CellHealth::Faulted => "faulted",
        CellHealth::Stopped => "stopped",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::{CellManager, CellQuota, CellRecoveryPolicy, CellSpec};
    use crate::process::context::{CpuContext, ProcessContext};
    use crate::process::{ProcessId, ProcessManager, ResourceBudget};
    use crate::system_contract::CapabilitySet;

    fn run(
        line: &[u8],
        snapshot: &ShellSnapshot<'_>,
    ) -> (Result<ShellAction, ShellError>, [u8; 2048], usize) {
        let mut buffer = [0u8; 2048];
        let (result, len) = {
            let mut output = ShellOutput::new(&mut buffer);
            let result = execute(line, snapshot, &mut output);
            (result, output.as_bytes().len())
        };
        (result, buffer, len)
    }

    fn text(buffer: &[u8; 2048], len: usize) -> &str {
        core::str::from_utf8(&buffer[..len]).unwrap()
    }

    fn contains(haystack: &str, needle: &str) -> bool {
        haystack
            .as_bytes()
            .windows(needle.len())
            .any(|w| w == needle.as_bytes())
    }

    /// Real managers with two registered processes and one declared cell,
    /// so `ps`/`cells` render actual kernel state, not fixtures invented
    /// by the shell.
    fn managers() -> (ProcessManager<4>, CellManager<4>) {
        let mut processes = ProcessManager::<4>::new();
        for id in [1u64, 2] {
            let descriptor = ProcessDescriptor {
                id: ProcessId(id),
                state: ProcessState::Created,
                budget: ResourceBudget {
                    cpu_ticks: 100,
                    memory_bytes: 8192,
                    ipc_messages: 4,
                },
            };
            let context =
                ProcessContext::new(ProcessId(id), CpuContext::kernel_entry(0x1000, 0x2000, 0));
            processes.register(descriptor, context).unwrap();
        }
        let mut cells = CellManager::<4>::new();
        let spec = CellSpec::new(
            CellKind::Service,
            ProcessId(1),
            CapabilitySet::EMPTY,
            CapabilitySet::EMPTY,
            CellQuota::new(10, 1024, 1),
            CellRecoveryPolicy::new(1),
        );
        cells.register(spec, &processes).unwrap();
        (processes, cells)
    }

    #[test]
    fn help_lists_every_command_and_topics_resolve() {
        let snapshot = ShellSnapshot::empty();
        let (result, buffer, len) = run(b"help", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        let out = text(&buffer, len);
        for (name, _) in COMMANDS {
            assert!(contains(out, name), "help must list {name}");
        }

        let (result, buffer, len) = run(b"help ps\r\n", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(text(&buffer, len), "ps - processes"));

        let (result, _, _) = run(b"help bogus", &snapshot);
        assert_eq!(result, Err(ShellError::UnknownHelpTopic));
        let (result, _, _) = run(b"help ps extra", &snapshot);
        assert_eq!(result, Err(ShellError::UnexpectedArguments));
    }

    #[test]
    fn echo_prints_rest_verbatim_including_unicode() {
        let snapshot = ShellSnapshot::empty();
        let (result, buffer, len) = run("echo  բարև   cell\n".as_bytes(), &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(text(&buffer, len), "բարև   cell\n");

        let (result, buffer, len) = run(b"echo", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(text(&buffer, len), "\n");
    }

    #[test]
    fn version_reports_real_crate_and_cell_abi_versions() {
        let snapshot = ShellSnapshot::empty();
        let (result, buffer, len) = run(b"version", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        let out = text(&buffer, len);
        assert!(contains(out, env!("CARGO_PKG_VERSION")));
        assert!(contains(out, "CELL ABI 1.1"));
    }

    #[test]
    fn uname_reports_kernel_name_version_and_arch() {
        let snapshot = ShellSnapshot::empty();
        let (result, buffer, len) = run(b"uname", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        let out = text(&buffer, len);
        assert!(contains(out, "AWEOS CellKernel"));
        assert!(contains(out, env!("CARGO_PKG_VERSION")));
        assert!(contains(out, "bare-metal"));
    }

    #[test]
    fn meminfo_reports_kernel_counts() {
        let snapshot = ShellSnapshot {
            kernel_threads: 3,
            process_total: 2,
            cell_total: 1,
            scheduler_ticks: 42,
            ..ShellSnapshot::empty()
        };
        let (result, buffer, len) = run(b"meminfo", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        let out = text(&buffer, len);
        assert!(contains(out, "kernel threads: 3"));
        assert!(contains(out, "processes: 2"));
        assert!(contains(out, "cells: 1"));
        assert!(contains(out, "scheduler ticks: 42"));
    }

    #[test]
    fn compat_lists_all_os_engines() {
        let snapshot = ShellSnapshot::empty();
        let (result, buffer, len) = run(b"compat", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        let out = text(&buffer, len);
        assert!(contains(out, "linux"));
        assert!(contains(out, "windows"));
        assert!(contains(out, "macos"));
        assert!(contains(out, "android"));
        assert!(contains(out, "wlin"));
        assert!(contains(out, "ENOSYS"));
    }

    #[test]
    fn ps_and_cells_render_real_manager_state() {
        let (processes, cells) = managers();
        let mut process_slots = [None; 4];
        let process_total = processes.descriptors_snapshot(&mut process_slots);
        let mut cell_slots = [None; 4];
        let cell_total = cells.descriptors_snapshot(&mut cell_slots);
        assert_eq!(process_total, 2);
        assert_eq!(cell_total, 1);
        let snapshot = ShellSnapshot {
            processes: &process_slots,
            process_total,
            cells: &cell_slots,
            cell_total,
            scheduler_ticks: processes.scheduler_ticks(),
            kernel_threads: 3,
            ..ShellSnapshot::empty()
        };

        let (result, buffer, len) = run(b"ps", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        let out = text(&buffer, len);
        assert!(contains(out, "1 created 100 8192 4\n"));
        assert!(contains(out, "2 created 100 8192 4\n"));
        assert!(!contains(out, "not shown"));

        let (result, buffer, len) = run(b"cells", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(
            text(&buffer, len),
            "1 service 1 declared unknown 0\n"
        ));
    }

    #[test]
    fn truncated_snapshot_is_reported_not_hidden() {
        let (processes, _) = managers();
        let mut process_slots = [None; 1];
        let process_total = processes.descriptors_snapshot(&mut process_slots);
        assert_eq!(process_total, 2);
        let snapshot = ShellSnapshot {
            processes: &process_slots,
            process_total,
            ..ShellSnapshot::empty()
        };
        let (result, buffer, len) = run(b"ps", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(
            text(&buffer, len),
            "(1 more processes not shown; snapshot buffer too small)"
        ));
    }

    #[test]
    fn threads_reports_snapshot_kernel_thread_count() {
        let snapshot = ShellSnapshot {
            kernel_threads: 4,
            ..ShellSnapshot::empty()
        };
        let (result, buffer, len) = run(b"threads", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(
            text(&buffer, len),
            "kernel threads: 4 (ring-0, shared kernel address space; not processes)\n"
        ));
        let (result, _, _) = run(b"threads extra", &snapshot);
        assert_eq!(result, Err(ShellError::UnexpectedArguments));
        let (result, buffer, len) = run(b"help threads", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(text(&buffer, len), "threads - registered"));
    }

    #[test]
    fn empty_snapshot_says_so_instead_of_inventing_entries() {
        let snapshot = ShellSnapshot::empty();
        let (_, buffer, len) = run(b"ps", &snapshot);
        assert!(contains(text(&buffer, len), "(no processes in snapshot)"));
        let (_, buffer, len) = run(b"cells", &snapshot);
        assert!(contains(text(&buffer, len), "(no cells in snapshot)"));
    }

    #[test]
    fn syscalls_report_abi_numbers_and_fail_closed_status() {
        let snapshot = ShellSnapshot::empty();
        let (result, buffer, len) = run(b"syscalls", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        let out = text(&buffer, len);
        assert!(contains(out, "0 yield implemented for Ring 3"));
        assert!(contains(
            out,
            "3 ipc-send recognized; dispatch not implemented"
        ));
        assert!(contains(out, "9 wait implemented"));
        assert!(contains(out, "10 open implemented"));
        assert!(contains(out, "12 spawn-path implemented"));
        assert!(contains(out, "13 stat implemented"));
        assert!(contains(out, "14 readdir implemented"));
        assert!(contains(out, "15 create implemented"));
        assert!(contains(out, "16 unlink implemented"));
        assert!(contains(out, "17 truncate implemented"));
        assert!(contains(out, "18 seek implemented"));
        assert!(contains(out, "19 mkdir implemented"));
        assert!(contains(out, "20 rmdir implemented"));
        assert!(contains(out, "21 rename implemented"));
        assert!(contains(out, "8 write implemented for Ring 3 cell process"));
        assert!(contains(out, "1 exit implemented for Ring 3 cell process"));
        assert!(contains(out, "not public ABI"));
    }

    #[test]
    fn caps_reports_verified_policy_and_effective_grants() {
        let snapshot = ShellSnapshot::empty();
        let (result, buffer, len) = run(b"caps", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        let out = text(&buffer, len);
        // Real embedded manifest, re-verified on this invocation.
        assert!(contains(out, "cap-policy /etc/cap-policy sha256=03a9206d"));
        assert!(contains(out, "integrity=verified entries=7"));
        assert!(contains(out, "shell granted: spawn,fs-write"));
        assert!(contains(out, "bootstrap spawn,fs-write spawn,fs-write\n"));
        assert!(contains(out, "shell spawn,fs-write spawn,fs-write\n"));
        assert!(contains(out, "/bin/hello-elf none none\n"));
        // Policy allows spawn, but a shell-run child can never hold
        // it: effective drops spawn, exactly like the real grant.
        assert!(contains(out, "/bin/spawn-parent spawn,fs-write fs-write\n"));
        assert!(contains(out, "/bin/spawn-child fs-write fs-write\n"));
        assert!(contains(out, "/bin/file-reader none none\n"));
        assert!(contains(out, "/bin/fs-tool fs-write fs-write\n"));
        assert!(contains(out, "no-entry programs get none"));
    }

    #[test]
    fn caps_program_lookup_is_fail_closed_for_no_entry() {
        let snapshot = ShellSnapshot::empty();
        let (result, buffer, len) = run(b"caps /bin/fs-tool", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(
            text(&buffer, len),
            "/bin/fs-tool policy=fs-write effective=fs-write\n"
        ));
        let (result, buffer, len) = run(b"caps /bin/spawn-parent", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(
            text(&buffer, len),
            "/bin/spawn-parent policy=spawn,fs-write effective=fs-write\n"
        ));
        // An ELF under writable /tmp has no entry: none, honestly.
        let (result, buffer, len) = run(b"caps /tmp/fs-tool", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(
            text(&buffer, len),
            "/tmp/fs-tool policy=no-entry effective=none\n"
        ));
        let (result, buffer, len) = run(b"caps shell", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(
            text(&buffer, len),
            "shell policy=spawn,fs-write effective=spawn,fs-write\n"
        ));
        let (result, _, _) = run(b"caps /bin/fs-tool extra", &snapshot);
        assert_eq!(result, Err(ShellError::UnexpectedArguments));
        let (result, buffer, len) = run(b"help caps", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(text(&buffer, len), "caps [program] - verified"));
    }

    #[test]
    fn uptime_reports_ticks_without_claiming_wall_time() {
        let snapshot = ShellSnapshot {
            scheduler_ticks: 42,
            ..ShellSnapshot::empty()
        };
        let (result, buffer, len) = run(b"uptime", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(
            text(&buffer, len),
            "scheduler ticks: 42 (tick duration not calibrated; not wall-clock uptime)\n"
        );
    }

    #[test]
    fn exit_only_requests_leaving() {
        let snapshot = ShellSnapshot::empty();
        let (result, _, len) = run(b"exit", &snapshot);
        assert_eq!(result, Ok(ShellAction::ExitRequested));
        assert_eq!(len, 0, "exit must not claim a process exited");
        let (result, _, _) = run(b"exit now", &snapshot);
        assert_eq!(result, Err(ShellError::UnexpectedArguments));
    }

    #[test]
    fn ls_and_cat_browse_the_real_boot_ramfs() {
        let snapshot = ShellSnapshot::empty();
        let (result, buffer, len) = run(b"ls", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        let out = text(&buffer, len);
        for file in crate::ramfs::BOOT_RAMFS.files() {
            assert!(contains(out, file.path), "ls must list {}", file.path);
        }
        assert!(contains(out, "9 files"));
        assert!(contains(out, "embedded read-only base + writable /tmp"));

        let (result, buffer, len) = run(b"cat /etc/motd", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(
            text(&buffer, len),
            "hello from ramfs /etc/motd via read syscall\n"
        );
        let (result, buffer, len) = run(b"cat /etc/awe-release", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(text(&buffer, len), "NAME=Cellkernel"));

        // Fail closed: binary, missing, traversal, missing/extra path.
        assert_eq!(
            run(b"cat /bin/hello-elf", &snapshot).0,
            Err(ShellError::NotText)
        );
        assert_eq!(
            run(b"cat /etc/nope", &snapshot).0,
            Err(ShellError::NoSuchFile)
        );
        assert_eq!(
            run(b"cat /etc/../etc/motd", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        assert_eq!(
            run(b"cat etc/motd", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        assert_eq!(run(b"cat", &snapshot).0, Err(ShellError::MissingPath));
        assert_eq!(
            run(b"cat /etc/motd extra", &snapshot).0,
            Err(ShellError::MissingPath)
        );
        assert_eq!(
            run(b"ls /etc", &snapshot).0,
            Err(ShellError::UnexpectedArguments)
        );
    }

    #[test]
    fn ls_cat_use_snapshot_ramfs_not_a_hardcoded_list() {
        use crate::ramfs::{RamFile, RamFs, WritableRamFs};
        static FILES: &[RamFile] = &[RamFile::new("/x.txt", b"snapshot file")];
        let mut overlay = WritableRamFs::new();
        let (index, generation) = overlay.create(b"/tmp/note.txt").unwrap();
        overlay
            .write_at(index, generation, 0, b"hello tmp\n")
            .unwrap();
        let snapshot = ShellSnapshot {
            ramfs: FsView::new(RamFs::new(FILES), &overlay),
            ..ShellSnapshot::empty()
        };
        let (_, buffer, len) = run(b"ls", &snapshot);
        let out = text(&buffer, len);
        assert!(contains(out, "/x.txt 13\n"));
        assert!(contains(out, "/tmp/note.txt 10 writable\n"));
        assert!(!contains(out, "/etc/motd"));
        let (result, buffer, len) = run(b"cat /x.txt", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(text(&buffer, len), "snapshot file\n");
        let (result, buffer, len) = run(b"cat /tmp/note.txt", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(text(&buffer, len), "hello tmp\n");
    }

    #[test]
    fn stat_reports_ramfs_metadata_and_fails_closed() {
        let snapshot = ShellSnapshot::empty();
        let (result, buffer, len) = run(b"stat /etc/motd", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(
            text(&buffer, len),
            "/etc/motd size=44 kind=file writable=0 children=0 caps=none\n"
        );
        let (result, buffer, len) = run(b"stat /bin", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(
            text(&buffer, len),
            "/bin size=0 kind=directory writable=0 children=5 caps=none\n"
        );
        // A program path shows its verified policy entry.
        let (result, buffer, len) = run(b"stat /bin/fs-tool", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(text(&buffer, len), " caps=fs-write\n"));
        let (result, buffer, len) = run(b"stat /tmp", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(text(&buffer, len), "kind=directory writable=1"));
        assert_eq!(run(b"stat", &snapshot).0, Err(ShellError::MissingPath));
        assert_eq!(
            run(b"stat /etc/nope", &snapshot).0,
            Err(ShellError::NoSuchFile)
        );
        assert_eq!(
            run(b"stat /etc/../etc/motd", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
    }

    #[test]
    fn wc_counts_real_ramfs_bytes_and_fails_closed() {
        use crate::ramfs::WritableRamFs;
        let snapshot = ShellSnapshot::empty();
        // Boot base file: exact counts of the real embedded bytes.
        let (result, buffer, len) = run(b"wc /etc/motd", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(text(&buffer, len), "/etc/motd lines=1 words=7 bytes=44\n");
        // Binary files are counted, not refused (only counts shown).
        let (result, buffer, len) = run(b"wc /bin/hello-elf", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(text(&buffer, len).starts_with("/bin/hello-elf lines="));
        assert!(contains(text(&buffer, len), " bytes="));

        // Overlay /tmp files: unterminated last line counts words
        // and bytes but not as a line; empty and whitespace-only
        // files count zero words.
        let mut overlay = WritableRamFs::new();
        overlay
            .write_file(b"/tmp/note.txt", b"one two\nthree\tfour\r\nfive")
            .unwrap();
        overlay.write_file(b"/tmp/empty.txt", b"").unwrap();
        overlay.write_file(b"/tmp/blank.txt", b"  \n\t\n").unwrap();
        let snapshot = ShellSnapshot {
            ramfs: FsView::new(crate::ramfs::BOOT_RAMFS, &overlay),
            ..ShellSnapshot::empty()
        };
        let (result, buffer, len) = run(b"wc /tmp/note.txt", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(
            text(&buffer, len),
            "/tmp/note.txt lines=2 words=5 bytes=24\n"
        );
        let (result, buffer, len) = run(b"wc /tmp/empty.txt", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(
            text(&buffer, len),
            "/tmp/empty.txt lines=0 words=0 bytes=0\n"
        );
        let (result, buffer, len) = run(b"wc /tmp/blank.txt", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(
            text(&buffer, len),
            "/tmp/blank.txt lines=2 words=0 bytes=5\n"
        );

        // Fail closed, with no partial output: missing/extra path,
        // flags, missing file, traversal, relative path, directory.
        for (line, error) in [
            (&b"wc"[..], ShellError::MissingPath),
            (&b"wc /etc/motd extra"[..], ShellError::MissingPath),
            (&b"wc -l /etc/motd"[..], ShellError::MissingPath),
            (&b"wc /etc/nope"[..], ShellError::NoSuchFile),
            (&b"wc /etc/../etc/motd"[..], ShellError::InvalidPath),
            (&b"wc etc/motd"[..], ShellError::InvalidPath),
            (&b"wc /bin"[..], ShellError::IsDirectory),
            (&b"wc /tmp"[..], ShellError::IsDirectory),
        ] {
            let (result, _, len) = run(line, &snapshot);
            assert_eq!(result, Err(error), "line {line:?}");
            assert_eq!(len, 0, "rejection must write no output: {line:?}");
        }

        let (result, buffer, len) = run(b"help wc", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(text(&buffer, len), "wc <path> - count"));
    }

    #[test]
    fn grep_prints_matching_ramfs_lines_and_fails_closed() {
        use crate::ramfs::WritableRamFs;
        let snapshot = ShellSnapshot::empty();
        // Boot base files: exact matching lines of the real bytes,
        // literal and case-sensitive.
        let (result, buffer, len) = run(b"grep ramfs /etc/motd", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(
            text(&buffer, len),
            "hello from ramfs /etc/motd via read syscall\n"
        );
        let (result, buffer, len) = run(b"grep VERSION /etc/awe-release", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(text(&buffer, len), "VERSION=wave-11\n");
        // No match (including wrong case) is success, no output.
        for line in [&b"grep version /etc/awe-release"[..], b"grep zzz /etc/motd"] {
            let (result, _, len) = run(line, &snapshot);
            assert_eq!(result, Ok(ShellAction::None), "line {line:?}");
            assert_eq!(len, 0, "no match must print nothing: {line:?}");
        }

        // Overlay /tmp files: every matching line in order, the
        // final unterminated line included and newline-terminated;
        // a dash inside the pattern is literal, not a flag.
        let mut overlay = WritableRamFs::new();
        overlay
            .write_file(b"/tmp/log.txt", b"alpha one\nbeta two\nalpha three")
            .unwrap();
        overlay
            .write_file(b"/tmp/caps.txt", b"fs-write on\nfs read\n")
            .unwrap();
        overlay.write_file(b"/tmp/empty.txt", b"").unwrap();
        overlay
            .write_file(b"/tmp/uni.txt", "բարև cell\nhello\n".as_bytes())
            .unwrap();
        let snapshot = ShellSnapshot {
            ramfs: FsView::new(crate::ramfs::BOOT_RAMFS, &overlay),
            ..ShellSnapshot::empty()
        };
        let (result, buffer, len) = run(b"grep alpha /tmp/log.txt", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(text(&buffer, len), "alpha one\nalpha three\n");
        let (result, buffer, len) = run(b"grep fs-write /tmp/caps.txt", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(text(&buffer, len), "fs-write on\n");
        let (result, buffer, len) = run("grep բարև /tmp/uni.txt".as_bytes(), &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(text(&buffer, len), "բարև cell\n");
        let (result, _, len) = run(b"grep alpha /tmp/empty.txt", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(len, 0);

        // Fail closed, with zero partial output: missing/extra
        // tokens, empty pattern (collapses to one token), flags,
        // missing file, traversal, relative path, directory, and
        // a binary file (never a partial raw dump).
        for (line, error) in [
            (&b"grep"[..], ShellError::MissingGrepArgs),
            (&b"grep alpha"[..], ShellError::MissingGrepArgs),
            (&b"grep  /tmp/log.txt"[..], ShellError::MissingGrepArgs),
            (
                &b"grep alpha /tmp/log.txt extra"[..],
                ShellError::MissingGrepArgs,
            ),
            (&b"grep -i /etc/motd"[..], ShellError::MissingGrepArgs),
            (&b"grep -i ramfs /etc/motd"[..], ShellError::MissingGrepArgs),
            (&b"grep -- /etc/motd"[..], ShellError::MissingGrepArgs),
            (&b"grep alpha /tmp/nope.txt"[..], ShellError::NoSuchFile),
            (&b"grep ramfs /etc/../etc/motd"[..], ShellError::InvalidPath),
            (&b"grep ramfs etc/motd"[..], ShellError::InvalidPath),
            (&b"grep alpha /bin"[..], ShellError::IsDirectory),
            (&b"grep alpha /tmp"[..], ShellError::IsDirectory),
            (&b"grep ELF /bin/hello-elf"[..], ShellError::NotText),
        ] {
            let (result, _, len) = run(line, &snapshot);
            assert_eq!(result, Err(error), "line {line:?}");
            assert_eq!(len, 0, "rejection must write no output: {line:?}");
        }

        // Bounded output is atomic too: matches that do not fit
        // the caller's buffer refuse whole (no truncated prefix),
        // while an exact fit succeeds. Matches here are
        // "alpha one\n" + "alpha three\n" = 22 bytes.
        let mut small = [0u8; 21];
        let (result, len) = {
            let mut output = ShellOutput::new(&mut small);
            let result = execute(b"grep alpha /tmp/log.txt", &snapshot, &mut output);
            (result, output.as_bytes().len())
        };
        assert_eq!(result, Err(ShellError::OutputTooSmall));
        assert_eq!(len, 0, "oversized matches must write no output");
        let mut exact = [0u8; 22];
        let (result, len) = {
            let mut output = ShellOutput::new(&mut exact);
            let result = execute(b"grep alpha /tmp/log.txt", &snapshot, &mut output);
            (result, output.as_bytes().len())
        };
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(&exact[..len], b"alpha one\nalpha three\n");

        let (result, buffer, len) = run(b"help grep", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(
            text(&buffer, len),
            "grep <pattern> <path> - print"
        ));
    }

    #[test]
    fn run_only_requests_with_validated_path_and_argv() {
        let snapshot = ShellSnapshot::empty();
        // argv[0] is the basename; user args follow.
        let (result, _, len) = run(b"run /bin/fs-tool", &snapshot);
        let Ok(ShellAction::RunRequested(request)) = result else {
            panic!("run must request, got {result:?}");
        };
        assert_eq!(request.path(), b"/bin/fs-tool");
        assert_eq!(request.argc(), 1);
        assert_eq!(request.arg(0), b"fs-tool");
        assert_eq!(len, 0, "run must not claim a program ran");
        let (result, _, _) = run(b"run /bin/spawn-child hello-from-parent 42", &snapshot);
        let Ok(ShellAction::RunRequested(request)) = result else {
            panic!("run with args must request, got {result:?}");
        };
        assert_eq!(request.argc(), 3);
        assert_eq!(request.arg(0), b"spawn-child");
        assert_eq!(request.arg(1), b"hello-from-parent");
        assert_eq!(request.arg(2), b"42");
        // A text file is a valid request; the caller's loader check
        // reports the not-an-ELF refusal honestly.
        assert!(matches!(
            run(b"run /etc/motd", &snapshot).0,
            Ok(ShellAction::RunRequested(_))
        ));
        // Fail closed: missing/unknown/traversal/directory/too many
        // or over-long/non-ASCII args.
        assert_eq!(run(b"run", &snapshot).0, Err(ShellError::MissingPath));
        assert_eq!(
            run(b"run /bin/nope", &snapshot).0,
            Err(ShellError::NoSuchFile)
        );
        assert_eq!(
            run(b"run /bin/../etc/motd", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        assert_eq!(run(b"run /bin", &snapshot).0, Err(ShellError::IsDirectory));
        assert_eq!(
            run(b"run /bin/fs-tool a b c d", &snapshot).0,
            Err(ShellError::InvalidArgument)
        );
        assert_eq!(
            run(
                b"run /bin/fs-tool aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                &snapshot
            )
            .0,
            Err(ShellError::InvalidArgument)
        );
        assert_eq!(
            run("run /bin/fs-tool բարև".as_bytes(), &snapshot).0,
            Err(ShellError::InvalidArgument)
        );
    }

    #[test]
    fn rmdir_only_requests_with_validated_path() {
        let snapshot = ShellSnapshot::empty();
        let (result, _, len) = run(b"rmdir /tmp/work", &snapshot);
        let Ok(ShellAction::RmdirRequested(request)) = result else {
            panic!("rmdir must request, got {result:?}");
        };
        assert_eq!(request.path(), b"/tmp/work");
        assert_eq!(len, 0, "rmdir must not claim a directory was removed");
        // Protected/well-formed paths still request; the caller's
        // live overlay refuses them and reports it.
        assert!(matches!(
            run(b"rmdir /tmp", &snapshot).0,
            Ok(ShellAction::RmdirRequested(_))
        ));
        // Fail closed: missing/extra/traversal/relative paths.
        assert_eq!(run(b"rmdir", &snapshot).0, Err(ShellError::MissingPath));
        assert_eq!(
            run(b"rmdir /tmp/a /tmp/b", &snapshot).0,
            Err(ShellError::MissingPath)
        );
        assert_eq!(
            run(b"rmdir /tmp/../etc", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        assert_eq!(
            run(b"rmdir tmp/work", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        let (result, buffer, len) = run(b"help rmdir", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(text(&buffer, len), "rmdir <path>"));
    }

    #[test]
    fn mkdir_only_requests_with_validated_path() {
        let snapshot = ShellSnapshot::empty();
        let (result, _, len) = run(b"mkdir /tmp/work", &snapshot);
        let Ok(ShellAction::MkdirRequested(request)) = result else {
            panic!("mkdir must request, got {result:?}");
        };
        assert_eq!(request.path(), b"/tmp/work");
        assert_eq!(len, 0, "mkdir must not claim a directory was created");
        // Protected/well-formed paths still request; the caller's
        // live overlay refuses them and reports it.
        assert!(matches!(
            run(b"mkdir /etc/work", &snapshot).0,
            Ok(ShellAction::MkdirRequested(_))
        ));
        assert!(matches!(
            run(b"mkdir /tmp", &snapshot).0,
            Ok(ShellAction::MkdirRequested(_))
        ));
        // Fail closed: missing/extra/traversal/relative paths.
        assert_eq!(run(b"mkdir", &snapshot).0, Err(ShellError::MissingPath));
        assert_eq!(
            run(b"mkdir /tmp/a /tmp/b", &snapshot).0,
            Err(ShellError::MissingPath)
        );
        assert_eq!(
            run(b"mkdir /tmp/../etc", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        assert_eq!(
            run(b"mkdir tmp/work", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        let (result, buffer, len) = run(b"help mkdir", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(text(&buffer, len), "mkdir <path>"));
    }

    #[test]
    fn mv_only_requests_with_validated_paths() {
        let snapshot = ShellSnapshot::empty();
        let (result, _, len) = run(b"mv /tmp/note.txt /tmp/work/note.txt", &snapshot);
        let Ok(ShellAction::RenameRequested(request)) = result else {
            panic!("mv must request, got {result:?}");
        };
        assert_eq!(request.src(), b"/tmp/note.txt");
        assert_eq!(request.dst(), b"/tmp/work/note.txt");
        assert_eq!(len, 0, "mv must not claim anything was moved");
        // Protected/well-formed paths still request; the caller's
        // live overlay refuses them and reports it.
        assert!(matches!(
            run(b"mv /etc/motd /tmp/motd", &snapshot).0,
            Ok(ShellAction::RenameRequested(_))
        ));
        assert!(matches!(
            run(b"mv /tmp/a /etc/b", &snapshot).0,
            Ok(ShellAction::RenameRequested(_))
        ));
        // Fail closed: missing/extra/traversal/relative paths.
        assert_eq!(run(b"mv", &snapshot).0, Err(ShellError::MissingMovePaths));
        assert_eq!(
            run(b"mv /tmp/a", &snapshot).0,
            Err(ShellError::MissingMovePaths)
        );
        assert_eq!(
            run(b"mv /tmp/a /tmp/b /tmp/c", &snapshot).0,
            Err(ShellError::MissingMovePaths)
        );
        assert_eq!(
            run(b"mv /tmp/../etc /tmp/b", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        assert_eq!(
            run(b"mv /tmp/a tmp/b", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        let (result, buffer, len) = run(b"help mv", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(text(&buffer, len), "mv <src> <dst>"));
    }

    #[test]
    fn touch_only_requests_with_validated_path() {
        let snapshot = ShellSnapshot::empty();
        let (result, _, len) = run(b"touch /tmp/note.txt", &snapshot);
        let Ok(ShellAction::TouchRequested(request)) = result else {
            panic!("touch must request, got {result:?}");
        };
        assert_eq!(request.path(), b"/tmp/note.txt");
        assert_eq!(len, 0, "touch must not claim a file was created");
        // Protected/well-formed paths still request; the caller's
        // live overlay refuses them and reports it.
        assert!(matches!(
            run(b"touch /etc/motd", &snapshot).0,
            Ok(ShellAction::TouchRequested(_))
        ));
        // Fail closed: missing/extra/traversal/relative paths.
        assert_eq!(run(b"touch", &snapshot).0, Err(ShellError::MissingPath));
        assert_eq!(
            run(b"touch /tmp/a /tmp/b", &snapshot).0,
            Err(ShellError::MissingPath)
        );
        assert_eq!(
            run(b"touch /tmp/../etc", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        assert_eq!(
            run(b"touch tmp/note.txt", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        let (result, buffer, len) = run(b"help touch", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(text(&buffer, len), "touch <path>"));
        assert!(contains(text(&buffer, len), "never truncates"));
    }

    #[test]
    fn rm_only_requests_with_validated_path() {
        let snapshot = ShellSnapshot::empty();
        let (result, _, len) = run(b"rm /tmp/note.txt", &snapshot);
        let Ok(ShellAction::RmRequested(request)) = result else {
            panic!("rm must request, got {result:?}");
        };
        assert_eq!(request.path(), b"/tmp/note.txt");
        assert_eq!(len, 0, "rm must not claim a file was removed");
        // Protected/well-formed paths still request; the caller's
        // live overlay refuses them and reports it.
        assert!(matches!(
            run(b"rm /etc/motd", &snapshot).0,
            Ok(ShellAction::RmRequested(_))
        ));
        // Fail closed: missing/extra/traversal/relative paths, and
        // flags (no recursive/force delete exists).
        assert_eq!(run(b"rm", &snapshot).0, Err(ShellError::MissingPath));
        assert_eq!(
            run(b"rm /tmp/a /tmp/b", &snapshot).0,
            Err(ShellError::MissingPath)
        );
        assert_eq!(
            run(b"rm -f /tmp/a", &snapshot).0,
            Err(ShellError::MissingPath)
        );
        assert_eq!(
            run(b"rm /tmp/../etc", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        assert_eq!(
            run(b"rm tmp/note.txt", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        let (result, buffer, len) = run(b"help rm", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(text(&buffer, len), "rm <path>"));
    }

    #[test]
    fn cp_only_requests_with_validated_paths() {
        let snapshot = ShellSnapshot::empty();
        let (result, _, len) = run(b"cp /etc/motd /tmp/motd-copy.txt", &snapshot);
        let Ok(ShellAction::CopyRequested(request)) = result else {
            panic!("cp must request, got {result:?}");
        };
        assert_eq!(request.src(), b"/etc/motd");
        assert_eq!(request.dst(), b"/tmp/motd-copy.txt");
        assert_eq!(len, 0, "cp must not claim anything was copied");
        // Protected/well-formed paths still request; the caller's
        // live overlay refuses them and reports it.
        assert!(matches!(
            run(b"cp /tmp/a /etc/b", &snapshot).0,
            Ok(ShellAction::CopyRequested(_))
        ));
        // Fail closed: missing/extra/traversal/relative paths, and
        // flags (no recursive copy exists).
        assert_eq!(run(b"cp", &snapshot).0, Err(ShellError::MissingCopyPaths));
        assert_eq!(
            run(b"cp /etc/motd", &snapshot).0,
            Err(ShellError::MissingCopyPaths)
        );
        assert_eq!(
            run(b"cp /tmp/a /tmp/b /tmp/c", &snapshot).0,
            Err(ShellError::MissingCopyPaths)
        );
        assert_eq!(
            run(b"cp -r /etc /tmp/etc", &snapshot).0,
            Err(ShellError::MissingCopyPaths)
        );
        assert_eq!(
            run(b"cp /etc/../etc/motd /tmp/b", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        assert_eq!(
            run(b"cp /etc/motd tmp/b", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        let (result, buffer, len) = run(b"help cp", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(text(&buffer, len), "cp <src> <dst>"));
        assert!(contains(text(&buffer, len), "never overwrites"));
    }

    #[test]
    fn echo_redirect_only_requests_with_validated_path_and_content() {
        let snapshot = ShellSnapshot::empty();
        let (result, _, len) = run(b"echo hello cell > /tmp/note.txt", &snapshot);
        let Ok(ShellAction::WriteRequested(request)) = result else {
            panic!("echo redirect must request, got {result:?}");
        };
        assert_eq!(request.path(), b"/tmp/note.txt");
        assert_eq!(request.content(), b"hello cell\n");
        assert!(!request.append(), "> must truncate, not append");
        assert_eq!(len, 0, "redirect must not also print the text");
        // Text is verbatim (internal spacing, unicode); empty
        // text writes just the newline plain echo would print.
        let (result, _, _) = run("echo  բարև   cell > /tmp/hi.txt".as_bytes(), &snapshot);
        let Ok(ShellAction::WriteRequested(request)) = result else {
            panic!("echo redirect must request, got {result:?}");
        };
        assert_eq!(request.content(), "բարև   cell\n".as_bytes());
        let (result, _, _) = run(b"echo > /tmp/empty.txt", &snapshot);
        let Ok(ShellAction::WriteRequested(request)) = result else {
            panic!("echo redirect must request, got {result:?}");
        };
        assert_eq!(request.content(), b"\n");
        // Protected but well-formed paths still request; the
        // caller's live overlay refuses them and reports it.
        assert!(matches!(
            run(b"echo x > /etc/motd", &snapshot).0,
            Ok(ShellAction::WriteRequested(_))
        ));
        // Plain echo is preserved: a glued `>` is ordinary text.
        let (result, buffer, len) = run(b"echo a>b and 2>1", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(text(&buffer, len), "a>b and 2>1\n");
        // Fail closed: second operator, missing/extra path
        // tokens, malformed path. Nothing is requested.
        for line in [
            &b"echo x > /tmp/a > /tmp/b"[..],
            b"echo x >",
            b"echo x > /tmp/a extra",
            b"echo > > /tmp/a",
        ] {
            assert_eq!(
                run(line, &snapshot).0,
                Err(ShellError::InvalidRedirect),
                "line={line:?}"
            );
        }
        assert_eq!(
            run(b"echo x > tmp/a", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        assert_eq!(
            run(b"echo x > /tmp/../etc/a", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        let (result, buffer, len) = run(b"help echo", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert!(contains(
            text(&buffer, len),
            "echo [text...] [> <path> | >> <path>]"
        ));
        assert!(contains(text(&buffer, len), "> truncates, >> appends"));
    }

    #[test]
    fn echo_append_redirect_only_requests_with_validated_path_and_content() {
        let snapshot = ShellSnapshot::empty();
        let (result, _, len) = run(b"echo more cell >> /tmp/note.txt", &snapshot);
        let Ok(ShellAction::WriteRequested(request)) = result else {
            panic!("echo append redirect must request, got {result:?}");
        };
        assert_eq!(request.path(), b"/tmp/note.txt");
        assert_eq!(request.content(), b"more cell\n");
        assert!(request.append(), ">> must append, not truncate");
        assert_eq!(len, 0, "redirect must not also print the text");
        // Text is verbatim; empty text appends just the newline
        // plain echo would print.
        let (result, _, _) = run("echo  բարև   cell >> /tmp/hi.txt".as_bytes(), &snapshot);
        let Ok(ShellAction::WriteRequested(request)) = result else {
            panic!("echo append redirect must request, got {result:?}");
        };
        assert_eq!(request.content(), "բարև   cell\n".as_bytes());
        assert!(request.append());
        let (result, _, _) = run(b"echo >> /tmp/empty.txt", &snapshot);
        let Ok(ShellAction::WriteRequested(request)) = result else {
            panic!("echo append redirect must request, got {result:?}");
        };
        assert_eq!(request.content(), b"\n");
        assert!(request.append());
        // Protected but well-formed paths still request; the
        // caller's live overlay refuses them and reports it.
        let (result, _, _) = run(b"echo x >> /etc/motd", &snapshot);
        let Ok(ShellAction::WriteRequested(request)) = result else {
            panic!("echo append redirect must request, got {result:?}");
        };
        assert!(request.append());
        // Plain echo is preserved: a glued `>>` is ordinary text.
        let (result, buffer, len) = run(b"echo a>>b and 2>>1", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(text(&buffer, len), "a>>b and 2>>1\n");
        // Fail closed: second operator of either kind,
        // missing/extra path tokens, malformed path. Nothing
        // is requested.
        for line in [
            &b"echo x >> /tmp/a >> /tmp/b"[..],
            b"echo x >> /tmp/a > /tmp/b",
            b"echo x > /tmp/a >> /tmp/b",
            b"echo x >>",
            b"echo x >> /tmp/a extra",
            b"echo >> >> /tmp/a",
        ] {
            assert_eq!(
                run(line, &snapshot).0,
                Err(ShellError::InvalidRedirect),
                "line={line:?}"
            );
        }
        assert_eq!(
            run(b"echo x >> tmp/a", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
        assert_eq!(
            run(b"echo x >> /tmp/../etc/a", &snapshot).0,
            Err(ShellError::InvalidPath)
        );
    }

    #[test]
    fn parsing_fails_closed() {
        let snapshot = ShellSnapshot::empty();
        // Unknown and wrongly-cased commands. `rm` exists now, but
        // flags do not: `rm -rf /` is two tokens and fails closed
        // instead of becoming a recursive delete.
        assert_eq!(run(b"rm -rf /", &snapshot).0, Err(ShellError::MissingPath));
        assert_eq!(
            run(b"frobnicate", &snapshot).0,
            Err(ShellError::UnknownCommand)
        );
        assert_eq!(run(b"HELP", &snapshot).0, Err(ShellError::UnknownCommand));
        assert_eq!(
            run(b"ps aux", &snapshot).0,
            Err(ShellError::UnexpectedArguments)
        );
        // Invalid UTF-8 and control characters (including escape sequences
        // and an interior newline smuggling a second command).
        assert_eq!(
            run(b"echo \xff\xfe", &snapshot).0,
            Err(ShellError::InvalidUtf8)
        );
        assert_eq!(
            run(b"echo \x1b[31mred", &snapshot).0,
            Err(ShellError::InvalidCharacter)
        );
        assert_eq!(
            run(b"echo hi\nexit", &snapshot).0,
            Err(ShellError::InvalidCharacter)
        );
        assert_eq!(
            run(b"echo a\0b", &snapshot).0,
            Err(ShellError::InvalidCharacter)
        );
        // Oversized input is rejected whole, at exactly the boundary.
        let mut line = [b'a'; MAX_SHELL_LINE + 1];
        assert_eq!(run(&line, &snapshot).0, Err(ShellError::InputTooLong));
        line[MAX_SHELL_LINE] = b'\n';
        assert_eq!(
            run(&line[..MAX_SHELL_LINE], &snapshot).0,
            Err(ShellError::UnknownCommand),
            "exactly MAX_SHELL_LINE bytes is parsed, not rejected for length"
        );
    }

    #[test]
    fn empty_and_whitespace_lines_are_noops() {
        let snapshot = ShellSnapshot::empty();
        for line in [&b""[..], b"\n", b"  \t \r\n"] {
            let (result, _, len) = run(line, &snapshot);
            assert_eq!(result, Ok(ShellAction::None));
            assert_eq!(len, 0);
        }
    }

    #[test]
    fn small_output_buffer_is_an_error_not_a_partial_success() {
        let snapshot = ShellSnapshot::empty();
        let mut buffer = [0u8; 8];
        let mut output = ShellOutput::new(&mut buffer);
        let result = execute(b"help", &snapshot, &mut output);
        assert_eq!(result, Err(ShellError::OutputTooSmall));
        assert!(output.is_truncated());
    }

    #[test]
    fn tab_separators_and_leading_whitespace_are_accepted() {
        let snapshot = ShellSnapshot::empty();
        let (result, buffer, len) = run(b"  echo\thi there  ", &snapshot);
        assert_eq!(result, Ok(ShellAction::None));
        assert_eq!(text(&buffer, len), "hi there\n");
    }
}
