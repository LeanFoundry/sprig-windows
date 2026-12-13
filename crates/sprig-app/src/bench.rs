//! Test harness: with `SPRIG_PROBE=<world>` the app listens on `\\.\pipe\sprig-bench-<world>`.
//! A client sends one JSON line `{"verb": "...", ...}` and gets one JSON line back,
//! `{"ok":true,"result":...}` or `{"ok":false,"error":"..."}`.

use crate::app::{App, UserEvent};
use base64::Engine as _;
use serde_json::{json, Value};
use sprig_core::tabs::TabId;
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;
use windows::core::HSTRING;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{FlushFileBuffers, ReadFile, WriteFile, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT};
use winit::event_loop::EventLoopProxy;


pub struct Request {
    pub body: Value,
    pub reply: Sender<String>,
}

pub fn start(world: &str, proxy: EventLoopProxy<UserEvent>) {
    let name = format!(r"\\.\pipe\sprig-bench-{world}");
    std::thread::spawn(move || {
        // One instance for the whole run. Closing it after each request would leave a gap in
        // which a client that connects finds no pipe at all.
        let pipe = unsafe {
            CreateNamedPipeW(&HSTRING::from(name.as_str()), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, 1, 1 << 16, 1 << 16, 0, None)
        };
        if pipe.is_invalid() {
            crate::log("cannot create the bench pipe");
            return;
        }
        loop {
            serve_one(pipe, &proxy);
        }
    });
}

fn serve_one(pipe: HANDLE, proxy: &EventLoopProxy<UserEvent>) {
    unsafe {
        // An error here means the client connected before this call, which is fine.
        let _ = ConnectNamedPipe(pipe, None);
        let line = read_line(pipe);
        let response = match serde_json::from_str::<Value>(&line) {
            Err(e) => json!({ "ok": false, "error": format!("bad request: {e}") }).to_string(),
            Ok(body) => {
                let (tx, rx) = channel();
                if proxy.send_event(UserEvent::Bench(Request { body, reply: tx })).is_err() {
                    json!({ "ok": false, "error": "app is closing" }).to_string()
                } else {
                    rx.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| json!({ "ok": false, "error": "timed out" }).to_string())
                }
            }
        };
        let mut data = response.into_bytes();
        data.push(b'\n');
        let mut written = 0;
        while written < data.len() {
            let mut n = 0u32;
            if WriteFile(pipe, Some(&data[written..]), Some(&mut n), None).is_err() || n == 0 {
                break;
            }
            written += n as usize;
        }
        let _ = FlushFileBuffers(pipe);
        let _ = DisconnectNamedPipe(pipe);
    }
}

pub(crate) unsafe fn read_line(pipe: HANDLE) -> String {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let mut n = 0u32;
        if unsafe { ReadFile(pipe, Some(&mut buf), Some(&mut n), None) }.is_err() || n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n as usize]);
        if out.contains(&b'\n') {
            break;
        }
    }
    String::from_utf8_lossy(&out).trim().to_string()
}

fn ok(reply: &Sender<String>, result: Value) {
    let _ = reply.send(json!({ "ok": true, "result": result }).to_string());
}

fn fail(reply: &Sender<String>, error: impl std::fmt::Display) {
    let _ = reply.send(json!({ "ok": false, "error": error.to_string() }).to_string());
}

impl App {
    fn view_for(&self, target: &str) -> Option<&wry::WebView> {
        match target {
            "chrome" => self.chrome.as_ref(),
            "popup" => self.popup.as_ref().map(|p| &p.view),
            "panel" => self.side_panel.as_ref().map(|p| &p.view),
            _ => self.active_view(),
        }
    }

