//! Browser commands and their keyboard shortcuts.
//!
//! Defaults live here; the settings file stores only overrides, as Search's `ShortcutStore` does.

use sprig_engine::Key;
use std::collections::BTreeMap;

pub struct Command {
    pub id: &'static str,
    pub label: &'static str,
    pub default: &'static str,
}

macro_rules! commands {
    ($(($id:literal, $label:literal, $default:literal)),* $(,)?) => {
        pub const COMMANDS: &[Command] = &[$(Command { id: $id, label: $label, default: $default }),*];
    };
}

commands![
    ("new-tab", "New tab", "Ctrl+T"),
    ("new-window", "New window", "Ctrl+N"),
    ("close-tab", "Close tab", "Ctrl+W"),
    ("reopen-tab", "Reopen closed tab", "Ctrl+Shift+T"),
    ("focus-address", "Focus address field", "Ctrl+L"),
    ("reload", "Reload", "Ctrl+R"),
    ("hard-reload", "Reload ignoring cache", "Ctrl+F5"),
    ("back", "Back", "Alt+Left"),
    ("forward", "Forward", "Alt+Right"),
    ("next-tab", "Next tab", "Ctrl+PageDown"),
    ("prev-tab", "Previous tab", "Ctrl+PageUp"),
    ("switch-recent", "Switch tab, most recent first", "Ctrl+Tab"),
    ("switch-recent-back", "Switch tab backwards", "Ctrl+Shift+Tab"),
    ("tab-search", "Search tabs", "Ctrl+K"),
    ("split-new", "Split view with a new tab", "Ctrl+Alt+N"),
    ("split-focus-left", "Focus the left split page", "Ctrl+Alt+Left"),
    ("split-focus-right", "Focus the right split page", "Ctrl+Alt+Right"),
    ("split-close", "Close split view", "Ctrl+Alt+W"),
    ("tab-1", "Tab 1", "Ctrl+1"),
    ("tab-2", "Tab 2", "Ctrl+2"),
    ("tab-3", "Tab 3", "Ctrl+3"),
    ("tab-4", "Tab 4", "Ctrl+4"),
    ("tab-5", "Tab 5", "Ctrl+5"),
    ("tab-6", "Tab 6", "Ctrl+6"),
    ("tab-7", "Tab 7", "Ctrl+7"),
    ("tab-8", "Tab 8", "Ctrl+8"),
    ("tab-last", "Last tab", "Ctrl+9"),
    ("space-1", "Space 1", "Alt+1"),
    ("space-2", "Space 2", "Alt+2"),
    ("space-3", "Space 3", "Alt+3"),
    ("space-4", "Space 4", "Alt+4"),
    ("space-5", "Space 5", "Alt+5"),
    ("space-6", "Space 6", "Alt+6"),
    ("space-7", "Space 7", "Alt+7"),
    ("space-8", "Space 8", "Alt+8"),
    ("space-9", "Space 9", "Alt+9"),
    ("bookmark", "Bookmark this page, or remove its bookmark", "Ctrl+D"),
    ("history", "History", "Ctrl+H"),
    ("settings", "Settings", "Ctrl+,"),
    ("find", "Find in page", "Ctrl+F"),
    ("zoom-in", "Zoom in", "Ctrl+="),
    ("zoom-out", "Zoom out", "Ctrl+-"),
    ("zoom-reset", "Actual size", "Ctrl+0"),
    ("fullscreen", "Full screen", "F11"),
    ("reader", "Reader view", "Ctrl+Shift+R"),
    ("dark-page", "Dark page on this site", "Ctrl+Shift+D"),
    ("hide-element", "Hide an element", "Ctrl+Shift+H"),
    ("quit", "Quit", "Ctrl+Shift+Q"),
];

/// Effective bindings: defaults with the user's overrides applied.
#[derive(Default, Clone)]
pub struct Bindings {
    by_chord: BTreeMap<String, &'static str>,
}

