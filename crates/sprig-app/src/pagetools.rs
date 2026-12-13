//! Reader view, Dusk (dark pages) and Curtain (hidden elements): the per-site page tools.
//!
//! Dusk and Curtain keep their rules by host (`dusk.json`, `hidden.json`) and reach pages through one
//! script per WebView, registered with `AddScriptToExecuteOnDocumentCreated`, so a rule is in force
//! before the page draws. When a rule changes, the script is registered again and run once on the
//! page that is open, so the change shows without a reload.

use crate::app::{App, UserEvent};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sprig_core::paths::Paths;
use sprig_core::store;
use sprig_core::url;
use webview2_com::AddScriptToExecuteOnDocumentCreatedCompletedHandler;
use windows_core::HSTRING;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, RwLock};

const READER_JS: &str = include_str!("pagejs/reader.js");
const TOOLS_JS: &str = include_str!("pagejs/tools.js");
const PICKER_JS: &str = include_str!("pagejs/picker.js");

/// One hidden element: the selector, how it read when it was hidden, and when.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Veil {
    pub selector: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub date: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct DuskFile {
    sites: BTreeSet<String>,
}

/// The document-created script of one WebView, as the browser knows it.
#[derive(Default)]
struct Slot {
    generation: u64,
    id: Option<String>,
    /// Scripts that were registered after a newer one superseded them; removed on the next round.
    stale: Vec<String>,
}

pub struct PageTools {
    /// Host -> hidden elements (`hidden.json`).
    pub hidden: BTreeMap<String, Vec<Veil>>,
    /// Hosts whose pages are darkened (`dusk.json`).
    pub dusk: BTreeSet<String>,
    /// Audio and video wait for a click (the `block_autoplay` setting).
    pub no_autoplay: bool,
    /// Browsers mark misspelled words in text fields (the `spellcheck` setting).
    pub spellcheck: bool,
    slots: Arc<Mutex<HashMap<(u64, u64), Slot>>>,
}

static INIT_SCRIPT: RwLock<String> = RwLock::new(String::new());

/// The script every new WebView starts with. It carries the rules as they were when the WebView was
/// made; `refresh_page_tools` registers newer copies that run after it and win.
pub fn init_script() -> String {
    INIT_SCRIPT.read().unwrap().clone()
}

impl PageTools {
    pub fn load(paths: &Paths, settings: &sprig_core::settings::Settings) -> PageTools {
        let hidden: BTreeMap<String, Vec<Veil>> = store::load(&paths.hidden_elements());
        let dusk: DuskFile = store::load(&paths.dusk_sites());
        let tools = PageTools {
            hidden,
            dusk: dusk.sites,
            no_autoplay: settings.block_autoplay,
            spellcheck: settings.spellcheck,
            slots: Arc::default(),
        };
        tools.publish();
        tools
    }

    fn publish(&self) {
        *INIT_SCRIPT.write().unwrap() = self.script();
    }

    fn rules(&self) -> Value {
        let hidden: BTreeMap<&String, Vec<&String>> = self.hidden.iter().map(|(h, v)| (h, v.iter().map(|x| &x.selector).collect())).collect();
        json!({ "dusk": self.dusk, "hidden": hidden, "noautoplay": self.no_autoplay, "spellcheck": self.spellcheck })
    }

    fn script(&self) -> String {
        format!("{TOOLS_JS}({});", self.rules())
    }

    /// For the settings page: what is hidden where, and which sites are darkened.
    pub fn payload(&self) -> Value {
        json!({ "hidden": self.hidden, "dusk": self.dusk })
    }
}

/// Registers `script` for new documents of `view`, replacing the one registered before.
fn register(slots: &Arc<Mutex<HashMap<(u64, u64), Slot>>>, key: (u64, u64), view: &wry::WebView, script: &str) {
    let (generation, old) = {
        let mut map = slots.lock().unwrap();
        let slot = map.entry(key).or_default();
        slot.generation += 1;
        let mut old = std::mem::take(&mut slot.stale);
        old.extend(slot.id.take());
        (slot.generation, old)
    };
    for id in old {
        if let Some(core) = sprig_engine::core(view) {
            let _ = unsafe { core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id)) };
        }
    }
    let Some(core) = sprig_engine::core(view) else { return };
    let slots = slots.clone();
    let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |result, id: String| {
        if result.is_ok() {
            if let Some(slot) = slots.lock().unwrap().get_mut(&key) {
                if slot.generation == generation {
                    slot.id = Some(id);
                } else {
                    slot.stale.push(id);
                }
            }
        }
        Ok(())
    }));
    let _ = unsafe { core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(script), &handler) };
}

/// Selectors go into a stylesheet. The page parses each one alone, so a bad one only loses itself;
/// this keeps out anything that is plainly not a selector.
fn valid_selector(s: &str) -> bool {
    !s.is_empty() && s.len() <= 400 && !s.contains(['{', '}', '\n', '\r'])
}

impl App {
    /// Host of the active tab when it is a web page.
    pub fn page_host(&self) -> Option<String> {
        let tab = self.active_tab().and_then(|id| self.space().tabs.get(id))?;
        web_host(&tab.url)
    }

    /// State for the menu in the chrome strip.
    pub fn push_page_state(&self) {
        let host = self.page_host();
        let internal = self.active_tab().and_then(|id| self.space().tabs.get(id)).is_none_or(|t| url::is_internal(&t.url));
        let page = json!({
            "reader": !internal,
            "web": host.is_some(),
            "dusk": host.as_ref().is_some_and(|h| self.tools.dusk.contains(h)),
            "hidden": host.as_ref().map_or(0, |h| self.tools.hidden.get(h).map_or(0, Vec::len)),
        });
        self.eval_chrome("state", &json!({ "page": page }));
    }

