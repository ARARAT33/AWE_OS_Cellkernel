//! Boot console / text-grid user interface core for Cellkernel.
//!
//! This is the user-facing console surface that sits between kernel
//! subsystems (boot progress, logging, a future shell) and a display
//! renderer. It owns a fixed-size grid of character cells with
//! foreground/background colors, a cursor, a scroll region, dirty-row
//! tracking for incremental redraw, and a small incremental ANSI/VT
//! escape-sequence parser so existing terminal-style output
//! (`"\x1b[32m[ OK ]\x1b[0m ..."`) renders correctly.
//!
//! # Implemented here (host-testable, no hardware access)
//!
//! - [`TextConsole`]: cell grid, deferred wrap, scrolling, scroll
//!   regions, insert/delete lines and characters, erase operations,
//!   save/restore cursor, SGR colors (normal/bright/bold/reverse),
//!   cursor visibility, bounded statistics.
//! - [`TextConsole::write_status_line`]: one-line subsystem status
//!   (`[ OK ]`, `[FAIL]`, ...) that truncates instead of wrapping.
//! - [`TextConsole::write_log_line`]: colored rendering of a
//!   [`crate::logging::Level`] record line.
//! - [`TextConsole::render_boot_banner`]: title + boot-phase progress
//!   driven by the existing [`crate::boot_phase::BootPhase`] state.
//! - [`ConsoleGeometry::from_framebuffer`]: fail-closed validation of
//!   the framebuffer fields already carried by
//!   [`awe_boot_protocol::BootInfo`], deriving a text grid size for a
//!   caller-supplied glyph size and bytes-per-pixel.
//! - [`CellSink`]: the renderer boundary. A framebuffer font driver
//!   implements `draw_cell`; tests implement it with a recording mock.
//!
//! # Not yet wired (no live-display claim)
//!
//! - No framebuffer MMIO writes, no font glyphs, and no keyboard input
//!   exist yet, and QEMU is not available in the current environment,
//!   so nothing here is evidence of a live boot or a lit display.
//! - `BootInfo` carries no pixel-format field, so
//!   [`ConsoleGeometry::from_framebuffer`] requires the caller to state
//!   bytes-per-pixel explicitly and refuses anything it cannot verify
//!   (absent address, short pitch, short buffer, overflow). Guessing a
//!   format and writing through it would be a memory-safety bug, not a
//!   console.
//! - The grid is printable ASCII only. Non-ASCII text (for example
//!   Armenian) is rendered as `?` and counted in
//!   [`ConsoleStats::rejected_glyphs`] until a Unicode font exists;
//!   it is never silently dropped or mis-encoded.
//! - Nothing in the boot path constructs a console yet. Wiring order:
//!   validate `BootInfo` -> derive geometry -> allocate a console in
//!   static storage -> attach a framebuffer `CellSink` -> feed boot
//!   phase / log / status lines -> hand the grid to the shell.

use crate::boot_phase::BootPhase;
use crate::logging::Level;
use awe_boot_protocol::BootInfo;

/// Maximum grid width a console may declare. Bounds static storage and
/// keeps row copies cheap; wider displays simply leave a margin.
pub const MAX_COLS: usize = 256;
/// Maximum grid height. Also the width of the dirty-row bitmask.
pub const MAX_ROWS: usize = 64;
/// Smallest grid that can still show a banner plus status lines.
pub const MIN_COLS: usize = 20;
/// Smallest grid height accepted from framebuffer geometry.
pub const MIN_ROWS: usize = 5;
/// Classic boot-console size.
pub type BootConsole = TextConsole<80, 25>;

/// Fail-closed console errors. Every fallible operation leaves the
/// console unchanged when it returns one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleError {
    /// A grid dimension was zero.
    ZeroDimension,
    /// A grid dimension exceeded [`MAX_COLS`] / [`MAX_ROWS`].
    DimensionTooLarge,
    /// A coordinate fell outside the grid.
    OutOfBounds,
    /// A scroll region was empty, inverted, or outside the grid.
    InvalidScrollRegion,
    /// A cell glyph was not printable ASCII.
    InvalidGlyph,
    /// `BootInfo` described no framebuffer (zero address or size).
    FramebufferAbsent,
    /// Bytes-per-pixel was not one of 2, 3, or 4.
    UnsupportedBytesPerPixel,
    /// Pitch was smaller than one row of pixels.
    FramebufferPitchTooSmall,
    /// Buffer size was smaller than `pitch * height`.
    FramebufferSizeTooSmall,
    /// Framebuffer arithmetic overflowed.
    GeometryOverflow,
    /// The derived grid was smaller than [`MIN_COLS`] x [`MIN_ROWS`].
    FramebufferTooSmall,
}

/// The 16-color palette shared by VGA text mode and ANSI SGR codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Color {
    Black = 0,
    Blue = 1,
    Green = 2,
    Cyan = 3,
    Red = 4,
    Magenta = 5,
    Brown = 6,
    LightGray = 7,
    DarkGray = 8,
    LightBlue = 9,
    LightGreen = 10,
    LightCyan = 11,
    LightRed = 12,
    LightMagenta = 13,
    Yellow = 14,
    White = 15,
}

impl Color {
    /// Palette lookup by index; out-of-range indices are refused.
    pub const fn from_index(index: u8) -> Option<Self> {
        Some(match index {
            0 => Self::Black,
            1 => Self::Blue,
            2 => Self::Green,
            3 => Self::Cyan,
            4 => Self::Red,
            5 => Self::Magenta,
            6 => Self::Brown,
            7 => Self::LightGray,
            8 => Self::DarkGray,
            9 => Self::LightBlue,
            10 => Self::LightGreen,
            11 => Self::LightCyan,
            12 => Self::LightRed,
            13 => Self::LightMagenta,
            14 => Self::Yellow,
            15 => Self::White,
            _ => return None,
        })
    }

    /// ANSI SGR color order (black, red, green, yellow, blue,
    /// magenta, cyan, white, then brights) differs from VGA palette
    /// order, so SGR codes must go through this mapping, never
    /// [`Self::from_index`] directly.
    pub const fn from_ansi(index: u8) -> Option<Self> {
        Some(match index {
            0 => Self::Black,
            1 => Self::Red,
            2 => Self::Green,
            3 => Self::Brown,
            4 => Self::Blue,
            5 => Self::Magenta,
            6 => Self::Cyan,
            7 => Self::LightGray,
            8 => Self::DarkGray,
            9 => Self::LightRed,
            10 => Self::LightGreen,
            11 => Self::Yellow,
            12 => Self::LightBlue,
            13 => Self::LightMagenta,
            14 => Self::LightCyan,
            15 => Self::White,
            _ => return None,
        })
    }

    pub const fn index(self) -> u8 {
        self as u8
    }

    /// The bright variant used for bold text; bright colors stay put.
    pub const fn brightened(self) -> Self {
        match Self::from_index(self.index() | 0x08) {
            Some(color) => color,
            None => self,
        }
    }

    /// Standard VGA palette as `0x00RRGGBB`, for a future framebuffer
    /// font renderer. This is a color table, not a pixel-format claim:
    /// channel order in memory still depends on the real format.
    pub const fn rgb888(self) -> u32 {
        match self {
            Self::Black => 0x0000_0000,
            Self::Blue => 0x0000_00AA,
            Self::Green => 0x0000_AA00,
            Self::Cyan => 0x0000_AAAA,
            Self::Red => 0x00AA_0000,
            Self::Magenta => 0x00AA_00AA,
            Self::Brown => 0x00AA_5500,
            Self::LightGray => 0x00AA_AAAA,
            Self::DarkGray => 0x0055_5555,
            Self::LightBlue => 0x0055_55FF,
            Self::LightGreen => 0x0055_FF55,
            Self::LightCyan => 0x0055_FFFF,
            Self::LightRed => 0x00FF_5555,
            Self::LightMagenta => 0x00FF_55FF,
            Self::Yellow => 0x00FF_FF55,
            Self::White => 0x00FF_FFFF,
        }
    }
}

