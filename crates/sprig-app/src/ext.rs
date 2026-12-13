//! Chrome extensions: install, update, remove, toolbar icons and popups.
//!
//! sprig-ext downloads and unpacks; sprig-engine registers the unpacked folder with each
//! space's WebView2 profile. This module connects the two and keeps `extensions.json`.

use crate::app::{App, Popup, UserEvent};
use crate::page;
use serde_json::{json, Value};
use sprig_core::paths::Paths;
use sprig_core::tabs::TabId;
use sprig_core::url;
use sprig_engine::extensions::{self, ExtensionInfo};
use sprig_ext::{Manifest, Record, Store};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event_loop::ActiveEventLoop;
use winit::platform::windows::WindowAttributesExtWindows;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

pub const UBLOCK_ORIGIN_LITE: &str = "ddkjiahejlhfcafbddmgiahcphecmpfh";
const UPDATE_EVERY: Duration = Duration::from_secs(6 * 3600);

pub struct Pending {
    pub id: String,
    pub manifest: Manifest,
    pub dir: PathBuf,
    pub requester: Option<(u64, TabId)>,
}

pub struct ExtState {
    pub store: Store,
    pub path: PathBuf,
    pub root: PathBuf,
    pub manifests: HashMap<String, (Manifest, Option<String>)>,
    pub pending: Option<Pending>,
    /// Extensions being installed from the Web Store's own button.
    pub store_clicks: HashSet<String>,
    /// An install error for the settings page to show once.
    pub notice: Option<String>,
    pub next_update: Instant,
}

impl ExtState {
    pub fn load(paths: &Paths) -> ExtState {
        let path = paths.extensions_list();
        let root = paths.extensions_root();
        let mut store = Store::load(&path);
        // Records hold absolute folders. After the data folder moved (a copied portable Sprig, or
        // the default profile moving into profiles\Default) they point at the old place; the
        // version folder is found again under this profile's extensions folder.
        let mut rebased = false;
        for r in &mut store.records {
            if r.dir.is_dir() {
                continue;
            }
            if let Some(found) = r.dir.file_name().map(|v| root.join(&r.id).join(v)).filter(|d| d.is_dir()) {
                r.dir = found;
                rebased = true;
            }
        }
        if rebased {
            if let Err(e) = store.save(&path) {
                crate::log(&format!("cannot save extensions.json: {e}"));
            }
        }
        let mut manifests = HashMap::new();
        for r in &store.records {
            // Nothing uses older version folders at start-up, so this is the safe moment to drop them.
            let _ = sprig_ext::remove_old_versions(&root, &r.id, &r.dir);
            if let Ok(m) = sprig_ext::read_manifest(&r.dir) {
                let icon = App::icon_data_url(&r.dir, &m);
                manifests.insert(r.id.clone(), (m, icon));
            }
        }
        ExtState {
            store,
            path,
            root,
            manifests,
            pending: None,
            store_clicks: HashSet::new(),
            notice: None,
            next_update: Instant::now() + Duration::from_secs(60),
        }
    }

    /// Enabled extensions for the toolbar: the pinned ones get a button, all are in the Extensions
    /// panel. `open_panel` is the extension whose side panel is showing.
    pub fn toolbar(&self, open_panel: Option<&str>) -> Vec<Value> {
        self.store
            .records
            .iter()
            .filter(|r| r.enabled)
            .map(|r| {
                let m = self.manifests.get(&r.id);
                let (popup, icon) = m.map_or((false, None), |(m, i)| (m.action_popup.is_some(), i.clone()));
                let side_panel = !popup && m.is_some_and(|(m, _)| m.side_panel.is_some());
                let open = open_panel == Some(r.id.as_str());
                json!({ "id": r.id, "name": r.name, "icon": icon, "popup": popup, "side_panel": side_panel, "open": open, "pinned": r.pinned })
            })
            .collect()
    }

    pub fn settings_list(&self) -> Vec<Value> {
        self.store
            .records
            .iter()
            .map(|r| {
                let m = self.manifests.get(&r.id).map(|(m, _)| m);
                json!({
                    "id": r.id,
                    "name": r.name,
                    "version": r.version,
                    "enabled": r.enabled,
                    "pinned": r.pinned,
                    "description": m.map(|m| m.description.as_str()).unwrap_or(""),
                    "permissions": m.map(|m| m.permissions.clone()).unwrap_or_default(),
                    "host_permissions": m.map(|m| m.host_permissions.clone()).unwrap_or_default(),
                    "options": m.is_some_and(|m| m.options_page.is_some()),
                })
            })
            .collect()
    }

