//! Per-user installer and uninstaller for Sprig.
//!
//! `sprig-setup.exe` installs into `%LOCALAPPDATA%\Programs\Sprig` and copies itself there as
//! `uninstall.exe`; run with `--uninstall` (or under that name) it removes Sprig again.
//! `--dry-run` writes the planned changes to `%TEMP%\sprig-setup-dry-run.txt` and touches nothing.

#![windows_subsystem = "windows"]

mod ops;
mod sys;

use std::io::Write as _;
use std::path::PathBuf;
use std::process::Command;

use ops::{Failure, Op};
use sys::Dialogs;
use windows::Win32::UI::Shell::FOLDERID_Programs;
use sprig_core::registration::{self as reg, CLIENT_KEY, DESCRIPTION, HTML_PROGID, REGISTERED_APPS_KEY, URL_PROGID};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Windows 11 starts at build 22000.
const MIN_BUILD: u32 = 22000;
const APP_ID: &str = "Sprig.Browser";
/// ERROR_INSTALL_USEREXIT, the exit code installers use when the user cancels.
const EXIT_CANCELLED: i32 = 1602;

const SPRIG_EXE: &[u8] = include_bytes!("../payload/sprig.exe");
const WEBVIEW2_LOADER: &[u8] = include_bytes!("../payload/WebView2Loader.dll");

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Sprig";

struct Layout {
    dir: PathBuf,
    app: PathBuf,
    loader: PathBuf,
    uninstaller: PathBuf,
    shortcut: PathBuf,
    user_data: PathBuf,
}

impl Layout {
    fn detect() -> Result<Layout, String> {
        // The app keeps its data next to its exe (sprig_core::paths), so uninstall removes that folder.
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .ok_or("The LOCALAPPDATA environment variable is not set.")?;
        let programs = sys::known_folder(&FOLDERID_Programs)
            .map_err(|e| format!("Cannot find the Start Menu folder: {e}"))?;
        let dir = local.join("Programs").join("Sprig");
        Ok(Layout {
            app: dir.join("sprig.exe"),
            loader: dir.join("WebView2Loader.dll"),
            uninstaller: dir.join("uninstall.exe"),
            shortcut: programs.join("Sprig.lnk"),
            user_data: sprig_core::paths::data_dir(&dir),
            dir,
        })
    }
}

fn install_ops(l: &Layout, setup_size: u64) -> Vec<Op> {
    let exe = l.app.display().to_string();
    let icon = format!("{exe},0");
    let size_kb = (SPRIG_EXE.len() as u64 + WEBVIEW2_LOADER.len() as u64 + setup_size).div_ceil(1024);

    let string = |key: &str, name: &'static str, value: &str| Op::SetString {
        key: key.to_string(),
        name,
        value: value.to_string(),
    };
    let dword = |name: &'static str, value: u32| Op::SetDword { key: UNINSTALL_KEY.to_string(), name, value };

    let mut ops = vec![
        Op::CreateDir(l.dir.clone()),
        Op::WriteFile { path: l.app.clone(), data: SPRIG_EXE },
        Op::WriteFile { path: l.loader.clone(), data: WEBVIEW2_LOADER },
        Op::CopySelf(l.uninstaller.clone()),
        Op::Shortcut {
            link: l.shortcut.clone(),
            target: l.app.clone(),
            description: DESCRIPTION,
            app_id: APP_ID,
        },
        string(UNINSTALL_KEY, "DisplayName", "Sprig"),
        string(UNINSTALL_KEY, "DisplayVersion", VERSION),
        string(UNINSTALL_KEY, "Publisher", "Sprig"),
        string(UNINSTALL_KEY, "DisplayIcon", &icon),
        string(UNINSTALL_KEY, "UninstallString", &format!("\"{}\" --uninstall", l.uninstaller.display())),
        string(UNINSTALL_KEY, "InstallLocation", &l.dir.display().to_string()),
        dword("NoModify", 1),
        dword("NoRepair", 1),
        dword("EstimatedSize", u32::try_from(size_kb).unwrap_or(u32::MAX)),
    ];
    ops.extend(reg::values(&exe).into_iter().map(|v| Op::SetString { key: v.key, name: v.name, value: v.data }));
    ops.push(Op::NotifyAssocChanged);
    ops
}

fn uninstall_ops(l: &Layout, remove_user_data: bool) -> Vec<Op> {
    // The binaries go first: if Sprig is still running and the user gives up, nothing else
    // has been removed yet.
    let mut ops = vec![
        Op::DeleteFile(l.app.clone()),
        Op::DeleteFile(l.loader.clone()),
        Op::DeleteFile(l.shortcut.clone()),
        Op::DeleteKey(UNINSTALL_KEY.to_string()),
        Op::DeleteKey(CLIENT_KEY.to_string()),
        Op::DeleteValue { key: REGISTERED_APPS_KEY.to_string(), name: reg::APP_NAME },
        Op::DeleteKey(format!(r"Software\Classes\{URL_PROGID}")),
        Op::DeleteKey(format!(r"Software\Classes\{HTML_PROGID}")),
        Op::NotifyAssocChanged,
    ];
    if remove_user_data {
        ops.push(Op::DeleteDir(l.user_data.clone()));
    }
    ops
}

