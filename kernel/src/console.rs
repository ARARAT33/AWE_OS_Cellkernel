//! Text-console frontend for the shell dispatcher ([`crate::shell`]).
//!
//! This module is the seam between a byte-oriented terminal (serial UART,
//! keyboard input plus a framebuffer text grid, or a test fake) and the
//! bounded command dispatcher. It owns line editing only:
//!
//! * a fixed-capacity input line ([`MAX_SHELL_LINE`] bytes) with echo,
//!   backspace, Ctrl-C cancel, Ctrl-U clear, and Ctrl-D end-of-input;
//! * the prompt, and translation of dispatcher output (`\n`) to terminal
//!   line endings (`\r\n`);
//! * rendering dispatcher errors as `error: ...` lines.
//!
//! Boot wires it to COM1 from a dedicated kernel thread that polls
//! `serial_try_read_byte`; there is still no keyboard or interrupt
//! input path, and it does not initialize hardware. [`SerialSink`]
//! only writes through the
//! existing COM1 helper, which assumes the UART was already set up by
//! whoever owns boot. [`GridSink`] is an ASCII text grid a framebuffer
//! renderer could blit glyphs from; no font renderer exists yet, so this
//! module does not claim framebuffer output works.
//!
//! Fail-closed rules, matching the dispatcher's style:
//!
//! * Input past the line capacity is counted as dropped, never stored, and
//!   the submitted line is rejected whole with
//!   [`ShellError::InputTooLong`] instead of executing a truncated prefix.
//! * Control bytes other than the handled editing keys poison the line;
//!   submitting it reports [`ShellError::InvalidCharacter`] and executes
//!   nothing. Escape sequences therefore cannot smuggle a command through.
//! * A sink write failure faults the console: further input is refused
//!   until [`ShellConsole::reset`], rather than silently losing output.
//! * After `exit` (or Ctrl-D on an empty line) the console is closed and
//!   refuses input until reset. `exit` still only *requests* leaving; the
//!   caller decides what that means, exactly as in [`crate::shell`].

use crate::shell::{
    CopyRequest, MAX_SHELL_LINE, MkdirRequest, RenameRequest, RmRequest, RmdirRequest, RunRequest,
    ShellAction, ShellError, ShellOutput, ShellSnapshot, TouchRequest, WriteRequest, execute,
};

/// Prompt written before each input line.
pub const CONSOLE_PROMPT: &str = "cell> ";

/// Capacity of the fixed buffer dispatcher output is rendered into before
/// being written to the sink. Output that does not fit is reported as
/// [`ShellError::OutputTooSmall`]; a partial result is never presented.
pub const CONSOLE_OUTPUT_CAPACITY: usize = 4096;

/// Why a sink refused a write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SinkError {
    /// The sink has no room for the whole write (nothing was written).
    Full,
    /// The underlying device or transport failed.
    Failed,
}

/// Byte sink a console writes terminal output to: a serial UART, a
/// framebuffer text grid, a fixed buffer, or a test fake.
///
/// Implementations must either accept the whole slice or return an error;
/// silently dropping a tail would make console output lie about what the
/// user saw.
pub trait TextSink {
    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), SinkError>;

    fn write_str(&mut self, text: &str) -> Result<(), SinkError> {
        self.write_bytes(text.as_bytes())
    }
}

/// Sink that discards output and counts accepted bytes. Useful when the
/// shell runs headless but its behavior must stay observable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NullSink {
    pub bytes_written: u64,
}

impl TextSink for NullSink {
    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), SinkError> {
        self.bytes_written = self.bytes_written.saturating_add(bytes.len() as u64);
        Ok(())
    }
}

/// Fixed-capacity in-memory sink. A write that does not fit whole is
/// refused with [`SinkError::Full`] and writes nothing, so the buffer
/// never holds a silently truncated transcript.
pub struct FixedBufferSink<const N: usize> {
    buffer: [u8; N],
    len: usize,
}

impl<const N: usize> FixedBufferSink<N> {
    pub const fn new() -> Self {
        Self {
            buffer: [0; N],
            len: 0,
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.buffer[..self.len]
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }
}

impl<const N: usize> Default for FixedBufferSink<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> TextSink for FixedBufferSink<N> {
    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), SinkError> {
        if bytes.len() > N - self.len {
            return Err(SinkError::Full);
        }
        self.buffer[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
        Ok(())
    }
}

/// ASCII text grid over caller-owned cells: the staging surface a
/// framebuffer glyph renderer (or VGA text mode) would present.
///
/// Handles `\r`, `\n` (scrolling at the bottom), backspace, and tab stops
/// every 8 columns. Non-ASCII input renders as one `?` per UTF-8
/// character, because this grid has no glyphs beyond ASCII; other control
/// bytes are ignored rather than interpreted.
pub struct GridSink<'a> {
    cells: &'a mut [u8],
    cols: usize,
    rows: usize,
    col: usize,
    row: usize,
}

