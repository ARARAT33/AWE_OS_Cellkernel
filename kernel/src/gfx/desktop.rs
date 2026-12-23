//! Graphical desktop UI: panels, windows, taskbar, welcome screen.
//!
//! Draws a complete AWEOS desktop directly to the framebuffer:
//! blue gradient background, top panel with branding, centered
//! welcome window with system info, bottom taskbar with status.

#![allow(clippy::all)]

use crate::gfx::fb::Framebuffer;

// Color palette (0xRRGGBB)
const COL_DESKTOP_BG: u32 = 0x1A2332;
const COL_PANEL_BG: u32 = 0x0D1520;
const COL_PANEL_ACCENT: u32 = 0x2980B9;
const COL_TASKBAR_BG: u32 = 0x0D1520;
const COL_WINDOW_BG: u32 = 0x1E2A3A;
const COL_WINDOW_TITLE: u32 = 0x2980B9;
const COL_WINDOW_BORDER: u32 = 0x3A5068;
const COL_TEXT_PRIMARY: u32 = 0xECF0F1;
const COL_TEXT_SECONDARY: u32 = 0x8A9BB0;
const COL_TEXT_ACCENT: u32 = 0x3498DB;
const COL_STATUS_GREEN: u32 = 0x2ECC71;
const COL_DIVIDER: u32 = 0x2C3E50;

const PANEL_HEIGHT: u32 = 32;
const TASKBAR_HEIGHT: u32 = 28;
const WINDOW_PADDING: u32 = 16;

/// Draw the complete AWEOS desktop.
pub fn draw_desktop(fb: &Framebuffer) {
    let w = fb.width();
    let h = fb.height();

    // Background gradient (vertical bands)
    fb.clear(COL_DESKTOP_BG);
    for y in 0..h {
        let band = (y * 8 / h.max(1)) as u32;
        let shade = 0x1A2332 - band * 0x010204;
        fb.fill_rect(0, y as i32, w, 1, shade);
    }

    // Top panel
    draw_panel(fb, w);

    // Welcome window (centered)
    draw_welcome_window(fb, w, h);

    // Bottom taskbar
    draw_taskbar(fb, w, h);
}

fn draw_panel(fb: &Framebuffer, screen_w: u32) {
    fb.fill_rect(0, 0, screen_w as i32, PANEL_HEIGHT, COL_PANEL_BG);
    // Accent line at bottom of panel
    fb.fill_rect(0, PANEL_HEIGHT as i32 - 1, screen_w, 1, COL_PANEL_ACCENT);

    // Brand logo block
    fb.fill_rect(8, 6, 20, 20, COL_PANEL_ACCENT);
    fb.draw_text(11, 8, "A", COL_TEXT_PRIMARY, COL_PANEL_ACCENT);

    // Title
    fb.draw_text(36, 8, "AWEOS CellKernel", COL_TEXT_PRIMARY, COL_PANEL_BG);
    let ver_x = fb.draw_text(36 + 16 * 8, 8, "v", COL_TEXT_SECONDARY, COL_PANEL_BG);
    fb.draw_text(ver_x, 8, "1.0", COL_TEXT_SECONDARY, COL_PANEL_BG);

    // Right side: status indicator
    let status_x = screen_w.saturating_sub(180);
    fb.fill_rect(status_x as i32, 12, 8, 8, COL_STATUS_GREEN);
    fb.draw_text(status_x + 14, 8, "System Online", COL_TEXT_SECONDARY, COL_PANEL_BG);
}

