//! Tab list for one space: order, pins, groups and most-recently-used history.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct TabId(pub u64);

#[derive(Debug, Clone, Serialize)]
pub struct Tab {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub loading: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub pinned: bool,
    pub group: Option<String>,
    pub sleeping: bool,
    pub audible: bool,
    pub crashed: bool,
    pub last_active: u64,
}

impl Tab {
    fn new(id: TabId, url: &str, now: u64) -> Tab {
        Tab {
            id,
            url: url.to_string(),
            title: String::new(),
            favicon: None,
            loading: false,
            can_back: false,
            can_forward: false,
            pinned: false,
            group: None,
            sleeping: false,
            audible: false,
            crashed: false,
            last_active: now,
        }
    }
}

/// Two tabs shown side by side. `ratio` is the share of the width the left tab gets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Split {
    pub left: TabId,
    pub right: TabId,
    pub ratio: f64,
}

pub const SPLIT_MIN: f64 = 0.2;
pub const SPLIT_MAX: f64 = 0.8;

#[derive(Debug, Default)]
pub struct TabList {
    pub tabs: Vec<Tab>,
    pub active: Option<TabId>,
    /// The tab pair shown side by side whenever the active tab belongs to it.
    pub split: Option<Split>,
    /// Most recently used first, active tab included.
    mru: Vec<TabId>,
}