/// One character cell of the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Printable ASCII byte (`0x20..=0x7E`).
    pub ch: u8,
    pub fg: Color,
    pub bg: Color,
}

impl Cell {
    pub const BLANK: Self = Self {
        ch: b' ',
        fg: Color::LightGray,
        bg: Color::Black,
    };

    pub const fn new(ch: u8, fg: Color, bg: Color) -> Self {
        Self { ch, fg, bg }
    }

    pub const fn is_blank(self) -> bool {
        self.ch == b' '
    }

    /// VGA text-mode attribute byte. VGA backgrounds only have three
    /// bits (the fourth is blink), so a bright background is masked
    /// down rather than silently turning into blinking text.
    pub const fn vga_attribute(self) -> u8 {
        self.fg.index() | ((self.bg.index() & 0x07) << 4)
    }
}

const fn is_printable(byte: u8) -> bool {
    byte >= 0x20 && byte <= 0x7E
}

/// Health of one kernel subsystem, for status lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubsystemState {
    Pending,
    Ready,
    Degraded,
    Failed,
    Disabled,
}

impl SubsystemState {
    /// Fixed-width marker shown at the start of a status line.
    pub const fn marker(self) -> &'static str {
        match self {
            Self::Pending => "[ .. ]",
            Self::Ready => "[ OK ]",
            Self::Degraded => "[WARN]",
            Self::Failed => "[FAIL]",
            Self::Disabled => "[ -- ]",
        }
    }

    pub const fn color(self) -> Color {
        match self {
            Self::Pending => Color::DarkGray,
            Self::Ready => Color::LightGreen,
            Self::Degraded => Color::Yellow,
            Self::Failed => Color::LightRed,
            Self::Disabled => Color::DarkGray,
        }
    }
}

/// Human label for a boot phase, for the banner and status output.
pub const fn boot_phase_label(phase: BootPhase) -> &'static str {
    match phase {
        BootPhase::LoaderHandoff => "loader handoff",
        BootPhase::ProtocolValidated => "boot protocol validated",
        BootPhase::MemoryReady => "memory ready",
        BootPhase::InterruptsReady => "interrupts ready",
        BootPhase::SchedulerReady => "scheduler ready",
        BootPhase::UserspaceReady => "userspace ready",
        BootPhase::Running => "running",
    }
}

/// `(completed, total)` boot-phase progress for the banner bar.
pub const fn boot_phase_progress(phase: BootPhase) -> (usize, usize) {
    (phase as usize + 1, 7)
}

fn level_label(level: Level) -> (&'static str, Color) {
    match level {
        Level::Trace => ("TRACE", Color::DarkGray),
        Level::Debug => ("DEBUG", Color::Cyan),
        Level::Info => ("INFO ", Color::LightGreen),
        Level::Warn => ("WARN ", Color::Yellow),
        Level::Error => ("ERROR", Color::LightRed),
        Level::Fatal => ("FATAL", Color::White),
    }
}

/// A validated text-grid size derived from framebuffer geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConsoleGeometry {
    pub cols: usize,
    pub rows: usize,
}

impl ConsoleGeometry {
    /// Derive a grid size from `BootInfo` framebuffer fields.
    ///
    /// Fail-closed: refuses an absent framebuffer, an unsupported
    /// bytes-per-pixel, a pitch that cannot hold one pixel row, a
    /// buffer too small for `pitch * height`, overflowing arithmetic,
    /// and a grid below [`MIN_COLS`] x [`MIN_ROWS`]. A grid larger
    /// than [`MAX_COLS`] x [`MAX_ROWS`] is clamped (the display keeps
    /// an unused margin) rather than rejected.
    pub fn from_framebuffer(
        info: &BootInfo,
        glyph_width: u32,
        glyph_height: u32,
        bytes_per_pixel: u32,
    ) -> Result<Self, ConsoleError> {
        if info.framebuffer_address == 0
            || info.framebuffer_size == 0
            || info.framebuffer_width == 0
            || info.framebuffer_height == 0
            || glyph_width == 0
            || glyph_height == 0
        {
            return Err(ConsoleError::FramebufferAbsent);
        }
        if !matches!(bytes_per_pixel, 2..=4) {
            return Err(ConsoleError::UnsupportedBytesPerPixel);
        }
        let row_bytes = (info.framebuffer_width as u64)
            .checked_mul(bytes_per_pixel as u64)
            .ok_or(ConsoleError::GeometryOverflow)?;
        if (info.framebuffer_pitch as u64) < row_bytes {
            return Err(ConsoleError::FramebufferPitchTooSmall);
        }
        let needed = (info.framebuffer_pitch as u64)
            .checked_mul(info.framebuffer_height as u64)
            .ok_or(ConsoleError::GeometryOverflow)?;
        if info.framebuffer_size < needed {
            return Err(ConsoleError::FramebufferSizeTooSmall);
        }
        let cols = (info.framebuffer_width / glyph_width) as usize;
        let rows = (info.framebuffer_height / glyph_height) as usize;
        if cols < MIN_COLS || rows < MIN_ROWS {
            return Err(ConsoleError::FramebufferTooSmall);
        }
        Ok(Self {
            cols: cols.min(MAX_COLS),
            rows: rows.min(MAX_ROWS),
        })
    }

    /// Whether a `TextConsole<W, H>` fits inside this geometry.
    pub const fn fits<const W: usize, const H: usize>(self) -> bool {
        W <= self.cols && H <= self.rows
    }
}

/// Bounded counters describing console activity. Saturating, so a
/// runaway producer can never wrap them into a false "quiet" reading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConsoleStats {
    pub bytes_received: u64,
    pub glyphs_written: u64,
    pub lines_scrolled: u64,
    /// Control bytes with no console meaning (ignored, not printed).
    pub ignored_controls: u64,
    /// Non-ASCII / unprintable glyphs rendered as `?`.
    pub rejected_glyphs: u64,
    /// Escape sequences that were unknown, malformed, or overflowed.
    pub ignored_escapes: u64,
}

/// Renderer boundary: a framebuffer font driver (or a test mock)
/// receives cells to draw. The console never touches hardware itself.
pub trait CellSink {
    fn draw_cell(&mut self, x: usize, y: usize, cell: Cell);
    /// Called once per render pass with the final cursor state.
    fn draw_cursor(&mut self, _x: usize, _y: usize, _visible: bool) {}
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParserState {
    Ground,
    Escape,
    Csi,
}

const MAX_CSI_PARAMS: usize = 8;
/// CSI parameters above this are treated as malformed (fail-closed:
/// the whole sequence is ignored, never partially applied).
const MAX_CSI_PARAM: u32 = 9_999;

/// Fixed-size text console. `W`/`H` are validated by [`Self::new`];
/// an 80x25 [`BootConsole`] is about 6 KiB, sized for static storage.
pub struct TextConsole<const W: usize, const H: usize> {
    cells: [[Cell; W]; H],
    cursor_x: usize,
    cursor_y: usize,
    fg: Color,
    bg: Color,
    bold: bool,
    reverse: bool,
    cursor_visible: bool,
    /// Deferred wrap: set when the last column was just filled. The
    /// cursor stays on that column until the next glyph arrives, so
    /// filling a line exactly never scrolls it away prematurely.
    wrap_pending: bool,
    scroll_top: usize,
    scroll_bottom: usize,
    saved_cursor: Option<(usize, usize, Color, Color, bool, bool)>,
    dirty_rows: u64,
    stats: ConsoleStats,
    parser: ParserState,
    csi_params: [u16; MAX_CSI_PARAMS],
    csi_len: usize,
    csi_current: u32,
    csi_has_current: bool,
    csi_private: bool,
    csi_overflow: bool,
}

impl<const W: usize, const H: usize> TextConsole<W, H> {
    pub fn new() -> Result<Self, ConsoleError> {
        if W == 0 || H == 0 {
            return Err(ConsoleError::ZeroDimension);
        }
        if W > MAX_COLS || H > MAX_ROWS {
            return Err(ConsoleError::DimensionTooLarge);
        }
        Ok(Self {
            cells: [[Cell::BLANK; W]; H],
            cursor_x: 0,
            cursor_y: 0,
            fg: Color::LightGray,
            bg: Color::Black,
            bold: false,
            reverse: false,
            cursor_visible: true,
            wrap_pending: false,
            scroll_top: 0,
            scroll_bottom: H - 1,
            saved_cursor: None,
            dirty_rows: u64::MAX >> (64 - H),
            stats: ConsoleStats::default(),
            parser: ParserState::Ground,
            csi_params: [0; MAX_CSI_PARAMS],
            csi_len: 0,
            csi_current: 0,
            csi_has_current: false,
            csi_private: false,
            csi_overflow: false,
        })
    }

