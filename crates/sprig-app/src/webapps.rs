//! Web apps: an installed site in a window of its own, with the Windows title bar, its own
//! taskbar button and a Start menu shortcut. An app window is an ordinary Sprig window (see
//! wins.rs) with `App::app` set and a single tab, so page events, permission prompts and
//! downloads take the same paths as in a browser window. It has no strip; links that leave the
//! app's site open in the browser window the user was in last.

use crate::app::{App, UserEvent};
use crate::placement::{APP_DEFAULT_INNER, APP_MIN_INNER};
use crate::wins::WinOp;
use serde_json::{json, Value};
use sprig_core::apps::WebApp;
use sprig_core::tabs::TabId;
use sprig_core::{store, url};
use std::path::PathBuf;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows, WindowExtWindows};
use winit::window::{Icon, Window};

/// Run in the page when the user asks to install it: the name the site gives itself and the
/// icons it offers. The web app manifest is fetched by Sprig, since a page script cannot wait.
const PROBE: &str = r#"(() => {
  const icons = [];
  const add = (href, size) => { try { icons.push([new URL(href, location.href).href, size]); } catch (e) {} };
  for (const l of document.querySelectorAll('link[rel~="icon" i], link[rel^="apple-touch-icon" i]')) {
    const s = parseInt((l.getAttribute('sizes') || '').split(/[x\s]/i)[0], 10);
    add(l.getAttribute('href'), s || (/apple/i.test(l.rel) ? 180 : 0));
  }
  add('/favicon.ico', 1);
  const meta = document.querySelector('meta[name="application-name"], meta[name="apple-mobile-web-app-title"]');
  const manifest = document.querySelector('link[rel="manifest"]');
  // Titles such as "(3) WhatsApp" carry an unread count.
  const name = ((meta && meta.content) || document.title || location.hostname).replace(/^\(\d+\+?\)\s*/, '').trim();
  return { name, icons, manifest: manifest ? manifest.href : null };
})()"#;

/// Icon sizes written into an app's .ico: the small and large system icons at 100 to 200 %
/// scaling, and 256 for the Start menu and large icon views.
const ICO_SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];

/// What the install dialog was opened for.
pub struct Pending {
    pub tab: TabId,
    pub url: String,
    pub name: String,
    /// Icon addresses with their declared size in pixels (0 when not declared).
    pub icons: Vec<(String, u32)>,
    pub manifest: Option<String>,
}

impl App {
    // ---- windows ----

    /// Creates the current window for the app in `self.app`: the Windows frame, no strip, the
    /// app's icon and taskbar identity.
    pub fn create_app_window(&mut self, el: &ActiveEventLoop, place: Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>) {
        let Some(app) = self.app.as_ref().and_then(|id| self.apps.get(id)).cloned() else { return };
        let ico = self.paths.app_icon(&app.id, "ico");
        let (small, big) = match crate::taskbar::app_window_icons(&ico) {
            Some((s, b)) => (Some(s), Some(b)),
            None => {
                let icon = Icon::from_resource(1, None).ok();
                (icon.clone(), icon)
            }
        };
        let mut attrs = Window::default_attributes()
            .with_title(app.name.clone())
            .with_inner_size(LogicalSize::new(APP_DEFAULT_INNER.0, APP_DEFAULT_INNER.1))
            .with_min_inner_size(LogicalSize::new(APP_MIN_INNER.0, APP_MIN_INNER.1))
            .with_window_icon(small)
            .with_taskbar_icon(big)
            .with_visible(false);
        if let Some((pos, size)) = place {
            attrs = attrs.with_position(pos).with_inner_size(size);
        }
        let window = el.create_window(attrs).expect("cannot create the window");
        // Before the window first shows, so it never appears on the browser's taskbar button.
        if let Some(hwnd) = crate::win::hwnd_of(&window) {
            if let Err(e) = crate::taskbar::apply_app(hwnd, &self.paths, &app.id, &app.name, &self.app_icon_resource(&app.id)) {
                crate::log(&format!("app taskbar identity: {e}"));
            }
        }
        window.set_visible(true);
        self.window = Some(window);
        self.chrome = None;
        self.strip_css = 0.0;
        self.apply_layout();
    }

