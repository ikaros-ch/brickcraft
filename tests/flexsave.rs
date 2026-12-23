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

/// Installs the bundle the RJ11 cable comes in, without its parts (they are not in this repository).
fn install_bundle(c: &mut Client) {
    let brick = c.dir.join("robotic-bricks.brick");
    c.call("bundles", json!({ "action": "make", "path": concat!(env!("CARGO_MANIFEST_DIR"), "/tests/robotic"), "out": brick }));
    let said = c.call("bundles", json!({ "action": "install", "path": brick }));
    assert!(said["result"].as_str().unwrap().contains("RJ11 cable"), "{said}");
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
    let studio = home.join("Stud.io/CustomParts/parts");
    std::fs::create_dir_all(&studio).unwrap();
    std::fs::write(studio.join("bctest-board.dat"), "0 哪吒扩展板V1\n4 16 -70 0 -100 70 0 -100 70 0 100 -70 0 100\n").unwrap();
    let file = home.join(format!("cables.{ext}"));
    // A library of one part: its list is there at once, and has to stay when a bundle comes.
    let library = home.join("ldraw");
    std::fs::create_dir_all(library.join("p")).unwrap();
    std::fs::create_dir_all(library.join("parts")).unwrap();
    std::fs::write(library.join("parts/bctest-brick.dat"), "0 Brick of a library\n4 16 -9 0 -9 9 0 -9 9 0 9 -9 0 9\n").unwrap();
    std::fs::write(home.join("settings.json"), json!({ "ldraw": library }).to_string()).unwrap();

    let mut c = start(&home);
    install_bundle(&mut c);
    let found = c.call("search_palette", json!({ "query": "Brick of a library" }));
    assert_eq!(found["parts"][0]["part"], "bctest-brick.dat", "the library is still listed: {found}");
    let found = c.call("search_palette", json!({ "query": "Nezha Expansion" }));
    assert_eq!(found["parts"][0]["part"], "bctest-board.dat", "found by the English name the bundle has: {found}");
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

    // Without the bundle the cable was still there. With it, the cable follows the module it is
    // plugged into, also in the model that was open already; the hose stays as it was.
    install_bundle(&mut c);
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

/// Palettes go into a bundle by their names, and are palettes on the other computer.
#[test]
fn palettes_travel_in_a_bundle() {
    let (home, away) = (data_dir("palette-home"), data_dir("palette-away"));
    for d in [&home, &away] {
        // A library of one part: its list is there at once.
        std::fs::create_dir_all(d.join("ldraw/p")).unwrap();
        std::fs::create_dir_all(d.join("ldraw/parts")).unwrap();
        std::fs::write(d.join("ldraw/parts/bctest-brick.dat"), "0 Brick of a library\n4 16 -9 0 -9 9 0 -9 9 0 9 -9 0 9\n").unwrap();
        std::fs::write(d.join("settings.json"), json!({ "ldraw": d.join("ldraw") }).to_string()).unwrap();
    }
    let folder = home.join("lamp-kit");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("bundle.json"), json!({ "format": 1, "id": "lamp-kit", "name": "Lamp kit", "version": "1.0" }).to_string()).unwrap();
    // One of the person's own folders, and one that came with another bundle.
    let mut c = start(&home);
    install_bundle(&mut c);
    c.call("palette_folder_add", json!({ "folder": "Lamps: small", "parts": ["3001.dat", "3005.dat"] }));
    let made = c.call("bundles", json!({ "action": "make", "path": folder, "palettes": ["Folder: Lamps: small", "Robotic test palette"] }));
    assert!(made["result"].as_str().unwrap().contains("2 palettes"), "{made}");
    drop(c);

    let mut c = start(&away);
    c.call("bundles", json!({ "action": "install", "path": home.join("lamp-kit.brick") }));
    let tiles = |c: &mut Client| -> Vec<(Value, Value, Value)> {
        let l = c.call("palettes", json!({}));
        let ours = |p: &&Value| ["Lamps_ small", "Robotic test palette"].iter().any(|n| p["name"] == *n);
        l["palettes"].as_array().unwrap().iter().filter(ours).map(|p| (p["name"].clone(), p["section"].clone(), p["tiles"].clone())).collect()
    };
    let set = |name: &str| (json!(name), json!("set"), json!(2));
    assert_eq!(tiles(&mut c), [set("Lamps_ small"), set("Robotic test palette")]);
    let brick = |c: &mut Client, palette: &str| {
        let p = c.call("palette_parts", json!({ "palette": palette, "search": "3001" }));
        p["categories"][0]["tiles"][0].clone()
    };
    let (plain, counted) = (brick(&mut c, "Lamps_ small"), brick(&mut c, "Robotic test palette"));
    assert_eq!((&plain["part"], &plain["colour"], &plain["quantity"]), (&json!("3001.dat"), &Value::Null, &Value::Null));
    assert_eq!((&counted["part"], &counted["colour"], &counted["quantity"]), (&json!("3001.dat"), &json!(4), &json!(10)));
    let unknown = c.try_call("bundles", json!({ "action": "make", "path": folder, "palettes": ["Nothing"] }));
    assert!(unknown.is_err_and(|e| e.contains("no set palette or palette folder Nothing")));
    c.call("bundles", json!({ "action": "remove", "id": "lamp-kit" }));
    assert_eq!(tiles(&mut c), []);
    drop(c);
    for d in [home, away] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// An assistant makes a kind of cable and its sockets, uses it, and takes both away again.
#[test]
fn a_cable_of_ones_own_between_two_bricks() {
    let dir = data_dir("own-cable");
    let mut c = start(&dir);
    let plug = json!({ "sockets": ["LampPort"], "plug": "3005.dat", "cable_side": "-x", "depth": 5, "color": 4 });
    let saved = c.call("flexible_kind", json!({ "action": "save", "name": "Lamp lead", "start": plug, "wires": [0, 16], "thickness": 3 }));
    assert_eq!((&saved["saved"], &saved["kind"]["start"]["sticks_out"]), (&json!("lamp-lead"), &json!(15.0)), "{saved}");
    let socket = json!({ "action": "add", "part": "3001.dat", "name": "LampPort", "x": 0, "y": 12, "z": -20, "ax": 0, "ay": 0, "az": -1 });
    let there = c.call("cable_socket", socket);
    assert_eq!(there["sockets"], json!([{ "name": "LampPort", "pos": [0.0, 12.0, -20.0], "axis": [0.0, 0.0, -1.0], "turn": 0.0, "own": true }]));

    c.call("new_model", json!({}));
    for x in [0, 300] {
        c.call("place_part", json!({ "part": "3001.dat", "x": x, "y": 0, "z": 0, "units": "ldu" }));
    }
    let port = |c: &mut Client, i: u64| {
        let rows = c.call("list_connectors", json!({ "index": i }))["connectors"].as_array().unwrap().clone();
        rows.iter().find(|r| r["kind"] == "LampPort").map(|r| r["connector"].as_u64().unwrap())
    };
    let at: Vec<u64> = parts(&mut c).iter().map(index).collect();
    let (from, to) = (port(&mut c, at[0]).unwrap(), port(&mut c, at[1]).unwrap());
    c.call("add_flexible", json!({ "kind": "lamp-lead", "from_index": at[0], "from_connector": from, "to_index": at[1], "to_connector": to, "color": 14 }));
    let made = parts(&mut c);
    assert!(made.iter().any(|p| p["description"].as_str().unwrap().starts_with("Flexible Lamp lead")), "{made:?}");

    c.call("cable_socket", json!({ "action": "remove", "part": "3001.dat", "name": "LampPort" }));
    c.call("flexible_kind", json!({ "action": "remove", "id": "lamp-lead" }));
    let kinds = c.call("flexible_kind", json!({ "action": "list" }));
    assert!(kinds["kinds"].as_array().unwrap().iter().all(|k| k["id"] != "lamp-lead"));
    assert!(port(&mut c, at[0]).is_none(), "the socket is gone");
    assert_eq!(parts(&mut c), made, "the cable in the model stays");
    drop(c);
    let _ = std::fs::remove_dir_all(dir);
}

/// An assistant finds the little shapes of a part, makes one of them a light, uses it, and takes it away again.
#[test]
fn a_light_of_ones_own_on_a_part() {
    let dir = data_dir("own-light");
    let mut c = start(&dir);
    // A 2 x 2 brick's studs are its little shapes.
    let shapes = c.call("part_lamp", json!({ "action": "shapes", "part": "3003.dat" }))["shapes"].as_array().unwrap().clone();
    let stud = shapes.iter().find(|s| s["center"][0] == json!(10.0) && s["center"][2] == json!(10.0) && s["box"][0][1].as_f64().unwrap() < 0.0).unwrap_or_else(|| panic!("no stud in {shapes:?}")).clone();
    let there = c.call("part_lamp", json!({ "action": "add", "part": "3003.dat", "at": stud["center"], "name": "Eye", "color": [0, 255, 0], "strength": 12 }));
    let eye = &there["lights"][0];
    assert_eq!((&eye["name"], &eye["color"], &eye["strength"], &eye["own"], &eye["triangles"]), (&json!("Eye"), &json!([0, 255, 0]), &json!(12.0), &json!(true), &stud["triangles"]), "{there}");
    // One with a shape of its own beside it, lit when placed.
    let spot = json!({ "action": "add", "part": "3003.dat", "name": "Front", "faces": "square", "box": [[-5, 8, -20.1], [5, 16, -20.1]], "on": true });
    assert_eq!(c.call("part_lamp", spot)["lights"].as_array().unwrap().len(), 2);

    c.call("new_model", json!({}));
    c.call("place_part", json!({ "part": "3003.dat", "x": 0, "y": 0, "z": 0, "units": "ldu" }));
    let row = |c: &mut Client| parts(c)[0].clone();
    assert_eq!(row(&mut c)["lights"][0]["name"], "Front");
    let i = index(&row(&mut c));
    assert_eq!(c.call("set_light", json!({ "indices": [i], "lamps": ["Eye"] }))["parts"], 1);

    // What can't be done says why; nothing is saved then.
    for (bad, why) in [
        (json!({ "action": "add", "part": "3003.dat", "name": "9 lives", "at": stud["center"] }), "starts with a letter"),
        (json!({ "action": "add", "part": "3003.dat", "name": "Far", "at": [500, 0, 0] }), "no face"),
        (json!({ "action": "add", "part": "3003.dat", "name": "Flat", "faces": "round" }), "box"),
        (json!({ "action": "add", "part": "3003.dat", "name": "None", "faces": "4" }), "no such faces"),
        (json!({ "action": "remove", "part": "3003.dat", "name": "Nose" }), "no light of your own"),
    ] {
        let e = c.try_call("part_lamp", bad.clone()).unwrap_err();
        assert!(e.contains(why), "{bad}: {e}");
    }
    drop(c);

    // Another start has them still; removed, the part is as it was.
    let mut c = start(&dir);
    assert_eq!(c.call("part_lamp", json!({ "action": "list", "part": "3003.dat" }))["lights"].as_array().unwrap().len(), 2);
    for n in ["Eye", "Front"] {
        c.call("part_lamp", json!({ "action": "remove", "part": "3003.dat", "name": n }));
    }
    assert_eq!(c.call("part_lamp", json!({ "action": "list", "part": "3003.dat" }))["lights"], json!([]));
    drop(c);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn flexible_parts_come_back_from_an_ldr() {
    saved_and_opened_elsewhere("ldr");
}

#[test]
fn flexible_parts_come_back_from_an_mpd() {
    saved_and_opened_elsewhere("mpd");
}
