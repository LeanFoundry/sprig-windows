//! Import of bookmarks and history from Chromium-family browsers (Chrome, Edge, Brave, Vivaldi, Opera).
//!
//! Profiles are found under a [`Roots`] value, so tests point it at a fixture folder. Passwords are
//! not imported. The history database is locked by a running browser, so it is copied to a private
//! temporary folder and read there.

use crate::bookmarks::Bookmark;
use crate::history::{Entry, History, MAX_ENTRIES};
use crate::sqlite::Db;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Seconds between 1601-01-01 (Chromium's epoch) and 1970-01-01.
const EPOCH_GAP_SECS: i64 = 11_644_473_600;
/// Rows read from a history file before the most relevant `MAX_ENTRIES` are kept.
const HISTORY_ROW_LIMIT: u32 = 50_000;

#[derive(Debug, Clone)]
pub struct Roots {
    /// `%LOCALAPPDATA%`: Chrome, Edge, Brave, Vivaldi.
    pub local: PathBuf,
    /// `%APPDATA%`: Opera.
    pub roaming: PathBuf,
}

impl Roots {
    pub fn from_env() -> Roots {
        let var = |k: &str| std::env::var_os(k).map(PathBuf::from).unwrap_or_default();
        Roots { local: var("LOCALAPPDATA"), roaming: var("APPDATA") }
    }

    /// One folder standing in for both, as laid out by test fixtures.
    pub fn single(dir: &Path) -> Roots {
        Roots { local: dir.to_path_buf(), roaming: dir.to_path_buf() }
    }
}

enum Base {
    Local,
    Roaming,
}

struct Family {
    id: &'static str,
    name: &'static str,
    base: Base,
    path: &'static str,
    /// Opera keeps `Bookmarks` and `History` directly in its folder instead of one folder per profile.
    flat: bool,
}

const FAMILIES: [Family; 6] = [
    Family { id: "chrome", name: "Google Chrome", base: Base::Local, path: "Google/Chrome/User Data", flat: false },
    Family { id: "edge", name: "Microsoft Edge", base: Base::Local, path: "Microsoft/Edge/User Data", flat: false },
    Family { id: "brave", name: "Brave", base: Base::Local, path: "BraveSoftware/Brave-Browser/User Data", flat: false },
    Family { id: "vivaldi", name: "Vivaldi", base: Base::Local, path: "Vivaldi/User Data", flat: false },
    Family { id: "opera", name: "Opera", base: Base::Roaming, path: "Opera Software/Opera Stable", flat: true },
    Family { id: "opera-gx", name: "Opera GX", base: Base::Roaming, path: "Opera Software/Opera GX Stable", flat: true },
];

/// One browser profile that has something to import.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    /// `chrome:Default`, stable between scans.
    pub id: String,
    pub label: String,
    pub dir: PathBuf,
}

/// Finds profiles that contain a `Bookmarks` or a `History` file.
pub fn detect(roots: &Roots) -> Vec<Source> {
    let mut out = Vec::new();
    for f in &FAMILIES {
        let base = match f.base {
            Base::Local => &roots.local,
            Base::Roaming => &roots.roaming,
        };
        let dir = base.join(f.path);
        if f.flat {
            if has_data(&dir) {
                out.push(Source { id: format!("{}:.", f.id), label: f.name.to_string(), dir });
            }
            continue;
        }
        let names = profile_names(&dir);
        let mut profiles: Vec<String> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n == "Default" || n.starts_with("Profile "))
            .filter(|n| has_data(&dir.join(n)))
            .collect();
        profiles.sort_by_key(|n| (n != "Default", n.len(), n.clone()));
        for p in profiles {
            let label = match names.get(&p) {
                Some(shown) if p != "Default" => format!("{} ({shown})", f.name),
                None if p != "Default" => format!("{} ({p})", f.name),
                _ => f.name.to_string(),
            };
            out.push(Source { id: format!("{}:{p}", f.id), label, dir: dir.join(&p) });
        }
    }
    out
}

fn has_data(dir: &Path) -> bool {
    dir.join("Bookmarks").is_file() || dir.join("History").is_file()
}

