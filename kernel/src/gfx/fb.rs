//! Framebuffer renderer: direct pixel writes to a linear framebuffer.
//!
//! Fail-closed: every constructor validates the framebuffer geometry
//! before any write. Pixel format: BGRX little-endian (blue at byte 0,
//! green at 1, red at 2, padding at 3) for 32 bpp.

#![allow(clippy::all)]

use crate::gfx::font;

pub const BYTES_PER_PIXEL: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FbError {
    NullAddress,
    ZeroDimension,
    PitchTooSmall,
    SizeTooSmall,
}

#[derive(Debug, Clone, Copy)]
pub struct Framebuffer {
    base: u64,
    width: u32,
    height: u32,
    pitch: u32,
}

impl Framebuffer {
    pub fn new(
        address: u64,
        size: u64,
        width: u32,
        height: u32,
        pitch: u32,
    ) -> Result<Self, FbError> {
        if address == 0 {
            return Err(FbError::NullAddress);
        }
        if width == 0 || height == 0 {
            return Err(FbError::ZeroDimension);
        }
        let row_bytes = (width as u64) * (BYTES_PER_PIXEL as u64);
        if (pitch as u64) < row_bytes {
            return Err(FbError::PitchTooSmall);
        }
        let needed = (pitch as u64) * (height as u64);
        if size < needed {
            return Err(FbError::SizeTooSmall);
        }
        Ok(Self {
            base: address,
            width,
            height,
            pitch,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    #[inline]
    fn pixel_ptr(&self, x: u32, y: u32) -> Option<*mut u8> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = (y as u64) * (self.pitch as u64) + (x as u64) * (BYTES_PER_PIXEL as u64);
        Some((self.base + offset) as *mut u8)
    }

    pub fn put_pixel(&self, x: u32, y: u32, rgb: u32) {
        if let Some(p) = self.pixel_ptr(x, y) {
            unsafe {
                *p = (rgb & 0xFF) as u8;
                *p.add(1) = ((rgb >> 8) & 0xFF) as u8;
                *p.add(2) = ((rgb >> 16) & 0xFF) as u8;
                *p.add(3) = 0xFF;
            }
        }
    }

    pub fn fill_rect(&self, x: i32, y: i32, w: u32, h: u32, rgb: u32) {
        let x0 = x.max(0) as u32;
        let y0 = y.max(0) as u32;
        let x1 = ((x + w as i32).max(0) as u32).min(self.width);
        let y1 = ((y + h as i32).max(0) as u32).min(self.height);
        for yy in y0..y1 {
            for xx in x0..x1 {
                self.put_pixel(xx, yy, rgb);
            }
        }
    }

    pub fn draw_border(&self, x: i32, y: i32, w: u32, h: u32, rgb: u32) {
        let x1 = x + (w as i32) - 1;
        let y1 = y + (h as i32) - 1;
        for xx in x..=x1 {
            self.put_pixel(xx as u32, y as u32, rgb);
            self.put_pixel(xx as u32, y1 as u32, rgb);
        }
        for yy in y..=y1 {
            self.put_pixel(x as u32, yy as u32, rgb);
            self.put_pixel(x1 as u32, yy as u32, rgb);
        }
    }

    pub fn draw_char(&self, x: u32, y: u32, ch: u8, fg: u32, bg: u32) {
        let g = font::glyph(ch);
        for row in 0..font::GLYPH_HEIGHT {
            let bits = g[row];
            for col in 0..font::GLYPH_WIDTH {
                let on = (bits >> (7 - col)) & 1 != 0;
                let color = if on { fg } else { bg };
                self.put_pixel(x + col as u32, y + row as u32, color);
            }
        }
    }

    pub fn draw_text(&self, x: u32, y: u32, text: &str, fg: u32, bg: u32) -> u32 {
        let mut cx = x;
        for &b in text.as_bytes() {
            if b == b'\n' {
                continue;
            }
            self.draw_char(cx, y, b, fg, bg);
            cx += font::GLYPH_WIDTH as u32;
        }
        cx
    }

    pub fn clear(&self, rgb: u32) {
        self.fill_rect(0, 0, self.width, self.height, rgb);
    }
}
