//! AWEOS Graphical Subsystem: framebuffer, font, desktop UI, keyboard.
//!
//! | Module    | Purpose                                    |
//! |-----------|--------------------------------------------|
//! | `font`    | Embedded 8×16 bitmap font (VGA-style)      |
//! | `fb`      | Framebuffer renderer (pixels, text, rects) |
//! | `desktop` | Desktop UI (panels, windows, taskbar)      |
//! | `input`   | PS/2 keyboard scancode → ASCII             |

#![allow(clippy::all)]

pub mod desktop;
pub mod fb;
pub mod font;
pub mod input;

pub use fb::{FbError, Framebuffer};
pub use input::KeyboardState;
