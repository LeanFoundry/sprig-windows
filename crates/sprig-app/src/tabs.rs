//! Spaces, tabs, navigation and page events.

use crate::app::{App, DownloadItem, Space, Switcher};
use crate::page::{self, PageParams};
use serde_json::{json, Value};
use sprig_core::session::TabRecord;
use sprig_core::tabs::TabId;
use sprig_core::url::{self, Target};
use sprig_engine::{DownloadState, TabEvent};
use std::collections::{HashMap, HashSet};

impl App {
    pub fn space_index(&self, space_id: u64) -> Option<usize> {
        self.spaces.iter().position(|s| s.id == space_id)
    }

    pub fn active_tab(&self) -> Option<TabId> {
        self.space().tabs.active
    }

    /// Creates the WebView of a tab if it has none. Returns false when creation failed.
    pub fn ensure_view(&mut self, si: usize, id: TabId) -> bool {
        if self.spaces[si].views.contains_key(&id) {
            return true;
        }
        let Some(url) = self.spaces[si].tabs.get(id).map(|t| if t.url.is_empty() { url::NEW_TAB.to_string() } else { t.url.clone() }) else {
            return false;
        };
        let bounds = self.pane_bounds(si, id);
        let visible = si == self.active_space && self.spaces[si].tabs.active.is_some_and(|a| self.spaces[si].tabs.shown_with(a).contains(&id));
        let (space_id, data) = (self.spaces[si].id, self.paths.webview_data(&self.spaces[si].data_key));
        // No page of the space in any window: its profile starts afresh and is synced again.
        let first_in_profile = self.profile_view(si).is_none();
        let (proxy, bindings, cert_hosts) = (self.proxy.clone(), self.bindings.clone(), self.cert_hosts.clone());
        // An app window keeps its page on the app's site (webapps.rs).
        let scope = self.app.as_ref().and_then(|id| self.apps.get(id)).cloned().map(|app| (app, self.proxy.clone()));
        let Some(window) = self.window.as_ref() else { return false };
        let space = &mut self.spaces[si];
        let ctx = space.ctx.get_or_insert_with(|| page::SpaceContext::new(data, self.cdp.as_ref()));
        let hub = self.cdp.clone();
        if let Some(hub) = &hub {
            hub.building(true);
        }
        let built = page::build_page(PageParams { window, ctx, bounds, visible, url: &url, space: space_id, tab: id, proxy, bindings, cert_hosts });
        let ok = match built {
            Ok(view) => {
                if first_in_profile {
                    space.ext_synced = false;
                    space.perm_origins.clear();
                }
                if let Some((app, proxy)) = scope {
                    let sink: sprig_engine::Sink = std::sync::Arc::new(move |event| {
                        let _ = proxy.send_event(crate::app::UserEvent::Tab { space: space_id, tab: id, event });
                    });
                    sprig_engine::keep_in_scope(&view, move |u| app.in_scope(u), sink);
                }
                if let Some(hub) = &hub {
                    hub.register(&view, space_id, id, None);
                }
                space.views.insert(id, view);
                self.sync_extensions(si);
                self.run_pending_clear(si);
                true
            }
            Err(e) => {
                crate::log(&format!("cannot create a WebView for tab {}: {e}", id.0));
                false
            }
        };
        if let Some(hub) = &hub {
            hub.building(false);
        }
        ok
    }

    pub fn new_tab(&mut self, url: &str, activate: bool) -> TabId {
        let id = TabId(self.next_id());
        let now = sprig_core::now_secs();
        let si = self.active_space;
        self.spaces[si].tabs.add(id, url, now);
        self.unrecorded.insert(id);
        if activate {
            self.spaces[si].tabs.activate(id, now);
            self.show_tab(id);
        } else if url != url::NEW_TAB {
            self.ensure_view(si, id);
        }
        self.dirty_state = true;
        self.dirty_session = true;
        id
    }