    fn save(&self) {
        let _ = self.store.save(&self.path);
    }
}

fn prodversion() -> String {
    wry::webview_version().unwrap_or_else(|_| "140.0.0.0".into())
}

impl App {
    fn reply_to(&self, requester: Option<(u64, TabId)>, call: &str, arg: &Value) {
        let Some((space, tab)) = requester else { return };
        let Some(si) = self.space_index(space) else { return };
        if let Some(view) = self.spaces[si].views.get(&tab) {
            let _ = view.evaluate_script(&format!("window.sprig&&window.sprig.{call}&&window.sprig.{call}({arg})"));
        }
    }

    /// Tells every open settings page, in every window, that the extension list changed.
    pub fn refresh_settings_pages(&self) {
        let payload = self.settings_payload();
        for (_, tabs, views) in self.window_spaces() {
            for (id, view) in views {
                if tabs.get(*id).is_some_and(|t| t.url.starts_with("sprig://settings")) {
                    let _ = view.evaluate_script(&format!("window.sprig&&window.sprig.settings&&window.sprig.settings({payload})"));
                }
            }
        }
    }

    // ---- profile sync ----

    /// Reconciles a space's WebView2 profile with `extensions.json`. Runs once per space.
    pub fn sync_extensions(&mut self, si: usize) {
        if self.spaces[si].ext_synced {
            return;
        }
        let space_id = self.spaces[si].id;
        if self.profile_view(si).is_none() {
            return;
        }
        self.spaces[si].ext_synced = true;
        let Some(view) = self.profile_view(si) else { return };
        let proxy = self.proxy.clone();
        extensions::list(view, move |result| {
            let _ = proxy.send_event(UserEvent::ExtList { space: space_id, result });
        });
    }

    pub fn on_ext_list(&mut self, space_id: u64, result: Result<Vec<ExtensionInfo>, String>) {
        let Some(si) = self.space_index(space_id) else { return };
        let present = match result {
            Ok(list) => list,
            Err(e) => {
                crate::log(&format!("extension list failed: {e}"));
                return;
            }
        };
        self.spaces[si].ext_ids = present.iter().map(|e| e.id.clone()).collect();
        let Some(view) = self.profile_view(si) else { return };
        let records = self.ext.store.records.clone();
        for r in &records {
            match present.iter().find(|e| e.id == r.id) {
                None if r.enabled => self.add_to_space(si, &r.id, &r.dir),
                Some(e) if e.enabled != r.enabled => extensions::set_enabled(view, &r.id, r.enabled, |_| {}),
                _ => {}
            }
        }
        // Sprig's own bookmark helper has no record; it stays (see bookmarks.rs).
        for stale in present.iter().filter(|e| e.id != crate::bookmarks::HELPER_ID && !records.iter().any(|r| r.id == e.id)) {
            extensions::remove(view, &stale.id, |_| {});
        }
    }

    fn add_to_space(&self, si: usize, id: &str, dir: &Path) {
        let space_id = self.spaces[si].id;
        let Some(view) = self.profile_view(si) else { return };
        let proxy = self.proxy.clone();
        let id = id.to_string();
        extensions::add(view, dir, move |result| {
            let _ = proxy.send_event(UserEvent::ExtAdded { space: space_id, id, result: result.map(|_| ()) });
        });
    }

    pub fn on_ext_added(&mut self, space_id: u64, id: String, result: Result<(), String>) {
        let Some(si) = self.space_index(space_id) else { return };
        match result {
            Ok(()) => {
                self.spaces[si].ext_ids.insert(id);
            }
            Err(e) => crate::log(&format!("adding extension {id} failed: {e}")),
        }
        self.dirty_state = true;
    }

    pub fn on_ext_removed(&mut self, space_id: u64, id: String, readd: Option<PathBuf>) {
        let Some(si) = self.space_index(space_id) else { return };
        self.spaces[si].ext_ids.remove(&id);
        if let Some(dir) = readd {
            self.add_to_space(si, &id, &dir);
        }
    }

    // ---- install ----