/// Applies `ops` in order. A file held by a running Sprig gets a Retry/Cancel prompt; any other
/// failure stops with an error. Every op is idempotent, so retrying resumes where it stopped.
fn apply(ops: &[Op], ui: &Dialogs) -> bool {
    for op in ops {
        loop {
            match op.apply() {
                Ok(()) => break,
                Err(Failure::InUse(path)) => {
                    let text = format!(
                        "Sprig is running and is using\n{}\n\nClose Sprig, then click Retry.",
                        path.display()
                    );
                    if !ui.retry(&text) {
                        return false;
                    }
                }
                Err(Failure::Other(message)) => {
                    ui.error(&format!("Setup could not finish.\n\n{message}"));
                    return false;
                }
            }
        }
    }
    true
}

fn install(l: &Layout, ui: &Dialogs) -> i32 {
    let question = format!(
        "Install Sprig {VERSION} for your user account?\n\nIt will be installed to\n{}",
        l.dir.display()
    );
    if !ui.confirm(&question) {
        return EXIT_CANCELLED;
    }
    if !apply(&install_ops(l, setup_size()), ui) {
        return 1;
    }
    if ui.ask("Sprig is installed.\n\nStart Sprig now?") {
        if let Err(e) = Command::new(&l.app).current_dir(&l.dir).spawn() {
            ui.error(&format!("Sprig is installed but could not be started: {e}"));
        }
    }
    0
}

fn uninstall(l: &Layout, ui: &Dialogs) -> i32 {
    if !ui.confirm("Remove Sprig from this PC?") {
        return EXIT_CANCELLED;
    }
    let question = format!(
        "Also delete your Sprig data (bookmarks, history, settings, extensions and site data)?\n\n{}\n\nChoose No to keep it for a later reinstall.",
        l.user_data.display()
    );
    let remove_user_data = ui.ask_default_no(&question);
    if !apply(&uninstall_ops(l, remove_user_data), ui) {
        return 1;
    }
    // Shown before the cleanup starts: cmd waits about a second for this process to exit
    // before it removes the folder that still holds uninstall.exe.
    ui.info("Sprig has been removed.");
    if l.dir.exists() {
        if let Err(e) = sys::schedule_dir_removal(&l.dir) {
            ui.error(&format!("Could not remove {}: {e}", l.dir.display()));
            return 1;
        }
    }
    0
}

fn setup_size() -> u64 {
    std::env::current_exe()
        .and_then(std::fs::metadata)
        .map(|m| m.len())
        .unwrap_or(0)
}

fn launched_as_uninstaller() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.eq_ignore_ascii_case("uninstall")))
        .unwrap_or(false)
}

fn dry_run(uninstalling: bool, build: u32, layout: &Result<Layout, String>) -> (String, i32) {
    let mode = if uninstalling { "uninstall" } else { "install" };
    let mut report = format!("Sprig Setup {VERSION} dry run ({mode}). Nothing was changed.\n\n");
    if build < MIN_BUILD {
        report += &format!(
            "Windows build {build}: below {MIN_BUILD}. A real run shows \"Sprig needs Windows 11\" and exits with code 1.\n"
        );
        return (report, 1);
    }
    report += &format!("Windows build {build}: supported (>= {MIN_BUILD}).\n");
    let l = match layout {
        Ok(l) => l,
        Err(e) => {
            report += &format!("Cannot resolve install paths: {e}\n");
            return (report, 1);
        }
    };
    report += &format!("Install directory: {}\n\n", l.dir.display());

    let ops = if uninstalling { uninstall_ops(l, false) } else { install_ops(l, setup_size()) };
    for op in &ops {
        report += &format!("  {op}\n");
    }
    if uninstalling {
        let cmd = sys::cmd_exe().map(|p| p.display().to_string()).unwrap_or_else(|e| format!("cmd.exe ({e})"));
        report += &format!(
            "  {}   (only if the user chooses to delete their data)\n\nAfter exit: {cmd} {}\n",
            Op::DeleteDir(l.user_data.clone()),
            sys::removal_command(&l.dir)
        );
    } else {
        report += &format!("\nThen: offer to start {}\n", l.app.display());
    }
    (report, 0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let uninstalling = args.iter().any(|a| a == "--uninstall") || launched_as_uninstaller();
    let build = sys::os_build();

    if args.iter().any(|a| a == "--dry-run") {
        let (report, code) = dry_run(uninstalling, build, &Layout::detect());
        let log = std::env::temp_dir().join("sprig-setup-dry-run.txt");
        let written = std::fs::write(&log, &report);
        // Without a console this goes nowhere, but a parent shell that redirected stdout sees it.
        let _ = std::io::stdout().write_all(report.as_bytes());
        std::process::exit(if written.is_ok() { code } else { 1 });
    }

    let ui = Dialogs::new(if uninstalling { "Uninstall Sprig" } else { "Sprig Setup" });
    if build < MIN_BUILD {
        ui.error(&format!(
            "Sprig needs Windows 11.\n\nThis PC runs Windows build {build}; Sprig requires build {MIN_BUILD} or later."
        ));
        std::process::exit(1);
    }
    let layout = match Layout::detect() {
        Ok(layout) => layout,
        Err(e) => {
            ui.error(&e);
            std::process::exit(1);
        }
    };
    let code = if uninstalling { uninstall(&layout, &ui) } else { install(&layout, &ui) };
    std::process::exit(code);
}
