//! Application state and the event loop.

use crate::commands::Bindings;
use crate::ext::ExtState;
use crate::page;
use crate::placement::{DEFAULT_INNER, MIN_INNER};
use serde_json::Value;
use sprig_core::history::History;
use sprig_core::paths::Paths;
use sprig_core::session::Session;
use sprig_core::settings::{Settings, Theme};
use sprig_core::store;
use sprig_core::tabs::{TabId, TabList};
use sprig_core::url;
use sprig_engine::TabEvent;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::platform::windows::{BackdropType, IconExtWindows, WindowAttributesExtWindows};
use winit::window::{CursorIcon, Icon, ResizeDirection, Window, WindowId};
use wry::{WebContext, WebView, WebViewExtWindows};

/// Default height of the chrome strip (one row: tabs, with the address field in the active tab) in CSS pixels.
pub const STRIP: f64 = 40.0;
/// Width of the resize band around the window, in CSS pixels. Child WebViews do not cover it.
const EDGE: f64 = 4.0;
/// Width of an extension's side panel in CSS pixels, Chrome's default.
const SIDE_PANEL: f64 = 360.0;

pub enum UserEvent {
    /// Message from the chrome strip of window `win`.
    Chrome { win: u64, body: String },
    /// Message from one of the browser's own pages (settings, certificate warning).
    Internal { space: u64, tab: TabId, body: String },
    /// Message from the extension popup.
    Popup(String),
    Tab { space: u64, tab: TabId, event: TabEvent },
    Command(&'static str),
    ExtList { space: u64, result: Result<Vec<sprig_engine::extensions::ExtensionInfo>, String> },
    ExtDownloaded { requester: Option<(u64, TabId)>, id: String, result: Result<(sprig_ext::Manifest, PathBuf), String> },
    ExtAdded { space: u64, id: String, result: Result<(), String> },
    ExtRemoved { space: u64, id: String, readd: Option<PathBuf> },
    ExtUpdates(Result<Vec<sprig_ext::UpdateInfo>, String>),
    Bench(crate::bench::Request),
    /// A site notification was clicked: bring up the tab that sent it (toast.rs).
    NotificationClicked { space: u64, tab: TabId, id: u64 },
    /// A site notification was dismissed or could not be shown.
    NotificationClosed { id: u64 },
    /// A Clear browsing data call finished in a space.
    Cleared { space: u64, reload: bool, result: Result<(), String> },
    /// Addresses and a web app from a second start of Sprig on the same data folder.
    Open { urls: Vec<String>, app: Option<String> },
    /// The page of tab `tab` in window `win` answered what it would be installed as (webapps.rs).
    AppProbe { win: u64, tab: TabId, result: String },
    /// The icon files of web app `id` are written, or could not be made.
    AppIcon { id: String, ok: bool },
    /// Message from the bookmark helper's hidden view of job `job`.
    Helper { job: u64, body: String },
    /// The bookmark helper extension was added to a profile for job `job`.
    HelperAdded { job: u64, result: Result<(), String> },
    /// A tab change asked for on the DevTools port (cdp.rs).
    Cdp(crate::cdp::Request),
}

pub struct Space {
    pub id: u64,
    pub name: String,
    /// Folder name under `spaces/` for this space's WebView2 data. Fixed when the space is renamed.
    pub data_key: String,
    pub tabs: TabList,
    /// Created on first use, with the browser arguments its environment was given.
    pub ctx: Option<crate::page::SpaceContext>,
    pub views: HashMap<TabId, WebView>,
    pub zoom: HashMap<TabId, f64>,
    pub closed: Vec<sprig_core::session::TabRecord>,
    /// Extension ids known to be installed in this space's WebView2 profile.
    pub ext_ids: HashSet<String>,
    pub ext_synced: bool,
    /// Origins whose site answers this space's WebView2 profile has been given since its first
    /// page opened (see `App::store_origin_permissions`).
    pub perm_origins: HashSet<String>,
}

#[derive(Debug, Clone)]
pub struct DownloadItem {
    pub id: u64,
    pub filename: String,
    pub received: i64,
    pub total: i64,
    pub state: &'static str,
    pub path: Option<PathBuf>,
    /// Unix seconds, for clearing download history by time range.
    pub started: u64,
}

#[derive(Debug, Clone)]
pub struct Prompt {
    pub id: u64,
    pub origin: String,
    pub kind: &'static str,
    pub tab: TabId,
}

pub struct Switcher {
    pub order: Vec<TabId>,
    pub index: usize,
}

/// An extension page shown beside the pages, as Chrome's side panel. It belongs to one space,
/// because the extension runs in that space's profile; switching spaces closes it.
pub struct SidePanel {
    pub ext: String,
    pub space: u64,
    pub view: WebView,
}

/// Where a toolbar popup hangs from: the clicked button, in CSS pixels of the chrome strip.
#[derive(Clone, Copy)]
pub struct PopupAnchor {
    pub left: f64,
    pub right: f64,
    pub bottom: f64,
}

pub struct Popup {
    pub window: Window,
    pub view: WebView,
    pub shown: bool,
    pub hwnd: isize,
    pub opened: Instant,
    /// The button's left, right and bottom edges in physical screen pixels.
    pub anchor: (i32, i32, i32),
    /// The work area of the monitor the main window is on: left, top, right, bottom.
    pub area: Option<(i32, i32, i32, i32)>,
}

pub struct App {
    pub paths: Paths,
    pub settings: Settings,
    pub history: History,
    pub bookmarks: crate::bookmarks::BookmarkState,
    pub default_browser: crate::default_browser::Status,
    pub bindings: Arc<RwLock<Bindings>>,
    pub proxy: EventLoopProxy<UserEvent>,
    pub window: Option<Window>,
    pub chrome: Option<WebView>,
    pub chrome_ctx: Option<WebContext>,
    pub spaces: Vec<Space>,
    pub active_space: usize,
    pub next_id: u64,
    /// Rectangles (CSS px) of popups drawn by the chrome strip while it is overlaid on the page.
    pub overlay: Option<Vec<(f64, f64, f64, f64, f64)>>,
    pub downloads: Vec<DownloadItem>,
    pub prompt: Option<Prompt>,
    pub pending_permissions: Vec<Prompt>,
    pub cert_hosts: Arc<Mutex<HashSet<String>>>,
    pub switcher: Option<Switcher>,
    pub popup: Option<Popup>,
    /// A popup asked for by the strip: its url and the button it hangs from.
    pub popup_request: Option<(String, PopupAnchor)>,
    /// An extension's side panel, docked at the right of the active space's pages.
    pub side_panel: Option<SidePanel>,
    pub strip_css: f64,
    pub ext: ExtState,
    pub tools: crate::pagetools::PageTools,
    pub fullscreen: bool,
    pub dirty_state: bool,
    pub dirty_session: bool,
    pub dirty_history: bool,
    pub last_save: Instant,
    pub last_sleep_check: Instant,
    pub cursor: PhysicalPosition<f64>,
    pub resize_dir: Option<ResizeDirection>,
    /// The maximized state the strip last heard about, so plain resizes skip the state push.
    pub shown_maximized: bool,
    /// The window's last usable position and size (see placement.rs).
    pub placement: crate::placement::Placement,
    /// True while the left button drags the divider of a split view.
    pub split_drag: bool,
    /// When the app last moved keyboard focus itself; page focus events right after it are echoes.
    pub pane_stamp: Instant,
    /// Set by the bench `quit` verb and the Quit command.
    pub quit: bool,
    pub started: bool,
    /// Addresses from the command line, opened once the session is restored.
    pub launch_urls: Vec<String>,
    /// The DevTools port server (`--remote-debugging-port`).
    pub cdp: Option<crate::cdp::Hub>,
    /// Every profile in the data folder, for the menu and the settings page.
    pub profiles: Vec<String>,
    /// Site settings (`permissions.json`).
    pub perms: sprig_core::permissions::SitePermissions,
    /// Clear browsing data requests waiting for a space to start (`clear-pending.json`).
    pub clear_pending: sprig_core::clear::Pending,
    /// Tabs opened in this run whose first page has not reached the history yet. A new tab starts
    /// with its address already set, so its first navigation is not a change of address.
    pub unrecorded: HashSet<TabId>,
    /// Id of the current window; the window fields above belong to it.
    pub win_id: u64,
    /// The other windows (see wins.rs).
    pub parked: Vec<crate::wins::WinState>,
    /// Window changes waiting for the idle step.
    pub win_ops: Vec<crate::wins::WinOp>,
    /// The window whose strip shows where a tab dragged out of another window would land.
    pub drag_ghost: Option<u64>,
    /// The web app the current window shows (webapps.rs); `None` for a browser window.
    pub app: Option<String>,
    /// Installed web apps (`apps.json`).
    pub apps: sprig_core::apps::Apps,
    /// The browser window the user was in last, where links from app windows open.
    pub last_browser: u64,
    /// The app named by `--app-id` on the command line, opened instead of the saved session.
    pub launch_app: Option<String>,
    /// The saved browser windows when Sprig started for a web app only. They open with the
    /// first browser window and are written back unchanged until then.
    pub held_session: Option<Session>,
    /// The install dialog in window `.0` describes this page.
    pub app_pending: Option<(u64, crate::webapps::Pending)>,
}

/// The session record of space `s` with the tabs `tabs` (the current window's or a parked one's).
pub fn space_record(s: &Space, tabs: &TabList) -> sprig_core::session::SpaceRecord {
    use sprig_core::session::{SpaceRecord, SplitRecord, TabRecord};
    SpaceRecord {
        name: s.name.clone(),
        data: Some(s.data_key.clone()),
        tabs: tabs.tabs.iter().map(|t| TabRecord { url: t.url.clone(), title: t.title.clone(), pinned: t.pinned, group: t.group.clone() }).collect(),
        active: tabs.active.and_then(|a| tabs.position(a)).unwrap_or(0),
        split: tabs.split.and_then(|p| Some(SplitRecord { left: tabs.position(p.left)?, right: tabs.position(p.right)?, ratio: p.ratio })),
    }
}

impl App {
    pub fn new(paths: Paths, launch: sprig_core::args::Launch, proxy: EventLoopProxy<UserEvent>) -> App {
        let settings: Settings = store::load(&paths.settings());
        let history: History = store::load(&paths.history());
        let bindings = Arc::new(RwLock::new(Bindings::new(&settings.shortcuts)));
        let ext = ExtState::load(&paths);
        let tools = crate::pagetools::PageTools::load(&paths, &settings);
        let perms = store::load(&paths.site_permissions());
        crate::clear::delete_removed_spaces(&paths);
        let clear_pending = store::load(&paths.clear_pending());
        let apps = store::load(&paths.apps());
        let cdp = launch.cdp_port.and_then(|port| crate::cdp::Hub::start(port, proxy.clone(), &paths.root));
        App {
            apps,
            perms,
            clear_pending,
            unrecorded: HashSet::new(),
            paths,
            settings,
            history,
            bookmarks: Default::default(),
            default_browser: crate::default_browser::Status::read(),
            bindings,
            proxy,
            window: None,
            chrome: None,
            chrome_ctx: None,
            spaces: Vec::new(),
            active_space: 0,
            next_id: 2,
            overlay: None,
            downloads: Vec::new(),
            prompt: None,
            pending_permissions: Vec::new(),
            cert_hosts: Arc::new(Mutex::new(HashSet::new())),
            switcher: None,
            popup: None,
            popup_request: None,
            side_panel: None,
            strip_css: STRIP,
            ext,
            tools,
            launch_urls: launch.urls,
            cdp,
            profiles: Vec::new(),
            fullscreen: false,
            dirty_state: false,
            dirty_session: false,
            dirty_history: false,
            last_save: Instant::now(),
            last_sleep_check: Instant::now(),
            cursor: PhysicalPosition::new(0.0, 0.0),
            resize_dir: None,
            shown_maximized: false,
            placement: Default::default(),
            split_drag: false,
            pane_stamp: Instant::now(),
            quit: false,
            started: false,
            win_id: 1,
            parked: Vec::new(),
            win_ops: Vec::new(),
            drag_ghost: None,
            app: None,
            last_browser: 1,
            launch_app: launch.app,
            held_session: None,
            app_pending: None,
        }
    }