    pub const fn width(&self) -> usize {
        W
    }
    pub const fn height(&self) -> usize {
        H
    }
    pub const fn cursor(&self) -> (usize, usize) {
        (self.cursor_x, self.cursor_y)
    }
    pub const fn cursor_visible(&self) -> bool {
        self.cursor_visible
    }
    pub fn set_cursor_visible(&mut self, visible: bool) {
        self.cursor_visible = visible;
    }
    pub const fn colors(&self) -> (Color, Color) {
        (self.fg, self.bg)
    }
    pub const fn stats(&self) -> ConsoleStats {
        self.stats
    }
    pub const fn scroll_region(&self) -> (usize, usize) {
        (self.scroll_top, self.scroll_bottom)
    }

    pub fn set_colors(&mut self, fg: Color, bg: Color) {
        self.fg = fg;
        self.bg = bg;
    }

    pub fn reset_colors(&mut self) {
        self.fg = Color::LightGray;
        self.bg = Color::Black;
        self.bold = false;
        self.reverse = false;
    }

    fn effective_colors(&self) -> (Color, Color) {
        let fg = if self.bold {
            self.fg.brightened()
        } else {
            self.fg
        };
        if self.reverse {
            (self.bg, fg)
        } else {
            (fg, self.bg)
        }
    }

    fn blank_cell(&self) -> Cell {
        let (fg, bg) = self.effective_colors();
        Cell::new(b' ', fg, bg)
    }

    fn mark_dirty(&mut self, row: usize) {
        if row < MAX_ROWS {
            self.dirty_rows |= 1u64 << row;
        }
    }

    fn mark_region_dirty(&mut self, top: usize, bottom: usize) {
        let mut row = top;
        while row <= bottom && row < H {
            self.mark_dirty(row);
            row += 1;
        }
    }

    /// Bitmask of rows changed since the last render/take.
    pub const fn dirty_rows(&self) -> u64 {
        self.dirty_rows
    }

    pub fn take_dirty_rows(&mut self) -> u64 {
        let dirty = self.dirty_rows;
        self.dirty_rows = 0;
        dirty
    }

    pub fn cell_at(&self, x: usize, y: usize) -> Option<Cell> {
        if x >= W || y >= H {
            return None;
        }
        Some(self.cells[y][x])
    }

    /// Direct cell write for UI layout code. Out-of-bounds and
    /// non-printable glyphs are refused, leaving the grid unchanged.
    pub fn set_cell(&mut self, x: usize, y: usize, cell: Cell) -> Result<(), ConsoleError> {
        if x >= W || y >= H {
            return Err(ConsoleError::OutOfBounds);
        }
        if !is_printable(cell.ch) {
            return Err(ConsoleError::InvalidGlyph);
        }
        self.cells[y][x] = cell;
        self.mark_dirty(y);
        Ok(())
    }

    pub fn move_cursor(&mut self, x: usize, y: usize) -> Result<(), ConsoleError> {
        if x >= W || y >= H {
            return Err(ConsoleError::OutOfBounds);
        }
        self.cursor_x = x;
        self.cursor_y = y;
        self.wrap_pending = false;
        Ok(())
    }

    fn move_cursor_clamped(&mut self, dx: i32, dy: i32) {
        let x = (self.cursor_x as i32).saturating_add(dx);
        let y = (self.cursor_y as i32).saturating_add(dy);
        self.cursor_x = x.clamp(0, W as i32 - 1) as usize;
        self.cursor_y = y.clamp(0, H as i32 - 1) as usize;
        self.wrap_pending = false;
    }

    pub fn clear(&mut self) {
        let blank = self.blank_cell();
        for row in self.cells.iter_mut() {
            row.fill(blank);
        }
        self.cursor_x = 0;
        self.cursor_y = 0;
        self.wrap_pending = false;
        self.mark_region_dirty(0, H - 1);
    }

    pub fn clear_line(&mut self, row: usize) -> Result<(), ConsoleError> {
        if row >= H {
            return Err(ConsoleError::OutOfBounds);
        }
        let blank = self.blank_cell();
        self.cells[row].fill(blank);
        self.mark_dirty(row);
        Ok(())
    }

    /// Full reset (`ESC c`): grid, colors, scroll region, cursor.
    pub fn reset(&mut self) {
        self.reset_colors();
        self.scroll_top = 0;
        self.scroll_bottom = H - 1;
        self.cursor_visible = true;
        self.saved_cursor = None;
        self.parser = ParserState::Ground;
        self.clear();
    }

    pub fn set_scroll_region(&mut self, top: usize, bottom: usize) -> Result<(), ConsoleError> {
        if top >= bottom || bottom >= H {
            return Err(ConsoleError::InvalidScrollRegion);
        }
        self.scroll_top = top;
        self.scroll_bottom = bottom;
        self.cursor_x = 0;
        self.cursor_y = 0;
        self.wrap_pending = false;
        Ok(())
    }

    pub fn reset_scroll_region(&mut self) {
        self.scroll_top = 0;
        self.scroll_bottom = H - 1;
    }

    fn copy_row(&mut self, dst: usize, src: usize) {
        let mut x = 0;
        while x < W {
            self.cells[dst][x] = self.cells[src][x];
            x += 1;
        }
    }

    /// Scroll the scroll region up by `lines` (clamped to its height),
    /// blanking the freed rows at the bottom.
    pub fn scroll_up(&mut self, lines: usize) {
        let height = self.scroll_bottom - self.scroll_top + 1;
        let lines = lines.min(height);
        if lines == 0 {
            return;
        }
        let mut row = self.scroll_top;
        while row + lines <= self.scroll_bottom {
            self.copy_row(row, row + lines);
            row += 1;
        }
        let blank = self.blank_cell();
        while row <= self.scroll_bottom {
            self.cells[row].fill(blank);
            row += 1;
        }
        self.mark_region_dirty(self.scroll_top, self.scroll_bottom);
        self.stats.lines_scrolled = self.stats.lines_scrolled.saturating_add(lines as u64);
    }

    /// Scroll the scroll region down by `lines`, blanking freed rows
    /// at the top.
    pub fn scroll_down(&mut self, lines: usize) {
        let height = self.scroll_bottom - self.scroll_top + 1;
        let lines = lines.min(height);
        if lines == 0 {
            return;
        }
        let mut row = self.scroll_bottom;
        loop {
            if row >= self.scroll_top + lines {
                self.copy_row(row, row - lines);
            } else {
                break;
            }
            if row == self.scroll_top {
                break;
            }
            row -= 1;
        }
        let blank = self.blank_cell();
        let mut row = self.scroll_top;
        while row < self.scroll_top + lines {
            self.cells[row].fill(blank);
            row += 1;
        }
        self.mark_region_dirty(self.scroll_top, self.scroll_bottom);
        self.stats.lines_scrolled = self.stats.lines_scrolled.saturating_add(lines as u64);
    }

    /// Insert blank lines at the cursor row, pushing lines down inside
    /// the scroll region. No-op when the cursor is outside the region.
    pub fn insert_lines(&mut self, lines: usize) {
        if self.cursor_y < self.scroll_top || self.cursor_y > self.scroll_bottom {
            return;
        }
        let available = self.scroll_bottom - self.cursor_y + 1;
        let lines = lines.min(available);
        if lines == 0 {
            return;
        }
        let mut row = self.scroll_bottom;
        while row >= self.cursor_y + lines {
            self.copy_row(row, row - lines);
            if row == 0 {
                break;
            }
            row -= 1;
        }
        let blank = self.blank_cell();
        let mut row = self.cursor_y;
        while row < self.cursor_y + lines {
            self.cells[row].fill(blank);
            row += 1;
        }
        self.mark_region_dirty(self.cursor_y, self.scroll_bottom);
    }

