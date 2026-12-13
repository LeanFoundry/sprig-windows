//! Building the WebViews: one per tab, one for the chrome strip, one per extension popup.

use crate::app::UserEvent;
use crate::assets;
use crate::commands::Bindings;
use sprig_core::tabs::TabId;
use sprig_core::url::{self, INTERNAL_HOST};
use sprig_engine::{Key, Sink, TabEvent};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, RwLock};
use winit::event_loop::EventLoopProxy;
use winit::window::Window;
use wry::{Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

pub type KeyHandler = Arc<dyn Fn(Key) -> bool + Send + Sync>;

/// Turns a key chord into a command event. Escape never counts as handled, so pages still see it.
pub fn key_handler(proxy: EventLoopProxy<UserEvent>, bindings: Arc<RwLock<Bindings>>) -> KeyHandler {
    Arc::new(move |key| {
        if key.vkey == 0x1B && !key.ctrl && !key.alt && !key.shift {
            let _ = proxy.send_event(UserEvent::Command("escape"));
            return false;
        }
        let command = bindings.read().ok().and_then(|b| b.lookup(key));
        match command {
            Some(id) => {
                let _ = proxy.send_event(UserEvent::Command(id));
                true
            }
            None => false,
        }
    })
}

/// A space's WebView2 context and the browser arguments its environment was created with. Every
/// WebView in one data folder must pass the same arguments, or WebView2 refuses to create it.
pub struct SpaceContext {
    pub ctx: WebContext,
    pub args: String,
}

impl SpaceContext {
    /// With a DevTools port, every space's browser process listens on a private port that the
    /// port's server (cdp.rs) finds and joins; the public port is the server's.
    pub fn new(data: std::path::PathBuf, cdp: Option<&crate::cdp::Hub>) -> SpaceContext {
        // wry's own defaults, which `with_additional_browser_args` would otherwise drop. Autoplay is
        // allowed here; the `block_autoplay` setting stops it in the page script instead, so it can
        // change without restarting the browser process.
        let mut args = String::from("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required");
        if let Some(hub) = cdp {
            args.push_str(" --remote-debugging-port=0");
            hub.add_space(&data);
        }
        SpaceContext { ctx: WebContext::new(Some(data)), args }
    }
}

fn protocol(builder: WebViewBuilder) -> WebViewBuilder {
    builder.with_custom_protocol("sprig".into(), |_id, request| assets::response(request.uri().path()))
}

fn rect(bounds: (i32, i32, u32, u32)) -> Rect {
    Rect {
        position: dpi::PhysicalPosition::new(bounds.0, bounds.1).into(),
        size: dpi::PhysicalSize::new(bounds.2, bounds.3).into(),
    }
}

pub struct PageParams<'a> {
    pub window: &'a Window,
    pub ctx: &'a mut SpaceContext,
    /// x, y, width, height in physical pixels, relative to the window's client area.
    pub bounds: (i32, i32, u32, u32),
    pub visible: bool,
    /// Display form: `sprig://settings` and `https://...`.
    pub url: &'a str,
    pub space: u64,
    pub tab: TabId,
    pub proxy: EventLoopProxy<UserEvent>,
    pub bindings: Arc<RwLock<Bindings>>,
    pub cert_hosts: Arc<Mutex<HashSet<String>>>,
}

