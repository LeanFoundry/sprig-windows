//! State and storage shared by the Sprig shell. No UI or engine dependencies.

pub mod apps;
pub mod args;
pub mod bookmarks;
pub mod clear;
pub mod history;
pub mod permissions;
pub mod import;
pub mod paths;
pub mod registration;
mod sqlite;
pub mod session;
pub mod settings;
pub mod store;
pub mod tabs;
pub mod url;

/// Seconds since the Unix epoch.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
