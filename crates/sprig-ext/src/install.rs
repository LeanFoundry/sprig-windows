use std::fs;
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde_json::Value;
use zip::ZipArchive;

use crate::crx::{parse_crx, Crx};
use crate::http::fetch;
use crate::id::{crx_download_url, is_valid_id};
use crate::manifest::{parse_json_lenient, read_manifest, Manifest};
use crate::{Error, Result};

/// Guard against decompression bombs.
const MAX_UNPACKED: u64 = 1024 * 1024 * 1024;

const S_IFMT: u32 = 0o170000;
const S_IFLNK: u32 = 0o120000;

fn is_reserved_device(component: &str) -> bool {
    // Windows ignores everything from the first dot and trailing spaces when
    // matching device names, so `con.txt` and `NUL .js` are devices too.
    let stem = component.split('.').next().unwrap_or("").trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    match upper.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" => true,
        _ => {
            let mut chars = upper.chars();
            let prefix: String = chars.by_ref().take(3).collect();
            let digit: String = chars.collect();
            (prefix == "COM" || prefix == "LPT")
                && matches!(digit.as_str(), "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
        }
    }
}

/// Rejects any entry name that could escape the destination or misbehave on NTFS.
fn check_entry_name(name: &str) -> Result<()> {
    let bad = || Err(Error::UnsafePath(name.to_owned()));
    if name.is_empty() || name.starts_with('/') || name.contains('\\') || name.contains(':') {
        return bad();
    }
    if name.chars().any(|c| c < ' ' || matches!(c, '<' | '>' | '"' | '|' | '?' | '*')) {
        return bad();
    }
    let trimmed = name.strip_suffix('/').unwrap_or(name);
    for comp in trimmed.split('/') {
        if comp.is_empty() || comp == "." || comp == ".." || comp.ends_with('.') || comp.ends_with(' ') {
            return bad();
        }
        if is_reserved_device(comp) {
            return bad();
        }
    }
    Ok(())
}

fn extract(zip: &[u8], dest: &Path) -> Result<()> {
    let mut archive = ZipArchive::new(Cursor::new(zip))?;
    for i in 0..archive.len() {
        let f = archive.by_index_raw(i)?;
        let name = f.name()?;
        check_entry_name(&name)?;
        if f.unix_mode().is_some_and(|m| m & S_IFMT == S_IFLNK) {
            return Err(Error::UnsafePath(format!("{name} (symlink)")));
        }
    }
    let mut budget = MAX_UNPACKED;
    for i in 0..archive.len() {
        let mut f = archive.by_index(i)?;
        let rel: PathBuf = f.name()?.split('/').filter(|c| !c.is_empty()).collect();
        let path = dest.join(rel);
        if f.is_dir() {
            fs::create_dir_all(&path)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        let written = io::copy(&mut (&mut f).take(budget + 1), &mut out)?;
        if written > budget {
            return Err(Error::Zip("archive expands beyond 1 GB".into()));
        }
        budget -= written;
    }
    Ok(())
}

fn manifest_value(bytes: &[u8]) -> Result<serde_json::Map<String, Value>> {
    match parse_json_lenient(bytes)? {
        Value::Object(m) => Ok(m),
        _ => Err(Error::Manifest("manifest.json is not a JSON object".into())),
    }
}

fn require_mv3(m: &serde_json::Map<String, Value>) -> Result<()> {
    let mv = m.get("manifest_version").and_then(Value::as_u64).unwrap_or(0);
    if mv < 3 {
        return Err(Error::Unsupported(format!(
            "Manifest V2 extensions are not supported (manifest_version {mv}); Sprig loads Manifest V3 only"
        )));
    }
    Ok(())
}

/// Writes the store public key into manifest.json so Chromium derives the Web
/// Store id for the unpacked folder instead of a path-based one.
fn inject_key(dir: &Path, public_key: &[u8]) -> Result<()> {
    let path = dir.join("manifest.json");
    let bytes = fs::read(&path).map_err(|_| Error::Manifest("archive has no manifest.json".into()))?;
    let mut m = manifest_value(&bytes)?;
    require_mv3(&m)?;
    m.insert(
        "key".into(),
        Value::String(base64::engine::general_purpose::STANDARD.encode(public_key)),
    );
    fs::write(&path, serde_json::to_vec_pretty(&Value::Object(m))?)?;
    Ok(())
}

fn unique_suffix() -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{}-{nanos}", std::process::id())
}