impl TabList {
    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn position(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// Adds a tab right after the active unpinned tab (or at the end of the pins when none is).
    pub fn add(&mut self, id: TabId, url: &str, now: u64) {
        let at = match self.active.and_then(|a| self.position(a)) {
            Some(i) if !self.tabs[i].pinned => i + 1,
            _ => self.tabs.iter().take_while(|t| t.pinned).count(),
        };
        self.tabs.insert(at, Tab::new(id, url, now));
        self.mru.push(id);
    }

    /// Makes `id` the active tab. Returns false when it does not exist.
    pub fn activate(&mut self, id: TabId, now: u64) -> bool {
        let Some(tab) = self.get_mut(id) else { return false };
        tab.last_active = now;
        self.active = Some(id);
        self.mru.retain(|m| *m != id);
        self.mru.insert(0, id);
        true
    }

    /// Removes a tab. When it was active, the most recently used remaining tab takes over.
    /// Closing either tab of a split view ends the split; the other tab takes over from the closed
    /// active one. Returns the new active tab, if the active tab changed.
    pub fn remove(&mut self, id: TabId) -> Option<TabId> {
        self.take(id).and_then(|(_, next)| next)
    }

    /// `remove` that hands back the tab itself, for moving it to another window.
    pub fn take(&mut self, id: TabId) -> Option<(Tab, Option<TabId>)> {
        let index = self.position(id)?;
        let partner = self.partner(id);
        if partner.is_some() {
            self.split = None;
        }
        let tab = self.tabs.remove(index);
        self.mru.retain(|m| *m != id);
        if self.active != Some(id) {
            return Some((tab, None));
        }
        let next = partner.or_else(|| self.mru.first().copied()).or_else(|| self.tabs.get(index.min(self.tabs.len().saturating_sub(1))).map(|t| t.id));
        self.active = next;
        Some((tab, next))
    }

    /// Puts a tab taken from another list at the end of its pinned or unpinned block. It is not
    /// made active.
    pub fn insert(&mut self, tab: Tab) {
        let id = tab.id;
        let at = if tab.pinned { self.tabs.iter().take_while(|t| t.pinned).count() } else { self.tabs.len() };
        self.tabs.insert(at, tab);
        self.mru.push(id);
    }

    /// The other tab of the split view that `id` belongs to.
    pub fn partner(&self, id: TabId) -> Option<TabId> {
        let s = self.split?;
        if s.left == id {
            Some(s.right)
        } else if s.right == id {
            Some(s.left)
        } else {
            None
        }
    }

    /// Tabs that are on screen when `active` is the foreground tab: its split pair, or itself.
    pub fn shown_with(&self, active: TabId) -> Vec<TabId> {
        match self.split {
            Some(s) if s.left == active || s.right == active => vec![s.left, s.right],
            _ => vec![active],
        }
    }

    /// Shows `left` and `right` side by side, with `right` moved next to `left` in the strip when
    /// both are in the same pinned block. Returns false when either tab is missing or they are the same.
    pub fn set_split(&mut self, left: TabId, right: TabId, ratio: f64) -> bool {
        if left == right || self.get(left).is_none() || self.get(right).is_none() {
            return false;
        }
        if self.get(left).map(|t| t.pinned) == self.get(right).map(|t| t.pinned) {
            if let Some(at) = self.position(left) {
                let to = if self.position(right).is_some_and(|r| r < at) { at } else { at + 1 };
                self.move_to(right, to);
            }
        }
        self.split = Some(Split { left, right, ratio: ratio.clamp(SPLIT_MIN, SPLIT_MAX) });
        true
    }

    /// Ends the split view. Returns false when there was none.
    pub fn clear_split(&mut self) -> bool {
        self.split.take().is_some()
    }

    /// Moves the divider. The ratio stays between `SPLIT_MIN` and `SPLIT_MAX`.
    pub fn set_split_ratio(&mut self, ratio: f64) {
        if let Some(s) = &mut self.split {
            s.ratio = ratio.clamp(SPLIT_MIN, SPLIT_MAX);
        }
    }

    pub fn set_pinned(&mut self, id: TabId, pinned: bool) {
        let Some(i) = self.position(id) else { return };
        let mut tab = self.tabs.remove(i);
        tab.pinned = pinned;
        let pins = self.tabs.iter().take_while(|t| t.pinned).count();
        self.tabs.insert(pins, tab);
    }

    /// Moves a tab to `to`, staying inside its own pinned or unpinned block.
    pub fn move_to(&mut self, id: TabId, to: usize) {
        let Some(i) = self.position(id) else { return };
        let pinned = self.tabs[i].pinned;
        let tab = self.tabs.remove(i);
        let pins = self.tabs.iter().filter(|t| t.pinned).count();
        let (lo, hi) = if pinned { (0, pins) } else { (pins, self.tabs.len()) };
        self.tabs.insert(to.clamp(lo, hi), tab);
    }

    /// Tabs from most to least recently used, for the Ctrl+Tab switcher.
    pub fn recent(&self) -> Vec<TabId> {
        self.mru.clone()
    }

    /// The tab after (`+1`) or before (`-1`) the active one in strip order, wrapping.
    pub fn neighbour(&self, step: isize) -> Option<TabId> {
        let n = self.tabs.len() as isize;
        let i = self.active.and_then(|a| self.position(a))? as isize;
        self.tabs.get(((i + step).rem_euclid(n)) as usize).map(|t| t.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(n: u64) -> TabList {
        let mut l = TabList::default();
        for i in 1..=n {
            l.add(TabId(i), &format!("https://{i}.test/"), i);
            l.activate(TabId(i), i);
        }
        l
    }

    fn order(l: &TabList) -> Vec<u64> {
        l.tabs.iter().map(|t| t.id.0).collect()
    }

    #[test]
    fn closing_the_active_tab_selects_the_most_recently_used_one() {
        let mut l = list(4);
        l.activate(TabId(2), 10);
        l.activate(TabId(4), 11);
        assert_eq!(l.remove(TabId(4)), Some(TabId(2)));
        assert_eq!(l.active, Some(TabId(2)));
    }

    #[test]
    fn closing_a_background_tab_keeps_the_active_tab() {
        let mut l = list(3);
        assert_eq!(l.remove(TabId(1)), None);
        assert_eq!(l.active, Some(TabId(3)));
    }

    #[test]
    fn closing_the_last_tab_leaves_none() {
        let mut l = list(1);
        assert_eq!(l.remove(TabId(1)), None);
        assert_eq!(l.active, None);
    }

    #[test]
    fn new_tabs_open_next_to_the_active_one_and_after_pins() {
        let mut l = list(3);
        l.activate(TabId(1), 20);
        l.add(TabId(9), "https://9.test/", 21);
        assert_eq!(order(&l), vec![1, 9, 2, 3]);
        l.set_pinned(TabId(3), true);
        l.active = None;
        l.add(TabId(10), "https://10.test/", 22);
        assert_eq!(order(&l), vec![3, 10, 1, 9, 2]);
    }

    #[test]
    fn pinning_moves_a_tab_to_the_end_of_the_pins_and_unpinning_to_the_start_of_the_rest() {
        let mut l = list(4);
        l.set_pinned(TabId(3), true);
        l.set_pinned(TabId(4), true);
        assert_eq!(order(&l), vec![3, 4, 1, 2]);
        l.set_pinned(TabId(3), false);
        assert_eq!(order(&l), vec![4, 3, 1, 2]);
    }

    #[test]
    fn tabs_cannot_be_dragged_across_the_pin_boundary() {
        let mut l = list(4);
        l.set_pinned(TabId(1), true);
        l.move_to(TabId(4), 0);
        assert_eq!(order(&l), vec![1, 4, 2, 3]);
        l.move_to(TabId(1), 3);
        assert_eq!(order(&l), vec![1, 4, 2, 3]);
    }

    #[test]
    fn neighbour_wraps_in_strip_order() {
        let l = list(3);
        assert_eq!(l.neighbour(1), Some(TabId(1)));
        assert_eq!(l.neighbour(-1), Some(TabId(2)));
    }

    #[test]
    fn a_split_moves_the_right_tab_next_to_the_left_one_and_clamps_the_ratio() {
        let mut l = list(4);
        assert!(l.set_split(TabId(1), TabId(4), 0.95));
        assert_eq!(order(&l), vec![1, 4, 2, 3]);
        assert_eq!(l.split.map(|s| s.ratio), Some(SPLIT_MAX));
        l.set_split_ratio(0.01);
        assert_eq!(l.split.map(|s| s.ratio), Some(SPLIT_MIN));
        assert!(!l.set_split(TabId(1), TabId(1), 0.5));
        assert!(!l.set_split(TabId(1), TabId(99), 0.5));
        assert_eq!(l.shown_with(TabId(4)), vec![TabId(1), TabId(4)]);
        assert_eq!(l.shown_with(TabId(2)), vec![TabId(2)]);
        assert!(l.clear_split());
        assert!(!l.clear_split());
    }

    #[test]
    fn closing_either_split_tab_ends_the_split_and_hands_focus_to_the_other() {
        let mut l = list(3);
        l.set_split(TabId(2), TabId(3), 0.5);
        l.activate(TabId(3), 30);
        assert_eq!(l.remove(TabId(3)), Some(TabId(2)));
        assert_eq!(l.split, None);
        l.set_split(TabId(1), TabId(2), 0.5);
        assert_eq!(l.remove(TabId(1)), None);
        assert_eq!(l.split, None);
        assert_eq!(l.active, Some(TabId(2)));
    }
}
