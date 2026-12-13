//! Clear browsing data (Settings > Privacy). Sprig's own history and download list are cleared at
//! once. What WebView2 keeps lives in each space's profile: spaces with a page open are cleared now,
//! the others when they next start (`clear-pending.json`), before their pages are reloaded.
//!
//! Also deletes the folders of removed spaces at startup, so a new space never inherits the
//! cookies of an old one.

use crate::app::{App, UserEvent};
use serde_json::{json, Value};
use sprig_core::clear::{self, Kinds, Request};
use sprig_core::paths::Paths;

/// Written into a removed space's folder. The folder is still open while that space's browser
/// process shuts down, so it is deleted at the next start instead.
const REMOVED_MARK: &str = ".sprig-removed";

impl App {
    /// `msg`: `{ range: "hour" | "day" | "week" | "month" | "all", kinds: { history, downloads, ... } }`.
    pub fn on_clear_data(&mut self, msg: &Value) -> Result<Value, String> {
        let kinds: Kinds = serde_json::from_value(msg["kinds"].clone()).map_err(|e| format!("bad kinds: {e}"))?;
        if !kinds.any() {
            return Err("Nothing was selected.".into());
        }
        let now = sprig_core::now_secs();
        let since = clear::since(msg["range"].as_str().unwrap_or(""), now)?;
        let mut removed_pages = 0;
        if kinds.history {
            removed_pages = self.history.remove_since(since);
            self.dirty_history = true;
        }
        if kinds.downloads {
            let start = since.unwrap_or(0);
            self.downloads.retain(|d| d.state == "progress" || d.started < start);
            self.dirty_state = true;
        }
        let req = Request { kinds, since, until: now };
        let (mut now_count, mut later) = (0, 0);
        for si in 0..self.spaces.len() {
            if self.profile_view(si).is_none() {
                self.clear_pending.add(&self.spaces[si].data_key, req);
                later += 1;
            } else {
                self.clear_space(si, req, false);
                now_count += 1;
            }
        }
        if later > 0 {
            self.save_clear_pending();
        }
        Ok(json!({ "ok": true, "pages": removed_pages, "spaces_now": now_count, "spaces_later": later }))
    }

    /// Runs a waiting clear for space `si`; called once its first WebView exists.
    pub fn run_pending_clear(&mut self, si: usize) {
        let Some(req) = self.clear_pending.take(&self.spaces[si].data_key) else { return };
        self.save_clear_pending();
        self.clear_space(si, req, true);
    }

    /// Clears `req` in the profile of space `si`. With `reload`, its pages reload afterwards: they
    /// started before the clear and may still hold what was cleared.
    fn clear_space(&self, si: usize, req: Request, reload: bool) {
        let space = self.spaces[si].id;
        let Some(view) = self.profile_view(si) else { return };
        let proxy = self.proxy.clone();
        // "Cookies and other site data" already clears Cache Storage with everything else.
        let site_caches = if req.kinds.site_cache && !req.kinds.cookies {
            let dir = clear::cache_storage_dir(&self.paths.webview_data(&self.spaces[si].data_key));
            clear::cache_storage_keys(&dir, req.since)
        } else {
            Vec::new()
        };
        sprig_engine::browsing_data::clear(view, req, site_caches, move |result| {
            let _ = proxy.send_event(UserEvent::Cleared { space, reload, result });
        });
    }

    pub fn on_cleared(&mut self, space: u64, reload: bool, result: Result<(), String>) {
        let Some(si) = self.space_index(space) else { return };
        match result {
            Err(e) => crate::log(&format!("clear browsing data in space {}: {e}", self.spaces[si].name)),
            Ok(()) if reload => {
                for (_, _, views) in self.window_spaces().into_iter().filter(|(id, ..)| *id == space) {
                    for view in views.values() {
                        let _ = view.reload();
                    }
                }
            }
            Ok(()) => {}
        }
    }

    fn save_clear_pending(&self) {
        if let Err(e) = sprig_core::store::save(&self.paths.clear_pending(), &self.clear_pending) {
            crate::log(&format!("cannot save clear-pending.json: {e}"));
        }
    }

    /// Marks the folder of a space that is being removed; see [`delete_removed_spaces`].
    pub fn mark_space_removed(&mut self, data_key: &str) {
        self.clear_pending.take(data_key);
        self.save_clear_pending();
        let dir = self.paths.webview_data(data_key);
        if dir.is_dir() {
            let _ = std::fs::write(dir.join(REMOVED_MARK), b"");
        }
    }
}

/// Deletes the folders of spaces removed in an earlier run. Runs before any WebView starts.
pub fn delete_removed_spaces(paths: &Paths) {
    let Ok(entries) = std::fs::read_dir(paths.root.join("spaces")) else { return };
    for dir in entries.flatten().map(|e| e.path()).filter(|p| p.join(REMOVED_MARK).is_file()) {
        if let Err(e) = std::fs::remove_dir_all(&dir) {
            crate::log(&format!("cannot delete removed space folder {}: {e}", dir.display()));
        }
    }
}
