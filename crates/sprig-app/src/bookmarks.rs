//! Bookmarks live in each space's browser bookmark store, the one Bookmark Sidebar, Floccus and
//! every other extension use. Sprig reads that file for the address suggestions and the star in
//! the address field. It cannot write the file while the browser has it open, so it changes
//! bookmarks (the star, an import, or the list older Sprig kept itself) through a small built-in
//! extension: a hidden view loads the extension's page in the space's profile and calls
//! `chrome.bookmarks` from there.

use crate::app::{App, UserEvent};
use crate::page;
use serde_json::{json, Value};
use sprig_core::bookmarks::{Bookmark, Bookmarks};
use sprig_core::tabs::TabId;
use sprig_core::{import, store};
use sprig_engine::extensions;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use wry::WebView;

/// The helper's id, fixed by the `key` in its manifest.
pub const HELPER_ID: &str = "pbjcoghibgbihigpdinobgllbooeaflg";
const HELPER_FILES: [(&str, &str); 3] = [
    ("manifest.json", include_str!("../helper/manifest.json")),
    ("add.html", include_str!("../helper/add.html")),
    ("add.js", include_str!("../helper/add.js")),
];
/// A job whose helper has not answered by then is given up.
const JOB_TIMEOUT: Duration = Duration::from_secs(60);

/// Who waits for an import's answer.
pub enum Asker {
    /// The settings page tab, answered with `importDone`.
    Page(Option<(u64, TabId)>),
    /// The bench `import.run` verb.
    Bench(std::sync::mpsc::Sender<String>),
}

/// What to do once a space's store has the change.
pub enum After {
    /// Answer whoever started an import, with the history count it already has.
    Import { asker: Asker, id: Option<String>, history: usize, errors: Vec<String> },
    /// Part of moving `bookmarks.json` into every space; the file goes when all parts succeed.
    Migrate,
    /// The star: nothing waits for it.
    Mark,
}

/// What a job asks of the helper.
enum Op {
    /// Add these bookmarks, skipping addresses already bookmarked.
    Add(Vec<Bookmark>),
    /// Bookmark `url` under Other bookmarks (`on`), or remove every bookmark of it.
    Mark { url: String, title: String, on: bool },
}

struct Job {
    id: u64,
    /// Index of the space whose store gets the change.
    space: usize,
    op: Op,
    view: WebView,
    started: Instant,
    after: After,
}

#[derive(Default)]
pub struct BookmarkState {
    jobs: Vec<Job>,
    next: u64,
    migrate_failed: bool,
    /// The store last read for suggestions: its path, modified time and bookmarks.
    cache: Option<(PathBuf, Option<SystemTime>, Bookmarks)>,
}

/// Writes the helper extension where WebView2 can load it, leaving matching files untouched.
fn write_helper(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (name, text) in HELPER_FILES {
        let path = dir.join(name);
        if std::fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
            std::fs::write(&path, text)?;
        }
    }
    Ok(())
}

impl App {
    /// Adds `items` to the bookmark store of space `si`, then runs `after`.
    pub fn add_bookmarks(&mut self, si: usize, items: Vec<Bookmark>, after: After) {
        self.start_job(si, Op::Add(items), after);
    }

    /// Whether the active tab's page is bookmarked in the active space, or `None` when it is not
    /// a web page (only web addresses can be bookmarked here).
    pub fn active_bookmarked(&self) -> Option<bool> {
        let tab = self.active_tab().and_then(|id| self.space().tabs.get(id))?;
        if !(tab.url.starts_with("http://") || tab.url.starts_with("https://")) {
            return None;
        }
        Some(self.space_bookmarks().is_some_and(|b| b.items.iter().any(|m| m.url == tab.url)))
    }

    /// Bookmarks the active tab's page (`on`), or removes its bookmarks. The star changes at once;
    /// the store follows when the helper is done.
    pub fn mark_active(&mut self, on: bool) {
        if self.active_bookmarked().is_none_or(|now| now == on) {
            return;
        }
        let Some((url, title)) = self.active_tab().and_then(|id| self.space().tabs.get(id)).map(|t| (t.url.clone(), t.title.clone())) else { return };
        self.refresh_bookmark_cache();
        if let Some((_, _, marks)) = &mut self.bookmarks.cache {
            if on {
                marks.items.push(Bookmark { url: url.clone(), title: title.clone(), folder: String::new(), added: 0 });
            } else {
                marks.items.retain(|m| m.url != url);
            }
        }
        self.dirty_state = true;
        let si = self.active_space;
        self.start_job(si, Op::Mark { url, title, on }, After::Mark);
    }

    fn start_job(&mut self, si: usize, op: Op, after: After) {
        let dir = self.paths.helper_extension();
        if let Err(e) = write_helper(&dir) {
            return self.finish_job(after, 0, Some(format!("cannot write the bookmark helper: {e}")));
        }
        let job = self.bookmarks.next;
        self.bookmarks.next += 1;
        let data = self.paths.webview_data(&self.spaces[si].data_key);
        let Some(window) = &self.window else { return };
        let ctx = self.spaces[si].ctx.get_or_insert_with(|| page::SpaceContext::new(data, self.cdp.as_ref()));
        let view = match page::build_helper(window, ctx, self.proxy.clone(), job) {
            Ok(v) => v,
            Err(e) => return self.finish_job(after, 0, Some(format!("cannot start the bookmark helper: {e}"))),
        };
        let proxy = self.proxy.clone();
        extensions::add(&view, &dir, move |result| {
            let _ = proxy.send_event(UserEvent::HelperAdded { job, result: result.map(|_| ()) });
        });
        self.bookmarks.jobs.push(Job { id: job, space: si, op, view, started: Instant::now(), after });
    }