/// Profile folder name to the name the user gave it, from `Local State`.
fn profile_names(user_data: &Path) -> std::collections::HashMap<String, String> {
    let Ok(bytes) = std::fs::read(user_data.join("Local State")) else { return Default::default() };
    let Ok(state) = serde_json::from_slice::<Value>(&bytes) else { return Default::default() };
    let Some(cache) = state["profile"]["info_cache"].as_object() else { return Default::default() };
    cache
        .iter()
        .filter_map(|(dir, info)| Some((dir.clone(), info["name"].as_str()?.trim().to_string())))
        .filter(|(_, name)| !name.is_empty())
        .collect()
}

/// What one profile holds.
#[derive(Debug, Default)]
pub struct Imported {
    pub bookmarks: Vec<Bookmark>,
    pub history: Vec<Entry>,
    /// Why history could not be read, when bookmarks still were.
    pub history_error: Option<String>,
}

/// Reads bookmarks and history of a profile. Nothing in the profile is modified.
pub fn read(source: &Source, now: u64) -> Imported {
    let bookmarks = std::fs::read(source.dir.join("Bookmarks")).map(|b| parse_bookmarks(&b)).unwrap_or_default();
    let history_file = source.dir.join("History");
    if !history_file.is_file() {
        return Imported { bookmarks, history: Vec::new(), history_error: None };
    }
    match read_history(&history_file, now) {
        Ok(history) => Imported { bookmarks, history, history_error: None },
        Err(e) => Imported { bookmarks, history: Vec::new(), history_error: Some(e) },
    }
}

/// Chromium time (microseconds since 1601) to Unix seconds. Unset or pre-1970 values give 0.
pub fn chromium_to_unix(micros: i64) -> u64 {
    if micros <= 0 {
        return 0;
    }
    (micros / 1_000_000 - EPOCH_GAP_SECS).max(0) as u64
}

