//! Turns address-field input and Windows file-launch arguments into a navigable URL.
//!
//! Internal pages use the `sprig://` scheme in the address field. WebView2 serves custom
//! protocols from `http://sprig.localhost/`, so [`to_navigation_url`] and [`display_url`]
//! convert between the two forms. Windows file associations pass absolute paths rather than
//! URLs; [`resolve`] converts those paths (including UNC shares) to escaped `file://` URLs
//! before considering web addresses or search queries.

use crate::settings::SiteSearch;
use url::Url;

pub const INTERNAL_HOST: &str = "sprig.localhost";
pub const NEW_TAB: &str = "sprig://newtab";

/// Where a typed string leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Url(String),
    Search(String),
}

impl Target {
    pub fn url(&self) -> &str {
        match self {
            Target::Url(u) | Target::Search(u) => u,
        }
    }
}

/// Schemes that can run code in the page or smuggle content past the address field.
const BLOCKED_SCHEMES: &[&str] = &["javascript:", "data:", "vbscript:", "blob:", "ms-msdt:", "search-ms:"];

/// Resolves `input` to a URL. `search_url` contains `%s` for the query.
pub fn resolve(input: &str, search_url: &str, site_search: &[SiteSearch]) -> Result<Target, String> {
    let text = input.trim();
    let lower = text.to_ascii_lowercase();
    if text.is_empty() || lower == "about:newtab" || lower == "about:home" {
        return Ok(Target::Url(NEW_TAB.into()));
    }
    if lower == "about:blank" {
        return Ok(Target::Url("about:blank".into()));
    }
    if BLOCKED_SCHEMES.iter().any(|s| lower.starts_with(s)) {
        return Err(format!("Navigation to this scheme is blocked: {text}"));
    }
    if let Some(rest) = lower.strip_prefix("about:") {
        return Ok(Target::Url(format!("sprig://{rest}")));
    }
    for scheme in ["http://", "https://", "file://", "chrome-extension://", "sprig://"] {
        if lower.starts_with(scheme) {
            return Url::parse(text)
                .map(|u| Target::Url(display_url(u.as_str())))
                .map_err(|e| format!("Not a valid address: {e}"));
        }
    }

    // Explorer passes a filesystem path, not a file URL. Recognize it before hostname/search
    // detection, and let the URL library escape spaces, '#' and '%' as filename characters.
    let path_text = text.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(text);
    let path = std::path::Path::new(path_text);
    if path.is_absolute() {
        return Url::from_file_path(path)
            .map(|u| Target::Url(u.into()))
            .map_err(|()| format!("Not a valid file path: {path_text}"));
    }

    if let Some((keyword, query)) = text.split_once(' ') {
        if let Some(site) = site_search.iter().find(|s| s.keyword.eq_ignore_ascii_case(keyword)) {
            return Ok(Target::Search(site.url.replace("%s", &encode_query(query.trim()))));
        }
    }

    if !text.contains(char::is_whitespace) {
        if let Some(url) = host_like(text) {
            return Ok(Target::Url(url));
        }
    }
    Ok(Target::Search(search_url.replace("%s", &encode_query(text))))
}

/// `example.com`, `localhost:3000`, `192.168.0.1/admin`, `[::1]:8080` become URLs.
fn host_like(text: &str) -> Option<String> {
    let host_part = text.split(['/', '?', '#']).next().unwrap_or(text);
    let bare_host = host_part.rsplit_once('@').map_or(host_part, |(_, h)| h);
    let (host, port) = match bare_host.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') && !h.contains(':') || h.ends_with(']') => (h, Some(p)),
        _ => (bare_host, None),
    };
    if let Some(p) = port {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    let is_ip = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok();
    let is_local = host.eq_ignore_ascii_case("localhost");
    let has_dot = host.contains('.') && !host.starts_with('.') && !host.ends_with('.');
    if !(is_ip || is_local || has_dot || (port.is_some() && !host.is_empty())) {
        return None;
    }
    let scheme = if is_ip || is_local || port.is_some() { "http" } else { "https" };
    Url::parse(&format!("{scheme}://{text}")).ok().map(|u| u.to_string())
}

/// Percent-encodes a search query, using `+` for spaces.
pub fn encode_query(query: &str) -> String {
    url::form_urlencoded::byte_serialize(query.as_bytes()).collect()
}

/// The URL WebView2 navigates to.
pub fn to_navigation_url(url: &str) -> String {
    match url.strip_prefix("sprig://") {
        Some(rest) => format!("http://{INTERNAL_HOST}/{rest}"),
        None => url.to_string(),
    }
}

/// The URL shown in the address field.
pub fn display_url(url: &str) -> String {
    let prefix = format!("http://{INTERNAL_HOST}/");
    match url.strip_prefix(&prefix) {
        Some(rest) => format!("sprig://{rest}"),
        None => url.to_string(),
    }
}

