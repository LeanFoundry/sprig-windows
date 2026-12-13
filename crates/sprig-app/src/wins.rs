//! More than one window. Each window has its own tabs in every space, as in Chrome; the spaces,
//! their profiles and everything else are shared.
//!
//! The rest of the app works on "the current window": the window fields of `App` and the `tabs`,
//! `views` and `zoom` of each `Space`. The other windows wait in `App::parked`. An event for a
//! parked window swaps it in, runs the usual handler and swaps it back, so the handlers never
//! need to know which window they serve.

use crate::app::{App, SidePanel, Switcher, STRIP};
use crate::chrome::shown;
use serde_json::{json, Value};
use sprig_core::session::TabRecord;
use sprig_core::tabs::{Tab, TabId, TabList};
use sprig_core::url;
use std::collections::HashMap;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::window::{ResizeDirection, Window, WindowId};
use wry::{WebView, WebViewExtWindows};

/// One space as a parked window sees it.
#[derive(Default)]
pub struct WinSpace {
    pub tabs: TabList,
    pub views: HashMap<TabId, WebView>,
    pub zoom: HashMap<TabId, f64>,
}

/// A window that is not the current one. Fields drop in order, so its pages go before the
/// window that holds them.
pub struct WinState {
    pub spaces: HashMap<u64, WinSpace>,
    pub side_panel: Option<SidePanel>,
    pub chrome: Option<WebView>,
    pub id: u64,
    pub active_space: usize,
    pub overlay: Option<Vec<(f64, f64, f64, f64, f64)>>,
    pub switcher: Option<Switcher>,
    pub strip_css: f64,
    pub fullscreen: bool,
    pub cursor: PhysicalPosition<f64>,
    pub resize_dir: Option<ResizeDirection>,
    pub shown_maximized: bool,
    pub placement: crate::placement::Placement,
    pub split_drag: bool,
    pub window: Option<Window>,
    pub app: Option<String>,
}

impl Default for WinState {
    fn default() -> Self {
        WinState {
            spaces: HashMap::new(),
            side_panel: None,
            chrome: None,
            id: 0,
            active_space: 0,
            overlay: None,
            switcher: None,
            strip_css: STRIP,
            fullscreen: false,
            cursor: PhysicalPosition::new(0.0, 0.0),
            resize_dir: None,
            shown_maximized: false,
            placement: Default::default(),
            split_drag: false,
            window: None,
            app: None,
        }
    }
}

/// Window changes that create or destroy windows. They wait for the event loop's idle step,
/// where windows can be created and no other window is swapped in.
pub enum WinOp {
    /// A new window with a new tab.
    New,
    /// Tab `tab` of window `from` moves to a new window. `at` is the screen point (physical px)
    /// the tab was dropped on; without it the new window opens beside the old one.
    Detach { from: u64, tab: TabId, at: Option<(i32, i32)> },
    /// Tab `tab` of window `from` moves to window `to`; `x` is the drop point in the target's
    /// strip in CSS px, which picks its place among the tabs.
    Attach { from: u64, tab: TabId, to: u64, x: Option<f64> },
    Close(u64),
    /// Opens web app `id` in its window, or brings that window forward. Without `focus` the
    /// window that was current stays in front.
    App { id: String, focus: bool },
    /// Runs the closure in the browser window the user was in last, opening one when there is
    /// none, and brings that window to the front.
    Browser(Box<dyn FnOnce(&mut App)>),
}

/// A tab on its way between windows, with its page.
pub struct MovedTab {
    space: u64,
    tab: Tab,
    view: Option<WebView>,
    zoom: Option<f64>,
}

enum Owner {
    Current,
    Parked(usize),
}

/// Where the new window's top-left corner goes, from the drop point: the cursor lands on the
/// moved tab, which is the first one in the new window.
const DETACH_GRAB: (f64, f64) = (60.0, 18.0);

