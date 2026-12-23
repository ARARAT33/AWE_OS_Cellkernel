//! Bitmap font.
#![allow(clippy::all)]
pub const GLYPH_WIDTH: usize = 8;
pub const GLYPH_HEIGHT: usize = 16;
pub fn glyph(_byte: u8) -> &'static [u8; 16] {
    static ZERO: [u8; 16] = [0; 16];
    &ZERO
}
