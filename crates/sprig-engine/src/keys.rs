//! Browser shortcuts must be caught before the page sees them. WebView2 reports every key
//! press on the controller first, and `SetHandled(true)` stops it from reaching the page.

use std::sync::Arc;
use webview2_com::AcceleratorKeyPressedEventHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
use wry::{WebView, WebViewExtWindows};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    /// Windows virtual-key code.
    pub vkey: u32,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

fn down(vk: i32) -> bool {
    let state = unsafe { GetAsyncKeyState(vk) };
    state < 0
}

/// `on_key` returns true when it consumed the key. Plain letters and digits are never
/// reported: only chords with Ctrl or Alt, function keys and Escape.
pub fn attach_keys(webview: &WebView, on_key: Arc<dyn Fn(Key) -> bool + Send + Sync>) {
    let controller = webview.controller().clone();
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_sender, args| {
        let Some(args) = args else { return Ok(()) };
        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND(0);
        if unsafe { args.KeyEventKind(&mut kind) }.is_err() {
            return Ok(());
        }
        if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
            return Ok(());
        }
        let mut vkey = 0u32;
        if unsafe { args.VirtualKey(&mut vkey) }.is_err() {
            return Ok(());
        }
        let key = Key {
            vkey,
            ctrl: down(VK_CONTROL.0 as i32),
            alt: down(VK_MENU.0 as i32),
            shift: down(VK_SHIFT.0 as i32),
        };
        let function_key = (0x70..=0x87).contains(&vkey);
        if !(key.ctrl || key.alt || function_key || vkey == 0x1B) {
            return Ok(());
        }
        if on_key(key) {
            let _ = unsafe { args.SetHandled(true) };
        }
        Ok(())
    }));
    let mut token = Default::default();
    let _ = unsafe { controller.add_AcceleratorKeyPressed(&handler, &mut token) };
}