impl App {
    fn exchange(&mut self, w: &mut WinState) {
        use std::mem::swap;
        swap(&mut self.win_id, &mut w.id);
        swap(&mut self.window, &mut w.window);
        swap(&mut self.chrome, &mut w.chrome);
        swap(&mut self.active_space, &mut w.active_space);
        swap(&mut self.overlay, &mut w.overlay);
        swap(&mut self.switcher, &mut w.switcher);
        swap(&mut self.side_panel, &mut w.side_panel);
        swap(&mut self.strip_css, &mut w.strip_css);
        swap(&mut self.fullscreen, &mut w.fullscreen);
        swap(&mut self.cursor, &mut w.cursor);
        swap(&mut self.resize_dir, &mut w.resize_dir);
        swap(&mut self.shown_maximized, &mut w.shown_maximized);
        swap(&mut self.placement, &mut w.placement);
        swap(&mut self.split_drag, &mut w.split_drag);
        swap(&mut self.app, &mut w.app);
        // Entries of removed spaces are left in `theirs` and dropped with their pages.
        let mut theirs = std::mem::take(&mut w.spaces);
        for s in &mut self.spaces {
            let mut ws = theirs.remove(&s.id).unwrap_or_default();
            swap(&mut s.tabs, &mut ws.tabs);
            swap(&mut s.views, &mut ws.views);
            swap(&mut s.zoom, &mut ws.zoom);
            w.spaces.insert(s.id, ws);
        }
    }

    fn swap_with(&mut self, k: usize) {
        let mut w = std::mem::take(&mut self.parked[k]);
        self.exchange(&mut w);
        self.parked[k] = w;
    }

    /// Sends the current window's strip its state if it changed, before another window is
    /// swapped in.
    pub fn flush_window(&mut self) {
        if self.dirty_state {
            self.dirty_state = false;
            self.sync_side_panel();
            self.push_state();
        }
    }

    /// Runs `f` with parked window `k` as the current window.
    pub fn with_window<R>(&mut self, k: usize, f: impl FnOnce(&mut App) -> R) -> R {
        self.flush_window();
        self.swap_with(k);
        let r = f(self);
        self.flush_window();
        self.swap_with(k);
        r
    }

    /// Runs `f` once in every window, the current one first.
    pub fn for_each_window(&mut self, mut f: impl FnMut(&mut App)) {
        f(self);
        for k in 0..self.parked.len() {
            self.with_window(k, &mut f);
        }
    }

    /// Makes parked window `k` the current one, as when the user brings it to the front.
    pub fn switch_window(&mut self, k: usize) {
        self.flush_window();
        // A toolbar popup hangs from the window it was opened in.
        self.close_popup();
        self.swap_with(k);
        // Shared state (downloads, spaces, extensions) may have changed while it was parked.
        self.dirty_state = true;
    }

    fn parked_index(&self, id: u64) -> Option<usize> {
        self.parked.iter().position(|w| w.id == id)
    }

    pub fn parked_index_of(&self, id: WindowId) -> Option<usize> {
        self.parked.iter().position(|w| w.window.as_ref().is_some_and(|x| x.id() == id))
    }

    fn owner_of(&self, tab: TabId) -> Option<Owner> {
        if self.spaces.iter().any(|s| s.tabs.get(tab).is_some()) {
            return Some(Owner::Current);
        }
        self.parked.iter().position(|w| w.spaces.values().any(|s| s.tabs.get(tab).is_some())).map(Owner::Parked)
    }

    /// The id of the window that holds `tab`.
    pub fn window_of(&self, tab: TabId) -> Option<u64> {
        match self.owner_of(tab)? {
            Owner::Current => Some(self.win_id),
            Owner::Parked(k) => Some(self.parked[k].id),
        }
    }

    /// The parked window that holds `tab`, or `None` when it is in the current window.
    pub fn parked_window_of(&self, tab: TabId) -> Option<usize> {
        match self.owner_of(tab)? {
            Owner::Parked(k) => Some(k),
            Owner::Current => None,
        }
    }

    /// Runs `f` in the window that holds `tab`; the current window when none does.
    pub fn in_window_of<R>(&mut self, tab: TabId, f: impl FnOnce(&mut App) -> R) -> R {
        match self.owner_of(tab) {
            Some(Owner::Parked(k)) => self.with_window(k, f),
            _ => f(self),
        }
    }