pub fn is_internal(url: &str) -> bool {
    url.starts_with("sprig://") || url.starts_with(&format!("http://{INTERNAL_HOST}/"))
}

/// Host without `www.`, or `None` when the URL has none.
pub fn host(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    let host = parsed.host_str()?;
    Some(host.strip_prefix("www.").unwrap_or(host).to_string())
}

/// `scheme://host[:port]` of a web page (http or https), or `None` for any other URL.
pub fn origin(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    matches!(parsed.scheme(), "http" | "https").then(|| parsed.origin().ascii_serialization())
}

/// Tracking parameters removed by [`clean_link`].
const TRACKING: &[&str] = &[
    "fbclid", "gclid", "gclsrc", "dclid", "msclkid", "yclid", "mc_cid", "mc_eid", "igshid", "_ga", "_gl", "ref_src", "ref_url",
    "wickedid", "vero_id", "oly_enc_id", "oly_anon_id", "spm", "si",
];

/// Removes `utm_*` and common click-id parameters. Other parameters keep their order.
pub fn clean_link(url: &str) -> String {
    let Ok(mut parsed) = Url::parse(url) else { return url.to_string() };
    let kept: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| {
            let k = k.to_ascii_lowercase();
            !(k.starts_with("utm_") || TRACKING.contains(&k.as_str()))
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        parsed.query_pairs_mut().clear().extend_pairs(kept);
    }
    parsed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DDG: &str = "https://duckduckgo.com/?q=%s";

    fn r(input: &str) -> Result<Target, String> {
        resolve(input, DDG, &[SiteSearch { keyword: "w".into(), url: "https://en.wikipedia.org/w/index.php?search=%s".into() }])
    }

    #[test]
    fn hostnames_become_https_and_local_hosts_http() {
        assert_eq!(r("example.com").unwrap(), Target::Url("https://example.com/".into()));
        assert_eq!(r("localhost:3000/app").unwrap(), Target::Url("http://localhost:3000/app".into()));
        assert_eq!(r("192.168.0.1").unwrap(), Target::Url("http://192.168.0.1/".into()));
    }

    #[test]
    fn words_and_sentences_search() {
        assert_eq!(r("rust").unwrap(), Target::Search("https://duckduckgo.com/?q=rust".into()));
        assert_eq!(r("what is rust.").unwrap(), Target::Search("https://duckduckgo.com/?q=what+is+rust.".into()));
        assert_eq!(r("a&b c").unwrap(), Target::Search("https://duckduckgo.com/?q=a%26b+c".into()));
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_are_files_not_searches_or_hosts() {
        for path in [r"D:\pages\index.html", "D:/pages/index.html", r#""D:\pages\index.html""#] {
            assert_eq!(r(path).unwrap(), Target::Url("file:///D:/pages/index.html".into()), "{path}");
        }
        assert_eq!(
            r(r"D:\local pages\résumé #100%.html").unwrap(),
            Target::Url("file:///D:/local%20pages/r%C3%A9sum%C3%A9%20%23100%25.html".into())
        );
        assert_eq!(
            r(r"\\files.example\share\a b#%.html").unwrap(),
            Target::Url("file://files.example/share/a%20b%23%25.html".into())
        );
    }

    #[test]
    fn explicit_file_urls_keep_their_escaping_and_fragments() {
        let url = "file:///D:/local%20pages/a%23%25.html#section";
        assert_eq!(r(url).unwrap(), Target::Url(url.into()));
    }

    #[test]
    fn site_search_keyword_takes_the_rest_as_query() {
        assert_eq!(
            r("w tea kettle").unwrap(),
            Target::Search("https://en.wikipedia.org/w/index.php?search=tea+kettle".into())
        );
    }

    #[test]
    fn script_schemes_are_refused_in_any_case() {
        for s in ["javascript:alert(1)", "JaVaScRiPt:alert(1)", "data:text/html,<b>", "vbscript:x"] {
            assert!(r(s).is_err(), "{s}");
        }
    }

    #[test]
    fn internal_urls_round_trip() {
        assert_eq!(to_navigation_url("sprig://settings"), "http://sprig.localhost/settings");
        assert_eq!(display_url("http://sprig.localhost/settings"), "sprig://settings");
        assert_eq!(r("about:settings").unwrap(), Target::Url("sprig://settings".into()));
        assert_eq!(r("").unwrap(), Target::Url(NEW_TAB.into()));
    }

    #[test]
    fn clean_link_drops_trackers_only() {
        assert_eq!(
            clean_link("https://a.com/p?id=3&utm_source=x&fbclid=1&q=a+b"),
            "https://a.com/p?id=3&q=a+b"
        );
        assert_eq!(clean_link("https://a.com/p?utm_medium=x"), "https://a.com/p");
    }
}
