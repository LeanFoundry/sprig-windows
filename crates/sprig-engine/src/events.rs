//! Page events: navigation, title, favicon, permissions, certificate errors, downloads.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    BytesReceivedChangedEventHandler, DocumentTitleChangedEventHandler, DownloadStartingEventHandler, FaviconChangedEventHandler,
    HistoryChangedEventHandler, IsDocumentPlayingAudioChangedEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, PermissionRequestedEventHandler, ProcessFailedEventHandler,
    ServerCertificateErrorDetectedEventHandler, SourceChangedEventHandler, StateChangedEventHandler,
    FocusChangedEventHandler, NotificationCloseRequestedEventHandler, NotificationReceivedEventHandler,
};
use windows_core::Interface;
use wry::WebView;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadState {
    InProgress,
    Completed,
    Interrupted,
}

#[derive(Debug, Clone)]
pub enum TabEvent {
    Navigated(String),
    Title(String),
    History { back: bool, forward: bool },
    Favicon(Option<String>),
    Loading(bool),
    Audio(bool),
    /// A page asked for a new window (`target=_blank`, `window.open`).
    NewWindow(String),
    /// A permission prompt waits for [`resolve_permission`].
    Permission { id: u64, origin: String, kind: &'static str },
    Crashed(i32),
    /// The page took keyboard focus, which means the user clicked into it.
    Focused,
    /// A certificate error blocked a request. `status` is a COREWEBVIEW2_WEB_ERROR_STATUS.
    CertError { uri: String, status: i32 },
    /// A download waits for [`resolve_download`] with a destination or a cancel.
    DownloadAsk { id: u64, filename: String, total: i64 },
    Download { id: u64, filename: String, received: i64, total: i64, state: DownloadState },
    /// The page showed a notification (`new Notification(...)`). Sprig shows it and reports what
    /// the user did with [`notification_clicked`] and [`notification_closed`].
    Notification { id: u64, origin: String, title: String, body: String },
    /// The page closed notification `id` itself (`notification.close()`).
    NotificationClosed(u64),
}

/// Receives events on the UI thread. Must not block.
pub type Sink = Arc<dyn Fn(TabEvent) + Send + Sync>;

struct PendingPermission {
    args: ICoreWebView2PermissionRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

struct PendingDownload {
    args: ICoreWebView2DownloadStartingEventArgs,
    op: ICoreWebView2DownloadOperation,
    deferral: ICoreWebView2Deferral,
    filename: String,
    sink: Sink,
}

// COM objects here are created and used on the UI thread only.
unsafe impl Send for PendingPermission {}
unsafe impl Send for PendingDownload {}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static PERMISSIONS: Mutex<Option<HashMap<u64, PendingPermission>>> = Mutex::new(None);
static DOWNLOADS: Mutex<Option<HashMap<u64, PendingDownload>>> = Mutex::new(None);
static RUNNING: Mutex<Option<HashMap<u64, RunningOp>>> = Mutex::new(None);

struct RunningOp(ICoreWebView2DownloadOperation);
unsafe impl Send for RunningOp {}

struct Shown(ICoreWebView2Notification);
unsafe impl Send for Shown {}
static NOTIFICATIONS: Mutex<Option<HashMap<u64, Shown>>> = Mutex::new(None);


fn string_from(f: impl FnOnce(&mut windows_core::PWSTR) -> windows_core::Result<()>) -> Option<String> {
    let mut p = windows_core::PWSTR::null();
    f(&mut p).ok()?;
    (!p.is_null()).then(|| crate::take(p))
}

fn is_blank(url: &str) -> bool {
    url.is_empty() || url == "about:blank" || url.starts_with("data:text/html")
}

fn permission_name(kind: COREWEBVIEW2_PERMISSION_KIND) -> &'static str {
    match kind {
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => "microphone",
        COREWEBVIEW2_PERMISSION_KIND_CAMERA => "camera",
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => "location",
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => "notifications",
        COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS => "motion sensors",
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => "clipboard",
        COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS => "automatic downloads",
        COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE => "file editing",
        COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY => "autoplay",
        COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS => "fonts",
        COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES => "midi devices",
        COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT => "window management",
        // WebView2 reports requests it has no kind for as UNKNOWN; in practice that is
        // `navigator.storage.persist()`, which WhatsApp and other web apps call on every load.
        _ => "storage and other",
    }
}

/// The WebView2 kind Sprig calls `name`; `None` for "storage and other", which WebView2 has no
/// kind for and so cannot store.
fn permission_kind(name: &str) -> Option<COREWEBVIEW2_PERMISSION_KIND> {
    [
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
        COREWEBVIEW2_PERMISSION_KIND_CAMERA,
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION,
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
        COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS,
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ,
        COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS,
        COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE,
        COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY,
        COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS,
        COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES,
        COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT,
    ]
    .into_iter()
    .find(|k| permission_name(*k) == name)
}

/// Writes a site's own answer for `kind` at `origin` (`scheme://host[:port]`) into the WebView2
/// profile of `wv`: allowed, blocked, or (`None`) back to asking. Sprig's site settings stay the
/// source of truth and answer every request, but a page also reads the state without asking
/// (`Notification.permission`, `navigator.permissions.query`). Without this it reads "default"
/// on every load, and a site such as WhatsApp Web shows "notifications are off" although the
/// user allowed them.
pub fn store_site_permission(wv: &WebView, origin: &str, kind: &str, allow: Option<bool>) {
    let Some(kind) = permission_kind(kind) else { return };
    let Some(profile) = crate::core(wv)
        .and_then(|core| unsafe { core.cast::<ICoreWebView2_13>().and_then(|c| c.Profile()) }.ok())
        .and_then(|p| p.cast::<ICoreWebView2Profile4>().ok())
    else {
        return;
    };
    let state = match allow {
        Some(true) => COREWEBVIEW2_PERMISSION_STATE_ALLOW,
        Some(false) => COREWEBVIEW2_PERMISSION_STATE_DENY,
        None => COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
    };
    let origin = windows_core::HSTRING::from(origin);
    let done = webview2_com::SetPermissionStateCompletedHandler::create(Box::new(|_| Ok(())));
    let _ = unsafe { profile.SetPermissionState(kind, &origin, state, &done) };
}

/// Keeps a web app's window on its own site. A page navigation to an address for which
/// `in_scope` is false is cancelled and reported as [`TabEvent::NewWindow`], so the shell opens
/// it in a browser window. Server redirects are let through: sign-in pages often bounce through
/// another host and come back.
pub fn keep_in_scope(webview: &WebView, in_scope: impl Fn(&str) -> bool + 'static, sink: Sink) {
    let Some(core) = crate::core(webview) else { return };
    let h = NavigationStartingEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut redirected = windows_core::BOOL(0);
        let _ = unsafe { args.IsRedirected(&mut redirected) };
        if redirected.as_bool() {
            return Ok(());
        }
        if let Some(uri) = string_from(|p| unsafe { args.Uri(p) }) {
            if !is_blank(&uri) && !in_scope(&uri) {
                let _ = unsafe { args.SetCancel(true) };
                sink(TabEvent::NewWindow(uri));
            }
        }
        Ok(())
    }));
    let mut token = 0;
    let _ = unsafe { core.add_NavigationStarting(&h, &mut token) };
}

