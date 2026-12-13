use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use base64::Engine;
use rsa::pkcs8::EncodePublicKey;
use rsa::{Pkcs1v15Sign, RsaPrivateKey};
use sha2::{Digest, Sha256};
use sprig_ext::*;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("sprig-ext-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        w.start_file(*name, SimpleFileOptions::default()).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

const MV3: &[u8] = br#"{"manifest_version": 3, "name": "Test", "version": "1.2.3"}"#;

fn fake_crx(zip: Vec<u8>) -> Crx {
    Crx { id: "a".repeat(32), public_key: vec![1, 2, 3, 4], zip }
}

// --- ids -------------------------------------------------------------------

const UBOL: &str = "ddkjiahejlhfcafbddmgiahcphecmpfh";

#[test]
fn parse_id_accepts_ids_and_store_urls() {
    assert_eq!(parse_id(UBOL).as_deref(), Some(UBOL));
    assert_eq!(parse_id("  DDKJIAHEJLHFCAFBDDMGIAHCPHECMPFH ").as_deref(), Some(UBOL));
    for url in [
        "https://chromewebstore.google.com/detail/ublock-origin-lite/ddkjiahejlhfcafbddmgiahcphecmpfh",
        "https://chromewebstore.google.com/detail/ublock-origin-lite/ddkjiahejlhfcafbddmgiahcphecmpfh?hl=en&pli=1",
        "https://chromewebstore.google.com/detail/ddkjiahejlhfcafbddmgiahcphecmpfh",
        "https://chromewebstore.google.com/detail/ddkjiahejlhfcafbddmgiahcphecmpfh#reviews",
        "https://chrome.google.com/webstore/detail/ublock-origin-lite/ddkjiahejlhfcafbddmgiahcphecmpfh",
        "https://chrome.google.com/webstore/detail/ublock-origin-lite/DDKJIAHEJLHFCAFBDDMGIAHCPHECMPFH?utm=x",
    ] {
        assert_eq!(parse_id(url).as_deref(), Some(UBOL), "{url}");
    }
}

#[test]
fn parse_id_rejects_bad_input() {
    for bad in [
        "",
        "ddkjiahejlhfcafbddmgiahcphecmpf",   // 31 chars
        "ddkjiahejlhfcafbddmgiahcphecmpfhh", // 33 chars
        "ddkjiahejlhfcafbddmgiahcphecmpfz",  // z outside a..p
        "https://example.com/detail/x/ddkjiahejlhfcafbddmgiahcphecmpfh",
        "https://chromewebstore.google.com/category/ddkjiahejlhfcafbddmgiahcphecmpfh",
        "https://chromewebstore.google.com/detail/ublock-origin-lite",
        "ftp://chromewebstore.google.com/detail/ddkjiahejlhfcafbddmgiahcphecmpfh",
    ] {
        assert_eq!(parse_id(bad), None, "{bad}");
    }
}

#[test]
fn crx_download_url_format() {
    assert_eq!(
        crx_download_url(UBOL, "140.0.0.0"),
        "https://clients2.google.com/service/update2/crx?response=redirect&prodversion=140.0.0.0&acceptformat=crx2,crx3&x=id%3Dddkjiahejlhfcafbddmgiahcphecmpfh%26uc"
    );
}

/// uBlock Origin Lite's Web Store public key, as extracted from its signed CRX3.
const UBOL_KEY_B64: &str = "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAqJE6DLdtfHXfeaGDSKdUuCvvb3pYEpH7jsuYMdExgIqmKRux2dknlJAnYkamBMcirGBfwCFjqE++TAkCs8AcrYLOGRRMt8oa7DXuFWzgtQpkwigI1+dnIuYLzERLQx/O02/p//fHdDQfxWKvySnN+VHdINOHsUD6OcoC5I7CXIBSrateRpRGpFxxR6F4nWvK3aq2j3L6A/qRg+pr0QVqL8p1TOJG+vSh234YHnsO9Dsys+VNbT0k0n8enCm/VsOCMjihgHpmftd1bSfSr8s1IwBuFdaLVQKghyDn1PvhFNBkuAXu+J/z0/o5Nio+/bIz406ECI9Qtkr9kqVboFDtzwIDAQAB";

#[test]
fn id_from_known_public_key() {
    let der = base64::engine::general_purpose::STANDARD.decode(UBOL_KEY_B64).unwrap();
    assert_eq!(id_from_public_key(&der), UBOL);
}

// --- CRX -------------------------------------------------------------------

fn varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn bytes_field(field: u64, data: &[u8], out: &mut Vec<u8>) {
    varint(field << 3 | 2, out);
    varint(data.len() as u64, out);
    out.extend_from_slice(data);
}

/// Builds a CRX3 signed by `key`, with an extra unknown field to exercise skipping.
fn build_crx(key: &RsaPrivateKey, zip: &[u8]) -> (Vec<u8>, String) {
    let der = key.to_public_key().to_public_key_der().unwrap().as_bytes().to_vec();
    let crx_id = &Sha256::digest(&der)[..16];
    let mut signed = Vec::new();
    bytes_field(1, crx_id, &mut signed);

    let mut h = Sha256::new();
    h.update(b"CRX3 SignedData\x00");
    h.update((signed.len() as u32).to_le_bytes());
    h.update(&signed);
    h.update(zip);
    let sig = key.sign(Pkcs1v15Sign::new::<Sha256>(), &h.finalize()).unwrap();

    let mut proof = Vec::new();
    bytes_field(1, &der, &mut proof);
    bytes_field(2, &sig, &mut proof);
    let mut header = Vec::new();
    varint(7 << 3, &mut header); // unknown varint field
    varint(300, &mut header);
    bytes_field(2, &proof, &mut header);
    bytes_field(10000, &signed, &mut header);

    let mut crx = b"Cr24".to_vec();
    crx.extend(3u32.to_le_bytes());
    crx.extend((header.len() as u32).to_le_bytes());
    crx.extend(&header);
    crx.extend(zip);
    (crx, id_from_public_key(&der))
}

#[test]
fn crx3_roundtrip_verification_and_tamper() {
    let key = RsaPrivateKey::new(&mut rand::thread_rng(), 1024).unwrap();
    let zip = make_zip(&[("manifest.json", MV3)]);
    let (crx, id) = build_crx(&key, &zip);

    let parsed = parse_crx(&crx, Some(&id)).unwrap();
    assert_eq!(parsed.id, id);
    assert_eq!(parsed.zip, zip);
    assert_eq!(id_from_public_key(&parsed.public_key), id);

    assert!(matches!(
        parse_crx(&crx, Some(UBOL)),
        Err(Error::IdMismatch { .. })
    ));

    let mut tampered = crx.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 1;
    assert!(matches!(parse_crx(&tampered, None), Err(Error::Crx(_))));

    let mut crx2 = crx.clone();
    crx2[4] = 2;
    assert!(matches!(parse_crx(&crx2, None), Err(Error::Unsupported(_))));
    assert!(parse_crx(b"PK\x03\x04 not a crx", None).is_err());
    assert!(parse_crx(&crx[..crx.len().min(40)], None).is_err());

    // install_from_file derives the id from the verified key.
    let root = TempDir::new("file");
    let path = root.0.join("t.crx");
    std::fs::write(&path, &crx).unwrap();
    let (m, dir, got_id) = install_from_file(&path, &root.0.join("ext")).unwrap();
    assert_eq!(got_id, id);
    assert_eq!(m.version, "1.2.3");
    assert_eq!(dir, root.0.join("ext").join(&id).join("1.2.3"));
    // A second install of the same version returns the existing folder.
    let (_, dir2, _) = install_from_file(&path, &root.0.join("ext")).unwrap();
    assert_eq!(dir, dir2);
}

// --- unpack ----------------------------------------------------------------

fn unpack_err(files: &[(&str, &[u8])]) -> Error {
    let t = TempDir::new("bad");
    let dest = t.0.join("out");
    let err = unpack(&fake_crx(make_zip(files)), &dest).unwrap_err();
    assert!(!dest.exists(), "nothing may be left at the destination");
    let leftovers: Vec<_> = std::fs::read_dir(&t.0).unwrap().collect();
    assert!(leftovers.is_empty(), "temp dir must be cleaned up");
    err
}

#[test]
fn unpack_rejects_unsafe_entries() {
    for name in [
        "../evil",
        "a/../../evil",
        "CON.txt",
        "js/con",
        "LPT1.js",
        "nul .txt",
        "/abs.txt",
        "C:/x.txt",
        "file.txt:stream",
        "a\\..\\evil",
        "trailing.",
        "trailing ",
        "a//b",
    ] {
        let err = unpack_err(&[("manifest.json", MV3), (name, b"x")]);
        assert!(matches!(err, Error::UnsafePath(_)), "{name}: {err}");
    }
}

#[test]
fn unpack_rejects_symlinks() {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    w.start_file("manifest.json", SimpleFileOptions::default()).unwrap();
    w.write_all(MV3).unwrap();
    w.add_symlink("link", "C:/Windows", SimpleFileOptions::default()).unwrap();
    let zip = w.finish().unwrap().into_inner();
    let t = TempDir::new("link");
    let err = unpack(&fake_crx(zip), &t.0.join("out")).unwrap_err();
    assert!(matches!(err, Error::UnsafePath(_)), "{err}");
}

#[test]
fn unpack_rejects_mv2_and_existing_dest() {
    let mv2 = br#"{"manifest_version": 2, "name": "Old", "version": "1"}"#;
    assert!(matches!(unpack_err(&[("manifest.json", mv2)]), Error::Unsupported(_)));
    assert!(matches!(unpack_err(&[("readme.txt", b"x")]), Error::Manifest(_)));

    let t = TempDir::new("exists");
    let err = unpack(&fake_crx(make_zip(&[("manifest.json", MV3)])), &t.0).unwrap_err();
    assert!(matches!(err, Error::AlreadyExists(_)));
}

#[test]
fn unpack_extracts_and_injects_key_preserving_order() {
    let manifest = br#"{"manifest_version": 3, "name": "Test", "version": "1.2.3", "zeta": 1, "alpha": {"b": 1, "a": 2}}"#;
    let t = TempDir::new("ok");
    let dest = t.0.join("ext").join("1.2.3");
    let crx = fake_crx(make_zip(&[("manifest.json", manifest), ("js/bg.js", b"console.log(1)")]));
    let m = unpack(&crx, &dest).unwrap();
    assert_eq!(m.name, "Test");
    assert_eq!(std::fs::read(dest.join("js/bg.js")).unwrap(), b"console.log(1)");

    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(dest.join("manifest.json")).unwrap()).unwrap();
    let keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, ["manifest_version", "name", "version", "zeta", "alpha", "key"]);
    assert_eq!(v["key"], "AQIDBA==");
    assert_eq!(v["alpha"]["a"], 2);
    let siblings: Vec<_> = std::fs::read_dir(t.0.join("ext")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(siblings, ["1.2.3"]);
}