    /// Runs `f` in window `id`, or returns None when there is no such window.
    pub fn in_window<R>(&mut self, id: u64, f: impl FnOnce(&mut App) -> R) -> Option<R> {
        if id == self.win_id {
            return Some(f(self));
        }
        let k = self.parked_index(id)?;
        Some(self.with_window(k, f))
    }

    /// Every window's tabs and pages in every space: (space id, tabs, pages).
    pub fn window_spaces(&self) -> Vec<(u64, &TabList, &HashMap<TabId, WebView>)> {
        let mut out: Vec<_> = self.spaces.iter().map(|s| (s.id, &s.tabs, &s.views)).collect();
        for w in &self.parked {
            out.extend(w.spaces.iter().map(|(id, s)| (*id, &s.tabs, &s.views)));
        }
        out
    }

    /// A page of space `si` in any window. Calls that act on the space's WebView2 profile
    /// (extensions, clearing data) go through it; any page of the profile will do.
    pub fn profile_view(&self, si: usize) -> Option<&WebView> {
        let id = self.spaces[si].id;
        self.spaces[si].views.values().next().or_else(|| self.parked.iter().find_map(|w| w.spaces.get(&id)?.views.values().next()))
    }

    fn window_tab_count(&self) -> usize {
        self.spaces.iter().map(|s| s.tabs.tabs.len()).sum()
    }

    // ---- moving tabs ----

    /// Takes tab `id` and its page out of the current window, which shows another tab instead.
    /// A window left without tabs closes.
    fn take_tab(&mut self, id: TabId) -> Option<MovedTab> {
        let si = self.spaces.iter().position(|s| s.tabs.get(id).is_some())?;
        let was_split = self.spaces[si].tabs.partner(id).is_some();
        let (tab, next) = self.spaces[si].tabs.take(id)?;
        let view = self.spaces[si].views.remove(&id);
        if let Some(v) = &view {
            let _ = v.set_visible(false);
        }
        let zoom = self.spaces[si].zoom.remove(&id);
        let space = self.spaces[si].id;
        if self.window_tab_count() == 0 {
            self.win_ops.push(WinOp::Close(self.win_id));
        } else if si == self.active_space {
            let now = sprig_core::now_secs();
            if let Some(n) = next {
                self.spaces[si].tabs.activate(n, now);
                self.show_tab(n);
            } else if let Some(a) = self.spaces[si].tabs.active.filter(|_| was_split) {
                self.show_tab(a);
            } else if self.spaces[si].tabs.tabs.is_empty() {
                self.new_tab(url::NEW_TAB, true);
            }
        }
        self.refresh_prompt();
        self.dirty_state = true;
        self.dirty_session = true;
        Some(MovedTab { space, tab, view, zoom })
    }

    /// Puts a moved tab into the current window as its active tab, switching to its space.
    fn put_tab(&mut self, moved: MovedTab) {
        let Some(si) = self.space_index(moved.space) else { return };
        let id = moved.tab.id;
        self.active_space = si;
        self.spaces[si].tabs.insert(moved.tab);
        if let Some(z) = moved.zoom {
            self.spaces[si].zoom.insert(id, z);
        }
        if let Some(view) = moved.view {
            match self.window.as_ref().and_then(crate::win::hwnd_of) {
                Some(hwnd) if view.reparent(hwnd.0 as isize).is_ok() => {
                    self.spaces[si].views.insert(id, view);
                }
                // The page cannot follow; the tab loads it again in its new window.
                _ => crate::log("cannot move a page to another window"),
            }
        }
        self.spaces[si].tabs.activate(id, sprig_core::now_secs());
        self.show_tab(id);
        // The moved page went on top of the strip in z-order; put the strip back above it.
        self.apply_layout();
        self.refresh_prompt();
        self.dirty_state = true;
        self.dirty_session = true;
    }

