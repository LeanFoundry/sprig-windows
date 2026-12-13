//! Serves the browser's own pages (`http://sprig.localhost/...`) in a WebView that shows web pages.
//!
//! wry's `with_custom_protocol` registers its filter for every request source, workers included
//! (`AddWebResourceRequestedFilterWithRequestSourceKinds` with `..._SOURCE_KINDS_ALL`). On a page
//! WebView that routes the service and shared workers of every site in the profile through that
//! tab: a site whose workers outlive the tab, such as Telegram Web, then never finishes loading
//! again until Sprig restarts. The browser's own pages are documents that load no workers, so this
//! filter covers document requests only.

use std::borrow::Cow;
use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2_2, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL};
use webview2_com::WebResourceRequestedEventHandler;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows_core::{Interface, HSTRING};
use wry::http::Response;
use wry::WebView;

/// Answers requests for `http://<host>/...` with `respond(path)`, where `path` starts with `/`
/// and has no query or fragment.
pub fn serve(wv: &WebView, host: &str, respond: impl Fn(&str) -> Response<Cow<'static, [u8]>> + 'static) {
    let Some(core) = crate::core(wv) else { return };
    let Some(env) = core.cast::<ICoreWebView2_2>().ok().and_then(|c| unsafe { c.Environment() }.ok()) else { return };
    let prefix = format!("http://{host}/");
    // The original filter API matches requests made by documents only.
    if unsafe { core.AddWebResourceRequestedFilter(&HSTRING::from(format!("{prefix}*")), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL) }.is_err() {
        return;
    }
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let uri = crate::take({
            let mut p = windows_core::PWSTR::null();
            unsafe { args.Request()?.Uri(&mut p)? };
            p
        });
        let Some(rest) = uri.strip_prefix(&prefix) else { return Ok(()) };
        let path = format!("/{}", rest.split(['?', '#']).next().unwrap_or(""));
        let response = respond(&path);
        let headers: String = response
            .headers()
            .iter()
            .filter_map(|(k, v)| Some(format!("{}: {}\r\n", k, v.to_str().ok()?)))
            .collect();
        let status = response.status();
        let stream = unsafe { SHCreateMemStream(Some(response.body())) };
        let reply = unsafe {
            env.CreateWebResourceResponse(
                stream.as_ref(),
                status.as_u16() as i32,
                &HSTRING::from(status.canonical_reason().unwrap_or("")),
                &HSTRING::from(headers),
            )
        }?;
        unsafe { args.SetResponse(&reply) }
    }));
    let mut token = Default::default();
    let _ = unsafe { core.add_WebResourceRequested(&handler, &mut token) };
}
