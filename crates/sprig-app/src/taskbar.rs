//! Gives every profile its own taskbar button, as Chrome and Brave do. Windows groups windows by
//! AppUserModelID, so each profile window gets its own ID, relaunch details (a pinned button opens
//! that profile again) and the Sprig icon with a badge showing the profile's first letter.
//!
//! Copies of Sprig in different folders keep different data, so each data folder gets its own
//! IDs too. With one shared ID, Windows treats every copy as one app: their windows share a
//! button, and a pinned button starts whichever copy first gave Windows its relaunch command,
//! which then opens that copy's data instead of the pinned copy's.

use sprig_core::paths::{Paths, DEFAULT_PROFILE};
use std::mem::ManuallyDrop;
use std::path::Path;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW, GdiFlush, GetDIBits, SelectObject,
    SetBkMode, SetTextColor, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DIB_RGB_COLORS, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FF_SWISS, FW_SEMIBOLD, OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand, PKEY_AppUserModel_RelaunchDisplayNameResource,
    PKEY_AppUserModel_RelaunchIconResource,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::SHStrDupW;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, GetSystemMetrics, LoadImageW, HICON, ICONINFO, IMAGE_ICON, LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON,
};
use winit::dpi::PhysicalSize;
use winit::platform::windows::IconExtWindows;
use winit::window::Icon;

/// The installer's Start menu shortcut carries this ID, so the installed copy's default profile
/// groups with it.
pub const APP_ID: &str = "Sprig.Browser";

/// The AppUserModelID of `profile` in data folder `base`. The installed copy
/// (`%LOCALAPPDATA%\Programs\Sprig`) has the bare [`APP_ID`]; any other copy adds a hash of its
/// data folder. IDs may not contain spaces, and profile names contain no dots, so a space becomes
/// a dot and two names never share an ID. (IDs ignore case, and so do profile names.)
pub fn app_id(base: &Path, profile: &str) -> String {
    let installed = std::env::var_os("LOCALAPPDATA").map(|l| Path::new(&l).join("Programs").join("Sprig").join("data"));
    app_id_for(base, installed.as_deref(), profile)
}

fn app_id_for(base: &Path, installed: Option<&Path>, profile: &str) -> String {
    let key = |p: &Path| p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    let mut id = APP_ID.to_string();
    if installed.map(key) != Some(key(base)) {
        // FNV-1a: stable across builds, unlike std's hasher.
        let hash = key(base).bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
        id.push_str(&format!(".{:08x}", hash as u32));
    }
    if profile == DEFAULT_PROFILE {
        return id;
    }
    id.push_str(".Profile.");
    for c in profile.chars() {
        match c {
            ' ' => id.push('.'),
            c if c.is_ascii_alphanumeric() || c == '-' || c == '_' => id.push(c),
            c => id.push_str(&format!("x{:X}", c as u32)),
        }
    }
    // Windows allows 128 characters; 40 non-ASCII letters could pass that.
    id.truncate(128);
    id
}

/// Window icons (small, big) for `profile`. `None` keeps the plain Sprig icon.
pub fn window_icons(profile: &str) -> Option<(Icon, Icon)> {
    if profile == DEFAULT_PROFILE {
        return None;
    }
    let icon = |size: i32| {
        let mut px = badged(profile, size)?;
        for p in px.chunks_exact_mut(4) {
            p.swap(0, 2); // BGRA -> RGBA
        }
        Icon::from_rgba(px, size as u32, size as u32).ok()
    };
    let (small, big) = unsafe { (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CXICON)) };
    Some((icon(small)?, icon(big)?))
}