impl<'a> GridSink<'a> {
    /// `cells` must hold at least `cols * rows` bytes; only that prefix is
    /// used. Zero dimensions or a short buffer are refused.
    pub fn new(cells: &'a mut [u8], cols: usize, rows: usize) -> Result<Self, SinkError> {
        let needed = cols.checked_mul(rows).ok_or(SinkError::Full)?;
        if cols == 0 || rows == 0 || cells.len() < needed {
            return Err(SinkError::Full);
        }
        cells[..needed].fill(b' ');
        Ok(Self {
            cells,
            cols,
            rows,
            col: 0,
            row: 0,
        })
    }

    pub fn cursor(&self) -> (usize, usize) {
        (self.row, self.col)
    }

    pub fn cell_at(&self, row: usize, col: usize) -> Option<u8> {
        if row >= self.rows || col >= self.cols {
            return None;
        }
        Some(self.cells[row * self.cols + col])
    }

    fn newline(&mut self) {
        self.col = 0;
        if self.row + 1 < self.rows {
            self.row += 1;
            return;
        }
        // Scroll: move every row up one and blank the last row.
        let grid = self.cols * self.rows;
        self.cells.copy_within(self.cols..grid, 0);
        self.cells[grid - self.cols..grid].fill(b' ');
    }

    fn put(&mut self, byte: u8) {
        self.cells[self.row * self.cols + self.col] = byte;
        self.col += 1;
        if self.col == self.cols {
            self.newline();
        }
    }
}

impl TextSink for GridSink<'_> {
    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), SinkError> {
        for &byte in bytes {
            match byte {
                b'\n' => self.newline(),
                b'\r' => self.col = 0,
                0x08 => self.col = self.col.saturating_sub(1),
                b'\t' => {
                    let next = (self.col / 8 + 1) * 8;
                    self.col = next.min(self.cols - 1);
                }
                0x20..=0x7e => self.put(byte),
                // UTF-8 lead byte: one placeholder per character;
                // continuation bytes add nothing.
                0xc0..=0xff => self.put(b'?'),
                _ => {}
            }
        }
        Ok(())
    }
}

/// Serial (COM1) sink through the existing arch helper. x86_64 only, and
/// only a write path: it does not initialize the UART, read input, or
/// claim the port exists. Boot code owns that setup.
#[cfg(target_arch = "x86_64")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SerialSink;

#[cfg(target_arch = "x86_64")]
impl TextSink for SerialSink {
    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), SinkError> {
        for &byte in bytes {
            crate::arch::x86_64::serial_write_byte(byte);
        }
        Ok(())
    }
}

/// Why the console refused input or output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleError {
    /// A sink write failed; the console is faulted until reset.
    Sink(SinkError),
    /// Input arrived after `exit`/Ctrl-D closed the console.
    Closed,
    /// Input arrived while faulted by an earlier sink failure.
    Faulted,
}

impl From<SinkError> for ConsoleError {
    fn from(error: SinkError) -> Self {
        Self::Sink(error)
    }
}

/// What one fed byte (or byte run) caused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleEvent {
    /// Byte accepted into the line being edited (or ignored editing key).
    Pending,
    /// A line was submitted and executed; output and a fresh prompt were
    /// written. Carries the dispatcher's action.
    Executed(ShellAction),
    /// A line was submitted but rejected without executing (too long,
    /// poisoned by a control byte, or a dispatcher error). The error line
    /// and a fresh prompt were written.
    Rejected(ShellError),
    /// Ctrl-C discarded the line being edited; a fresh prompt was written.
    Cancelled,
    /// `exit` was executed or Ctrl-D arrived on an empty line. The console
    /// is now closed; the caller decides whether to actually leave.
    ExitRequested,
    /// `run <path> [args]` was submitted and validated. No prompt was
    /// written yet: the caller spawns the program, waits for it,
    /// reports the exit status, then calls [`ShellConsole::prompt`].
    RunRequested(RunRequest),
    /// `touch <path>` was submitted and validated. No prompt was
    /// written yet: the caller creates the file (or reports the
    /// refusal), then calls [`ShellConsole::prompt`].
    TouchRequested(TouchRequest),
    /// `rm <path>` was submitted and validated. No prompt was
    /// written yet: the caller removes the file (or reports the
    /// refusal), then calls [`ShellConsole::prompt`].
    RmRequested(RmRequest),
    /// `mkdir <path>` was submitted and validated. No prompt was
    /// written yet: the caller creates the directory (or reports
    /// the refusal), then calls [`ShellConsole::prompt`].
    MkdirRequested(MkdirRequest),
    /// `rmdir <path>` was submitted and validated. No prompt was
    /// written yet: the caller removes the directory (or reports
    /// the refusal), then calls [`ShellConsole::prompt`].
    RmdirRequested(RmdirRequest),
    /// `mv <src> <dst>` was submitted and validated. No prompt was
    /// written yet: the caller moves the entry (or reports the
    /// refusal), then calls [`ShellConsole::prompt`].
    RenameRequested(RenameRequest),
    /// `cp <src> <dst>` was submitted and validated. No prompt was
    /// written yet: the caller copies the file (or reports the
    /// refusal), then calls [`ShellConsole::prompt`].
    CopyRequested(CopyRequest),
    /// `echo [text...] > <path>` / `echo [text...] >> <path>`
    /// was submitted and validated. No prompt was written yet:
    /// the caller writes/appends the file (or reports the
    /// refusal), then calls [`ShellConsole::prompt`].
    WriteRequested(WriteRequest),
}