    pub fn next_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn space(&self) -> &Space {
        &self.spaces[self.active_space]
    }

    pub fn space_mut(&mut self) -> &mut Space {
        &mut self.spaces[self.active_space]
    }

    pub fn scale(&self) -> f64 {
        self.window.as_ref().map_or(1.0, |w| w.scale_factor())
    }

    pub fn dark(&self) -> bool {
        match self.settings.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => self.window.as_ref().and_then(|w| w.theme()) == Some(winit::window::Theme::Dark),
        }
    }

    // ---- layout ----

    pub(crate) fn edge_px(&self) -> i32 {
        let maximized = self.window.as_ref().is_some_and(|w| w.is_maximized());
        // App windows have the Windows frame, which does its own resizing.
        if maximized || self.fullscreen || self.app.is_some() {
            0
        } else {
            (EDGE * self.scale()).round() as i32
        }
    }

    pub fn strip_px(&self) -> i32 {
        if self.fullscreen {
            0
        } else {
            (self.strip_css * self.scale()).round() as i32
        }
    }

    /// (x, y, w, h) of the page area, in physical pixels: the window below the strip, less the
    /// side panel when one is open.
    pub fn page_bounds(&self) -> (i32, i32, u32, u32) {
        let Some(window) = &self.window else { return (0, 0, 1, 1) };
        let size = window.inner_size();
        let (edge, strip) = (self.edge_px(), self.strip_px());
        let w = (size.width as i32 - 2 * edge - self.side_panel_px()).max(1) as u32;
        let h = (size.height as i32 - 2 * edge - strip).max(1) as u32;
        (edge, edge + strip, w, h)
    }

