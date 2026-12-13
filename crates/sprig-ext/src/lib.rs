//! Chrome Web Store extension handling for Sprig: id parsing, CRX3 download and
//! verification, safe unpacking, manifest reading, update checks and the persistent
//! installed-extension list. Loading into WebView2 is the app's job.

mod crx;
mod http;
mod id;
mod install;
mod manifest;
mod store;
mod update;

use std::fmt;
use std::path::PathBuf;

pub use crx::{parse_crx, Crx};
pub use http::fetch;
pub use id::{crx_download_url, id_from_public_key, parse_id};
pub use install::{install_from_file, install_from_store, remove_old_versions, unpack};
pub use manifest::{read_manifest, Icon, Manifest};
pub use store::{Record, Store};
pub use update::{check_updates, version_newer, UpdateInfo};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Http(String),
    InvalidId(String),
    /// Malformed CRX container or failed signature verification.
    Crx(String),
    IdMismatch { expected: String, actual: String },
    Zip(String),
    /// Archive entry whose path is unsafe to extract on Windows.
    UnsafePath(String),
    Manifest(String),
    Unsupported(String),
    AlreadyExists(PathBuf),
    Json(serde_json::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "I/O error: {e}"),
            Error::Http(m) => write!(f, "HTTP error: {m}"),
            Error::InvalidId(s) => write!(f, "not a valid extension id or Web Store URL: {s}"),
            Error::Crx(m) => write!(f, "invalid CRX: {m}"),
            Error::IdMismatch { expected, actual } => {
                write!(f, "extension id mismatch: expected {expected}, got {actual}")
            }
            Error::Zip(m) => write!(f, "invalid extension archive: {m}"),
            Error::UnsafePath(p) => write!(f, "unsafe path in extension archive: {p}"),
            Error::Manifest(m) => write!(f, "invalid manifest: {m}"),
            Error::Unsupported(m) => write!(f, "unsupported: {m}"),
            Error::AlreadyExists(p) => write!(f, "destination already exists: {}", p.display()),
            Error::Json(e) => write!(f, "JSON error: {e}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            Error::Json(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}

impl From<zip::result::ZipError> for Error {
    fn from(e: zip::result::ZipError) -> Self {
        Error::Zip(e.to_string())
    }
}
