//! Desktop: AWEOS graphical UI panels, welcome window, taskbar.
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
    draw_panel(fb, w);
    draw_welcome_window(fb, w, h);
    draw_taskbar(fb, w, h);
}

fn draw_panel(fb: &Framebuffer, sw: u32) {
    fb.fill_rect(0, 0, sw, PANEL_HEIGHT, COL_PANEL_BG);
    fb.fill_rect(0, (PANEL_HEIGHT - 1) as i32, sw, 1, COL_PANEL_ACCENT);
    fb.fill_rect(8, 6, 20, 20, COL_PANEL_ACCENT);
    fb.draw_text(11, 8, "A", COL_TEXT_PRIMARY, COL_PANEL_ACCENT);
    fb.draw_text(36, 8, "AWEOS CellKernel", COL_TEXT_PRIMARY, COL_PANEL_BG);
    let sx = sw.saturating_sub(180);
    fb.fill_rect(sx as i32, 12, 8, 8, COL_STATUS_GREEN);
    fb.draw_text(sx + 14, 8, "System Online", COL_TEXT_SECONDARY, COL_PANEL_BG);
}

fn draw_welcome_window(fb: &Framebuffer, sw: u32, sh: u32) {
    let ww = (sw * 5 / 8).min(640).max(400);
    let wh = (sh / 2).min(340).max(280);
    let wx = (sw.saturating_sub(ww)) / 2;
    let wy = (sh.saturating_sub(PANEL_HEIGHT + TASKBAR_HEIGHT + wh)) / 2 + PANEL_HEIGHT;
    fb.fill_rect((wx + 4) as i32, (wy + 4) as i32, ww, wh, 0x0A0F18);
    fb.fill_rect(wx as i32, wy as i32, ww, wh, COL_WINDOW_BG);
    fb.draw_border(wx as i32, wy as i32, ww, wh, COL_WINDOW_BORDER);
    let th = 28u32;
    fb.fill_rect(wx as i32, wy as i32, ww, th, COL_WINDOW_TITLE);
    fb.draw_text(wx + WINDOW_PADDING, wy + 6, "Welcome to AWEOS", COL_TEXT_PRIMARY, COL_WINDOW_TITLE);
    let bx = wx + ww - 24;
    fb.fill_rect(bx as i32, (wy + 8) as i32, 12, 12, 0xE74C3C);
    fb.fill_rect(bx.saturating_sub(18) as i32, (wy + 8) as i32, 12, 12, 0xF39C12);
    let mut ty = wy + th + WINDOW_PADDING;
    let tx = wx + WINDOW_PADDING;
    let lh = 20u32;
    fb.draw_text(tx, ty, "AWEOS CellKernel Operating System", COL_TEXT_ACCENT, COL_WINDOW_BG);
    ty += lh;
    fb.draw_text(tx, ty, "A real bare-metal OS built in Rust.", COL_TEXT_PRIMARY, COL_WINDOW_BG);
    ty += lh;
    fb.fill_rect(tx as i32, (ty + 4) as i32, ww - WINDOW_PADDING * 2, 1, COL_DIVIDER);
    ty += lh + 4;
    let info: [&str; 7] = [
        "Architecture : x86_64 (long mode)",
        "Boot path    : Multiboot1/2 + UEFI",
        "Scheduler    : preemptive, ring 0/3",
        "Shell        : cell> (serial + GUI)",
        "Filesystem   : ramfs + /tmp overlay",
        "Compat       : Linux/Win/macOS/Android",
        "Security     : capability-based",
    ];
    let mut i = 0usize;
    while i < 7 {
        fb.draw_text(tx, ty, info[i], COL_TEXT_SECONDARY, COL_WINDOW_BG);
        ty += lh;
        i += 1;
    }
    fb.fill_rect(tx as i32, (ty + 4) as i32, ww - WINDOW_PADDING * 2, 1, COL_DIVIDER);
    ty += lh + 4;
    fb.draw_text(tx, ty, "Status: All systems operational.", COL_STATUS_GREEN, COL_WINDOW_BG);
}

fn draw_taskbar(fb: &Framebuffer, sw: u32, sh: u32) {
    let by = sh.saturating_sub(TASKBAR_HEIGHT) as i32;
    fb.fill_rect(0, by, sw, TASKBAR_HEIGHT, COL_TASKBAR_BG);
    fb.fill_rect(0, by, sw, 1, COL_PANEL_ACCENT);
    fb.fill_rect(8, by + 4, 60, 20, COL_PANEL_ACCENT);
    fb.draw_text(16, (by + 6) as u32, "Menu", COL_TEXT_PRIMARY, COL_PANEL_ACCENT);
    fb.draw_text(80, (by + 6) as u32, "Terminal", COL_TEXT_SECONDARY, COL_TASKBAR_BG);
    fb.draw_text(160, (by + 6) as u32, "Files", COL_TEXT_SECONDARY, COL_TASKBAR_BG);
    fb.draw_text(216, (by + 6) as u32, "Settings", COL_TEXT_SECONDARY, COL_TASKBAR_BG);
    let cx = sw.saturating_sub(120);
    fb.draw_text(cx, (by + 6) as u32, "AWEOS 1.0", COL_TEXT_SECONDARY, COL_TASKBAR_BG);
}