    /// Width of the open side panel and the hairline before it, in physical pixels; 0 when closed.
    pub fn side_panel_px(&self) -> i32 {
        if self.side_panel.is_none() {
            return 0;
        }
        let full = self.window.as_ref().map_or(0, |w| w.inner_size().width as i32 - 2 * self.edge_px());
        // A fixed 360 px like Chrome's default, but never more than half the window.
        ((SIDE_PANEL * self.scale()).round() as i32 + self.side_gap_px()).min(full / 2)
    }

    fn side_gap_px(&self) -> i32 {
        self.scale().round().max(1.0) as i32
    }

    /// (x, y, w, h) of the side panel itself, right of the pages and the hairline.
    pub fn side_panel_bounds(&self) -> (i32, i32, u32, u32) {
        let (x, y, w, h) = self.page_bounds();
        let gap = self.side_gap_px();
        (x + w as i32 + gap, y, (self.side_panel_px() - gap).max(1) as u32, h)
    }

    pub fn apply_layout(&mut self) {
        let Some(window) = &self.window else { return };
        let size = window.inner_size();
        let (edge, strip) = (self.edge_px(), self.strip_px());
        let full_w = (size.width as i32 - 2 * edge).max(1);
        let full_h = (size.height as i32 - 2 * edge).max(1);
        let scale = self.scale();
        if let Some(chrome) = &self.chrome {
            let overlaid = self.overlay.is_some() && strip > 0;
            let height = if overlaid { full_h } else { strip.max(1) };
            let _ = chrome.set_bounds(wry::Rect {
                position: dpi::PhysicalPosition::new(edge, edge).into(),
                size: dpi::PhysicalSize::new(full_w as u32, height as u32).into(),
            });
            let mut hwnd = windows::Win32::Foundation::HWND::default();
            if unsafe { chrome.controller().ParentWindow(&mut hwnd) }.is_ok() {
                if overlaid {
                    let mut rects = vec![(0, 0, full_w, strip, 0)];
                    for &(x, y, w, h, r) in self.overlay.as_deref().unwrap_or(&[]) {
                        let (left, top) = ((x * scale).floor() as i32, (y * scale).floor() as i32);
                        let (right, bottom) = (((x + w) * scale).ceil() as i32, ((y + h) * scale).ceil() as i32);
                        rects.push((left, top, right - left, bottom - top, (r * scale).round() as i32));
                    }
                    crate::win::clip_window(hwnd, Some(&rects));
                } else {
                    crate::win::clip_window(hwnd, None);
                }
            }
            let _ = chrome.set_visible(strip > 0);
        }
        for (si, space) in self.spaces.iter().enumerate() {
            for (id, view) in &space.views {
                let _ = view.set_bounds(crate::split::rect(self.pane_bounds(si, *id)));
            }
        }
        if let Some(p) = &self.side_panel {
            let _ = p.view.set_bounds(crate::split::rect(self.side_panel_bounds()));
        }
        // Pages are created after the chrome, so they sit above it in z-order. The chrome only
        // ever covers the pages with its menus and popups, so it always goes back on top.
        if let Some(chrome) = &self.chrome {
            let mut hwnd = windows::Win32::Foundation::HWND::default();
            if unsafe { chrome.controller().ParentWindow(&mut hwnd) }.is_ok() {
                crate::win::raise(hwnd);
            }
        }
        self.paint_frame();
    }

