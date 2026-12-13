//! Import from other browsers: the glue between `sprig_core::import`, the stores and the settings page.
//! History goes into Sprig's history at once. Bookmarks go into the active space's browser bookmark
//! store through the helper extension (bookmarks.rs), so the answer comes when that is done.

use crate::app::App;
use crate::bookmarks::{After, Asker};
use serde_json::{json, Value};
use sprig_core::bookmarks::Bookmark;
use sprig_core::import::{self, Roots};
use sprig_core::{now_secs, store};

/// Where to look for browsers. A test world (`SPRIG_PROBE`) may point `SPRIG_IMPORT_ROOT` at a
/// fixture folder so the settings page never reads the real profiles of the machine.
pub fn roots() -> Roots {
    match (std::env::var_os("SPRIG_PROBE"), std::env::var_os("SPRIG_IMPORT_ROOT")) {
        (Some(_), Some(dir)) => Roots::single(std::path::Path::new(&dir)),
        _ => Roots::from_env(),
    }
}

impl App {
    /// Profiles with their counts, for the Import block of the settings page.
    pub fn import_scan(&self, roots: &Roots) -> Value {
        let now = now_secs();
        let sources: Vec<Value> = import::detect(roots)
            .iter()
            .map(|s| {
                let found = import::read(s, now);
                json!({
                    "id": s.id, "label": s.label,
                    "bookmarks": found.bookmarks.len(), "history": found.history.len(),
                    "error": found.history_error,
                })
            })
            .collect();
        json!({ "sources": sources, "history_cap": import::history_cap() })
    }

    /// Imports one profile by id, or every profile when `id` is `None`, and answers `asker`.
    pub fn import_run(&mut self, roots: &Roots, id: Option<&str>, asker: Asker) {
        let now = now_secs();
        let mut added_history = 0;
        let mut bookmarks: Vec<Bookmark> = Vec::new();
        let mut errors: Vec<String> = Vec::new();
        let mut matched = 0;
        for source in import::detect(roots).iter().filter(|s| id.is_none_or(|id| s.id == id)) {
            matched += 1;
            let imported = import::read(source, now);
            if let Some(e) = &imported.history_error {
                errors.push(format!("{}: history was skipped. {e}", source.label));
            }
            added_history += self.history.merge(imported.history, now);
            bookmarks.extend(import::filed(&source.label, imported.bookmarks));
        }
        if matched == 0 {
            errors.push("That browser profile was not found.".to_string());
        }
        if added_history > 0 {
            let _ = store::save(&self.paths.history(), &self.history);
        }
        let after = After::Import { asker, id: id.map(String::from), history: added_history, errors };
        if bookmarks.is_empty() {
            self.finish_job(after, 0, None);
        } else {
            self.add_bookmarks(self.active_space, bookmarks, after);
        }
    }

    pub fn answer_import(&self, asker: Asker, reply: &Value) {
        match asker {
            Asker::Page(Some((space, tab))) => self.reply_internal(space, tab, "importDone", reply),
            Asker::Page(None) => {}
            Asker::Bench(tx) => {
                let _ = tx.send(json!({ "ok": true, "result": reply }).to_string());
            }
        }
    }
}