    /// The file the shell takes app `id`'s icon from: its .ico, or Sprig's own icon.
    fn app_icon_resource(&self, id: &str) -> PathBuf {
        let ico = self.paths.app_icon(id, "ico");
        if ico.exists() {
            ico
        } else {
            std::env::current_exe().unwrap_or_default()
        }
    }

    /// The id of the window that shows app `id`, if one is open.
    fn app_window(&self, id: &str) -> Option<u64> {
        if self.app.as_deref() == Some(id) {
            return Some(self.win_id);
        }
        self.parked.iter().find(|w| w.app.as_deref() == Some(id)).map(|w| w.id)
    }

    fn bring_to_front(&self) {
        if let Some(w) = &self.window {
            w.set_minimized(false);
            w.focus_window();
        }
    }

    /// Opens app `id` in a new window, or switches to its open window. Without `focus` the
    /// window that was current comes back to the front afterwards.
    pub fn open_app_window(&mut self, el: &ActiveEventLoop, id: &str, focus: bool) {
        let Some(app) = self.apps.get(id).cloned() else {
            crate::log(&format!("no web app {id}"));
            return;
        };
        if let Some(win) = self.app_window(id) {
            if win != self.win_id {
                let k = self.parked.iter().position(|w| w.id == win).expect("a parked window");
                self.switch_window(k);
            }
            self.bring_to_front();
            return;
        }
        // The app runs in the space it was installed from; the first space when that is gone.
        let space = self.spaces.iter().position(|s| s.data_key == app.space).unwrap_or(0);
        let previous = self.window.as_ref().map(|_| self.win_id);
        if previous.is_some() {
            self.open_window(el, None, space, Some(app.id.clone()));
        } else {
            // The first window of a start from a pinned app button.
            self.app = Some(app.id.clone());
            self.active_space = space;
            self.create_window(el, None);
        }
        self.new_tab(&app.url, true);
        self.dirty_state = true;
        self.dirty_session = true;
        match previous.and_then(|p| self.parked.iter().position(|w| w.id == p)) {
            Some(k) if !focus => {
                self.switch_window(k);
                self.bring_to_front();
            }
            _ => self.bring_to_front(),
        }
    }

    /// Runs `f` in the browser window the user was in last, or any browser window, or a new one,
    /// and brings it to the front. When Sprig was started for an app only, the first browser
    /// window brings back the saved session.
    pub fn in_browser_window(&mut self, el: &ActiveEventLoop, f: Box<dyn FnOnce(&mut App)>) {
        let is_browser = |a: &App, id: u64| if id == a.win_id { a.app.is_none() } else { a.parked.iter().any(|w| w.id == id && w.app.is_none()) };
        let target = Some(self.last_browser)
            .filter(|&id| is_browser(self, id))
            .or_else(|| (self.app.is_none()).then_some(self.win_id))
            .or_else(|| self.parked.iter().find(|w| w.app.is_none()).map(|w| w.id));
        match target {
            Some(id) if id == self.win_id => {}
            Some(id) => {
                let k = self.parked.iter().position(|w| w.id == id).expect("a parked window");
                self.switch_window(k);
            }
            None => {
                let held = self.held_session.take();
                let space = held.as_ref().map_or(self.active_space, |s| s.active_space);
                self.open_window(el, None, space, None);
                if let Some(session) = held {
                    self.show_session(el, session);
                }
            }
        }
        f(self);
        if self.spaces.iter().all(|s| s.tabs.tabs.is_empty()) {
            self.new_tab(url::NEW_TAB, true);
        }
        self.last_browser = self.win_id;
        self.bring_to_front();
    }