// --- manifest --------------------------------------------------------------

#[test]
fn manifest_resolves_messages_and_actions() {
    let t = TempDir::new("manifest");
    let d = &t.0;
    std::fs::create_dir_all(d.join("_locales/fr")).unwrap();
    std::fs::write(
        d.join("manifest.json"),
        "\u{feff}{
          // Chromium tolerates comments
          \"manifest_version\": 3,
          \"name\": \"__MSG_extName__\",
          \"description\": \"Pre __MSG_EXTDESC__ post __MSG_missing__.\",
          \"version\": \"2.0.1\",
          \"default_locale\": \"fr\",
          \"icons\": {\"128\": \"i128.png\", \"16\": \"i16.png\"},
          \"action\": {\"default_title\": \"__MSG_title__\", \"default_popup\": \"popup.html\"},
          \"options_ui\": {\"page\": \"opts.html\"},
          \"permissions\": [\"storage\", \"tabs\"],
          \"host_permissions\": [\"<all_urls>\"]
        }",
    )
    .unwrap();
    std::fs::write(
        d.join("_locales/fr/messages.json"),
        r#"{"ExtName": {"message": "Bloqueur"}, "extDesc": {"message": "Desc"}, "TITLE": {"message": "Titre"}}"#,
    )
    .unwrap();

    let m = read_manifest(d).unwrap();
    assert_eq!(m.name, "Bloqueur");
    assert_eq!(m.description, "Pre Desc post .");
    assert_eq!(m.action_title.as_deref(), Some("Titre"));
    assert_eq!(m.action_popup.as_deref(), Some("popup.html"));
    assert_eq!(m.options_page.as_deref(), Some("opts.html"));
    assert_eq!(m.manifest_version, 3);
    assert_eq!(m.version, "2.0.1");
    assert_eq!(m.permissions, ["storage", "tabs"]);
    assert_eq!(m.host_permissions, ["<all_urls>"]);
    // No action icons: falls back to top-level icons, sorted by size.
    assert_eq!(
        m.action_icons,
        [Icon { size: 16, path: "i16.png".into() }, Icon { size: 128, path: "i128.png".into() }]
    );
}

