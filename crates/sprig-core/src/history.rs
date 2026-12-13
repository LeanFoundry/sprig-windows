//! Visited pages and address suggestions.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Most addresses the history keeps; the least relevant are dropped first.
pub const MAX_ENTRIES: usize = 5000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub url: String,
    pub title: String,
    pub visits: u32,
    pub last_visit: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct History {
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Suggestion {
    pub url: String,
    pub title: String,
    /// `history` or `tab`.
    pub kind: &'static str,
}

impl History {
    pub fn record(&mut self, url: &str, title: &str, now: u64) {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        match self.entries.iter_mut().find(|e| e.url == url) {
            Some(e) => {
                e.visits += 1;
                e.last_visit = now;
                if !title.is_empty() {
                    e.title = title.to_string();
                }
            }
            None => {
                self.entries.push(Entry { url: url.to_string(), title: title.to_string(), visits: 1, last_visit: now });
                if self.entries.len() > MAX_ENTRIES {
                    self.evict(now);
                }
            }
        }
    }

    pub fn set_title(&mut self, url: &str, title: &str) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.url == url) {
            e.title = title.to_string();
        }
    }

    /// Removes the addresses last visited at or after `since` (Unix seconds); `None` removes all.
    /// Returns how many were removed.
    pub fn remove_since(&mut self, since: Option<u64>) -> usize {
        let before = self.entries.len();
        match since {
            None => self.entries.clear(),
            Some(start) => self.entries.retain(|e| e.last_visit < start),
        }
        before - self.entries.len()
    }

    /// The history page: entries whose address or title contains every word of `query`, latest
    /// visit first, `limit` of them starting at `offset`, and how many match in total.
    pub fn list(&self, query: &str, offset: usize, limit: usize) -> (Vec<&Entry>, usize) {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut hits: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| {
                let hay = format!("{} {}", e.url, e.title).to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .collect();
        hits.sort_by(|a, b| b.last_visit.cmp(&a.last_visit).then_with(|| a.url.cmp(&b.url)));
        let total = hits.len();
        (hits.into_iter().skip(offset).take(limit).collect(), total)
    }

    /// Removes the given addresses. Returns how many were removed.
    pub fn remove(&mut self, urls: &[String]) -> usize {
        let gone: HashSet<&str> = urls.iter().map(String::as_str).collect();
        let before = self.entries.len();
        self.entries.retain(|e| !gone.contains(e.url.as_str()));
        before - self.entries.len()
    }

    /// Adds pages from another browser. A known address keeps the larger visit count and the later
    /// visit, so importing the same profile twice changes nothing. Returns how many new addresses
    /// are in the history afterwards.
    pub fn merge(&mut self, incoming: Vec<Entry>, now: u64) -> usize {
        let mut index: HashMap<String, usize> = self.entries.iter().enumerate().map(|(i, e)| (e.url.clone(), i)).collect();
        let mut fresh: HashSet<String> = HashSet::new();
        for e in incoming {
            match index.get(&e.url) {
                Some(&i) => {
                    let known = &mut self.entries[i];
                    known.visits = known.visits.max(e.visits);
                    known.last_visit = known.last_visit.max(e.last_visit);
                    if known.title.is_empty() {
                        known.title = e.title;
                    }
                }
                None => {
                    index.insert(e.url.clone(), self.entries.len());
                    fresh.insert(e.url.clone());
                    self.entries.push(e);
                }
            }
        }
        if self.entries.len() > MAX_ENTRIES {
            self.evict(now);
        }
        self.entries.iter().filter(|e| fresh.contains(&e.url)).count()
    }

    fn evict(&mut self, now: u64) {
        self.entries.sort_by(|a, b| score(b, now).total_cmp(&score(a, now)));
        self.entries.truncate(MAX_ENTRIES);
    }

    /// Open tabs first, then history ordered by how often and how recently a page was visited.
    pub fn suggest(&self, query: &str, open_tabs: &[(String, String)], limit: usize, now: u64) -> Vec<Suggestion> {
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let matches = |url: &str, title: &str| {
            let hay = format!("{} {}", url.to_lowercase(), title.to_lowercase());
            words.iter().all(|w| hay.contains(w))
        };
        let mut out: Vec<Suggestion> = open_tabs
            .iter()
            .filter(|(u, t)| matches(u, t))
            .map(|(u, t)| Suggestion { url: u.clone(), title: t.clone(), kind: "tab" })
            .collect();
        let mut hist: Vec<&Entry> = self.entries.iter().filter(|e| matches(&e.url, &e.title)).collect();
        hist.sort_by(|a, b| {
            let (sa, sb) = (score(a, now) + prefix_bonus(a, &words[0]), score(b, now) + prefix_bonus(b, &words[0]));
            sb.total_cmp(&sa)
        });
        for e in hist {
            if out.len() >= limit {
                break;
            }
            if !out.iter().any(|s| s.url == e.url) {
                out.push(Suggestion { url: e.url.clone(), title: e.title.clone(), kind: "history" });
            }
        }
        out.truncate(limit);
        out
    }
}