    pub fn on_bench(&mut self, req: Request) {
        let Request { body, reply } = req;
        let verb = body["verb"].as_str().unwrap_or("").to_string();
        let target = body["target"].as_str().unwrap_or("page").to_string();
        match verb.as_str() {
            "state" => ok(&reply, self.bench_state()),
            "tab.list" => ok(&reply, self.bench_state()["tabs"].clone()),
            "tab.new" => {
                let id = self.new_tab(body["url"].as_str().unwrap_or("sprig://newtab"), true);
                ok(&reply, json!(id.0));
            }
            // What a click on the newest site notification does (Windows can't be made to click one).
            "notification.click" => match crate::toast::newest() {
                Some(event) => {
                    let _ = self.proxy.send_event(event);
                    ok(&reply, Value::Null)
                }
                None => fail(&reply, "no notification shown"),
            },
            "tab.activate" => match body["id"].as_u64() {
                Some(id) => {
                    self.activate_tab(TabId(id));
                    ok(&reply, Value::Null)
                }
                None => fail(&reply, "id missing"),
            },
            "tab.close" => match body["id"].as_u64() {
                Some(id) => {
                    self.close_tab(TabId(id));
                    ok(&reply, Value::Null)
                }
                None => fail(&reply, "id missing"),
            },
            "windows" => ok(&reply, self.bench_windows()),
            "window.focus" => match body["id"].as_u64().and_then(|id| self.parked.iter().position(|w| w.id == id)) {
                Some(k) => {
                    self.switch_window(k);
                    if let Some(w) = &self.window {
                        w.focus_window();
                    }
                    ok(&reply, Value::Null)
                }
                None if body["id"].as_u64() == Some(self.win_id) => ok(&reply, Value::Null),
                None => fail(&reply, "no such window"),
            },
            "window.new" => {
                self.win_ops.push(crate::wins::WinOp::New);
                ok(&reply, Value::Null)
            }
            "window.close" => {
                self.win_ops.push(crate::wins::WinOp::Close(body["id"].as_u64().unwrap_or(self.win_id)));
                ok(&reply, Value::Null)
            }
            // Moves a tab to a new window; `x`, `y` (physical screen px) is where it was dropped.
            "tab.detach" => match body["id"].as_u64().map(TabId).and_then(|t| Some((t, self.window_of(t)?))) {
                Some((tab, from)) => {
                    let at = body["x"].as_i64().zip(body["y"].as_i64()).map(|(x, y)| (x as i32, y as i32));
                    self.win_ops.push(crate::wins::WinOp::Detach { from, tab, at });
                    ok(&reply, Value::Null)
                }
                None => fail(&reply, "no such tab"),
            },
            "tab.attach" => match (body["id"].as_u64().map(TabId).and_then(|t| Some((t, self.window_of(t)?))), body["window"].as_u64()) {
                (Some((tab, from)), Some(to)) => {
                    self.win_ops.push(crate::wins::WinOp::Attach { from, tab, to, x: body["x"].as_f64() });
                    ok(&reply, Value::Null)
                }
                _ => fail(&reply, "id or window missing"),
            },
            // As if the strip reported tab `id` dragged out of its row and let go at screen
            // point `x`, `y` (physical px).
            "tab.drop" => match (body["id"].as_u64().map(TabId), body["x"].as_i64(), body["y"].as_i64()) {
                (Some(tab), Some(x), Some(y)) => {
                    self.in_window_of(tab, |a| a.tab_dropped_at(tab, (x as i32, y as i32)));
                    ok(&reply, Value::Null)
                }
                _ => fail(&reply, "id, x or y missing"),
            },
            // As if the strip reported tab `id` dragged outside its row with the mouse at screen
            // point `x`, `y` (physical px); without a point, as if the drag ended.
            "tab.drag" => match (body["id"].as_u64().map(TabId), body["x"].as_i64(), body["y"].as_i64()) {
                (Some(tab), Some(x), Some(y)) => {
                    self.in_window_of(tab, |a| a.tab_drag_over_at(tab, (x as i32, y as i32)));
                    ok(&reply, Value::Null)
                }
                (Some(_), None, None) => {
                    self.tab_drag_end();
                    ok(&reply, Value::Null)
                }
                _ => fail(&reply, "id missing"),
            },
            "nav" => {
                self.navigate_active(body["url"].as_str().unwrap_or(""));
                ok(&reply, Value::Null);
            }
            "cmd" => {
                let id = body["id"].as_str().unwrap_or("").to_string();
                // Commands are `&'static str` inside the app; the id table owns the names.
                match crate::commands::COMMANDS.iter().find(|c| c.id == id) {
                    Some(c) => {
                        self.run_command(c.id);
                        ok(&reply, Value::Null)
                    }
                    None => fail(&reply, format!("unknown command {id}")),
                }
            }
            "ui" => {
                // Acts as if the chrome strip had posted this message.
                let message = body["message"].to_string();
                self.on_chrome(&message);
                ok(&reply, Value::Null);
            }
            "internal" => {
                let message = body["message"].to_string();
                if let (Some(space), Some(tab)) = (Some(self.space().id), self.active_tab()) {
                    self.on_internal(space, tab, &message);
                }
                ok(&reply, Value::Null);
            }
            "eval" => {
                let js = body["js"].as_str().unwrap_or("").to_string();
                match self.view_for(&target) {
                    Some(view) => {
                        let tx = reply.clone();
                        let started = view.evaluate_script_with_callback(&js, move |result| {
                            let parsed = serde_json::from_str::<Value>(&result).unwrap_or(Value::String(result));
                            ok(&tx, parsed);
                        });
                        if let Err(e) = started {
                            fail(&reply, e);
                        }
                    }
                    None => fail(&reply, "no such page"),
                }
            }
            "cdp" => {
                // Raw DevTools protocol call on the page, for real (trusted) input events and the like.
                let method = body["method"].as_str().unwrap_or("").to_string();
                let params = if body["params"].is_null() { "{}".to_string() } else { body["params"].to_string() };
                match self.view_for(&target) {
                    Some(view) => {
                        let tx = reply.clone();
                        sprig_engine::cdp(view, &method, &params, move |result| match result {
                            Ok(json) => ok(&tx, serde_json::from_str::<Value>(&json).unwrap_or(Value::String(json))),
                            Err(e) => fail(&tx, e),
                        });
                    }
                    None => fail(&reply, "no such page"),
                }
            }
            "shot" => {
                let path = body["path"].as_str().unwrap_or("").to_string();
                match self.view_for(&target) {
                    Some(view) => {
                        let tx = reply.clone();
                        sprig_engine::cdp(view, "Page.captureScreenshot", r#"{"format":"png"}"#, move |result| {
                            let saved = result.and_then(|json| {
                                let v: Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
                                let data = v["data"].as_str().ok_or("no image data")?;
                                let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
                                std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
                                Ok(path.clone())
                            });
                            match saved {
                                Ok(p) => ok(&tx, json!(p)),
                                Err(e) => fail(&tx, e),
                            }
                        });
                    }
                    None => fail(&reply, "no such page"),
                }
            }
            "resize" => {
                if let Some(w) = &self.window {
                    let (width, height) = (body["width"].as_f64().unwrap_or(1280.0), body["height"].as_f64().unwrap_or(820.0));
                    w.set_maximized(false);
                    let _ = w.request_inner_size(winit::dpi::LogicalSize::new(width, height));
                }
                ok(&reply, Value::Null);
            }
            "ext.install" => {
                self.ext_install(None, body["input"].as_str().unwrap_or(""));
                ok(&reply, Value::Null);
            }
            "ext.list" => ok(&reply, json!(self.ext.settings_list())),
            "ext.popup" => {
                let id = body["id"].as_str().unwrap_or("").to_string();
                let left = body["left"].as_f64().unwrap_or(600.0);
                let anchor = crate::app::PopupAnchor { left, right: body["right"].as_f64().unwrap_or(left + 32.0), bottom: body["bottom"].as_f64().unwrap_or(76.0) };
                self.open_extension_popup(&id, anchor);
                ok(&reply, Value::Null);
            }
            "popup.close" => {
                self.close_popup();
                ok(&reply, Value::Null);
            }
            "popup.eval" => match &self.popup {
                Some(p) => {
                    let tx = reply.clone();
                    let _ = p.view.evaluate_script_with_callback(body["js"].as_str().unwrap_or(""), move |result| {
                        ok(&tx, serde_json::from_str::<Value>(&result).unwrap_or(Value::String(result)));
                    });
                }
                None => fail(&reply, "no popup"),
            },
            "popup.shot" => match &self.popup {
                Some(p) => {
                    let (tx, path) = (reply.clone(), body["path"].as_str().unwrap_or("").to_string());
                    sprig_engine::cdp(&p.view, "Page.captureScreenshot", r#"{"format":"png"}"#, move |result| {
                        let saved = result.and_then(|json| {
                            let v: Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
                            let bytes = base64::engine::general_purpose::STANDARD.decode(v["data"].as_str().ok_or("no image data")?).map_err(|e| e.to_string())?;
                            std::fs::write(&path, bytes).map_err(|e| e.to_string())
                        });
                        match saved {
                            Ok(()) => ok(&tx, Value::Null),
                            Err(e) => fail(&tx, e),
                        }
                    });
                }
                None => fail(&reply, "no popup"),
            },
            "suggest" => {
                self.refresh_bookmark_cache();
                ok(&reply, json!(self.suggest_items(body["q"].as_str().unwrap_or(""))));
            }
            "import.scan" | "import.run" => {
                // `root` stands in for %LOCALAPPDATA% and %APPDATA%, so tests import fixture profiles.
                let roots = match body["root"].as_str() {
                    Some(dir) => sprig_core::import::Roots::single(std::path::Path::new(dir)),
                    None => crate::import::roots(),
                };
                if verb == "import.scan" {
                    ok(&reply, self.import_scan(&roots));
                } else {
                    self.import_run(&roots, body["id"].as_str(), crate::bookmarks::Asker::Bench(reply.clone()));
                }
            }
            "quit" => {
                self.quit = true;
                ok(&reply, Value::Null);
            }
            other => fail(&reply, format!("unknown verb {other}")),
        }
    }

    /// Every window, the current one first: its id, active space and that space's tabs in order.
    fn bench_windows(&self) -> Value {
        let describe = |id: u64, current: bool, window: Option<&winit::window::Window>, space: usize, tabs: Option<&sprig_core::tabs::TabList>, app: Option<&String>| {
            let rect = window.and_then(|w| {
                let p = w.inner_position().ok()?;
                let s = w.inner_size();
                Some([p.x, p.y, s.width as i32, s.height as i32])
            });
            json!({
                "id": id, "current": current, "space": space, "rect": rect, "app": app,
                "title": window.map(|w| w.title()),
                "tabs": tabs.map(|t| t.tabs.iter().map(|t| json!({ "id": t.id.0, "url": t.url })).collect::<Vec<_>>()).unwrap_or_default(),
                "active": tabs.and_then(|t| t.active).map(|a| a.0),
            })
        };
        let mut out = vec![describe(self.win_id, true, self.window.as_ref(), self.active_space, Some(&self.space().tabs), self.app.as_ref())];
        for w in &self.parked {
            let tabs = self.spaces.get(w.active_space).and_then(|s| w.spaces.get(&s.id)).map(|ws| &ws.tabs);
            out.push(describe(w.id, false, w.window.as_ref(), w.active_space, tabs, w.app.as_ref()));
        }
        json!(out)
    }

    fn bench_state(&self) -> Value {
        let tabs: Vec<Value> = self
            .space()
            .tabs
            .tabs
            .iter()
            .map(|t| {
                json!({
                    "id": t.id.0, "url": t.url, "title": t.title, "loading": t.loading, "pinned": t.pinned,
                    "sleeping": t.sleeping, "active": Some(t.id) == self.space().tabs.active, "has_view": self.space().views.contains_key(&t.id),
                })
            })
            .collect();
        let window = self.window.as_ref().map(|w| {
            let s = w.inner_size();
            json!({ "width": s.width, "height": s.height, "scale": w.scale_factor(), "maximized": w.is_maximized() })
        });
        json!({
            "window": window,
            "tabs": tabs,
            "space": self.active_space,
            "spaces": self.spaces.iter().map(|s| s.name.clone()).collect::<Vec<_>>(),
            "overlay": self.overlay,
            "popup": self.popup.as_ref().map(|p| json!({ "shown": p.shown, "size": [p.window.inner_size().width, p.window.inner_size().height] })),
            "downloads": self.downloads.iter().map(|d| json!({ "id": d.id, "filename": d.filename, "state": d.state, "received": d.received })).collect::<Vec<_>>(),
            "prompt": self.prompt.as_ref().map(|p| json!({ "id": p.id, "origin": p.origin, "kind": p.kind })),
            "strip": self.strip_css,
            "split": self.bench_split(),
        })
    }
}
