use std::cmp::Ordering;

use crate::http::fetch;
use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub id: String,
    pub version: String,
    pub codebase: String,
}

fn parts(v: &str) -> Vec<u64> {
    v.trim().split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// True when dotted-numeric version `a` is greater than `b` (missing parts count as 0).
pub fn version_newer(a: &str, b: &str) -> bool {
    let (a, b) = (parts(a), parts(b));
    for i in 0..a.len().max(b.len()) {
        match a.get(i).unwrap_or(&0).cmp(b.get(i).unwrap_or(&0)) {
            Ordering::Equal => continue,
            o => return o == Ordering::Greater,
        }
    }
    false
}

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Start tags in document order as (name, attributes); enough for gupdate responses.
fn start_tags(xml: &str) -> Vec<(&str, Vec<(&str, String)>)> {
    let mut tags = Vec::new();
    let mut rest = xml;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        let Some(gt) = rest.find('>') else { break };
        let body = &rest[..gt];
        rest = &rest[gt + 1..];
        if body.starts_with(['/', '?', '!']) {
            continue;
        }
        let body = body.trim_end_matches('/');
        let name_end = body.find(char::is_whitespace).unwrap_or(body.len());
        let name = &body[..name_end];
        let mut attrs = Vec::new();
        let mut a = &body[name_end..];
        while let Some(eq) = a.find('=') {
            let key = a[..eq].trim();
            let after = a[eq + 1..].trim_start();
            let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else { break };
            let Some(close) = after[1..].find(q) else { break };
            attrs.push((key, unescape(&after[1..1 + close])));
            a = &after[close + 2..];
        }
        tags.push((name, attrs));
    }
    tags
}

fn attr<'a>(attrs: &'a [(&str, String)], key: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| *k == key).map(|(_, v)| v.as_str())
}

pub(crate) fn parse_update_response(xml: &str, installed: &[(String, String)]) -> Vec<UpdateInfo> {
    let mut out = Vec::new();
    let mut app: Option<String> = None;
    for (name, attrs) in start_tags(xml) {
        match name {
            "app" => app = attr(&attrs, "appid").map(str::to_ascii_lowercase),
            "updatecheck" => {
                let Some(id) = app.as_deref() else { continue };
                if attr(&attrs, "status") != Some("ok") {
                    continue;
                }
                let (Some(version), Some(codebase)) = (attr(&attrs, "version"), attr(&attrs, "codebase")) else {
                    continue;
                };
                let newer = installed
                    .iter()
                    .any(|(iid, iv)| iid.eq_ignore_ascii_case(id) && version_newer(version, iv));
                if newer {
                    out.push(UpdateInfo { id: id.to_owned(), version: version.to_owned(), codebase: codebase.to_owned() });
                }
            }
            _ => {}
        }
    }
    out
}

/// Asks the Web Store update service about every installed extension in one request.
pub fn check_updates(installed: &[(String, String)], prodversion: &str) -> Result<Vec<UpdateInfo>> {
    if installed.is_empty() {
        return Ok(Vec::new());
    }
    let mut url = format!(
        "https://clients2.google.com/service/update2/crx?response=updatecheck&prodversion={prodversion}&acceptformat=crx3"
    );
    for (id, version) in installed {
        url.push_str(&format!("&x=id%3D{id}%26v%3D{version}%26uc"));
    }
    let body = fetch(&url)?;
    let xml = String::from_utf8(body).map_err(|_| Error::Http("update response is not UTF-8".into()))?;
    Ok(parse_update_response(&xml, installed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gupdate_response() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<gupdate xmlns="http://www.google.com/update2/response" protocol="2.0" server="prod">
  <daystart elapsed_days="7000" elapsed_seconds="100"/>
  <app appid="aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" cohort="1::" status="ok">
    <updatecheck codebase="https://example.com/a.crx?x=1&amp;y=2" fp="1.x" hash_sha256="00" size="10" status="ok" version="2.0"/>
  </app>
  <app appid="bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb" status="ok">
    <updatecheck status="noupdate"/>
  </app>
  <app appid="cccccccccccccccccccccccccccccccc" status="ok">
    <updatecheck codebase='https://example.com/c.crx' status='ok' version='1.0'/>
  </app>
</gupdate>"#;
        let installed = [
            ("a".repeat(32), "1.9".to_string()),
            ("b".repeat(32), "1.0".to_string()),
            ("c".repeat(32), "1.0".to_string()),
        ];
        assert_eq!(
            parse_update_response(xml, &installed),
            [UpdateInfo {
                id: "a".repeat(32),
                version: "2.0".into(),
                codebase: "https://example.com/a.crx?x=1&y=2".into(),
            }]
        );
    }
}
