//! WebView2 behaviour that wry does not expose: navigation events, permissions, downloads,
//! certificate errors, accelerator keys, tab suspension and browser extensions.
//!
//! The wiring follows evergreen-browser's `accelerator.rs`. Differences:
//! - events go to a [`Sink`] closure instead of a concrete application event type;
//! - every download has its own id, and the Save As dialog is shown after the WebView2
//!   callback returned (the callback holds a deferral meanwhile);
//! - suspension and extensions are implemented.
//!
//! All functions must run on the UI thread that created the WebView.

#![cfg(windows)]

pub mod events;
pub mod browsing_data;
pub mod extensions;
pub mod internal;
pub mod keys;
pub mod suspend;

pub use events::{attach, cancel_download, keep_in_scope, notification_clicked, notification_closed, notification_shown, resolve_download, resolve_permission, save_dialog, store_site_permission, DownloadState, Sink, TabEvent};
pub use keys::{attach_keys, Key};

use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2, COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC};
use wry::{WebView, WebViewExtWindows};

/// Gives keyboard focus to the page.
pub fn focus(wv: &WebView) {
    let _ = unsafe { wv.controller().MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) };
}

/// The core WebView2 object behind a wry WebView.
pub fn core(wv: &WebView) -> Option<ICoreWebView2> {
    unsafe { wv.controller().CoreWebView2() }.ok()
}

/// Converts a WebView2-allocated string and frees it.
pub(crate) fn take(p: windows_core::PWSTR) -> String {
    webview2_com::take_pwstr(p)
}

/// Calls a Chrome DevTools Protocol method on the page and passes the JSON result back.
/// Used by the test harness and by the DevTools port to learn a tab's target id.
pub fn cdp(wv: &WebView, method: &str, params: &str, done: impl FnOnce(Result<String, String>) + 'static) {
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows_core::HSTRING;
    let Some(core) = core(wv) else { return done(Err("WebView is not ready".into())) };
    let mut done = Some(done);
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json: String| {
        if let Some(done) = done.take() {
            done(result.map(|_| json).map_err(|e| e.to_string()));
        }
        Ok(())
    }));
    let _ = unsafe { core.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(params), &handler) };
}