/// Outcome of [`ShellConsole::feed_bytes`]: how many input bytes were
/// consumed (processing stops at exit, so a tail may remain) and the last
/// significant event, if any line completed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedOutcome {
    pub consumed: usize,
    pub event: ConsoleEvent,
}

/// Line-editing console frontend driving [`crate::shell::execute`].
pub struct ShellConsole<S: TextSink> {
    sink: S,
    echo: bool,
    line: [u8; MAX_SHELL_LINE],
    len: usize,
    /// Bytes typed past capacity. While non-zero the line is doomed to
    /// rejection; backspace first "un-drops" them so editing stays sane.
    dropped: usize,
    /// A disallowed control byte was seen in this line.
    poisoned: bool,
    closed: bool,
    faulted: bool,
}

impl<S: TextSink> ShellConsole<S> {
    pub fn new(sink: S) -> Self {
        Self {
            sink,
            echo: true,
            line: [0; MAX_SHELL_LINE],
            len: 0,
            dropped: 0,
            poisoned: false,
            closed: false,
            faulted: false,
        }
    }

    /// Enable or disable echo of typed characters (prompt and command
    /// output are always written). Disabling echo also suppresses the
    /// newline echoed on submit, for scripted serial input.
    pub fn set_echo(&mut self, echo: bool) {
        self.echo = echo;
    }

    pub fn sink(&self) -> &S {
        &self.sink
    }

