//! Thin wrappers over the Win32 calls the installer needs.

use std::ffi::OsString;
use std::io;
use std::mem::ManuallyDrop;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::core::{Interface, GUID, HSTRING, PCWSTR};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegDeleteTreeW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE,
};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    IShellLinkW, SHChangeNotify, SHGetKnownFolderPath, SHStrDupW, ShellLink, FOLDERID_System,
    KF_FLAG_DEFAULT, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDOK, IDRETRY, IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONINFORMATION,
    MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_OKCANCEL, MB_RETRYCANCEL, MB_SETFOREGROUND,
    MB_YESNO, MESSAGEBOX_RESULT, MESSAGEBOX_STYLE,
};

/// Real Windows build number. RtlGetVersion is not subject to the compatibility shims that
/// make GetVersionEx lie to processes without a matching manifest.
pub fn os_build() -> u32 {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    if unsafe { RtlGetVersion(&mut info) }.is_ok() {
        info.dwBuildNumber
    } else {
        0
    }
}

pub fn known_folder(id: &GUID) -> windows::core::Result<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let path = PathBuf::from(OsString::from_wide(raw.as_wide()));
        CoTaskMemFree(Some(raw.0 as _));
        Ok(path)
    }
}

pub struct Dialogs {
    title: HSTRING,
}

impl Dialogs {
    pub fn new(title: &str) -> Self {
        Dialogs { title: HSTRING::from(title) }
    }

    fn show(&self, text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
        unsafe { MessageBoxW(None, &HSTRING::from(text), &self.title, style | MB_SETFOREGROUND) }
    }

    pub fn info(&self, text: &str) {
        self.show(text, MB_OK | MB_ICONINFORMATION);
    }

    pub fn error(&self, text: &str) {
        self.show(text, MB_OK | MB_ICONERROR);
    }

    pub fn confirm(&self, text: &str) -> bool {
        self.show(text, MB_OKCANCEL | MB_ICONQUESTION) == IDOK
    }

    /// Yes/No question whose default button is No.
    pub fn ask_default_no(&self, text: &str) -> bool {
        self.show(text, MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES
    }

    pub fn ask(&self, text: &str) -> bool {
        self.show(text, MB_YESNO | MB_ICONQUESTION) == IDYES
    }

    pub fn retry(&self, text: &str) -> bool {
        self.show(text, MB_RETRYCANCEL | MB_ICONWARNING) == IDRETRY
    }
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn check(code: WIN32_ERROR) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code.0 as i32))
    }
}

fn ignore_missing(code: WIN32_ERROR) -> io::Result<()> {
    if code == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        check(code)
    }
}

fn create_key(path: &str) -> io::Result<Key> {
    let mut key = HKEY::default();
    check(unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &HSTRING::from(path),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
    })?;
    Ok(Key(key))
}

fn set_value(key: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> io::Result<()> {
    let key = create_key(key)?;
    // An empty name addresses the key's default value.
    check(unsafe { RegSetValueExW(key.0, &HSTRING::from(name), None, kind, Some(data)) })
}

pub fn reg_set_string(key: &str, name: &str, value: &str) -> io::Result<()> {
    let data: Vec<u8> = value
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    set_value(key, name, REG_SZ, &data)
}

pub fn reg_set_dword(key: &str, name: &str, value: u32) -> io::Result<()> {
    set_value(key, name, REG_DWORD, &value.to_le_bytes())
}

/// Deletes a key with all its subkeys and values; a missing key is not an error.
pub fn reg_delete_tree(key: &str) -> io::Result<()> {
    ignore_missing(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) })
}

pub fn reg_delete_value(key: &str, name: &str) -> io::Result<()> {
    ignore_missing(unsafe {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name))
    })
}

pub fn notify_assoc_changed() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

struct ComApartment;

impl ComApartment {
    fn enter() -> windows::core::Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
        Ok(ComApartment)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

/// The shell reads System.AppUserModel.ID as VT_LPWSTR; `PROPVARIANT::from(&str)` would
/// produce a VT_BSTR. SHStrDupW allocates with CoTaskMemAlloc, which PropVariantClear frees
/// when the PROPVARIANT drops.
fn lpwstr_variant(value: &str) -> windows::core::Result<PROPVARIANT> {
    let text = unsafe { SHStrDupW(&HSTRING::from(value))? };
    Ok(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_LPWSTR,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 { pwszVal: text },
            }),
        },
    })
}