    // ---- window ----

    /// Creates the current window and its strip. `place` sets its position and inner size;
    /// without it Windows places a window of the default size.
    pub fn create_window(&mut self, el: &ActiveEventLoop, place: Option<(PhysicalPosition<i32>, winit::dpi::PhysicalSize<u32>)>) {
        if self.app.is_some() {
            return self.create_app_window(el, place);
        }
        // Each profile gets its own taskbar button, with a lettered badge on the icon.
        let (small, big) = match crate::taskbar::window_icons(&self.paths.profile) {
            Some((s, b)) => (Some(s), Some(b)),
            None => {
                let icon = Icon::from_resource(1, None).ok();
                (icon.clone(), icon)
            }
        };
        let title = if self.paths.profile == sprig_core::paths::DEFAULT_PROFILE { "Sprig".to_string() } else { format!("Sprig ({})", self.paths.profile) };
        let mut attrs = Window::default_attributes()
            .with_title(title)
            .with_inner_size(LogicalSize::new(DEFAULT_INNER.0, DEFAULT_INNER.1))
            .with_min_inner_size(LogicalSize::new(MIN_INNER.0, MIN_INNER.1))
            .with_decorations(false)
            .with_undecorated_shadow(true)
            .with_system_backdrop(BackdropType::MainWindow)
            .with_window_icon(small)
            .with_taskbar_icon(big)
            .with_visible(false);
        if let Some((pos, size)) = place {
            attrs = attrs.with_position(pos).with_inner_size(size);
        }
        let window = el.create_window(attrs).expect("cannot create the window");
        // Set before the window first shows, so the taskbar never groups it with another profile.
        if let Some(hwnd) = crate::win::hwnd_of(&window) {
            if let Err(e) = crate::taskbar::apply(hwnd, &self.paths) {
                crate::log(&format!("taskbar identity: {e}"));
            }
        }
        window.set_visible(true);
        self.window = Some(window);

        // Every window's strip shares one data folder and context.
        let mut ctx = self.chrome_ctx.take().unwrap_or_else(|| WebContext::new(Some(self.paths.root.join("chrome"))));
        let size = self.window.as_ref().unwrap().inner_size();
        let chrome = page::build_chrome(
            self.window.as_ref().unwrap(),
            &mut ctx,
            (0, 0, size.width, (self.strip_css * self.scale()) as u32),
            self.win_id,
            self.proxy.clone(),
            self.bindings.clone(),
        )
        .expect("cannot create the chrome WebView");
        self.chrome_ctx = Some(ctx);
        self.chrome = Some(chrome);
        self.apply_layout();
    }

