//! The conversation with the chrome strip: state out, commands in.

use crate::app::App;
use base64::Engine as _;
use serde_json::{json, Value};
use sprig_core::tabs::TabId;
use sprig_core::url::{self, Target};


impl App {
    pub fn push_state(&mut self) {
        if self.chrome.is_none() || self.spaces.is_empty() {
            return;
        }
        self.refresh_bookmark_cache();
        let space = self.space();
        let active = space.tabs.active;
        let tabs: Vec<Value> = space
            .tabs
            .tabs
            .iter()
            .map(|t| {
                json!({
                    "id": t.id.0,
                    "title": self.tab_title(t),
                    "url": t.url,
                    "display_url": shown(&t.url),
                    "favicon": t.favicon,
                    "loading": t.loading,
                    "pinned": t.pinned,
                    "group": t.group,
                    "sleeping": t.sleeping,
                    "audible": t.audible,
                    "crashed": t.crashed,
                    "active": Some(t.id) == active,
                    "split": self.split_side(t.id),
                })
            })
            .collect();
        let maximized = self.window.as_ref().is_some_and(|w| w.is_maximized());
        let current = active.and_then(|id| space.tabs.get(id));
        let url = current.map(|t| t.url.as_str()).unwrap_or("");
        let secure = url.starts_with("https://") || url::is_internal(url);
        let state = json!({
            "theme": if self.dark() { "dark" } else { "light" },
            "maximized": maximized,
            "compact": self.settings.one_row,
            "tabs": tabs,
            "can_reopen": !self.space().closed.is_empty(),
            "active": active.map(|a| a.0),
            "back": current.is_some_and(|t| t.can_back),
            "forward": current.is_some_and(|t| t.can_forward),
            "loading": current.is_some_and(|t| t.loading),
            "display_url": shown(url),
            "secure": secure,
            "editing_default": url == url::NEW_TAB,
            "bookmarked": self.active_bookmarked(),
            "extensions": self.ext.toolbar(self.side_panel.as_ref().map(|p| p.ext.as_str())),
            "downloads": self.downloads.iter().map(|d| json!({
                "id": d.id, "filename": d.filename, "received": d.received, "total": d.total, "state": d.state,
            })).collect::<Vec<_>>(),
            "prompt": self.prompt.as_ref().map(|p| json!({ "id": p.id, "origin": p.origin, "kind": p.kind })),
            "spaces": self.spaces.iter().enumerate().map(|(i, s)| json!({ "name": s.name, "active": i == self.active_space })).collect::<Vec<_>>(),
            "space_index": self.active_space,
            "profile": self.paths.profile,
            "profiles": self.profiles,
            "site": self.site_state(),
            "zoom": self.zoom_percent(),
            "split": self.split_state(),
        });
        self.eval_chrome("state", &state);
        self.shown_maximized = maximized;
        self.push_page_state();
        self.paint_frame();
    }

