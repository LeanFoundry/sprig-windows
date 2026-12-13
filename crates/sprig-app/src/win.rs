//! Small Win32 helpers the shell needs.

use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, FillRect, GetDC, ReleaseDC, SetWindowRgn, HRGN, RGN_OR};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetCursorPos, GetForegroundWindow, WindowFromPoint, GA_ROOT, SW_SHOWNORMAL};

/// The Win32 handle of a winit window.
pub fn hwnd_of(window: &winit::window::Window) -> Option<HWND> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// The work area (left, top, right, bottom; the screen minus the taskbar) of the monitor that
/// holds most of window `hwnd`.
pub fn work_area(hwnd: isize) -> Option<(i32, i32, i32, i32)> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    let monitor = unsafe { MonitorFromWindow(HWND(hwnd as *mut _), MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(monitor, &mut info) }.ok().ok()?;
    let r = info.rcWork;
    Some((r.left, r.top, r.right, r.bottom))
}

/// The work area (left, top, right, bottom) of the monitor that holds most of the rect
/// (x, y, w, h in physical screen pixels), or the nearest one.
pub fn work_area_of_rect((x, y, w, h): (i32, i32, i32, i32)) -> Option<(i32, i32, i32, i32)> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    let rect = RECT { left: x, top: y, right: x + w, bottom: y + h };
    let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(monitor, &mut info) }.ok().ok()?;
    let r = info.rcWork;
    Some((r.left, r.top, r.right, r.bottom))
}

/// Moves and sizes `hwnd` (outer rect, physical screen pixels) without changing its z-order or
/// activating it.
pub fn set_rect(hwnd: HWND, (x, y, w, h): (i32, i32, i32, i32)) {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};
    let _ = unsafe { SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
}

/// Puts `hwnd` on top of its sibling windows without moving, sizing or activating it.
pub fn raise(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE};
    let _ = unsafe { SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
}

/// Paints `rect` (x, y, w, h in client pixels) of `hwnd` in one colour. Child windows are not
/// clipped out: a page that is being resized away from the rect may still cover it when this runs.
pub fn fill_rect(hwnd: HWND, (x, y, w, h): (i32, i32, u32, u32), (r, g, b): (u8, u8, u8)) {
    unsafe {
        let dc = GetDC(Some(hwnd));
        if dc.is_invalid() {
            return;
        }
        let rect = RECT { left: x, top: y, right: x + w as i32, bottom: y + h as i32 };
        let brush = CreateSolidBrush(COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16));
        FillRect(dc, &rect, brush);
        let _ = DeleteObject(brush.into());
        ReleaseDC(Some(hwnd), dc);
    }
}

/// Sets the 1px outline Windows 11 draws around `hwnd`. Earlier Windows versions ignore it.
pub fn set_border_color(hwnd: HWND, (r, g, b): (u8, u8, u8)) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR};
    let colour = COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16);
    let _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &colour as *const _ as *const _, std::mem::size_of::<COLORREF>() as u32) };
}

/// Clips a window to the union of `rects` (x, y, w, h in the window's own pixels).
/// `None` removes the clip.
/// Limits `hwnd` to the union of `rects`: x, y, width, height and corner radius in client pixels.
pub fn clip_window(hwnd: HWND, rects: Option<&[(i32, i32, i32, i32, i32)]>) {
    unsafe {
        let Some(rects) = rects else {
            SetWindowRgn(hwnd, None, true);
            return;
        };
        let union: HRGN = CreateRectRgn(0, 0, 0, 0);
        for &(x, y, w, h, r) in rects {
            // CreateRoundRectRgn leaves out the right and bottom edges, hence the + 1; it takes the
            // corner ellipse's diameter.
            let part = if r > 0 { CreateRoundRectRgn(x, y, x + w + 1, y + h + 1, r * 2, r * 2) } else { CreateRectRgn(x, y, x + w, y + h) };
            CombineRgn(Some(union), Some(union), Some(part), RGN_OR);
            let _ = DeleteObject(part.into());
        }
        // The system owns the region after this call.
        SetWindowRgn(hwnd, Some(union), true);
    }
}

pub fn ctrl_down() -> bool {
    unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 }
}

/// The mouse position in physical screen pixels.
pub fn cursor_pos() -> (i32, i32) {
    let mut p = windows::Win32::Foundation::POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// The top-level window at screen point `(x, y)`, the one the user sees there.
pub fn top_window_at((x, y): (i32, i32)) -> isize {
    unsafe {
        let child = WindowFromPoint(windows::Win32::Foundation::POINT { x, y });
        GetAncestor(child, GA_ROOT).0 as isize
    }
}

/// True when the foreground window is `hwnd` or one of its children.
pub fn is_foreground(hwnd: isize) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        GetAncestor(fg, GA_ROOT).0 as isize == hwnd || fg.0 as isize == hwnd
    }
}

pub fn open_path(path: &std::path::Path) {
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(path), None, None, SW_SHOWNORMAL);
    }
}

/// Opens Explorer with the file selected.
pub fn show_in_folder(path: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn();
}
