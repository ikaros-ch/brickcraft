//! The mechanics sheet describes what the build does: `--measure-mechanics` on a copy of it
//! must find no measured value that disagrees.

#[test]
fn mechanics_sheet_matches_measurements() {
    let sheet = concat!(env!("CARGO_MANIFEST_DIR"), "/mechanics.json");
    if !std::path::Path::new(sheet).is_file() {
        eprintln!("skipped: no mechanics.json (it isn't published)");
        return;
    }
    let copy = std::env::temp_dir().join(format!("brickcraft-mechanics-{}.json", std::process::id()));
    std::fs::copy(sheet, &copy).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_brickcraft")).arg("--measure-mechanics").arg(&copy).output().unwrap();
    let _ = std::fs::remove_file(&copy);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}{}", String::from_utf8_lossy(&out.stderr));
    assert!(!text.contains("DIFF"), "{text}");
}

/// Simple pairs of every kind of connection, snapped with the Connect tool over MCP, must come
/// out joined and not colliding; a brick pushed into another and one off to the side must be
/// reported.
#[test]
fn every_connection_kind_joins_without_collision() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_brickcraft")).arg("--test-connections").output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}{}", String::from_utf8_lossy(&out.stderr));
}