    /// Rules changed: every WebView in every window gets the new script, and the open pages run it now.
    pub fn refresh_page_tools(&mut self) {
        self.tools.publish();
        let script = self.tools.script();
        let mut live = std::collections::HashSet::new();
        for (space, _, views) in self.window_spaces() {
            for (id, view) in views {
                live.insert((space, id.0));
                register(&self.tools.slots, (space, id.0), view, &script);
                let _ = view.evaluate_script(&script);
            }
        }
        self.tools.slots.lock().unwrap().retain(|k, _| live.contains(k));
        self.dirty_state = true;
        self.refresh_settings_pages();
    }

    pub fn page_tool_command(&mut self, id: &str) {
        match id {
            "reader" => self.toggle_reader(),
            "dark-page" => self.toggle_dusk(),
            "hide-element" => self.start_picker(),
            _ => {}
        }
    }

    fn toggle_reader(&mut self) {
        let dark = self.dark();
        let Some(tab) = self.active_tab().and_then(|id| self.space().tabs.get(id)) else { return };
        if url::is_internal(&tab.url) {
            return;
        }
        if let Some(view) = self.active_view() {
            let _ = view.evaluate_script(&format!("{READER_JS}({});", json!({ "dark": dark })));
            let _ = view.focus();
        }
    }

    fn toggle_dusk(&mut self) {
        let Some(host) = self.page_host() else { return };
        let on = !self.tools.dusk.contains(&host);
        self.set_dusk(&host, on);
    }

    pub fn set_dusk(&mut self, host: &str, on: bool) {
        let changed = if on { self.tools.dusk.insert(host.to_string()) } else { self.tools.dusk.remove(host) };
        if !changed {
            return;
        }
        let _ = store::save(&self.paths.dusk_sites(), &DuskFile { sites: self.tools.dusk.clone() });
        self.refresh_page_tools();
    }

    /// Starts the element picker on the active page. A second call cancels it.
    fn start_picker(&mut self) {
        let Some(host) = self.page_host() else { return };
        let (Some(tab), space) = (self.active_tab(), self.space().id) else { return };
        let proxy = self.proxy.clone();
        let Some(view) = self.active_view() else { return };
        let _ = view.focus();
        let params = json!({ "expression": PICKER_JS, "awaitPromise": true, "returnByValue": true }).to_string();
        sprig_engine::cdp(view, "Runtime.evaluate", &params, move |result| {
            let Ok(text) = result else { return };
            let Ok(reply) = serde_json::from_str::<Value>(&text) else { return };
            let value = &reply["result"]["value"];
            if value["selector"].is_string() {
                let body = json!({ "cmd": "curtain-add", "host": host, "selector": value["selector"], "label": value["label"] }).to_string();
                let _ = proxy.send_event(UserEvent::Internal { space, tab, body });
            }
        });
    }

    /// Messages from the picker and the settings page.
    pub fn on_page_tools(&mut self, msg: &Value) {
        match msg["cmd"].as_str().unwrap_or("") {
            "curtain-add" => {
                let (Some(host), Some(selector)) = (msg["host"].as_str(), msg["selector"].as_str()) else { return };
                if host.is_empty() || !valid_selector(selector) {
                    return;
                }
                let list = self.tools.hidden.entry(host.to_string()).or_default();
                if list.iter().any(|v| v.selector == selector) {
                    return;
                }
                let label: String = msg["label"].as_str().unwrap_or("").chars().take(120).collect();
                list.push(Veil { selector: selector.to_string(), label, date: sprig_core::now_secs() });
                self.save_hidden();
            }
            "curtain-remove" => {
                let (Some(host), Some(selector)) = (msg["host"].as_str(), msg["selector"].as_str()) else { return };
                if let Some(list) = self.tools.hidden.get_mut(host) {
                    list.retain(|v| v.selector != selector);
                    if list.is_empty() {
                        self.tools.hidden.remove(host);
                    }
                    self.save_hidden();
                }
            }
            "curtain-clear" => {
                if let Some(host) = msg["host"].as_str() {
                    if self.tools.hidden.remove(host).is_some() {
                        self.save_hidden();
                    }
                }
            }
            "dusk-set" => {
                if let (Some(host), Some(on)) = (msg["host"].as_str(), msg["on"].as_bool()) {
                    self.set_dusk(host, on);
                }
            }
            _ => {}
        }
    }

    fn save_hidden(&mut self) {
        let _ = store::save(&self.paths.hidden_elements(), &self.tools.hidden);
        self.refresh_page_tools();
    }
}

/// Host of an http(s) address, without `www.`.
fn web_host(address: &str) -> Option<String> {
    if address.starts_with("http://") || address.starts_with("https://") {
        url::host(address)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selectors_cannot_close_a_rule() {
        assert!(valid_selector("#ad > div.banner:nth-of-type(2)"));
        assert!(!valid_selector("a{}body{display:none}"));
        assert!(!valid_selector(""));
    }

    #[test]
    fn web_hosts_drop_www_and_skip_internal_pages() {
        assert_eq!(web_host("https://www.example.com/a"), Some("example.com".into()));
        assert_eq!(web_host("sprig://settings"), None);
    }
}