fn is_web(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// Flattens the `roots` of a Chromium `Bookmarks` file. Each bookmark carries its folder path,
/// starting with the name of the root it sits in. Only web addresses are kept.
pub fn parse_bookmarks(json: &[u8]) -> Vec<Bookmark> {
    let Ok(doc) = serde_json::from_slice::<Value>(json) else { return Vec::new() };
    let Some(roots) = doc["roots"].as_object() else { return Vec::new() };
    let mut out = Vec::new();
    let known = ["bookmark_bar", "other", "synced"];
    let order = known.iter().copied().chain(roots.keys().map(String::as_str).filter(|k| !known.contains(k)));
    for key in order {
        if let Some(root) = roots.get(key).filter(|r| r.is_object()) {
            walk(root, "", &mut out);
        }
    }
    out
}

fn walk(node: &Value, parent: &str, out: &mut Vec<Bookmark>) {
    let name = node["name"].as_str().unwrap_or("").trim();
    match node["type"].as_str() {
        Some("url") => {
            let url = node["url"].as_str().unwrap_or("").trim();
            if is_web(url) {
                let added = node["date_added"].as_str().and_then(|s| s.parse::<i64>().ok()).or(node["date_added"].as_i64());
                out.push(Bookmark {
                    url: url.to_string(),
                    title: name.to_string(),
                    folder: parent.to_string(),
                    added: added.map(chromium_to_unix).unwrap_or(0),
                });
            }
        }
        _ => {
            let path = match (parent.is_empty(), name.is_empty()) {
                (_, true) => parent.to_string(),
                (true, false) => name.to_string(),
                (false, false) => format!("{parent}/{name}"),
            };
            for child in node["children"].as_array().into_iter().flatten() {
                walk(child, &path, out);
            }
        }
    }
}

/// A private temporary folder, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> std::io::Result<Scratch> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("sprig-import-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir)?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Reads the `urls` table of a Chromium `History` file from a copy, newest pages first, and keeps
/// the most relevant `MAX_ENTRIES`. A write-ahead log next to the file is copied with it.
pub fn read_history(file: &Path, now: u64) -> Result<Vec<Entry>, String> {
    let scratch = Scratch::new().map_err(|e| format!("cannot create a temporary folder: {e}"))?;
    let copy = scratch.0.join("History");
    std::fs::copy(file, &copy).map_err(|e| format!("cannot copy the history file: {e}"))?;
    let wal = file.with_file_name("History-wal");
    if wal.is_file() {
        std::fs::copy(&wal, scratch.0.join("History-wal")).map_err(|e| format!("cannot copy the history log: {e}"))?;
    }
    let db = Db::open_readonly(&copy)?;
    let mut entries = Vec::new();
    let sql = format!(
        "SELECT url, title, visit_count, last_visit_time FROM urls \
         WHERE hidden = 0 AND (url LIKE 'http://%' OR url LIKE 'https://%') \
         ORDER BY last_visit_time DESC LIMIT {HISTORY_ROW_LIMIT}"
    );
    db.query(&sql, |row| {
        entries.push(Entry {
            url: row.text(0),
            title: row.text(1),
            visits: row.int(2).clamp(1, u32::MAX as i64) as u32,
            last_visit: chromium_to_unix(row.int(3)),
        });
    })?;
    drop(db);
    let mut best = History::default();
    best.merge(entries, now);
    Ok(best.entries)
}

/// Bookmarks read from `label`'s profile, filed under the folder "Imported from <label>" with their
/// own folders below it, the way Chrome files an import.
pub fn filed(label: &str, bookmarks: Vec<Bookmark>) -> Vec<Bookmark> {
    let top = format!("Imported from {label}");
    bookmarks
        .into_iter()
        .map(|b| Bookmark { folder: if b.folder.is_empty() { top.clone() } else { format!("{top}/{}", b.folder) }, ..b })
        .collect()
}

/// "Imported 120 bookmarks and 3,400 history entries".
pub fn summary(bookmarks: usize, history: usize) -> String {
    let count = |n: usize, one: &str, many: &str| format!("{} {}", group(n), if n == 1 { one } else { many });
    match (bookmarks, history) {
        (0, 0) => "Nothing new to import".to_string(),
        (b, 0) => format!("Imported {}", count(b, "bookmark", "bookmarks")),
        (0, h) => format!("Imported {}", count(h, "history entry", "history entries")),
        (b, h) => format!("Imported {} and {}", count(b, "bookmark", "bookmarks"), count(h, "history entry", "history entries")),
    }
}

fn group(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The most history entries one import can add.
pub const fn history_cap() -> usize {
    MAX_ENTRIES
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A temporary folder that is removed at the end of the test.
    struct Fixture(PathBuf);

    impl Fixture {
        fn new(name: &str) -> Fixture {
            let dir = std::env::temp_dir().join(format!("sprig-import-test-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Fixture(dir)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Chromium time for a Unix second.
    fn chromium(unix: i64) -> i64 {
        (unix + EPOCH_GAP_SECS) * 1_000_000
    }

    const BOOKMARKS: &str = r#"{
      "checksum": "x",
      "roots": {
        "bookmark_bar": { "type": "folder", "name": "Bookmarks bar", "children": [
          { "type": "url", "name": "Rust", "url": "https://www.rust-lang.org/", "date_added": "13370000000000000" },
          { "type": "folder", "name": "Dev", "children": [
            { "type": "url", "name": "Docs", "url": "https://docs.rs/", "date_added": "0" },
            { "type": "folder", "name": "Deep", "children": [
              { "type": "url", "name": "Crates", "url": "https://crates.io/", "date_added": "13370000000000000" },
              { "type": "url", "name": "Bookmarklet", "url": "javascript:alert(1)" }
            ] }
          ] }
        ] },
        "other": { "type": "folder", "name": "Other bookmarks", "children": [
          { "type": "url", "name": "Dupe", "url": "https://docs.rs/", "date_added": "13370000000000000" },
          { "type": "url", "name": "Settings", "url": "chrome://settings" }
        ] },
        "synced": { "type": "folder", "name": "Mobile bookmarks", "children": [] },
        "sync_transaction_version": "4"
      },
      "version": 1
    }"#;

    #[test]
    fn chromium_time_converts_to_unix_seconds() {
        assert_eq!(chromium_to_unix(13_370_000_000_000_000), 1_725_526_400);
        assert_eq!(chromium_to_unix(EPOCH_GAP_SECS * 1_000_000), 0);
        assert_eq!(chromium_to_unix(EPOCH_GAP_SECS * 1_000_000 + 1_999_999), 1);
        assert_eq!(chromium_to_unix(0), 0);
        assert_eq!(chromium_to_unix(-5), 0);
        assert_eq!(chromium_to_unix(5_000_000), 0);
    }

    #[test]
    fn nested_folders_are_flattened_with_their_path() {
        let found = parse_bookmarks(BOOKMARKS.as_bytes());
        let got: Vec<(&str, &str, &str)> = found.iter().map(|b| (b.url.as_str(), b.title.as_str(), b.folder.as_str())).collect();
        assert_eq!(
            got,
            vec![
                ("https://www.rust-lang.org/", "Rust", "Bookmarks bar"),
                ("https://docs.rs/", "Docs", "Bookmarks bar/Dev"),
                ("https://crates.io/", "Crates", "Bookmarks bar/Dev/Deep"),
                ("https://docs.rs/", "Dupe", "Other bookmarks"),
            ]
        );
        assert_eq!(found[0].added, 1_725_526_400);
        assert_eq!(found[1].added, 0);
    }

    #[test]
    fn malformed_bookmark_files_yield_nothing() {
        assert!(parse_bookmarks(b"not json").is_empty());
        assert!(parse_bookmarks(b"{}").is_empty());
    }

    #[test]
    fn imported_bookmarks_keep_their_folders_under_one_import_folder() {
        let filed_all = filed("Chrome", parse_bookmarks(BOOKMARKS.as_bytes()));
        assert!(filed_all.iter().all(|b| b.folder.starts_with("Imported from Chrome/")), "{filed_all:?}");
        let top = Bookmark { url: "https://a.test/".into(), title: "A".into(), folder: String::new(), added: 0 };
        assert_eq!(filed("Edge", vec![top]).remove(0).folder, "Imported from Edge");
    }

    #[test]
    fn history_merge_keeps_the_larger_counts_and_never_double_counts() {
        let entry = |url: &str, visits: u32, last: u64| Entry { url: url.into(), title: String::new(), visits, last_visit: last };
        let mut h = History::default();
        h.record("https://a.test/", "A", 100);
        h.record("https://a.test/", "A", 200);
        let incoming = vec![entry("https://a.test/", 9, 150), entry("https://b.test/", 3, 50), entry("https://b.test/", 5, 80)];
        assert_eq!(h.merge(incoming.clone(), 300), 1);
        assert_eq!(h.merge(incoming, 300), 0);
        let a = h.entries.iter().find(|e| e.url == "https://a.test/").unwrap();
        assert_eq!((a.visits, a.last_visit, a.title.as_str()), (9, 200, "A"));
        let b = h.entries.iter().find(|e| e.url == "https://b.test/").unwrap();
        assert_eq!((b.visits, b.last_visit), (5, 80));
    }

    #[test]
    fn summary_reads_naturally() {
        assert_eq!(summary(120, 3400), "Imported 120 bookmarks and 3,400 history entries");
        assert_eq!(summary(1, 1), "Imported 1 bookmark and 1 history entry");
        assert_eq!(summary(2, 0), "Imported 2 bookmarks");
        assert_eq!(summary(0, 1_234_567), "Imported 1,234,567 history entries");
        assert_eq!(summary(0, 0), "Nothing new to import");
    }

    fn write_history(dir: &Path) -> Db {
        fs::create_dir_all(dir).unwrap();
        let db = Db::create(&dir.join("History")).unwrap();
        db.exec("create table urls(id integer primary key, url text, title text, visit_count integer, typed_count integer, last_visit_time integer, hidden integer)").unwrap();
        let rows = [
            ("https://example.com/a", "Example A", 4, chromium(1_725_000_000), 0),
            ("https://example.com/b", "Example B", 0, chromium(1_700_000_000), 0),
            ("http://plain.test/", "Plain", 2, chromium(1_600_000_000), 0),
            ("chrome://settings/", "Settings", 9, chromium(1_725_000_000), 0),
            ("https://hidden.test/", "Hidden", 3, chromium(1_725_000_000), 1),
            ("https://never.test/", "Never visited", 1, 0, 0),
        ];
        for (url, title, visits, time, hidden) in rows {
            db.exec(&format!("insert into urls(url, title, visit_count, typed_count, last_visit_time, hidden) values('{url}', '{title}', {visits}, 0, {time}, {hidden})")).unwrap();
        }
        db
    }

    #[test]
    fn history_comes_from_a_copy_and_converts_times() {
        let fx = Fixture::new("history");
        let dir = fx.0.join("Default");
        // The writer stays open, like a running browser.
        let _open = write_history(&dir);
        let before = fs::read(dir.join("History")).unwrap();
        let mut got = read_history(&dir.join("History"), 1_726_000_000).unwrap();
        got.sort_by(|a, b| a.url.cmp(&b.url));
        let summary: Vec<(&str, &str, u32, u64)> = got.iter().map(|e| (e.url.as_str(), e.title.as_str(), e.visits, e.last_visit)).collect();
        assert_eq!(
            summary,
            vec![
                ("http://plain.test/", "Plain", 2, 1_600_000_000),
                ("https://example.com/a", "Example A", 4, 1_725_000_000),
                ("https://example.com/b", "Example B", 1, 1_700_000_000),
                ("https://never.test/", "Never visited", 1, 0),
            ]
        );
        assert_eq!(fs::read(dir.join("History")).unwrap(), before, "the original file is left alone");
    }

    #[test]
    fn a_write_ahead_log_beside_the_history_is_read_too() {
        let fx = Fixture::new("wal");
        let dir = fx.0.join("Default");
        fs::create_dir_all(&dir).unwrap();
        let db = Db::create(&dir.join("History")).unwrap();
        db.exec("pragma journal_mode=wal; create table urls(id integer primary key, url text, title text, visit_count integer, typed_count integer, last_visit_time integer, hidden integer)").unwrap();
        db.exec(&format!("insert into urls(url, title, visit_count, typed_count, last_visit_time, hidden) values('https://wal.test/', 'Wal', 2, 0, {}, 0)", chromium(1_725_000_000))).unwrap();
        assert!(dir.join("History-wal").is_file(), "the row lives in the log until a checkpoint");
        let got = read_history(&dir.join("History"), 1_726_000_000).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].url, "https://wal.test/");
    }

    #[test]
    fn profiles_are_found_in_each_browser_with_their_names() {
        let fx = Fixture::new("detect");
        let root = &fx.0;
        let chrome = root.join("Google/Chrome/User Data");
        fs::create_dir_all(chrome.join("Default")).unwrap();
        fs::write(chrome.join("Default/Bookmarks"), BOOKMARKS).unwrap();
        fs::create_dir_all(chrome.join("Profile 2")).unwrap();
        fs::write(chrome.join("Profile 2/History"), b"").unwrap();
        fs::create_dir_all(chrome.join("Profile 1")).unwrap();
        fs::write(chrome.join("Profile 1/Bookmarks"), BOOKMARKS).unwrap();
        fs::create_dir_all(chrome.join("Profile 9")).unwrap(); // nothing to import
        fs::create_dir_all(chrome.join("Crashpad")).unwrap();
        fs::write(chrome.join("Local State"), r#"{"profile":{"info_cache":{"Profile 1":{"name":"Work"},"Default":{"name":"Person 1"}}}}"#).unwrap();
        let edge = root.join("Microsoft/Edge/User Data/Default");
        fs::create_dir_all(&edge).unwrap();
        fs::write(edge.join("Bookmarks"), BOOKMARKS).unwrap();
        let opera = root.join("Opera Software/Opera Stable");
        fs::create_dir_all(&opera).unwrap();
        fs::write(opera.join("Bookmarks"), BOOKMARKS).unwrap();

        let found: Vec<(String, String)> = detect(&Roots::single(root)).into_iter().map(|s| (s.id, s.label)).collect();
        let pairs: Vec<(&str, &str)> = found.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        assert_eq!(
            pairs,
            vec![
                ("chrome:Default", "Google Chrome"),
                ("chrome:Profile 1", "Google Chrome (Work)"),
                ("chrome:Profile 2", "Google Chrome (Profile 2)"),
                ("edge:Default", "Microsoft Edge"),
                ("opera:.", "Opera"),
            ]
        );
        assert!(detect(&Roots::single(&root.join("nothing"))).is_empty());
    }

    #[test]
    fn a_profile_reads_bookmarks_and_history_together() {
        let fx = Fixture::new("read");
        let dir = fx.0.join("Google/Chrome/User Data/Default");
        let _open = write_history(&dir);
        fs::write(dir.join("Bookmarks"), BOOKMARKS).unwrap();
        let source = detect(&Roots::single(&fx.0)).remove(0);
        let imported = read(&source, 1_726_000_000);
        assert_eq!((imported.bookmarks.len(), imported.history.len()), (4, 4));
        assert!(imported.history_error.is_none());
    }

    #[test]
    fn an_unreadable_history_still_gives_the_bookmarks() {
        let fx = Fixture::new("badhistory");
        let dir = fx.0.join("Google/Chrome/User Data/Default");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Bookmarks"), BOOKMARKS).unwrap();
        fs::write(dir.join("History"), b"this is not a database at all, only text").unwrap();
        let source = detect(&Roots::single(&fx.0)).remove(0);
        let imported = read(&source, 0);
        assert_eq!(imported.bookmarks.len(), 4);
        assert!(imported.history.is_empty());
        assert!(imported.history_error.is_some());
    }
}
