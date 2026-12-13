//! Site settings: answers a site's permission request from the stored decision, or asks the user
//! and remembers the answer for that site. Changed from the site card in the address field and
//! from Settings > Site settings.

use crate::app::{App, Prompt};
use serde_json::{json, Value};
use sprig_core::permissions::{Decision, KINDS};
use sprig_core::store;
use sprig_core::tabs::TabId;
use sprig_core::url;

impl App {
    /// A page asked for `kind`. Allowed and blocked sites get their answer at once.
    pub fn on_permission_request(&mut self, tab: TabId, id: u64, origin: String, kind: &'static str) {
        let host = url::host(&origin).unwrap_or(origin);
        match self.perms.decide(&host, kind) {
            Decision::Allow => sprig_engine::resolve_permission(id, true),
            Decision::Block => sprig_engine::resolve_permission(id, false),
            Decision::Ask => {
                self.pending_permissions.push(Prompt { id, origin: host, kind, tab });
                self.refresh_prompt();
            }
        }
    }

    /// The user answered a prompt. The answer is kept for the site, and other prompts from the
    /// same site for the same thing get it too.
    pub fn answer_permission(&mut self, id: u64, allow: bool) {
        let Some(p) = self.pending_permissions.iter().find(|p| p.id == id).cloned() else {
            sprig_engine::resolve_permission(id, allow);
            return;
        };
        let decision = if allow { Decision::Allow } else { Decision::Block };
        if self.perms.set_site(&p.origin, p.kind, decision).is_ok() {
            self.store_in_profiles(&p.origin, p.kind, Some(allow));
            self.save_site_permissions();
        }
        let (same, rest): (Vec<_>, Vec<_>) = self.pending_permissions.drain(..).partition(|q| q.origin == p.origin && q.kind == p.kind);
        self.pending_permissions = rest;
        for q in same {
            sprig_engine::resolve_permission(q.id, allow);
        }
        self.refresh_prompt();
    }

    fn save_site_permissions(&mut self) {
        let _ = store::save(&self.paths.site_permissions(), &self.perms);
        self.dirty_state = true;
        self.refresh_settings_pages();
    }

    /// `{cmd: "site-set", host, kind, decision}`, `{cmd: "site-default", kind, decision}` or
    /// `{cmd: "site-forget", host}` from the site card or the settings page.
    pub fn on_site_command(&mut self, msg: &Value) -> Result<(), String> {
        let decision = || serde_json::from_value::<Decision>(msg["decision"].clone()).map_err(|_| "unknown decision".to_string());
        let host = msg["host"].as_str().unwrap_or("");
        let kind = msg["kind"].as_str().unwrap_or("");
        match msg["cmd"].as_str().unwrap_or("") {
            "site-set" => {
                let d = decision()?;
                self.perms.set_site(host, kind, d)?;
                self.store_in_profiles(host, kind, match d {
                    Decision::Allow => Some(true),
                    Decision::Block => Some(false),
                    Decision::Ask => None,
                });
            }
            "site-default" => self.perms.set_default(kind, decision()?)?,
            "site-forget" => {
                let kinds: Vec<String> = self.perms.sites.get(host).map(|m| m.keys().cloned().collect()).unwrap_or_default();
                self.perms.forget_site(host);
                for k in kinds {
                    self.store_in_profiles(host, &k, None);
                }
            }
            other => return Err(format!("unknown command {other}")),
        }
        self.save_site_permissions();
        Ok(())
    }

    /// Writes a change of a site's own answer into every profile that has written answers for an
    /// origin of that site (see `sprig_engine::store_site_permission`).
    fn store_in_profiles(&self, host: &str, kind: &str, allow: Option<bool>) {
        for si in 0..self.spaces.len() {
            let Some(view) = self.profile_view(si) else { continue };
            for origin in &self.spaces[si].perm_origins {
                if url::host(origin).as_deref() == Some(host) {
                    sprig_engine::store_site_permission(view, origin, kind, allow);
                }
            }
        }
    }

    /// A page of space `si` reached `page_url`. The first time the space sees its origin, every
    /// kind is written for that origin: the site's own answer, or back to asking, so the profile
    /// also forgets an answer removed while the space had no page.
    pub fn store_origin_permissions(&mut self, si: usize, tab: TabId, page_url: &str) {
        let (Some(origin), Some(host)) = (url::origin(page_url), url::host(page_url)) else { return };
        if !self.spaces[si].perm_origins.insert(origin.clone()) {
            return;
        }
        let Some(view) = self.spaces[si].views.get(&tab) else { return };
        for (kind, _) in KINDS {
            let allow = self.perms.site(&host, kind).and_then(|d| match d {
                Decision::Allow => Some(true),
                Decision::Block => Some(false),
                Decision::Ask => None,
            });
            sprig_engine::store_site_permission(view, &origin, kind, allow);
        }
    }

    /// For the site card: every kind with this site's own answer (`null` follows the default).
    pub fn site_state(&self) -> Value {
        let Some(host) = self.page_host() else { return Value::Null };
        let kinds: Vec<Value> = KINDS
            .iter()
            .map(|(k, _)| json!({ "kind": k, "site": self.perms.site(&host, k), "default": self.perms.default_for(k) }))
            .collect();
        json!({ "host": host, "kinds": kinds })
    }

    /// For the settings page.
    pub fn site_payload(&self) -> Value {
        let kinds: Vec<Value> = KINDS.iter().map(|(k, _)| json!({ "kind": k, "default": self.perms.default_for(k) })).collect();
        json!({ "kinds": kinds, "sites": self.perms.sites })
    }
}
