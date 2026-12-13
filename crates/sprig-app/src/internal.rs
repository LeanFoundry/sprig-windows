//! Messages from the browser's own pages: settings and the certificate warning.

use crate::app::App;
use crate::commands::COMMANDS;
use serde_json::{json, Value};
use sprig_core::tabs::TabId;
use sprig_core::url;

impl App {
    pub fn settings_payload(&self) -> Value {
        let commands: Vec<Value> = COMMANDS
            .iter()
            .map(|c| {
                let current = self.settings.shortcuts.get(c.id).map(String::as_str).unwrap_or(c.default);
                json!({ "id": c.id, "label": c.label, "default": c.default, "current": current })
            })
            .collect();
        json!({
            "settings": self.settings,
            "spaces": self.spaces.iter().map(|s| json!({ "name": s.name })).collect::<Vec<_>>(),
            "profiles": self.profiles,
            "profile": self.paths.profile,
            "site_perms": self.site_payload(),
            "extensions": self.ext.settings_list(),
            "ext_notice": self.ext.notice,
            "version": env!("CARGO_PKG_VERSION"),
            "webview_version": wry::webview_version().unwrap_or_default(),
            "default_browser": self.default_browser.payload(),
            "data_dir": self.paths.root.display().to_string(),
            "commands": commands,
            "page_tools": self.tools.payload(),
            "apps": self.apps_payload(),
        })
    }

    pub fn reply_internal(&self, space: u64, tab: TabId, call: &str, arg: &Value) {
        let Some(si) = self.space_index(space) else { return };
        if let Some(view) = self.spaces[si].views.get(&tab) {
            let _ = view.evaluate_script(&format!("window.sprig&&window.sprig.{call}&&window.sprig.{call}({arg})"));
        }
    }

    pub fn on_internal(&mut self, space: u64, tab: TabId, body: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        let requester = Some((space, tab));
        match msg["cmd"].as_str().unwrap_or("") {
            "get-settings" => {
                self.refresh_profiles();
                self.reply_internal(space, tab, "settings", &self.settings_payload());
            }
            "set" => {
                let key = msg["key"].as_str().unwrap_or("").to_string();
                let result = self.settings.set(&key, &msg["value"]);
                let reply = match result {
                    Ok(()) => {
                        let _ = sprig_core::store::save(&self.paths.settings(), &self.settings);
                        if key == "shortcuts" {
                            *self.bindings.write().unwrap() = crate::commands::Bindings::new(&self.settings.shortcuts);
                        }
                        if key == "block_autoplay" || key == "spellcheck" {
                            self.tools.no_autoplay = self.settings.block_autoplay;
                            self.tools.spellcheck = self.settings.spellcheck;
                            self.refresh_page_tools();
                        }
                        self.dirty_state = true;
                        json!({ "key": key, "ok": true })
                    }
                    Err(error) => json!({ "key": key, "ok": false, "error": error }),
                };
                self.reply_internal(space, tab, "settingsSaved", &reply);
                if reply["ok"] == true {
                    self.refresh_settings_pages();
                }
            }
            "site-set" | "site-default" | "site-forget" => {
                let reply = match self.on_site_command(&msg) {
                    Ok(()) => json!({ "key": "site_perms", "ok": true }),
                    Err(error) => json!({ "key": "site_perms", "ok": false, "error": error }),
                };
                self.reply_internal(space, tab, "settingsSaved", &reply);
            }
            cmd @ ("profile-add" | "profile-open" | "profile-remove") => {
                let name = msg["name"].as_str().unwrap_or("").to_string();
                let result = match cmd {
                    "profile-add" => self.add_profile(&name),
                    "profile-open" => self.open_profile(&name),
                    _ => self.remove_profile(&name),
                };
                let reply = match result {
                    Ok(()) => json!({ "key": "profiles", "ok": true }),
                    Err(error) => json!({ "key": "profiles", "ok": false, "error": error }),
                };
                self.reply_internal(space, tab, "settingsSaved", &reply);
            }
            cmd @ ("app-open" | "app-rename" | "app-shortcut" | "app-remove") => {
                let reply = match self.on_app_setting(cmd, &msg) {
                    Ok(()) => json!({ "key": "apps", "ok": true }),
                    Err(error) => json!({ "key": "apps", "ok": false, "error": error }),
                };
                self.reply_internal(space, tab, "settingsSaved", &reply);
            }
            "space-add" => {
                if let Some(name) = msg["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
                    self.add_space(name);
                    self.refresh_settings_pages();
                }
            }
            "space-rename" => {
                let name = msg["name"].as_str().map(str::trim).unwrap_or("");
                if let (Some(i), false) = (msg["index"].as_u64(), name.is_empty()) {
                    if let Some(s) = self.spaces.get_mut(i as usize) {
                        s.name = name.to_string();
                        self.dirty_session = true;
                        self.dirty_state = true;
                        self.refresh_settings_pages();
                    }
                }
            }
            "space-remove" => {
                if let Some(i) = msg["index"].as_u64().map(|i| i as usize) {
                    self.remove_space(i);
                    self.refresh_settings_pages();
                }
            }
            "history-list" => {
                let query = msg["query"].as_str().unwrap_or("");
                let offset = msg["offset"].as_u64().unwrap_or(0) as usize;
                let (entries, total) = self.history.list(query, offset, 200);
                let entries: Vec<Value> = entries
                    .iter()
                    .map(|e| json!({ "url": e.url, "title": e.title, "visits": e.visits, "last_visit": e.last_visit }))
                    .collect();
                let reply = json!({ "query": query, "offset": offset, "total": total, "entries": entries });
                self.reply_internal(space, tab, "history", &reply);
            }
            "history-remove" => {
                let urls: Vec<String> = msg["urls"].as_array().map(|a| a.iter().filter_map(|u| u.as_str().map(String::from)).collect()).unwrap_or_default();
                if self.history.remove(&urls) > 0 {
                    self.dirty_history = true;
                }
                self.reply_internal(space, tab, "historyRemoved", &json!(urls));
            }
            "clear-data" => {
                let reply = self.on_clear_data(&msg).unwrap_or_else(|e| json!({ "ok": false, "error": e }));
                self.reply_internal(space, tab, "clearDone", &reply);
            }
            "import-scan" => {
                let scan = self.import_scan(&crate::import::roots());
                self.reply_internal(space, tab, "importScan", &scan);
            }
            "import-run" => {
                let id = msg["id"].as_str().map(String::from);
                self.import_run(&crate::import::roots(), id.as_deref(), crate::bookmarks::Asker::Page(requester));
            }
            "ext-install" => {
                if let Some(input) = msg["input"].as_str() {
                    self.ext_install(requester, input);
                }
            }
            "ext-confirm" => {
                if let (Some(id), Some(accept)) = (msg["id"].as_str(), msg["accept"].as_bool()) {
                    self.ext_confirm(id, accept);
                }
            }
            "ext-toggle" => {
                if let (Some(id), Some(enabled)) = (msg["id"].as_str(), msg["enabled"].as_bool()) {
                    self.ext_set_enabled(id, enabled);
                }
            }
            "ext-pin" => {
                if let (Some(id), Some(pinned)) = (msg["id"].as_str(), msg["pinned"].as_bool()) {
                    self.ext_set_pinned(id, pinned);
                }
            }
            "ext-remove" => {
                if let Some(id) = msg["id"].as_str() {
                    self.ext_remove(id);
                }
            }
            "ext-options" => {
                if let Some(id) = msg["id"].as_str() {
                    self.ext_options(id);
                }
            }
            "ext-update-check" => {
                self.ext_check_updates();
                self.reply_internal(space, tab, "extUpdates", &json!({ "updated": [] }));
            }
            "open-url" => {
                if let Some(u) = msg["url"].as_str() {
                    if let Ok(t) = url::resolve(u, &self.settings.search_url, &self.settings.site_search) {
                        self.new_tab(t.url(), true);
                    }
                }
            }
            "open-data-folder" => crate::win::open_path(&self.paths.root),
            "default-browser" => self.make_default_browser(),
            "cert-proceed" => {
                if let (Some(host), Some(target)) = (msg["host"].as_str(), msg["url"].as_str()) {
                    self.cert_hosts.lock().unwrap().insert(host.to_string());
                    self.navigate_tab(tab, target);
                }
            }
            "back" => self.go(true),
            "curtain-add" | "curtain-remove" | "curtain-clear" | "dusk-set" => self.on_page_tools(&msg),
            _ => {}
        }
    }