    /// The helper is in the profile (or already was): load its page.
    pub fn on_helper_added(&mut self, job: u64, result: Result<(), String>) {
        if let Err(e) = result {
            // Adding an extension that is already there can fail; its page still loads then.
            crate::log(&format!("bookmark helper: {e}"));
        }
        if let Some(j) = self.bookmarks.jobs.iter().find(|j| j.id == job) {
            let _ = j.view.load_url(&format!("chrome-extension://{HELPER_ID}/add.html"));
        }
    }

    pub fn on_helper(&mut self, job: u64, body: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        match msg["cmd"].as_str() {
            Some("bookmarks-ready") => {
                if let Some(j) = self.bookmarks.jobs.iter().find(|j| j.id == job) {
                    let call = match &j.op {
                        Op::Add(items) => {
                            let items: Vec<Value> = items.iter().map(|b| json!({ "url": b.url, "title": b.title, "folder": b.folder })).collect();
                            format!("window.sprigAdd({job}, {})", Value::Array(items))
                        }
                        Op::Mark { url, title, on } => format!("window.sprigMark({job}, {})", json!({ "url": url, "title": title, "on": on })),
                    };
                    let _ = j.view.evaluate_script(&call);
                }
            }
            Some("bookmarks-added") => {
                let Some(i) = self.bookmarks.jobs.iter().position(|j| j.id == job) else { return };
                let j = self.bookmarks.jobs.remove(i);
                // The browser writes its Bookmarks file a few seconds after a change, so the
                // helper sends the whole store. It stands in for the file until the file changes.
                if let Some(all) = msg["all"].as_array() {
                    let items = all
                        .iter()
                        .map(|b| Bookmark {
                            url: b["url"].as_str().unwrap_or_default().to_string(),
                            title: b["title"].as_str().unwrap_or_default().to_string(),
                            folder: b["folder"].as_str().unwrap_or_default().to_string(),
                            added: 0,
                        })
                        .collect();
                    let path = self.paths.bookmark_store(&self.spaces[j.space].data_key);
                    let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                    self.bookmarks.cache = Some((path, modified, Bookmarks { items }));
                    self.dirty_state = true;
                }
                let added = msg["added"].as_u64().unwrap_or(0) as usize;
                self.finish_job(j.after, added, msg["error"].as_str().map(String::from));
            }
            _ => {}
        }
    }

    /// Gives up on jobs whose helper never answered.
    pub fn expire_bookmark_jobs(&mut self) {
        while let Some(i) = self.bookmarks.jobs.iter().position(|j| j.started.elapsed() > JOB_TIMEOUT) {
            let j = self.bookmarks.jobs.remove(i);
            self.finish_job(j.after, 0, Some("the bookmark helper did not answer".into()));
        }
    }

    pub fn finish_job(&mut self, after: After, added: usize, error: Option<String>) {
        match after {
            After::Import { asker, id, history, mut errors } => {
                if let Some(e) = error {
                    errors.push(format!("Bookmarks were not imported: {e}"));
                }
                let reply = json!({
                    "id": id,
                    "bookmarks": added,
                    "history": history,
                    "message": import::summary(added, history),
                    "errors": errors,
                });
                self.answer_import(asker, &reply);
            }
            After::Migrate => {
                if let Some(e) = error {
                    crate::log(&format!("moving bookmarks.json into a space failed: {e}"));
                    self.bookmarks.migrate_failed = true;
                }
                let pending = self.bookmarks.jobs.iter().any(|j| matches!(j.after, After::Migrate));
                if !pending && !self.bookmarks.migrate_failed {
                    let _ = std::fs::remove_file(self.paths.old_bookmarks());
                }
            }
            After::Mark => {
                if let Some(e) = error {
                    crate::log(&format!("bookmark star: {e}"));
                    // The star showed the change already; show the store as it is again.
                    self.bookmarks.cache = None;
                    self.dirty_state = true;
                }
            }
        }
    }

    /// Moves the bookmarks older Sprig kept in `bookmarks.json` into every space's store, filed
    /// under "Imported". The file stays until every space has them, so a failure retries next start.
    pub fn migrate_old_bookmarks(&mut self) {
        let path = self.paths.old_bookmarks();
        if !path.is_file() {
            return;
        }
        let old: Bookmarks = store::load(&path);
        if old.items.is_empty() {
            let _ = std::fs::remove_file(&path);
            return;
        }
        let items: Vec<Bookmark> = old
            .items
            .into_iter()
            .map(|b| Bookmark { folder: if b.folder.is_empty() { "Imported".into() } else { format!("Imported/{}", b.folder) }, ..b })
            .collect();
        for si in 0..self.spaces.len() {
            self.add_bookmarks(si, items.clone(), After::Migrate);
        }
    }

    /// Re-reads the active space's bookmark store when it changed since the last read.
    pub fn refresh_bookmark_cache(&mut self) {
        let path = self.paths.bookmark_store(&self.space().data_key);
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if self.bookmarks.cache.as_ref().is_some_and(|(p, m, _)| *p == path && *m == modified) {
            return;
        }
        let marks = std::fs::read(&path).map(|b| Bookmarks::from_store(&b)).unwrap_or_default();
        self.bookmarks.cache = Some((path, modified, marks));
    }

    /// The active space's bookmarks as last read by `refresh_bookmark_cache`.
    pub fn space_bookmarks(&self) -> Option<&Bookmarks> {
        self.bookmarks.cache.as_ref().map(|(_, _, b)| b)
    }
}
