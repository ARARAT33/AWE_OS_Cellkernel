//! Graphical desktop UI: panels, windows, taskbar, welcome screen.

#![allow(clippy::all)]

use crate::gfx::fb::Framebuffer;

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

pub fn draw_desktop(fb: &Framebuffer) {
    let w = fb.width();
    let h = fb.height();
    fb.clear(COL_DESKTOP_BG);
    let mut y = 0u32;
    while y < h {
        let band = (y * 8 / h.max(1)) as u32;
        let shade = 0x1A2332u32.wrapping_sub(band.wrapping_mul(0x010204));
        fb.fill_rect(0, y as i32, w, 1, shade);
        y += 1;
    }
    draw_panel(fb, w);
    draw_welcome_window(fb, w, h);
    draw_taskbar(fb, w, h);
}

fn draw_panel(fb: &Framebuffer, screen_w: u32) {
    fb.fill_rect(0, 0, screen_w as i32, PANEL_HEIGHT, COL_PANEL_BG);
    fb.fill_rect(0, PANEL_HEIGHT as i32 - 1, screen_w, 1, COL_PANEL_ACCENT);
    fb.fill_rect(8, 6, 20, 20, COL_PANEL_ACCENT);
    fb.draw_text(11, 8, "A", COL_TEXT_PRIMARY, COL_PANEL_ACCENT);
    fb.draw_text(36, 8, "AWEOS CellKernel", COL_TEXT_PRIMARY, COL_PANEL_BG);
    let status_x = screen_w.saturating_sub(180);
    fb.fill_rect(status_x as i32, 12, 8, 8, COL_STATUS_GREEN);
    fb.draw_text(status_x + 14, 8, "System Online", COL_TEXT_SECONDARY, COL_PANEL_BG);
}

fn draw_welcome_window(fb: &Framebuffer, screen_w: u32, screen_h: u32) {
    let win_w = (screen_w * 5 / 8).min(640).max(400);
    let win_h = (screen_h / 2).min(340).max(280);
    let win_x = (screen_w - win_w) / 2;
    let win_y = (screen_h - PANEL_HEIGHT - TASKBAR_HEIGHT - win_h) / 2 + PANEL_HEIGHT;

    fb.fill_rect(win_x as i32 + 4, win_y as i32 + 4, win_w, win_h, 0x0A0F18);
    fb.fill_rect(win_x as i32, win_y as i32, win_w, win_h, COL_WINDOW_BG);
    fb.draw_border(win_x as i32, win_y as i32, win_w, win_h, COL_WINDOW_BORDER);

    let title_h = 28u32;
    fb.fill_rect(win_x as i32, win_y as i32, win_w, title_h, COL_WINDOW_TITLE);
    fb.draw_text(win_x + WINDOW_PADDING, win_y + 6, "Welcome to AWEOS", COL_TEXT_PRIMARY, COL_WINDOW_TITLE);

    let btn_x = win_x + win_w - 24;
    fb.fill_rect(btn_x as i32, win_y as i32 + 8, 12, 12, 0xE74C3C);
    fb.fill_rect((btn_x - 18) as i32, win_y as i32 + 8, 12, 12, 0xF39C12);

    let mut ty = win_y + title_h + WINDOW_PADDING;
    let tx = win_x + WINDOW_PADDING;
    let line_h = 20u32;

    fb.draw_text(tx, ty, "AWEOS CellKernel Operating System", COL_TEXT_ACCENT, COL_WINDOW_BG);
    ty += line_h;
    fb.draw_text(tx, ty, "A real bare-metal OS built in Rust.", COL_TEXT_PRIMARY, COL_WINDOW_BG);
    ty += line_h;
    fb.fill_rect(tx as i32, ty as i32 + 4, win_w - WINDOW_PADDING * 2, 1, COL_DIVIDER);
    ty += line_h + 4;

    let info: [&str; 7] = [
        "Architecture : x86_64 (long mode)",
        "Boot path    : Multiboot1/2 + UEFI",
        "Scheduler    : preemptive, ring 0/3",
        "Shell        : cell> (serial + GUI)",
        "Filesystem   : ramfs + /tmp overlay",
        "Compat       : Linux/Win/macOS/Android",
        "Security     : capability-based",
    ];
    let mut idx = 0usize;
    while idx < 7 {
        fb.draw_text(tx, ty, info[idx], COL_TEXT_SECONDARY, COL_WINDOW_BG);
        ty += line_h;
        idx += 1;
    }

    fb.fill_rect(tx as i32, ty as i32 + 4, win_w - WINDOW_PADDING * 2, 1, COL_DIVIDER);
    ty += line_h + 4;
    fb.draw_text(tx, ty, "Status: All systems operational.", COL_STATUS_GREEN, COL_WINDOW_BG);
}

fn draw_taskbar(fb: &Framebuffer, screen_w: u32, screen_h: u32) {
    let bar_y = (screen_h - TASKBAR_HEIGHT) as i32;
    fb.fill_rect(0, bar_y, screen_w as i32, TASKBAR_HEIGHT, COL_TASKBAR_BG);
    fb.fill_rect(0, bar_y, screen_w as i32, 1, COL_PANEL_ACCENT);
    fb.fill_rect(8, bar_y + 4, 60, 20, COL_PANEL_ACCENT);
    fb.draw_text(16, bar_y + 6, "Menu", COL_TEXT_PRIMARY, COL_PANEL_ACCENT);
    fb.draw_text(80, bar_y + 6, "Terminal", COL_TEXT_SECONDARY, COL_TASKBAR_BG);
    fb.draw_text(160, bar_y + 6, "Files", COL_TEXT_SECONDARY, COL_TASKBAR_BG);
    fb.draw_text(216, bar_y + 6, "Settings", COL_TEXT_SECONDARY, COL_TASKBAR_BG);
    let clock_x = screen_w.saturating_sub(120);
    fb.draw_text(clock_x, bar_y + 6, "AWEOS 1.0", COL_TEXT_SECONDARY, COL_TASKBAR_BG);
}