/// Sets the taskbar identity of the profile window `hwnd`. A badged `taskbar.ico` is written to
/// the profile folder for pinned buttons.
pub fn apply(hwnd: HWND, paths: &Paths) -> Result<(), String> {
    let (profile, root) = (paths.profile.as_str(), paths.root.as_path());
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_arg = format!("\"{}\"{}", exe.display(), data_dir_arg(paths.user_data_dir.as_deref()));
    let (command, name, icon) = if profile == DEFAULT_PROFILE {
        (exe_arg, "Sprig".to_string(), format!("{},0", exe.display()))
    } else {
        let ico = root.join("taskbar.ico");
        let images: Vec<(i32, Vec<u8>)> = [16, 24, 32, 48, 256].iter().filter_map(|&s| Some((s, badged(profile, s)?))).collect();
        std::fs::write(&ico, ico_file(&images)).map_err(|e| format!("cannot write {}: {e}", ico.display()))?;
        (
            format!("{exe_arg} --profile-directory=\"{profile}\""),
            format!("Sprig ({profile})"),
            format!("{},0", ico.display()),
        )
    };
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd) }.map_err(|e| e.to_string())?;
    // The relaunch details only count when the ID is set, so the ID goes last.
    set(&store, &PKEY_AppUserModel_RelaunchCommand, Some(&command))?;
    set(&store, &PKEY_AppUserModel_RelaunchDisplayNameResource, Some(&name))?;
    set(&store, &PKEY_AppUserModel_RelaunchIconResource, Some(&icon))?;
    set(&store, &PKEY_AppUserModel_ID, Some(&app_id(&paths.base, profile)))
}

/// The AppUserModelID of web app `app` in `profile`: the profile's ID plus the app, so each app
/// gets its own taskbar button, and copies in different data folders never share one.
pub fn app_window_id(base: &Path, profile: &str, app: &str) -> String {
    let mut id = format!("{}.App.{app}", app_id(base, profile));
    // App ids are ASCII slugs and profile IDs are ASCII, so cutting bytes keeps a valid string.
    id.truncate(128);
    id
}

/// ` --user-data-dir="<folder>"` when the data folder was given that way, else nothing. A
/// backslash before the closing quote would escape it, so trailing backslashes are doubled
/// (`"C:\\"` reads back as `C:\`).
pub fn data_dir_arg(dir: Option<&Path>) -> String {
    let Some(dir) = dir else { return String::new() };
    let text = dir.display().to_string();
    let trailing = text.len() - text.trim_end_matches('\\').len();
    format!(" --user-data-dir=\"{text}{}\"", "\\".repeat(trailing))
}

/// The command a pinned app button or the app's Start menu shortcut runs. It names the data folder
/// and the profile only when they are not the usual ones, as the profile windows' relaunch command does.
pub fn app_command(exe: &Path, data_dir: Option<&Path>, profile: &str, app: &str) -> String {
    let mut command = format!("\"{}\"{}", exe.display(), data_dir_arg(data_dir));
    if profile != DEFAULT_PROFILE {
        command.push_str(&format!(" --profile-directory=\"{profile}\""));
    }
    command.push_str(&format!(" --app-id={app}"));
    command
}

/// Sets the taskbar identity of the web app window `hwnd`, so it gets its own button with the
/// app's name and icon, and pinning that button relaunches the app rather than the browser.
pub fn apply_app(hwnd: HWND, paths: &Paths, app: &str, name: &str, ico: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd) }.map_err(|e| e.to_string())?;
    // The relaunch details only count when the ID is set, so the ID goes last.
    set(&store, &PKEY_AppUserModel_RelaunchCommand, Some(&app_command(&exe, paths.user_data_dir.as_deref(), &paths.profile, app)))?;
    set(&store, &PKEY_AppUserModel_RelaunchDisplayNameResource, Some(name))?;
    set(&store, &PKEY_AppUserModel_RelaunchIconResource, Some(&format!("{},0", ico.display())))?;
    set(&store, &PKEY_AppUserModel_ID, Some(&app_window_id(&paths.base, &paths.profile, app)))
}

