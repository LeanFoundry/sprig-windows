//! Split view: two tabs side by side with a draggable divider.
//!
//! The pair itself lives in `TabList::split`. Here are the geometry, the divider drag
//! (handled on the main window, which shows through the gap between the two pages),
//! and the commands that create and end a split.

use crate::app::App;
use serde_json::{json, Value};
use sprig_core::tabs::TabId;
use sprig_core::url;
use winit::window::CursorIcon;
use wry::WebViewExtWindows;

/// Width of the gap between the two pages, in CSS pixels.
const DIVIDER: f64 = 8.0;

pub fn rect(bounds: (i32, i32, u32, u32)) -> wry::Rect {
    wry::Rect {
        position: dpi::PhysicalPosition::new(bounds.0, bounds.1).into(),
        size: dpi::PhysicalSize::new(bounds.2, bounds.3).into(),
    }
}

impl App {
    /// Paints what the WebViews leave uncovered, which the main window would otherwise show white:
    /// the resize margin around the window, in the strip's frame colour, and the split divider. It
    /// also sets the thin outline Windows 11 draws around the window, which is bright unless the
    /// app picks a colour.
    pub fn paint_frame(&self) {
        let Some(hwnd) = self.main_hwnd() else { return };
        let dark = self.dark();
        crate::win::set_border_color(hwnd, if dark { (0x3a, 0x3a, 0x3d) } else { (0xc8, 0xc9, 0xcc) });
        let frame = if dark { (0x1b, 0x1b, 0x1c) } else { (0xe8, 0xea, 0xed) };
        if let Some(size) = self.window.as_ref().map(|w| w.inner_size()) {
            let (e, w, h) = (self.edge_px(), size.width, size.height);
            if e > 0 {
                let eu = e as u32;
                for rect in [(0, 0, w, eu), (0, h as i32 - e, w, eu), (0, 0, eu, h), (w as i32 - e, 0, eu, h)] {
                    crate::win::fill_rect(hwnd, rect, frame);
                }
            }
        }
        if self.spaces.is_empty() {
            return;
        }
        let Some(rect) = self.divider_rect() else { return };
        let colour = if dark { (0x3d, 0x3d, 0x40) } else { (0xda, 0xdc, 0xe0) };
        crate::win::fill_rect(hwnd, rect, colour);
    }
}

impl App {
    fn divider_px(&self) -> i32 {
        (DIVIDER * self.scale()).round().max(2.0) as i32
    }

    /// Left and right page rectangles (x, y, w, h in physical pixels) while the split is on screen.
    fn pane_rects(&self) -> Option<[(i32, i32, u32, u32); 2]> {
        let tabs = &self.space().tabs;
        let s = tabs.split?;
        let active = tabs.active?;
        if active != s.left && active != s.right {
            return None;
        }
        let (x, y, w, h) = self.page_bounds();
        let gap = self.divider_px();
        let avail = (w as i32 - gap).max(2);
        let left_w = ((avail as f64) * s.ratio).round().clamp(1.0, (avail - 1) as f64) as i32;
        Some([(x, y, left_w as u32, h), (x + left_w + gap, y, (avail - left_w) as u32, h)])
    }

    /// Where `id` of space `si` is placed: its half while split, the whole page area otherwise.
    pub fn pane_bounds(&self, si: usize, id: TabId) -> (i32, i32, u32, u32) {
        if si == self.active_space {
            if let (Some(panes), Some(s)) = (self.pane_rects(), self.space().tabs.split) {
                if id == s.left {
                    return panes[0];
                }
                if id == s.right {
                    return panes[1];
                }
            }
        }
        self.page_bounds()
    }

    /// The gap between the pages: the grab area of the divider.
    fn divider_rect(&self) -> Option<(i32, i32, u32, u32)> {
        let [l, _] = self.pane_rects()?;
        Some((l.0 + l.2 as i32, l.1, self.divider_px() as u32, l.3))
    }

    fn over_divider(&self) -> bool {
        let Some((x, y, w, h)) = self.divider_rect() else { return false };
        let (cx, cy) = (self.cursor.x, self.cursor.y);
        cx >= x as f64 && cx < (x + w as i32) as f64 && cy >= y as f64 && cy < (y + h as i32) as f64
    }

    /// Moves the divider so its middle sits at window x `x` (physical pixels).
    pub fn split_to_x(&mut self, x: f64) {
        let (px, _, w, _) = self.page_bounds();
        let gap = self.divider_px() as f64;
        let avail = (w as f64 - gap).max(2.0);
        let ratio = (x - px as f64 - gap / 2.0) / avail;
        self.space_mut().tabs.set_split_ratio(ratio);
        self.apply_layout();
        self.dirty_state = true;
        self.dirty_session = true;
    }

    /// Cursor movement over the window. True when the divider owns the pointer.
    pub fn split_cursor_moved(&mut self) -> bool {
        if self.split_drag {
            self.split_to_x(self.cursor.x);
        } else if !self.over_divider() {
            return false;
        }
        self.resize_dir = None;
        if let Some(window) = &self.window {
            window.set_cursor(CursorIcon::EwResize);
        }
        true
    }