    /// Shows the page of `id` (creating it when needed) and hides every other page.
    pub fn show_tab(&mut self, id: TabId) {
        let si = self.active_space;
        // The pair of a split view is shown together; any other tab is shown alone.
        let shown = self.spaces[si].tabs.shown_with(id);
        for t in &shown {
            if !self.ensure_view(si, *t) && *t == id {
                return;
            }
        }
        for (i, space) in self.spaces.iter().enumerate() {
            for (tab, view) in &space.views {
                let show = i == si && shown.contains(tab);
                if show {
                    let _ = view.set_bounds(crate::split::rect(self.pane_bounds(i, *tab)));
                }
                let _ = view.set_visible(show);
            }
        }
        for t in &shown {
            if let Some(view) = self.spaces[si].views.get(t) {
                if self.spaces[si].tabs.get(*t).is_some_and(|tab| tab.sleeping) {
                    sprig_engine::suspend::wake(view);
                }
            }
            if let Some(tab) = self.spaces[si].tabs.get_mut(*t) {
                tab.sleeping = false;
                if *t == id {
                    tab.crashed = false;
                }
            }
        }
        let is_new = self.spaces[si].tabs.get(id).is_some_and(|t| t.url == url::NEW_TAB);
        self.pane_stamp = std::time::Instant::now();
        self.update_window_title();
        self.refresh_prompt();
        if is_new {
            self.focus_address();
        } else if let Some(view) = self.spaces[si].views.get(&id) {
            let _ = view.focus();
        }
    }

    pub fn focus_address(&self) {
        if let Some(chrome) = &self.chrome {
            let _ = chrome.focus();
        }
        self.eval_chrome("focusAddress", &Value::Null);
    }

    pub fn activate_tab(&mut self, id: TabId) {
        let now = sprig_core::now_secs();
        if self.space_mut().tabs.activate(id, now) {
            self.show_tab(id);
            self.dirty_state = true;
            self.dirty_session = true;
        }
    }

    pub fn close_tab(&mut self, id: TabId) {
        self.unrecorded.remove(&id);
        let si = self.active_space;
        let Some(tab) = self.spaces[si].tabs.get(id).cloned() else { return };
        if tab.url != url::NEW_TAB && !tab.url.is_empty() {
            let record = TabRecord { url: tab.url.clone(), title: tab.title.clone(), pinned: tab.pinned, group: tab.group.clone() };
            let closed = &mut self.spaces[si].closed;
            closed.push(record);
            if closed.len() > 25 {
                closed.remove(0);
            }
        }
        let was_split = self.spaces[si].tabs.partner(id).is_some();
        let next = self.spaces[si].tabs.remove(id);
        self.spaces[si].views.remove(&id);
        self.spaces[si].zoom.remove(&id);
        self.drop_prompts_of(id);
        if self.spaces[si].tabs.tabs.is_empty() {
            self.new_tab(url::NEW_TAB, true);
        } else if let Some(next) = next {
            let now = sprig_core::now_secs();
            self.spaces[si].tabs.activate(next, now);
            self.show_tab(next);
        } else if let Some(active) = self.spaces[si].tabs.active.filter(|_| was_split) {
            // The split ended: the tab that stays fills the page area.
            self.show_tab(active);
        }
        self.dirty_state = true;
        self.dirty_session = true;
    }

    pub fn switch_space(&mut self, index: usize) {
        if index >= self.spaces.len() || index == self.active_space {
            return;
        }
        self.active_space = index;
        if self.spaces[index].tabs.tabs.is_empty() {
            self.new_tab(url::NEW_TAB, true);
        } else if let Some(id) = self.spaces[index].tabs.active.or_else(|| self.spaces[index].tabs.tabs.first().map(|t| t.id)) {
            let now = sprig_core::now_secs();
            self.spaces[index].tabs.activate(id, now);
            self.show_tab(id);
        }
        self.dirty_state = true;
        self.dirty_session = true;
    }

    pub fn add_space(&mut self, name: &str) {
        let id = self.next_id();
        // A removed space's folder stays until the next start; a new space must not open it.
        let taken = |k: &str| self.spaces.iter().any(|s| s.data_key == k) || self.paths.webview_data(k).exists();
        let data_key = if taken(name) { format!("{name}-{id}") } else { name.to_string() };
        self.spaces.push(Space {
            id,
            data_key,
            name: name.to_string(),
            tabs: Default::default(),
            ctx: None,
            views: HashMap::new(),
            zoom: HashMap::new(),
            closed: Vec::new(),
            ext_ids: HashSet::new(),
            ext_synced: false,
            perm_origins: HashSet::new(),
        });
        self.dirty_state = true;
        self.dirty_session = true;
    }