    /// A command (shortcut or bench) in an app window. Returns true when it runs there as in a
    /// browser window; the others are sent to a browser window or dropped, since an app window
    /// has no tabs, strip or address field.
    pub fn app_command(&mut self, id: &str) -> bool {
        match id {
            "reload" | "hard-reload" | "back" | "forward" | "zoom-in" | "zoom-out" | "zoom-reset" | "fullscreen" | "quit" | "escape"
            | "dark-page" => true,
            "close-tab" => {
                self.win_ops.push(WinOp::Close(self.win_id));
                false
            }
            "new-tab" | "new-window" | "reopen-tab" | "history" | "settings" | "tab-search" => {
                let id = if id == "new-window" { "new-tab" } else { id }.to_string();
                self.win_ops.push(WinOp::Browser(Box::new(move |a: &mut App| a.run_command(&id))));
                false
            }
            _ => false,
        }
    }

    // ---- install ----

    /// The strip's "Install as app…": asks the page what it would be installed as. The answer
    /// arrives as `UserEvent::AppProbe`. Only web pages can be installed.
    pub fn app_install_start(&mut self) {
        let Some(tab) = self.active_tab() else { return };
        let web = self.space().tabs.get(tab).is_some_and(|t| t.url.starts_with("https://") || t.url.starts_with("http://"));
        let Some(view) = self.active_view().filter(|_| web) else {
            self.eval_chrome("appInstall", &Value::Null);
            return;
        };
        let (proxy, win) = (self.proxy.clone(), self.win_id);
        let sent = view.evaluate_script_with_callback(PROBE, move |result| {
            let _ = proxy.send_event(UserEvent::AppProbe { win, tab, result });
        });
        if sent.is_err() {
            self.on_app_probe(tab, "");
        }
    }

    /// The page's answer to [`PROBE`]: shows the install dialog. A page that did not answer is
    /// offered under its title with its tab icon.
    pub fn on_app_probe(&mut self, tab: TabId, result: &str) {
        let Some(t) = self.space().tabs.get(tab).cloned() else { return };
        let v: Value = serde_json::from_str(result).unwrap_or_default();
        let name = v["name"]
            .as_str()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(String::from)
            .or_else(|| Some(t.title.clone()).filter(|n| !n.is_empty()))
            .or_else(|| url::host(&t.url))
            .unwrap_or_default();
        let mut icons: Vec<(String, u32)> = v["icons"]
            .as_array()
            .map(|a| a.iter().filter_map(|i| Some((i[0].as_str()?.to_string(), i[1].as_u64().unwrap_or(0) as u32))).collect())
            .unwrap_or_default();
        if let Some(f) = t.favicon.clone().filter(|f| f.starts_with("http")) {
            icons.push((f, 1));
        }
        let manifest = v["manifest"].as_str().map(String::from);
        self.eval_chrome("appInstall", &json!({ "name": name, "url": t.url, "icon": t.favicon }));
        self.app_pending = Some((self.win_id, Pending { tab, url: t.url, name, icons, manifest }));
    }

    /// The install dialog's Install button. The page moves into the new app window, as in
    /// Chrome, so a site that allows one open page at a time (WhatsApp) is not opened twice.
    pub fn app_install(&mut self, name: &str) {
        let Some((_, p)) = self.app_pending.take().filter(|(win, _)| *win == self.win_id) else { return };
        let name = Some(name.trim()).filter(|n| !n.is_empty()).unwrap_or(&p.name).to_string();
        let id = self.apps.new_id(&name, &p.url);
        let space = self.space().data_key.clone();
        self.apps.apps.push(WebApp { id: id.clone(), name, url: p.url.clone(), space });
        self.save_apps();
        if self.space().tabs.get(p.tab).is_some() {
            self.close_tab(p.tab);
        }
        self.win_ops.push(WinOp::App { id: id.clone(), focus: true });
        make_icons(id, p.icons, p.manifest, &self.paths, self.proxy.clone());
        self.refresh_settings_pages();
    }