fn draw_welcome_window(fb: &Framebuffer, screen_w: u32, screen_h: u32) {
    let win_w = (screen_w * 5 / 8).min(640).max(400);
    let win_h = (screen_h / 2).min(340).max(280);
    let win_x = (screen_w - win_w) / 2;
    let win_y = (screen_h - PANEL_HEIGHT - TASKBAR_HEIGHT - win_h) / 2 + PANEL_HEIGHT;

    // Window shadow
    fb.fill_rect(
        win_x as i32 + 4,
        win_y as i32 + 4,
        win_w,
        win_h,
        0x0A0F18,
    );

    // Window body
    fb.fill_rect(win_x as i32, win_y as i32, win_w, win_h, COL_WINDOW_BG);
    fb.draw_border(
        win_x as i32,
        win_y as i32,
        win_w,
        win_h,
        COL_WINDOW_BORDER,
    );

    // Title bar
    let title_h = 28u32;
    fb.fill_rect(win_x as i32, win_y as i32, win_w, title_h, COL_WINDOW_TITLE);
    fb.draw_text(
        win_x + WINDOW_PADDING,
        win_y + 6,
        "Welcome to AWEOS",
        COL_TEXT_PRIMARY,
        COL_WINDOW_TITLE,
    );

    // Window buttons (close, minimize)
    let btn_x = win_x + win_w - 24;
    fb.fill_rect(btn_x as i32, win_y as i32 + 8, 12, 12, 0xE74C3C);
    fb.fill_rect((btn_x - 18) as i32, win_y as i32 + 8, 12, 12, 0xF39C12);

    // Content area
    let mut ty = win_y + title_h + WINDOW_PADDING;
    let tx = win_x + WINDOW_PADDING;
    let line_h = 20u32;

    fb.draw_text(tx, ty, "AWEOS CellKernel Operating System", COL_TEXT_ACCENT, COL_WINDOW_BG);
    ty += line_h;

    fb.draw_text(tx, ty, "A real bare-metal OS built in Rust.", COL_TEXT_PRIMARY, COL_WINDOW_BG);
    ty += line_h;

    // Divider
    fb.fill_rect(tx as i32, ty as i32 + 4, win_w - WINDOW_PADDING * 2, 1, COL_DIVIDER);
    ty += line_h + 4;

    // System info lines
    let info = [
        "Architecture : x86_64 (long mode)",
        "Boot path    : Multiboot1/2 + UEFI",
        "Scheduler    : preemptive, ring 0/3",
        "Shell        : cell> (serial + GUI)",
        "Filesystem   : ramfs + /tmp overlay",
        "Compat       : Linux/Win/macOS/Android",
        "Security     : capability-based",
    ];
    for line in &info {
        let colon_x = fb.draw_text(tx, ty, line, COL_TEXT_SECONDARY, COL_WINDOW_BG);
        let _ = colon_x;
        ty += line_h;
    }

    // Divider
    fb.fill_rect(tx as i32, ty as i32 + 4, win_w - WINDOW_PADDING * 2, 1, COL_DIVIDER);
    ty += line_h + 4;

    fb.draw_text(tx, ty, "Status: All systems operational.", COL_STATUS_GREEN, COL_WINDOW_BG);
}

fn draw_taskbar(fb: &Framebuffer, screen_w: u32, screen_h: u32) {
    let bar_y = (screen_h - TASKBAR_HEIGHT) as i32;
    fb.fill_rect(0, bar_y, screen_w as i32, TASKBAR_HEIGHT, COL_TASKBAR_BG);
    fb.fill_rect(0, bar_y, screen_w as i32, 1, COL_PANEL_ACCENT);

    // Start button
    fb.fill_rect(8, bar_y + 4, 60, 20, COL_PANEL_ACCENT);
    fb.draw_text(16, bar_y + 6, "Menu", COL_TEXT_PRIMARY, COL_PANEL_ACCENT);

    // Task items
    fb.draw_text(80, bar_y + 6, "Terminal", COL_TEXT_SECONDARY, COL_TASKBAR_BG);
    fb.draw_text(160, bar_y + 6, "Files", COL_TEXT_SECONDARY, COL_TASKBAR_BG);
    fb.draw_text(216, bar_y + 6, "Settings", COL_TEXT_SECONDARY, COL_TASKBAR_BG);

    // Right side: clock area
    let clock_x = screen_w.saturating_sub(120);
    fb.draw_text(clock_x, bar_y + 6, "AWEOS 1.0", COL_TEXT_SECONDARY, COL_TASKBAR_BG);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::fb::{Framebuffer, BYTES_PER_PIXEL};

    #[test]
    fn desktop_draws_to_framebuffer() {
        // Small framebuffer in a static buffer (32×32 @ 4 bpp = 4096 bytes)
        const W: u32 = 32;
        const H: u32 = 32;
        static mut BUF: [u8; 4096] = [0; 4096];
        let size = (W * H * BYTES_PER_PIXEL as u32) as u64;
        let fb = Framebuffer::new(
            unsafe { core::ptr::addr_of_mut!(BUF) as u64 },
            size,
            W,
            H,
            W * BYTES_PER_PIXEL as u32,
        )
        .unwrap();
        draw_desktop(&fb);
        // After drawing, some pixels should be non-zero
        assert!(unsafe { BUF.iter().any(|&b| b != 0) });
    }
}
