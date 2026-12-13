use std::env;
use std::path::{Path, PathBuf};

const PAYLOAD: [&str; 2] = ["sprig.exe", "WebView2Loader.dll"];

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    check_payload(&manifest_dir);
    compile_resources(&manifest_dir);
}

fn check_payload(manifest_dir: &Path) {
    for name in PAYLOAD {
        let path = manifest_dir.join("payload").join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if len == 0 {
            panic!(
                "installer payload {} is missing or empty. Run scripts/build.ps1 from the \
                 repository root; it builds sprig-app and copies sprig.exe and \
                 WebView2Loader.dll into crates/sprig-installer/payload/ before building \
                 the installer.",
                path.display()
            );
        }
    }
}

fn compile_resources(manifest_dir: &Path) {
    // Share the app icon once sprig-app ships one; until then use the installer's own copy.
    let app_icon = manifest_dir.join("../sprig-app/assets/sprig.ico");
    let own_icon = manifest_dir.join("assets/sprig.ico");
    println!("cargo:rerun-if-changed={}", app_icon.display());
    println!("cargo:rerun-if-changed={}", own_icon.display());
    let icon = if app_icon.is_file() { app_icon } else { own_icon };

    let manifest = manifest_dir.join("sprig-setup.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());

    let windres = find_on_path("windres.exe").unwrap_or_else(|| {
        panic!("windres.exe is not on PATH; add the MinGW bin folder (D:\\App\\winlibs\\mingw64\\bin) to PATH")
    });
    // winres also runs ar; take MinGW's ar from the same folder, since PATH may list another ar
    // (MSYS or BusyBox) first that does not understand `ar rsc`.
    let ar = windres.with_file_name("ar.exe");

    let mut res = winres::WindowsResource::new();
    res.set_windres_path(windres.to_str().expect("windres path is not UTF-8"))
        .set_ar_path(ar.to_str().expect("ar path is not UTF-8"))
        .set_icon(icon.to_str().expect("icon path is not UTF-8"))
        .set_manifest_file(manifest.to_str().expect("manifest path is not UTF-8"))
        .set("ProductName", "Sprig")
        .set("FileDescription", "Sprig Setup")
        .set("CompanyName", "Sprig")
        .set("OriginalFilename", "sprig-setup.exe");
    if let Err(e) = res.compile() {
        panic!("compiling the Windows resource with {} failed: {e}", windres.display());
    }

    // winres links resource.o through a static library, and the linker drops archive members
    // nobody references, which would silently strip the icon and manifest. Link the object
    // directly so the resources always reach the executable.
    let object = PathBuf::from(env::var("OUT_DIR").unwrap()).join("resource.o");
    println!("cargo:rustc-link-arg-bins={}", object.display());
}

fn find_on_path(exe: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .map(|dir| dir.join(exe))
        .find(|path| path.is_file())
}
