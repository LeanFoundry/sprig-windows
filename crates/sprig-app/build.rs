use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    embed_ui(&dir);
    compile_resources(&dir);
    copy_loader();
}

/// The GNU build links WebView2Loader.dll dynamically, and Windows looks for it next to the
/// exe. webview2-com-sys builds it into its own output folder; copy the newest x64 one.
fn copy_loader() {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    // OUT_DIR is <profile>/build/sprig-app-<hash>/out, or <profile>/build/sprig-app/<hash>/out
    // with the build-dir layout of Cargo 1.100 and later.
    let Some(build_dir) = out.ancestors().find(|p| p.file_name().is_some_and(|n| n == "build")) else { return };
    let Some(profile_dir) = build_dir.parent() else { return };
    let dirs = |dir: &Path| fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect::<Vec<_>>();
    let newest = dirs(build_dir)
        .into_iter()
        .filter(|d| d.file_name().is_some_and(|n| n.to_string_lossy().starts_with("webview2-com-sys")))
        .flat_map(|d| {
            let mut outs = dirs(&d);
            outs.push(d);
            outs
        })
        .map(|d| d.join("out").join("x64").join("WebView2Loader.dll"))
        .filter_map(|p| Some((fs::metadata(&p).ok()?.modified().ok()?, p)))
        .max();
    match newest {
        Some((_, dll)) => {
            fs::copy(&dll, profile_dir.join("WebView2Loader.dll")).expect("cannot copy WebView2Loader.dll next to the exe");
        }
        None => println!("cargo:warning=WebView2Loader.dll was not found in the webview2-com-sys build output"),
    }
}

/// Lists every file under `ui/` (except `ui/dev`, the mock harness) as `(url path, bytes)`
/// so the custom protocol can serve them from the executable.
fn embed_ui(dir: &Path) {
    let ui = dir.join("ui");
    println!("cargo:rerun-if-changed={}", ui.display());
    let mut files = Vec::new();
    collect(&ui, &ui, &mut files);
    files.sort();
    let mut out = String::from("pub static ASSETS: &[(&str, &[u8])] = &[\n");
    for rel in &files {
        let abs = ui.join(rel);
        println!("cargo:rerun-if-changed={}", abs.display());
        let _ = writeln!(out, "    ({rel:?}, include_bytes!({:?})),", abs.to_string_lossy());
    }
    out.push_str("];\n");
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("ui_assets.rs"), out).unwrap();
}

fn collect(root: &Path, dir: &Path, files: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path == root.join("dev") {
                continue;
            }
            collect(root, &path, files);
        } else if let Ok(rel) = path.strip_prefix(root) {
            files.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn compile_resources(dir: &Path) {
    let icon = dir.join("assets/sprig.ico");
    let manifest = dir.join("sprig.manifest");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed={}", manifest.display());

    let windres = env::var_os("PATH")
        .and_then(|p| env::split_paths(&p).map(|d| d.join("windres.exe")).find(|p| p.is_file()))
        .unwrap_or_else(|| panic!("windres.exe is not on PATH; add the MinGW bin folder to PATH"));
    // PATH may list a BusyBox or MSYS `ar` first; winres needs the MinGW one next to windres.
    let ar = windres.with_file_name("ar.exe");

    let mut res = winres::WindowsResource::new();
    res.set_windres_path(windres.to_str().expect("windres path is not UTF-8"))
        .set_ar_path(ar.to_str().expect("ar path is not UTF-8"))
        .set_icon(icon.to_str().expect("icon path is not UTF-8"))
        .set_manifest_file(manifest.to_str().expect("manifest path is not UTF-8"))
        .set("ProductName", "Sprig")
        .set("FileDescription", "Sprig")
        .set("CompanyName", "Sprig")
        .set("OriginalFilename", "sprig.exe");
    if let Err(e) = res.compile() {
        panic!("compiling the Windows resource with {} failed: {e}", windres.display());
    }
    // winres links resource.o through an archive whose member nothing references, so the
    // linker would drop it and strip the icon. Link the object directly.
    let object = PathBuf::from(env::var("OUT_DIR").unwrap()).join("resource.o");
    println!("cargo:rustc-link-arg-bins={}", object.display());
}