    /// Delete lines at the cursor row, pulling lines up inside the
    /// scroll region. No-op when the cursor is outside the region.
    pub fn delete_lines(&mut self, lines: usize) {
        if self.cursor_y < self.scroll_top || self.cursor_y > self.scroll_bottom {
            return;
        }
        let available = self.scroll_bottom - self.cursor_y + 1;
        let lines = lines.min(available);
        if lines == 0 {
            return;
        }
        let mut row = self.cursor_y;
        while row + lines <= self.scroll_bottom {
            self.copy_row(row, row + lines);
            row += 1;
        }
        let blank = self.blank_cell();
        while row <= self.scroll_bottom {
            self.cells[row].fill(blank);
            row += 1;
        }
        self.mark_region_dirty(self.cursor_y, self.scroll_bottom);
    }

    /// Delete characters at the cursor, shifting the line left.
    pub fn delete_chars(&mut self, count: usize) {
        let available = W - self.cursor_x;
        let count = count.min(available);
        if count == 0 {
            return;
        }
        let y = self.cursor_y;
        let mut x = self.cursor_x;
        while x + count < W {
            self.cells[y][x] = self.cells[y][x + count];
            x += 1;
        }
        let blank = self.blank_cell();
        while x < W {
            self.cells[y][x] = blank;
            x += 1;
        }
        self.mark_dirty(y);
        self.wrap_pending = false;
    }

    /// Insert blank characters at the cursor, shifting the line right.
    pub fn insert_blank_chars(&mut self, count: usize) {
        let available = W - self.cursor_x;
        let count = count.min(available);
        if count == 0 {
            return;
        }
        let y = self.cursor_y;
        let mut x = W - 1;
        while x >= self.cursor_x + count {
            self.cells[y][x] = self.cells[y][x - count];
            if x == 0 {
                break;
            }
            x -= 1;
        }
        let blank = self.blank_cell();
        let mut x = self.cursor_x;
        while x < self.cursor_x + count {
            self.cells[y][x] = blank;
            x += 1;
        }
        self.mark_dirty(y);
        self.wrap_pending = false;
    }

    fn erase_in_line(&mut self, mode: u16) {
        let y = self.cursor_y;
        let blank = self.blank_cell();
        let (start, end) = match mode {
            0 => (self.cursor_x, W - 1),
            1 => (0, self.cursor_x),
            2 => (0, W - 1),
            _ => return,
        };
        let mut x = start;
        while x <= end {
            self.cells[y][x] = blank;
            x += 1;
        }
        self.mark_dirty(y);
    }

    fn erase_in_display(&mut self, mode: u16) {
        let blank = self.blank_cell();
        match mode {
            0 => {
                self.erase_in_line(0);
                let mut row = self.cursor_y + 1;
                while row < H {
                    self.cells[row].fill(blank);
                    self.mark_dirty(row);
                    row += 1;
                }
            }
            1 => {
                let mut row = 0;
                while row < self.cursor_y {
                    self.cells[row].fill(blank);
                    self.mark_dirty(row);
                    row += 1;
                }
                self.erase_in_line(1);
            }
            2 | 3 => {
                for row in self.cells.iter_mut() {
                    row.fill(blank);
                }
                self.mark_region_dirty(0, H - 1);
            }
            _ => {}
        }
    }

    fn save_cursor(&mut self) {
        self.saved_cursor = Some((
            self.cursor_x,
            self.cursor_y,
            self.fg,
            self.bg,
            self.bold,
            self.reverse,
        ));
    }

    fn restore_cursor(&mut self) {
        if let Some((x, y, fg, bg, bold, reverse)) = self.saved_cursor {
            self.cursor_x = x.min(W - 1);
            self.cursor_y = y.min(H - 1);
            self.fg = fg;
            self.bg = bg;
            self.bold = bold;
            self.reverse = reverse;
            self.wrap_pending = false;
        }
    }

    fn newline(&mut self) {
        self.wrap_pending = false;
        if self.cursor_y == self.scroll_bottom {
            self.scroll_up(1);
        } else if self.cursor_y + 1 < H {
            self.cursor_y += 1;
        }
    }

    fn write_glyph(&mut self, byte: u8) {
        if self.wrap_pending {
            self.cursor_x = 0;
            self.newline();
        }
        let (fg, bg) = self.effective_colors();
        self.cells[self.cursor_y][self.cursor_x] = Cell::new(byte, fg, bg);
        self.mark_dirty(self.cursor_y);
        self.stats.glyphs_written = self.stats.glyphs_written.saturating_add(1);
        if self.cursor_x + 1 >= W {
            self.wrap_pending = true;
        } else {
            self.cursor_x += 1;
        }
    }

    /// Feed one byte through the escape parser. Unknown controls and
    /// malformed/overflowing escape sequences are counted and ignored;
    /// they never partially mutate the grid.
    pub fn put_byte(&mut self, byte: u8) {
        self.stats.bytes_received = self.stats.bytes_received.saturating_add(1);
        match self.parser {
            ParserState::Ground => self.put_byte_ground(byte),
            ParserState::Escape => match byte {
                b'[' => {
                    self.parser = ParserState::Csi;
                    self.csi_params = [0; MAX_CSI_PARAMS];
                    self.csi_len = 0;
                    self.csi_current = 0;
                    self.csi_has_current = false;
                    self.csi_private = false;
                    self.csi_overflow = false;
                }
                b'7' => {
                    self.save_cursor();
                    self.parser = ParserState::Ground;
                }
                b'8' => {
                    self.restore_cursor();
                    self.parser = ParserState::Ground;
                }
                b'c' => {
                    self.reset();
                }
                _ => {
                    self.stats.ignored_escapes = self.stats.ignored_escapes.saturating_add(1);
                    self.parser = ParserState::Ground;
                }
            },
            ParserState::Csi => self.put_byte_csi(byte),
        }
    }

    fn put_byte_ground(&mut self, byte: u8) {
        match byte {
            0x1B => self.parser = ParserState::Escape,
            b'\n' => {
                self.cursor_x = 0;
                self.newline();
            }
            b'\r' => {
                self.cursor_x = 0;
                self.wrap_pending = false;
            }
            // Non-destructive, like a real terminal: shells erase with
            // the "\b \b" sequence.
            0x08 => {
                if self.wrap_pending {
                    self.wrap_pending = false;
                } else if self.cursor_x > 0 {
                    self.cursor_x -= 1;
                }
            }
            b'\t' => {
                self.wrap_pending = false;
                let next = (self.cursor_x / 8 + 1) * 8;
                self.cursor_x = next.min(W - 1);
            }
            _ if is_printable(byte) => self.write_glyph(byte),
            _ => {
                self.stats.ignored_controls = self.stats.ignored_controls.saturating_add(1);
            }
        }
    }

    fn csi_push_param(&mut self) {
        if self.csi_current > MAX_CSI_PARAM {
            self.csi_overflow = true;
        }
        if self.csi_len < MAX_CSI_PARAMS {
            self.csi_params[self.csi_len] = self.csi_current.min(u16::MAX as u32) as u16;
            self.csi_len += 1;
        } else {
            self.csi_overflow = true;
        }
        self.csi_current = 0;
        self.csi_has_current = false;
    }

