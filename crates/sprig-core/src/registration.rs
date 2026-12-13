//! The per-user registry entries that make Windows list Sprig as a browser, so it can be picked
//! as the default in Settings > Apps > Default apps. The installer writes them for the installed
//! copy; a portable copy writes them for itself from the settings page. All keys are under HKCU.

pub const CLIENT_KEY: &str = r"Software\Clients\StartMenuInternet\Sprig";
pub const REGISTERED_APPS_KEY: &str = r"Software\RegisteredApplications";
/// The value name under `REGISTERED_APPS_KEY`; Settings finds Sprig's page by it.
pub const APP_NAME: &str = "Sprig";
pub const URL_PROGID: &str = "SprigURL";
pub const HTML_PROGID: &str = "SprigHTML";
pub const DESCRIPTION: &str = "Sprig web browser";

/// One string value: key under HKCU, value name ("" for the default value), data.
#[derive(Debug, PartialEq)]
pub struct Value {
    pub key: String,
    pub name: &'static str,
    pub data: String,
}

/// Command line Windows runs to open a link or file in the Sprig at `exe`.
pub fn open_command(exe: &str) -> String {
    format!("\"{exe}\" \"%1\"")
}

/// Every value that registers the Sprig at `exe` as a browser.
pub fn values(exe: &str) -> Vec<Value> {
    let icon = format!("{exe},0");
    let capabilities = format!(r"{CLIENT_KEY}\Capabilities");
    let v = |key: &str, name: &'static str, data: &str| Value { key: key.to_string(), name, data: data.to_string() };
    let mut out = vec![
        v(CLIENT_KEY, "", APP_NAME),
        v(&format!(r"{CLIENT_KEY}\DefaultIcon"), "", &icon),
        v(&format!(r"{CLIENT_KEY}\shell\open\command"), "", &format!("\"{exe}\"")),
        v(&capabilities, "ApplicationName", APP_NAME),
        v(&capabilities, "ApplicationDescription", DESCRIPTION),
        v(&capabilities, "ApplicationIcon", &icon),
    ];
    for scheme in ["http", "https"] {
        out.push(v(&format!(r"{capabilities}\URLAssociations"), scheme, URL_PROGID));
    }
    for extension in [".htm", ".html", ".pdf"] {
        out.push(v(&format!(r"{capabilities}\FileAssociations"), extension, HTML_PROGID));
    }
    out.push(v(REGISTERED_APPS_KEY, APP_NAME, &capabilities));
    for (progid, name) in [(URL_PROGID, "Sprig URL"), (HTML_PROGID, "Sprig Document")] {
        let key = format!(r"Software\Classes\{progid}");
        out.push(v(&key, "", name));
        out.push(v(&format!(r"{key}\DefaultIcon"), "", &icon));
        out.push(v(&format!(r"{key}\shell\open\command"), "", &open_command(exe)));
    }
    out
}

/// Keys whose `ProgId` value names the program Windows uses for `scheme` links, as the user chose
/// it in Settings, newest layout first. Current Windows 11 builds keep the choice in
/// `UserChoiceLatest\ProgId`; older ones only in `UserChoice`.
pub fn user_choice_keys(scheme: &str) -> [String; 2] {
    let base = format!(r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\{scheme}");
    [format!(r"{base}\UserChoiceLatest\ProgId"), format!(r"{base}\UserChoice")]
}