    pub fn on_chrome(&mut self, body: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        let cmd = msg["cmd"].as_str().unwrap_or("");
        let tab = || msg["id"].as_u64().map(TabId);
        match cmd {
            "ready" => {
                self.dirty_state = true;
                self.push_state();
            }
            "app-install-start" => self.app_install_start(),
            "app-install" => self.app_install(msg["name"].as_str().unwrap_or("")),
            "strip" => {
                if let Some(h) = msg["height"].as_f64().filter(|h| (20.0..=200.0).contains(h)) {
                    self.strip_css = h;
                    self.apply_layout();
                    self.dirty_state = true;
                }
            }
            "drag" => {
                if let Some(w) = &self.window {
                    let _ = w.drag_window();
                }
            }
            "maximize" => {
                if let Some(w) = &self.window {
                    w.set_maximized(!w.is_maximized());
                }
                self.dirty_state = true;
            }
            "minimize" => {
                if let Some(w) = &self.window {
                    w.set_minimized(true);
                }
            }
            "close" => self.win_ops.push(crate::wins::WinOp::Close(self.win_id)),
            "tab-drop" => {
                if let Some(id) = tab() {
                    self.tab_dropped(id);
                }
            }
            "tab-drag" => {
                if let Some(id) = tab() {
                    self.tab_drag_over(id);
                }
            }
            "tab-drag-end" => self.tab_drag_end(),
            "bookmark" => self.mark_active(msg["on"].as_bool().unwrap_or(true)),
            "tab-new" => {
                self.new_tab(url::NEW_TAB, true);
            }
            "tab-activate" => {
                if let Some(id) = tab() {
                    self.activate_tab(id);
                }
            }
            "tab-close" => {
                if let Some(id) = tab() {
                    self.close_tab(id);
                }
            }
            "tab-move" => {
                if let (Some(id), Some(to)) = (tab(), msg["to"].as_u64()) {
                    self.space_mut().tabs.move_to(id, to as usize);
                    self.dirty_state = true;
                    self.dirty_session = true;
                }
            }
            "tab-menu" => {
                if let (Some(id), Some(action)) = (tab(), msg["action"].as_str()) {
                    self.tab_menu(id, action);
                }
            }
            "nav" => {
                if let Some(text) = msg["url"].as_str() {
                    self.navigate_active(text);
                }
            }
            "switch-url" => {
                if let Some(u) = msg["url"].as_str() {
                    let existing = self.space().tabs.tabs.iter().find(|t| t.url == u).map(|t| t.id);
                    match existing {
                        Some(id) => self.activate_tab(id),
                        None => self.navigate_active(u),
                    }
                }
            }
            "back" => self.go(true),
            "forward" => self.go(false),
            "reload" => self.run_command("reload"),
            "stop" => {
                if let Some(v) = self.active_view() {
                    let _ = v.evaluate_script("window.stop()");
                }
            }
            "suggest" => self.suggest(msg["seq"].as_u64().unwrap_or(0), msg["q"].as_str().unwrap_or("")),
            "overlay" => {
                self.overlay = if msg["open"].as_bool() == Some(true) {
                    let rects = msg["rects"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|r| {
                                    let r = r.as_array()?;
                                    let n = |i: usize| r.get(i).and_then(|v| v.as_f64());
                                    // x, y, width, height and corner radius in CSS px.
                                    Some((n(0)?, n(1)?, n(2)?, n(3)?, n(4).unwrap_or(0.0)))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    Some(rects)
                } else {
                    None
                };
                self.apply_layout();
                if self.overlay.is_none() {
                    // Hand the keyboard back to the page.
                    if let Some(v) = self.active_view() {
                        let _ = v.focus();
                    }
                }
            }
            "ext-click" => {
                if let Some(id) = msg["id"].as_str() {
                    let num = |k: &str| msg[k].as_f64().unwrap_or(0.0);
                    let left = num("left");
                    let right = msg["right"].as_f64().unwrap_or(left);
                    self.open_extension_popup(id, crate::app::PopupAnchor { left, right, bottom: num("bottom") });
                }
            }
            "ext-pin" => {
                if let (Some(id), Some(pinned)) = (msg["id"].as_str(), msg["pinned"].as_bool()) {
                    self.ext_set_pinned(id, pinned);
                }
            }
            "site-set" => {
                if let Err(e) = self.on_site_command(&msg) {
                    crate::log(&format!("site setting: {e}"));
                }
            }
            "site-settings" => self.open_internal("sprig://settings#sites"),
            "permission" => {
                if let (Some(id), Some(allow)) = (msg["id"].as_u64(), msg["allow"].as_bool()) {
                    self.answer_permission(id, allow);
                }
            }
            "download" => {
                if let (Some(id), Some(action)) = (msg["id"].as_u64(), msg["action"].as_str()) {
                    self.download_action(id, action);
                }
            }
            "menu" => {
                if let Some(action) = msg["action"].as_str() {
                    self.menu(action);
                }
            }
            "find" => self.find(msg["text"].as_str().unwrap_or(""), msg["forward"].as_bool().unwrap_or(true), msg["case"].as_bool().unwrap_or(false)),
            "find-close" => {
                if let Some(v) = self.active_view() {
                    let _ = v.evaluate_script("window.getSelection().removeAllRanges()");
                    let _ = v.focus();
                }
            }
            _ => {}
        }
    }

    fn tab_menu(&mut self, id: TabId, action: &str) {
        let si = self.active_space;
        match action {
            "split-next" => self.split_with_next(id),
            "unsplit" => self.unsplit(),
            "new-right" => {
                self.activate_tab(id);
                self.new_tab(url::NEW_TAB, true);
            }
            "reload" => {
                if let Some(v) = self.space().views.get(&id) {
                    let _ = v.reload();
                }
            }
            "duplicate" => {
                if let Some(u) = self.space().tabs.get(id).map(|t| t.url.clone()) {
                    self.activate_tab(id);
                    self.new_tab(&u, true);
                }
            }
            "pin" | "unpin" => {
                self.space_mut().tabs.set_pinned(id, action == "pin");
                self.dirty_state = true;
                self.dirty_session = true;
            }
            "sleep" => {
                let is_active = self.space().tabs.active == Some(id);
                if !is_active {
                    if let Some(v) = self.spaces[si].views.get(&id) {
                        sprig_engine::suspend::sleep(v, |_| {});
                        if let Some(t) = self.spaces[si].tabs.get_mut(id) {
                            t.sleeping = true;
                        }
                    }
                    self.dirty_state = true;
                }
            }
            "close" => self.close_tab(id),
            "move-window" => self.win_ops.push(crate::wins::WinOp::Detach { from: self.win_id, tab: id, at: None }),
            "reopen" => self.run_command("reopen-tab"),
            "close-others" | "close-right" => {
                let list: Vec<TabId> = self.space().tabs.tabs.iter().map(|t| t.id).collect();
                let at = list.iter().position(|t| *t == id).unwrap_or(0);
                for (i, t) in list.into_iter().enumerate() {
                    let pinned = self.space().tabs.get(t).is_some_and(|t| t.pinned);
                    let victim = if action == "close-others" { t != id } else { i > at };
                    if victim && !pinned {
                        self.close_tab(t);
                    }
                }
            }
            _ => {}
        }
    }

    fn menu(&mut self, action: &str) {
        match action {
            "history" => self.run_command("history"),
            "new-window" => self.run_command("new-window"),
            "settings" => self.run_command("settings"),
            "extensions" => self.open_internal("sprig://settings#extensions"),
            "profiles" => self.open_internal("sprig://settings#profiles"),
            "find" => self.run_command("find"),
            "zoom-in" | "zoom-out" | "zoom-reset" => self.run_command(action),
            "print" => {
                if let Some(v) = self.active_view() {
                    let _ = v.print();
                }
            }
            "quit" => self.quit = true,
            "downloads" => {}
            "reader" | "dark-page" | "hide-element" => self.run_command(action),
            other => {
                if let Some(i) = other.strip_prefix("space:").and_then(|i| i.parse::<usize>().ok()) {
                    self.switch_space(i);
                } else if let Some(name) = other.strip_prefix("profile:") {
                    if let Err(e) = self.open_profile(name) {
                        crate::log(&e);
                    }
                }
            }
        }
    }

    fn find(&mut self, text: &str, forward: bool, case: bool) {
        let Some(v) = self.active_view() else { return };
        if text.is_empty() {
            let _ = v.evaluate_script("window.getSelection().removeAllRanges()");
            return;
        }
        let quoted = Value::String(text.to_string());
        let _ = v.evaluate_script(&format!("window.find({quoted}, {case}, {}, true)", !forward));
    }

    fn download_action(&mut self, id: u64, action: &str) {
        let Some(i) = self.downloads.iter().position(|d| d.id == id) else { return };
        match action {
            "open" => {
                if let Some(p) = &self.downloads[i].path {
                    crate::win::open_path(p);
                }
            }
            "show" => {
                if let Some(p) = &self.downloads[i].path {
                    crate::win::show_in_folder(p);
                }
            }
            "cancel" => {
                sprig_engine::cancel_download(id);
                self.downloads[i].state = "failed";
            }
            "remove" => {
                self.downloads.remove(i);
            }
            _ => {}
        }
        self.dirty_state = true;
    }

    fn suggest(&mut self, seq: u64, query: &str) {
        self.refresh_bookmark_cache();
        self.eval_chrome("suggestions", &json!({ "seq": seq, "items": self.suggest_items(query) }));
    }

    /// What the address field lists for `query`; the bench `suggest` verb returns the same items.
    pub fn suggest_items(&self, query: &str) -> Vec<Value> {
        let open: Vec<(String, String)> = self.space().tabs.tabs.iter().map(|t| (t.url.clone(), t.title.clone())).collect();
        let mut items: Vec<Value> = Vec::new();
        if !query.trim().is_empty() {
            match url::resolve(query, &self.settings.search_url, &self.settings.site_search) {
                Ok(Target::Search(u)) => {
                    let site = self.settings.site_search.iter().any(|s| {
                        query.split_once(' ').is_some_and(|(k, _)| k.eq_ignore_ascii_case(&s.keyword))
                    });
                    items.push(json!({ "url": query, "title": format!("Search for {}", query.trim()), "kind": if site { "site" } else { "search" }, "target": u }));
                }
                Ok(Target::Url(u)) => items.push(json!({ "url": u, "title": u, "kind": "url" })),
                Err(_) => {}
            }
        }
        let history = self.history.suggest(query, &open, 7, sprig_core::now_secs());
        let marked = self.space_bookmarks().map(|b| b.suggest(query, 7)).unwrap_or_default();
        for s in sprig_core::bookmarks::blend(history, marked, 7) {
            items.push(json!({ "url": s.url, "title": s.title, "kind": s.kind }));
        }
        items.truncate(8);
        items
    }

    /// Icon of an installed extension as a data URL, read from its unpacked folder.
    pub fn icon_data_url(dir: &std::path::Path, manifest: &sprig_ext::Manifest) -> Option<String> {
        let icon = manifest.action_icons.iter().min_by_key(|i| (i.size as i64 - 32).abs())?;
        let bytes = std::fs::read(dir.join(icon.path.trim_start_matches('/'))).ok()?;
        let mime = match icon.path.rsplit('.').next()?.to_ascii_lowercase().as_str() {
            "png" => "image/png",
            "svg" => "image/svg+xml",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            _ => return None,
        };
        Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
    }
}

pub fn shown(url: &str) -> &str {
    if url == url::NEW_TAB {
        ""
    } else {
        url
    }
}