/// Subscribes to every event of one page and forwards it to `sink`.
/// `allowed_cert_hosts` lists hosts for which the user accepted a certificate error.
pub fn attach(webview: &WebView, sink: Sink, allowed_cert_hosts: Arc<Mutex<HashSet<String>>>) {
    let Some(core) = crate::core(webview) else { return };

    let history = |core: &ICoreWebView2| {
        let (mut back, mut fwd) = (windows_core::BOOL(0), windows_core::BOOL(0));
        unsafe {
            let _ = core.CanGoBack(&mut back);
            let _ = core.CanGoForward(&mut fwd);
        }
        TabEvent::History { back: back.as_bool(), forward: fwd.as_bool() }
    };

    // Address and title: SourceChanged covers redirects and pushState, HistoryChanged covers back/forward.
    let report_source = {
        let sink = sink.clone();
        move |core: &ICoreWebView2| {
            if let Some(url) = string_from(|p| unsafe { core.Source(p) }) {
                if !is_blank(&url) {
                    sink(TabEvent::Navigated(url));
                }
            }
            if let Some(title) = string_from(|p| unsafe { core.DocumentTitle(p) }) {
                if !title.is_empty() {
                    sink(TabEvent::Title(title));
                }
            }
            sink(history(core));
        }
    };
    let mut token = Default::default();
    {
        use wry::WebViewExtWindows;
        let s = sink.clone();
        let h = FocusChangedEventHandler::create(Box::new(move |_, _| {
            s(TabEvent::Focused);
            Ok(())
        }));
        let _ = unsafe { webview.controller().add_GotFocus(&h, &mut token) };
    }
    let c = core.clone();
    let report = report_source.clone();
    let h = SourceChangedEventHandler::create(Box::new(move |_, _| {
        report(&c);
        Ok(())
    }));
    let _ = unsafe { core.add_SourceChanged(&h, &mut token) };
    let c = core.clone();
    let h = HistoryChangedEventHandler::create(Box::new(move |_, _| {
        report_source(&c);
        Ok(())
    }));
    let _ = unsafe { core.add_HistoryChanged(&h, &mut token) };

    let (c, s) = (core.clone(), sink.clone());
    let h = DocumentTitleChangedEventHandler::create(Box::new(move |_, _| {
        if let Some(title) = string_from(|p| unsafe { c.DocumentTitle(p) }) {
            s(TabEvent::Title(title));
        }
        Ok(())
    }));
    let _ = unsafe { core.add_DocumentTitleChanged(&h, &mut token) };

    let s = sink.clone();
    let h = NavigationStartingEventHandler::create(Box::new(move |_, _| {
        s(TabEvent::Loading(true));
        Ok(())
    }));
    let _ = unsafe { core.add_NavigationStarting(&h, &mut token) };
    let s = sink.clone();
    let h = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
        s(TabEvent::Loading(false));
        Ok(())
    }));
    let _ = unsafe { core.add_NavigationCompleted(&h, &mut token) };

    if let Ok(core15) = core.cast::<ICoreWebView2_15>() {
        let (c, s) = (core15.clone(), sink.clone());
        let h = FaviconChangedEventHandler::create(Box::new(move |_, _| {
            s(TabEvent::Favicon(string_from(|p| unsafe { c.FaviconUri(p) }).filter(|u| !u.is_empty())));
            Ok(())
        }));
        let _ = unsafe { core15.add_FaviconChanged(&h, &mut token) };
    }
    if let Ok(core8) = core.cast::<ICoreWebView2_8>() {
        let (c, s) = (core8.clone(), sink.clone());
        let h = IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |_, _| {
            let mut playing = windows_core::BOOL(0);
            let _ = unsafe { c.IsDocumentPlayingAudio(&mut playing) };
            s(TabEvent::Audio(playing.as_bool()));
            Ok(())
        }));
        let _ = unsafe { core8.add_IsDocumentPlayingAudioChanged(&h, &mut token) };
    }

    let s = sink.clone();
    let h = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            if let Some(uri) = string_from(|p| unsafe { args.Uri(p) }).filter(|u| !u.is_empty()) {
                let _ = unsafe { args.SetHandled(true) };
                s(TabEvent::NewWindow(uri));
            }
        }
        Ok(())
    }));
    let _ = unsafe { core.add_NewWindowRequested(&h, &mut token) };

    let s = sink.clone();
    let h = PermissionRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let Ok(deferral) = (unsafe { args.GetDeferral() }) else { return Ok(()) };
        // Sprig keeps the answers (site settings) and writes a site's own answers into the profile
        // itself (`store_site_permission`), so a later change reaches it too. An answer WebView2
        // saved on its own here would be per origin and outside Sprig's settings.
        if let Ok(args3) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
            let _ = unsafe { args3.SetSavesInProfile(false) };
        }
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let origin = string_from(|p| unsafe { args.Uri(p) }).unwrap_or_default();
        let mut kind = COREWEBVIEW2_PERMISSION_KIND(0);
        let _ = unsafe { args.PermissionKind(&mut kind) };
        PERMISSIONS
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(id, PendingPermission { args: args.clone(), deferral });
        s(TabEvent::Permission { id, origin, kind: permission_name(kind) });
        Ok(())
    }));
    let _ = unsafe { core.add_PermissionRequested(&h, &mut token) };

    // A page's notifications: shown by Sprig (Windows toasts with its own ID), so a click can bring
    // back the tab that sent it. WebView2's own toast cannot tell Sprig it was clicked. Notifications
    // from service workers do not come through here; WebView2 still shows those.
    if let Ok(core24) = core.cast::<ICoreWebView2_24>() {
        let s = sink.clone();
        let h = NotificationReceivedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let Ok(n) = (unsafe { args.Notification() }) else { return Ok(()) };
            unsafe { args.SetHandled(true)? };
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let origin = string_from(|p| unsafe { args.SenderOrigin(p) }).unwrap_or_default();
            let title = string_from(|p| unsafe { n.Title(p) }).unwrap_or_default();
            let body = string_from(|p| unsafe { n.Body(p) }).unwrap_or_default();
            let closed = s.clone();
            let h = NotificationCloseRequestedEventHandler::create(Box::new(move |_, _| {
                closed(TabEvent::NotificationClosed(id));
                Ok(())
            }));
            let mut token = Default::default();
            let _ = unsafe { n.add_CloseRequested(&h, &mut token) };
            NOTIFICATIONS.lock().unwrap().get_or_insert_with(HashMap::new).insert(id, Shown(n));
            s(TabEvent::Notification { id, origin, title, body });
            Ok(())
        }));
        let _ = unsafe { core24.add_NotificationReceived(&h, &mut token) };
    }

    let s = sink.clone();
    let h = ProcessFailedEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND(0);
            let _ = unsafe { args.ProcessFailedKind(&mut kind) };
            s(TabEvent::Crashed(kind.0));
        }
        Ok(())
    }));
    let _ = unsafe { core.add_ProcessFailed(&h, &mut token) };

    if let Ok(core14) = core.cast::<ICoreWebView2_14>() {
        let s = sink.clone();
        let h = ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let uri = string_from(|p| unsafe { args.RequestUri(p) }).unwrap_or_default();
            let mut status = COREWEBVIEW2_WEB_ERROR_STATUS(0);
            let _ = unsafe { args.ErrorStatus(&mut status) };
            let host = url_host(&uri);
            let allowed = allowed_cert_hosts.lock().map(|set| set.contains(&host)).unwrap_or(false);
            let action = if allowed {
                COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW
            } else {
                COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL
            };
            let _ = unsafe { args.SetAction(action) };
            if !allowed {
                s(TabEvent::CertError { uri, status: status.0 });
            }
            Ok(())
        }));
        let _ = unsafe { core14.add_ServerCertificateErrorDetected(&h, &mut token) };
    }

    if let Ok(core4) = core.cast::<ICoreWebView2_4>() {
        let s = sink.clone();
        let h = DownloadStartingEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let (Ok(op), Ok(deferral)) = (unsafe { args.DownloadOperation() }, unsafe { args.GetDeferral() }) else {
                return Ok(());
            };
            let suggested = string_from(|p| unsafe { args.ResultFilePath(p) }).unwrap_or_default();
            let filename = Path::new(&suggested)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "download".into());
            let mut total = 0i64;
            let _ = unsafe { op.TotalBytesToReceive(&mut total) };
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            // Stop the built-in download bubble; the shell shows its own UI.
            let _ = unsafe { args.SetHandled(true) };
            DOWNLOADS.lock().unwrap().get_or_insert_with(HashMap::new).insert(
                id,
                PendingDownload { args: args.clone(), op, deferral, filename: filename.clone(), sink: s.clone() },
            );
            s(TabEvent::DownloadAsk { id, filename, total });
            Ok(())
        }));
        let _ = unsafe { core4.add_DownloadStarting(&h, &mut token) };
    }
}

