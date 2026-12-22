//! Cables, hoses and parts made in the Brick Creator travel inside .ldr and .mpd files: saved by
//! one BrickCraft, opened by another with an empty data folder (as on another computer).

mod common;

use common::{data_dir, start, Client};
use serde_json::{json, Value};
use std::path::Path;

/// A module with one RJ11 socket, as a file in the custom parts folder.
const MODULE: &str = "0 Test module\n0 !BC_CONN Rj11 0 -26 60 0 0 1\n4 16 -30 0 -60 30 0 -60 30 0 60 -30 0 60\n";

fn parts(c: &mut Client) -> Vec<Value> {
    c.call("list_parts", json!({ "units": "ldu" }))["parts"].as_array().unwrap().clone()
}

fn index(p: &Value) -> u64 {
    p["index"].as_u64().unwrap()
}

/// The FILE blocks of a saved model that hold a flexible part.
fn flex_blocks(p: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(p).unwrap();
    text.lines().filter_map(|l| l.trim().strip_prefix("0 FILE bc-flex-")).map(str::to_string).collect()
}

fn saved_and_opened_elsewhere(ext: &str) {
    let (home, away) = (data_dir(&format!("flex-home-{ext}")), data_dir(&format!("flex-away-{ext}")));
    let folder = home.join("CustomParts").join("parts");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("bctest-module.dat"), MODULE).unwrap();
    let file = home.join(format!("cables.{ext}"));

    let mut c = start(&home);
    c.call("new_model", json!({}));
    for x in [0, 300] {
        c.call("place_part", json!({ "part": "bctest-module.dat", "x": x, "y": 0, "z": 0, "units": "ldu" }));
    }
    let at: Vec<u64> = parts(&mut c).iter().map(index).collect();
    for kind in ["rj11", "hose"] {
        c.call("add_flexible", json!({ "kind": kind, "from_index": at[0], "from_connector": 0, "to_index": at[1], "to_connector": 0 }));
    }
    let made = parts(&mut c);
    c.call("save_model", json!({ "path": file }));
    drop(c);

    // Another program finds a model first and each part once after it.
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with(&format!("0 FILE cables.ldr{}", if text.contains('\r') { "\r\n" } else { "\n" })), "{}", &text[..80]);
    assert_eq!((flex_blocks(&file).len(), text.matches("0 FILE bctest-module.dat").count()), (2, 1));

    let mut c = start(&away);
    c.call("open_model", json!({ "path": file }));
    let back = parts(&mut c);
    let names = |v: &[Value]| -> Vec<(Value, Value, Value)> { v.iter().map(|p| (p["part"].clone(), p["description"].clone(), p["position"].clone())).collect() };
    assert_eq!(names(&back), names(&made), "the same parts, none missing");
    assert!(back.iter().any(|p| p["description"].as_str().unwrap().starts_with("Flexible RJ11 cable")), "{back:?}");
    assert_eq!(c.call("list_submodels", json!({}))["submodels"].as_array().unwrap().len(), 1, "the parts are no submodels");

    // Saved again unedited: the same bytes.
    let again = away.join(format!("again.{ext}"));
    c.call("save_model", json!({ "path": again }));
    assert!(std::fs::read(&again).unwrap() == std::fs::read(&file).unwrap(), "an unedited save changed the file");

    // The cable still follows the module it is plugged into; the hose stays as it was.
    let flex = |v: &[Value], what: &str| v.iter().find(|p| p["description"].as_str().unwrap().starts_with(what)).unwrap()["part"].as_str().unwrap().to_string();
    c.call("select", json!({ "indices": [index(&back[1])] }));
    c.call("move_selection", json!({ "dx": 100, "dy": 0, "dz": 60, "units": "ldu" }));
    let moved = parts(&mut c);
    assert_ne!(flex(&moved, "Flexible RJ11"), flex(&back, "Flexible RJ11"));
    assert_eq!(flex(&moved, "Flexible Hose"), flex(&back, "Flexible Hose"));

    // Only the bend in use is written, and an .io made from this file has every part too.
    let io = away.join("cables.io");
    for p in [&again, &io] {
        c.call("save_model", json!({ "path": p }));
        c.call("new_model", json!({}));
        c.call("open_model", json!({ "path": p }));
        assert_eq!(names(&parts(&mut c)), names(&moved), "{}", p.display());
    }
    let blocks = flex_blocks(&again);
    assert!(blocks.len() == 2 && blocks.iter().any(|b| flex(&moved, "Flexible RJ11").ends_with(b.as_str())), "{blocks:?}");

    drop(c);
    for d in [home, away] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn flexible_parts_come_back_from_an_ldr() {
    saved_and_opened_elsewhere("ldr");
}

#[test]
fn flexible_parts_come_back_from_an_mpd() {
    saved_and_opened_elsewhere("mpd");
}