/// Window icons (small, big) for a web app, read from its .ico. Windows picks the entry closest
/// to each system size, so the title bar and the taskbar both get a sharp image. `None` when the
/// file is missing or unreadable; the window then keeps the plain Sprig icon.
pub fn app_window_icons(ico: &Path) -> Option<(Icon, Icon)> {
    let (small, big) = unsafe { (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CXICON)) };
    let icon = |size: i32| Icon::from_path(ico, Some(PhysicalSize::new(size as u32, size as u32))).ok();
    Some((icon(small)?, icon(big)?))
}

/// Removes the properties again. Windows asks for this before the window is destroyed.
pub fn clear(hwnd: HWND) {
    let Ok(store) = (unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd) }) else { return };
    for key in [
        &PKEY_AppUserModel_ID,
        &PKEY_AppUserModel_RelaunchCommand,
        &PKEY_AppUserModel_RelaunchDisplayNameResource,
        &PKEY_AppUserModel_RelaunchIconResource,
    ] {
        let _ = set(&store, key, None);
    }
}

/// Writes `key` as a VT_LPWSTR string, the type the shell reads AppUserModel properties as, or
/// removes it when `value` is `None`. Also used for the app shortcuts' property store.
pub(crate) fn set(store: &IPropertyStore, key: &PROPERTYKEY, value: Option<&str>) -> Result<(), String> {
    let mut v = match value {
        None => PROPVARIANT::default(),
        Some(text) => {
            let text = unsafe { SHStrDupW(&HSTRING::from(text)) }.map_err(|e| e.to_string())?;
            PROPVARIANT {
                Anonymous: PROPVARIANT_0 {
                    Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                        vt: VT_LPWSTR,
                        wReserved1: 0,
                        wReserved2: 0,
                        wReserved3: 0,
                        Anonymous: PROPVARIANT_0_0_0 { pwszVal: text },
                    }),
                },
            }
        }
    };
    let result = unsafe { store.SetValue(key, &v) }.map_err(|e| e.to_string());
    let _ = unsafe { PropVariantClear(&mut v) };
    result
}

/// The hue the settings page uses for the profile's letter (`SprigUI.hue`).
fn hue(name: &str) -> f32 {
    (name.encode_utf16().fold(0u32, |n, c| n.wrapping_mul(31).wrapping_add(c as u32)) % 360) as f32
}

/// HSL (degrees, 0..1, 0..1) to RGB bytes.
fn hsl(h: f32, s: f32, l: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [(r + m) * 255.0, (g + m) * 255.0, (b + m) * 255.0]
}

fn header(size: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The app icon (resource 1) at `size` px as straight-alpha BGRA, top-down.
fn app_icon(size: i32) -> Option<Vec<u8>> {
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        let handle = LoadImageW(Some(module.into()), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_DEFAULTCOLOR).ok()?;
        let icon = HICON(handle.0);
        let mut info = ICONINFO::default();
        let got = GetIconInfo(icon, &mut info);
        let _ = DestroyIcon(icon);
        got.ok()?;
        let dc = CreateCompatibleDC(None);
        let mut bmi = header(size);
        let mut px = vec![0u8; (size * size * 4) as usize];
        let lines = GetDIBits(dc, info.hbmColor, 0, size as u32, Some(px.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        if lines != size {
            return None;
        }
        // An icon without an alpha channel is opaque.
        if px.chunks_exact(4).all(|p| p[3] == 0) {
            px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        }
        Some(px)
    }
}

/// How much of each pixel `letter` covers when drawn centred in `rect`, 0..=255, top-down.
fn letter_mask(size: i32, letter: &str, rect: RECT, height: i32) -> Option<Vec<u8>> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(dc), &header(size), DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return None;
        };
        let font = CreateFontW(
            -height,
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            FF_SWISS.0 as u32,
            w!("Segoe UI"),
        );
        let old_bitmap = SelectObject(dc, bitmap.into());
        let old_font = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, windows::Win32::Foundation::COLORREF(0x00FF_FFFF));
        let mut text: Vec<u16> = letter.encode_utf16().collect();
        let mut r = rect;
        DrawTextW(dc, &mut text, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        let _ = GdiFlush();
        let px = std::slice::from_raw_parts(bits as *const u8, (size * size * 4) as usize);
        let mask = px.chunks_exact(4).map(|p| p[0].max(p[1]).max(p[2])).collect();
        SelectObject(dc, old_font);
        SelectObject(dc, old_bitmap);
        let _ = DeleteObject(font.into());
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        Some(mask)
    }
}

