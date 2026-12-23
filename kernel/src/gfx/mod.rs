//! AWEOS Graphical Subsystem.
#![allow(clippy::all)]
pub mod desktop;
pub mod fb;
pub mod font;
pub mod input;
pub use fb::{FbError, Framebuffer};
pub use input::KeyboardState;