    /// Starts an install from a Web Store link or id. The answer goes back to the page that asked.
    pub fn ext_install(&mut self, requester: Option<(u64, TabId)>, input: &str) {
        let Some(id) = sprig_ext::parse_id(input) else {
            self.reply_to(requester, "extInstall", &json!({ "ok": false, "error": "That is not a Chrome Web Store link or extension id." }));
            return;
        };
        let (root, proxy) = (self.ext.root.clone(), self.proxy.clone());
        std::thread::spawn(move || {
            let result = sprig_ext::install_from_store(&id, &prodversion(), &root).map_err(|e| e.to_string());
            let _ = proxy.send_event(UserEvent::ExtDownloaded { requester, id, result });
        });
    }

    /// The extension id of a CRX download started by the Web Store page in tab `tab`.
    pub fn store_crx(&self, si: usize, tab: TabId, filename: &str) -> Option<String> {
        let page = self.spaces[si].tabs.get(tab)?.url.clone();
        let host = url::host(&page)?;
        if !(host == "chromewebstore.google.com" || host == "chrome.google.com") || !filename.to_ascii_lowercase().ends_with(".crx") {
            return None;
        }
        // WebView2 names it `<id>_<number>.crx`.
        sprig_ext::parse_id(filename.split(['_', '.']).next()?)
    }

    /// Installs after a click on the Web Store's button. The download only starts once the user has
    /// accepted WebView2's own "Add extension" dialog, so Sprig does not ask a second time. Only
    /// downloads from a Web Store tab get here (see `store_crx`); other pages get the Save dialog.
    pub fn ext_install_store_click(&mut self, id: String) {
        if !self.ext.store_clicks.insert(id.clone()) {
            return;
        }
        let (root, proxy) = (self.ext.root.clone(), self.proxy.clone());
        std::thread::spawn(move || {
            let result = sprig_ext::install_from_store(&id, &prodversion(), &root).map_err(|e| e.to_string());
            let _ = proxy.send_event(UserEvent::ExtDownloaded { requester: None, id, result });
        });
    }

    pub fn on_ext_downloaded(&mut self, requester: Option<(u64, TabId)>, id: String, result: Result<(Manifest, PathBuf), String>) {
        let store_click = self.ext.store_clicks.remove(&id);
        let (manifest, dir) = match result {
            Ok(v) => v,
            Err(error) => {
                if store_click {
                    self.ext.notice = Some(format!("The extension could not be added: {error}"));
                    self.open_internal("sprig://settings#extensions");
                    self.refresh_settings_pages();
                }
                self.reply_to(requester, "extInstall", &json!({ "ok": false, "error": error }));
                return;
            }
        };
        let installed = self.ext.store.get(&id).is_some();
        // The built-in blocker and updates of an installed extension need no question.
        if installed || requester.is_none() {
            self.finish_install(requester, id, manifest, dir);
            return;
        }
        self.reply_to(
            requester,
            "extConfirm",
            &json!({
                "id": id, "name": manifest.name, "version": manifest.version,
                "permissions": manifest.permissions, "host_permissions": manifest.host_permissions,
            }),
        );
        self.ext.pending = Some(crate::ext::Pending { id, manifest, dir, requester });
    }

    pub fn ext_confirm(&mut self, id: &str, accept: bool) {
        let Some(p) = self.ext.pending.take().filter(|p| p.id == id) else { return };
        if accept {
            self.finish_install(p.requester, p.id, p.manifest, p.dir);
        } else {
            let _ = std::fs::remove_dir_all(&p.dir);
            if let Some(parent) = p.dir.parent() {
                let _ = std::fs::remove_dir(parent);
            }
            self.reply_to(p.requester, "extInstall", &json!({ "ok": false, "error": "Cancelled." }));
        }
    }

