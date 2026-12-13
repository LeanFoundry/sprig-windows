use sha2::{Digest, Sha256};

pub(crate) fn is_valid_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| matches!(b, b'a'..=b'p'))
}

/// Accepts a bare extension id or a Chrome Web Store detail URL (old or new host).
pub fn parse_id(input: &str) -> Option<String> {
    let input = input.trim();
    let lower = input.to_ascii_lowercase();
    if is_valid_id(&lower) {
        return Some(lower);
    }
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let (host, path) = rest.split_once('/')?;
    let path = match host {
        "chromewebstore.google.com" => path.strip_prefix("detail/")?,
        "chrome.google.com" => path.strip_prefix("webstore/detail/")?,
        _ => return None,
    };
    // Either `<id>` or `<slug>/<id>`, optionally followed by a sub-page.
    path.split('/')
        .filter(|s| !s.is_empty())
        .take(2)
        .find(|s| is_valid_id(s))
        .map(str::to_owned)
}

pub fn crx_download_url(id: &str, prodversion: &str) -> String {
    format!(
        "https://clients2.google.com/service/update2/crx?response=redirect&prodversion={prodversion}&acceptformat=crx2,crx3&x=id%3D{id}%26uc"
    )
}

pub(crate) fn id_from_bytes(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push((b'a' + (b >> 4)) as char);
        s.push((b'a' + (b & 0x0f)) as char);
    }
    s
}

/// Chromium's extension id: first 128 bits of SHA-256 over the DER public key,
/// hex-encoded with the alphabet a..p.
pub fn id_from_public_key(der: &[u8]) -> String {
    id_from_bytes(&Sha256::digest(der)[..16])
}
