//! Desktop: minimal version to isolate compile error.
#![allow(clippy::all)]
use crate::gfx::fb::Framebuffer;

pub fn draw_desktop(fb: &Framebuffer) {
    fb.clear(0x1A2332);
    fb.fill_rect(0, 0, fb.width() as i32, 32, 0x0D1520);
    fb.draw_text(10, 8, "AWEOS CellKernel", 0xECF0F1, 0x0D1520);
}