impl Bindings {
    pub fn new(overrides: &BTreeMap<String, String>) -> Bindings {
        let mut by_chord = BTreeMap::new();
        for c in COMMANDS {
            let chord = overrides.get(c.id).map(String::as_str).unwrap_or(c.default);
            if !chord.is_empty() {
                by_chord.insert(normalize(chord), c.id);
            }
        }
        Bindings { by_chord }
    }

    pub fn lookup(&self, key: Key) -> Option<&'static str> {
        let chord = chord_of(key)?;
        self.by_chord.get(&chord).copied()
    }
}

/// `ctrl + shift+t` and `Ctrl+Shift+T` are the same chord.
fn normalize(chord: &str) -> String {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut key = String::new();
    for part in chord.split('+') {
        match part.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            "" => key.push('+'),
            other => key = other.to_string(),
        }
    }
    build(ctrl, alt, shift, &key)
}

fn build(ctrl: bool, alt: bool, shift: bool, key: &str) -> String {
    let mut out = String::new();
    if ctrl {
        out.push_str("ctrl+");
    }
    if alt {
        out.push_str("alt+");
    }
    if shift {
        out.push_str("shift+");
    }
    out.push_str(key);
    out
}

fn chord_of(key: Key) -> Option<String> {
    let name = key_name(key.vkey)?;
    // Ctrl+= is also Ctrl+Shift+= on layouts where plus needs shift.
    let shift = key.shift && !(name == "=" && key.ctrl);
    Some(build(key.ctrl, key.alt, shift, name))
}

fn key_name(vkey: u32) -> Option<&'static str> {
    const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";
    const DIGITS: &str = "0123456789";
    Some(match vkey {
        0x41..=0x5A => &LETTERS[(vkey - 0x41) as usize..(vkey - 0x41) as usize + 1],
        0x30..=0x39 => &DIGITS[(vkey - 0x30) as usize..(vkey - 0x30) as usize + 1],
        0x09 => "tab",
        0x1B => "escape",
        0x0D => "enter",
        0x21 => "pageup",
        0x22 => "pagedown",
        0x25 => "left",
        0x26 => "up",
        0x27 => "right",
        0x28 => "down",
        0xBC => ",",
        0xBE => ".",
        0xBB => "=",
        0xBD => "-",
        0x70 => "f1",
        0x71 => "f2",
        0x72 => "f3",
        0x73 => "f4",
        0x74 => "f5",
        0x75 => "f6",
        0x76 => "f7",
        0x77 => "f8",
        0x78 => "f9",
        0x79 => "f10",
        0x7A => "f11",
        0x7B => "f12",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(vkey: u32, ctrl: bool, alt: bool, shift: bool) -> Key {
        Key { vkey, ctrl, alt, shift }
    }

    #[test]
    fn defaults_resolve_and_overrides_replace_them() {
        let b = Bindings::new(&BTreeMap::new());
        assert_eq!(b.lookup(key(0x54, true, false, false)), Some("new-tab"));
        assert_eq!(b.lookup(key(0x54, true, false, true)), Some("reopen-tab"));
        assert_eq!(b.lookup(key(0x09, true, false, true)), Some("switch-recent-back"));
        assert_eq!(b.lookup(key(0x54, false, false, false)), None);

        let mut o = BTreeMap::new();
        o.insert("new-tab".to_string(), "ctrl + shift+n".to_string());
        let b = Bindings::new(&o);
        assert_eq!(b.lookup(key(0x54, true, false, false)), None);
        assert_eq!(b.lookup(key(0x4E, true, false, true)), Some("new-tab"));
    }

    #[test]
    fn ctrl_plus_zooms_in_with_or_without_shift() {
        let b = Bindings::new(&BTreeMap::new());
        assert_eq!(b.lookup(key(0xBB, true, false, false)), Some("zoom-in"));
        assert_eq!(b.lookup(key(0xBB, true, false, true)), Some("zoom-in"));
    }

    #[test]
    fn every_default_is_unique_and_parses() {
        let b = Bindings::new(&BTreeMap::new());
        assert_eq!(b.by_chord.len(), COMMANDS.len());
    }
}