    /// The app's icon files are written (or no icon could be made): its window and taskbar
    /// button take the icon, and the Start menu shortcut is created with it.
    pub fn on_app_icon(&mut self, id: &str, ok: bool) {
        let Some(app) = self.apps.get(id).cloned() else { return };
        if !ok {
            crate::log(&format!("no icon for web app {id}; it uses Sprig's"));
        }
        let ico = self.paths.app_icon(id, "ico");
        let resource = self.app_icon_resource(id);
        self.for_each_window(|a| {
            if a.app.as_deref() != Some(id) {
                return;
            }
            let Some(w) = &a.window else { return };
            if let Some((small, big)) = crate::taskbar::app_window_icons(&ico) {
                w.set_window_icon(Some(small));
                w.set_taskbar_icon(Some(big));
            }
            if let Some(hwnd) = crate::win::hwnd_of(w) {
                let _ = crate::taskbar::apply_app(hwnd, &a.paths, &app.id, &app.name, &resource);
            }
        });
        if let Err(e) = self.create_app_shortcut(&app) {
            crate::log(&format!("app shortcut: {e}"));
        }
        self.refresh_settings_pages();
    }

    // ---- settings ----

    /// The folder for app shortcuts: the Start menu, or the world's own folder in test runs so
    /// they never touch the user's Start menu.
    fn shortcut_dir(&self) -> Option<PathBuf> {
        match self.paths.world {
            Some(_) => Some(self.paths.root.join("start-menu")),
            None => crate::appshell::start_menu_dir(),
        }
    }

    fn create_app_shortcut(&self, app: &WebApp) -> Result<PathBuf, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let lnk = crate::appshell::shortcut_path(&self.shortcut_dir().ok_or("no Start menu folder")?, &app.name);
        let command = crate::taskbar::app_command(&exe, self.paths.user_data_dir.as_deref(), &self.paths.profile, &app.id);
        // The command is the quoted exe followed by the arguments.
        let args = command[exe.display().to_string().len() + 2..].trim_start();
        let app_id = crate::taskbar::app_window_id(&self.paths.base, &self.paths.profile, &app.id);
        crate::appshell::create_shortcut(&lnk, &exe, args, &self.app_icon_resource(&app.id), &app_id, &app.name)?;
        Ok(lnk)
    }

    fn remove_app_shortcut(&self, name: &str) {
        if let Some(dir) = self.shortcut_dir() {
            crate::appshell::remove_shortcut(&crate::appshell::shortcut_path(&dir, name));
        }
    }

    fn save_apps(&self) {
        let _ = store::save(&self.paths.apps(), &self.apps);
    }

    /// The apps for the settings page, with their icons as data URLs.
    pub fn apps_payload(&self) -> Value {
        use base64::Engine;
        let icon = |id: &str| {
            let png = std::fs::read(self.paths.app_icon(id, "png")).ok()?;
            Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)))
        };
        json!(self
            .apps
            .apps
            .iter()
            .map(|a| json!({ "id": a.id, "name": a.name, "url": a.url, "space": a.space, "icon": icon(&a.id) }))
            .collect::<Vec<_>>())
    }

    /// `app-open`, `app-rename`, `app-shortcut` and `app-remove` from the settings page.
    pub fn on_app_setting(&mut self, cmd: &str, msg: &Value) -> Result<(), String> {
        let id = msg["id"].as_str().unwrap_or("").to_string();
        let Some(app) = self.apps.get(&id).cloned() else { return Err(format!("no app {id}")) };
        match cmd {
            "app-open" => self.win_ops.push(WinOp::App { id, focus: true }),
            "app-rename" => {
                let name = msg["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("an app needs a name")?.to_string();
                let had_shortcut = self.shortcut_dir().is_some_and(|d| crate::appshell::shortcut_path(&d, &app.name).exists());
                self.remove_app_shortcut(&app.name);
                let renamed = WebApp { name, ..app };
                if let Some(a) = self.apps.apps.iter_mut().find(|a| a.id == id) {
                    *a = renamed.clone();
                }
                self.save_apps();
                if had_shortcut {
                    self.create_app_shortcut(&renamed)?;
                }
                // The taskbar shows the new name for a pinned button.
                let resource = self.app_icon_resource(&id);
                self.for_each_window(|a| {
                    if a.app.as_deref() == Some(id.as_str()) {
                        if let Some(hwnd) = a.window.as_ref().and_then(crate::win::hwnd_of) {
                            let _ = crate::taskbar::apply_app(hwnd, &a.paths, &id, &renamed.name, &resource);
                        }
                        a.update_window_title();
                    }
                });
            }
            "app-shortcut" => {
                self.create_app_shortcut(&app)?;
            }
            "app-remove" => {
                if let Some(win) = self.app_window(&id) {
                    self.win_ops.push(WinOp::Close(win));
                }
                self.remove_app_shortcut(&app.name);
                for ext in ["ico", "png"] {
                    let _ = std::fs::remove_file(self.paths.app_icon(&id, ext));
                }
                self.apps.apps.retain(|a| a.id != id);
                self.save_apps();
            }
            _ => {}
        }
        // Every open settings page lists the apps: show the new name, or drop the removed row.
        self.refresh_settings_pages();
        Ok(())
    }
}