pub fn build_page(p: PageParams) -> wry::Result<WebView> {
    let (space, tab) = (p.space, p.tab);
    let sink: Sink = {
        let proxy = p.proxy.clone();
        Arc::new(move |event: TabEvent| {
            let _ = proxy.send_event(UserEvent::Tab { space, tab, event });
        })
    };
    let ipc_proxy = p.proxy.clone();
    let builder = WebViewBuilder::new_with_web_context(&mut p.ctx.ctx)
        .with_additional_browser_args(&p.ctx.args)
        .with_bounds(rect(p.bounds))
        .with_visible(p.visible)
        .with_devtools(true)
        .with_browser_extensions_enabled(true)
        // Dusk and Curtain rules as they are now; later changes are registered over this one.
        .with_initialization_script(crate::pagetools::init_script())
        // Pages can call window.ipc too. Only the browser's own pages are listened to.
        .with_ipc_handler(move |request| {
            if request.uri().host() == Some(INTERNAL_HOST) {
                let _ = ipc_proxy.send_event(UserEvent::Internal { space, tab, body: request.into_body() });
            }
        });
    // Not wry's custom protocol, which would route every site's workers through this tab (see
    // sprig_engine::internal). The page is loaded once its server is in place.
    let webview = builder.build_as_child(p.window)?;
    sprig_engine::internal::serve(&webview, INTERNAL_HOST, assets::response);
    sprig_engine::attach(&webview, sink, p.cert_hosts);
    sprig_engine::attach_keys(&webview, key_handler(p.proxy, p.bindings));
    // A new WebView already shows about:blank. Navigating there anyway would land after a DevTools
    // client's first navigation of a fresh target (Playwright's newPage then goto) and cancel it.
    if p.url != "about:blank" {
        webview.load_url(&url::to_navigation_url(p.url))?;
    }
    Ok(webview)
}

/// The chrome strip of window `win`. All strips share one data folder and have no extensions.
pub fn build_chrome(
    window: &Window,
    ctx: &mut WebContext,
    bounds: (i32, i32, u32, u32),
    win: u64,
    proxy: EventLoopProxy<UserEvent>,
    bindings: Arc<RwLock<Bindings>>,
) -> wry::Result<WebView> {
    let ipc_proxy = proxy.clone();
    let builder = WebViewBuilder::new_with_web_context(ctx)
        .with_bounds(rect(bounds))
        .with_devtools(true)
        .with_default_context_menus(false)
        .with_url(format!("http://{INTERNAL_HOST}/chrome.html"))
        .with_ipc_handler(move |request| {
            if request.uri().host() == Some(INTERNAL_HOST) {
                let _ = ipc_proxy.send_event(UserEvent::Chrome { win, body: request.into_body() });
            }
        });
    let webview = protocol(builder).build_as_child(window)?;
    sprig_engine::attach_keys(&webview, key_handler(proxy, bindings));
    Ok(webview)
}

/// Reports the document size so the popup window can fit it (Chrome caps popups at 800x600).
const POPUP_SIZE_SCRIPT: &str = r#"
(() => {
  const send = () => {
    const d = document.documentElement, b = document.body;
    const w = Math.ceil(Math.max(d.scrollWidth, b ? b.scrollWidth : 0));
    const h = Math.ceil(Math.max(d.scrollHeight, b ? b.scrollHeight : 0));
    window.chrome.webview.postMessage(JSON.stringify({ cmd: 'popup-size', w, h }));
  };
  const start = () => {
    new ResizeObserver(send).observe(document.documentElement);
    send();
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start); else start();
})();
"#;

/// WebView2 gives every WebView its own tab id and its own window id, so
/// `chrome.tabs.query({active: true, currentWindow: true})` inside a popup or side panel returns
/// that view itself. Extensions such as content blockers then see "not a website". The shim answers
/// such queries with the page tab the view acts on, found by URL and title among all tabs. A side
/// panel outlives tab switches, so Sprig keeps `window.__sprigHost` current there.
const POPUP_TAB_SHIM: &str = r#"
(() => {
  const fixed = __HOST__;
  const tabs = window.chrome && chrome.tabs;
  if (!tabs || !tabs.query) return;
  const orig = tabs.query.bind(tabs);
  const pick = (list) => {
    const host = window.__sprigHost || fixed;
    const pages = list.filter((t) => !(t.url || '').startsWith(location.origin));
    const same = pages.filter((t) => t.url === host.url);
    const best = same.find((t) => t.title === host.title) || same[0];
    return best ? [best] : [];
  };
  tabs.query = function (query, callback) {
    const current = query && query.active && (query.currentWindow || query.lastFocusedWindow);
    if (!current) return orig.apply(tabs, arguments);
    const run = (resolve) => orig({}, (list) => resolve(pick(list || [])));
    if (typeof callback === 'function') {
      run(callback);
      return undefined;
    }
    return new Promise(run);
  };
})();
"#;

