//! Web apps: sites the user installed to open in a window of their own, with their own taskbar
//! button and Start menu shortcut. Kept per profile in `apps.json`; each app runs in the space it
//! was installed from, so it shares that space's sign-ins.

use crate::url;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WebApp {
    /// Lowercase letters, digits and dashes. Part of the taskbar identity and the `--app` flag,
    /// so it never changes after install, even when the app is renamed.
    pub id: String,
    pub name: String,
    /// The address the app window opens on.
    pub url: String,
    /// Data key of the space the app runs in.
    pub space: String,
}

impl WebApp {
    /// True when `target` stays in the app window: the same origin as the app's start address.
    /// Anything else opens in a browser window.
    pub fn in_scope(&self, target: &str) -> bool {
        url::origin(target).is_some_and(|o| Some(o) == url::origin(&self.url))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Apps {
    pub apps: Vec<WebApp>,
}

impl Apps {
    pub fn get(&self, id: &str) -> Option<&WebApp> {
        self.apps.iter().find(|a| a.id == id)
    }

    /// A new id for an app called `name` at `url`: the name as a slug, or the site's host when the
    /// name has no usable letters, with a number added when the id is taken.
    pub fn new_id(&self, name: &str, url: &str) -> String {
        let slug = |s: &str| {
            let mut out = String::new();
            for c in s.chars().flat_map(char::to_lowercase) {
                if c.is_ascii_alphanumeric() {
                    out.push(c);
                } else if !out.is_empty() && !out.ends_with('-') {
                    out.push('-');
                }
            }
            out.trim_end_matches('-').chars().take(40).collect::<String>().trim_end_matches('-').to_string()
        };
        let mut base = slug(name);
        if base.is_empty() {
            base = url::host(url).map(|h| slug(&h)).filter(|s| !s.is_empty()).unwrap_or_else(|| "app".into());
        }
        let mut id = base.clone();
        let mut n = 2;
        while self.get(&id).is_some() {
            id = format!("{base}-{n}");
            n += 1;
        }
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, url: &str) -> WebApp {
        WebApp { id: id.into(), name: id.into(), url: url.into(), space: "Personal".into() }
    }

    #[test]
    fn scope_is_the_start_address_origin() {
        let a = app("whatsapp", "https://web.whatsapp.com/");
        assert!(a.in_scope("https://web.whatsapp.com/send?phone=1"));
        assert!(!a.in_scope("https://www.whatsapp.com/"));
        assert!(!a.in_scope("http://web.whatsapp.com/"));
        assert!(!a.in_scope("https://example.com/"));
        assert!(!a.in_scope("not a url"));
        let local = app("dev", "http://localhost:3000/app");
        assert!(local.in_scope("http://localhost:3000/other"));
        assert!(!local.in_scope("http://localhost:3001/app"));
    }

    #[test]
    fn ids_are_slugs_unique_and_fall_back_to_the_host() {
        let mut apps = Apps::default();
        assert_eq!(apps.new_id("WhatsApp Web", "https://web.whatsapp.com/"), "whatsapp-web");
        apps.apps.push(app("whatsapp", "https://web.whatsapp.com/"));
        assert_eq!(apps.new_id("WhatsApp", "https://web.whatsapp.com/"), "whatsapp-2");
        assert_eq!(apps.new_id("日本語", "https://mail.example.com/"), "mail-example-com");
        assert_eq!(apps.new_id("  ", "about:blank"), "app");
    }
}
