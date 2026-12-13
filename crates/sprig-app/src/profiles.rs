//! Profiles: each one is its own Sprig process and window over its own data folder, started with
//! Chrome's `--profile-directory=<name>` flag.

use crate::app::App;
use sprig_core::paths::{is_valid_profile, DEFAULT_PROFILE};

impl App {
    pub fn refresh_profiles(&mut self) {
        let profiles = self.paths.profiles();
        if profiles != self.profiles {
            self.profiles = profiles;
            self.dirty_state = true;
            self.refresh_settings_pages();
        }
    }

    /// Starts a window for profile `name`. The current profile only gets its window brought forward.
    pub fn open_profile(&mut self, name: &str) -> Result<(), String> {
        if name == self.paths.profile {
            if let Some(w) = &self.window {
                w.focus_window();
            }
            return Ok(());
        }
        if !self.profiles.iter().any(|p| p == name) {
            return Err(format!("There is no profile called {name}."));
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut command = std::process::Command::new(exe);
        if let Some(dir) = &self.paths.user_data_dir {
            command.arg("--user-data-dir").arg(dir);
        }
        command
            .arg(format!("--profile-directory={name}"))
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Cannot start Sprig: {e}"))
    }

    /// Creates profile `name` and opens it.
    pub fn add_profile(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if !is_valid_profile(name) {
            return Err("Use up to 40 letters, digits, spaces, - and _.".into());
        }
        if self.profiles.iter().any(|p| p.eq_ignore_ascii_case(name)) {
            return Err(format!("{name} already exists."));
        }
        let root = self.paths.profile_root(name).ok_or("That name is not allowed.")?;
        std::fs::create_dir_all(&root).map_err(|e| format!("Cannot create the profile folder: {e}"))?;
        self.refresh_profiles();
        self.open_profile(name)
    }

    /// Deletes profile `name` and all its data. The folder is renamed first: Windows refuses that
    /// while a window of the profile still has its files open, so a running profile is never
    /// half deleted.
    pub fn remove_profile(&mut self, name: &str) -> Result<(), String> {
        if name == DEFAULT_PROFILE || name == self.paths.profile {
            return Err("The default profile and the profile in this window cannot be removed.".into());
        }
        let root = self.paths.profile_root(name).ok_or("That name is not allowed.")?;
        let doomed = self.paths.base.join(format!("removing-{}", sprig_core::now_secs()));
        std::fs::rename(&root, &doomed).map_err(|_| format!("Close the {name} window first."))?;
        let result = std::fs::remove_dir_all(&doomed).map_err(|e| format!("Some files were not deleted: {e}"));
        self.refresh_profiles();
        result
    }
}
