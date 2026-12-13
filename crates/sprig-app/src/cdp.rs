//! The DevTools Protocol port (`--remote-debugging-port=<n>`).
//!
//! Each space runs its own WebView2 browser process, and WebView2 cannot make a tab: a target
//! created over the protocol is a page with no window and no place in Sprig's tab strip. So Sprig
//! does not hand the port to WebView2. The spaces' browser processes listen on private ports
//! (`--remote-debugging-port=0`, read back from `EBWebView\DevToolsActivePort`), and this server
//! answers on the public port as one browser:
//!
//! - `/json/version`, `/json/list`, `/json/new`, `/json/close`, `/json/activate`, `/json/protocol`
//!   as Chrome serves them, with every space's targets in one list;
//! - the browser socket (`/devtools/browser/sprig`) joins one connection to every space's browser
//!   socket. Sessions are routed to the process they belong to; target events of all spaces reach
//!   the client;
//! - creating, closing and activating a target open, close and show a real Sprig tab (on the UI
//!   thread, through [`UserEvent::Cdp`]);
//! - `/devtools/page/<id>` connects straight to that page.
//!
//! A browser context is one space's profile and cannot be made on request, so
//! `Target.createBrowserContext` is refused; tools use the default context. `Browser.close` only
//! ends the connection: Sprig keeps running.
//!
//! Like Chrome, the server listens on 127.0.0.1 only, answers only requests whose Host is an IP
//! address or `localhost`, and refuses WebSocket connections from web pages (an `Origin` header).

use crate::app::{App, UserEvent};
use serde_json::{json, Value};
use sprig_core::tabs::TabId;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use tungstenite::protocol::{Role, WebSocketConfig};
use tungstenite::{Message, WebSocket};
use winit::event_loop::EventLoopProxy;
use wry::WebView;

const BROWSER_PATH: &str = "/devtools/browser/sprig";
/// How long a request waits for the UI thread to open or close a tab.
const UI_WAIT: Duration = Duration::from_secs(30);

/// The answer to a tab request: the tab's target id, or why there is none.
pub type Reply = Box<dyn FnOnce(Result<String, String>) + Send>;

pub enum TabOp {
    New { url: String },
    Close { target: String },
    Activate { target: String },
}

/// A tab change the server needs from the UI thread, which owns the WebViews.
pub struct Request {
    pub op: TabOp,
    pub reply: Reply,
}

#[derive(Clone)]
pub struct Hub(Arc<Shared>);

struct Shared {
    /// `EBWebView` folders of the spaces whose browser process was started in this run.
    spaces: Mutex<Vec<PathBuf>>,
    /// Target id of every tab page: its space and tab.
    tabs: Mutex<HashMap<String, (u64, TabId)>>,
    /// Tab pages whose target id is still being asked for (see [`Hub::register`]).
    pending: Mutex<usize>,
    settled: Condvar,
    proxy: Mutex<EventLoopProxy<UserEvent>>,
}

fn config() -> WebSocketConfig {
    // Screenshots of large pages run to tens of megabytes in one message.
    WebSocketConfig::default().max_message_size(None).max_frame_size(None)
}