// ---- icons ----

/// Fetches the best icon the site offers and writes the app's `.ico` and settings `.png`, on a
/// worker thread. Sends `UserEvent::AppIcon` when done.
fn make_icons(id: String, mut icons: Vec<(String, u32)>, manifest: Option<String>, paths: &sprig_core::paths::Paths, proxy: EventLoopProxy<UserEvent>) {
    let (ico, png) = (paths.app_icon(&id, "ico"), paths.app_icon(&id, "png"));
    std::thread::spawn(move || {
        if let Some(m) = manifest {
            icons.extend(manifest_icons(&m));
        }
        // Largest first; an icon of unknown size goes after the declared ones, the bare
        // /favicon.ico last.
        icons.sort_by_key(|(_, size)| std::cmp::Reverse(*size));
        let ok = icons.iter().any(|(u, _)| {
            let Ok(bytes) = sprig_ext::fetch(u) else { return false };
            let Some(images) = scaled_pngs(&bytes, &ICO_SIZES) else { return false };
            let small = images.iter().find(|(s, _)| *s == 64).map(|(_, p)| p.clone()).unwrap_or_default();
            crate::appshell::write_ico(&ico, &images).is_ok() && std::fs::write(&png, small).is_ok()
        });
        let _ = proxy.send_event(UserEvent::AppIcon { id, ok });
    });
}

