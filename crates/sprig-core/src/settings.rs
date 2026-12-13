//! User settings. Defaults are not written; only the keys the user changed matter,
//! so an old settings file keeps working when new settings appear.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteSearch {
    pub keyword: String,
    /// URL with `%s` for the query.
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub search_url: String,
    pub theme: Theme,
    /// Minutes of inactivity before a background tab sleeps. 0 turns sleep off.
    pub tab_sleep_minutes: u32,
    pub restore_session: bool,
    pub site_search: Vec<SiteSearch>,
    /// Command id to key combination, only for commands the user rebound.
    pub shortcuts: BTreeMap<String, String>,
    /// Set after uBlock Origin Lite was offered once, so removing it sticks.
    pub content_blocker_offered: bool,
    pub strip_tracking_on_copy: bool,
    /// Tabs, address field and window buttons share one row, which leaves more height for pages.
    pub one_row: bool,
    /// Audio and video start only when the user clicks play.
    pub block_autoplay: bool,
    /// Misspelled words in text fields get a red underline. Off unless turned on.
    pub spellcheck: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            search_url: "https://www.google.com/search?q=%s".into(),
            theme: Theme::System,
            tab_sleep_minutes: 30,
            restore_session: true,
            site_search: vec![
                SiteSearch { keyword: "w".into(), url: "https://en.wikipedia.org/w/index.php?search=%s".into() },
                SiteSearch { keyword: "yt".into(), url: "https://www.youtube.com/results?search_query=%s".into() },
                SiteSearch { keyword: "gh".into(), url: "https://github.com/search?q=%s".into() },
            ],
            shortcuts: BTreeMap::new(),
            content_blocker_offered: false,
            strip_tracking_on_copy: true,
            one_row: true,
            block_autoplay: true,
            spellcheck: false,
        }
    }
}

impl Settings {
    /// Applies one setting from the settings page. Unknown keys and wrong types are refused.
    pub fn set(&mut self, key: &str, value: &serde_json::Value) -> Result<(), String> {
        let mut current = serde_json::to_value(&*self).map_err(|e| e.to_string())?;
        let map = current.as_object_mut().ok_or("settings are not an object")?;
        if !map.contains_key(key) {
            return Err(format!("unknown setting: {key}"));
        }
        map.insert(key.to_string(), value.clone());
        let updated: Settings = serde_json::from_value(current).map_err(|e| format!("{key}: {e}"))?;
        if !updated.search_url.contains("%s") {
            return Err("search_url must contain %s".into());
        }
        *self = updated;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn partial_files_fill_in_defaults() {
        let s: Settings = serde_json::from_str(r#"{"tab_sleep_minutes": 10}"#).unwrap();
        assert_eq!(s.tab_sleep_minutes, 10);
        assert!(s.restore_session);
    }

    #[test]
    fn set_rejects_unknown_keys_wrong_types_and_bad_search_urls() {
        let mut s = Settings::default();
        assert!(s.set("nope", &json!(1)).is_err());
        assert!(s.set("tab_sleep_minutes", &json!("soon")).is_err());
        assert!(s.set("search_url", &json!("https://x.test/")).is_err());
        assert_eq!(s.tab_sleep_minutes, 30);
        s.set("theme", &json!("dark")).unwrap();
        assert_eq!(s.theme, Theme::Dark);
    }
}
