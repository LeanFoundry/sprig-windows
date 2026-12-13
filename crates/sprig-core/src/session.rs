//! What is open, saved so the next start can restore it.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TabRecord {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub group: Option<String>,
}

/// The split view of a space: indexes into its `tabs`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SplitRecord {
    pub left: usize,
    pub right: usize,
    pub ratio: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpaceRecord {
    pub name: String,
    /// Name of the space's WebView2 data folder. Stays fixed when the space is renamed.
    #[serde(default)]
    pub data: Option<String>,
    pub tabs: Vec<TabRecord>,
    pub active: usize,
    #[serde(default)]
    pub split: Option<SplitRecord>,
}

/// A window after the first. Its `spaces` line up with the session's spaces by index; only their
/// tabs, active tab and split are used.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WindowRecord {
    pub active_space: usize,
    pub spaces: Vec<SpaceRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Session {
    pub spaces: Vec<SpaceRecord>,
    pub active_space: usize,
    /// Windows besides the one `spaces` and `active_space` describe.
    pub windows: Vec<WindowRecord>,
    /// Ids of the web apps whose windows were open; they open again with the browser windows.
    pub apps: Vec<String>,
}

impl Default for Session {
    fn default() -> Self {
        Session {
            spaces: vec![SpaceRecord { name: "Personal".into(), data: None, tabs: Vec::new(), active: 0, split: None }],
            active_space: 0,
            windows: Vec::new(),
            apps: Vec::new(),
        }
    }
}

fn sanitize_space(s: &mut SpaceRecord) {
    s.active = s.active.min(s.tabs.len().saturating_sub(1));
    let n = s.tabs.len();
    if s.split.as_ref().is_some_and(|p| p.left >= n || p.right >= n || p.left == p.right) {
        s.split = None;
    }
}

impl Session {
    /// Fixes indexes so a hand-edited or truncated file cannot make the shell index out of range.
    /// A window record gets one entry per space, and a window without tabs is dropped.
    pub fn sanitize(&mut self) {
        if self.spaces.is_empty() {
            *self = Session::default();
        }
        self.active_space = self.active_space.min(self.spaces.len() - 1);
        self.spaces.iter_mut().for_each(sanitize_space);
        let n = self.spaces.len();
        self.windows.retain(|w| w.spaces.iter().take(n).any(|s| !s.tabs.is_empty()));
        for w in &mut self.windows {
            w.spaces.truncate(n);
            for i in w.spaces.len()..n {
                w.spaces.push(SpaceRecord { name: self.spaces[i].name.clone(), data: None, tabs: Vec::new(), active: 0, split: None });
            }
            w.active_space = w.active_space.min(n - 1);
            w.spaces.iter_mut().for_each(sanitize_space);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_clamps_indexes_and_restores_a_space() {
        let mut s = Session { spaces: vec![], active_space: 4, windows: vec![], apps: vec![] };
        s.sanitize();
        assert_eq!(s.spaces.len(), 1);
        let mut s = Session {
            spaces: vec![SpaceRecord { name: "a".into(), data: None, tabs: vec![], active: 9, split: Some(SplitRecord { left: 0, right: 1, ratio: 0.5 }) }],
            active_space: 3,
            windows: vec![],
            apps: vec![],
        };
        s.sanitize();
        assert_eq!((s.active_space, s.spaces[0].active, s.spaces[0].split.clone()), (0, 0, None));
    }

    #[test]
    fn sanitize_fits_windows_to_the_spaces_and_drops_empty_ones() {
        let tab = TabRecord { url: "https://example.com/".into(), title: String::new(), pinned: false, group: None };
        let space = |tabs: Vec<TabRecord>| SpaceRecord { name: "a".into(), data: None, tabs, active: 7, split: None };
        let mut s = Session {
            spaces: vec![space(vec![]), space(vec![])],
            active_space: 0,
            windows: vec![
                WindowRecord { active_space: 5, spaces: vec![space(vec![tab.clone()])] },
                WindowRecord { active_space: 0, spaces: vec![space(vec![]), space(vec![]), space(vec![tab])] },
            ],
            apps: vec![],
        };
        s.sanitize();
        // The second window's only tab sits in a space that no longer exists.
        assert_eq!(s.windows.len(), 1);
        let w = &s.windows[0];
        assert_eq!((w.active_space, w.spaces.len(), w.spaces[0].active), (1, 2, 0));
    }
}