    /// The strip says a tab was dragged out of its row and let go. Where the mouse is now
    /// decides: on another window's strip the tab joins that window, anywhere else it gets a
    /// window of its own.
    pub fn tab_dropped(&mut self, tab: TabId) {
        self.tab_dropped_at(tab, crate::win::cursor_pos());
    }

    /// `tab_dropped` with the mouse at screen point `at` (physical px).
    pub fn tab_dropped_at(&mut self, tab: TabId, at: (i32, i32)) {
        self.tab_drag_end();
        let from = self.win_id;
        match self.strip_at(at) {
            Some((to, _)) if to == from => {}
            Some((to, x)) => self.win_ops.push(WinOp::Attach { from, tab, to, x: Some(x) }),
            None => self.win_ops.push(WinOp::Detach { from, tab, at: Some(at) }),
        }
    }

    /// The window whose strip is under screen point `at` (physical px), and the point's x in
    /// that strip (CSS px). Only the topmost window at the point counts.
    fn strip_at(&self, at: (i32, i32)) -> Option<(u64, f64)> {
        let top = crate::win::top_window_at(at);
        let mut windows: Vec<(u64, &Window, f64)> = Vec::new();
        // App windows have no strip to drop a tab on.
        if let Some(w) = self.window.as_ref().filter(|_| self.app.is_none()) {
            windows.push((self.win_id, w, self.strip_css));
        }
        windows.extend(self.parked.iter().filter(|p| p.app.is_none()).filter_map(|p| Some((p.id, p.window.as_ref()?, p.strip_css))));
        let (id, w, strip) = windows.into_iter().find(|(_, w, _)| crate::win::hwnd_of(w).is_some_and(|h| h.0 as isize == top))?;
        let inner = w.inner_position().ok()?;
        let scale = w.scale_factor();
        let (x, y) = ((at.0 - inner.x) as f64 / scale, (at.1 - inner.y) as f64 / scale);
        (y >= 0.0 && y < strip + 8.0).then_some((id, x))
    }

    /// The chrome strip of window `id`, current or parked.
    fn chrome_of(&self, id: u64) -> Option<&WebView> {
        if id == self.win_id {
            return self.chrome.as_ref();
        }
        self.parked.iter().find(|w| w.id == id)?.chrome.as_ref()
    }

    fn ghost_call(&self, win: u64, arg: &Value) {
        if let Some(chrome) = self.chrome_of(win) {
            let _ = chrome.evaluate_script(&format!("window.sprig&&window.sprig.dragGhost&&window.sprig.dragGhost({arg})"));
        }
    }

    /// The strip says tab `tab` of the current window is being dragged outside its row. Over
    /// another window's strip, that strip shows the tab, dimmed, where it would land.
    pub fn tab_drag_over(&mut self, tab: TabId) {
        self.tab_drag_over_at(tab, crate::win::cursor_pos());
    }

    /// `tab_drag_over` with the mouse at screen point `at` (physical px).
    pub fn tab_drag_over_at(&mut self, tab: TabId, at: (i32, i32)) {
        let target = self.strip_at(at).filter(|(to, _)| *to != self.win_id);
        if self.drag_ghost.is_some() && self.drag_ghost != target.map(|(to, _)| to) {
            self.tab_drag_end();
        }
        let Some((to, x)) = target else { return };
        let Some(t) = self.spaces.iter().find_map(|s| s.tabs.get(tab)) else { return };
        let arg = json!({ "x": x, "title": t.title, "url": t.url, "display_url": shown(&t.url), "favicon": t.favicon, "pinned": t.pinned });
        self.ghost_call(to, &arg);
        self.drag_ghost = Some(to);
    }

    /// The drag ended or went back into its row: no strip shows a landing place any more.
    pub fn tab_drag_end(&mut self) {
        if let Some(win) = self.drag_ghost.take() {
            self.ghost_call(win, &Value::Null);
        }
    }

    // ---- window ops ----