    pub fn navigate_active(&mut self, input: &str) {
        let Some(id) = self.active_tab() else { return };
        let target = url::resolve(input, &self.settings.search_url, &self.settings.site_search);
        let target = match target {
            Ok(t) => t,
            Err(message) => {
                crate::log(&message);
                return;
            }
        };
        self.navigate_tab(id, target.url());
        let _ = matches!(target, Target::Search(_));
    }

    pub fn navigate_tab(&mut self, id: TabId, display_url: &str) {
        let si = self.active_space;
        if let Some(tab) = self.spaces[si].tabs.get_mut(id) {
            tab.url = display_url.to_string();
            tab.loading = true;
            // The address is set before the page loads, so its navigation is not a change of address.
            self.unrecorded.insert(id);
        }
        match self.spaces[si].views.get(&id) {
            Some(view) => {
                let _ = view.load_url(&url::to_navigation_url(display_url));
                self.pane_stamp = std::time::Instant::now();
                let _ = view.focus();
            }
            None => {
                self.ensure_view(si, id);
            }
        }
        self.dirty_state = true;
        self.dirty_session = true;
    }

    /// Shows an internal page, reusing a tab already open on it. `#section` picks the part of the
    /// page, so a settings tab open on one section is moved to the requested one.
    pub fn open_internal(&mut self, display_url: &str) {
        let si = self.active_space;
        let base = |u: &str| u.split('#').next().unwrap_or(u).to_string();
        let want = base(display_url);
        let existing = self.spaces[si].tabs.tabs.iter().find(|t| base(&t.url) == want).map(|t| (t.id, t.url != display_url));
        match existing {
            Some((id, moved)) => {
                self.activate_tab(id);
                if moved && display_url.contains('#') {
                    self.navigate_tab(id, display_url);
                }
            }
            None => {
                self.new_tab(display_url, true);
            }
        }
    }

    pub fn update_window_title(&self) {
        let title = self
            .active_tab()
            .and_then(|id| self.space().tabs.get(id))
            .map(|t| t.title.clone())
            .filter(|t| !t.is_empty());
        if let (Some(window), Some(app)) = (&self.window, self.app.as_ref().and_then(|id| self.apps.get(id))) {
            // An app window is titled by its page alone, as in Chrome.
            window.set_title(title.as_deref().unwrap_or(&app.name));
            return;
        }
        let app = if self.paths.profile == sprig_core::paths::DEFAULT_PROFILE { "Sprig".to_string() } else { format!("Sprig ({})", self.paths.profile) };
        if let Some(window) = &self.window {
            window.set_title(&title.map_or(app.clone(), |t| format!("{t} - {app}")));
        }
    }

    pub fn active_view(&self) -> Option<&wry::WebView> {
        let id = self.active_tab()?;
        self.space().views.get(&id)
    }

    // ---- prompts ----

    pub fn refresh_prompt(&mut self) {
        let active = self.active_tab();
        self.prompt = self.pending_permissions.iter().find(|p| Some(p.tab) == active).cloned();
        self.dirty_state = true;
    }

    fn drop_prompts_of(&mut self, tab: TabId) {
        let (gone, kept): (Vec<_>, Vec<_>) = self.pending_permissions.drain(..).partition(|p| p.tab == tab);
        self.pending_permissions = kept;
        for p in gone {
            sprig_engine::resolve_permission(p.id, false);
        }
        self.refresh_prompt();
    }

    // ---- page events ----

    /// Notification `id` from tab `tab` was clicked: that tab comes up in its window and space,
    /// the window comes to the front, and the page gets the click (where a site opens the chat
    /// or mail it was about). The toast is gone after a click, so the page also hears it closed.
    pub fn on_notification_clicked(&mut self, space: u64, tab: TabId, id: u64) {
        crate::toast::hide(id);
        if let Some(k) = self.parked_window_of(tab) {
            self.switch_window(k);
        }
        if let Some(si) = self.space_index(space).filter(|si| self.spaces[*si].tabs.get(tab).is_some()) {
            self.switch_space(si);
            self.activate_tab(tab);
            if let Some(w) = &self.window {
                w.set_minimized(false);
                w.focus_window();
            }
            sprig_engine::notification_clicked(id);
        }
        sprig_engine::notification_closed(id);
    }