fn tab_shim(host: (&str, &str)) -> String {
    POPUP_TAB_SHIM.replace("__HOST__", &serde_json::json!({ "url": host.0, "title": host.1 }).to_string())
}

/// Links and window.open in an extension view open as tabs, as in Chrome (Floccus's "Add profile"
/// is a target=_blank link to its options page). `cmd` tells the app which view asked.
fn open_as_tab<'a>(builder: WebViewBuilder<'a>, proxy: EventLoopProxy<UserEvent>, cmd: &'static str) -> WebViewBuilder<'a> {
    builder.with_new_window_req_handler(move |url, _| {
        let body = serde_json::json!({ "cmd": cmd, "url": url }).to_string();
        let _ = proxy.send_event(UserEvent::Popup(body));
        wry::NewWindowResponse::Deny
    })
}

/// A popup for an extension's toolbar action, inside the space's own profile.
/// `host` is the URL and title of the page tab the popup acts on.
pub fn build_popup(
    window: &Window,
    ctx: &mut SpaceContext,
    host: (&str, &str),
    url: &str,
    proxy: EventLoopProxy<UserEvent>,
    bindings: Arc<RwLock<Bindings>>,
) -> wry::Result<WebView> {
    let size = window.inner_size();
    let ipc_proxy = proxy.clone();
    let builder = WebViewBuilder::new_with_web_context(&mut ctx.ctx)
        .with_additional_browser_args(&ctx.args)
        .with_bounds(rect((0, 0, size.width, size.height)))
        .with_browser_extensions_enabled(true)
        .with_devtools(true)
        .with_initialization_script(POPUP_SIZE_SCRIPT)
        .with_initialization_script(tab_shim(host))
        .with_url(url)
        .with_ipc_handler(move |request| {
            let _ = ipc_proxy.send_event(UserEvent::Popup(request.into_body()));
        });
    let webview = open_as_tab(builder, proxy.clone(), "open-tab").build_as_child(window)?;
    sprig_engine::attach_keys(&webview, key_handler(proxy, bindings));
    Ok(webview)
}

/// An extension's side panel page, docked at the right of the main window, in the space's profile.
pub fn build_side_panel(
    window: &Window,
    ctx: &mut SpaceContext,
    host: (&str, &str),
    url: &str,
    bounds: (i32, i32, u32, u32),
    proxy: EventLoopProxy<UserEvent>,
    bindings: Arc<RwLock<Bindings>>,
) -> wry::Result<WebView> {
    let builder = WebViewBuilder::new_with_web_context(&mut ctx.ctx)
        .with_additional_browser_args(&ctx.args)
        .with_bounds(rect(bounds))
        .with_browser_extensions_enabled(true)
        .with_devtools(true)
        .with_initialization_script(tab_shim(host))
        .with_url(url);
    let webview = open_as_tab(builder, proxy.clone(), "panel-open-tab").build_as_child(window)?;
    sprig_engine::attach_keys(&webview, key_handler(proxy, bindings));
    Ok(webview)
}

/// A hidden view in a space's profile for Sprig's bookmark helper extension (see bookmarks.rs).
/// It starts blank; the helper's page is loaded once the extension is in the profile.
pub fn build_helper(window: &Window, ctx: &mut SpaceContext, proxy: EventLoopProxy<UserEvent>, job: u64) -> wry::Result<WebView> {
    WebViewBuilder::new_with_web_context(&mut ctx.ctx)
        .with_additional_browser_args(&ctx.args)
        .with_bounds(rect((0, 0, 1, 1)))
        .with_visible(false)
        .with_browser_extensions_enabled(true)
        .with_url("about:blank")
        .with_ipc_handler(move |request| {
            let _ = proxy.send_event(UserEvent::Helper { job, body: request.into_body() });
        })
        .build_as_child(window)
}
