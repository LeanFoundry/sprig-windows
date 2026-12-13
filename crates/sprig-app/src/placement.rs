//! Keeps windows at a usable size.
//!
//! A window that is minimized while the DPI changes (switching between the console and Remote
//! Desktop) can come back shown at its 160x28 minimized size: winit 0.30.13 (and 0.31.0-beta.4)
//! resizes it while it is minimized and then clears its minimized style without restoring it, so
//! Windows also keeps 160x28 as its restore size. Every window remembers its last usable
//! placement and goes back to it when it is found smaller than its minimum.

use crate::app::App;
use std::time::{Duration, Instant};
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::window::Window;

/// Smallest inner size of a browser window, in CSS pixels: wide enough for the address field at
/// its one-tab minimum, its buttons, the window buttons and a sliver of tabs (about 640 CSS px of
/// strip, plus the resize edges).
pub const MIN_INNER: (f64, f64) = (660.0, 320.0);
pub const DEFAULT_INNER: (f64, f64) = (1280.0, 820.0);
/// The same for an installed web app's window.
pub const APP_MIN_INNER: (f64, f64) = (320.0, 240.0);
pub const APP_DEFAULT_INNER: (f64, f64) = (1100.0, 780.0);

/// A repair that did not take (Windows refused the size) is not retried before this.
const RETRY: Duration = Duration::from_secs(5);

/// The last usable placement of a window, in physical pixels.
#[derive(Clone, Copy, Default)]
pub struct Placement {
    /// Outer position and size, and the scale factor they were taken at.
    good: Option<(PhysicalPosition<i32>, PhysicalSize<u32>, f64)>,
    repaired_at: Option<Instant>,
}

impl Placement {
    /// False for a short while after a repair, so one Windows refused is not retried at once.
    pub fn due(&self) -> bool {
        self.repaired_at.is_none_or(|t| t.elapsed() >= RETRY)
    }
}

fn min_inner(app: bool) -> LogicalSize<f64> {
    let (w, h) = if app { APP_MIN_INNER } else { MIN_INNER };
    LogicalSize::new(w, h)
}

/// True when `window` is shown as a normal window (not minimized, maximized or fullscreen) but is
/// smaller than its minimum, the state a DPI change can leave a minimized window in.
pub fn undersized(window: &Window, fullscreen: bool, app: bool) -> bool {
    if fullscreen || window.is_visible() == Some(false) || window.is_minimized() == Some(true) || window.is_maximized() {
        return false;
    }
    let min = min_inner(app).to_physical::<u32>(window.scale_factor());
    let size = window.inner_size();
    size.width < min.width || size.height < min.height
}

impl App {
    /// Remembers where the current window is, when that is a usable placement.
    pub fn note_placement(&mut self) {
        let Some(window) = &self.window else { return };
        let app = self.app.is_some();
        if self.fullscreen || window.is_visible() == Some(false) || window.is_minimized() == Some(true) || window.is_maximized() || undersized(window, false, app) {
            return;
        }
        let Ok(pos) = window.outer_position() else { return };
        self.placement.good = Some((pos, window.outer_size(), window.scale_factor()));
    }

    /// Gives the current window back its last usable placement (or the default size, centred) when
    /// it is undersized. True when it did.
    pub fn repair_placement(&mut self) -> bool {
        let Some(window) = &self.window else { return false };
        let app = self.app.is_some();
        if !undersized(window, self.fullscreen, app) || !self.placement.due() {
            return false;
        }
        let Some(hwnd) = crate::win::hwnd_of(window) else { return false };
        let scale = window.scale_factor();
        let min = min_inner(app).to_physical::<u32>(scale);
        let (pos, size) = match self.placement.good {
            Some((pos, size, at)) => (Some(pos), size.to_logical::<f64>(at).to_physical::<u32>(scale)),
            None => {
                let (w, h) = if app { APP_DEFAULT_INNER } else { DEFAULT_INNER };
                (None, LogicalSize::new(w, h).to_physical::<u32>(scale))
            }
        };
        let (mut w, mut h) = (size.width.max(min.width) as i32, size.height.max(min.height) as i32);
        let here = window.outer_position().unwrap_or_default();
        let probe = pos.unwrap_or(here);
        let (mut x, mut y) = (probe.x, probe.y);
        // On the monitor the remembered (or current) rect is mostly on, inside its work area.
        if let Some((l, t, r, b)) = crate::win::work_area_of_rect((probe.x, probe.y, w, h)) {
            (w, h) = (w.min(r - l), h.min(b - t));
            if pos.is_none() {
                (x, y) = (l + (r - l - w) / 2, t + (b - t - h) / 2);
            }
            (x, y) = (x.clamp(l, r - w), y.clamp(t, b - h));
        }
        let was = window.outer_size();
        crate::log(&format!(
            "window {} was {}x{} at ({}, {}), not minimized: back to {w}x{h} at ({x}, {y})",
            self.win_id, was.width, was.height, here.x, here.y
        ));
        self.placement.repaired_at = Some(Instant::now());
        crate::win::set_rect(hwnd, (x, y, w, h));
        true
    }

    /// Repairs every window that is undersized: the current one, then the others.
    pub fn repair_all_placements(&mut self) {
        self.repair_placement();
        for k in 0..self.parked.len() {
            let w = &self.parked[k];
            if w.placement.due() && w.window.as_ref().is_some_and(|win| undersized(win, w.fullscreen, w.app.is_some())) {
                self.with_window(k, |a| a.repair_placement());
            }
        }
    }
}