/// Visits weigh more than age; a page unseen for a month keeps a quarter of its weight.
fn score(e: &Entry, now: u64) -> f64 {
    let days = now.saturating_sub(e.last_visit) as f64 / 86_400.0;
    (e.visits as f64).ln_1p() * 0.5f64.powf(days / 14.0)
}

fn prefix_bonus(e: &Entry, first_word: &str) -> f64 {
    let host = crate::url::host(&e.url).unwrap_or_default();
    if host.starts_with(first_word) { 1.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400;

    #[test]
    fn clearing_a_range_keeps_addresses_last_visited_before_it() {
        let mut h = History::default();
        h.record("https://old.test/", "Old", DAY);
        h.record("https://new.test/", "New", 10 * DAY);
        h.record("https://both.test/", "Both", DAY);
        h.record("https://both.test/", "Both", 10 * DAY);
        assert_eq!(h.remove_since(Some(5 * DAY)), 2, "an address visited inside the range goes, even if also visited before");
        assert_eq!(h.entries.iter().map(|e| e.url.as_str()).collect::<Vec<_>>(), ["https://old.test/"]);
        assert_eq!(h.remove_since(None), 1);
    }

    #[test]
    fn recent_frequent_pages_rank_first() {
        let mut h = History::default();
        let now = 100 * DAY;
        h.record("https://old.example/a", "Example old", now - 60 * DAY);
        for _ in 0..5 {
            h.record("https://new.example/a", "Example new", now - DAY);
        }
        let s = h.suggest("example", &[], 5, now);
        assert_eq!(s[0].url, "https://new.example/a");
    }

    #[test]
    fn open_tabs_come_before_history_without_duplicates() {
        let mut h = History::default();
        h.record("https://a.test/", "Alpha", 10);
        h.record("https://b.test/", "Alpha two", 10);
        let tabs = vec![("https://b.test/".to_string(), "Alpha two".to_string())];
        let s = h.suggest("alpha", &tabs, 5, 10);
        assert_eq!(s.iter().map(|x| (x.url.as_str(), x.kind)).collect::<Vec<_>>(), vec![("https://b.test/", "tab"), ("https://a.test/", "history")]);
    }

    #[test]
    fn internal_and_extension_pages_are_not_recorded() {
        let mut h = History::default();
        h.record("sprig://settings", "Settings", 1);
        h.record("chrome-extension://abc/popup.html", "x", 1);
        assert!(h.entries.is_empty());
    }

    #[test]
    fn every_query_word_must_match() {
        let mut h = History::default();
        h.record("https://rust-lang.org/", "Rust language", 1);
        assert!(h.suggest("rust python", &[], 5, 1).is_empty());
        assert_eq!(h.suggest("rust lang", &[], 5, 1).len(), 1);
    }

    #[test]
    fn history_page_lists_matches_latest_first_in_pages() {
        let mut h = History::default();
        for (i, u) in ["https://a.test/", "https://b.test/", "https://c.test/", "https://other.test/"].iter().enumerate() {
            h.record(u, "Page", i as u64 + 1);
        }
        h.record("https://a.test/", "Page", 9);
        let (page, total) = h.list(".test page", 0, 2);
        assert_eq!(total, 4);
        assert_eq!(page.iter().map(|e| e.url.as_str()).collect::<Vec<_>>(), ["https://a.test/", "https://other.test/"], "a revisit moves a page to the top");
        let (rest, _) = h.list(".test page", 2, 2);
        assert_eq!(rest.iter().map(|e| e.url.as_str()).collect::<Vec<_>>(), ["https://c.test/", "https://b.test/"]);
        assert_eq!(h.list("other", 0, 10).1, 1);
        assert_eq!(h.remove(&["https://b.test/".into(), "https://missing.test/".into()]), 1);
        assert_eq!(h.list("", 0, 10).1, 3);
    }
}
