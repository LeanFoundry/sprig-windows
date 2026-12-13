//! Where Sprig keeps its data.
//!
//! The data folder is `<exe dir>\data`, so a copied folder carries its data with it. When the
//! exe's folder cannot be written (Program Files, a read-only share) it is `%LOCALAPPDATA%\Sprig`.
//! `--user-data-dir=<folder>` (Chrome's flag) names it instead. Test worlds
//! (`SPRIG_PROBE=<world>`) use `%LOCALAPPDATA%\Sprig (<world>)` whatever the flags say, so tests
//! never touch real data.
//!
//! Every profile, the default one included, is a complete set of data under
//! `profiles\<name>`; the default one is `profiles\Default`, as in Chrome. Other profiles open with
//! `--profile-directory=<name>`, the flag Chrome uses.

use std::path::{Path, PathBuf};

pub const APP_DIR_NAME: &str = "Sprig";
pub const DEFAULT_PROFILE: &str = "Default";

#[derive(Debug, Clone)]
pub struct Paths {
    /// The current profile's folder.
    pub root: PathBuf,
    /// The data folder; it holds `profiles\`.
    pub base: PathBuf,
    pub profile: String,
    pub world: Option<String>,
    /// The data folder given with `--user-data-dir`, made absolute. Commands Sprig writes for
    /// later (taskbar relaunch, app shortcuts, other profiles) pass it on.
    pub user_data_dir: Option<PathBuf>,
}

/// The data folder of a copy of Sprig installed in `exe_dir`. The installer deletes it on request.
pub fn data_dir(exe_dir: &Path) -> PathBuf {
    exe_dir.join("data")
}

impl Paths {
    /// `profile` must pass [`is_valid_profile`]; anything else opens the default profile.
    pub fn resolve(exe_dir: &Path, user_data_dir: Option<&Path>, profile: Option<&str>) -> Paths {
        let world = std::env::var("SPRIG_PROBE").ok().filter(|w| is_valid_world(w));
        let local = || std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| exe_dir.to_path_buf());
        let given = match &world {
            Some(_) => None,
            None => user_data_dir.map(|d| std::path::absolute(d).unwrap_or_else(|_| d.to_path_buf())),
        };
        let base = match (&world, &given) {
            (Some(w), _) => local().join(format!("{APP_DIR_NAME} ({w})")),
            (None, Some(d)) => d.clone(),
            (None, None) if data_dir(exe_dir).is_dir() || writable(exe_dir) => data_dir(exe_dir),
            (None, None) => local().join(APP_DIR_NAME),
        };
        let mut paths = Paths::in_base(base, profile, world);
        // The old layout only ever lived in Sprig's own data folders. A folder given on the command
        // line may hold anything (it may be Documents), so nothing in it is moved.
        if given.is_none() && paths.profile == DEFAULT_PROFILE && !move_old_default(&paths.base) {
            // An older Sprig still runs from the old place; this run uses it too.
            paths.root = paths.base.clone();
        }
        paths.user_data_dir = given;
        paths
    }

    fn in_base(base: PathBuf, profile: Option<&str>, world: Option<String>) -> Paths {
        let profile = profile.filter(|p| is_valid_profile(p)).unwrap_or(DEFAULT_PROFILE).to_string();
        let root = base.join("profiles").join(&profile);
        Paths { root, base, profile, world, user_data_dir: None }
    }

    /// The folder of profile `name`, or `None` for a name that is not allowed.
    pub fn profile_root(&self, name: &str) -> Option<PathBuf> {
        is_valid_profile(name).then(|| self.base.join("profiles").join(name))
    }

    /// Every profile: the default one first, then the others by name.
    pub fn profiles(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.base.join("profiles"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| is_valid_profile(n) && n != DEFAULT_PROFILE)
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.insert(0, DEFAULT_PROFILE.to_string());
        names
    }

    pub fn settings(&self) -> PathBuf {
        self.root.join("settings.json")
    }
    pub fn session(&self) -> PathBuf {
        self.root.join("session.json")
    }
    pub fn history(&self) -> PathBuf {
        self.root.join("history.json")
    }
    /// Sprig used to keep imported bookmarks itself. A file left over is moved into every space's
    /// browser bookmark store once, then deleted.
    pub fn old_bookmarks(&self) -> PathBuf {
        self.root.join("bookmarks.json")
    }
    /// The browser's own bookmark store of a space, shared with its extensions.
    pub fn bookmark_store(&self, space: &str) -> PathBuf {
        self.webview_data(space).join("EBWebView").join("Default").join("Bookmarks")
    }
    /// Sprig's built-in helper extension, unpacked. WebView2 drops an extension whose files change,
    /// so it is only rewritten when Sprig ships a different one.
    pub fn helper_extension(&self) -> PathBuf {
        self.root.join("helper-extension")
    }
    pub fn extensions_root(&self) -> PathBuf {
        self.root.join("extensions")
    }
    pub fn extensions_list(&self) -> PathBuf {
        self.root.join("extensions.json")
    }
    pub fn hidden_elements(&self) -> PathBuf {
        self.root.join("hidden.json")
    }
    /// Site settings: camera, microphone, notifications and the rest, by host.
    pub fn site_permissions(&self) -> PathBuf {
        self.root.join("permissions.json")
    }
    /// Sites whose pages are darkened (Dusk), kept by host.
    pub fn dusk_sites(&self) -> PathBuf {
        self.root.join("dusk.json")
    }
    /// Clear browsing data requests waiting for a space that was not running.
    pub fn clear_pending(&self) -> PathBuf {
        self.root.join("clear-pending.json")
    }
    /// Installed web apps (`apps.rs`).
    pub fn apps(&self) -> PathBuf {
        self.root.join("apps.json")
    }
    /// Icon of web app `id` for its window, taskbar button and shortcut (`.ico`), or for the
    /// settings page (`.png`).
    pub fn app_icon(&self, id: &str, ext: &str) -> PathBuf {
        self.root.join("apps").join(format!("{}.{ext}", sanitize(id)))
    }
    /// WebView2 user data folder for a space. Each space gets its own folder,
    /// so cookies, logins and extensions stay separate.
    pub fn webview_data(&self, space: &str) -> PathBuf {
        self.root.join("spaces").join(sanitize(space))
    }
}