    // ---- persistence ----

    pub fn save_session(&mut self) {
        let session = self.snapshot_session();
        let _ = store::save(&self.paths.session(), &session);
        self.dirty_session = false;
    }

    fn snapshot_session(&self) -> Session {
        if let Some(held) = &self.held_session {
            // No browser window was opened in this run: the saved ones stay as they were.
            return Session { apps: self.open_apps(), ..held.clone() };
        }
        self.session_records()
    }

    pub fn save_all(&mut self) {
        self.save_session();
        let _ = store::save(&self.paths.history(), &self.history);
        let _ = store::save(&self.paths.settings(), &self.settings);
        self.dirty_history = false;
    }

    pub fn eval_chrome(&self, call: &str, arg: &Value) {
        if let Some(chrome) = &self.chrome {
            let _ = chrome.evaluate_script(&format!("window.sprig&&window.sprig.{call}&&window.sprig.{call}({arg})"));
        }
    }

    // ---- start-up ----

    fn open_addresses(&mut self, urls: &[String]) {
        for raw in urls {
            if let Ok(t) = url::resolve(raw, &self.settings.search_url, &self.settings.site_search) {
                self.new_tab(t.url(), true);
            }
        }
    }

    /// A second start of Sprig on this data folder: open its addresses in a browser window and its
    /// web app in the app's window, and bring that window to the front.
    fn open_forwarded(&mut self, urls: Vec<String>, app: Option<String>) {
        if !self.started {
            self.launch_urls.extend(urls);
            self.launch_app = self.launch_app.take().or(app);
            return;
        }
        let only_app = app.is_some() && urls.is_empty();
        if let Some(id) = app {
            self.win_ops.push(crate::wins::WinOp::App { id, focus: true });
        }
        // Without an app, a start with no addresses brings a browser window to the front.
        if !only_app {
            let urls: Vec<String> = urls
                .iter()
                .filter_map(|raw| url::resolve(raw, &self.settings.search_url, &self.settings.site_search).ok().map(|t| t.url().to_string()))
                .collect();
            self.win_ops.push(crate::wins::WinOp::Browser(Box::new(move |a: &mut App| {
                for u in &urls {
                    a.new_tab(u, true);
                }
            })));
        }
    }

