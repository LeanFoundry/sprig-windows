//! The Windows shell side of web apps: their icon files and Start menu shortcuts. A shortcut
//! carries the app window's AppUserModelID, so the window it opens groups with it on the taskbar
//! and pinning either one pins the same app.

use std::path::{Path, PathBuf};
use windows::core::{Interface, HSTRING};
use windows::Win32::Foundation::CO_E_NOTINITIALIZED;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

/// Writes an .ico file whose entries are the given PNG images, each `(size, PNG bytes)`. Windows
/// reads PNG entries since Vista, so the images go in unchanged. Parent folders are created.
pub fn write_ico(path: &Path, pngs: &[(u32, Vec<u8>)]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, ico_bytes(pngs))
}

fn ico_bytes(pngs: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0, 0, 1, 0];
    out.extend_from_slice(&(pngs.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * pngs.len() as u32;
    for (size, png) in pngs {
        // The directory stores sizes in one byte; 0 stands for 256.
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in pngs {
        out.extend_from_slice(png);
    }
    out
}

/// The current user's Start menu programs folder,
/// `%APPDATA%\Microsoft\Windows\Start Menu\Programs`.
pub fn start_menu_dir() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(Path::new(&appdata).join("Microsoft").join("Windows").join("Start Menu").join("Programs"))
}

/// Where the shortcut of an app called `name` goes in folder `dir` (normally
/// [`start_menu_dir`]). Characters Windows forbids in file names become `_`, and trailing dots
/// and spaces go, since Windows drops them silently and the path would then miss the file it
/// wrote.
pub fn shortcut_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{}.lnk", file_name(name)))
}

fn file_name(name: &str) -> String {
    let clean: String =
        name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    if clean.is_empty() { "Web app".to_string() } else { clean.to_string() }
}

/// Creates (or replaces) the shortcut `lnk` that runs `exe` with `args`, shows `icon`, and carries
/// `app_id` as its System.AppUserModel.ID so it groups with the app's window.
///
/// The UI thread already lives in an STA, which WebView2 needs, so COM is normally ready. If it is
/// not, this joins an STA for the call and leaves it again afterwards.
pub fn create_shortcut(lnk: &Path, exe: &Path, args: &str, icon: &Path, app_id: &str, description: &str) -> Result<(), String> {
    let link: IShellLinkW = match unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) } {
        Ok(link) => link,
        Err(e) if e.code() == CO_E_NOTINITIALIZED => {
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().map_err(|e| e.to_string())?;
            let result = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
                .map_err(|e| e.to_string())
                .and_then(|link: IShellLinkW| fill_and_save(&link, lnk, exe, args, icon, app_id, description));
            // The link has been released by now, so the apartment can close.
            unsafe { CoUninitialize() };
            return result;
        }
        Err(e) => return Err(e.to_string()),
    };
    fill_and_save(&link, lnk, exe, args, icon, app_id, description)
}

fn fill_and_save(
    link: &IShellLinkW,
    lnk: &Path,
    exe: &Path,
    args: &str,
    icon: &Path,
    app_id: &str,
    description: &str,
) -> Result<(), String> {
    let err = |e: windows::core::Error| e.to_string();
    unsafe {
        link.SetPath(&HSTRING::from(exe)).map_err(err)?;
        link.SetArguments(&HSTRING::from(args)).map_err(err)?;
        if let Some(dir) = exe.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir)).map_err(err)?;
        }
        link.SetIconLocation(&HSTRING::from(icon), 0).map_err(err)?;
        link.SetDescription(&HSTRING::from(description)).map_err(err)?;

        let store: IPropertyStore = link.cast().map_err(err)?;
        crate::taskbar::set(&store, &PKEY_AppUserModel_ID, Some(app_id))?;
        store.Commit().map_err(err)?;

        if let Some(dir) = lnk.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        let file: IPersistFile = link.cast().map_err(err)?;
        file.Save(&HSTRING::from(lnk), true).map_err(|e| format!("cannot write {}: {e}", lnk.display()))
    }
}

/// Deletes the shortcut `lnk`. A shortcut the user already removed is not an error, and any other
/// failure only leaves a stale Start menu entry, so nothing is reported.
pub fn remove_shortcut(lnk: &Path) {
    let _ = std::fs::remove_file(lnk);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ico_directory_points_at_png_entries() {
        let ico = ico_bytes(&[(32, vec![1; 10]), (256, vec![2; 20])]);
        let u16_at = |o: usize| u16::from_le_bytes(ico[o..o + 2].try_into().unwrap());
        let u32_at = |o: usize| u32::from_le_bytes(ico[o..o + 4].try_into().unwrap());
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 2, 0]);
        // First entry: 32 px, 1 plane, 32 bpp, 10 bytes right after the two directory entries.
        assert_eq!(&ico[6..10], &[32, 32, 0, 0]);
        assert_eq!((u16_at(10), u16_at(12)), (1, 32));
        assert_eq!((u32_at(14), u32_at(18)), (10, 6 + 32));
        // Second entry: width 0 means 256, and it starts right after the first image.
        assert_eq!(&ico[22..26], &[0, 0, 0, 0]);
        assert_eq!((u32_at(30), u32_at(34)), (20, 6 + 32 + 10));
        assert_eq!(ico.len(), 6 + 32 + 10 + 20);
        assert_eq!(&ico[38..48], &[1; 10]);
        assert_eq!(&ico[48..], &[2; 20]);
    }

    #[test]
    fn shortcut_names_drop_forbidden_characters() {
        assert_eq!(file_name("WhatsApp"), "WhatsApp");
        assert_eq!(file_name(r#"a<b>c:d"e/f\g|h?i*j"#), "a_b_c_d_e_f_g_h_i_j");
        assert_eq!(file_name("Mail. "), "Mail");
        assert_eq!(file_name(" ... "), "Web app");
    }
}