    pub fn into_sink(self) -> S {
        self.sink
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn is_faulted(&self) -> bool {
        self.faulted
    }

    /// Bytes currently in the line being edited (excluding dropped ones).
    pub fn pending_len(&self) -> usize {
        self.len
    }

    /// Write the banner and first prompt.
    pub fn start(&mut self) -> Result<(), ConsoleError> {
        self.check_open()?;
        self.write(b"CellKernel shell (type 'help'; run <path> runs a ramfs program)\r\n")?;
        self.write_prompt()
    }

    /// Write a fresh prompt after the caller acted on a
    /// [`ConsoleEvent::RunRequested`] (spawned, waited, reported).
    pub fn prompt(&mut self) -> Result<(), ConsoleError> {
        self.check_open()?;
        self.write_prompt()
    }

    /// Clear line state, closed, and faulted flags, then write a prompt.
    /// The only way back from `exit` or a sink failure.
    pub fn reset(&mut self) -> Result<(), ConsoleError> {
        self.clear_line();
        self.closed = false;
        self.faulted = false;
        self.write_prompt()
    }

    /// Feed one input byte. `snapshot` is the read-only kernel state a
    /// submitted command runs against; pass a fresh one per byte or reuse
    /// one per line, the console does not retain it.
    pub fn feed_byte(
        &mut self,
        byte: u8,
        snapshot: &ShellSnapshot<'_>,
    ) -> Result<ConsoleEvent, ConsoleError> {
        self.check_open()?;
        match byte {
            b'\r' | b'\n' => self.submit(snapshot),
            0x03 => {
                // Ctrl-C: discard the line, show the interruption.
                self.clear_line();
                if self.echo {
                    self.write(b"^C")?;
                }
                self.write(b"\r\n")?;
                self.write_prompt()?;
                Ok(ConsoleEvent::Cancelled)
            }
            0x04 => {
                // Ctrl-D: end of input only on an empty line, like a
                // terminal; mid-line it must not truncate a command.
                if self.len == 0 && self.dropped == 0 && !self.poisoned {
                    if self.echo {
                        self.write(b"^D")?;
                    }
                    self.write(b"\r\n")?;
                    self.closed = true;
                    Ok(ConsoleEvent::ExitRequested)
                } else {
                    Ok(ConsoleEvent::Pending)
                }
            }
            0x15 => {
                // Ctrl-U: clear the whole line being edited.
                let chars = self.char_count();
                self.clear_line();
                if self.echo {
                    for _ in 0..chars {
                        self.write(b"\x08 \x08")?;
                    }
                }
                Ok(ConsoleEvent::Pending)
            }
            0x08 | 0x7f => self.backspace(),
            b'\t' | 0x20..=0x7e | 0x80..=0xff => self.accept(byte),
            _ => {
                // Any other control byte (escape, NUL, ...) poisons the
                // line: it is neither echoed nor stored, and submitting
                // rejects the line without executing it.
                self.poisoned = true;
                Ok(ConsoleEvent::Pending)
            }
        }
    }

    /// Feed a run of input bytes, stopping early if the console closes.
    /// Bytes after the closing byte are not consumed.
    pub fn feed_bytes(
        &mut self,
        bytes: &[u8],
        snapshot: &ShellSnapshot<'_>,
    ) -> Result<FeedOutcome, ConsoleError> {
        let mut event = ConsoleEvent::Pending;
        for (index, &byte) in bytes.iter().enumerate() {
            event = self.feed_byte(byte, snapshot)?;
            if event == ConsoleEvent::ExitRequested {
                return Ok(FeedOutcome {
                    consumed: index + 1,
                    event,
                });
            }
        }
        Ok(FeedOutcome {
            consumed: bytes.len(),
            event,
        })
    }

    fn check_open(&self) -> Result<(), ConsoleError> {
        if self.faulted {
            Err(ConsoleError::Faulted)
        } else if self.closed {
            Err(ConsoleError::Closed)
        } else {
            Ok(())
        }
    }

    fn clear_line(&mut self) {
        self.len = 0;
        self.dropped = 0;
        self.poisoned = false;
    }

    /// Number of UTF-8 characters in the stored line (lead bytes plus
    /// ASCII), for visual erase sequences.
    fn char_count(&self) -> usize {
        self.line[..self.len]
            .iter()
            .filter(|&&b| !(0x80..=0xbf).contains(&b))
            .count()
    }

    fn accept(&mut self, byte: u8) -> Result<ConsoleEvent, ConsoleError> {
        if self.len == MAX_SHELL_LINE {
            // Past capacity: count it, store nothing, echo nothing. The
            // line will be rejected whole on submit.
            self.dropped = self.dropped.saturating_add(1);
            return Ok(ConsoleEvent::Pending);
        }
        self.line[self.len] = byte;
        self.len += 1;
        if self.echo {
            self.write(&[byte])?;
        }
        Ok(ConsoleEvent::Pending)
    }

    fn backspace(&mut self) -> Result<ConsoleEvent, ConsoleError> {
        if self.dropped > 0 {
            self.dropped -= 1;
            return Ok(ConsoleEvent::Pending);
        }
        if self.len == 0 {
            return Ok(ConsoleEvent::Pending);
        }
        // Remove one whole UTF-8 character, not one byte, so echo and
        // buffer stay consistent for non-ASCII input.
        self.len -= 1;
        while self.len > 0 && (0x80..=0xbf).contains(&self.line[self.len]) {
            self.len -= 1;
        }
        if self.echo {
            self.write(b"\x08 \x08")?;
        }
        Ok(ConsoleEvent::Pending)
    }

    fn submit(&mut self, snapshot: &ShellSnapshot<'_>) -> Result<ConsoleEvent, ConsoleError> {
        if self.echo {
            self.write(b"\r\n")?;
        }
        let rejected = if self.dropped > 0 {
            Some(ShellError::InputTooLong)
        } else if self.poisoned {
            Some(ShellError::InvalidCharacter)
        } else {
            None
        };
        if let Some(error) = rejected {
            self.clear_line();
            self.write_error(error)?;
            self.write_prompt()?;
            return Ok(ConsoleEvent::Rejected(error));
        }

        let mut buffer = [0u8; CONSOLE_OUTPUT_CAPACITY];
        let (result, out_len) = {
            let mut output = ShellOutput::new(&mut buffer);
            let result = execute(&self.line[..self.len], snapshot, &mut output);
            (result, output.as_bytes().len())
        };
        self.clear_line();
        match result {
            Ok(ShellAction::None) => {
                self.write_terminal(&buffer[..out_len])?;
                self.write_prompt()?;
                Ok(ConsoleEvent::Executed(ShellAction::None))
            }
            Ok(ShellAction::RunRequested(request)) => {
                self.write_terminal(&buffer[..out_len])?;
                // No prompt yet: the caller runs the program first.
                Ok(ConsoleEvent::RunRequested(request))
            }
            Ok(ShellAction::TouchRequested(request)) => {
                self.write_terminal(&buffer[..out_len])?;
                // No prompt yet: the caller creates/reports first.
                Ok(ConsoleEvent::TouchRequested(request))
            }
            Ok(ShellAction::RmRequested(request)) => {
                self.write_terminal(&buffer[..out_len])?;
                // No prompt yet: the caller removes/reports first.
                Ok(ConsoleEvent::RmRequested(request))
            }
            Ok(ShellAction::MkdirRequested(request)) => {
                self.write_terminal(&buffer[..out_len])?;
                // No prompt yet: the caller creates/reports first.
                Ok(ConsoleEvent::MkdirRequested(request))
            }
            Ok(ShellAction::RmdirRequested(request)) => {
                self.write_terminal(&buffer[..out_len])?;
                // No prompt yet: the caller removes/reports first.
                Ok(ConsoleEvent::RmdirRequested(request))
            }
            Ok(ShellAction::RenameRequested(request)) => {
                self.write_terminal(&buffer[..out_len])?;
                // No prompt yet: the caller moves/reports first.
                Ok(ConsoleEvent::RenameRequested(request))
            }
            Ok(ShellAction::CopyRequested(request)) => {
                self.write_terminal(&buffer[..out_len])?;
                // No prompt yet: the caller copies/reports first.
                Ok(ConsoleEvent::CopyRequested(request))
            }
            Ok(ShellAction::WriteRequested(request)) => {
                self.write_terminal(&buffer[..out_len])?;
                // No prompt yet: the caller writes/reports first.
                Ok(ConsoleEvent::WriteRequested(request))
            }
            Ok(ShellAction::ExitRequested) => {
                self.write_terminal(&buffer[..out_len])?;
                self.write(b"exit requested; caller decides whether to leave\r\n")?;
                self.closed = true;
                Ok(ConsoleEvent::ExitRequested)
            }
            Err(error) => {
                // Includes OutputTooSmall: the partial buffer is dropped,
                // only the error line is presented.
                self.write_error(error)?;
                self.write_prompt()?;
                Ok(ConsoleEvent::Rejected(error))
            }
        }
    }

    fn write_error(&mut self, error: ShellError) -> Result<(), ConsoleError> {
        self.write(b"error: ")?;
        self.write(error.as_str().as_bytes())?;
        self.write(b"\r\n")
    }

    fn write_prompt(&mut self) -> Result<(), ConsoleError> {
        self.write(CONSOLE_PROMPT.as_bytes())
    }

    /// Write dispatcher output, translating bare `\n` to `\r\n` for
    /// terminals that do not move the carriage on newline alone.
    fn write_terminal(&mut self, bytes: &[u8]) -> Result<(), ConsoleError> {
        let mut start = 0;
        for (index, &byte) in bytes.iter().enumerate() {
            if byte == b'\n' {
                if start < index {
                    self.write(&bytes[start..index])?;
                }
                self.write(b"\r\n")?;
                start = index + 1;
            }
        }
        if start < bytes.len() {
            self.write(&bytes[start..])?;
        }
        Ok(())
    }

    /// Single choke point for sink writes: any failure faults the console
    /// so lost output cannot be mistaken for a clean session.
    fn write(&mut self, bytes: &[u8]) -> Result<(), ConsoleError> {
        match self.sink.write_bytes(bytes) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.faulted = true;
                Err(ConsoleError::Sink(error))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type FakeConsole = ShellConsole<FixedBufferSink<8192>>;

    fn started_console() -> FakeConsole {
        let mut console = ShellConsole::new(FixedBufferSink::new());
        console.start().unwrap();
        console
    }

    fn transcript(console: &FakeConsole) -> &str {
        core::str::from_utf8(console.sink().as_bytes()).unwrap()
    }

    fn contains(haystack: &str, needle: &str) -> bool {
        haystack
            .as_bytes()
            .windows(needle.len())
            .any(|w| w == needle.as_bytes())
    }

    #[test]
    fn start_writes_banner_and_prompt_then_echoes_and_executes() {
        let mut console = started_console();
        assert!(contains(
            transcript(&console),
            "run <path> runs a ramfs program"
        ));
        assert!(transcript(&console).ends_with(CONSOLE_PROMPT));

        let snapshot = ShellSnapshot::empty();
        let outcome = console.feed_bytes(b"echo hi\n", &snapshot).unwrap();
        assert_eq!(outcome.consumed, 8);
        assert_eq!(outcome.event, ConsoleEvent::Executed(ShellAction::None));
        // Typed line echoed, output on its own CRLF line, fresh prompt.
        assert!(transcript(&console).ends_with("echo hi\r\nhi\r\ncell> "));
    }

    #[test]
    fn run_requests_without_prompt_until_caller_prompts() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        let outcome = console
            .feed_bytes(b"run /bin/fs-tool\n", &snapshot)
            .unwrap();
        let ConsoleEvent::RunRequested(request) = outcome.event else {
            panic!("run must surface as RunRequested, got {:?}", outcome.event);
        };
        assert_eq!(request.path(), b"/bin/fs-tool");
        assert_eq!(request.arg(0), b"fs-tool");
        // No prompt yet: the caller runs the program first, then
        // prompts. The console itself spawned nothing.
        assert!(!transcript(&console).ends_with(CONSOLE_PROMPT));
        console.prompt().unwrap();
        assert!(transcript(&console).ends_with(CONSOLE_PROMPT));
        // A refused run is an error line with a prompt, as usual.
        let outcome = console.feed_bytes(b"run /bin/nope\n", &snapshot).unwrap();
        assert_eq!(
            outcome.event,
            ConsoleEvent::Rejected(ShellError::NoSuchFile)
        );
        assert!(transcript(&console).ends_with("cell> "));
    }

    #[test]
    fn rmdir_requests_without_prompt_until_caller_prompts() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        let outcome = console.feed_bytes(b"rmdir /tmp/work\n", &snapshot).unwrap();
        let ConsoleEvent::RmdirRequested(request) = outcome.event else {
            panic!(
                "rmdir must surface as RmdirRequested, got {:?}",
                outcome.event
            );
        };
        assert_eq!(request.path(), b"/tmp/work");
        // No prompt yet: the caller removes/reports first. The
        // console itself removed nothing.
        assert!(!transcript(&console).ends_with(CONSOLE_PROMPT));
        console.prompt().unwrap();
        assert!(transcript(&console).ends_with(CONSOLE_PROMPT));
    }

