//! Files of the browser's own pages, embedded by build.rs from `ui/`, served at
//! `http://sprig.localhost/<path>` through the `sprig` custom protocol.

use wry::http::{header, Response, StatusCode};

include!(concat!(env!("OUT_DIR"), "/ui_assets.rs"));

/// Clean URLs for the internal pages: `sprig://settings` is `settings.html`.
fn file_for(path: &str) -> String {
    let path = path.trim_start_matches('/');
    match path {
        "" | "newtab" => "newtab.html".into(),
        p if !p.contains('.') => format!("{p}.html"),
        p => p.to_string(),
    }
}

fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "json" => "application/json",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

pub fn lookup(path: &str) -> Option<&'static [u8]> {
    let file = file_for(path);
    ASSETS.iter().find(|(name, _)| *name == file).map(|(_, bytes)| *bytes)
}

pub fn response(path: &str) -> Response<std::borrow::Cow<'static, [u8]>> {
    match lookup(path) {
        Some(bytes) => Response::builder()
            .header(header::CONTENT_TYPE, mime(&file_for(path)))
            .header(header::CACHE_CONTROL, "no-store")
            .body(std::borrow::Cow::Borrowed(bytes))
            .unwrap(),
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain")
            .body(std::borrow::Cow::Borrowed(&b"not found"[..]))
            .unwrap(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_urls_map_to_files() {
        assert_eq!(file_for("/settings"), "settings.html");
        assert_eq!(file_for("/"), "newtab.html");
        assert_eq!(file_for("/chrome.js"), "chrome.js");
    }
}