    fn put_byte_csi(&mut self, byte: u8) {
        match byte {
            b'0'..=b'9' => {
                self.csi_current = self
                    .csi_current
                    .saturating_mul(10)
                    .saturating_add((byte - b'0') as u32);
                if self.csi_current > MAX_CSI_PARAM {
                    self.csi_overflow = true;
                }
                self.csi_has_current = true;
            }
            b';' => self.csi_push_param(),
            b'?' if self.csi_len == 0 && !self.csi_has_current => {
                self.csi_private = true;
            }
            0x1B => {
                // Aborted sequence: counted, then the new escape starts.
                self.stats.ignored_escapes = self.stats.ignored_escapes.saturating_add(1);
                self.parser = ParserState::Escape;
            }
            0x40..=0x7E => {
                if self.csi_has_current || self.csi_len > 0 {
                    self.csi_push_param();
                }
                self.parser = ParserState::Ground;
                if self.csi_overflow {
                    self.stats.ignored_escapes = self.stats.ignored_escapes.saturating_add(1);
                } else {
                    self.dispatch_csi(byte);
                }
            }
            _ => {
                self.stats.ignored_escapes = self.stats.ignored_escapes.saturating_add(1);
                self.parser = ParserState::Ground;
            }
        }
    }

    fn param(&self, index: usize, default: u16) -> u16 {
        if index < self.csi_len {
            let value = self.csi_params[index];
            if value == 0 { default } else { value }
        } else {
            default
        }
    }

    fn dispatch_csi(&mut self, final_byte: u8) {
        match final_byte {
            b'A' => self.move_cursor_clamped(0, -(self.param(0, 1) as i32)),
            b'B' => self.move_cursor_clamped(0, self.param(0, 1) as i32),
            b'C' => self.move_cursor_clamped(self.param(0, 1) as i32, 0),
            b'D' => self.move_cursor_clamped(-(self.param(0, 1) as i32), 0),
            b'E' => {
                self.move_cursor_clamped(0, self.param(0, 1) as i32);
                self.cursor_x = 0;
            }
            b'F' => {
                self.move_cursor_clamped(0, -(self.param(0, 1) as i32));
                self.cursor_x = 0;
            }
            b'G' | b'`' => {
                self.cursor_x = (self.param(0, 1) as usize - 1).min(W - 1);
                self.wrap_pending = false;
            }
            b'd' => {
                self.cursor_y = (self.param(0, 1) as usize - 1).min(H - 1);
                self.wrap_pending = false;
            }
            b'H' | b'f' => {
                self.cursor_y = (self.param(0, 1) as usize - 1).min(H - 1);
                self.cursor_x = (self.param(1, 1) as usize - 1).min(W - 1);
                self.wrap_pending = false;
            }
            b'J' => self.erase_in_display(self.param(0, 0)),
            b'K' => self.erase_in_line(self.param(0, 0)),
            b'L' => self.insert_lines(self.param(0, 1) as usize),
            b'M' => self.delete_lines(self.param(0, 1) as usize),
            b'P' => self.delete_chars(self.param(0, 1) as usize),
            b'@' => self.insert_blank_chars(self.param(0, 1) as usize),
            b'X' => {
                let count = (self.param(0, 1) as usize).min(W - self.cursor_x);
                let blank = self.blank_cell();
                let mut x = self.cursor_x;
                while x < self.cursor_x + count {
                    self.cells[self.cursor_y][x] = blank;
                    x += 1;
                }
                self.mark_dirty(self.cursor_y);
            }
            b'S' => self.scroll_up(self.param(0, 1) as usize),
            b'T' => self.scroll_down(self.param(0, 1) as usize),
            b'm' => self.apply_sgr(),
            b'r' => {
                let top = self.param(0, 1) as usize;
                let bottom = self.param(1, H as u16) as usize;
                if top >= 1 && bottom <= H && self.set_scroll_region(top - 1, bottom - 1).is_err() {
                    self.stats.ignored_escapes = self.stats.ignored_escapes.saturating_add(1);
                }
            }
            b's' => self.save_cursor(),
            b'u' => self.restore_cursor(),
            b'h' | b'l' if self.csi_private && self.param(0, 0) == 25 => {
                self.cursor_visible = final_byte == b'h';
            }
            _ => {
                self.stats.ignored_escapes = self.stats.ignored_escapes.saturating_add(1);
            }
        }
    }

    fn apply_sgr(&mut self) {
        if self.csi_len == 0 {
            self.reset_colors();
            return;
        }
        let mut i = 0;
        while i < self.csi_len {
            match self.csi_params[i] {
                0 => self.reset_colors(),
                1 => self.bold = true,
                7 => self.reverse = true,
                22 => self.bold = false,
                27 => self.reverse = false,
                30..=37 => {
                    if let Some(color) = Color::from_ansi((self.csi_params[i] - 30) as u8) {
                        self.fg = color;
                    }
                }
                39 => self.fg = Color::LightGray,
                40..=47 => {
                    if let Some(color) = Color::from_ansi((self.csi_params[i] - 40) as u8) {
                        self.bg = color;
                    }
                }
                49 => self.bg = Color::Black,
                90..=97 => {
                    if let Some(color) = Color::from_ansi((self.csi_params[i] - 90 + 8) as u8) {
                        self.fg = color;
                    }
                }
                100..=107 => {
                    if let Some(color) = Color::from_ansi((self.csi_params[i] - 100 + 8) as u8) {
                        self.bg = color;
                    }
                }
                _ => {
                    self.stats.ignored_escapes = self.stats.ignored_escapes.saturating_add(1);
                }
            }
            i += 1;
        }
    }

    pub fn write_bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.put_byte(byte);
        }
    }

    /// Write text. Non-ASCII characters become `?` and are counted in
    /// [`ConsoleStats::rejected_glyphs`] (see module docs).
    pub fn write_str(&mut self, text: &str) {
        for ch in text.chars() {
            if ch.is_ascii() {
                self.put_byte(ch as u8);
            } else {
                self.stats.rejected_glyphs = self.stats.rejected_glyphs.saturating_add(1);
                self.write_glyph(b'?');
            }
        }
    }

    /// Copy a row's glyphs into `out`, truncating to `out.len()`.
    /// Returns bytes copied; `None` if `row` is outside the grid.
    pub fn row_text(&self, row: usize, out: &mut [u8]) -> Option<usize> {
        if row >= H {
            return None;
        }
        let count = W.min(out.len());
        let mut x = 0;
        while x < count {
            out[x] = self.cells[row][x].ch;
            x += 1;
        }
        Some(count)
    }

    /// Length of a row with trailing blanks trimmed.
    pub fn trimmed_row_len(&self, row: usize) -> Option<usize> {
        if row >= H {
            return None;
        }
        let mut len = W;
        while len > 0 && self.cells[row][len - 1].is_blank() {
            len -= 1;
        }
        Some(len)
    }

    /// Push cells to a renderer. With `only_dirty`, just changed rows
    /// are drawn (the incremental framebuffer path); drawn rows are
    /// marked clean. Returns the number of cells drawn.
    pub fn render_to<S: CellSink>(&mut self, sink: &mut S, only_dirty: bool) -> usize {
        let mut drawn = 0;
        let mut y = 0;
        while y < H {
            if !only_dirty || (self.dirty_rows >> y) & 1 == 1 {
                let mut x = 0;
                while x < W {
                    sink.draw_cell(x, y, self.cells[y][x]);
                    x += 1;
                    drawn += 1;
                }
                self.dirty_rows &= !(1u64 << y);
            }
            y += 1;
        }
        sink.draw_cursor(self.cursor_x, self.cursor_y, self.cursor_visible);
        drawn
    }
}

impl<const W: usize, const H: usize> TextConsole<W, H> {
    /// Write at most `budget` glyphs of `text`, returning how many
    /// were written. Used by status/banner lines so they truncate on
    /// one row instead of wrapping into the next subsystem's line.
    fn write_truncated(&mut self, text: &str, budget: usize) -> usize {
        let mut written = 0;
        for ch in text.chars() {
            if written >= budget {
                break;
            }
            if ch.is_ascii() && is_printable(ch as u8) {
                self.write_glyph(ch as u8);
            } else {
                if !ch.is_ascii() {
                    self.stats.rejected_glyphs = self.stats.rejected_glyphs.saturating_add(1);
                }
                self.write_glyph(b'?');
            }
            written += 1;
        }
        written
    }

    fn begin_fresh_line(&mut self) {
        if self.cursor_x != 0 || self.wrap_pending {
            self.cursor_x = 0;
            self.newline();
        }
    }

