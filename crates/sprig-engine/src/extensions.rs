//! Browser extensions through `ICoreWebView2Profile7`. Extensions belong to the profile
//! (the WebView2 user data folder), so one call covers every WebView of a space.
//! The WebView2 environment must have been created with extensions enabled
//! (wry: `with_browser_extensions_enabled(true)`).

use std::path::Path;
use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2BrowserExtension, ICoreWebView2Profile7, ICoreWebView2_13};
use webview2_com::{
    BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler, ProfileAddBrowserExtensionCompletedHandler,
    ProfileGetBrowserExtensionsCompletedHandler,
};
use windows_core::{Interface, HSTRING};
use wry::WebView;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionInfo {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

type Done<T> = Box<dyn FnOnce(Result<T, String>) + 'static>;

fn profile(wv: &WebView) -> Result<ICoreWebView2Profile7, String> {
    let core = crate::core(wv).ok_or("WebView is not ready")?;
    let p = unsafe { core.cast::<ICoreWebView2_13>().and_then(|c| c.Profile()) }.map_err(|e| format!("no profile: {e}"))?;
    p.cast::<ICoreWebView2Profile7>().map_err(|e| format!("this WebView2 runtime has no extension support: {e}"))
}

fn describe(ext: &ICoreWebView2BrowserExtension) -> ExtensionInfo {
    let mut id = windows_core::PWSTR::null();
    let mut name = windows_core::PWSTR::null();
    let mut enabled = windows_core::BOOL(0);
    unsafe {
        let _ = ext.Id(&mut id);
        let _ = ext.Name(&mut name);
        let _ = ext.IsEnabled(&mut enabled);
    }
    ExtensionInfo { id: crate::take(id), name: crate::take(name), enabled: enabled.as_bool() }
}

/// Installs an unpacked extension folder. The folder must stay in place: WebView2 reads it
/// from there and drops the extension from the profile when the files change.
pub fn add(wv: &WebView, dir: &Path, done: impl FnOnce(Result<ExtensionInfo, String>) + 'static) {
    let profile = match profile(wv) {
        Ok(p) => p,
        Err(e) => return done(Err(e)),
    };
    let done = slot(Box::new(done) as Done<ExtensionInfo>);
    let pending = done.clone();
    let handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |result, ext| {
        if let Some(done) = pending.borrow_mut().take() {
            done(match (result, ext) {
                (Ok(()), Some(ext)) => Ok(describe(&ext)),
                (Err(e), _) => Err(format!("AddBrowserExtension failed: {e}")),
                (Ok(()), None) => Err("AddBrowserExtension returned no extension".into()),
            });
        }
        Ok(())
    }));
    if let Err(e) = unsafe { profile.AddBrowserExtension(&HSTRING::from(dir), &handler) } {
        fail(&done, format!("AddBrowserExtension failed: {e}"));
    }
}

/// A callback shared between a WebView2 completion handler and the code that calls the API, so a
/// call that fails at once (and so never runs the handler) still reports to its caller.
type Slot<T> = std::rc::Rc<std::cell::RefCell<Option<Done<T>>>>;

fn slot<T>(done: Done<T>) -> Slot<T> {
    std::rc::Rc::new(std::cell::RefCell::new(Some(done)))
}

fn fail<T>(slot: &Slot<T>, message: String) {
    if let Some(done) = slot.borrow_mut().take() {
        done(Err(message));
    }
}

/// Lists the extensions installed in the profile.
pub fn list(wv: &WebView, done: impl FnOnce(Result<Vec<ExtensionInfo>, String>) + 'static) {
    let profile = match profile(wv) {
        Ok(p) => p,
        Err(e) => return done(Err(e)),
    };
    let done = slot(Box::new(done) as Done<Vec<ExtensionInfo>>);
    let pending = done.clone();
    let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |result, list| {
        if let Some(done) = pending.borrow_mut().take() {
            done(match (result, list) {
                (Ok(()), Some(list)) => {
                    let mut count = 0u32;
                    let _ = unsafe { list.Count(&mut count) };
                    Ok((0..count).filter_map(|i| unsafe { list.GetValueAtIndex(i) }.ok()).map(|e| describe(&e)).collect())
                }
                (Err(e), _) => Err(format!("GetBrowserExtensions failed: {e}")),
                (Ok(()), None) => Ok(Vec::new()),
            });
        }
        Ok(())
    }));
    if let Err(e) = unsafe { profile.GetBrowserExtensions(&handler) } {
        fail(&done, format!("GetBrowserExtensions failed: {e}"));
    }
}

fn with_extension(wv: &WebView, id: &str, f: impl FnOnce(Result<ICoreWebView2BrowserExtension, String>) + 'static) {
    let id = id.to_string();
    let profile = match profile(wv) {
        Ok(p) => p,
        Err(e) => return f(Err(e)),
    };
    let f = slot(Box::new(f) as Done<ICoreWebView2BrowserExtension>);
    let pending = f.clone();
    let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |result, list| {
        let Some(f) = pending.borrow_mut().take() else { return Ok(()) };
        let found = match (result, list) {
            (Ok(()), Some(list)) => {
                let mut count = 0u32;
                let _ = unsafe { list.Count(&mut count) };
                (0..count)
                    .filter_map(|i| unsafe { list.GetValueAtIndex(i) }.ok())
                    .find(|e| describe(e).id == id)
                    .ok_or_else(|| format!("extension {id} is not installed"))
            }
            (Err(e), _) => Err(format!("GetBrowserExtensions failed: {e}")),
            (Ok(()), None) => Err(format!("extension {id} is not installed")),
        };
        f(found);
        Ok(())
    }));
    if let Err(e) = unsafe { profile.GetBrowserExtensions(&handler) } {
        fail(&f, format!("GetBrowserExtensions failed: {e}"));
    }
}

pub fn remove(wv: &WebView, id: &str, done: impl FnOnce(Result<(), String>) + 'static) {
    with_extension(wv, id, move |ext| match ext {
        Err(e) => done(Err(e)),
        Ok(ext) => {
            let done = slot(Box::new(done) as Done<()>);
            let pending = done.clone();
            let handler = BrowserExtensionRemoveCompletedHandler::create(Box::new(move |result| {
                if let Some(done) = pending.borrow_mut().take() {
                    done(result.map_err(|e| format!("Remove failed: {e}")));
                }
                Ok(())
            }));
            if let Err(e) = unsafe { ext.Remove(&handler) } {
                fail(&done, format!("Remove failed: {e}"));
            }
        }
    });
}

pub fn set_enabled(wv: &WebView, id: &str, enabled: bool, done: impl FnOnce(Result<(), String>) + 'static) {
    with_extension(wv, id, move |ext| match ext {
        Err(e) => done(Err(e)),
        Ok(ext) => {
            let done = slot(Box::new(done) as Done<()>);
            let pending = done.clone();
            let handler = BrowserExtensionEnableCompletedHandler::create(Box::new(move |result| {
                if let Some(done) = pending.borrow_mut().take() {
                    done(result.map_err(|e| format!("Enable failed: {e}")));
                }
                Ok(())
            }));
            if let Err(e) = unsafe { ext.Enable(enabled, &handler) } {
                fail(&done, format!("Enable failed: {e}"));
            }
        }
    });
}