fn url_host(uri: &str) -> String {
    let rest = uri.split("://").nth(1).unwrap_or(uri);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    match host_port.rsplit_once(':') {
        Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) => h.to_string(),
        _ => host_port.to_string(),
    }
}

/// Tells the page that notification `id` is on screen (its `show` event).
pub fn notification_shown(id: u64) {
    // Taken out of the lock first: the page's handler may close the notification in turn.
    let n = NOTIFICATIONS.lock().unwrap().as_ref().and_then(|m| m.get(&id)).map(|n| n.0.clone());
    if let Some(n) = n {
        let _ = unsafe { n.ReportShown() };
    }
}

/// Tells the page that notification `id` was clicked (its `click` event, where a site opens the
/// chat or mail it was about).
pub fn notification_clicked(id: u64) {
    // Taken out of the lock first: the page's handler may close the notification in turn.
    let n = NOTIFICATIONS.lock().unwrap().as_ref().and_then(|m| m.get(&id)).map(|n| n.0.clone());
    if let Some(n) = n {
        let _ = unsafe { n.ReportClicked() };
    }
}

/// Tells the page that notification `id` is gone (its `close` event) and forgets it.
pub fn notification_closed(id: u64) {
    let n = NOTIFICATIONS.lock().unwrap().as_mut().and_then(|m| m.remove(&id));
    if let Some(n) = n {
        let _ = unsafe { n.0.ReportClosed() };
    }
}

