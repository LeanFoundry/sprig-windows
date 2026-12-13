//! Command-line flags. Sprig takes Chrome's spellings, so scripts and shortcuts written for
//! Chrome work unchanged.

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Launch {
    /// `--profile-directory=<name>`.
    pub profile: Option<String>,
    /// `--user-data-dir=<folder>`: the data folder, which holds `profiles\`.
    pub user_data_dir: Option<String>,
    /// `--remote-debugging-port=<port>`, served by Sprig itself. 0 picks a free port.
    pub cdp_port: Option<u16>,
    /// Arguments that are not flags: addresses to open in new tabs.
    pub urls: Vec<String>,
    /// `--app-id=<id>`: open the installed web app `id` in its own window (a pinned app button).
    pub app: Option<String>,
    /// `--help`, `-h`, `-?` or `/?`: print [`usage`] instead of starting.
    pub help: bool,
    /// `--version`: print the version instead of starting.
    pub version: bool,
}

/// The text `--help` prints.
pub fn usage() -> String {
    format!(
        "Sprig {version}

Usage: sprig.exe [options] [address ...]

Each address opens in a new tab. It can be a web address, a file path, or words to search for.
If Sprig already runs on the same profile, the addresses open in that window.

Options:
  --user-data-dir=<folder>     Keep all data in <folder> instead of the usual data folder (see
                               below). Profiles are the folders profiles\\<name> inside it.
  --profile-directory=<name>   Use profile <name>. Without it, Sprig uses profile Default.
  --app-id=<id>                Open the installed web app <id> in its own window, as its
                               taskbar or Start menu shortcut does.
  --remote-debugging-port=<n>  Let DevTools Protocol clients (Playwright, Puppeteer) connect on
                               port n. Pages they open are tabs, and the pages of every space
                               are one browser. 0 picks a free port and writes it to
                               DevToolsActivePort in the profile folder.
  --                           Treat everything after it as addresses.
  -h, --help, -?, /?           Show this text.
  --version                    Show the version.

Other flags starting with - are ignored, so shortcuts written for Chrome still work.

The data folder is data\\ next to sprig.exe, or %LOCALAPPDATA%\\Sprig when that folder
cannot be written.
",
        version = env!("CARGO_PKG_VERSION")
    )
}

/// The text `--version` prints.
pub fn version() -> String {
    format!("Sprig {}\n", env!("CARGO_PKG_VERSION"))
}

impl Launch {
    pub fn parse(args: &[String]) -> Launch {
        let mut launch = Launch::default();
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            let (flag, inline) = match arg.split_once('=') {
                Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
                _ => (arg.as_str(), None),
            };
            let mut value = || inline.clone().or_else(|| it.next().cloned());
            match flag {
                "--profile-directory" => launch.profile = value().filter(|v| !v.is_empty()),
                "--user-data-dir" => launch.user_data_dir = value().filter(|v| !v.trim().is_empty()),
                "--remote-debugging-port" => launch.cdp_port = value().and_then(|v| v.parse().ok()),
                "--app-id" => launch.app = value().filter(|v| !v.is_empty()),
                "--help" | "-h" | "-?" | "/?" => launch.help = true,
                "--version" => launch.version = true,
                // Windows passes `--` before a URL when it starts Sprig as the default browser.
                "--" => launch.urls.extend(it.by_ref().cloned()),
                f if f.starts_with('-') => {}
                _ => launch.urls.push(arg.clone()),
            }
        }
        launch
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Launch {
        Launch::parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn chrome_flags_in_both_spellings() {
        let l = parse(&["--profile-directory=Work", "--remote-debugging-port", "9222", "--user-data-dir=D:\\s data"]);
        assert_eq!((l.profile.as_deref(), l.cdp_port, l.user_data_dir.as_deref()), (Some("Work"), Some(9222), Some("D:\\s data")));
        let l = parse(&["--profile-directory", "Home 2", "--remote-debugging-port=0", "--user-data-dir", "rel"]);
        assert_eq!((l.profile.as_deref(), l.cdp_port, l.user_data_dir.as_deref()), (Some("Home 2"), Some(0), Some("rel")));
    }

    #[test]
    fn bad_ports_are_ignored_and_unknown_flags_skipped() {
        let l = parse(&["--remote-debugging-port=99999", "--no-first-run", "https://a.test/"]);
        assert_eq!(l, Launch { urls: vec!["https://a.test/".into()], ..Default::default() });
    }

    #[test]
    fn everything_after_double_dash_is_an_address() {
        let l = parse(&["--", "https://a.test/?x=--profile-directory=Evil", "b.test"]);
        assert_eq!((l.profile, l.urls.len()), (None, 2));
    }

    #[test]
    fn app_id_in_both_spellings() {
        assert_eq!(parse(&["--app-id=whatsapp"]).app.as_deref(), Some("whatsapp"));
        let l = parse(&["--profile-directory=Work", "--app-id", "mail"]);
        assert_eq!((l.profile.as_deref(), l.app.as_deref(), l.urls.len()), (Some("Work"), Some("mail"), 0));
    }

    #[test]
    fn help_and_version_are_flags_not_addresses() {
        for flag in ["--help", "-h", "-?", "/?"] {
            let l = parse(&[flag]);
            assert!(l.help && l.urls.is_empty(), "{flag}");
        }
        assert!(parse(&["--version"]).version);
        // After `--`, they are addresses like any other word.
        let l = parse(&["--", "/?"]);
        assert!(!l.help && l.urls == ["/?"]);
    }
}
