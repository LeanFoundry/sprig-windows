//! Clear browsing data: what to clear, over which time range, and the requests still waiting for a
//! space whose browser process was not running when the user asked.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The boxes in Clear browsing data.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kinds {
    /// Sprig's history and the history WebView2 keeps.
    pub history: bool,
    /// The downloads panel list and WebView2's download history.
    pub downloads: bool,
    /// Cookies, site storage, Cache Storage and service workers.
    pub cookies: bool,
    /// Cached images and files (the HTTP disk cache).
    pub cache: bool,
    /// Saved form entries and passwords.
    pub autofill: bool,
    /// Cache Storage and service workers alone, so sites keep their cookies and storage and the
    /// user stays signed in. Implied by `cookies`.
    pub site_cache: bool,
}

impl Kinds {
    pub fn any(self) -> bool {
        self.history || self.downloads || self.cookies || self.cache || self.autofill || self.site_cache
    }

    /// Adds `other`; used when two requests for the same space are merged.
    pub fn union(self, other: Kinds) -> Kinds {
        Kinds {
            history: self.history || other.history,
            downloads: self.downloads || other.downloads,
            cookies: self.cookies || other.cookies,
            cache: self.cache || other.cache,
            autofill: self.autofill || other.autofill,
            site_cache: self.site_cache || other.site_cache,
        }
    }
}

/// The time range choices, as in Chrome.
pub const RANGES: &[(&str, Option<u64>)] =
    &[("hour", Some(3_600)), ("day", Some(86_400)), ("week", Some(7 * 86_400)), ("month", Some(28 * 86_400)), ("all", None)];

/// The start of `range` at `now` (Unix seconds), `None` for all time. An unknown range is an error,
/// so a typo never turns into "all time".
pub fn since(range: &str, now: u64) -> Result<Option<u64>, String> {
    RANGES
        .iter()
        .find(|(name, _)| *name == range)
        .map(|(_, span)| span.map(|s| now.saturating_sub(s)))
        .ok_or_else(|| format!("unknown time range `{range}`"))
}

/// One clear of a space's WebView2 profile, possibly waiting for that space to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub kinds: Kinds,
    /// Unix seconds; `None` is all time.
    pub since: Option<u64>,
    /// When the user asked, in Unix seconds. A waiting "last hour" clears the hour before this, not
    /// everything up to the day the space next starts.
    pub until: u64,
}

impl Request {
    /// One request that covers both: every kind of either, from the earlier start to the later end.
    pub fn merge(self, other: Request) -> Request {
        let since = match (self.since, other.since) {
            (Some(a), Some(b)) => Some(a.min(b)),
            _ => None,
        };
        Request { kinds: self.kinds.union(other.kinds), since, until: self.until.max(other.until) }
    }
}

/// `clear-pending.json`: requests by space data folder name, run when that space next starts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pending {
    pub spaces: BTreeMap<String, Request>,
}

impl Pending {
    pub fn add(&mut self, space: &str, req: Request) {
        let merged = match self.spaces.get(space) {
            Some(old) => old.merge(req),
            None => req,
        };
        self.spaces.insert(space.to_string(), merged);
    }

    pub fn take(&mut self, space: &str) -> Option<Request> {
        self.spaces.remove(space)
    }
}

/// The Cache Storage folder of a space's WebView2 data folder (`Paths::webview_data`).
pub fn cache_storage_dir(webview_data: &Path) -> PathBuf {
    webview_data.join("EBWebView").join("Default").join("Service Worker").join("CacheStorage")
}

/// The storage keys (in Chromium's serialized form, e.g. `https://web.whatsapp.com/`) of web sites that keep
/// Cache Storage under `dir`, for those written at or after `since` (Unix seconds; `None` is all).
/// Each origin has one folder whose `index.txt` is a `CacheStorageIndex` protobuf: field 2 is the
/// origin, field 3 the storage key.
pub fn cache_storage_keys(dir: &Path, since: Option<u64>) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut keys = Vec::new();
    for folder in entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        let Ok(index) = std::fs::read(folder.join("index.txt")) else { continue };
        if let Some(start) = since {
            if newest_write(&folder) < start {
                continue;
            }
        }
        // Only web sites: an extension's service worker is its background page.
        if let Some(key) = index_storage_key(&index).filter(|k| k.starts_with("https://") || k.starts_with("http://")) {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys.sort();
    keys
}