impl Hub {
    /// Listens on `port`. Port 0 picks a free one and writes it to `<profile>\DevToolsActivePort`,
    /// as Chrome does in its data folder.
    pub fn start(port: u16, proxy: EventLoopProxy<UserEvent>, profile: &Path) -> Option<Hub> {
        let listener = match TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => l,
            Err(e) => {
                crate::log(&format!("cannot listen on DevTools port {port}: {e}"));
                return None;
            }
        };
        let actual = listener.local_addr().ok()?.port();
        let file = profile.join("DevToolsActivePort");
        if port == 0 {
            let _ = std::fs::write(&file, format!("{actual}\n{BROWSER_PATH}\n"));
        } else {
            let _ = std::fs::remove_file(&file);
        }
        let hub = Hub(Arc::new(Shared {
            spaces: Mutex::new(Vec::new()),
            tabs: Mutex::new(HashMap::new()),
            pending: Mutex::new(0),
            settled: Condvar::new(),
            proxy: Mutex::new(proxy),
        }));
        let h = hub.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let h = h.clone();
                std::thread::spawn(move || h.serve(stream));
            }
        });
        Some(hub)
    }

    /// Called before a space's browser process starts: it is to listen on a private port, which
    /// it writes to `<data>\EBWebView\DevToolsActivePort`. A file left by an earlier run is removed
    /// so its port is never taken for this run's.
    pub fn add_space(&self, data: &Path) {
        let dir = data.join("EBWebView");
        let mut spaces = self.0.spaces.lock().unwrap();
        if !spaces.contains(&dir) {
            let _ = std::fs::remove_file(dir.join("DevToolsActivePort"));
            spaces.push(dir);
        }
    }

    /// Private ports of the spaces' running browser processes.
    fn ports(&self) -> Vec<u16> {
        let spaces = self.0.spaces.lock().unwrap().clone();
        let mut ports: Vec<u16> = spaces
            .iter()
            .filter_map(|d| std::fs::read_to_string(d.join("DevToolsActivePort")).ok()?.lines().next()?.trim().parse().ok())
            .collect();
        ports.dedup();
        ports
    }

    /// Learns the target id of tab `tab`'s page. `reply` gets it once known.
    pub fn register(&self, view: &WebView, space: u64, tab: TabId, reply: Option<Reply>) {
        let mut reg = Registration::new(self, reply);
        sprig_engine::cdp(view, "Target.getTargetInfo", "{}", move |result| {
            let id = result
                .ok()
                .and_then(|j| serde_json::from_str::<Value>(&j).ok())
                .and_then(|v| v["targetInfo"]["targetId"].as_str().map(String::from));
            if let Some(id) = &id {
                reg.hub.0.tabs.lock().unwrap().insert(id.clone(), (space, tab));
            }
            if let Some(reply) = reg.reply.take() {
                reply(id.ok_or_else(|| "the tab has no DevTools target".to_string()));
            }
        });
    }

    /// Brackets the build of a tab's WebView: WebView2 announces the new target to clients while
    /// the build is still running, before [`Hub::register`] can start, so lookups wait for it too.
    pub fn building(&self, started: bool) {
        let mut pending = self.0.pending.lock().unwrap();
        if started {
            *pending += 1;
        } else {
            *pending -= 1;
            drop(pending);
            self.0.settled.notify_all();
        }
    }
}

/// One registration in flight. Dropping it settles the count and answers the reply even when
/// WebView2 drops the completion handler without calling it, so waiters never hang on it.
struct Registration {
    hub: Hub,
    reply: Option<Reply>,
}

impl Registration {
    fn new(hub: &Hub, reply: Option<Reply>) -> Registration {
        *hub.0.pending.lock().unwrap() += 1;
        Registration { hub: hub.clone(), reply }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Some(reply) = self.reply.take() {
            reply(Err("the tab has no DevTools target".into()));
        }
        *self.hub.0.pending.lock().unwrap() -= 1;
        self.hub.0.settled.notify_all();
    }
}

impl Hub {

    /// UI thread only: never waits.
    fn tab_of(&self, target: &str) -> Option<(u64, TabId)> {
        self.0.tabs.lock().unwrap().get(target).copied()
    }

    /// Connection threads: a page's target reaches clients before Sprig has learnt its tab
    /// (`window.open`, a new tab), so an unknown id waits for registrations in flight. Never call
    /// it on the UI thread, which is where they complete.
    fn settled_tab_of(&self, target: &str) -> Option<(u64, TabId)> {
        if let Some(t) = self.tab_of(target) {
            return Some(t);
        }
        let pending = self.0.pending.lock().unwrap();
        let _ = self.0.settled.wait_timeout_while(pending, Duration::from_secs(5), |n| *n > 0);
        self.tab_of(target)
    }

    /// Asks the UI thread for a tab change; `reply` runs on the UI thread.
    fn ui(&self, op: TabOp, reply: Reply) {
        let event = UserEvent::Cdp(Request { op, reply });
        if let Err(winit::event_loop::EventLoopClosed(UserEvent::Cdp(r))) = self.0.proxy.lock().unwrap().send_event(event) {
            (r.reply)(Err("Sprig is closing".into()));
        }
    }

    /// [`Hub::ui`], waiting for the answer.
    fn ui_wait(&self, op: TabOp) -> Result<String, String> {
        let (tx, rx) = channel();
        self.ui(
            op,
            Box::new(move |r| {
                let _ = tx.send(r);
            }),
        );
        rx.recv_timeout(UI_WAIT).unwrap_or_else(|_| Err("Sprig did not answer".into()))
    }

    // ---- HTTP ----