    /// Left button pressed. True when it grabbed the divider.
    pub fn split_press(&mut self) -> bool {
        if self.over_divider() {
            self.split_drag = true;
            // The pages are child windows. Without capture the drag stops once the pointer crosses
            // into one, and a release over a page would never end it.
            if let Some(hwnd) = self.main_hwnd() {
                unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd) };
            }
            return true;
        }
        false
    }

    pub fn split_release(&mut self) {
        if self.split_drag {
            self.split_drag = false;
            let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture() };
            self.dirty_session = true;
            self.dirty_state = true;
        }
    }

    fn main_hwnd(&self) -> Option<windows::Win32::Foundation::HWND> {
        crate::win::hwnd_of(self.window.as_ref()?)
    }

    // ---- commands ----

    /// Splits the active tab with a new tab on its right and focuses the new one.
    pub fn split_new(&mut self) {
        let Some(current) = self.active_tab() else { return };
        let id = self.new_tab(url::NEW_TAB, false);
        if self.space_mut().tabs.set_split(current, id, 0.5) {
            self.activate_tab(id);
        }
    }

    /// Splits `id` with the tab after it in the strip, or the one before when it is last.
    pub fn split_with_next(&mut self, id: TabId) {
        let tabs = &self.space().tabs;
        let Some(at) = tabs.position(id) else { return };
        let pair = match (tabs.tabs.get(at + 1), at.checked_sub(1).and_then(|i| tabs.tabs.get(i))) {
            (Some(next), _) => (id, next.id),
            (None, Some(prev)) => (prev.id, id),
            _ => return,
        };
        if self.space_mut().tabs.set_split(pair.0, pair.1, 0.5) {
            self.activate_tab(id);
        }
    }

    /// Ends the split view; the focused tab fills the page area.
    pub fn unsplit(&mut self) {
        if !self.space_mut().tabs.clear_split() {
            return;
        }
        if let Some(active) = self.active_tab() {
            self.show_tab(active);
        }
        self.dirty_state = true;
        self.dirty_session = true;
    }

    /// Moves keyboard focus to the left or right page of the split view.
    pub fn focus_split(&mut self, left: bool) {
        let Some(s) = self.space().tabs.split else { return };
        self.activate_tab(if left { s.left } else { s.right });
    }

    /// A page gained keyboard focus on its own (the user clicked into it).
    pub fn on_pane_focused(&mut self, si: usize, tab: TabId) {
        if si != self.active_space || self.pane_stamp.elapsed() < std::time::Duration::from_millis(500) {
            return;
        }
        let tabs = &self.spaces[si].tabs;
        if !tabs.active.is_some_and(|a| a != tab && tabs.partner(a) == Some(tab)) {
            return;
        }
        let now = sprig_core::now_secs();
        self.spaces[si].tabs.activate(tab, now);
        self.update_window_title();
        self.refresh_prompt();
        self.dirty_state = true;
        self.dirty_session = true;
    }

    // ---- state for the chrome strip and the bench ----

    /// "left" or "right" for a tab of the split pair.
    pub fn split_side(&self, id: TabId) -> Option<&'static str> {
        let s = self.space().tabs.split?;
        if s.left == id {
            Some("left")
        } else if s.right == id {
            Some("right")
        } else {
            None
        }
    }

    /// The split as the chrome strip draws it: pane extents in CSS pixels from the strip's left edge.
    pub fn split_state(&self) -> Value {
        let Some(s) = self.space().tabs.split else { return Value::Null };
        let panes = self.pane_rects();
        let (edge, _, _, _) = self.page_bounds();
        let scale = self.scale();
        let css = |p: Option<&(i32, i32, u32, u32)>| p.map(|p| json!([(p.0 - edge) as f64 / scale, p.2 as f64 / scale]));
        let focus = self.active_tab().and_then(|a| self.split_side(a));
        json!({
            "left": s.left.0,
            "right": s.right.0,
            "ratio": s.ratio,
            "shown": panes.is_some(),
            "focus": focus,
            "left_px": css(panes.as_ref().map(|p| &p[0])),
            "right_px": css(panes.as_ref().map(|p| &p[1])),
        })
    }

    /// Real geometry of every page WebView, read back from the native windows.
    pub fn bench_split(&self) -> Value {
        let mut views = serde_json::Map::new();
        for (id, view) in &self.space().views {
            let bounds = view.bounds().ok().map(|b| {
                let p = b.position.to_physical::<i32>(1.0);
                let s = b.size.to_physical::<i32>(1.0);
                [p.x, p.y, s.width, s.height]
            });
            let mut visible = windows::core::BOOL(0);
            let visible = unsafe { view.controller().IsVisible(&mut visible) }.is_ok() && visible.as_bool();
            views.insert(id.0.to_string(), json!({ "bounds": bounds, "visible": visible }));
        }
        let (x, y, w, h) = self.page_bounds();
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let hwnd = self.window.as_ref().and_then(|w| match w.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => Some(h.hwnd.get()),
            _ => None,
        });
        json!({
            "pair": self.space().tabs.split.map(|s| json!({ "left": s.left.0, "right": s.right.0, "ratio": s.ratio })),
            "active": self.active_tab().map(|t| t.0),
            "content": [x, y, w, h],
            "divider": self.divider_rect().map(|d| [d.0, d.1, d.2 as i32, d.3 as i32]),
            "hwnd": hwnd,
            "views": views,
        })
    }
}