    fn finish_install(&mut self, requester: Option<(u64, TabId)>, id: String, manifest: Manifest, dir: PathBuf) {
        self.ext.notice = None;
        let previous = self.ext.store.get(&id).cloned();
        let record = Record {
            id: id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            dir: dir.clone(),
            enabled: previous.as_ref().map_or(true, |p| p.enabled),
            pinned: previous.as_ref().map_or(true, |p| p.pinned),
            installed_at: previous.as_ref().map_or_else(sprig_core::now_secs, |p| p.installed_at),
        };
        let icon = Self::icon_data_url(&dir, &manifest);
        let name = manifest.name.clone();
        self.ext.manifests.insert(id.clone(), (manifest, icon));
        self.ext.store.upsert(record);
        self.ext.save();
        for si in 0..self.spaces.len() {
            if self.profile_view(si).is_none() {
                continue;
            }
            if previous.is_some() && self.spaces[si].ext_ids.contains(&id) {
                // A new version: take the old folder out of the profile first.
                let space_id = self.spaces[si].id;
                let proxy = self.proxy.clone();
                let (id2, dir2) = (id.clone(), dir.clone());
                if let Some(view) = self.profile_view(si) {
                    extensions::remove(view, &id, move |_| {
                        let _ = proxy.send_event(UserEvent::ExtRemoved { space: space_id, id: id2, readd: Some(dir2) });
                    });
                }
            } else {
                self.add_to_space(si, &id, &dir);
            }
        }
        self.reply_to(requester, "extInstall", &json!({ "ok": true, "name": name }));
        self.refresh_settings_pages();
        self.dirty_state = true;
    }

    pub fn ext_remove(&mut self, id: &str) {
        for si in 0..self.spaces.len() {
            if let Some(view) = self.profile_view(si) {
                extensions::remove(view, id, |_| {});
            }
            self.spaces[si].ext_ids.remove(id);
        }
        if let Some(record) = self.ext.store.remove(id) {
            self.ext.save();
            // The profile may keep the folder open for a moment; the leftover goes at next start.
            let _ = std::fs::remove_dir_all(self.ext.root.join(&record.id));
        }
        self.ext.manifests.remove(id);
        self.refresh_settings_pages();
        self.dirty_state = true;
    }

    pub fn ext_set_enabled(&mut self, id: &str, enabled: bool) {
        if let Some(mut r) = self.ext.store.get(id).cloned() {
            r.enabled = enabled;
            self.ext.store.upsert(r);
            self.ext.save();
        }
        for si in 0..self.spaces.len() {
            if let Some(view) = self.profile_view(si) {
                extensions::set_enabled(view, id, enabled, |_| {});
            }
        }
        self.refresh_settings_pages();
        self.dirty_state = true;
    }

    pub fn ext_set_pinned(&mut self, id: &str, pinned: bool) {
        if let Some(mut r) = self.ext.store.get(id).cloned() {
            r.pinned = pinned;
            self.ext.store.upsert(r);
            self.ext.save();
        }
        self.refresh_settings_pages();
        self.dirty_state = true;
    }

    pub fn ext_options(&mut self, id: &str) {
        let page = self.ext.manifests.get(id).and_then(|(m, _)| m.options_page.clone());
        if let Some(page) = page {
            self.new_tab(&format!("chrome-extension://{id}/{}", page.trim_start_matches('/')), true);
        }
    }

    // ---- updates ----

    pub fn ext_check_updates_later(&mut self) {
        // First run: offer the content blocker once, and never again after the user removes it.
        let test_world = self.paths.world.is_some() && std::env::var_os("SPRIG_FIRST_RUN_EXT").is_none();
        if !self.settings.content_blocker_offered && !test_world {
            self.settings.content_blocker_offered = true;
            let _ = sprig_core::store::save(&self.paths.settings(), &self.settings);
            self.ext_install(None, UBLOCK_ORIGIN_LITE);
        }
    }

