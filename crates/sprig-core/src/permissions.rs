//! Site settings: what a site may use (camera, microphone, notifications, ...). Each kind has a
//! default, and a site can have its own answer that overrides it. Kept in `permissions.json`.
//! Only changes are stored, so a new built-in default reaches users who never touched it.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Ask,
    Allow,
    Block,
}

/// The kinds a site can be asked about, in the order the settings page lists them, with their
/// built-in defaults. Notifications are mostly unwanted, so they are blocked until allowed per
/// site; so is everything that reaches devices or private data. The rest ask.
pub const KINDS: &[(&str, Decision)] = &[
    ("notifications", Decision::Block),
    ("camera", Decision::Block),
    ("microphone", Decision::Block),
    ("location", Decision::Block),
    ("clipboard", Decision::Block),
    ("motion sensors", Decision::Block),
    ("automatic downloads", Decision::Ask),
    ("file editing", Decision::Ask),
    ("autoplay", Decision::Ask),
    ("fonts", Decision::Ask),
    ("midi devices", Decision::Ask),
    ("window management", Decision::Ask),
    ("storage and other", Decision::Ask),
];

pub fn is_kind(kind: &str) -> bool {
    KINDS.iter().any(|(k, _)| *k == kind)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SitePermissions {
    /// Kind -> default, only where the user changed it.
    pub defaults: BTreeMap<String, Decision>,
    /// Host -> kind -> Allow or Block.
    pub sites: BTreeMap<String, BTreeMap<String, Decision>>,
}

impl SitePermissions {
    pub fn default_for(&self, kind: &str) -> Decision {
        if let Some(d) = self.defaults.get(kind) {
            return *d;
        }
        KINDS.iter().find(|(k, _)| *k == kind).map_or(Decision::Ask, |(_, d)| *d)
    }

    /// The site's own answer, if it has one.
    pub fn site(&self, host: &str, kind: &str) -> Option<Decision> {
        self.sites.get(host).and_then(|m| m.get(kind)).copied()
    }

    /// What to do when `host` asks for `kind`. Kinds Sprig does not name always ask, because one
    /// answer must not cover several unrelated permissions.
    pub fn decide(&self, host: &str, kind: &str) -> Decision {
        if !is_kind(kind) {
            return Decision::Ask;
        }
        self.site(host, kind).unwrap_or_else(|| self.default_for(kind))
    }

    /// Sets the site's own answer. `Ask` removes it, so the site follows the default again.
    pub fn set_site(&mut self, host: &str, kind: &str, decision: Decision) -> Result<(), String> {
        if !is_kind(kind) {
            return Err(format!("unknown permission: {kind}"));
        }
        if host.is_empty() || host.len() > 253 {
            return Err("not a site".into());
        }
        if decision == Decision::Ask {
            if let Some(m) = self.sites.get_mut(host) {
                m.remove(kind);
                if m.is_empty() {
                    self.sites.remove(host);
                }
            }
        } else {
            self.sites.entry(host.to_string()).or_default().insert(kind.to_string(), decision);
        }
        Ok(())
    }

    pub fn set_default(&mut self, kind: &str, decision: Decision) -> Result<(), String> {
        let builtin = KINDS.iter().find(|(k, _)| *k == kind).map(|(_, d)| *d).ok_or_else(|| format!("unknown permission: {kind}"))?;
        if decision == builtin {
            self.defaults.remove(kind);
        } else {
            self.defaults.insert(kind.to_string(), decision);
        }
        Ok(())
    }

    pub fn forget_site(&mut self, host: &str) {
        self.sites.remove(host);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Decision::*;

    #[test]
    fn site_answers_override_defaults_and_ask_restores_the_default() {
        let mut p = SitePermissions::default();
        assert_eq!(p.decide("a.test", "notifications"), Block);
        assert_eq!(p.decide("a.test", "microphone"), Block, "every named kind starts blocked");
        p.set_site("a.test", "notifications", Allow).unwrap();
        assert_eq!((p.decide("a.test", "notifications"), p.decide("b.test", "notifications")), (Allow, Block));
        p.set_site("a.test", "notifications", Ask).unwrap();
        assert_eq!(p.decide("a.test", "notifications"), Block);
        assert!(p.sites.is_empty(), "an emptied site is dropped");
    }

    #[test]
    fn defaults_store_only_changes() {
        let mut p = SitePermissions::default();
        p.set_default("camera", Ask).unwrap();
        assert_eq!(p.decide("x.test", "camera"), Ask);
        p.set_default("camera", Block).unwrap();
        assert!(p.defaults.is_empty(), "a default back at its built-in value is not stored");
    }

    #[test]
    fn unnamed_kinds_always_ask_and_cannot_be_stored() {
        let mut p = SitePermissions::default();
        assert!(p.set_site("a.test", "site permission", Allow).is_err());
        assert!(p.set_default("site permission", Allow).is_err());
        assert_eq!(p.decide("a.test", "site permission"), Ask);
    }
}