/// Answers a [`TabEvent::Permission`] prompt.
pub fn resolve_permission(id: u64, allow: bool) {
    let Some(p) = PERMISSIONS.lock().unwrap().as_mut().and_then(|m| m.remove(&id)) else { return };
    let state = if allow { COREWEBVIEW2_PERMISSION_STATE_ALLOW } else { COREWEBVIEW2_PERMISSION_STATE_DENY };
    unsafe {
        let _ = p.args.SetState(state);
        let _ = p.deferral.Complete();
    }
}

/// Answers a [`TabEvent::DownloadAsk`]: `Some(path)` saves there, `None` cancels.
pub fn resolve_download(id: u64, destination: Option<PathBuf>) {
    let Some(d) = DOWNLOADS.lock().unwrap().as_mut().and_then(|m| m.remove(&id)) else { return };
    match destination {
        None => unsafe {
            let _ = d.args.SetCancel(true);
            let _ = d.deferral.Complete();
        },
        Some(path) => {
            let wide: Vec<u16> = path.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
            unsafe {
                let _ = d.args.SetResultFilePath(windows_core::PCWSTR(wide.as_ptr()));
                let _ = d.deferral.Complete();
            }
            track_download(id, d.op, d.filename, d.sink);
        }
    }
}

fn track_download(id: u64, op: ICoreWebView2DownloadOperation, filename: String, sink: Sink) {
    RUNNING.lock().unwrap().get_or_insert_with(HashMap::new).insert(id, RunningOp(op.clone()));
    let report = {
        let (op, filename, sink) = (op.clone(), filename.clone(), sink.clone());
        move || {
            let (mut received, mut total) = (0i64, 0i64);
            let mut state = COREWEBVIEW2_DOWNLOAD_STATE(0);
            unsafe {
                let _ = op.BytesReceived(&mut received);
                let _ = op.TotalBytesToReceive(&mut total);
                let _ = op.State(&mut state);
            }
            let state = match state {
                COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => DownloadState::Completed,
                COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED => DownloadState::Interrupted,
                _ => DownloadState::InProgress,
            };
            if state != DownloadState::InProgress {
                if let Some(m) = RUNNING.lock().unwrap().as_mut() {
                    m.remove(&id);
                }
            }
            sink(TabEvent::Download { id, filename: filename.clone(), received, total, state });
        }
    };
    let mut token = Default::default();
    let r = report.clone();
    let h = BytesReceivedChangedEventHandler::create(Box::new(move |_, _| {
        r();
        Ok(())
    }));
    let _ = unsafe { op.add_BytesReceivedChanged(&h, &mut token) };
    let r = report.clone();
    let h = StateChangedEventHandler::create(Box::new(move |_, _| {
        r();
        Ok(())
    }));
    let _ = unsafe { op.add_StateChanged(&h, &mut token) };
    report();
}