    #[test]
    fn mkdir_requests_without_prompt_until_caller_prompts() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        let outcome = console.feed_bytes(b"mkdir /tmp/work\n", &snapshot).unwrap();
        let ConsoleEvent::MkdirRequested(request) = outcome.event else {
            panic!(
                "mkdir must surface as MkdirRequested, got {:?}",
                outcome.event
            );
        };
        assert_eq!(request.path(), b"/tmp/work");
        // No prompt yet: the caller creates/reports first. The
        // console itself created nothing.
        assert!(!transcript(&console).ends_with(CONSOLE_PROMPT));
        console.prompt().unwrap();
        assert!(transcript(&console).ends_with(CONSOLE_PROMPT));
    }

    #[test]
    fn mv_requests_without_prompt_until_caller_prompts() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        let outcome = console
            .feed_bytes(b"mv /tmp/note.txt /tmp/renamed.txt\n", &snapshot)
            .unwrap();
        let ConsoleEvent::RenameRequested(request) = outcome.event else {
            panic!(
                "mv must surface as RenameRequested, got {:?}",
                outcome.event
            );
        };
        assert_eq!(request.src(), b"/tmp/note.txt");
        assert_eq!(request.dst(), b"/tmp/renamed.txt");
        // No prompt yet: the caller moves/reports first. The
        // console itself moved nothing.
        assert!(!transcript(&console).ends_with(CONSOLE_PROMPT));
        console.prompt().unwrap();
        assert!(transcript(&console).ends_with(CONSOLE_PROMPT));
    }

    #[test]
    fn cp_requests_without_prompt_until_caller_prompts() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        let outcome = console
            .feed_bytes(b"cp /etc/motd /tmp/motd-copy.txt\n", &snapshot)
            .unwrap();
        let ConsoleEvent::CopyRequested(request) = outcome.event else {
            panic!("cp must surface as CopyRequested, got {:?}", outcome.event);
        };
        assert_eq!(request.src(), b"/etc/motd");
        assert_eq!(request.dst(), b"/tmp/motd-copy.txt");
        // No prompt yet: the caller copies/reports first. The
        // console itself copied nothing.
        assert!(!transcript(&console).ends_with(CONSOLE_PROMPT));
        console.prompt().unwrap();
        assert!(transcript(&console).ends_with(CONSOLE_PROMPT));
    }

    #[test]
    fn echo_redirect_requests_without_prompt_until_caller_prompts() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        let outcome = console
            .feed_bytes(b"echo hello cell > /tmp/note.txt\n", &snapshot)
            .unwrap();
        let ConsoleEvent::WriteRequested(request) = outcome.event else {
            panic!(
                "echo redirect must surface as WriteRequested, got {:?}",
                outcome.event
            );
        };
        assert_eq!(request.path(), b"/tmp/note.txt");
        assert_eq!(request.content(), b"hello cell\n");
        assert!(!request.append(), "> must truncate, not append");
        // No prompt yet: the caller writes/reports first. The
        // console itself wrote no file and printed no text.
        assert!(!transcript(&console).ends_with(CONSOLE_PROMPT));
        assert!(!contains(
            transcript(&console),
            "hello cell\r\ncell>"
        ));
        console.prompt().unwrap();
        assert!(transcript(&console).ends_with(CONSOLE_PROMPT));
    }

    #[test]
    fn echo_append_redirect_requests_without_prompt_until_caller_prompts() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        let outcome = console
            .feed_bytes(b"echo more cell >> /tmp/note.txt\n", &snapshot)
            .unwrap();
        let ConsoleEvent::WriteRequested(request) = outcome.event else {
            panic!(
                "echo append redirect must surface as WriteRequested, got {:?}",
                outcome.event
            );
        };
        assert_eq!(request.path(), b"/tmp/note.txt");
        assert_eq!(request.content(), b"more cell\n");
        assert!(request.append(), ">> must append, not truncate");
        // No prompt yet: the caller appends/reports first. The
        // console itself wrote no file and printed no text.
        assert!(!transcript(&console).ends_with(CONSOLE_PROMPT));
        assert!(!contains(transcript(&console), "more cell\r\ncell>"));
        console.prompt().unwrap();
        assert!(transcript(&console).ends_with(CONSOLE_PROMPT));
    }

    #[test]
    fn touch_and_rm_request_without_prompt_until_caller_prompts() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        let outcome = console
            .feed_bytes(b"touch /tmp/note.txt\n", &snapshot)
            .unwrap();
        let ConsoleEvent::TouchRequested(request) = outcome.event else {
            panic!(
                "touch must surface as TouchRequested, got {:?}",
                outcome.event
            );
        };
        assert_eq!(request.path(), b"/tmp/note.txt");
        // No prompt yet: the caller creates/reports first. The
        // console itself created nothing.
        assert!(!transcript(&console).ends_with(CONSOLE_PROMPT));
        console.prompt().unwrap();
        assert!(transcript(&console).ends_with(CONSOLE_PROMPT));

        let outcome = console
            .feed_bytes(b"rm /tmp/note.txt\n", &snapshot)
            .unwrap();
        let ConsoleEvent::RmRequested(request) = outcome.event else {
            panic!("rm must surface as RmRequested, got {:?}", outcome.event);
        };
        assert_eq!(request.path(), b"/tmp/note.txt");
        assert!(!transcript(&console).ends_with(CONSOLE_PROMPT));
        console.prompt().unwrap();
        assert!(transcript(&console).ends_with(CONSOLE_PROMPT));
    }

    #[test]
    fn commands_run_against_the_supplied_snapshot() {
        let mut console = started_console();
        let snapshot = ShellSnapshot {
            scheduler_ticks: 7,
            ..ShellSnapshot::empty()
        };
        console.feed_bytes(b"uptime\r", &snapshot).unwrap();
        assert!(contains(
            transcript(&console),
            "scheduler ticks: 7 (tick duration not calibrated"
        ));
        console.feed_bytes(b"ps\n", &snapshot).unwrap();
        assert!(contains(transcript(&console), "(no processes in snapshot)"));
    }

    #[test]
    fn dispatcher_errors_render_as_error_lines_with_prompt() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        let outcome = console.feed_bytes(b"bogus\n", &snapshot).unwrap();
        assert_eq!(
            outcome.event,
            ConsoleEvent::Rejected(ShellError::UnknownCommand)
        );
        assert!(transcript(&console).ends_with("error: unknown command (try 'help')\r\ncell> "));
        // Console stays usable after a rejected line.
        let outcome = console.feed_bytes(b"echo ok\n", &snapshot).unwrap();
        assert_eq!(outcome.event, ConsoleEvent::Executed(ShellAction::None));
    }

    #[test]
    fn backspace_edits_bytes_and_whole_utf8_characters() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        // Type "echo hx", erase x, type i.
        console.feed_bytes(b"echo hx\x7fi\n", &snapshot).unwrap();
        assert!(contains(transcript(&console), "\r\nhi\r\n"));

        // Armenian 'բ' is two bytes; one backspace removes both, so the
        // submitted line is exactly "echo a".
        let mut console = started_console();
        console.feed_bytes("echo aբ".as_bytes(), &snapshot).unwrap();
        assert_eq!(console.pending_len(), 8);
        console.feed_byte(0x08, &snapshot).unwrap();
        assert_eq!(console.pending_len(), 6);
        console.feed_byte(b'\n', &snapshot).unwrap();
        assert!(contains(transcript(&console), "\r\na\r\n"));
    }

    #[test]
    fn ctrl_c_cancels_and_ctrl_u_clears_without_executing() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        let outcome = console.feed_bytes(b"exit\x03", &snapshot).unwrap();
        assert_eq!(outcome.event, ConsoleEvent::Cancelled);
        assert!(!console.is_closed());
        assert!(transcript(&console).ends_with("^C\r\ncell> "));

        console
            .feed_bytes(b"bogus\x15echo fine\n", &snapshot)
            .unwrap();
        assert!(contains(transcript(&console), "\r\nfine\r\n"));
        assert!(!contains(transcript(&console), "error:"));
    }

    #[test]
    fn exit_and_ctrl_d_close_the_console_until_reset() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        // Bytes after the closing newline are not consumed.
        let outcome = console.feed_bytes(b"exit\necho late\n", &snapshot).unwrap();
        assert_eq!(outcome.event, ConsoleEvent::ExitRequested);
        assert_eq!(outcome.consumed, 5);
        assert!(console.is_closed());
        assert!(contains(
            transcript(&console),
            "exit requested; caller decides whether to leave"
        ));
        assert_eq!(
            console.feed_byte(b'a', &snapshot),
            Err(ConsoleError::Closed)
        );

        console.reset().unwrap();
        assert!(!console.is_closed());
        assert!(transcript(&console).ends_with(CONSOLE_PROMPT));

        // Ctrl-D on an empty line closes; mid-line it is ignored.
        console.feed_bytes(b"echo x\x04", &snapshot).unwrap();
        assert!(!console.is_closed());
        console.feed_byte(0x03, &snapshot).unwrap();
        let outcome = console.feed_byte(0x04, &snapshot).unwrap();
        assert_eq!(outcome, ConsoleEvent::ExitRequested);
        assert!(console.is_closed());
    }

    #[test]
    fn oversized_line_is_rejected_whole_never_truncated() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        // "echo " + 300 chars: a truncated prefix would still be a valid
        // echo, which is exactly what must not execute.
        let mut input = [b'a'; 320];
        input[..5].copy_from_slice(b"echo ");
        console.feed_bytes(&input, &snapshot).unwrap();
        assert_eq!(console.pending_len(), MAX_SHELL_LINE);
        let outcome = console.feed_byte(b'\n', &snapshot).unwrap();
        assert_eq!(outcome, ConsoleEvent::Rejected(ShellError::InputTooLong));
        assert!(contains(transcript(&console), "error: input line too long"));
        assert!(!contains(transcript(&console), "\r\naaaa"));
    }

    #[test]
    fn backspace_undrops_overflow_before_erasing_stored_bytes() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        let input = [b'a'; MAX_SHELL_LINE + 2];
        console.feed_bytes(&input, &snapshot).unwrap();
        // Two backspaces clear the dropped count; the stored full line
        // then submits and is parsed (unknown command), not rejected for
        // length.
        console.feed_bytes(b"\x7f\x7f\n", &snapshot).unwrap();
        assert!(contains(transcript(&console), "error: unknown command"));
        assert!(!contains(transcript(&console), "too long"));
    }

    #[test]
    fn control_bytes_poison_the_line() {
        let mut console = started_console();
        let snapshot = ShellSnapshot::empty();
        // Escape sequence smuggling: nothing executes, error is explicit.
        let outcome = console
            .feed_bytes(b"echo \x1b[31mred\n", &snapshot)
            .unwrap();
        assert_eq!(
            outcome.event,
            ConsoleEvent::Rejected(ShellError::InvalidCharacter)
        );
        assert!(!contains(transcript(&console), "\r\nred"));
        // NUL likewise, and the next clean line works.
        let outcome = console.feed_bytes(b"echo a\0b\n", &snapshot).unwrap();
        assert_eq!(
            outcome.event,
            ConsoleEvent::Rejected(ShellError::InvalidCharacter)
        );
        console.feed_bytes(b"echo clean\n", &snapshot).unwrap();
        assert!(contains(transcript(&console), "\r\nclean\r\n"));
    }

    #[test]
    fn echo_can_be_disabled_for_scripted_input() {
        let mut console = started_console();
        console.set_echo(false);
        let snapshot = ShellSnapshot::empty();
        console.feed_bytes(b"echo hi\n", &snapshot).unwrap();
        let text = transcript(&console);
        assert!(
            !contains(text, "echo hi"),
            "typed line must not echo: {text:?}"
        );
        assert!(text.ends_with("hi\r\ncell> "));
    }

    /// Sink that accepts a fixed number of writes, then fails.
    struct FailingSink {
        writes_left: usize,
    }

    impl TextSink for FailingSink {
        fn write_bytes(&mut self, _bytes: &[u8]) -> Result<(), SinkError> {
            if self.writes_left == 0 {
                return Err(SinkError::Failed);
            }
            self.writes_left -= 1;
            Ok(())
        }
    }

    #[test]
    fn sink_failure_faults_console_until_reset() {
        // Banner + prompt succeed; the first echo write fails.
        let mut console = ShellConsole::new(FailingSink { writes_left: 2 });
        console.start().unwrap();
        let snapshot = ShellSnapshot::empty();
        assert_eq!(
            console.feed_byte(b'a', &snapshot),
            Err(ConsoleError::Sink(SinkError::Failed))
        );
        assert!(console.is_faulted());
        assert_eq!(
            console.feed_byte(b'b', &snapshot),
            Err(ConsoleError::Faulted)
        );
        // Reset clears the fault flag; with a still-failing sink the
        // prompt write faults it again instead of pretending recovery.
        assert_eq!(console.reset(), Err(ConsoleError::Sink(SinkError::Failed)));
        assert!(console.is_faulted());
    }

    #[test]
    fn fixed_buffer_sink_refuses_partial_writes() {
        let mut sink = FixedBufferSink::<4>::new();
        sink.write_bytes(b"abc").unwrap();
        assert_eq!(sink.write_bytes(b"de"), Err(SinkError::Full));
        assert_eq!(sink.as_bytes(), b"abc", "refused write wrote nothing");
        sink.clear();
        sink.write_bytes(b"wxyz").unwrap();
        assert_eq!(sink.as_bytes(), b"wxyz");
    }

    #[test]
    fn grid_sink_wraps_scrolls_and_placeholders_non_ascii() {
        let mut cells = [0u8; 4 * 3];
        let mut grid = GridSink::new(&mut cells, 4, 3).unwrap();
        grid.write_bytes(b"ab\r\ncd\tef").unwrap();
        assert_eq!(grid.cell_at(0, 0), Some(b'a'));
        assert_eq!(grid.cell_at(1, 0), Some(b'c'));
        // Tab clamped to last column, 'e' there wraps to next row.
        assert_eq!(grid.cell_at(1, 3), Some(b'e'));
        assert_eq!(grid.cell_at(2, 0), Some(b'f'));

        // Overflow scrolls: oldest row is gone.
        grid.write_bytes(b"\ngh\nij").unwrap();
        assert_eq!(grid.cell_at(0, 0), Some(b'f'));
        assert_eq!(grid.cell_at(2, 0), Some(b'i'));
        assert_eq!(grid.cell_at(3, 0), None);

        let mut cells = [0u8; 8];
        let mut grid = GridSink::new(&mut cells, 8, 1).unwrap();
        grid.write_bytes("aբb".as_bytes()).unwrap();
        assert_eq!(grid.cell_at(0, 0), Some(b'a'));
        assert_eq!(grid.cell_at(0, 1), Some(b'?'), "one placeholder per char");
        assert_eq!(grid.cell_at(0, 2), Some(b'b'));

        // Bad geometry is refused.
        let mut cells = [0u8; 4];
        assert!(GridSink::new(&mut cells, 4, 2).is_err());
        assert!(GridSink::new(&mut cells, 0, 1).is_err());
    }

    #[test]
    fn console_drives_a_grid_sink_end_to_end() {
        let mut cells = [0u8; 80 * 6];
        let grid = GridSink::new(&mut cells, 80, 6).unwrap();
        let mut console = ShellConsole::new(grid);
        console.start().unwrap();
        let snapshot = ShellSnapshot::empty();
        console.feed_bytes(b"echo grid\n", &snapshot).unwrap();
        let grid = console.into_sink();
        // Banner row 0, prompt+echo row 1, output row 2, prompt row 3.
        assert_eq!(grid.cell_at(1, 0), Some(b'c'));
        assert_eq!(grid.cell_at(2, 0), Some(b'g'));
        assert_eq!(grid.cell_at(3, 0), Some(b'c'));
        assert_eq!(grid.cursor(), (3, CONSOLE_PROMPT.len()));
    }

    #[test]
    fn null_sink_counts_without_storing() {
        let mut console = ShellConsole::new(NullSink::default());
        console.start().unwrap();
        let snapshot = ShellSnapshot::empty();
        console.feed_bytes(b"echo hi\n", &snapshot).unwrap();
        assert!(console.sink().bytes_written > 0);
    }
}
