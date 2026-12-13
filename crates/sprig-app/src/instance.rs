//! One process per data folder. WebView2 and Sprig's own files (session, history) cannot be shared
//! by two processes, so a second start on the same folder (a link opened from another app, the
//! Start menu, a profile that is already open) sends its addresses to the running process over
//! `\\.\pipe\sprig-open-<key>` and exits. The running process opens them and comes to the front.

use crate::app::UserEvent;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::Storage::FileSystem::PIPE_ACCESS_INBOUND;
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
use winit::event_loop::EventLoopProxy;

/// A stable name for a data folder: FNV-1a of its lower-cased path, the same in every build.
fn key(root: &Path) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in root.to_string_lossy().to_lowercase().bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn pipe_name(root: &Path) -> String {
    format!(r"\\.\pipe\sprig-open-{}", key(root))
}

/// True when this process is the first for `root`. The mutex is held until the process exits.
pub fn claim(root: &Path) -> bool {
    let name = HSTRING::from(format!(r"Local\sprig-{}", key(root)));
    match unsafe { CreateMutexW(None, true, &name) } {
        // The handle is deliberately never closed: it marks this process as the owner.
        Ok(_) => (unsafe { GetLastError() }) != ERROR_ALREADY_EXISTS,
        // Without a mutex there is no way to tell, so run rather than refuse to start.
        Err(_) => true,
    }
}

/// Sends `urls` and the web app to open (`--app-id`) to the process that owns `root`. It may
/// still be starting, so this retries for a few seconds before giving up.
pub fn forward(root: &Path, urls: &[String], app: Option<&str>) -> bool {
    // The running process may only take the foreground if this one, which the user started, lets it.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let line = serde_json::json!({ "urls": urls, "app": app }).to_string() + "\n";
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(mut pipe) = std::fs::OpenOptions::new().write(true).open(pipe_name(root)) {
            return pipe.write_all(line.as_bytes()).is_ok();
        }
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Listens for [`forward`] calls and passes them to the event loop as [`UserEvent::Open`].
pub fn listen(root: &Path, proxy: EventLoopProxy<UserEvent>) {
    let name = pipe_name(root);
    std::thread::spawn(move || {
        let pipe = unsafe {
            CreateNamedPipeW(&HSTRING::from(name.as_str()), PIPE_ACCESS_INBOUND, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 0, 1 << 16, 0, None)
        };
        if pipe.is_invalid() {
            crate::log("cannot create the open pipe; a second start will not reach this window");
            return;
        }
        loop {
            unsafe {
                // An error here means the client connected before this call, which is fine.
                let _ = ConnectNamedPipe(pipe, None);
                let line = crate::bench::read_line(pipe);
                let _ = DisconnectNamedPipe(pipe);
                let msg = serde_json::from_str::<serde_json::Value>(&line).unwrap_or_default();
                let urls = msg["urls"].as_array().map(|a| a.iter().filter_map(|u| u.as_str().map(String::from)).collect()).unwrap_or_default();
                let app = msg["app"].as_str().filter(|a| !a.is_empty()).map(String::from);
                if proxy.send_event(UserEvent::Open { urls, app }).is_err() {
                    return;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_ignores_case_and_differs_per_folder() {
        assert_eq!(key(Path::new(r"C:\Apps\Sprig\data")), key(Path::new(r"c:\apps\sprig\DATA")));
        assert_ne!(key(Path::new(r"C:\apps\sprig\data")), key(Path::new(r"C:\apps\sprig\data\profiles\Work")));
    }
}