    pub fn remove_space(&mut self, index: usize) {
        if self.spaces.len() < 2 || index >= self.spaces.len() {
            return;
        }
        let space_id = self.spaces[index].id;
        let ids: Vec<TabId> = self.window_spaces().into_iter().filter(|(id, ..)| *id == space_id).flat_map(|(_, tabs, _)| tabs.tabs.iter().map(|t| t.id)).collect();
        self.pending_permissions.retain(|p| !ids.contains(&p.tab));
        // Parked windows drop their pages of the space now, and their space indexes move up.
        let remaining = self.spaces.len() - 1;
        let mut show_again = Vec::new();
        for (k, w) in self.parked.iter_mut().enumerate() {
            w.spaces.remove(&space_id);
            if w.active_space == index {
                w.active_space = index.min(remaining - 1);
                show_again.push(k);
            } else if index < w.active_space {
                w.active_space -= 1;
            }
        }
        let removed_active = index == self.active_space;
        let removed = self.spaces.remove(index);
        self.mark_space_removed(&removed.data_key);
        if removed_active {
            self.active_space = index.min(self.spaces.len() - 1);
            self.show_active_space();
        } else if index < self.active_space {
            self.active_space -= 1;
        }
        for k in show_again {
            self.with_window(k, |a| a.show_active_space());
        }
        self.refresh_prompt();
        self.dirty_session = true;
        self.dirty_state = true;
    }

    fn show_active_space(&mut self) {
        let si = self.active_space;
        if self.spaces[si].tabs.tabs.is_empty() {
            self.new_tab(url::NEW_TAB, true);
        } else if let Some(id) = self.spaces[si].tabs.active.or_else(|| self.spaces[si].tabs.tabs.first().map(|t| t.id)) {
            let now = sprig_core::now_secs();
            self.spaces[si].tabs.activate(id, now);
            self.show_tab(id);
        }
    }
}
