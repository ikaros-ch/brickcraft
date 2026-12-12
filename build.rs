//! Embeds assets/icon256.png as the Windows .exe icon. Writes a tiny .res file (one
//! PNG-compressed RT_ICON plus its RT_GROUP_ICON) and hands it to the MSVC linker, so no
//! resource compiler or extra crate is needed. Other targets: nothing to do.

use std::path::PathBuf;

fn push_resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    let le16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
    let le32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    le32(out, data.len() as u32); // DataSize
    le32(out, 32); // HeaderSize
    le16(out, 0xFFFF);
    le16(out, kind); // TYPE (numeric)
    le16(out, 0xFFFF);
    le16(out, id); // NAME (numeric)
    le32(out, 0); // DataVersion
    le16(out, 0x1030); // MOVEABLE | PURE | DISCARDABLE
    le16(out, 0x0409); // LanguageId: en-US
    le32(out, 0); // Version
    le32(out, 0); // Characteristics
    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

/// `git <args>` in the source folder, trimmed; "unknown" without git.
fn git(args: &[&str]) -> String {
    std::process::Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

fn main() {
    println!("cargo:rerun-if-changed=assets/icon256.png");
    println!("cargo:rerun-if-changed=build.rs");
    // Help > Debug Info shows the branch and commit, as Studio's does.
    for f in [".git/HEAD", ".git/refs/heads"] {
        if std::path::Path::new(f).exists() {
            println!("cargo:rerun-if-changed={f}");
        }
    }
    println!("cargo:rustc-env=BC_BRANCH={}", git(&["rev-parse", "--abbrev-ref", "HEAD"]));
    println!("cargo:rustc-env=BC_COMMIT={}", git(&["rev-parse", "--short=10", "HEAD"]));
    let windows_msvc = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !windows_msvc {
        return;
    }
    let png = std::fs::read("assets/icon256.png").expect("assets/icon256.png is missing");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "assets/icon256.png is not a PNG");

    let mut res = Vec::new();
    push_resource(&mut res, 0, 0, &[]); // the empty entry every .res file starts with
    push_resource(&mut res, 3, 1, &png); // RT_ICON #1: the 256x256 PNG
    // RT_GROUP_ICON #1: one entry; width/height 0 mean 256.
    let mut group = vec![0, 0, 1, 0, 1, 0];
    group.extend_from_slice(&[0, 0, 0, 0, 1, 0, 32, 0]);
    group.extend_from_slice(&(png.len() as u32).to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    push_resource(&mut res, 14, 1, &group);

    let path = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("brickcraft-icon.res");
    std::fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", path.display());
}
