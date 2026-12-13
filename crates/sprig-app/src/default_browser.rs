//! "Default browser" in settings. Windows does not let a program make itself the default; the user
//! picks it in Settings > Apps > Default apps. Sprig registers the running exe there (so a portable
//! copy works without the installer) and opens Sprig's page in Settings.

use crate::app::App;
use serde_json::{json, Value};
use sprig_core::registration::{self as reg, APP_NAME, URL_PROGID};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::System::Registry::{RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ};
use windows::Win32::UI::Shell::{ShellExecuteW, SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(Clone, Copy, PartialEq, Default)]
pub struct Status {
    /// Windows opens http and https links in Sprig.
    pub default: bool,
    /// Sprig's registration points at this exe, not at another copy.
    pub here: bool,
}

impl Status {
    pub fn read() -> Status {
        let exe = current_exe();
        let default = ["http", "https"].iter().all(|scheme| {
            reg::user_choice_keys(scheme).iter().find_map(|key| read_string(key, "ProgId")).as_deref() == Some(URL_PROGID)
        });
        let command = read_string(&format!(r"Software\Classes\{URL_PROGID}\shell\open\command"), "");
        let here = command.is_some_and(|c| c.eq_ignore_ascii_case(&reg::open_command(&exe)));
        Status { default, here }
    }

    pub fn payload(&self) -> Value {
        json!({ "default": self.default, "here": self.here })
    }
}

fn current_exe() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()
}

fn read_string(key: &str, name: &str) -> Option<String> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut buf = [0u16; 1024];
    let mut size = std::mem::size_of_val(&buf) as u32;
    let result = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
    };
    if result.is_err() {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// Writes Sprig's browser registration for this exe under HKCU.
fn register() -> Result<(), String> {
    let exe = current_exe();
    if exe.is_empty() {
        return Err("cannot find Sprig's own path".into());
    }
    for v in reg::values(&exe) {
        let data: Vec<u16> = v.data.encode_utf16().chain(std::iter::once(0)).collect();
        let result = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(v.key.as_str()),
                &HSTRING::from(v.name),
                REG_SZ.0,
                Some(data.as_ptr().cast()),
                (data.len() * 2) as u32,
            )
        };
        if result.is_err() {
            return Err(format!(r"cannot write HKCU\{}: {}", v.key, windows::core::Error::from(result.to_hresult()).message()));
        }
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    Ok(())
}

impl App {
    /// The settings button: register this exe, then show Sprig's page in Default apps.
    pub fn make_default_browser(&mut self) {
        if let Err(e) = register() {
            crate::log(&format!("default browser: {e}"));
            return;
        }
        let page = HSTRING::from(format!("ms-settings:defaultapps?registeredAppUser={APP_NAME}"));
        unsafe { ShellExecuteW(None, w!("open"), &page, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
        self.refresh_default_browser();
    }

    /// Re-reads the status; open settings pages update when it changed (for example when the user
    /// comes back from Windows Settings).
    pub fn refresh_default_browser(&mut self) {
        let now = Status::read();
        if now != self.default_browser {
            self.default_browser = now;
            self.refresh_settings_pages();
        }
    }
}
