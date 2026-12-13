//! Tab sleep. WebView2 can suspend a hidden page, which frees most of its memory.

use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
use webview2_com::TrySuspendCompletedHandler;
use windows_core::Interface;
use wry::WebView;

/// Hides the page and asks WebView2 to suspend it. `done(true)` when it was suspended, `done(false)`
/// otherwise. WebView2 refuses to suspend a visible page, so the WebView is hidden first; the page
/// stays hidden either way, since only background tabs are put to sleep.
pub fn sleep(wv: &WebView, done: impl FnOnce(bool) + 'static) {
    let _ = wv.set_visible(false);
    let Some(core3) = crate::core(wv).and_then(|c| c.cast::<ICoreWebView2_3>().ok()) else {
        done(false);
        return;
    };
    // Shared so that a call that fails at once, and so never runs the handler, can still report.
    let done = std::rc::Rc::new(std::cell::RefCell::new(Some(Box::new(done) as Box<dyn FnOnce(bool)>)));
    let pending = done.clone();
    let handler = TrySuspendCompletedHandler::create(Box::new(move |result, ok| {
        if let Some(done) = pending.borrow_mut().take() {
            done(result.is_ok() && ok);
        }
        Ok(())
    }));
    if unsafe { core3.TrySuspend(&handler) }.is_err() {
        if let Some(done) = done.borrow_mut().take() {
            done(false);
        }
    }
}

/// Resumes a suspended page. Safe to call on a page that is not suspended.
pub fn wake(wv: &WebView) {
    if let Some(core3) = crate::core(wv).and_then(|c| c.cast::<ICoreWebView2_3>().ok()) {
        let mut suspended = windows_core::BOOL(0);
        if unsafe { core3.IsSuspended(&mut suspended) }.is_ok() && suspended.as_bool() {
            let _ = unsafe { core3.Resume() };
        }
    }
}

pub fn is_suspended(wv: &WebView) -> bool {
    let Some(core3) = crate::core(wv).and_then(|c| c.cast::<ICoreWebView2_3>().ok()) else { return false };
    let mut suspended = windows_core::BOOL(0);
    unsafe { core3.IsSuspended(&mut suspended) }.is_ok() && suspended.as_bool()
}
