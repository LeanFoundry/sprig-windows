//! Clearing browsing data through `ICoreWebView2Profile2`. The data belongs to the WebView2 profile
//! (one user data folder per space), so one call through any WebView of a space clears that space.

use sprig_core::clear::{Kinds, Request};
use webview2_com::ClearBrowsingDataCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows_core::Interface;
use wry::WebView;

fn webview2_kinds(kinds: Kinds) -> COREWEBVIEW2_BROWSING_DATA_KINDS {
    let mut k = 0;
    if kinds.history {
        k |= COREWEBVIEW2_BROWSING_DATA_KINDS_BROWSING_HISTORY.0;
    }
    if kinds.downloads {
        k |= COREWEBVIEW2_BROWSING_DATA_KINDS_DOWNLOAD_HISTORY.0;
    }
    // Cookies and other site data: cookies, local and session storage, IndexedDB, Web SQL,
    // file systems, Cache Storage and service workers.
    if kinds.cookies {
        k |= COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE.0 | COREWEBVIEW2_BROWSING_DATA_KINDS_SERVICE_WORKERS.0;
    }
    if kinds.cache {
        k |= COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE.0;
    }
    if kinds.autofill {
        k |= COREWEBVIEW2_BROWSING_DATA_KINDS_GENERAL_AUTOFILL.0 | COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE.0;
    }
    COREWEBVIEW2_BROWSING_DATA_KINDS(k)
}

/// Clears `req` from the profile of `wv`: `req.since` up to `req.until` (Unix seconds), or
/// everything when `since` is `None`. `site_caches` are the storage keys whose Cache Storage and
/// service workers are cleared without their cookies or other storage, which WebView2's
/// ClearBrowsingData cannot do. `done` runs once on the UI thread when everything finished.
pub fn clear(wv: &WebView, req: Request, site_caches: Vec<String>, done: impl FnOnce(Result<(), String>) + 'static) {
    let kinds = webview2_kinds(req.kinds);
    let calls = usize::from(kinds.0 != 0) + site_caches.len();
    if calls == 0 {
        return done(Ok(()));
    }
    let finish = Finish::new(calls, done);
    // The service worker goes too: one whose caches are gone may answer nothing. It registers
    // again on the site's next visit. A page that is open keeps listing its cache names until
    // the browser process restarts, but their entries are gone and fetched again.
    for key in site_caches {
        let quoted = key.replace('\\', "\\\\").replace('"', "\\\"");
        let params = format!(r#"{{"storageKey":"{quoted}","storageTypes":"cache_storage,service_workers"}}"#);
        let finish = finish.clone();
        crate::cdp(wv, "Storage.clearDataForStorageKey", &params, move |r| {
            finish.one(r.map(|_| ()).map_err(|e| format!("clearing the site cache of {key} failed: {e}")));
        });
    }
    if kinds.0 != 0 {
        clear_kinds(wv, req, kinds, move |r| finish.one(r));
    }
}

/// Counts finished calls and passes the first error, if any, to `done` after the last one.
struct Finish {
    left: std::cell::Cell<usize>,
    error: std::cell::RefCell<Option<String>>,
    done: std::cell::RefCell<Option<Box<dyn FnOnce(Result<(), String>)>>>,
}

impl Finish {
    fn new(calls: usize, done: impl FnOnce(Result<(), String>) + 'static) -> std::rc::Rc<Self> {
        std::rc::Rc::new(Finish { left: calls.into(), error: None.into(), done: Some(Box::new(done) as Box<dyn FnOnce(_)>).into() })
    }

    fn one(&self, result: Result<(), String>) {
        if let Err(e) = result {
            self.error.borrow_mut().get_or_insert(e);
        }
        self.left.set(self.left.get().saturating_sub(1));
        if self.left.get() == 0 {
            if let Some(done) = self.done.borrow_mut().take() {
                done(self.error.borrow_mut().take().map_or(Ok(()), Err));
            }
        }
    }
}

fn clear_kinds(wv: &WebView, req: Request, kinds: COREWEBVIEW2_BROWSING_DATA_KINDS, done: impl FnOnce(Result<(), String>) + 'static) {
    let profile = crate::core(wv)
        .ok_or_else(|| "WebView is not ready".to_string())
        .and_then(|core| unsafe { core.cast::<ICoreWebView2_13>().and_then(|c| c.Profile()) }.map_err(|e| format!("no profile: {e}")))
        .and_then(|p| p.cast::<ICoreWebView2Profile2>().map_err(|e| format!("this WebView2 runtime cannot clear browsing data: {e}")));
    let profile = match profile {
        Ok(p) => p,
        Err(e) => return done(Err(e)),
    };
    let done = std::rc::Rc::new(std::cell::RefCell::new(Some(done)));
    let pending = done.clone();
    let handler = ClearBrowsingDataCompletedHandler::create(Box::new(move |result| {
        if let Some(done) = pending.borrow_mut().take() {
            done(result.map_err(|e| format!("ClearBrowsingData failed: {e}")));
        }
        Ok(())
    }));
    let started = unsafe {
        match req.since {
            None => profile.ClearBrowsingData(kinds, &handler),
            // A minute past the request, so a page that writes while the call runs is still covered.
            Some(start) => profile.ClearBrowsingDataInTimeRange(kinds, start as f64, (req.until + 60) as f64, &handler),
        }
    };
    if let Err(e) = started {
        if let Some(done) = done.borrow_mut().take() {
            done(Err(format!("ClearBrowsingData failed: {e}")));
        }
    }
}