    pub fn on_tab_event(&mut self, space_id: u64, tab: TabId, event: TabEvent) {
        let Some(si) = self.space_index(space_id).filter(|si| self.spaces[*si].tabs.get(tab).is_some()) else {
            // The space or tab was removed; answer anything that waits on the page.
            match event {
                TabEvent::Permission { id, .. } => sprig_engine::resolve_permission(id, false),
                TabEvent::Notification { id, .. } | TabEvent::NotificationClosed(id) => {
                    crate::toast::hide(id);
                    sprig_engine::notification_closed(id);
                }
                _ => {}
            }
            return;
        };
        let is_active = si == self.active_space && self.spaces[si].tabs.active == Some(tab);
        match event {
            TabEvent::Navigated(raw) => {
                self.store_origin_permissions(si, tab, &raw);
                let shown = url::display_url(&raw);
                let t = self.spaces[si].tabs.get_mut(tab).unwrap();
                let changed = t.url != shown;
                t.url = shown.clone();
                let first = self.unrecorded.remove(&tab);
                if changed || first {
                    let title = t.title.clone();
                    self.history.record(&shown, &title, sprig_core::now_secs());
                    self.dirty_history = true;
                    self.dirty_session = true;
                }
            }
            TabEvent::Title(title) => {
                let t = self.spaces[si].tabs.get_mut(tab).unwrap();
                t.title = title.clone();
                let shown = t.url.clone();
                self.history.set_title(&shown, &title);
                self.dirty_history = true;
                if is_active {
                    self.update_window_title();
                }
            }
            TabEvent::History { back, forward } => {
                let t = self.spaces[si].tabs.get_mut(tab).unwrap();
                t.can_back = back;
                t.can_forward = forward;
            }
            TabEvent::Favicon(f) => self.spaces[si].tabs.get_mut(tab).unwrap().favicon = f,
            TabEvent::Loading(l) => self.spaces[si].tabs.get_mut(tab).unwrap().loading = l,
            TabEvent::Audio(a) => self.spaces[si].tabs.get_mut(tab).unwrap().audible = a,
            TabEvent::Crashed(_) => {
                let t = self.spaces[si].tabs.get_mut(tab).unwrap();
                t.crashed = true;
                t.loading = false;
            }
            TabEvent::NewWindow(uri) => {
                if self.app.is_some() {
                    // Links from an app open in a browser window.
                    let u = url::display_url(&uri).to_string();
                    self.win_ops.push(crate::wins::WinOp::Browser(Box::new(move |a: &mut App| {
                        a.new_tab(&u, true);
                    })));
                } else if si == self.active_space {
                    self.new_tab(&url::display_url(&uri), true);
                }
            }
            TabEvent::Permission { id, origin, kind } => self.on_permission_request(tab, id, origin, kind),
            TabEvent::CertError { uri, status } => {
                let host = url::host(&uri).unwrap_or_default();
                let page = format!(
                    "sprig://cert-error?url={}&host={}&status={status}",
                    url::encode_query(&uri),
                    url::encode_query(&host)
                );
                self.navigate_tab(tab, &page);
            }
            TabEvent::DownloadAsk { id, filename, total } => match self.store_crx(si, tab, &filename) {
                Some(ext_id) => {
                    // The Web Store's own button: WebView2 asked the user already, then starts a
                    // download from an address that never works. Install by id instead.
                    sprig_engine::resolve_download(id, None);
                    self.ext_install_store_click(ext_id);
                }
                None => self.ask_download(id, filename, total),
            },
            TabEvent::Download { id, filename, received, total, state } => {
                let state = match state {
                    DownloadState::InProgress => "progress",
                    DownloadState::Completed => "done",
                    DownloadState::Interrupted => "failed",
                };
                if let Some(item) = self.downloads.iter_mut().find(|d| d.id == id) {
                    item.received = received;
                    item.total = total;
                    item.state = state;
                    item.filename = filename;
                }
            }
            TabEvent::Notification { id, origin, title, body } => {
                crate::toast::show(&self.proxy, space_id, tab, id, &title, &body, &origin);
                return;
            }
            TabEvent::NotificationClosed(id) => {
                crate::toast::hide(id);
                sprig_engine::notification_closed(id);
                return;
            }
            TabEvent::Focused => {
                if self.overlay.is_some() {
                    self.eval_chrome("dismiss", &Value::Null);
                }
                self.on_pane_focused(si, tab);
            }
        }
        self.dirty_state = true;
    }

