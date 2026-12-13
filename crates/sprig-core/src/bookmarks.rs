//! Bookmarks for the address suggestions, read from a space's browser bookmark store (the
//! Chromium `Bookmarks` file that extensions such as Bookmark Sidebar and Floccus also use).

use crate::history::Suggestion;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    /// Folder path such as `Bookmarks bar/Dev`; empty at the top level.
    pub folder: String,
    /// Seconds since the Unix epoch, 0 when unknown.
    pub added: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Bookmarks {
    pub items: Vec<Bookmark>,
}

impl Bookmarks {
    /// Reads a Chromium `Bookmarks` file; a missing or malformed file gives no bookmarks.
    pub fn from_store(json: &[u8]) -> Bookmarks {
        Bookmarks { items: crate::import::parse_bookmarks(json) }
    }

    /// Bookmarks whose address or title contains every word of `query`, host matches first.
    pub fn suggest(&self, query: &str, limit: usize) -> Vec<Suggestion> {
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
        let Some(first) = words.first() else { return Vec::new() };
        let mut hits: Vec<(&Bookmark, bool)> = self
            .items
            .iter()
            .filter(|b| {
                let hay = format!("{} {}", b.url.to_lowercase(), b.title.to_lowercase());
                words.iter().all(|w| hay.contains(w))
            })
            .map(|b| (b, crate::url::host(&b.url).is_some_and(|h| h.starts_with(first.as_str()))))
            .collect();
        hits.sort_by_key(|(_, host_match)| !host_match);
        hits.into_iter()
            .take(limit)
            .map(|(b, _)| Suggestion { url: b.url.clone(), title: b.title.clone(), kind: "bookmark" })
            .collect()
    }
}

/// Places bookmark suggestions after any open-tab suggestions and before history, so a page that
/// is both bookmarked and visited shows once, as a bookmark.
pub fn blend(suggestions: Vec<Suggestion>, bookmarks: Vec<Suggestion>, limit: usize) -> Vec<Suggestion> {
    let tabs = suggestions.iter().take_while(|s| s.kind == "tab").count();
    let mut rest = suggestions;
    let history = rest.split_off(tabs);
    let mut out = rest;
    for s in bookmarks.into_iter().chain(history) {
        if !out.iter().any(|o| o.url == s.url) {
            out.push(s);
        }
    }
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bm(url: &str, title: &str) -> Bookmark {
        Bookmark { url: url.into(), title: title.into(), folder: String::new(), added: 0 }
    }

    #[test]
    fn suggestions_need_every_word_and_prefer_the_host() {
        let b = Bookmarks { items: vec![bm("https://docs.test/rust", "Learn rust"), bm("https://rust-lang.test/", "Home")] };
        let s = b.suggest("rust", 5);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].url, "https://rust-lang.test/");
        assert_eq!(s[0].kind, "bookmark");
        assert!(b.suggest("rust python", 5).is_empty());
        assert!(b.suggest("  ", 5).is_empty());
    }

    #[test]
    fn blend_orders_tabs_bookmarks_history_without_duplicates() {
        let s = |u: &str, k: &'static str| Suggestion { url: u.into(), title: String::new(), kind: k };
        let out = blend(
            vec![s("t", "tab"), s("h1", "history"), s("shared", "history")],
            vec![s("shared", "bookmark"), s("b", "bookmark")],
            10,
        );
        let got: Vec<(&str, &str)> = out.iter().map(|x| (x.url.as_str(), x.kind)).collect();
        assert_eq!(got, vec![("t", "tab"), ("shared", "bookmark"), ("b", "bookmark"), ("h1", "history")]);
    }
}