/// Cancels a running download.
pub fn cancel_download(id: u64) {
    let op = RUNNING.lock().unwrap().as_mut().and_then(|m| m.remove(&id));
    if let Some(op) = op {
        let _ = unsafe { op.0.Cancel() };
    }
}

/// Shows the Save As dialog. Call it from the UI loop after the [`TabEvent::DownloadAsk`]
/// callback returned, never from inside the callback.
pub fn save_dialog(default_filename: &str, initial_dir: Option<&Path>) -> Option<PathBuf> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    use windows::Win32::UI::Shell::{FileSaveDialog, IFileSaveDialog, SHCreateItemFromParsingName, IShellItem, SIGDN_FILESYSPATH};

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL).ok()?;
        let name = wide(default_filename);
        let _ = dialog.SetFileName(PCWSTR(name.as_ptr()));
        let title = wide("Save as");
        let _ = dialog.SetTitle(PCWSTR(title.as_ptr()));
        if let Some(dir) = initial_dir {
            let dir = wide(&dir.to_string_lossy());
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(dir.as_ptr()), None) {
                let _ = dialog.SetFolder(&item);
            }
        }
        dialog.Show(None).ok()?;
        let item = dialog.GetResult().ok()?;
        let path = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = path.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(path.0 as *const _));
        s.map(PathBuf::from)
    }
}