    /// Runs the queued window changes. Called from the idle step, with no window swapped in.
    pub fn run_window_ops(&mut self, el: &ActiveEventLoop) {
        if !self.started {
            return;
        }
        while !self.win_ops.is_empty() {
            for op in std::mem::take(&mut self.win_ops) {
                match op {
                    WinOp::New => {
                        let space = self.active_space;
                        let place = if self.app.is_some() { None } else { self.window_place(None) };
                        self.open_window(el, place, space, None);
                        self.new_tab(url::NEW_TAB, true);
                    }
                    WinOp::Detach { from, tab, at } => self.detach(el, from, tab, at),
                    WinOp::Attach { from, tab, to, x } => self.attach(from, tab, to, x),
                    WinOp::Close(id) => self.close_window(id),
                    WinOp::App { id, focus } => self.open_app_window(el, &id, focus),
                    WinOp::Browser(f) => self.in_browser_window(el, f),
                }
            }
        }
    }

    /// Position and size for a new window: under the drop point `at`, or a step down and right
    /// of the current window; the size of the current window, or the default one while that is
    /// undersized.
    fn window_place(&self, at: Option<(i32, i32)>) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
        let w = self.window.as_ref()?;
        let scale = w.scale_factor();
        let size = if crate::placement::undersized(w, self.fullscreen, self.app.is_some()) {
            let (dw, dh) = if self.app.is_some() { crate::placement::APP_DEFAULT_INNER } else { crate::placement::DEFAULT_INNER };
            LogicalSize::new(dw, dh).to_physical(scale)
        } else {
            w.inner_size()
        };
        let pos = match at {
            Some((x, y)) => PhysicalPosition::new(x - (DETACH_GRAB.0 * scale) as i32, y - (DETACH_GRAB.1 * scale) as i32),
            None => {
                let p = w.outer_position().unwrap_or_default();
                let step = (32.0 * scale) as i32;
                PhysicalPosition::new(p.x + step, p.y + step)
            }
        };
        Some((pos, size))
    }

    /// Parks the current window and opens a new one, which becomes current, showing space
    /// `space`. With `app` it is that web app's window (webapps.rs).
    pub(crate) fn open_window(&mut self, el: &ActiveEventLoop, place: Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>, space: usize, app: Option<String>) {
        self.flush_window();
        self.close_popup();
        let mut w = WinState::default();
        self.exchange(&mut w);
        self.parked.push(w);
        self.win_id = self.next_id();
        self.active_space = space.min(self.spaces.len().saturating_sub(1));
        self.app = app;
        self.create_window(el, place);
        self.dirty_state = true;
        self.dirty_session = true;
    }

    fn detach(&mut self, el: &ActiveEventLoop, from: u64, tab: TabId, at: Option<(i32, i32)>) {
        let Some((count, place)) = self.in_window(from, |a| (a.window_tab_count(), a.window_place(at))) else { return };
        if count < 2 {
            // The window's only tab: the window itself goes where the tab was dropped.
            if let (Some((pos, _)), Some(_)) = (place, at) {
                self.in_window(from, |a| {
                    if let Some(w) = &a.window {
                        w.set_outer_position(pos);
                    }
                });
            }
            return;
        }
        let Some(Some(moved)) = self.in_window(from, |a| a.take_tab(tab)) else { return };
        let space = self.space_index(moved.space).unwrap_or(0);
        self.open_window(el, place, space, None);
        self.put_tab(moved);
        if let Some(w) = &self.window {
            w.focus_window();
        }
    }

    fn attach(&mut self, from: u64, tab: TabId, to: u64, x: Option<f64>) {
        if from == to || self.in_window(to, |_| ()).is_none() {
            return;
        }
        let Some(Some(moved)) = self.in_window(from, |a| a.take_tab(tab)) else { return };
        self.in_window(to, move |a| {
            a.put_tab(moved);
            a.flush_window();
            if let Some(x) = x {
                a.eval_chrome("placeTab", &json!({ "id": tab.0, "x": x }));
            }
        });
        if let Some(k) = self.parked_index(to) {
            self.switch_window(k);
        }
        if let Some(w) = &self.window {
            w.focus_window();
        }
    }

    /// Closes window `id`. Its tabs can be brought back one by one with Reopen closed tab. The
    /// last window quits the app.
    pub fn close_window(&mut self, id: u64) {
        if id != self.win_id {
            let Some(k) = self.parked_index(id) else { return };
            self.switch_window(k);
        }
        if let Some(hwnd) = self.window.as_ref().and_then(crate::win::hwnd_of) {
            crate::taskbar::clear(hwnd);
        }
        if self.parked.is_empty() {
            if self.app.take().is_some() {
                // The user closed the app, which must not reopen with the next start. Its page is
                // not a browser tab to save either. (Quit with the app open does reopen it.)
                for s in &mut self.spaces {
                    s.tabs = TabList::default();
                }
            }
            self.quit = true;
            return;
        }
        let mut gone: Vec<TabId> = Vec::new();
        for s in &mut self.spaces {
            for t in &s.tabs.tabs {
                gone.push(t.id);
                // An app's page is not a browser tab to bring back.
                if self.app.is_none() && t.url != url::NEW_TAB && !t.url.is_empty() {
                    s.closed.push(TabRecord { url: t.url.clone(), title: t.title.clone(), pinned: t.pinned, group: t.group.clone() });
                }
            }
            let excess = s.closed.len().saturating_sub(25);
            s.closed.drain(..excess);
        }
        self.pending_permissions.retain(|p| !gone.contains(&p.tab));
        for t in &gone {
            self.unrecorded.remove(t);
        }
        self.close_popup();
        let mut closing = self.parked.pop().expect("a parked window");
        self.exchange(&mut closing);
        drop(closing);
        if let Some(w) = &self.window {
            w.focus_window();
        }
        self.refresh_prompt();
        self.dirty_state = true;
        self.dirty_session = true;
    }

    // ---- session ----

    /// The session to save: the first browser window (current or parked) as the session's own
    /// spaces, the other browser windows as `windows`, and the open apps.
    pub fn session_records(&self) -> sprig_core::session::Session {
        use sprig_core::session::{Session, WindowRecord};
        let empty = TabList::default();
        let mut records: Vec<WindowRecord> = Vec::new();
        if self.app.is_none() {
            records.push(WindowRecord { active_space: self.active_space, spaces: self.spaces.iter().map(|s| crate::app::space_record(s, &s.tabs)).collect() });
        }
        for w in self.parked.iter().filter(|w| w.app.is_none()) {
            records.push(WindowRecord {
                active_space: w.active_space,
                spaces: self.spaces.iter().map(|s| crate::app::space_record(s, w.spaces.get(&s.id).map_or(&empty, |ws| &ws.tabs))).collect(),
            });
        }
        let (spaces, active_space) = match records.is_empty() {
            // Only app windows are open: the spaces are kept, without tabs.
            true => (self.spaces.iter().map(|s| crate::app::space_record(s, &empty)).collect(), self.active_space),
            false => {
                let first = records.remove(0);
                (first.spaces, first.active_space)
            }
        };
        Session { spaces, active_space, windows: records, apps: self.open_apps() }
    }

    /// Ids of the apps with an open window.
    pub fn open_apps(&self) -> Vec<String> {
        self.app.iter().chain(self.parked.iter().filter_map(|w| w.app.as_ref())).cloned().collect()
    }

    /// Opens a window for each saved window after the first, then brings the first back to front.
    pub fn restore_windows(&mut self, el: &ActiveEventLoop, records: Vec<sprig_core::session::WindowRecord>) {
        if records.is_empty() {
            return;
        }
        let first = self.win_id;
        for record in records {
            self.open_window(el, None, record.active_space, None);
            for (si, space) in record.spaces.iter().enumerate().take(self.spaces.len()) {
                self.spaces[si].tabs = self.tab_list(space);
            }
            if self.space().tabs.tabs.is_empty() {
                self.new_tab(url::NEW_TAB, true);
            } else if let Some(id) = self.space().tabs.active {
                self.show_tab(id);
            }
        }
        self.flush_window();
        if let Some(k) = self.parked_index(first) {
            self.switch_window(k);
        }
        if let Some(w) = &self.window {
            w.focus_window();
        }
    }
}