    fn start(&mut self, el: &ActiveEventLoop) {
        self.refresh_profiles();
        let mut session: Session = if self.settings.restore_session { store::load(&self.paths.session()) } else { Session::default() };
        session.sanitize();
        self.restore(&session);
        match self.launch_app.take().filter(|id| self.apps.get(id).is_some()) {
            // A pinned app button: only the app opens. The browser windows wait in the session
            // until a browser window is needed.
            Some(id) => {
                self.held_session = Some(session);
                self.open_app_window(el, &id, true);
                let urls = std::mem::take(&mut self.launch_urls);
                if !urls.is_empty() {
                    self.started = true;
                    self.open_forwarded(urls, None);
                }
            }
            None => {
                let apps = std::mem::take(&mut session.apps);
                self.create_window(el, None);
                self.show_session(el, session);
                for id in apps {
                    self.win_ops.push(crate::wins::WinOp::App { id, focus: false });
                }
            }
        }
        self.started = true;
        self.dirty_state = true;
        self.ext_check_updates_later();
        self.migrate_old_bookmarks();
    }

    /// Puts the browser windows of a saved session on screen: its first window's tabs into the
    /// current window, which must be a browser window, and a window for each of the others.
    /// Addresses from the command line open in the current window.
    pub fn show_session(&mut self, el: &ActiveEventLoop, session: Session) {
        for (si, record) in session.spaces.iter().enumerate().take(self.spaces.len()) {
            self.spaces[si].tabs = self.tab_list(record);
        }
        self.active_space = session.active_space.min(self.spaces.len().saturating_sub(1));
        let urls = std::mem::take(&mut self.launch_urls);
        self.open_addresses(&urls);
        if self.spaces.iter().all(|s| s.tabs.tabs.is_empty()) {
            self.new_tab(url::NEW_TAB, true);
        }
        if let Some(id) = self.space().tabs.active {
            self.show_tab(id);
        }
        self.restore_windows(el, session.windows);
    }

    /// The tabs of a saved space, asleep until shown.
    pub fn tab_list(&mut self, record: &sprig_core::session::SpaceRecord) -> TabList {
        let now = sprig_core::now_secs();
        let mut tabs = TabList::default();
        for t in &record.tabs {
            let tab = TabId(self.next_id());
            tabs.add(tab, &t.url, now);
            if let Some(tab_ref) = tabs.get_mut(tab) {
                tab_ref.title = t.title.clone();
                tab_ref.sleeping = true;
                tab_ref.group = t.group.clone();
            }
            tabs.set_pinned(tab, t.pinned);
            tabs.activate(tab, now);
        }
        if let Some(tab) = tabs.tabs.get(record.active).map(|t| t.id) {
            tabs.activate(tab, now);
        }
        if let Some(p) = &record.split {
            if let (Some(l), Some(r)) = (tabs.tabs.get(p.left).map(|t| t.id), tabs.tabs.get(p.right).map(|t| t.id)) {
                tabs.set_split(l, r, p.ratio);
            }
        }
        tabs
    }