/// Unix seconds of the newest write to `folder` or the entries directly in it. A new cache entry
/// changes the mtime of its cache's folder.
fn newest_write(folder: &Path) -> u64 {
    let secs = |p: &Path| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs())
    };
    let inner = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| secs(&e.path())).max().unwrap_or(0);
    inner.max(secs(folder))
}

/// The storage key (field 3), or else the origin (field 2), of a `CacheStorageIndex` message.
fn index_storage_key(buf: &[u8]) -> Option<String> {
    fn varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = *buf.get(*pos)?;
            *pos += 1;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    let (mut pos, mut origin, mut key) = (0, None, None);
    while pos < buf.len() {
        let tag = varint(buf, &mut pos)?;
        match tag & 7 {
            0 => {
                varint(buf, &mut pos)?;
            }
            1 => pos += 8,
            5 => pos += 4,
            2 => {
                let len = usize::try_from(varint(buf, &mut pos)?).ok()?;
                let bytes = buf.get(pos..pos.checked_add(len)?)?;
                pos += len;
                let text = || String::from_utf8(bytes.to_vec()).ok().filter(|s| !s.is_empty());
                match tag >> 3 {
                    2 => origin = text(),
                    3 => key = text(),
                    _ => {}
                }
            }
            _ => return None,
        }
    }
    key.or(origin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_count_back_from_now_and_unknown_ranges_are_refused() {
        assert_eq!(since("hour", 10_000), Ok(Some(6_400)));
        assert_eq!(since("month", 10_000), Ok(Some(0)), "a range longer than the clock starts at zero");
        assert_eq!(since("all", 10_000), Ok(None));
        assert!(since("forever", 10_000).is_err());
    }

    #[test]
    fn waiting_requests_for_one_space_merge_to_the_wider_one() {
        let cookies = Kinds { cookies: true, ..Kinds::default() };
        let cache = Kinds { cache: true, ..Kinds::default() };
        let mut p = Pending::default();
        p.add("Work", Request { kinds: cookies, since: Some(500), until: 900 });
        p.add("Work", Request { kinds: cache, since: Some(100), until: 400 });
        assert_eq!(p.take("Work"), Some(Request { kinds: cookies.union(cache), since: Some(100), until: 900 }));
        p.add("Work", Request { kinds: cache, since: Some(100), until: 400 });
        p.add("Work", Request { kinds: cache, since: None, until: 400 });
        assert_eq!(p.take("Work").unwrap().since, None, "all time wins");
        assert_eq!(p.take("Work"), None);
    }

    fn field(n: u8, text: &str) -> Vec<u8> {
        let mut v = vec![(n << 3) | 2, text.len() as u8];
        v.extend_from_slice(text.as_bytes());
        v
    }

    #[test]
    fn index_files_give_the_storage_key_or_else_the_origin() {
        // A cache entry (field 1, holding nested fields), then origin, storage key and two varints.
        let mut buf = vec![0x0a, 0x04, 0x0a, 0x02, b'a', b'b'];
        buf.extend(field(2, "https://web.whatsapp.com/"));
        buf.extend(field(3, "https://web.whatsapp.com/"));
        buf.extend([0x20, 0x0b, 0x28, 0x01]);
        assert_eq!(index_storage_key(&buf).as_deref(), Some("https://web.whatsapp.com/"));
        assert_eq!(index_storage_key(&field(2, "https://a.example/")).as_deref(), Some("https://a.example/"));
        assert_eq!(index_storage_key(&[0x12, 0x40, b'x']), None, "a truncated file names no site");
    }

    #[test]
    fn cache_storage_keys_lists_each_site_folder_once() {
        let dir = std::env::temp_dir().join(format!("sprig-cache-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (folder, key) in [("aa", "https://b.example/"), ("bb", "https://a.example/"), ("cc", "https://a.example/")] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            std::fs::write(dir.join(folder).join("index.txt"), field(3, key)).unwrap();
        }
        std::fs::create_dir_all(dir.join("ext")).unwrap();
        std::fs::write(dir.join("ext").join("index.txt"), field(3, "chrome-extension://abc/")).unwrap();
        std::fs::create_dir_all(dir.join("no-index")).unwrap();
        assert_eq!(cache_storage_keys(&dir, None), vec!["https://a.example/", "https://b.example/"]);
        assert_eq!(cache_storage_keys(&dir, Some(u64::MAX)), Vec::<String>::new(), "nothing was written in the range");
        assert!(cache_storage_keys(&dir.join("missing"), None).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