/// The Sprig icon at `size` px with a round badge in the bottom-right corner holding the
/// profile's first letter. The badge sits in a transparent ring, so it reads on any taskbar.
/// Straight-alpha BGRA, top-down.
fn badged(profile: &str, size: i32) -> Option<Vec<u8>> {
    let mut px = app_icon(size)?;
    let s = size as f32;
    let d = (s * 0.5).round();
    let radius = d / 2.0;
    let gap = (s / 20.0).max(1.0);
    let (cx, cy) = (s - radius, s - radius);
    let letter = profile.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    // Below 24 px a letter is a smudge; the coloured dot alone tells the profiles apart.
    let mask = if size >= 24 {
        let rect = RECT { left: (s - d) as i32, top: (s - d) as i32, right: size, bottom: size };
        letter_mask(size, &letter, rect, (d * 0.72).round() as i32)
    } else {
        None
    };
    let badge = hsl(hue(profile), 0.40, 0.46);
    for y in 0..size {
        for x in 0..size {
            let dist = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            let cut = (radius + gap - dist + 0.5).clamp(0.0, 1.0);
            if cut == 0.0 {
                continue;
            }
            let i = ((y * size + x) * 4) as usize;
            let cover = (radius - dist + 0.5).clamp(0.0, 1.0);
            let base_a = px[i + 3] as f32 / 255.0 * (1.0 - cut);
            let t = mask.as_ref().map_or(0.0, |m| m[(y * size + x) as usize] as f32 / 255.0);
            let fill = [0, 1, 2].map(|c| badge[c] * (1.0 - t) + 255.0 * t); // RGB
            let out_a = cover + base_a * (1.0 - cover);
            for (c, rgb) in [(0usize, 2usize), (1, 1), (2, 0)] {
                let v = if out_a > 0.0 { (fill[rgb] * cover + px[i + c] as f32 * base_a * (1.0 - cover)) / out_a } else { 0.0 };
                px[i + c] = v.round().clamp(0.0, 255.0) as u8;
            }
            px[i + 3] = (out_a * 255.0).round() as u8;
        }
    }
    Some(px)
}