/// Sprig used to keep the default profile in the data folder itself. Moves it to
/// `profiles\Default`. Returns false when that is not possible now, which happens while an older
/// Sprig still has the old folders open; everything is put back then.
///
/// The files go into `profiles\Default.moving` first, and only the last rename makes
/// `profiles\Default`. A move cut short (power loss, a kill) leaves the staging folder, and the
/// next start finishes it, so no start ever opens a half-moved profile.
fn move_old_default(base: &Path) -> bool {
    let profiles = base.join("profiles");
    let target = profiles.join(DEFAULT_PROFILE);
    let staging = profiles.join(format!("{DEFAULT_PROFILE}.moving"));
    if target.exists() {
        return true;
    }
    let mut old: Vec<PathBuf> = std::fs::read_dir(base)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n != "profiles" && !n.starts_with("removing-")))
        .map(|e| e.path())
        .collect();
    if old.is_empty() && !staging.exists() {
        return true;
    }
    if std::fs::create_dir_all(&staging).is_err() {
        return false;
    }
    // Folders first: a running browser holds its WebView2 folders open, so a move that is refused
    // is refused before any loose file has moved.
    old.sort_by_key(|p| !p.is_dir());
    let moved_all = old.iter().all(|from| std::fs::rename(from, staging.join(from.file_name().unwrap_or_default())).is_ok());
    if moved_all && std::fs::rename(&staging, &target).is_ok() {
        return true;
    }
    // Put back everything staged, including what an earlier, interrupted start moved.
    for entry in std::fs::read_dir(&staging).into_iter().flatten().flatten() {
        let _ = std::fs::rename(entry.path(), base.join(entry.file_name()));
    }
    let _ = std::fs::remove_dir(&staging);
    false
}

fn is_valid_world(w: &str) -> bool {
    !w.is_empty() && w.len() <= 40 && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Profile names are folder names, so they are kept to letters, digits, spaces, `-` and `_`,
/// with no space at either end (Windows drops trailing spaces from folder names).
pub fn is_valid_profile(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 40
        && name.trim() == name
        && name.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '-' || c == '_')
}

/// Whether a file can be created in `dir`. Checked only while the data folder does not exist yet.
fn writable(dir: &Path) -> bool {
    let probe = dir.join(".sprig-write-test");
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            let _ = std::fs::remove_file(probe);
            true
        }
        Err(_) => false,
    }
}

fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if s.is_empty() { "default".into() } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_profile_lives_under_profiles_including_default() {
        let base = PathBuf::from("C:/apps/sprig/data");
        assert_eq!(Paths::in_base(base.clone(), None, None).root, base.join("profiles").join("Default"));
        assert_eq!(Paths::in_base(base.clone(), Some("Default"), None).root, base.join("profiles").join("Default"));
        let work = Paths::in_base(base.clone(), Some("Work 2"), None);
        assert_eq!((work.root, work.profile.as_str()), (base.join("profiles").join("Work 2"), "Work 2"));
    }

    #[test]
    fn a_given_data_folder_is_used_as_is_and_nothing_in_it_moves() {
        // Tests never set SPRIG_PROBE, which would win over the flag.
        assert!(std::env::var_os("SPRIG_PROBE").is_none());
        let dir = scratch("given");
        std::fs::write(dir.join("notes.txt"), b"mine").unwrap();
        let exe_dir = Path::new("C:/nowhere");
        let p = Paths::resolve(exe_dir, Some(&dir), Some("Work"));
        assert_eq!((p.base.as_path(), p.root.clone()), (dir.as_path(), dir.join("profiles").join("Work")));
        let p = Paths::resolve(exe_dir, Some(&dir), None);
        // The old-layout move would have taken notes.txt into profiles\Default.
        assert_eq!((p.root.clone(), p.user_data_dir.as_deref()), (dir.join("profiles").join("Default"), Some(dir.as_path())));
        // scratch() lays out an old-style data folder; none of it, nor notes.txt, may move.
        assert!(dir.join("notes.txt").is_file() && dir.join("settings.json").is_file() && dir.join("spaces").is_dir());
        assert!(!dir.join("profiles").join("Default").exists());
        let rel = Paths::resolve(exe_dir, Some(Path::new("rel data")), None);
        assert_eq!(rel.base, std::env::current_dir().unwrap().join("rel data"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sprig-move-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("spaces").join("Personal")).unwrap();
        std::fs::create_dir_all(dir.join("profiles").join("Work")).unwrap();
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        std::fs::write(dir.join("spaces").join("Personal").join("Cookies"), "c").unwrap();
        dir
    }

    #[test]
    fn an_old_default_profile_moves_into_profiles_default() {
        let base = scratch("ok");
        assert!(move_old_default(&base));
        let default = base.join("profiles").join("Default");
        assert!(default.join("settings.json").is_file() && default.join("spaces").join("Personal").join("Cookies").is_file());
        assert!(!base.join("settings.json").exists() && !base.join("spaces").exists());
        assert!(base.join("profiles").join("Work").is_dir(), "other profiles stay where they are");
        assert!(move_old_default(&base), "a second start finds nothing to move");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_folder_held_open_leaves_the_old_layout_untouched() {
        use std::os::windows::fs::OpenOptionsExt;
        let base = scratch("held");
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(base.join("spaces").join("Personal").join("Cookies")).unwrap();
        assert!(!move_old_default(&base));
        assert!(base.join("settings.json").is_file() && base.join("spaces").join("Personal").is_dir());
        assert!(!base.join("profiles").join("Default").exists());
        drop(held);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_move_cut_short_is_finished_on_the_next_start() {
        let base = scratch("cut");
        let staging = base.join("profiles").join("Default.moving");
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::rename(base.join("spaces"), staging.join("spaces")).unwrap();
        assert!(move_old_default(&base));
        let default = base.join("profiles").join("Default");
        assert!(default.join("settings.json").is_file() && default.join("spaces").join("Personal").join("Cookies").is_file());
        assert!(!staging.exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn bad_profile_names_open_the_default_profile() {
        let base = PathBuf::from("C:/d");
        for bad in ["..", "..\\x", "a/b", " lead", "trail ", "", "C:"] {
            let p = Paths::in_base(base.clone(), Some(bad), None);
            assert!(p.profile_root(bad).is_none(), "{bad:?}");
            assert_eq!((p.root, p.profile.as_str()), (base.join("profiles").join("Default"), DEFAULT_PROFILE), "{bad:?}");
        }
    }

    #[test]
    fn read_only_folders_are_detected() {
        let dir = std::env::temp_dir().join(format!("sprig-writable-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(writable(&dir));
        assert!(!writable(&dir.join("missing")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn space_names_cannot_escape_the_spaces_folder() {
        let p = Paths::in_base(PathBuf::from("C:/d"), None, None);
        assert_eq!(p.webview_data("..\\..\\Windows"), PathBuf::from("C:/d/profiles/Default/spaces/______Windows"));
    }

    #[test]
    fn world_names_are_restricted() {
        assert!(is_valid_world("ext-test_1"));
        assert!(!is_valid_world("../x"));
        assert!(!is_valid_world(""));
    }
}