    /// Creates the saved session's spaces, without tabs yet (see `show_session`).
    fn restore(&mut self, session: &Session) {
        for record in &session.spaces {
            let id = self.next_id();
            self.spaces.push(Space {
                id,
                data_key: record.data.clone().unwrap_or_else(|| record.name.clone()),
                name: record.name.clone(),
                tabs: TabList::default(),
                ctx: None,
                views: HashMap::new(),
                zoom: HashMap::new(),
                closed: Vec::new(),
                ext_ids: HashSet::new(),
                ext_synced: false,
                perm_origins: HashSet::new(),
            });
        }
    }

    // ---- idle work ----

    fn idle(&mut self, el: &ActiveEventLoop) {
        self.repair_all_placements();
        self.run_window_ops(el);
        if self.dirty_state {
            self.dirty_state = false;
            self.sync_side_panel();
            self.push_state();
        }
        if self.last_save.elapsed() > Duration::from_secs(3) {
            if self.dirty_session {
                self.save_session();
            }
            if self.dirty_history {
                let _ = store::save(&self.paths.history(), &self.history);
                self.dirty_history = false;
            }
            self.last_save = Instant::now();
            self.expire_bookmark_jobs();
        }
        if let Some(sw) = &self.switcher {
            if !crate::win::ctrl_down() {
                let target = sw.order.get(sw.index).copied();
                self.switcher = None;
                self.eval_chrome("switcherClose", &Value::Null);
                if let Some(id) = target {
                    self.activate_tab(id);
                }
            }
        }
        self.create_popup(el);
        self.close_popup_if_unfocused();
        if self.ext.next_update <= Instant::now() {
            self.ext_check_updates();
        }
        if self.last_sleep_check.elapsed() > Duration::from_secs(15) {
            self.last_sleep_check = Instant::now();
            self.sleep_idle_tabs();
        }
        if self.quit {
            self.save_all();
            el.exit();
            return;
        }
        let next = if self.switcher.is_some() || self.popup.is_some() { Duration::from_millis(40) } else { Duration::from_secs(5) };
        el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + next));
    }

    fn resize_direction(&self) -> Option<ResizeDirection> {
        let window = self.window.as_ref()?;
        if window.is_maximized() || self.fullscreen || self.app.is_some() {
            return None;
        }
        let size = window.inner_size();
        // An undersized window (see placement.rs) is nearly all resize band, and the drag that a
        // click starts jumps the window to the minimum size and can stall; leave it no band.
        let min = LogicalSize::new(MIN_INNER.0, MIN_INNER.1).to_physical::<u32>(self.scale());
        if size.width < min.width || size.height < min.height {
            return None;
        }
        let e = (EDGE * self.scale()).ceil() + 2.0;
        let (x, y) = (self.cursor.x, self.cursor.y);
        let (w, h) = (size.width as f64, size.height as f64);
        let (l, r, t, b) = (x < e, x >= w - e, y < e, y >= h - e);
        Some(match (l, r, t, b) {
            (true, _, true, _) => ResizeDirection::NorthWest,
            (_, true, true, _) => ResizeDirection::NorthEast,
            (true, _, _, true) => ResizeDirection::SouthWest,
            (_, true, _, true) => ResizeDirection::SouthEast,
            (true, ..) => ResizeDirection::West,
            (_, true, ..) => ResizeDirection::East,
            (_, _, true, _) => ResizeDirection::North,
            (_, _, _, true) => ResizeDirection::South,
            _ => return None,
        })
    }
}