    pub fn ext_check_updates(&mut self) {
        self.ext.next_update = Instant::now() + UPDATE_EVERY;
        let installed: Vec<(String, String)> = self.ext.store.records.iter().map(|r| (r.id.clone(), r.version.clone())).collect();
        if installed.is_empty() {
            return;
        }
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let result = sprig_ext::check_updates(&installed, &prodversion()).map_err(|e| e.to_string());
            let _ = proxy.send_event(UserEvent::ExtUpdates(result));
        });
    }

    pub fn on_ext_updates(&mut self, result: Result<Vec<sprig_ext::UpdateInfo>, String>) {
        match result {
            Err(e) => crate::log(&format!("extension update check failed: {e}")),
            Ok(updates) => {
                for u in updates {
                    self.ext_install(None, &u.id);
                }
            }
        }
    }

    // ---- toolbar popup ----

    /// The toolbar button of an extension: its popup, or else its side panel, as in Chrome.
    pub fn open_extension_popup(&mut self, id: &str, anchor: crate::app::PopupAnchor) {
        let Some((m, _)) = self.ext.manifests.get(id) else { return };
        match (m.action_popup.clone(), m.side_panel.clone()) {
            (Some(popup), _) => {
                self.popup_request = Some((format!("chrome-extension://{id}/{}", popup.trim_start_matches('/')), anchor));
            }
            (None, Some(panel)) => self.toggle_side_panel(id, &panel),
            (None, None) => {}
        }
    }

    /// Opens `id`'s side panel page beside the pages, or closes it when it is already open.
    /// Another extension's panel makes way for it.
    pub fn toggle_side_panel(&mut self, id: &str, path: &str) {
        let was = self.side_panel.take();
        if was.as_ref().is_some_and(|p| p.ext == id) {
            self.apply_layout();
            self.dirty_state = true;
            return;
        }
        drop(was);
        let url = format!("chrome-extension://{id}/{}", path.trim_start_matches('/'));
        let host = self.side_panel_host();
        let (data, si) = (self.paths.webview_data(&self.spaces[self.active_space].data_key), self.active_space);
        let (proxy, bindings) = (self.proxy.clone(), self.bindings.clone());
        let space = self.spaces[si].id;
        // Bounds are set by apply_layout once the panel is part of the layout.
        let Some(window) = &self.window else { return };
        let ctx = self.spaces[si].ctx.get_or_insert_with(|| page::SpaceContext::new(data, self.cdp.as_ref()));
        match page::build_side_panel(window, ctx, (&host.0, &host.1), &url, (0, 0, 1, 1), proxy, bindings) {
            Ok(view) => self.side_panel = Some(crate::app::SidePanel { ext: id.to_string(), space, view }),
            Err(e) => crate::log(&format!("cannot open the side panel: {e}")),
        }
        self.apply_layout();
        self.dirty_state = true;
    }

    /// URL and title of the active page, which the side panel acts on.
    fn side_panel_host(&self) -> (String, String) {
        self.active_tab().and_then(|id| self.space().tabs.get(id)).map(|t| (url::to_navigation_url(&t.url), t.title.clone())).unwrap_or_default()
    }

    /// Keeps the side panel in step: it closes when its space is left or its extension is
    /// disabled or removed, and otherwise learns which page is active (see the tab shim).
    pub fn sync_side_panel(&mut self) {
        let Some(p) = &self.side_panel else { return };
        let space_left = self.spaces.get(self.active_space).map(|s| s.id) != Some(p.space);
        let ext_gone = !self.ext.store.records.iter().any(|r| r.id == p.ext && r.enabled);
        if space_left || ext_gone {
            self.side_panel = None;
            self.apply_layout();
            return;
        }
        let (url, title) = self.side_panel_host();
        let _ = p.view.evaluate_script(&format!("window.__sprigHost={}", json!({ "url": url, "title": title })));
    }

    /// Creates a requested popup window. Windows can only be created from the event loop.
    pub fn create_popup(&mut self, el: &ActiveEventLoop) {
        let Some((url, anchor)) = self.popup_request.take() else { return };
        self.close_popup();
        let Some(main) = &self.window else { return };
        let Ok(handle) = main.window_handle() else { return };
        let RawWindowHandle::Win32(h) = handle.as_raw() else { return };
        let owner = h.hwnd.get();
        let scale = main.scale_factor();
        let origin = main.inner_position().unwrap_or(PhysicalPosition::new(0, 0));
        let px = |css: f64| (css * scale).round() as i32;
        let anchor = (origin.x + px(anchor.left), origin.x + px(anchor.right), origin.y + px(anchor.bottom) + 4);
        let area = crate::win::work_area(owner);
        let attrs = Window::default_attributes()
            .with_title("Extension")
            .with_decorations(false)
            .with_undecorated_shadow(true)
            .with_resizable(false)
            .with_visible(false)
            .with_skip_taskbar(true)
            .with_owner_window(owner)
            .with_position(PhysicalPosition::new(anchor.0, anchor.2))
            .with_inner_size(LogicalSize::new(320.0, 200.0));
        let Ok(window) = el.create_window(attrs) else { return };
        let host = self.active_tab().and_then(|id| self.space().tabs.get(id)).map(|t| (url::to_navigation_url(&t.url), t.title.clone())).unwrap_or_default();
        let (data, space) = (self.paths.webview_data(&self.spaces[self.active_space].data_key), self.active_space);
        let (proxy, bindings) = (self.proxy.clone(), self.bindings.clone());
        let ctx = self.spaces[space].ctx.get_or_insert_with(|| page::SpaceContext::new(data, self.cdp.as_ref()));
        match page::build_popup(&window, ctx, (&host.0, &host.1), &url, proxy, bindings) {
            Ok(view) => {
                let hwnd = match window.window_handle().map(|h| h.as_raw()) {
                    Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
                    _ => 0,
                };
                self.popup = Some(Popup { window, view, shown: false, hwnd, opened: Instant::now(), anchor, area });
            }
            Err(e) => crate::log(&format!("cannot open the extension popup: {e}")),
        }
    }

    pub fn on_popup(&mut self, body: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        if msg["cmd"] == "open-tab" {
            // A link or window.open in the popup: a tab in the main window, and the popup goes,
            // as in Chrome.
            if let Some(u) = msg["url"].as_str().filter(|u| !u.is_empty()) {
                self.close_popup();
                self.new_tab(&url::display_url(u), true);
            }
            return;
        }
        if msg["cmd"] == "panel-open-tab" {
            // The same from the side panel, which stays open.
            if let Some(u) = msg["url"].as_str().filter(|u| !u.is_empty()) {
                self.new_tab(&url::display_url(u), true);
            }
            return;
        }
        if msg["cmd"] != "popup-size" {
            return;
        }
        let Some(popup) = &mut self.popup else { return };
        let w = msg["w"].as_f64().unwrap_or(0.0).clamp(60.0, 800.0);
        let h = msg["h"].as_f64().unwrap_or(0.0).clamp(40.0, 600.0);
        let scale = popup.window.scale_factor();
        let _ = popup.window.request_inner_size(LogicalSize::new(w, h));
        let size = (((w * scale).round()) as i32, ((h * scale).round()) as i32);
        let (x, y) = popup_origin(popup.anchor, size, popup.area);
        popup.window.set_outer_position(PhysicalPosition::new(x, y));
        let _ = popup.view.set_bounds(wry::Rect {
            position: dpi::PhysicalPosition::new(0, 0).into(),
            size: dpi::PhysicalSize::new((w * scale) as u32, (h * scale) as u32).into(),
        });
        if !popup.shown {
            popup.shown = true;
            popup.opened = Instant::now();
            popup.window.set_visible(true);
            popup.window.focus_window();
            let _ = popup.view.focus();
        }
    }

    pub fn close_popup(&mut self) {
        self.popup = None;
    }

    pub fn close_popup_if_unfocused(&mut self) {
        let lost = self.popup.as_ref().is_some_and(|p| p.shown && p.opened.elapsed() > Duration::from_millis(400) && !crate::win::is_foreground(p.hwnd));
        if lost {
            self.close_popup();
        }
    }
}