    fn serve(&self, mut stream: TcpStream) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let Some(head) = peek_head(&stream) else { return };
        let mut lines = head.split("\r\n");
        let mut first = lines.next().unwrap_or("").split(' ');
        let (method, target) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
        let headers: HashMap<String, String> = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
            .collect();
        let host = headers.get("host").cloned().unwrap_or_else(|| "127.0.0.1".into());
        if !host_allowed(&host) {
            let _ = stream.read(&mut vec![0; head.len() + 4]);
            return respond(&mut stream, 500, "text/plain", "Host header is specified and is not an IP address or localhost.");
        }
        let upgrade = headers.get("upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket"));
        if upgrade {
            if headers.contains_key("origin") {
                let _ = stream.read(&mut vec![0; head.len() + 4]);
                return respond(&mut stream, 403, "text/plain", "Rejected an incoming WebSocket connection from a web page.");
            }
            let _ = stream.set_read_timeout(None);
            let Ok(ws) = tungstenite::accept_with_config(stream, Some(config())) else { return };
            if target.starts_with("/devtools/browser/") {
                BrowserConn::run(self.clone(), ws);
            } else if let Some(id) = target.strip_prefix("/devtools/page/") {
                self.relay_page(ws, id);
            }
            return;
        }
        // Not an upgrade: the request is the head alone. Read it off the socket.
        let mut sink = vec![0; head.len() + 4];
        let _ = stream.read_exact(&mut sink);
        let (path, query) = target.split_once('?').unwrap_or((&target, ""));
        let path = path.trim_end_matches('/');
        let (status, body) = match path {
            "/json/version" => (200, self.version(&host).to_string()),
            "/json" | "/json/list" => (200, Value::Array(self.list(&host)).to_string()),
            "/json/protocol" => match self.ports().first().and_then(|p| http_get(*p, "/json/protocol")) {
                Some(body) => (200, body),
                None => (500, "No browser process is running yet.".into()),
            },
            "/json/new" if method != "PUT" => {
                (405, format!("Using unsafe HTTP verb {method} to invoke /json/new. This action supports only PUT verb."))
            }
            "/json/new" => {
                let url = percent_decode(query);
                match self.ui_wait(TabOp::New { url }) {
                    Ok(id) => match self.entry(&id, &host) {
                        Some(entry) => (200, entry.to_string()),
                        None => (500, "The new tab is not listed.".into()),
                    },
                    Err(e) => (500, e),
                }
            }
            p if p.starts_with("/json/close/") => {
                let id = &p["/json/close/".len()..];
                match self.close_target(id) {
                    true => (200, "Target is closing".into()),
                    false => (404, format!("No such target id: {id}")),
                }
            }
            p if p.starts_with("/json/activate/") => {
                let id = &p["/json/activate/".len()..];
                match self.ui_wait(TabOp::Activate { target: id.to_string() }) {
                    Ok(_) => (200, "Target activated".into()),
                    Err(_) => (404, format!("No such target id: {id}")),
                }
            }
            _ => (404, "Unknown command".into()),
        };
        let kind = if status == 200 && body.starts_with(['{', '[']) { "application/json; charset=UTF-8" } else { "text/plain" };
        respond(&mut stream, status, kind, &body);
    }

    fn version(&self, host: &str) -> Value {
        let mut v = self
            .ports()
            .first()
            .and_then(|p| http_get(*p, "/json/version"))
            .and_then(|b| serde_json::from_str::<Value>(&b).ok())
            .unwrap_or_else(|| json!({ "Browser": format!("Sprig/{}", env!("CARGO_PKG_VERSION")), "Protocol-Version": "1.3" }));
        v["webSocketDebuggerUrl"] = json!(format!("ws://{host}{BROWSER_PATH}"));
        v
    }

    /// Every space's targets, with addresses on this server.
    fn list(&self, host: &str) -> Vec<Value> {
        let mut all = Vec::new();
        for port in self.ports() {
            let Some(body) = http_get(port, "/json/list") else { continue };
            let body = body.replace(&format!("127.0.0.1:{port}"), host).replace(&format!("localhost:{port}"), host);
            if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&body) {
                all.extend(items);
            }
        }
        all
    }

    /// The list entry of target `id`. A new tab can take a moment to be listed.
    fn entry(&self, id: &str, host: &str) -> Option<Value> {
        for _ in 0..20 {
            if let Some(e) = self.list(host).into_iter().find(|e| e["id"] == id) {
                return Some(e);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }

    /// Closes target `id`: a tab through Sprig, anything else through its browser process.
    fn close_target(&self, id: &str) -> bool {
        if self.settled_tab_of(id).is_some() {
            return self.ui_wait(TabOp::Close { target: id.to_string() }).is_ok();
        }
        self.ports().into_iter().any(|p| http_get(p, &format!("/json/close/{id}")).is_some_and(|b| b.contains("closing")))
    }

    /// The private port whose browser process has target `id`.
    fn port_of(&self, id: &str) -> Option<u16> {
        self.ports().into_iter().find(|p| {
            http_get(*p, "/json/list")
                .and_then(|b| serde_json::from_str::<Value>(&b).ok())
                .and_then(|v| v.as_array().cloned())
                .is_some_and(|items| items.iter().any(|e| e["id"] == id))
        })
    }

    /// A connection to one page: messages pass straight through, except closing and showing the
    /// page, which go to its tab.
    fn relay_page(&self, client: WebSocket<TcpStream>, id: &str) {
        let Some(up) = self.port_of(id).and_then(|p| connect(p, &format!("/devtools/page/{id}"))) else { return };
        let Ok(up_writer) = writer(up.get_ref(), Role::Client) else { return };
        let Ok(client_writer) = writer(client.get_ref(), Role::Server) else { return };
        let (client_sock, up_sock) = (client.get_ref().try_clone().ok(), up.get_ref().try_clone().ok());
        let client_writer = Arc::new(Mutex::new(client_writer));
        // Page to client.
        let cw = client_writer.clone();
        let mut up_reader = up;
        let cs = client_sock.as_ref().and_then(|s| s.try_clone().ok());
        std::thread::spawn(move || {
            while let Ok(m) = up_reader.read() {
                if m.is_text() && cw.lock().unwrap().send(m).is_err() {
                    break;
                }
            }
            if let Some(s) = cs {
                let _ = s.shutdown(Shutdown::Both);
            }
        });
        // Client to page.
        let mut client_reader = client;
        let mut up_writer = up_writer;
        while let Ok(m) = client_reader.read() {
            let Ok(text) = m.to_text() else { continue };
            if !m.is_text() {
                continue;
            }
            let msg: Value = serde_json::from_str(text).unwrap_or(Value::Null);
            let op = match msg["method"].as_str() {
                Some("Page.close") if self.settled_tab_of(id).is_some() => Some(TabOp::Close { target: id.to_string() }),
                Some("Page.bringToFront") if self.settled_tab_of(id).is_some() => Some(TabOp::Activate { target: id.to_string() }),
                _ => None,
            };
            if let Some(op) = op {
                let cw = client_writer.clone();
                let mid = msg["id"].clone();
                self.ui(
                    op,
                    Box::new(move |r| {
                        let reply = match r {
                            Ok(_) => json!({ "id": mid, "result": {} }),
                            Err(e) => json!({ "id": mid, "error": { "code": -32000, "message": e } }),
                        };
                        let _ = cw.lock().unwrap().send(Message::text(reply.to_string()));
                    }),
                );
                continue;
            }
            if up_writer.send(m).is_err() {
                break;
            }
        }
        if let Some(s) = up_sock {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}

// ---- The browser socket ----

enum Ev {
    Client(String),
    ClientGone,
    Up(u16, String),
    UpGone(u16),
    /// A tab request finished: the reply to send.
    Reply(Value),
}

/// What an upstream answer is for.
enum Pend {
    /// Goes back to the client under its id (and session).
    Client { id: Value, session: Option<String> },
    /// Part of a command sent to every process.
    Part(u64),
    /// A setting replayed to a newly found process; nobody waits for it.
    Ignore,
}

#[derive(Clone, Copy)]
enum Merge {
    First,
    Targets,
    Contexts,
}

struct Agg {
    id: Value,
    left: usize,
    merge: Merge,
    results: Vec<Value>,
    error: Option<Value>,
}

struct Upstream {
    writer: WebSocket<TcpStream>,
    sock: TcpStream,
}

struct BrowserConn {
    hub: Hub,
    client: WebSocket<TcpStream>,
    tx: Sender<Ev>,
    ups: HashMap<u16, Upstream>,
    next_id: u64,
    pending: HashMap<(u16, u64), Pend>,
    aggs: HashMap<u64, Agg>,
    /// Session id: the process it lives in and its target.
    sessions: HashMap<String, (u16, String)>,
    /// Target id: the process it lives in.
    targets: HashMap<String, u16>,
    /// `Target.setDiscoverTargets` and `Target.setAutoAttach` as the client last sent them, for
    /// processes that start later.
    settings: Vec<(String, Value)>,
}

impl BrowserConn {
    fn run(hub: Hub, client: WebSocket<TcpStream>) {
        let Ok(writer) = writer(client.get_ref(), Role::Server) else { return };
        let client_sock = client.get_ref().try_clone().ok();
        let (tx, rx) = channel();
        let t = tx.clone();
        let mut reader = client;
        std::thread::spawn(move || {
            loop {
                match reader.read() {
                    Ok(m) if m.is_text() => {
                        if t.send(Ev::Client(m.to_text().unwrap_or("").to_string())).is_err() {
                            break;
                        }
                    }
                    Ok(m) if m.is_close() => break,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            let _ = t.send(Ev::ClientGone);
        });
        let mut conn = BrowserConn {
            hub,
            client: writer,
            tx,
            ups: HashMap::new(),
            next_id: 1,
            pending: HashMap::new(),
            aggs: HashMap::new(),
            sessions: HashMap::new(),
            targets: HashMap::new(),
            settings: Vec::new(),
        };
        conn.refresh();
        // Spaces that start while the client talks are joined within half a second, busy or not.
        let mut refreshed = std::time::Instant::now();
        loop {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(Ev::Client(text)) => {
                    if !conn.on_client(&text) {
                        break;
                    }
                }
                Ok(Ev::ClientGone) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(Ev::Up(port, text)) => conn.on_upstream(port, &text),
                Ok(Ev::UpGone(port)) => conn.drop_upstream(port),
                Ok(Ev::Reply(v)) => conn.send_client(v),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if refreshed.elapsed() >= Duration::from_millis(500) {
                conn.refresh();
                refreshed = std::time::Instant::now();
            }
        }
        for up in conn.ups.values() {
            let _ = up.sock.shutdown(Shutdown::Both);
        }
        if let Some(s) = client_sock {
            let _ = s.shutdown(Shutdown::Both);
        }
    }

    fn send_client(&mut self, v: Value) {
        let _ = self.client.send(Message::text(v.to_string()));
    }

    fn error(&mut self, id: Value, session: Option<String>, message: &str) {
        let mut v = json!({ "id": id, "error": { "code": -32000, "message": message } });
        if let Some(s) = session {
            v["sessionId"] = json!(s);
        }
        self.send_client(v);
    }

    /// Connects to browser processes that started since the last look, and gives them the
    /// client's target settings so their targets show up as the others' did.
    fn refresh(&mut self) {
        for port in self.hub.ports() {
            if self.ups.contains_key(&port) {
                continue;
            }
            let Some(url) = http_get(port, "/json/version")
                .and_then(|b| serde_json::from_str::<Value>(&b).ok())
                .and_then(|v| v["webSocketDebuggerUrl"].as_str().map(String::from))
            else {
                continue;
            };
            let Some(path) = url.splitn(4, '/').nth(3).map(|p| format!("/{p}")) else { continue };
            let Some(ws) = connect(port, &path) else { continue };
            let (Ok(w), Ok(sock)) = (writer(ws.get_ref(), Role::Client), ws.get_ref().try_clone()) else { continue };
            let tx = self.tx.clone();
            let mut reader = ws;
            std::thread::spawn(move || {
                while let Ok(m) = reader.read() {
                    if m.is_text() && tx.send(Ev::Up(port, m.to_text().unwrap_or("").to_string())).is_err() {
                        return;
                    }
                    if m.is_close() {
                        break;
                    }
                }
                let _ = tx.send(Ev::UpGone(port));
            });
            self.ups.insert(port, Upstream { writer: w, sock });
            for (method, params) in self.settings.clone() {
                self.send_up(port, &method, params, None, Pend::Ignore);
            }
        }
    }

    fn drop_upstream(&mut self, port: u16) {
        if self.ups.remove(&port).is_none() {
            return;
        }
        let gone: Vec<(String, String)> = self.sessions.iter().filter(|(_, (p, _))| *p == port).map(|(s, (_, t))| (s.clone(), t.clone())).collect();
        for (session, target) in gone {
            self.sessions.remove(&session);
            self.send_client(json!({ "method": "Target.detachedFromTarget", "params": { "sessionId": session, "targetId": target } }));
        }
        self.targets.retain(|_, p| *p != port);
        let waiting: Vec<(u16, u64)> = self.pending.keys().filter(|(p, _)| *p == port).copied().collect();
        for key in waiting {
            if let Some(pend) = self.pending.remove(&key) {
                self.finish(pend, Err(json!({ "code": -32000, "message": "The browser process of this target closed." })));
            }
        }
    }

    fn send_up(&mut self, port: u16, method: &str, params: Value, session: Option<&str>, pend: Pend) {
        let id = self.next_id;
        self.next_id += 1;
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        let sent = self.ups.get_mut(&port).is_some_and(|u| u.writer.send(Message::text(msg.to_string())).is_ok());
        if sent {
            self.pending.insert((port, id), pend);
        } else {
            self.finish(pend, Err(json!({ "code": -32000, "message": "The browser process of this target closed." })));
        }
    }

    /// Sends a browser-level command to every process and merges the answers.
    fn broadcast(&mut self, id: Value, method: &str, params: Value, merge: Merge) {
        let ports: Vec<u16> = self.ups.keys().copied().collect();
        if ports.is_empty() {
            let result = match (merge, method) {
                (Merge::Targets, _) => json!({ "targetInfos": [] }),
                (Merge::Contexts, _) => json!({ "browserContextIds": [] }),
                (_, "Browser.getVersion") => json!({
                    "protocolVersion": "1.3",
                    "product": format!("Sprig/{}", env!("CARGO_PKG_VERSION")),
                    "revision": "", "userAgent": "", "jsVersion": ""
                }),
                _ => json!({}),
            };
            return self.send_client(json!({ "id": id, "result": result }));
        }
        let agg = self.next_id;
        self.next_id += 1;
        self.aggs.insert(agg, Agg { id, left: ports.len(), merge, results: Vec::new(), error: None });
        for port in ports {
            self.send_up(port, method, params.clone(), None, Pend::Part(agg));
        }
    }

    fn finish(&mut self, pend: Pend, outcome: Result<Value, Value>) {
        match pend {
            Pend::Ignore => {}
            Pend::Client { id, session } => {
                let mut v = match outcome {
                    Ok(result) => json!({ "id": id, "result": result }),
                    Err(error) => json!({ "id": id, "error": error }),
                };
                if let Some(s) = session {
                    v["sessionId"] = json!(s);
                }
                self.send_client(v);
            }
            Pend::Part(key) => {
                let Some(agg) = self.aggs.get_mut(&key) else { return };
                match outcome {
                    Ok(r) => agg.results.push(r),
                    Err(e) => {
                        agg.error.get_or_insert(e);
                    }
                }
                agg.left -= 1;
                if agg.left > 0 {
                    return;
                }
                let agg = self.aggs.remove(&key).unwrap();
                let reply = match (agg.merge, agg.results.is_empty()) {
                    (_, true) => json!({ "id": agg.id, "error": agg.error.unwrap_or_else(|| json!({ "code": -32000, "message": "no answer" })) }),
                    (Merge::First, false) => json!({ "id": agg.id, "result": agg.results[0] }),
                    (Merge::Targets, false) => {
                        let all: Vec<Value> = agg.results.iter().flat_map(|r| r["targetInfos"].as_array().cloned().unwrap_or_default()).collect();
                        json!({ "id": agg.id, "result": { "targetInfos": all } })
                    }
                    (Merge::Contexts, false) => {
                        let all: Vec<Value> = agg.results.iter().flat_map(|r| r["browserContextIds"].as_array().cloned().unwrap_or_default()).collect();
                        json!({ "id": agg.id, "result": { "browserContextIds": all } })
                    }
                };
                self.send_client(reply);
            }
        }
    }

    /// The process that has target `id`, from the events seen so far or by asking each one.
    fn owner(&mut self, id: &str) -> Option<u16> {
        if let Some(p) = self.targets.get(id) {
            return Some(*p);
        }
        let port = self.hub.port_of(id)?;
        // A space started after the last look: join its process now rather than fail the command.
        if !self.ups.contains_key(&port) {
            self.refresh();
        }
        let port = Some(port).filter(|p| self.ups.contains_key(p))?;
        self.targets.insert(id.to_string(), port);
        Some(port)
    }

    /// A tab request for the UI thread; its answer goes to the client as `ok(target id)`.
    fn ui(&mut self, op: TabOp, id: Value, session: Option<String>, ok: fn(String) -> Value) {
        let tx = self.tx.clone();
        self.hub.ui(
            op,
            Box::new(move |r| {
                let mut v = match r {
                    Ok(target) => json!({ "id": id, "result": ok(target) }),
                    Err(e) => json!({ "id": id, "error": { "code": -32000, "message": e } }),
                };
                if let Some(s) = session {
                    v["sessionId"] = json!(s);
                }
                let _ = tx.send(Ev::Reply(v));
            }),
        );
    }

    /// Handles one client message. False ends the connection.
    fn on_client(&mut self, text: &str) -> bool {
        let Ok(msg) = serde_json::from_str::<Value>(text) else { return true };
        let id = msg["id"].clone();
        let method = msg["method"].as_str().unwrap_or("").to_string();
        let params = if msg["params"].is_object() { msg["params"].clone() } else { json!({}) };
        let session = msg["sessionId"].as_str().map(String::from);
        // A session's target, for the page commands that act on its tab.
        let session_target = session.as_ref().and_then(|s| self.sessions.get(s)).map(|(_, t)| t.clone());
        let tab_target = |t: &Option<String>| t.clone().filter(|t| self.hub.settled_tab_of(t).is_some());
        match method.as_str() {
            "Target.createTarget" => {
                let url = params["url"].as_str().unwrap_or("").to_string();
                self.ui(TabOp::New { url }, id, session, |t| json!({ "targetId": t }));
            }
            "Target.closeTarget" if tab_target(&params["targetId"].as_str().map(String::from)).is_some() => {
                let target = params["targetId"].as_str().unwrap_or("").to_string();
                self.ui(TabOp::Close { target }, id, session, |_| json!({ "success": true }));
            }
            "Target.activateTarget" if tab_target(&params["targetId"].as_str().map(String::from)).is_some() => {
                let target = params["targetId"].as_str().unwrap_or("").to_string();
                self.ui(TabOp::Activate { target }, id, session, |_| json!({}));
            }
            "Page.close" if tab_target(&session_target).is_some() => {
                self.ui(TabOp::Close { target: session_target.unwrap() }, id, session, |_| json!({}));
            }
            "Page.bringToFront" if tab_target(&session_target).is_some() => {
                self.ui(TabOp::Activate { target: session_target.unwrap() }, id, session, |_| json!({}));
            }
            "Target.createBrowserContext" | "Target.disposeBrowserContext" if session.is_none() => {
                self.error(id, None, "Sprig has one browser context per space, its profile, and makes no others. Use the default context.");
            }
            "Browser.close" if session.is_none() => {
                // Sprig keeps running; the client sees the browser go away.
                self.send_client(json!({ "id": id, "result": {} }));
                return false;
            }
            _ if session.is_some() => {
                let s = session.unwrap();
                match self.sessions.get(&s).map(|(p, _)| *p) {
                    Some(port) => self.send_up(port, &method, params, Some(&s), Pend::Client { id, session: Some(s.clone()) }),
                    None => self.error(id, Some(s), "Session with given id not found."),
                }
            }
            // Non-flattened sessions name theirs in the parameters.
            _ if params["sessionId"].is_string() => {
                let s = params["sessionId"].as_str().unwrap().to_string();
                match self.sessions.get(&s).map(|(p, _)| *p) {
                    Some(port) => self.send_up(port, &method, params, None, Pend::Client { id, session: None }),
                    None => self.error(id, None, "Session with given id not found."),
                }
            }
            _ if params["targetId"].is_string() => {
                let target = params["targetId"].as_str().unwrap().to_string();
                match self.owner(&target) {
                    Some(port) => self.send_up(port, &method, params, None, Pend::Client { id, session: None }),
                    None => self.error(id, None, "No target with given id found"),
                }
            }
            "Target.getTargets" => self.broadcast(id, &method, params, Merge::Targets),
            "Target.getBrowserContexts" => self.broadcast(id, &method, params, Merge::Contexts),
            "Target.setDiscoverTargets" | "Target.setAutoAttach" => {
                self.settings.retain(|(m, _)| *m != method);
                self.settings.push((method.clone(), params.clone()));
                self.broadcast(id, &method, params, Merge::First);
            }
            _ => self.broadcast(id, &method, params, Merge::First),
        }
        true
    }

    fn on_upstream(&mut self, port: u16, text: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(text) else { return };
        if let Some(id) = msg["id"].as_u64() {
            if let Some(pend) = self.pending.remove(&(port, id)) {
                let outcome = if msg.get("error").is_some() { Err(msg["error"].clone()) } else { Ok(msg["result"].clone()) };
                self.finish(pend, outcome);
            }
            return;
        }
        let params = &msg["params"];
        match msg["method"].as_str().unwrap_or("") {
            "Target.attachedToTarget" => {
                if let (Some(s), Some(t)) = (params["sessionId"].as_str(), params["targetInfo"]["targetId"].as_str()) {
                    self.sessions.insert(s.to_string(), (port, t.to_string()));
                    self.targets.insert(t.to_string(), port);
                }
            }
            "Target.detachedFromTarget" => {
                if let Some(s) = params["sessionId"].as_str() {
                    self.sessions.remove(s);
                }
            }
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                if let Some(t) = params["targetInfo"]["targetId"].as_str() {
                    self.targets.insert(t.to_string(), port);
                }
            }
            "Target.targetDestroyed" => {
                if let Some(t) = params["targetId"].as_str() {
                    self.targets.remove(t);
                }
            }
            _ => {}
        }
        let _ = self.client.send(Message::text(text.to_string()));
    }
}

// ---- The UI side ----

impl App {
    pub fn on_cdp(&mut self, req: Request) {
        let Request { op, reply } = req;
        let Some(hub) = self.cdp.clone() else { return reply(Err("Sprig has no DevTools port".into())) };
        match op {
            // Like a click on +: in the current window's space, in front.
            TabOp::New { url } => {
                let url = if url.is_empty() { "about:blank".to_string() } else { url };
                let id = self.new_tab(&url, true);
                let si = self.active_space;
                match self.spaces[si].views.get(&id) {
                    Some(view) => hub.register(view, self.spaces[si].id, id, Some(reply)),
                    None => reply(Err("Sprig could not open the tab".into())),
                }
            }
            TabOp::Close { target } => {
                let Some((space, tab)) = hub.tab_of(&target) else { return reply(Err("No target with given id found".into())) };
                hub.0.tabs.lock().unwrap().remove(&target);
                // A tab is closed in its own space, which comes to the front for it.
                let found = self.in_window_of(tab, |a| {
                    let Some(si) = a.space_index(space).filter(|si| a.spaces[*si].tabs.get(tab).is_some()) else { return false };
                    a.switch_space(si);
                    a.close_tab(tab);
                    true
                });
                reply(if found { Ok(target) } else { Err("No target with given id found".into()) });
            }
            TabOp::Activate { target } => {
                let Some((space, tab)) = hub.tab_of(&target) else { return reply(Err("No target with given id found".into())) };
                if let Some(k) = self.parked_window_of(tab) {
                    self.switch_window(k);
                }
                let Some(si) = self.space_index(space).filter(|si| self.spaces[*si].tabs.get(tab).is_some()) else {
                    return reply(Err("No target with given id found".into()));
                };
                self.switch_space(si);
                self.activate_tab(tab);
                if let Some(w) = &self.window {
                    w.set_minimized(false);
                    w.focus_window();
                }
                reply(Ok(target));
            }
        }
    }
}

// ---- Plumbing ----

/// The request head (up to the blank line), left unread on the socket.
fn peek_head(stream: &TcpStream) -> Option<String> {
    let mut buf = vec![0u8; 16384];
    for _ in 0..200 {
        let n = stream.peek(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        if let Some(end) = buf[..n].windows(4).position(|w| w == b"\r\n\r\n") {
            return Some(String::from_utf8_lossy(&buf[..end]).into_owned());
        }
        if n == buf.len() {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

/// Chrome's rule against DNS rebinding: the Host must be an IP address or `localhost`.
fn host_allowed(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => return rest.split(']').next().is_some_and(|ip| ip.parse::<std::net::Ipv6Addr>().is_ok()),
        None => host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host),
    };
    name.eq_ignore_ascii_case("localhost") || name.parse::<std::net::Ipv4Addr>().is_ok()
}

fn respond(stream: &mut TcpStream, status: u16, kind: &str, body: &str) {
    let reason = match status {
        200 => "OK",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Internal Server Error",
    };
    let head = format!("HTTP/1.1 {status} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

/// GET from a space's private port; the body, or `None`.
fn http_get(port: u16, path: &str) -> Option<String> {
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(1)).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes()).ok()?;
    // Chromium's DevTools server keeps the socket open despite `Connection: close`, so the reply
    // ends at Content-Length, not at end of stream.
    let mut raw = Vec::new();
    let mut chunk = [0u8; 16384];
    loop {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
        if let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase();
            let length = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok());
            if length.is_some_and(|len| raw.len() >= end + 4 + len) {
                break;
            }
        }
    }
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    raw.starts_with(b"HTTP/1.1 200").then(|| String::from_utf8_lossy(&raw[end + 4..]).into_owned())
}

fn connect(port: u16, path: &str) -> Option<WebSocket<TcpStream>> {
    let stream = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(1)).ok()?;
    tungstenite::client::client_with_config(format!("ws://127.0.0.1:{port}{path}"), stream, Some(config())).ok().map(|(ws, _)| ws)
}

/// A second handle on a connected socket for writing, so one thread can block in `read` while
/// another sends. Neither side of a DevTools connection pings, so the reader never writes.
fn writer(sock: &TcpStream, role: Role) -> std::io::Result<WebSocket<TcpStream>> {
    Ok(WebSocket::from_raw_socket(sock.try_clone()?, role, Some(config())))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
