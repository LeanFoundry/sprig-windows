use std::collections::HashMap;
use std::path::Path;

use serde_json::{Map, Value};

use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Icon {
    /// Pixel size from the icon map key; 0 when `default_icon` is a single unsized path.
    pub size: u32,
    pub path: String,
}

#[derive(Debug, Clone)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub manifest_version: u32,
    pub description: String,
    pub action_title: Option<String>,
    pub action_popup: Option<String>,
    /// Sorted by size ascending; falls back to the top-level `icons`.
    pub action_icons: Vec<Icon>,
    pub options_page: Option<String>,
    /// `side_panel.default_path`: the page Chrome shows in its side panel.
    pub side_panel: Option<String>,
    pub permissions: Vec<String>,
    pub host_permissions: Vec<String>,
}

/// Chromium accepts a UTF-8 BOM and comments in manifest.json and messages.json.
pub(crate) fn parse_json_lenient(bytes: &[u8]) -> Result<Value> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Manifest("not valid UTF-8".into()))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    Ok(serde_json::from_str(&strip_comments(text))?)
}

fn strip_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    let mut in_str = false;
    while let Some(c) = chars.next() {
        if in_str {
            out.push(c);
            match c {
                '\\' => {
                    if let Some(n) = chars.next() {
                        out.push(n);
                    }
                }
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match (c, chars.peek()) {
            ('"', _) => {
                in_str = true;
                out.push(c);
            }
            ('/', Some('/')) => {
                for n in chars.by_ref() {
                    if n == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            ('/', Some('*')) => {
                chars.next();
                let mut prev = '\0';
                for n in chars.by_ref() {
                    if prev == '*' && n == '/' {
                        break;
                    }
                    prev = n;
                }
                out.push(' ');
            }
            _ => out.push(c),
        }
    }
    out
}

fn load_messages(dir: &Path, default_locale: Option<&str>) -> HashMap<String, String> {
    let mut locales = Vec::new();
    if let Some(l) = default_locale {
        locales.push(l);
    }
    locales.push("en");
    for locale in locales {
        let Ok(bytes) = std::fs::read(dir.join("_locales").join(locale).join("messages.json")) else {
            continue;
        };
        let Ok(Value::Object(map)) = parse_json_lenient(&bytes) else {
            continue;
        };
        return map
            .into_iter()
            .filter_map(|(k, v)| {
                let msg = v.get("message")?.as_str()?.to_owned();
                Some((k.to_lowercase(), msg))
            })
            .collect();
    }
    HashMap::new()
}

/// Replaces every `__MSG_key__`; unknown keys become empty, as in Chromium.
fn localize(s: &str, messages: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("__MSG_") {
        let after = &rest[start + 6..];
        let Some(end) = after.find("__") else { break };
        out.push_str(&rest[..start]);
        if let Some(m) = messages.get(&after[..end].to_lowercase()) {
            out.push_str(m);
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

fn icons_from(v: Option<&Value>) -> Vec<Icon> {
    let mut icons: Vec<Icon> = match v {
        Some(Value::String(p)) => vec![Icon { size: 0, path: p.clone() }],
        Some(Value::Object(m)) => m
            .iter()
            .filter_map(|(k, v)| Some(Icon { size: k.trim().parse().ok()?, path: v.as_str()?.to_owned() }))
            .collect(),
        _ => Vec::new(),
    };
    icons.sort_by_key(|i| i.size);
    icons
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect())
        .unwrap_or_default()
}

fn str_field(obj: Option<&Map<String, Value>>, key: &str) -> Option<String> {
    obj?.get(key)?.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

pub fn read_manifest(dir: &Path) -> Result<Manifest> {
    let bytes = std::fs::read(dir.join("manifest.json"))?;
    let Value::Object(m) = parse_json_lenient(&bytes)? else {
        return Err(Error::Manifest("manifest.json is not a JSON object".into()));
    };
    let messages = load_messages(dir, m.get("default_locale").and_then(Value::as_str));
    let text = |key: &str| m.get(key).and_then(Value::as_str).map(|s| localize(s, &messages));

    let name = text("name").ok_or_else(|| Error::Manifest("missing name".into()))?;
    let version = m
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Manifest("missing version".into()))?
        .to_owned();
    let manifest_version = m
        .get("manifest_version")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| Error::Manifest("missing manifest_version".into()))?;

    let action = ["action", "browser_action", "page_action"]
        .iter()
        .find_map(|k| m.get(*k).and_then(Value::as_object));
    let mut action_icons = icons_from(action.and_then(|a| a.get("default_icon")));
    if action_icons.is_empty() {
        action_icons = icons_from(m.get("icons"));
    }
    let options_ui = m.get("options_ui").and_then(Value::as_object);

    Ok(Manifest {
        name,
        version,
        manifest_version,
        description: text("description").unwrap_or_default(),
        action_title: str_field(action, "default_title").map(|t| localize(&t, &messages)),
        action_popup: str_field(action, "default_popup"),
        action_icons,
        options_page: str_field(options_ui, "page").or_else(|| str_field(Some(&m), "options_page")),
        side_panel: str_field(m.get("side_panel").and_then(Value::as_object), "default_path"),
        permissions: strings(m.get("permissions")),
        host_permissions: strings(m.get("host_permissions")),
    })
}