/// The top-left corner of a toolbar popup of `size` hanging from `anchor` (left, right, bottom).
/// It opens to the right of the button like Chrome's, but flips to end at the button's right edge
/// when that would cross the screen edge, then is kept inside the monitor's work area.
fn popup_origin(anchor: (i32, i32, i32), size: (i32, i32), area: Option<(i32, i32, i32, i32)>) -> (i32, i32) {
    let (left, right, bottom) = anchor;
    let (w, h) = size;
    let Some((al, at, ar, ab)) = area else { return (left, bottom) };
    let mut x = if left + w > ar { right - w } else { left };
    x = x.min(ar - w).max(al);
    let y = bottom.min(ab - h).max(at);
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::popup_origin;

    const AREA: Option<(i32, i32, i32, i32)> = Some((0, 0, 1920, 1040));

    #[test]
    fn popup_opens_right_of_the_button_when_it_fits() {
        assert_eq!(popup_origin((100, 132, 80), (400, 500), AREA), (100, 80));
    }

    #[test]
    fn popup_flips_to_end_at_the_button_near_the_right_edge() {
        assert_eq!(popup_origin((1800, 1832, 80), (400, 500), AREA), (1432, 80));
    }

    #[test]
    fn popup_stays_on_screen_when_wider_than_the_space_left_of_the_button() {
        assert_eq!(popup_origin((150, 182, 80), (800, 500), Some((100, 0, 900, 1040))), (100, 80));
        assert_eq!(popup_origin((100, 132, 800), (400, 500), AREA), (100, 540));
    }
}