    fn end_line(&mut self) {
        self.cursor_x = 0;
        self.newline();
    }

    /// One subsystem status line: `[ OK ] memory - 512 MiB usable`.
    /// The marker is colored by state, the detail is dimmed, the line
    /// truncates to the grid width, and the caller's colors are
    /// restored afterwards.
    pub fn write_status_line(&mut self, name: &str, state: SubsystemState, detail: &str) {
        let saved = (self.fg, self.bg, self.bold, self.reverse);
        self.begin_fresh_line();
        let mut budget = W;
        self.set_colors(state.color(), Color::Black);
        self.bold = true;
        self.reverse = false;
        budget -= self.write_truncated(state.marker(), budget);
        self.reset_colors();
        budget -= self.write_truncated(" ", budget);
        budget -= self.write_truncated(name, budget);
        if !detail.is_empty() && budget > 3 {
            budget -= self.write_truncated(" - ", budget);
            self.set_colors(Color::DarkGray, Color::Black);
            self.write_truncated(detail, budget);
        }
        self.fg = saved.0;
        self.bg = saved.1;
        self.bold = saved.2;
        self.reverse = saved.3;
        self.end_line();
    }

    /// One log line: `[INFO ] memory: frame allocator ready`.
    pub fn write_log_line(&mut self, level: Level, subsystem: &str, message: &str) {
        let saved = (self.fg, self.bg, self.bold, self.reverse);
        let (label, color) = level_label(level);
        self.begin_fresh_line();
        let mut budget = W;
        self.set_colors(color, Color::Black);
        self.bold = matches!(level, Level::Error | Level::Fatal);
        self.reverse = false;
        budget -= self.write_truncated("[", budget);
        budget -= self.write_truncated(label, budget);
        budget -= self.write_truncated("] ", budget);
        self.reset_colors();
        budget -= self.write_truncated(subsystem, budget);
        if !message.is_empty() && budget > 2 {
            budget -= self.write_truncated(": ", budget);
            self.write_truncated(message, budget);
        }
        self.fg = saved.0;
        self.bg = saved.1;
        self.bold = saved.2;
        self.reverse = saved.3;
        self.end_line();
    }

