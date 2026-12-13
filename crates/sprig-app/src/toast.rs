//! Site notifications as Windows toasts. WebView2 hands each page notification to Sprig
//! (`TabEvent::Notification`); Sprig shows it under its own AppUserModelID, so a click comes back
//! here and brings up the tab that sent it, and the page gets its `click` event.
//!
//! A portable copy has no Start menu shortcut, so its ID is registered under
//! `HKCU\Software\Classes\AppUserModelId`, which is what Windows needs to show its toasts.

use crate::app::UserEvent;
use sprig_core::tabs::TabId;
use std::cell::RefCell;
use std::collections::HashMap;
use windows::core::{IInspectable, Ref, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastDismissalReason, ToastDismissedEventArgs, ToastFailedEventArgs, ToastNotification, ToastNotificationManager, ToastNotifier};
use winit::event_loop::EventLoopProxy;

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

struct State {
    notifier: ToastNotifier,
    /// Each toast on screen or in the notification center, with the space and tab that sent it.
    shown: HashMap<u64, (ToastNotification, u64, TabId)>,
}

/// Registers `app_id` for toasts (display name `name`) and makes the notifier. Called once at
/// startup on the UI thread; without it notifications fall back to nothing being shown.
pub fn init(app_id: &str, name: &str) {
    if let Err(e) = register(app_id, name) {
        crate::log(&format!("notifications: {e}"));
    }
    match ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id)) {
        Ok(notifier) => {
            // Toasts left from an earlier run point at tabs this run doesn't know: a click on one
            // would do nothing, so they go.
            if let Ok(history) = ToastNotificationManager::History() {
                let _ = history.ClearWithId(&HSTRING::from(app_id));
            }
            STATE.with(|s| *s.borrow_mut() = Some(State { notifier, shown: HashMap::new() }))
        }
        Err(e) => crate::log(&format!("notifications: no toast notifier: {e}")),
    }
}

fn register(app_id: &str, name: &str) -> Result<(), String> {
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let key = format!(r"Software\Classes\AppUserModelId\{app_id}");
    let data: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key.as_str()), &HSTRING::from("DisplayName"), REG_SZ.0, Some(data.as_ptr().cast()), (data.len() * 2) as u32)
    };
    if result.is_err() {
        return Err(format!(r"cannot write HKCU\{key}: {}", windows::core::Error::from(result.to_hresult()).message()));
    }
    Ok(())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// The toast XML: title, body, and the site in the attribution line.
pub fn xml(title: &str, body: &str, origin: &str) -> String {
    let host = origin.split("://").nth(1).unwrap_or(origin).trim_end_matches('/');
    let body = if body.is_empty() { String::new() } else { format!("<text>{}</text>", escape(body)) };
    format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text>{body}<text placement="attribution">{}</text></binding></visual></toast>"#,
        escape(if title.is_empty() { host } else { title }),
        escape(host)
    )
}

/// Shows notification `id` from tab `tab` of space `space`. A click sends
/// [`UserEvent::NotificationClicked`]; the user dismissing it sends [`UserEvent::NotificationClosed`].
pub fn show(proxy: &EventLoopProxy<UserEvent>, space: u64, tab: TabId, id: u64, title: &str, body: &str, origin: &str) {
    let shown = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some(state) = s.as_mut() else { return Err("no toast notifier".to_string()) };
        let toast = make(proxy, space, tab, id, title, body, origin).map_err(|e| e.to_string())?;
        state.notifier.Show(&toast).map_err(|e| e.to_string())?;
        state.shown.insert(id, (toast, space, tab));
        Ok(())
    });
    match shown {
        Ok(()) => sprig_engine::notification_shown(id),
        Err(e) => {
            crate::log(&format!("notifications: cannot show one from {origin}: {e}"));
            sprig_engine::notification_closed(id);
        }
    }
}

fn make(proxy: &EventLoopProxy<UserEvent>, space: u64, tab: TabId, id: u64, title: &str, body: &str, origin: &str) -> windows::core::Result<ToastNotification> {
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml(title, body, origin)))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    // The handlers run on a Windows thread; they only post to the UI thread.
    let p = proxy.clone();
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_: Ref<ToastNotification>, _: Ref<IInspectable>| {
        let _ = p.send_event(UserEvent::NotificationClicked { space, tab, id });
        Ok(())
    }))?;
    let p = proxy.clone();
    toast.Dismissed(&TypedEventHandler::<ToastNotification, ToastDismissedEventArgs>::new(move |_: Ref<ToastNotification>, args: Ref<ToastDismissedEventArgs>| {
        // A toast that timed out waits in the notification center and can still be clicked;
        // one Sprig hid was already reported closed.
        if let Some(args) = args.as_ref() {
            if args.Reason()? == ToastDismissalReason::UserCanceled {
                let _ = p.send_event(UserEvent::NotificationClosed { id });
            }
        }
        Ok(())
    }))?;
    let p = proxy.clone();
    toast.Failed(&TypedEventHandler::<ToastNotification, ToastFailedEventArgs>::new(move |_: Ref<ToastNotification>, _: Ref<ToastFailedEventArgs>| {
        let _ = p.send_event(UserEvent::NotificationClosed { id });
        Ok(())
    }))?;
    Ok(toast)
}

/// Removes notification `id` from the screen and the notification center, and forgets it.
pub fn hide(id: u64) {
    STATE.with(|s| {
        if let Some(state) = s.borrow_mut().as_mut() {
            if let Some((toast, ..)) = state.shown.remove(&id) {
                let _ = state.notifier.Hide(&toast);
            }
        }
    });
}

/// The newest notification still shown, as the click on it would report it (bench).
pub fn newest() -> Option<UserEvent> {
    STATE.with(|s| {
        let s = s.borrow();
        let (id, (_, space, tab)) = s.as_ref()?.shown.iter().max_by_key(|(id, _)| **id)?;
        Some(UserEvent::NotificationClicked { space: *space, tab: *tab, id: *id })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_text_is_escaped_and_names_the_site() {
        let x = xml("Ann & <Bob>", "", "https://web.whatsapp.com");
        assert!(x.contains("<text>Ann &amp; &lt;Bob&gt;</text><text placement=\"attribution\">web.whatsapp.com</text>"), "{x}");
        let x = xml("", "Hi \"there\"", "https://teams.microsoft.com/");
        assert!(x.contains("<text>teams.microsoft.com</text><text>Hi &quot;there&quot;</text>"), "an untitled toast shows the site: {x}");
    }
}