fn cursor_for(dir: ResizeDirection) -> CursorIcon {
    match dir {
        ResizeDirection::East | ResizeDirection::West => CursorIcon::EwResize,
        ResizeDirection::North | ResizeDirection::South => CursorIcon::NsResize,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::NeswResize,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::NwseResize,
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if !self.started {
            self.start(el);
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.popup.as_ref().is_some_and(|p| p.window.id() == id) {
            if matches!(event, WindowEvent::CloseRequested) {
                self.close_popup();
            }
            return;
        }
        if self.window.as_ref().is_some_and(|w| w.id() == id) {
            self.on_window_event(event);
        } else if let Some(k) = self.parked_index_of(id) {
            match event {
                // The user brought this window to the front: it becomes the current one.
                WindowEvent::Focused(true) => {
                    self.switch_window(k);
                    self.on_window_event(event);
                }
                WindowEvent::CloseRequested => {
                    let win = self.parked[k].id;
                    self.close_window(win);
                }
                event => self.with_window(k, |a| a.on_window_event(event)),
            }
        }
        self.idle(el);
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Chrome { win, body } => {
                self.in_window(win, |a| a.on_chrome(&body));
            }
            UserEvent::Internal { space, tab, body } => self.in_window_of(tab, |a| a.on_internal(space, tab, &body)),
            UserEvent::Popup(body) => self.on_popup(&body),
            UserEvent::Tab { space, tab, event } => self.in_window_of(tab, |a| a.on_tab_event(space, tab, event)),
            UserEvent::Command(id) => self.run_command(id),
            UserEvent::ExtList { space, result } => self.on_ext_list(space, result),
            UserEvent::Cleared { space, reload, result } => self.on_cleared(space, reload, result),
            UserEvent::NotificationClicked { space, tab, id } => self.on_notification_clicked(space, tab, id),
            UserEvent::NotificationClosed { id } => {
                crate::toast::hide(id);
                sprig_engine::notification_closed(id);
            }
            UserEvent::ExtDownloaded { requester, id, result } => self.on_ext_downloaded(requester, id, result),
            UserEvent::ExtAdded { space, id, result } => self.on_ext_added(space, id, result),
            UserEvent::ExtRemoved { space, id, readd } => self.on_ext_removed(space, id, readd),
            UserEvent::ExtUpdates(result) => self.on_ext_updates(result),
            UserEvent::Bench(request) => self.on_bench(request),
            UserEvent::Open { urls, app } => self.open_forwarded(urls, app),
            UserEvent::AppProbe { win, tab, result } => {
                self.in_window(win, |a| a.on_app_probe(tab, &result));
            }
            UserEvent::AppIcon { id, ok } => self.on_app_icon(&id, ok),
            UserEvent::Helper { job, body } => self.on_helper(job, &body),
            UserEvent::HelperAdded { job, result } => self.on_helper_added(job, result),
            UserEvent::Cdp(request) => self.on_cdp(request),
        }
        self.idle(el);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.idle(el);
    }
}

impl App {
    /// A window event for the current window.
    fn on_window_event(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.close_window(self.win_id),
            // Only the maximized flag of the strip's state depends on the window size; a full state
            // push on every step of a drag-resize keeps the strip busy for nothing.
            WindowEvent::Resized(_) => {
                self.apply_layout();
                self.note_placement();
                let maximized = self.window.as_ref().is_some_and(|w| w.is_maximized());
                if maximized != self.shown_maximized {
                    self.dirty_state = true;
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                self.apply_layout();
                self.dirty_state = true;
            }
            WindowEvent::Moved(_) => self.note_placement(),
            WindowEvent::ThemeChanged(_) => self.dirty_state = true,
            // Another Sprig window may have added a profile, and the user may have changed the
            // default browser in Windows Settings.
            WindowEvent::Focused(true) => {
                if self.app.is_none() {
                    self.last_browser = self.win_id;
                }
                self.refresh_profiles();
                self.refresh_default_browser();
            }
            WindowEvent::RedrawRequested => self.paint_frame(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = position;
                if !self.split_cursor_moved() {
                    self.resize_dir = self.resize_direction();
                    if let (Some(window), Some(dir)) = (&self.window, self.resize_dir) {
                        window.set_cursor(cursor_for(dir));
                    } else if let Some(window) = &self.window {
                        window.set_cursor(CursorIcon::Default);
                    }
                }
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => self.split_release(),
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                if self.split_press() {
                    // The divider takes the press; the window edge is not involved.
                } else if let (Some(window), Some(dir)) = (&self.window, self.resize_dir) {
                    let _ = window.drag_resize_window(dir);
                }
            }
            _ => {}
        }
    }
}
