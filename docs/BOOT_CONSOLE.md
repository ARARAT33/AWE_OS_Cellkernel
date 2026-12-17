# Boot console / text-grid UI

`kernel/src/boot_console.rs` is Cellkernel's user-facing console core: the
surface between kernel subsystems (boot progress, logging, subsystem
status, a future shell) and a display renderer.

## Implemented (host-tested, no hardware access)

- `TextConsole<W, H>` cell grid (printable ASCII, 16-color fg/bg),
  cursor with deferred wrap, tab/backspace, scroll region,
  insert/delete lines and characters, erase line/display,
  save/restore cursor, cursor visibility.
- Incremental ANSI/VT parser: SGR colors (normal/bright/bold/reverse),
  cursor motion, erase, insert/delete, scroll, scroll region,
  private `?25` cursor show/hide, `ESC 7/8/c`. Malformed or
  overflowing sequences are counted and ignored wholesale — never
  partially applied.
- Status lines (`[ OK ] memory - ...`, `[FAIL] ...`) that truncate to
  the grid width instead of wrapping, colored log lines driven by
  `logging::Level`, and a boot banner with progress driven by
  `boot_phase::BootPhase`.
- Dirty-row tracking plus a `CellSink` renderer boundary, so a future
  framebuffer font driver redraws only changed rows.
- `ConsoleGeometry::from_framebuffer`: fail-closed validation of the
  `BootInfo` framebuffer fields (address, pitch, buffer size,
  overflow, minimum grid) deriving a text grid for a caller-supplied
  glyph size and bytes-per-pixel.

## Not yet wired — no live-display claim

- No framebuffer MMIO writes, no font glyphs, no keyboard input, and
  QEMU is unavailable in the current environment. Nothing here is
  evidence of a live boot or a lit display.
- `BootInfo` has no pixel-format field, so bytes-per-pixel must be
  stated by the caller and verified; the console never guesses a
  format and writes through it.
- Non-ASCII text (e.g. Armenian) renders as `?` and is counted in
  `ConsoleStats::rejected_glyphs` until a Unicode font exists.
- The boot path does not construct a console yet. Wiring order:
  validate `BootInfo` → derive geometry → static console → attach a
  framebuffer `CellSink` → feed banner/status/log lines → hand the
  grid to the shell.

## Verification

```sh
cargo +nightly test -p aweos-kernel --lib boot_console
cargo +nightly check -p aweos-kernel
```