/// The icons a web app manifest lists, with absolute addresses.
fn manifest_icons(manifest: &str) -> Vec<(String, u32)> {
    let Ok(bytes) = sprig_ext::fetch(manifest) else { return Vec::new() };
    let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { return Vec::new() };
    v["icons"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|i| !i["type"].as_str().is_some_and(|t| t.contains("svg")) && !i["purpose"].as_str().is_some_and(|p| p.trim() == "maskable"))
                .filter_map(|i| {
                    let size = i["sizes"].as_str().and_then(|s| s.split(['x', 'X', ' ']).next()?.parse().ok()).unwrap_or(0);
                    Some((join_url(manifest, i["src"].as_str()?)?, size))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `href` resolved against the document at `base`.
fn join_url(base: &str, href: &str) -> Option<String> {
    if href.starts_with("https://") || href.starts_with("http://") {
        return Some(href.to_string());
    }
    let origin = url::origin(base)?;
    if let Some(rest) = href.strip_prefix("//") {
        let scheme = base.split_once(':')?.0;
        return Some(format!("{scheme}://{rest}"));
    }
    if href.starts_with('/') {
        return Some(format!("{origin}{href}"));
    }
    let path = base.split(['?', '#']).next()?;
    let dir = &path[..path.rfind('/').filter(|&i| i >= origin.len()).map_or(path.len(), |i| i + 1)];
    let dir = if dir.len() == origin.len() { format!("{origin}/") } else { dir.to_string() };
    Some(format!("{dir}{href}"))
}

/// Decodes an image (PNG, ICO, JPEG, GIF, BMP, WebP: whatever Windows Imaging Component reads)
/// and encodes it as a square PNG at each of `sizes`. From an ICO the largest image is used.
fn scaled_pngs(bytes: &[u8], sizes: &[u32]) -> Option<Vec<(u32, Vec<u8>)>> {
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::*;
    unsafe {
        // The worker thread joins the multithreaded apartment; WIC works in either.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let input = factory.CreateStream().ok()?;
        input.InitializeFromMemory(bytes).ok()?;
        let decoder = factory.CreateDecoderFromStream(&input, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        let mut best: Option<(u32, IWICBitmapFrameDecode)> = None;
        for i in 0..decoder.GetFrameCount().ok()? {
            let frame = decoder.GetFrame(i).ok()?;
            let (mut w, mut h) = (0, 0);
            frame.GetSize(&mut w, &mut h).ok()?;
            if best.as_ref().is_none_or(|(b, _)| w.min(h) > *b) {
                best = Some((w.min(h), frame));
            }
        }
        let (_, frame) = best?;
        let converter = factory.CreateFormatConverter().ok()?;
        converter.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut out = Vec::new();
        for &size in sizes {
            let scaler = factory.CreateBitmapScaler().ok()?;
            scaler.Initialize(&converter, size, size, WICBitmapInterpolationModeHighQualityCubic).ok()?;
            let stream = windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal(windows::Win32::Foundation::HGLOBAL::default(), true).ok()?;
            let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).ok()?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache).ok()?;
            let mut frame_out = None;
            encoder.CreateNewFrame(&mut frame_out, std::ptr::null_mut()).ok()?;
            let frame_out = frame_out?;
            frame_out.Initialize(None).ok()?;
            frame_out.SetSize(size, size).ok()?;
            let mut format = GUID_WICPixelFormat32bppBGRA;
            frame_out.SetPixelFormat(&mut format).ok()?;
            frame_out.WriteSource(&scaler, std::ptr::null()).ok()?;
            frame_out.Commit().ok()?;
            encoder.Commit().ok()?;
            out.push((size, read_stream(&stream)?));
        }
        Some(out)
    }
}

fn read_stream(stream: &windows::Win32::System::Com::IStream) -> Option<Vec<u8>> {
    use windows::Win32::System::Com::STREAM_SEEK_SET;
    let mut bytes = Vec::new();
    let mut buf = [0u8; 16384];
    unsafe {
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        loop {
            let mut read = 0u32;
            stream.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut read)).ok().ok()?;
            if read == 0 {
                break;
            }
            bytes.extend_from_slice(&buf[..read as usize]);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_icon_addresses_resolve_like_a_browser() {
        let m = "https://web.example.com/app/manifest.json?v=2";
        assert_eq!(join_url(m, "icon.png").as_deref(), Some("https://web.example.com/app/icon.png"));
        assert_eq!(join_url(m, "/img/i.png").as_deref(), Some("https://web.example.com/img/i.png"));
        assert_eq!(join_url(m, "//cdn.example.net/i.png").as_deref(), Some("https://cdn.example.net/i.png"));
        assert_eq!(join_url(m, "https://x.test/a.png").as_deref(), Some("https://x.test/a.png"));
        assert_eq!(join_url("https://web.example.com/manifest.json", "i.png").as_deref(), Some("https://web.example.com/i.png"));
        assert_eq!(join_url("https://web.example.com", "i.png").as_deref(), Some("https://web.example.com/i.png"));
    }
}