#[test]
fn manifest_mv2_browser_action_and_string_icon() {
    let t = TempDir::new("mv2");
    std::fs::create_dir_all(t.0.join("_locales/en")).unwrap();
    std::fs::write(
        t.0.join("manifest.json"),
        r#"{"manifest_version": 2, "name": "__MSG_n__", "version": "1",
            "browser_action": {"default_icon": "b.png", "default_title": "T"},
            "options_page": "o.html", "icons": {"48": "x.png"}}"#,
    )
    .unwrap();
    std::fs::write(t.0.join("_locales/en/messages.json"), r#"{"n": {"message": "Name"}}"#).unwrap();
    let m = read_manifest(&t.0).unwrap();
    assert_eq!(m.name, "Name");
    assert_eq!(m.action_icons, [Icon { size: 0, path: "b.png".into() }]);
    assert_eq!(m.action_title.as_deref(), Some("T"));
    assert_eq!(m.options_page.as_deref(), Some("o.html"));
}

// --- versions, store -------------------------------------------------------

#[test]
fn version_comparison() {
    assert!(version_newer("1.2.10", "1.2.9"));
    assert!(version_newer("2", "1.9.9.9"));
    assert!(version_newer("1.0.0.1", "1"));
    assert!(!version_newer("1.0", "1.0.0"));
    assert!(!version_newer("1.2.9", "1.2.10"));
    assert!(!version_newer("2025.1.1", "2025.1.1"));
}

