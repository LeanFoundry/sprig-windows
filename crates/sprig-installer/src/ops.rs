//! Every change the installer makes is an `Op`, so a real run and `--dry-run` walk the same list.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::sys;

pub enum Op {
    CreateDir(PathBuf),
    WriteFile { path: PathBuf, data: &'static [u8] },
    CopySelf(PathBuf),
    Shortcut { link: PathBuf, target: PathBuf, description: &'static str, app_id: &'static str },
    SetString { key: String, name: &'static str, value: String },
    SetDword { key: String, name: &'static str, value: u32 },
    DeleteFile(PathBuf),
    DeleteDir(PathBuf),
    DeleteKey(String),
    DeleteValue { key: String, name: &'static str },
    NotifyAssocChanged,
}

pub enum Failure {
    /// Another process (normally a running Sprig) holds the file open.
    InUse(PathBuf),
    Other(String),
}

const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;

fn file_failure(path: &Path, err: io::Error) -> Failure {
    match err.raw_os_error() {
        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION) => Failure::InUse(path.to_path_buf()),
        _ => Failure::Other(format!("{}: {err}", path.display())),
    }
}

/// Deleting a loaded executable or DLL fails with access denied rather than a sharing
/// violation; inside Sprig's own folders that means a Sprig process still has it loaded.
fn delete_failure(path: &Path, err: io::Error) -> Failure {
    match err.raw_os_error() {
        Some(ERROR_ACCESS_DENIED) => Failure::InUse(path.to_path_buf()),
        _ => file_failure(path, err),
    }
}

fn reg_failure(key: &str, err: io::Error) -> Failure {
    Failure::Other(format!(r"HKCU\{key}: {err}"))
}

fn ignore_not_found(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

impl Op {
    pub fn apply(&self) -> Result<(), Failure> {
        match self {
            Op::CreateDir(path) => std::fs::create_dir_all(path).map_err(|e| file_failure(path, e)),
            Op::WriteFile { path, data } => std::fs::write(path, data).map_err(|e| file_failure(path, e)),
            Op::CopySelf(path) => {
                let me = std::env::current_exe().map_err(|e| Failure::Other(e.to_string()))?;
                // Re-running setup from the installed uninstall.exe must not copy it onto itself.
                if same_file(&me, path) {
                    return Ok(());
                }
                std::fs::copy(&me, path).map(drop).map_err(|e| file_failure(path, e))
            }
            Op::Shortcut { link, target, description, app_id } => {
                sys::create_shortcut(link, target, description, app_id)
                    .map_err(|e| Failure::Other(format!("{}: {e}", link.display())))
            }
            Op::SetString { key, name, value } => {
                sys::reg_set_string(key, name, value).map_err(|e| reg_failure(key, e))
            }
            Op::SetDword { key, name, value } => {
                sys::reg_set_dword(key, name, *value).map_err(|e| reg_failure(key, e))
            }
            Op::DeleteFile(path) => {
                ignore_not_found(std::fs::remove_file(path)).map_err(|e| delete_failure(path, e))
            }
            Op::DeleteDir(path) => {
                ignore_not_found(std::fs::remove_dir_all(path)).map_err(|e| delete_failure(path, e))
            }
            Op::DeleteKey(key) => sys::reg_delete_tree(key).map_err(|e| reg_failure(key, e)),
            Op::DeleteValue { key, name } => {
                sys::reg_delete_value(key, name).map_err(|e| reg_failure(key, e))
            }
            Op::NotifyAssocChanged => {
                sys::notify_assoc_changed();
                Ok(())
            }
        }
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn value_name(name: &str) -> &str {
    if name.is_empty() {
        "(Default)"
    } else {
        name
    }
}

impl fmt::Display for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Op::CreateDir(path) => write!(f, "create directory  {}", path.display()),
            Op::WriteFile { path, data } => {
                write!(f, "write file        {} ({} bytes)", path.display(), data.len())
            }
            Op::CopySelf(path) => write!(f, "copy setup to     {}", path.display()),
            Op::Shortcut { link, target, app_id, .. } => write!(
                f,
                "create shortcut   {} -> {} (AppUserModelID {app_id})",
                link.display(),
                target.display()
            ),
            Op::SetString { key, name, value } => {
                write!(f, r"set REG_SZ        HKCU\{key} [{}] = {value}", value_name(name))
            }
            Op::SetDword { key, name, value } => {
                write!(f, r"set REG_DWORD     HKCU\{key} [{}] = {value}", value_name(name))
            }
            Op::DeleteFile(path) => write!(f, "delete file       {}", path.display()),
            Op::DeleteDir(path) => write!(f, "delete directory  {}", path.display()),
            Op::DeleteKey(key) => write!(f, r"delete key        HKCU\{key}"),
            Op::DeleteValue { key, name } => {
                write!(f, r"delete value      HKCU\{key} [{}]", value_name(name))
            }
            Op::NotifyAssocChanged => write!(f, "notify shell      SHChangeNotify(SHCNE_ASSOCCHANGED)"),
        }
    }
}
