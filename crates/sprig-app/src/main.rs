#![cfg_attr(not(test), windows_subsystem = "windows")]

mod app;
mod appshell;
mod assets;
mod bench;
mod bookmarks;
mod cdp;
mod chrome;
mod clear;
mod commands;
mod default_browser;
mod ext;
mod import;
mod instance;
mod internal;
mod page;
mod pagetools;
mod placement;
mod profiles;
mod sites;
mod split;
mod tabs;
mod taskbar;
mod toast;
mod webapps;
mod win;
mod wins;

use app::{App, UserEvent};
use sprig_core::paths::Paths;
use std::io::Write;
use std::sync::OnceLock;
use winit::event_loop::EventLoop;

static LOG: OnceLock<std::path::PathBuf> = OnceLock::new();

/// Appends a line to `sprig.log` in the data folder. The release build has no console.
pub fn log(message: &str) {
    if let Some(path) = LOG.get() {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{} {message}", sprig_core::now_secs());
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let launch = sprig_core::args::Launch::parse(&args);
    if launch.help || launch.version {
        say(&if launch.help { sprig_core::args::usage() } else { sprig_core::args::version() });
        return;
    }
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_default();
    let paths = Paths::resolve(&exe_dir, launch.user_data_dir.as_deref().map(std::path::Path::new), launch.profile.as_deref());
    let _ = std::fs::create_dir_all(&paths.root);
    if !instance::claim(&paths.root) {
        // Another process already runs this profile: hand it the addresses and stop.
        let sent = instance::forward(&paths.root, &launch.urls, launch.app.as_deref());
        if !sent {
            // Logged into the running process's file; it is the only log for this folder.
            let _ = LOG.set(paths.root.join("sprig.log"));
            log("a second start could not reach the running window");
        }
        return;
    }
    let _ = LOG.set(paths.root.join("sprig.log"));
    std::panic::set_hook(Box::new(|info| log(&format!("panic: {info}"))));
    // Every window of this process (popups, dialogs) groups with this profile's taskbar button.
    // The main window also carries the ID itself, with relaunch details (taskbar.rs).
    let app_id = taskbar::app_id(&paths.base, &paths.profile);
    let _ = unsafe { windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(&windows::core::HSTRING::from(app_id.as_str())) };
    // Site notifications are shown under the same ID, so they are listed as Sprig's.
    let toast_name = if paths.profile == sprig_core::paths::DEFAULT_PROFILE { "Sprig".to_string() } else { format!("Sprig ({})", paths.profile) };
    toast::init(&app_id, &toast_name);

    let event_loop = EventLoop::<UserEvent>::with_user_event().build().expect("cannot start the event loop");
    let proxy = event_loop.create_proxy();
    if let Some(world) = paths.world.clone() {
        bench::start(&world, proxy.clone());
    }
    instance::listen(&paths.root, proxy.clone());
    let mut app = App::new(paths, launch, proxy);
    if let Err(e) = event_loop.run_app(&mut app) {
        log(&format!("event loop ended with an error: {e}"));
    }
}

/// Shows `text` for `--help` and `--version`. Sprig is a GUI program and has no console of its own:
/// the text goes to stdout when it is redirected (`sprig --help > help.txt`, a pipe, PowerShell's
/// `| Out-String`), else to the console of the shell that started Sprig, else to a message box.
fn say(text: &str) {
    use windows::Win32::System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE};
    let redirected = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }.is_ok_and(|h| !h.is_invalid() && !h.0.is_null());
    if redirected && std::io::stdout().write_all(text.as_bytes()).is_ok() {
        return;
    }
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok() {
        // cmd.exe does not wait for a GUI program, so its prompt is already printed: start on a new line.
        if let Ok(mut con) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
            if con.write_all(format!("\n{}", text.replace('\n', "\r\n")).as_bytes()).is_ok() {
                return;
            }
        }
    }
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};
    use windows::core::HSTRING;
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from("Sprig"), MB_OK | MB_ICONINFORMATION) };
}