pub fn create_shortcut(
    link: &Path,
    target: &Path,
    description: &str,
    app_id: &str,
) -> windows::core::Result<()> {
    let _com = ComApartment::enter()?;
    unsafe {
        let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell_link.SetPath(&HSTRING::from(target))?;
        if let Some(dir) = target.parent() {
            shell_link.SetWorkingDirectory(&HSTRING::from(dir))?;
        }
        shell_link.SetIconLocation(&HSTRING::from(target), 0)?;
        shell_link.SetDescription(&HSTRING::from(description))?;

        let store: IPropertyStore = shell_link.cast()?;
        store.SetValue(&PKEY_AppUserModel_ID, &lpwstr_variant(app_id)?)?;
        store.Commit()?;

        let file: IPersistFile = shell_link.cast()?;
        file.Save(&HSTRING::from(link), true)?;
    }
    Ok(())
}

/// The command line `schedule_dir_removal` hands to cmd.exe.
pub fn removal_command(dir: &Path) -> String {
    format!(r#"/c ping -n 2 127.0.0.1 >nul & rmdir /s /q "{}""#, dir.display())
}

/// cmd.exe from System32 by full path, never from a search that includes the install dir.
pub fn cmd_exe() -> io::Result<PathBuf> {
    Ok(known_folder(&FOLDERID_System).map_err(io::Error::other)?.join("cmd.exe"))
}

/// Removes `dir` about a second after this process exits, so the running uninstall.exe can go
/// too. cmd runs with its working directory outside `dir`, which it would otherwise lock.
pub fn schedule_dir_removal(dir: &Path) -> io::Result<()> {
    Command::new(cmd_exe()?)
        .raw_arg(removal_command(dir))
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::STGM_READ;
    use windows::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};

    #[test]
    fn shortcut_carries_working_dir_and_app_id() {
        let dir = std::env::temp_dir().join(format!("sprig-setup-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let link = dir.join("Test.lnk");
        let target = cmd_exe().unwrap();
        create_shortcut(&link, &target, "test", "Sprig.Test").unwrap();

        let _com = ComApartment::enter().unwrap();
        unsafe {
            let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            shell_link.cast::<IPersistFile>().unwrap().Load(&HSTRING::from(&*link), STGM_READ).unwrap();
            let mut dir_buf = [0u16; 260];
            shell_link.GetWorkingDirectory(&mut dir_buf).unwrap();
            let len = dir_buf.iter().position(|&c| c == 0).unwrap();
            let working_dir = String::from_utf16_lossy(&dir_buf[..len]);
            assert!(working_dir.eq_ignore_ascii_case(target.parent().unwrap().to_str().unwrap()));

            let value = shell_link.cast::<IPropertyStore>().unwrap().GetValue(&PKEY_AppUserModel_ID).unwrap();
            assert_eq!(value.vt(), VT_LPWSTR);
            assert_eq!(value.Anonymous.Anonymous.Anonymous.pwszVal.to_string().unwrap(), "Sprig.Test");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn registry_values_round_trip_and_tree_deletes() {
        let key = format!(r"Software\SprigSetupTest-{}", std::process::id());
        let sub = format!(r"{key}\shell\open\command");
        reg_set_string(&sub, "", "\"C:\\x.exe\" \"%1\"").unwrap();
        reg_set_dword(&key, "NoModify", 1).unwrap();

        unsafe {
            let mut text = [0u16; 64];
            let mut size = (text.len() * 2) as u32;
            check(RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(&sub), PCWSTR::null(), RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut size))).unwrap();
            let len = size as usize / 2 - 1;
            assert_eq!(String::from_utf16_lossy(&text[..len]), "\"C:\\x.exe\" \"%1\"");

            let mut number = 0u32;
            let mut size = 4u32;
            check(RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(&key), &HSTRING::from("NoModify"), RRF_RT_REG_DWORD, None, Some((&mut number as *mut u32).cast()), Some(&mut size))).unwrap();
            assert_eq!(number, 1);
        }

        reg_delete_value(&key, "NoModify").unwrap();
        reg_delete_value(&key, "NoModify").unwrap();
        reg_delete_tree(&key).unwrap();
        reg_delete_tree(&key).unwrap();
        let gone = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(&sub), PCWSTR::null(), RRF_RT_REG_SZ, None, None, None) };
        assert_eq!(gone, ERROR_FILE_NOT_FOUND);
    }
}