/// An .ico file holding 32-bit images, each `(size, BGRA top-down)`.
fn ico_file(images: &[(i32, Vec<u8>)]) -> Vec<u8> {
    let mut head = Vec::new();
    let mut body = Vec::new();
    head.extend_from_slice(&[0, 0, 1, 0]);
    head.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, px) in images {
        let n = *size as u32;
        let mask_row = n.div_ceil(32) * 4;
        let bytes = 40 + n * n * 4 + mask_row * n;
        let dim = if n >= 256 { 0 } else { n as u8 };
        head.extend_from_slice(&[dim, dim, 0, 0]);
        head.extend_from_slice(&1u16.to_le_bytes());
        head.extend_from_slice(&32u16.to_le_bytes());
        head.extend_from_slice(&bytes.to_le_bytes());
        head.extend_from_slice(&offset.to_le_bytes());
        offset += bytes;
        // BITMAPINFOHEADER: the height counts the colour rows and the mask rows.
        for v in [40u32, n, n * 2] {
            body.extend_from_slice(&v.to_le_bytes());
        }
        body.extend_from_slice(&1u16.to_le_bytes());
        body.extend_from_slice(&32u16.to_le_bytes());
        body.extend_from_slice(&[0u8; 24]);
        for row in (0..n as usize).rev() {
            body.extend_from_slice(&px[row * n as usize * 4..(row + 1) * n as usize * 4]);
        }
        body.extend(std::iter::repeat_n(0u8, (mask_row * n) as usize));
    }
    head.extend(body);
    head
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_differ_by_profile_and_by_data_folder() {
        let installed = Path::new(r"C:\Users\u\AppData\Local\Programs\Sprig\data");
        let id = |base: &str, p: &str| app_id_for(Path::new(base), Some(installed), p);
        let inst = r"C:\Users\u\AppData\Local\Programs\Sprig\data";
        assert_eq!(id(inst, "Default"), APP_ID, "the installed copy matches its Start menu shortcut");
        assert_eq!(id(&inst.to_uppercase(), "Work Stuff"), "Sprig.Browser.Profile.Work.Stuff");
        let portable = id(r"D:\App\Sprig\data", "Default");
        assert!(portable.starts_with("Sprig.Browser.") && portable != APP_ID);
        assert_ne!(portable, id(r"D:\dev\target\debug\data", "Default"), "two copies never share a button");
        assert_eq!(portable, id(r"d:\app\sprig\data\", "Default"), "case and a trailing slash do not matter");
        assert_eq!(id(r"D:\App\Sprig\data", "Work Stuff"), format!("{portable}.Profile.Work.Stuff"));
        assert_ne!(id(inst, "Work Stuff"), id(inst, "Work_Stuff"));
        assert!(!id(inst, "Kerja Kantor").contains(' '));
        assert!(id(r"D:\App\Sprig\data", &"é".repeat(40)).len() <= 128);
    }

    #[test]
    fn app_window_ids_extend_the_profile_id() {
        let base = Path::new(r"D:\App\Sprig\data");
        let id = app_window_id(base, "Default", "whatsapp");
        assert_eq!(id, format!("{}.App.whatsapp", app_id(base, "Default")));
        assert!(id.starts_with("Sprig.Browser.") && id.len() > "Sprig.Browser..App.whatsapp".len(), "the data-folder hash is kept");
        assert_eq!(app_window_id(base, "Work Stuff", "whatsapp"), format!("{}.App.whatsapp", app_id(base, "Work Stuff")));
        assert!(app_window_id(base, "Work Stuff", "whatsapp").contains(".Profile.Work.Stuff.App.whatsapp"));
        assert!(app_window_id(base, &"é".repeat(40), "whatsapp").len() <= 128);
    }

    #[test]
    fn app_command_quotes_exe_and_profile() {
        let exe = Path::new(r"C:\Program Files\Sprig\sprig.exe");
        assert_eq!(app_command(exe, None, "Default", "whatsapp"), r#""C:\Program Files\Sprig\sprig.exe" --app-id=whatsapp"#);
        assert_eq!(
            app_command(exe, None, "Work Stuff", "whatsapp"),
            r#""C:\Program Files\Sprig\sprig.exe" --profile-directory="Work Stuff" --app-id=whatsapp"#
        );
        assert_eq!(
            app_command(exe, Some(Path::new(r"D:\s data")), "Default", "mail"),
            r#""C:\Program Files\Sprig\sprig.exe" --user-data-dir="D:\s data" --app-id=mail"#
        );
        // A drive root ends in a backslash, which must not escape the closing quote.
        assert_eq!(data_dir_arg(Some(Path::new(r"E:\"))), r#" --user-data-dir="E:\\""#);
    }

    #[test]
    fn ico_entries_point_at_their_images() {
        let ico = ico_file(&[(16, vec![1; 16 * 16 * 4]), (256, vec![2; 256 * 256 * 4])]);
        let u32_at = |o: usize| u32::from_le_bytes(ico[o..o + 4].try_into().unwrap());
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 2, 0]);
        // Second entry: width 0 means 256, and it starts right after the first image.
        assert_eq!(ico[6 + 16], 0);
        assert_eq!(u32_at(6 + 16 + 12) as usize, 6 + 32 + u32_at(6 + 8) as usize);
        assert_eq!(u32_at(6 + 16 + 12) + u32_at(6 + 16 + 8), ico.len() as u32);
    }
}