/// Extracts the CRX archive to `dest` (which must not exist) via a sibling temp
/// directory, so a failed install never leaves a half-written folder behind.
pub fn unpack(crx: &Crx, dest: &Path) -> Result<Manifest> {
    if dest.exists() {
        return Err(Error::AlreadyExists(dest.to_owned()));
    }
    let parent = dest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = dest
        .file_name()
        .ok_or_else(|| Error::Io(io::Error::new(io::ErrorKind::InvalidInput, "destination has no file name")))?;
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(".{}.tmp-{}", name.to_string_lossy(), unique_suffix()));
    fs::create_dir(&tmp)?;

    let result = extract(&crx.zip, &tmp)
        .and_then(|()| inject_key(&tmp, &crx.public_key))
        .and_then(|()| read_manifest(&tmp))
        .and_then(|m| {
            fs::rename(&tmp, dest)?;
            Ok(m)
        });
    if result.is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
    result
}

/// Version string straight from the archive, validated so it is a safe folder name.
fn archive_version(zip: &[u8]) -> Result<String> {
    let mut archive = ZipArchive::new(Cursor::new(zip))?;
    let mut bytes = Vec::new();
    archive
        .by_name("manifest.json")
        .map_err(|_| Error::Manifest("archive has no manifest.json".into()))?
        .take(16 * 1024 * 1024)
        .read_to_end(&mut bytes)?;
    let m = manifest_value(&bytes)?;
    require_mv3(&m)?;
    let version = m
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Manifest("missing version".into()))?;
    let valid = !version.is_empty()
        && version.split('.').count() <= 4
        && version.split('.').all(|p| !p.is_empty() && p.len() <= 10 && p.bytes().all(|b| b.is_ascii_digit()));
    if !valid {
        return Err(Error::Manifest(format!("invalid version {version:?}")));
    }
    Ok(version.to_owned())
}

fn install_crx(crx: &Crx, extensions_root: &Path) -> Result<(Manifest, PathBuf)> {
    let version = archive_version(&crx.zip)?;
    let dir = extensions_root.join(&crx.id).join(&version);
    if dir.join("manifest.json").is_file() {
        return Ok((read_manifest(&dir)?, dir));
    }
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    let manifest = unpack(crx, &dir)?;
    Ok((manifest, dir))
}

/// Downloads, verifies and unpacks a Web Store extension into `<root>/<id>/<version>/`.
/// If that version is already unpacked, the existing folder is returned.
pub fn install_from_store(id: &str, prodversion: &str, extensions_root: &Path) -> Result<(Manifest, PathBuf)> {
    let id = id.to_ascii_lowercase();
    if !is_valid_id(&id) {
        return Err(Error::InvalidId(id));
    }
    let bytes = fetch(&crx_download_url(&id, prodversion))?;
    let crx = parse_crx(&bytes, Some(&id))?;
    install_crx(&crx, extensions_root)
}

/// Installs a local .crx file; the id is derived from its verified signing key.
pub fn install_from_file(crx_path: &Path, extensions_root: &Path) -> Result<(Manifest, PathBuf, String)> {
    let bytes = fs::read(crx_path)?;
    let crx = parse_crx(&bytes, None)?;
    let (manifest, dir) = install_crx(&crx, extensions_root)?;
    Ok((manifest, dir, crx.id))
}

/// Deletes every entry under `<root>/<id>/` except `keep_dir`.
pub fn remove_old_versions(extensions_root: &Path, id: &str, keep_dir: &Path) -> Result<()> {
    if !is_valid_id(id) {
        return Err(Error::InvalidId(id.to_owned()));
    }
    let ext_dir = extensions_root.join(id);
    let entries = match fs::read_dir(&ext_dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let keep = fs::canonicalize(keep_dir).unwrap_or_else(|_| keep_dir.to_owned());
    for entry in entries {
        let path = entry?.path();
        if fs::canonicalize(&path).unwrap_or_else(|_| path.clone()) == keep {
            continue;
        }
        if path.is_dir() {
            fs::remove_dir_all(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}
