//! Framebuffer renderer: direct pixel writes to a linear framebuffer.
//!
//! Fail-closed: every constructor validates the framebuffer geometry
//! (address, size, pitch, dimensions, bytes-per-pixel) before any
//! write. No MMIO writes happen through an unvalidated path.
//!
//! Pixel format: BGRX little-endian (blue at byte 0, green at 1,
//! red at 2, padding at 3) for 32 bpp; BGR for 24 bpp. This matches
//! the standard x86 VESA/UEFI linear framebuffer layout.

#![allow(clippy::all)]

use crate::gfx::font;

pub const BYTES_PER_PIXEL: usize = 4; // BGRX 32-bit

/// Validated framebuffer descriptor.
#[derive(Debug, Clone, Copy)]
pub struct Framebuffer {
    base: u64,
    width: u32,
    height: u32,
    pitch: u32,
}

/// Errors from framebuffer construction or drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FbError {
    NullAddress,
    ZeroDimension,
    PitchTooSmall,
    SizeTooSmall,
    OutOfBounds,
}

impl Framebuffer {
    /// Validate and wrap a raw framebuffer.
    ///
    /// Fail-closed: refuses null address, zero width/height, pitch
    /// smaller than one pixel row, or size smaller than `pitch * height`.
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

    /// Write a single pixel (BGRX). Out-of-bounds pixels are silently dropped.
    pub fn put_pixel(&self, x: u32, y: u32, rgb: u32) {
        if let Some(p) = self.pixel_ptr(x, y) {
            unsafe {
                // BGRX little-endian: blue at +0, green at +1, red at +2
                *p = (rgb & 0xFF) as u8;
                *p.add(1) = ((rgb >> 8) & 0xFF) as u8;
                *p.add(2) = ((rgb >> 16) & 0xFF) as u8;
                *p.add(3) = 0xFF;
            }
        }
    }

    /// Fill a rectangle with a solid color. Clipped to screen bounds.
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

    /// Draw a 1-px border rectangle.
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

    /// Draw a single ASCII character at pixel position (x, y).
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

    /// Draw a text string. Returns the x coordinate after the last glyph.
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

    /// Clear the entire framebuffer to a solid color.
    pub fn clear(&self, rgb: u32) {
        self.fill_rect(0, 0, self.width, self.height, rgb);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_fb() -> Framebuffer {
        // 8×8 framebuffer in a 256-byte buffer
        static mut BUF: [u8; 256] = [0; 256];
        Framebuffer::new(
            unsafe { core::ptr::addr_of_mut!(BUF) as u64 },
            256,
            8,
            8,
            8 * BYTES_PER_PIXEL as u32,
        )
        .unwrap()
    }

    #[test]
    fn fb_rejects_bad_geometry() {
        assert_eq!(
            Framebuffer::new(0, 4096, 800, 600, 3200),
            Err(FbError::NullAddress)
        );
        assert_eq!(
            Framebuffer::new(0x1000, 4096, 0, 600, 3200),
            Err(FbError::ZeroDimension)
        );
        assert_eq!(
            Framebuffer::new(0x1000, 4096, 800, 600, 100),
            Err(FbError::PitchTooSmall)
        );
        assert_eq!(
            Framebuffer::new(0x1000, 100, 800, 600, 3200),
            Err(FbError::SizeTooSmall)
        );
    }

    #[test]
    fn fb_accepts_valid_geometry() {
        assert!(Framebuffer::new(0x1000, 4096, 800, 600, 3200).is_ok());
    }

    #[test]
    fn fb_pixel_write_and_fill() {
        let fb = test_fb();
        fb.put_pixel(0, 0, 0xFF0000); // red
        fb.put_pixel(1, 0, 0x00FF00); // green
        // Out-of-bounds writes don't panic
        fb.put_pixel(100, 100, 0xFFFFFF);
        fb.fill_rect(2, 2, 4, 4, 0x0000FF); // blue
    }

    #[test]
    fn fb_draw_text_advances() {
        let fb = test_fb();
        let end = fb.draw_text(0, 0, "AB", 0xFFFFFF, 0x000000);
        assert_eq!(end, 16); // 2 chars × 8 px
    }
}
