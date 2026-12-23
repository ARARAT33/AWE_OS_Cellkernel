//! Framebuffer stub.
#![allow(clippy::all)]
pub const BYTES_PER_PIXEL: usize = 4;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FbError { NullAddress, ZeroDimension, PitchTooSmall, SizeTooSmall }
#[derive(Debug, Clone, Copy)]
pub struct Framebuffer { base: u64, width: u32, height: u32, pitch: u32 }
impl Framebuffer {
    pub fn new(address: u64, size: u64, width: u32, height: u32, pitch: u32) -> Result<Self, FbError> {
        if address == 0 { return Err(FbError::NullAddress); }
        if width == 0 || height == 0 { return Err(FbError::ZeroDimension); }
        let row_bytes = (width as u64) * 4;
        if (pitch as u64) < row_bytes { return Err(FbError::PitchTooSmall); }
        if size < (pitch as u64) * (height as u64) { return Err(FbError::SizeTooSmall); }
        Ok(Self { base: address, width, height, pitch })
    }
    pub fn width(&self) -> u32 { self.width }
    pub fn height(&self) -> u32 { self.height }
    pub fn clear(&self, _rgb: u32) {}
    pub fn fill_rect(&self, _x: i32, _y: i32, _w: u32, _h: u32, _rgb: u32) {}
    pub fn draw_border(&self, _x: i32, _y: i32, _w: u32, _h: u32, _rgb: u32) {}
    pub fn draw_char(&self, _x: u32, _y: u32, _ch: u8, _fg: u32, _bg: u32) {}
    pub fn draw_text(&self, x: u32, _y: u32, text: &str, _fg: u32, _bg: u32) -> u32 {
        x + (text.len() as u32) * 8
    }
    pub fn put_pixel(&self, _x: u32, _y: u32, _rgb: u32) {}
}