    fn ask_download(&mut self, id: u64, filename: String, total: i64) {
        let dir = std::env::var_os("USERPROFILE").map(|p| std::path::PathBuf::from(p).join("Downloads"));
        // Runs after the WebView2 callback returned, so the modal dialog cannot stall the page.
        // Test worlds (SPRIG_PROBE) save without a dialog so automated runs do not block.
        let choice = if self.paths.world.is_some() {
            let folder = self.paths.root.join("downloads");
            let _ = std::fs::create_dir_all(&folder);
            Some(folder.join(&filename))
        } else {
            sprig_engine::save_dialog(&filename, dir.as_deref())
        };
        match &choice {
            Some(path) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(filename);
                self.downloads.push(DownloadItem { id, filename: name, received: 0, total, state: "progress", path: Some(path.clone()), started: sprig_core::now_secs() });
            }
            None => {}
        }
        sprig_engine::resolve_download(id, choice);
    }

    // ---- sleep ----

    pub fn sleep_idle_tabs(&mut self) {
        let minutes = self.settings.tab_sleep_minutes as u64;
        if minutes == 0 {
            return;
        }
        self.for_each_window(|a| a.sleep_idle_tabs_here(minutes));
    }

    /// Sleeps the current window's idle tabs; the tabs on screen stay awake.
    fn sleep_idle_tabs_here(&mut self, minutes: u64) {
        let now = sprig_core::now_secs();
        let active_space = self.active_space;
        for (i, space) in self.spaces.iter_mut().enumerate() {
            let shown = space.tabs.active.map(|a| space.tabs.shown_with(a)).unwrap_or_default();
            for tab in space.tabs.tabs.iter_mut() {
                let foreground = i == active_space && shown.contains(&tab.id);
                if foreground || tab.sleeping || tab.audible || now.saturating_sub(tab.last_active) < minutes * 60 {
                    continue;
                }
                if let Some(view) = space.views.get(&tab.id) {
                    sprig_engine::suspend::sleep(view, |_| {});
                    tab.sleeping = true;
                    self.dirty_state = true;
                }
            }
        }
    }

    // ---- commands ----

    pub fn run_command(&mut self, id: &str) {
        if self.app.is_some() && !self.app_command(id) {
            return;
        }
        match id {
            "new-tab" => {
                self.new_tab(url::NEW_TAB, true);
            }
            "new-window" => self.win_ops.push(crate::wins::WinOp::New),
            "close-tab" => {
                if let Some(t) = self.active_tab() {
                    self.close_tab(t);
                }
            }
            "reopen-tab" => {
                if let Some(r) = self.space_mut().closed.pop() {
                    let t = self.new_tab(&r.url, true);
                    if let Some(tab) = self.space_mut().tabs.get_mut(t) {
                        tab.title = r.title;
                    }
                    if r.pinned {
                        self.space_mut().tabs.set_pinned(t, true);
                    }
                }
            }
            "focus-address" => self.focus_address(),
            "split-new" => self.split_new(),
            "split-focus-left" | "split-focus-right" => self.focus_split(id == "split-focus-left"),
            "split-close" => self.unsplit(),
            "reload" => {
                if let Some(v) = self.active_view() {
                    let _ = v.reload();
                }
            }
            "hard-reload" => {
                if let Some(v) = self.active_view() {
                    let _ = v.evaluate_script("location.reload()");
                }
            }
            "back" | "forward" => self.go(id == "back"),
            "next-tab" | "prev-tab" => {
                if let Some(n) = self.space().tabs.neighbour(if id == "next-tab" { 1 } else { -1 }) {
                    self.activate_tab(n);
                }
            }
            "switch-recent" | "switch-recent-back" => self.step_switcher(id == "switch-recent"),
            "tab-search" => self.open_tab_search(),
            "tab-last" => {
                if let Some(t) = self.space().tabs.tabs.last().map(|t| t.id) {
                    self.activate_tab(t);
                }
            }
            "history" => self.open_internal("sprig://history"),
            "settings" => self.open_internal("sprig://settings"),
            "bookmark" => {
                if let Some(on) = self.active_bookmarked() {
                    self.mark_active(!on);
                }
            }
            "find" => {
                if let Some(c) = &self.chrome {
                    let _ = c.focus();
                }
                self.eval_chrome("find", &json!({ "open": true }));
            }
            "zoom-in" => self.zoom_by(10),
            "zoom-out" => self.zoom_by(-10),
            "zoom-reset" => self.zoom_by(0),
            "fullscreen" => {
                self.fullscreen = !self.fullscreen;
                if let Some(w) = &self.window {
                    w.set_fullscreen(self.fullscreen.then_some(winit::window::Fullscreen::Borderless(None)));
                }
                self.apply_layout();
                self.dirty_state = true;
            }
            "quit" => self.quit = true,
            "escape" => {
                if self.overlay.is_some() {
                    self.eval_chrome("dismiss", &Value::Null);
                } else if self.popup.is_some() {
                    self.close_popup();
                }
            }
            "reader" | "dark-page" | "hide-element" => self.page_tool_command(id),
            other if other.starts_with("tab-") => {
                if let Ok(n) = other[4..].parse::<usize>() {
                    if let Some(t) = self.space().tabs.tabs.get(n - 1).map(|t| t.id) {
                        self.activate_tab(t);
                    }
                }
            }
            other if other.starts_with("space-") => {
                if let Ok(n) = other[6..].parse::<usize>() {
                    self.switch_space(n - 1);
                }
            }
            _ => {}
        }
    }

    pub fn go(&mut self, back: bool) {
        if let Some(core) = self.active_view().and_then(sprig_engine::core) {
            unsafe {
                let _ = if back { core.GoBack() } else { core.GoForward() };
            }
        }
    }

    pub fn zoom_percent(&self) -> u32 {
        let z = self.active_tab().and_then(|t| self.space().zoom.get(&t).copied()).unwrap_or(1.0);
        (z * 100.0).round() as u32
    }

    fn zoom_by(&mut self, step: i32) {
        let Some(id) = self.active_tab() else { return };
        let current = self.space().zoom.get(&id).copied().unwrap_or(1.0);
        let next = if step == 0 { 1.0 } else { (((current * 100.0).round() as i32 + step).clamp(25, 500)) as f64 / 100.0 };
        self.space_mut().zoom.insert(id, next);
        if let Some(v) = self.active_view() {
            let _ = v.zoom(next);
        }
        self.dirty_state = true;
    }

    // ---- switcher ----

    fn step_switcher(&mut self, forward: bool) {
        let recent = self.space().tabs.recent();
        if recent.len() < 2 {
            return;
        }
        match &mut self.switcher {
            Some(sw) => {
                let n = sw.order.len();
                sw.index = if forward { (sw.index + 1) % n } else { (sw.index + n - 1) % n };
                let index = sw.index;
                self.eval_chrome("switcherMove", &json!(index));
            }
            None => {
                let index = if forward { 1 } else { recent.len() - 1 };
                let items = self.switcher_items(&recent);
                self.switcher = Some(Switcher { order: recent, index });
                self.eval_chrome("switcher", &json!({ "mode": "recent", "items": items, "index": index }));
            }
        }
    }

    fn open_tab_search(&mut self) {
        let order: Vec<TabId> = self.space().tabs.tabs.iter().map(|t| t.id).collect();
        let items = self.switcher_items(&order);
        if let Some(c) = &self.chrome {
            let _ = c.focus();
        }
        self.eval_chrome("switcher", &json!({ "mode": "search", "items": items, "index": 0 }));
    }

    fn switcher_items(&self, order: &[TabId]) -> Vec<Value> {
        order
            .iter()
            .filter_map(|id| self.space().tabs.get(*id))
            .map(|t| json!({ "id": t.id.0, "title": self.tab_title(t), "url": t.url, "favicon": t.favicon }))
            .collect()
    }

    pub fn tab_title(&self, t: &sprig_core::tabs::Tab) -> String {
        if !t.title.is_empty() {
            t.title.clone()
        } else if t.url == url::NEW_TAB || t.url.is_empty() {
            "New tab".into()
        } else {
            url::host(&t.url).unwrap_or_else(|| t.url.clone())
        }
    }
}