    /// Boot banner with phase progress, e.g.
    /// `boot phase: memory ready [######--------] 3/7`.
    /// The last line states the display wiring honestly: this grid is
    /// the console core, a framebuffer font renderer is not attached
    /// yet, so the banner is not evidence of a live display.
    pub fn render_boot_banner(&mut self, phase: BootPhase) {
        let saved = (self.fg, self.bg, self.bold, self.reverse);
        self.begin_fresh_line();
        self.set_colors(Color::LightCyan, Color::Black);
        self.bold = true;
        self.reverse = false;
        self.write_truncated("AWE Cellkernel", W);
        self.reset_colors();
        self.write_truncated(" - CELL architecture OS", W.saturating_sub(14));
        self.end_line();

        let (done, total) = boot_phase_progress(phase);
        let mut budget = W;
        budget -= self.write_truncated("boot phase: ", budget);
        budget -= self.write_truncated(boot_phase_label(phase), budget);
        budget -= self.write_truncated(" [", budget);
        let bar_width = 14usize.min(budget.saturating_sub(6));
        let filled = done
            .checked_mul(bar_width)
            .and_then(|scaled| scaled.checked_div(total))
            .unwrap_or(0);
        let mut i = 0;
        while i < bar_width {
            self.write_glyph(if i < filled { b'#' } else { b'-' });
            i += 1;
        }
        budget -= bar_width;
        budget -= self.write_truncated("] ", budget);
        // Single digits: total phases fit in one digit by construction.
        if budget >= 3 {
            self.write_glyph(b'0' + done.min(9) as u8);
            self.write_glyph(b'/');
            self.write_glyph(b'0' + total.min(9) as u8);
        }
        self.end_line();

        self.set_colors(Color::DarkGray, Color::Black);
        self.write_truncated(
            "display: text console core (framebuffer renderer not yet wired)",
            W,
        );
        self.fg = saved.0;
        self.bg = saved.1;
        self.bold = saved.2;
        self.reverse = saved.3;
        self.end_line();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awe_boot_protocol::Architecture;

    fn row<const W: usize, const H: usize>(console: &TextConsole<W, H>, y: usize) -> [u8; 64] {
        let mut out = [b' '; 64];
        let n = console.row_text(y, &mut out).unwrap();
        let mut i = n;
        while i < 64 {
            out[i] = b' ';
            i += 1;
        }
        out
    }

    fn row_starts_with<const W: usize, const H: usize>(
        console: &TextConsole<W, H>,
        y: usize,
        prefix: &[u8],
    ) -> bool {
        &row(console, y)[..prefix.len()] == prefix
    }

    #[test]
    fn dimensions_are_validated_fail_closed() {
        assert_eq!(
            TextConsole::<0, 25>::new().err(),
            Some(ConsoleError::ZeroDimension)
        );
        assert_eq!(
            TextConsole::<80, 0>::new().err(),
            Some(ConsoleError::ZeroDimension)
        );
        assert_eq!(
            TextConsole::<{ MAX_COLS + 1 }, 25>::new().err(),
            Some(ConsoleError::DimensionTooLarge)
        );
        assert_eq!(
            TextConsole::<80, { MAX_ROWS + 1 }>::new().err(),
            Some(ConsoleError::DimensionTooLarge)
        );
        assert!(BootConsole::new().is_ok());
    }

    #[test]
    fn writes_text_and_tracks_cursor() {
        let mut c = TextConsole::<20, 5>::new().unwrap();
        c.write_str("hello\nworld");
        assert!(row_starts_with(&c, 0, b"hello"));
        assert!(row_starts_with(&c, 1, b"world"));
        assert_eq!(c.cursor(), (5, 1));
        assert_eq!(c.stats().glyphs_written, 10);
    }

    #[test]
    fn exact_line_fill_defers_wrap_until_next_glyph() {
        let mut c = TextConsole::<5, 3>::new().unwrap();
        c.write_str("abcde");
        // No scroll, no wrap yet: cursor rests on the last column.
        assert_eq!(c.cursor(), (4, 0));
        assert!(row_starts_with(&c, 0, b"abcde"));
        c.write_str("f");
        assert!(row_starts_with(&c, 0, b"abcde"));
        assert!(row_starts_with(&c, 1, b"f"));
        assert_eq!(c.stats().lines_scrolled, 0);
    }

    #[test]
    fn newline_at_bottom_scrolls() {
        let mut c = TextConsole::<10, 3>::new().unwrap();
        c.write_str("one\ntwo\nthree\nfour");
        assert!(row_starts_with(&c, 0, b"two"));
        assert!(row_starts_with(&c, 1, b"three"));
        assert!(row_starts_with(&c, 2, b"four"));
        assert_eq!(c.stats().lines_scrolled, 1);
    }

    #[test]
    fn scroll_region_confines_scrolling() {
        let mut c = TextConsole::<10, 5>::new().unwrap();
        c.write_str("header");
        c.set_scroll_region(1, 3).unwrap();
        c.move_cursor(0, 1).unwrap();
        c.write_str("a\nb\nc\nd");
        assert!(row_starts_with(&c, 0, b"header"));
        assert!(row_starts_with(&c, 1, b"b"));
        assert!(row_starts_with(&c, 2, b"c"));
        assert!(row_starts_with(&c, 3, b"d"));
        assert_eq!(c.trimmed_row_len(4), Some(0));
    }

    #[test]
    fn invalid_scroll_region_is_refused_unchanged() {
        let mut c = TextConsole::<10, 5>::new().unwrap();
        assert_eq!(
            c.set_scroll_region(3, 3),
            Err(ConsoleError::InvalidScrollRegion)
        );
        assert_eq!(
            c.set_scroll_region(4, 2),
            Err(ConsoleError::InvalidScrollRegion)
        );
        assert_eq!(
            c.set_scroll_region(0, 5),
            Err(ConsoleError::InvalidScrollRegion)
        );
        assert_eq!(c.scroll_region(), (0, 4));
    }

    #[test]
    fn tab_and_backspace_behave_like_a_terminal() {
        let mut c = TextConsole::<40, 3>::new().unwrap();
        c.write_str("a\tb");
        assert_eq!(c.cell_at(8, 0).unwrap().ch, b'b');
        c.write_str("\rxy\x08 \x08");
        assert!(row_starts_with(&c, 0, b"x "));
        assert_eq!(c.cursor(), (1, 0));
    }

    #[test]
    fn sgr_colors_bold_bright_reverse_and_reset() {
        let mut c = TextConsole::<20, 3>::new().unwrap();
        c.write_str("\x1b[31mR\x1b[1mB\x1b[0mN\x1b[92;44mG\x1b[7mV\x1b[27mW");
        assert_eq!(c.cell_at(0, 0).unwrap().fg, Color::Red);
        assert_eq!(c.cell_at(1, 0).unwrap().fg, Color::LightRed);
        assert_eq!(c.cell_at(2, 0).unwrap().fg, Color::LightGray);
        let g = c.cell_at(3, 0).unwrap();
        assert_eq!((g.fg, g.bg), (Color::LightGreen, Color::Blue));
        let v = c.cell_at(4, 0).unwrap();
        assert_eq!((v.fg, v.bg), (Color::Blue, Color::LightGreen));
        let w = c.cell_at(5, 0).unwrap();
        assert_eq!((w.fg, w.bg), (Color::LightGreen, Color::Blue));
    }

    #[test]
    fn csi_cursor_moves_clamp_to_grid() {
        let mut c = TextConsole::<10, 4>::new().unwrap();
        c.write_str("\x1b[3;5HX");
        assert_eq!(c.cell_at(4, 2).unwrap().ch, b'X');
        c.write_str("\x1b[99B\x1b[99C");
        assert_eq!(c.cursor(), (9, 3));
        c.write_str("\x1b[99A\x1b[99D");
        assert_eq!(c.cursor(), (0, 0));
        c.write_str("\x1b[2E");
        assert_eq!(c.cursor(), (0, 2));
    }

    #[test]
    fn csi_split_across_writes_still_parses() {
        let mut c = TextConsole::<20, 3>::new().unwrap();
        c.write_bytes(b"\x1b[3");
        c.write_bytes(b"2mOK");
        assert_eq!(c.cell_at(0, 0).unwrap().fg, Color::Green);
        assert!(row_starts_with(&c, 0, b"OK"));
    }

    #[test]
    fn overflowing_csi_is_ignored_wholesale() {
        let mut c = TextConsole::<20, 3>::new().unwrap();
        c.write_str("ab");
        // Parameter far beyond the cap: no partial cursor move.
        c.write_str("\x1b[99999C");
        assert_eq!(c.cursor(), (2, 0));
        assert_eq!(c.stats().ignored_escapes, 1);
        // Too many parameters: also refused as a whole.
        c.write_str("\x1b[1;2;3;4;5;6;7;8;9m");
        assert_eq!(c.colors(), (Color::LightGray, Color::Black));
        assert_eq!(c.stats().ignored_escapes, 2);
    }

    #[test]
    fn unknown_escapes_and_controls_are_counted_not_printed() {
        let mut c = TextConsole::<20, 3>::new().unwrap();
        c.write_bytes(b"a\x07\x00\x1b[999zb");
        assert!(row_starts_with(&c, 0, b"ab"));
        assert_eq!(c.stats().ignored_controls, 2);
        assert_eq!(c.stats().ignored_escapes, 1);
    }

    #[test]
    fn erase_display_and_line_modes() {
        let mut c = TextConsole::<10, 3>::new().unwrap();
        c.write_str("0123456789\nabcdefghij\nABCDEFGHIJ");
        c.write_str("\x1b[2;4H\x1b[K");
        assert!(row_starts_with(&c, 1, b"abc"));
        assert_eq!(c.trimmed_row_len(1), Some(3));
        c.write_str("\x1b[1J");
        assert_eq!(c.trimmed_row_len(0), Some(0));
        assert!(row_starts_with(&c, 2, b"ABCDEFGHIJ"));
        c.write_str("\x1b[2J");
        assert_eq!(c.trimmed_row_len(2), Some(0));
    }

    #[test]
    fn insert_and_delete_lines_and_chars() {
        let mut c = TextConsole::<10, 4>::new().unwrap();
        c.write_str("one\ntwo\nthree");
        c.write_str("\x1b[2;1H\x1b[L");
        assert!(row_starts_with(&c, 1, b""));
        assert_eq!(c.trimmed_row_len(1), Some(0));
        assert!(row_starts_with(&c, 2, b"two"));
        assert!(row_starts_with(&c, 3, b"three"));
        c.write_str("\x1b[M");
        assert!(row_starts_with(&c, 1, b"two"));
        c.write_str("\x1b[1;2H\x1b[P");
        assert!(row_starts_with(&c, 0, b"oe"));
        c.write_str("\x1b[1;2H\x1b[2@");
        assert!(row_starts_with(&c, 0, b"o  e"));
    }

    #[test]
    fn save_restore_cursor_and_visibility() {
        let mut c = TextConsole::<20, 4>::new().unwrap();
        c.write_str("\x1b[32mab\x1b[s\x1b[3;3H\x1b[31mX\x1b[uY");
        assert_eq!(c.cell_at(2, 0).unwrap().ch, b'Y');
        assert_eq!(c.cell_at(2, 0).unwrap().fg, Color::Green);
        assert!(c.cursor_visible());
        c.write_str("\x1b[?25l");
        assert!(!c.cursor_visible());
        c.write_str("\x1b[?25h");
        assert!(c.cursor_visible());
    }

    #[test]
    fn full_reset_clears_grid_colors_and_region() {
        let mut c = TextConsole::<20, 4>::new().unwrap();
        c.set_scroll_region(1, 3).unwrap();
        c.write_str("\x1b[31mtext\x1b[?25l\x1bc");
        assert_eq!(c.trimmed_row_len(1), Some(0));
        assert_eq!(c.colors(), (Color::LightGray, Color::Black));
        assert_eq!(c.scroll_region(), (0, 3));
        assert!(c.cursor_visible());
        assert_eq!(c.cursor(), (0, 0));
    }

    #[test]
    fn set_cell_bounds_and_glyph_are_fail_closed() {
        let mut c = TextConsole::<10, 3>::new().unwrap();
        assert_eq!(
            c.set_cell(10, 0, Cell::BLANK),
            Err(ConsoleError::OutOfBounds)
        );
        assert_eq!(
            c.set_cell(0, 3, Cell::BLANK),
            Err(ConsoleError::OutOfBounds)
        );
        assert_eq!(
            c.set_cell(0, 0, Cell::new(0, Color::White, Color::Black)),
            Err(ConsoleError::InvalidGlyph)
        );
        assert_eq!(c.cell_at(10, 0), None);
        assert_eq!(c.row_text(3, &mut [0u8; 4]), None);
        c.set_cell(1, 1, Cell::new(b'Z', Color::Yellow, Color::Blue))
            .unwrap();
        assert_eq!(c.cell_at(1, 1).unwrap().ch, b'Z');
    }

    #[test]
    fn non_ascii_is_visible_and_counted_never_dropped() {
        let mut c = TextConsole::<20, 3>::new().unwrap();
        // Armenian greeting: no glyphs in the ASCII grid yet.
        c.write_str("\u{0562}\u{0561}\u{0580}\u{0565}\u{0582}");
        assert!(row_starts_with(&c, 0, b"?????"));
        assert_eq!(c.stats().rejected_glyphs, 5);
    }

    struct RecordingSink {
        cells: usize,
        cursor: (usize, usize, bool),
        last: Option<Cell>,
    }
    impl CellSink for RecordingSink {
        fn draw_cell(&mut self, _x: usize, _y: usize, cell: Cell) {
            self.cells += 1;
            self.last = Some(cell);
        }
        fn draw_cursor(&mut self, x: usize, y: usize, visible: bool) {
            self.cursor = (x, y, visible);
        }
    }

    #[test]
    fn dirty_rows_drive_incremental_render() {
        let mut c = TextConsole::<10, 4>::new().unwrap();
        let mut sink = RecordingSink {
            cells: 0,
            cursor: (0, 0, false),
            last: None,
        };
        // Fresh console: every row is dirty.
        assert_eq!(c.render_to(&mut sink, true), 40);
        assert_eq!(c.dirty_rows(), 0);
        c.write_str("hi");
        assert_eq!(c.dirty_rows(), 0b0001);
        assert_eq!(c.render_to(&mut sink, true), 10);
        assert_eq!(sink.cells, 50);
        assert_eq!(sink.cursor, (2, 0, true));
        // Nothing changed: incremental render draws no cells.
        assert_eq!(c.render_to(&mut sink, true), 0);
        // Full render ignores dirtiness.
        assert_eq!(c.render_to(&mut sink, false), 40);
    }

    #[test]
    fn status_line_format_color_and_no_wrap_truncation() {
        let mut c = TextConsole::<40, 4>::new().unwrap();
        c.write_status_line("memory", SubsystemState::Ready, "512 MiB usable");
        assert!(row_starts_with(&c, 0, b"[ OK ] memory - 512 MiB usable"));
        assert_eq!(c.cell_at(0, 0).unwrap().fg, Color::LightGreen);
        c.write_status_line(
            "interrupts",
            SubsystemState::Failed,
            "a detail far too long to fit on this row at all",
        );
        assert!(row_starts_with(&c, 1, b"[FAIL] interrupts - a detail"));
        assert_eq!(c.cell_at(0, 1).unwrap().fg, Color::LightRed);
        // Truncated, not wrapped: row 2 stays empty, cursor is on it.
        assert_eq!(c.trimmed_row_len(2), Some(0));
        assert_eq!(c.cursor(), (0, 2));
        // Caller colors restored.
        assert_eq!(c.colors(), (Color::LightGray, Color::Black));
    }

    #[test]
    fn log_line_renders_level_and_subsystem() {
        let mut c = TextConsole::<40, 3>::new().unwrap();
        c.write_log_line(Level::Warn, "scheduler", "run queue full");
        assert!(row_starts_with(&c, 0, b"[WARN ] scheduler: run queue full"));
        assert_eq!(c.cell_at(1, 0).unwrap().fg, Color::Yellow);
        c.write_log_line(Level::Fatal, "memory", "no frames");
        assert_eq!(c.cell_at(1, 1).unwrap().fg, Color::White);
    }

    #[test]
    fn boot_banner_shows_phase_progress_and_honest_display_state() {
        let mut c = BootConsole::new().unwrap();
        c.render_boot_banner(BootPhase::MemoryReady);
        assert!(row_starts_with(
            &c,
            0,
            b"AWE Cellkernel - CELL architecture OS"
        ));
        assert!(row_starts_with(
            &c,
            1,
            b"boot phase: memory ready [######--------] 3/7"
        ));
        assert!(row_starts_with(
            &c,
            2,
            b"display: text console core (framebuffer renderer not yet wired)"
        ));
        assert_eq!(boot_phase_progress(BootPhase::Running), (7, 7));
        assert_eq!(boot_phase_label(BootPhase::Running), "running");
    }

    fn framebuffer_info() -> BootInfo {
        let mut info = BootInfo::empty(Architecture::X86_64);
        info.framebuffer_address = 0x8000_0000;
        info.framebuffer_width = 1280;
        info.framebuffer_height = 800;
        info.framebuffer_pitch = 1280 * 4;
        info.framebuffer_size = 1280 * 4 * 800;
        info
    }

    #[test]
    fn framebuffer_geometry_derives_grid_and_clamps() {
        let info = framebuffer_info();
        let geometry = ConsoleGeometry::from_framebuffer(&info, 8, 16, 4).unwrap();
        assert_eq!(
            geometry,
            ConsoleGeometry {
                cols: 160,
                rows: 50
            }
        );
        assert!(geometry.fits::<80, 25>());
        assert!(!geometry.fits::<200, 25>());

        let mut huge = framebuffer_info();
        huge.framebuffer_width = 7680;
        huge.framebuffer_height = 4320;
        huge.framebuffer_pitch = 7680 * 4;
        huge.framebuffer_size = 7680 * 4 * 4320;
        let clamped = ConsoleGeometry::from_framebuffer(&huge, 8, 16, 4).unwrap();
        assert_eq!(
            clamped,
            ConsoleGeometry {
                cols: MAX_COLS,
                rows: MAX_ROWS
            }
        );
    }

    #[test]
    fn framebuffer_geometry_refuses_unverifiable_descriptions() {
        let empty = BootInfo::empty(Architecture::X86_64);
        assert_eq!(
            ConsoleGeometry::from_framebuffer(&empty, 8, 16, 4),
            Err(ConsoleError::FramebufferAbsent)
        );
        let info = framebuffer_info();
        assert_eq!(
            ConsoleGeometry::from_framebuffer(&info, 8, 16, 1),
            Err(ConsoleError::UnsupportedBytesPerPixel)
        );
        assert_eq!(
            ConsoleGeometry::from_framebuffer(&info, 0, 16, 4),
            Err(ConsoleError::FramebufferAbsent)
        );
        let mut short_pitch = framebuffer_info();
        short_pitch.framebuffer_pitch = 1280 * 2;
        assert_eq!(
            ConsoleGeometry::from_framebuffer(&short_pitch, 8, 16, 4),
            Err(ConsoleError::FramebufferPitchTooSmall)
        );
        let mut short_buffer = framebuffer_info();
        short_buffer.framebuffer_size -= 1;
        assert_eq!(
            ConsoleGeometry::from_framebuffer(&short_buffer, 8, 16, 4),
            Err(ConsoleError::FramebufferSizeTooSmall)
        );
        let mut tiny = framebuffer_info();
        tiny.framebuffer_width = 80;
        tiny.framebuffer_height = 48;
        tiny.framebuffer_pitch = 80 * 4;
        tiny.framebuffer_size = 80 * 4 * 48;
        assert_eq!(
            ConsoleGeometry::from_framebuffer(&tiny, 8, 16, 4),
            Err(ConsoleError::FramebufferTooSmall)
        );
        let mut overflowing = framebuffer_info();
        overflowing.framebuffer_pitch = u32::MAX;
        overflowing.framebuffer_height = u32::MAX;
        overflowing.framebuffer_size = u64::MAX;
        // pitch*height fits in u64, so this is size-satisfied but the
        // row count is enormous and must clamp, not wrap.
        let geometry = ConsoleGeometry::from_framebuffer(&overflowing, 8, 16, 4).unwrap();
        assert_eq!(geometry.rows, MAX_ROWS);
    }

    #[test]
    fn color_palette_and_vga_attribute() {
        assert_eq!(Color::from_index(15), Some(Color::White));
        assert_eq!(Color::from_index(16), None);
        assert_eq!(Color::Red.brightened(), Color::LightRed);
        assert_eq!(Color::White.brightened(), Color::White);
        assert_eq!(Color::LightGreen.rgb888(), 0x0055_FF55);
        let cell = Cell::new(b'A', Color::Yellow, Color::Blue);
        assert_eq!(cell.vga_attribute(), 14 | (1 << 4));
        // Bright background masks to 3 bits instead of setting blink.
        let bright_bg = Cell::new(b'A', Color::White, Color::LightBlue);
        assert_eq!(bright_bg.vga_attribute(), 15 | (1 << 4));
    }

    #[test]
    fn scroll_down_and_region_scroll_via_csi() {
        let mut c = TextConsole::<10, 4>::new().unwrap();
        c.write_str("one\ntwo\nthree\nfour");
        c.write_str("\x1b[T");
        assert_eq!(c.trimmed_row_len(0), Some(0));
        assert!(row_starts_with(&c, 1, b"one"));
        assert!(row_starts_with(&c, 3, b"three"));
        c.write_str("\x1b[2S");
        assert!(row_starts_with(&c, 0, b"two"));
        assert!(row_starts_with(&c, 1, b"three"));
    }
}