#[test]
fn store_roundtrip_and_old_versions() {
    let t = TempDir::new("store");
    let path = t.0.join("sub").join("extensions.json");
    assert!(Store::load(&path).records.is_empty());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{ corrupt").unwrap();
    assert!(Store::load(&path).records.is_empty());

    let rec = |v: &str| Record {
        id: UBOL.into(),
        name: "uBOL".into(),
        version: v.into(),
        dir: t.0.join(v),
        enabled: true,
        pinned: false,
        installed_at: 1_700_000_000,
    };
    let mut s = Store::default();
    s.upsert(rec("1"));
    s.upsert(rec("2"));
    assert_eq!(s.records.len(), 1);
    s.save(&path).unwrap();
    let loaded = Store::load(&path);
    assert_eq!(loaded.get(UBOL).unwrap().version, "2");
    assert!(!path.with_extension("json.tmp").exists());
    let mut loaded = loaded;
    assert_eq!(loaded.remove(UBOL).unwrap().version, "2");
    assert!(loaded.get(UBOL).is_none());

    let root = t.0.join("exts");
    for v in ["1.0", "1.1", "1.2"] {
        std::fs::create_dir_all(root.join(UBOL).join(v)).unwrap();
    }
    let keep = root.join(UBOL).join("1.2");
    remove_old_versions(&root, UBOL, &keep).unwrap();
    let left: Vec<_> = std::fs::read_dir(root.join(UBOL)).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, ["1.2"]);
    remove_old_versions(&root, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", &keep).unwrap();
}

// --- network ---------------------------------------------------------------

fn manifest_key(dir: &Path) -> Vec<u8> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    base64::engine::general_purpose::STANDARD.decode(v["key"].as_str().unwrap()).unwrap()
}

#[test]
#[ignore = "downloads uBlock Origin Lite from the Chrome Web Store"]
fn network_install_ublock_origin_lite() {
    let t = TempDir::new("net");
    let (m, dir) = install_from_store(UBOL, "140.0.0.0", &t.0).unwrap();
    assert_eq!(m.name, "uBlock Origin Lite");
    assert!(m.manifest_version >= 3);
    assert_eq!(dir, t.0.join(UBOL).join(&m.version));
    let key = manifest_key(&dir);
    assert_eq!(id_from_public_key(&key), UBOL);
    assert_eq!(base64::engine::general_purpose::STANDARD.encode(&key), UBOL_KEY_B64);

    // Tamper with one byte inside the zip portion of the real package.
    let bytes = fetch(&crx_download_url(UBOL, "140.0.0.0")).unwrap();
    let crx = parse_crx(&bytes, Some(UBOL)).unwrap();
    let mut tampered = bytes.clone();
    let pos = bytes.len() - crx.zip.len() + crx.zip.len() / 2;
    tampered[pos] ^= 0xff;
    assert!(matches!(parse_crx(&tampered, Some(UBOL)), Err(Error::Crx(_))));

    // An ancient installed version must report an update; a far-future one must not.
    let updates = check_updates(&[(UBOL.into(), "0.0.1".into())], "140.0.0.0").unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].id, UBOL);
    assert!(version_newer(&updates[0].version, "0.0.1"));
    assert!(updates[0].codebase.starts_with("http"));
    assert!(check_updates(&[(UBOL.into(), "99999.0".into())], "140.0.0.0").unwrap().is_empty());
}
