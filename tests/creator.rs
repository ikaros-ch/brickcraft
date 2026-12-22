//! The Brick Creator, end to end through the tool server (as an AI assistant or a person
//! scripting it would use it): design pieces with every feature, export them, place them, join
//! real parts to every feature, check the model, save and reopen the .part and the .io.
//! Coordinates: the creator's x, z in studs and y in plates; connectors in LDU, y down.

mod common;

use common::{data_dir, start, Client};
use serde_json::{json, Value};

/// Exports the design as `file`, places it in a new model at the origin (in `color`), and
/// returns its index and connectors.
fn place(c: &mut Client, file: &str, color: u32) -> (u64, Vec<Value>) {
    let exp = c.call("creator_export", json!({ "file": file, "overwrite": true }));
    let part = exp["part"].as_str().unwrap().to_string();
    c.call("new_model", json!({}));
    let p = c.call("place_part", json!({ "part": part, "color": color, "x": 0, "y": 0, "z": 0 }));
    let i = p["index"].as_u64().unwrap();
    let conns = c.call("list_connectors", json!({ "index": i }))["connectors"].as_array().unwrap().clone();
    (i, conns)
}

fn of<'a>(conns: &'a [Value], kind: &str) -> Vec<&'a Value> {
    conns.iter().filter(|c| c["kind"] == kind).collect()
}

fn v3(v: &Value) -> [f64; 3] {
    [v[0].as_f64().unwrap(), v[1].as_f64().unwrap(), v[2].as_f64().unwrap()]
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 0.01)
}

/// The exported part file's text.
fn part_text(c: &Client, file: &str) -> String {
    std::fs::read_to_string(c.dir.join("CustomParts").join("parts").join(format!("{file}.dat"))).unwrap()
}

fn warnings(c: &mut Client) -> Vec<Value> {
    c.call("check_model", json!({}))["warnings"].as_array().unwrap().clone()
}

/// Joins part `moving` (its first connector of `kind`) onto connector `to` of part `onto`.
fn join(c: &mut Client, moving: u64, kind: &str, onto: u64, to: u64) -> Value {
    let mine = c.call("list_connectors", json!({ "index": moving }))["connectors"].as_array().unwrap().clone();
    let from = of(&mine, kind).first().unwrap_or_else(|| panic!("no {kind} on part {moving}: {mine:?}"))["connector"].as_u64().unwrap();
    c.call("connect", json!({ "index": moving, "from": from, "onto": onto, "to": to }))
}

#[test]
fn bricks_plates_tiles_and_their_studs() {
    let dir = data_dir("cr-bodies");
    let mut c = start(&dir);
    for (ty, h, studs, want_studs) in [("brick", 3, "regular", 8), ("plate", 1, "regular", 8), ("tile", 1, "", 0), ("brick", 3, "none", 0), ("brick", 3, "hollow", 8)] {
        c.call("creator_new", json!({}));
        let mut a = json!({ "w": 4, "d": 2, "h_plates": h, "type": ty, "color": 4 });
        if !studs.is_empty() {
            a["studs"] = json!(studs);
        }
        let b = c.call("creator_add_brick", a);
        assert_eq!((b["size"]["w_studs"].as_f64(), b["size"]["d_studs"].as_f64(), b["size"]["h_plates"].as_f64()), (Some(4.0), Some(2.0), Some(h as f64)), "{ty} size");
        let file = format!("cr-{ty}-{studs}");
        let (_, conns) = place(&mut c, &file, 4);
        assert_eq!(of(&conns, "Stud").len(), want_studs, "{ty} ({studs}) top studs");
        assert!(of(&conns, "Stud").iter().all(|s| v3(&s["axis"])[1] < -0.99), "top studs point up");
        assert_eq!(of(&conns, "AntiStud").len(), 8, "{ty} ({studs}) anti-studs underneath");
        if studs == "hollow" {
            assert!(part_text(&c, &file).contains("stud2.dat"), "hollow studs are drawn hollow");
        }
    }
}

#[test]
fn studs_on_every_face_point_out_of_it_and_hold_a_brick() {
    let dir = data_dir("cr-side");
    let mut c = start(&dir);
    c.call("creator_new", json!({}));
    c.call("creator_add_brick", json!({ "w": 4, "d": 2, "h_plates": 3, "color": 4 }));
    // Front (-z), back (+z), left (-x), right (+x) at mid height, and one underneath.
    let faces = [("front", -0.5, 1.5, -1.0, [0.0, 0.0, -1.0]), ("back", 0.5, 1.5, 1.0, [0.0, 0.0, 1.0]), ("left", -2.0, 1.5, 0.0, [-1.0, 0.0, 0.0]), ("right", 2.0, 1.5, 0.0, [1.0, 0.0, 0.0]), ("bottom", -0.5, 0.0, -0.5, [0.0, 1.0, 0.0])];
    for (face, x, y, z, _) in faces {
        c.call("creator_add_stud", json!({ "face": face, "x": x, "y": y, "z": z }));
    }
    let (hub, conns) = place(&mut c, "cr-side", 4);
    for (face, _, _, _, axis) in faces {
        assert!(of(&conns, "Stud").iter().any(|s| near(v3(&s["axis"]), axis)), "a {face} stud pointing {axis:?}: {conns:?}");
    }
    // A side stud sits at the height asked for (1.5 plates = 12 LDU up), on the face.
    let front = of(&conns, "Stud").into_iter().find(|s| near(v3(&s["axis"]), [0.0, 0.0, -1.0])).unwrap();
    let p = v3(&front["pos"]);
    assert!((p[1] + 12.0).abs() < 0.01 && (p[2] + 20.0).abs() < 0.01, "front stud at {p:?}");
    // A 1 x 1 brick clicks onto it: flat against the front, not on top, and no overlap.
    let b = c.call("place_part", json!({ "part": "3005", "color": 1, "x": 10, "y": 0, "z": 10 }))["index"].as_u64().unwrap();
    let r = join(&mut c, b, "AntiStud", hub, front["connector"].as_u64().unwrap());
    assert_eq!(r["connected"], true, "{r}");
    let w = warnings(&mut c);
    assert!(w.is_empty(), "the brick sits against the side stud cleanly: {w:?}");
}

#[test]
fn covered_studs_go_and_a_stud_cannot_be_added_twice() {
    let dir = data_dir("cr-cover");
    let mut c = start(&dir);
    c.call("creator_new", json!({}));
    c.call("creator_add_brick", json!({ "w": 4, "d": 2, "h_plates": 1, "type": "plate", "color": 2 }));
    c.call("creator_add_brick", json!({ "w": 2, "d": 2, "h_plates": 1, "type": "tile", "color": 14, "x": -2, "z": -1, "y": 1 }));
    let a = c.call("creator_add_stud", json!({ "face": "front", "x": 1.5, "y": 0.5, "z": -1 }));
    let b = c.call("creator_add_stud", json!({ "face": "front", "x": 1.5, "y": 0.5, "z": -1 }));
    assert_eq!(a["index"], b["index"], "the second identical stud is the first one");
    assert_eq!(c.call("creator_list", json!({}))["components"].as_array().unwrap().len(), 3);
    let (_, conns) = place(&mut c, "cr-cover", 2);
    let up = of(&conns, "Stud").into_iter().filter(|s| v3(&s["axis"])[1] < -0.99).count();
    assert_eq!(up, 4, "the 2 x 2 tile covers 4 of the plate's 8 studs");
}

#[test]
fn accessories_become_connections_where_they_are_drawn() {
    let dir = data_dir("cr-acc");
    let mut c = start(&dir);
    c.call("creator_new", json!({}));
    c.call("creator_add_brick", json!({ "w": 4, "d": 4, "h_plates": 3, "color": 15 }));
    c.call("creator_add_accessory", json!({ "kind": "axle", "face": "top", "x": -1.5, "y": 3, "z": -1.5 }));
    c.call("creator_add_accessory", json!({ "kind": "axle", "face": "top", "x": 1.5, "y": 3, "z": 1.5, "long": true }));
    c.call("creator_add_accessory", json!({ "kind": "pin", "face": "top", "x": -1.5, "y": 3, "z": 1.5 }));
    c.call("creator_add_accessory", json!({ "kind": "clip", "face": "front", "x": 0, "y": 1.5, "z": -2 }));
    c.call("creator_add_accessory", json!({ "kind": "handle", "face": "back", "x": 0, "y": 1.5, "z": 2 }));
    c.call("creator_add_accessory", json!({ "kind": "handle", "face": "right", "x": 2, "y": 1.5, "z": 0, "long": true }));
    let (block, conns) = place(&mut c, "cr-acc", 15);
    let len = |v: &Value| v["length"][1].as_f64().unwrap() - v["length"][0].as_f64().unwrap();
    let axles = of(&conns, "Axle");
    assert_eq!(axles.len(), 2, "{conns:?}");
    let mut ls: Vec<f64> = axles.iter().map(|a| len(a)).collect();
    ls.sort_by(f64::total_cmp);
    assert!(ls[1] > ls[0] + 15.0, "a long axle is longer: {ls:?}");
    // Each stands on the top face (y -24) and runs up from it.
    for a in &axles {
        let (p, ax) = (v3(&a["pos"]), v3(&a["axis"]));
        let ends = [p[1] + ax[1] * a["length"][0].as_f64().unwrap(), p[1] + ax[1] * a["length"][1].as_f64().unwrap()];
        assert!(ends[0].max(ends[1]) > -24.5 && ends[0].min(ends[1]) < -30.0, "axle from the top face (y -24) up: {a}");
    }
    assert_eq!(of(&conns, "Pin").len(), 1);
    let clip = of(&conns, "Clip");
    assert_eq!(clip.len(), 1, "the clip is a connection");
    assert!(v3(&clip[0]["pos"])[2] < -20.0, "the clip stands out of the front face (z -20): {}", clip[0]);
    let bars = of(&conns, "Bar");
    assert_eq!(bars.len(), 2, "both handles are bars");
    assert!(bars.iter().any(|b| near(v3(&b["axis"]), [0.0, 0.0, 1.0])) && bars.iter().any(|b| near(v3(&b["axis"]), [1.0, 0.0, 0.0])));
    // An 8 tooth gear goes on the short axle, a thick liftarm on the pin: both connected.
    let short = axles.iter().min_by(|a, b| len(a).total_cmp(&len(b))).unwrap()["connector"].as_u64().unwrap();
    let gear = c.call("place_part", json!({ "part": "10928", "color": 72, "x": 10, "y": 0, "z": 10 }))["index"].as_u64().unwrap();
    assert_eq!(join(&mut c, gear, "AxleHole", block, short)["connected"], true);
    let pin = of(&conns, "Pin")[0]["connector"].as_u64().unwrap();
    let arm = c.call("place_part", json!({ "part": "32523", "color": 71, "x": -10, "y": 0, "z": 10 }))["index"].as_u64().unwrap();
    assert_eq!(join(&mut c, arm, "PinHole", block, pin)["connected"], true);
}

#[test]
fn holes_blind_and_through_take_pins_and_axles() {
    let dir = data_dir("cr-holes");
    let mut c = start(&dir);
    c.call("creator_new", json!({}));
    c.call("creator_add_brick", json!({ "w": 4, "d": 4, "h_plates": 6, "color": 14 }));
    c.call("creator_cut_hole", json!({ "kind": "techpin", "face": "left", "x": -2, "y": 1.5, "z": -1 }));
    c.call("creator_cut_hole", json!({ "kind": "techpin", "face": "left", "x": -2, "y": 4.5, "z": 1, "through": true }));
    c.call("creator_cut_hole", json!({ "kind": "axle", "face": "front", "x": -1, "y": 3, "z": -2 }));
    c.call("creator_cut_hole", json!({ "kind": "bar", "face": "back", "x": 1, "y": 3, "z": 2 }));
    c.call("creator_cut_hole", json!({ "kind": "round", "face": "top", "x": 1, "y": 6, "z": -1 }));
    c.call("creator_cut_hole", json!({ "kind": "pin", "face": "right", "x": 2, "y": 3, "z": 0 }));
    let (block, conns) = place(&mut c, "cr-holes", 14);
    let pins = of(&conns, "PinHole");
    // Blind techpin: one open end; through: both ends; round (blind): one.
    assert_eq!(pins.len(), 4, "1 blind + 2 through + 1 round: {pins:?}");
    assert_eq!(of(&conns, "AxleHole").len(), 1);
    assert_eq!(of(&conns, "Clip").len(), 1, "the bar hole takes a bar");
    // How deep a hole is: a through hole across the 4-stud block reaches 80 LDU in.
    let through: Vec<&&Value> = pins.iter().filter(|p| (v3(&p["pos"])[1] + 36.0).abs() < 0.5).collect();
    assert_eq!(through.len(), 2, "{pins:?}");
    for p in &through {
        let span = p["length"][1].as_f64().unwrap() - p["length"][0].as_f64().unwrap();
        assert!(span >= 79.0, "a through hole's connector covers its depth (80): {p}");
    }
    // A Technic pin into the through hole from the left, an axle into the axle hole.
    let left = through.iter().min_by(|a, b| v3(&a["pos"])[0].total_cmp(&v3(&b["pos"])[0])).unwrap()["connector"].as_u64().unwrap();
    let pin = c.call("place_part", json!({ "part": "2780", "color": 0, "x": -8, "y": 0, "z": 0 }))["index"].as_u64().unwrap();
    assert_eq!(join(&mut c, pin, "Pin", block, left)["connected"], true);
    let hole = of(&conns, "AxleHole")[0]["connector"].as_u64().unwrap();
    let axle = c.call("place_part", json!({ "part": "4519", "color": 71, "x": 0, "y": 0, "z": -8 }))["index"].as_u64().unwrap();
    assert_eq!(join(&mut c, axle, "Axle", block, hole)["connected"], true);
}

#[test]
fn single_bottoms_are_drawn_where_they_are_put() {
    let dir = data_dir("cr-bottom");
    let mut c = start(&dir);
    for (kind, prim) in [("tube", "stud4.dat"), ("post", "stud3.dat"), ("base", "stud4.dat")] {
        c.call("creator_new", json!({}));
        c.call("creator_add_brick", json!({ "w": 1, "d": 1, "h_plates": 3, "color": 4 }));
        let before = { c.call("creator_export", json!({ "file": "cr-b0", "overwrite": true })); part_text(&c, "cr-b0").matches(prim).count() };
        let b = c.call("creator_add_bottom", json!({ "kind": kind, "x": 0, "z": 0 }));
        assert!((b["corner"]["x"].as_f64().unwrap() + 0.5).abs() < 0.01, "{kind} at the asked x: {b}");
        c.call("creator_export", json!({ "file": "cr-b1", "overwrite": true }));
        assert_eq!(part_text(&c, "cr-b1").matches(prim).count(), before + 1, "one {kind} added");
    }
}

#[test]
fn exported_parts_take_the_colour_they_are_placed_in_and_stay_on_the_grid() {
    let dir = data_dir("cr-colour");
    let mut c = start(&dir);
    c.call("creator_new", json!({}));
    c.call("creator_add_brick", json!({ "w": 4, "d": 2, "h_plates": 3, "color": 4 }));
    // A yellow 1 x 1 tile hanging half a stud over the left end.
    c.call("creator_add_brick", json!({ "w": 1, "d": 1, "h_plates": 1, "type": "tile", "color": 14, "x": -2.5, "z": -1, "y": 3 }));
    let (_, conns) = place(&mut c, "cr-colour", 1);
    let text = part_text(&c, "cr-colour");
    assert!(text.lines().any(|l| l.starts_with("4 16 ")), "the main colour is 16 (the placed colour)");
    assert!(!text.lines().any(|l| l.starts_with("4 4 ")), "the design's red is not fixed in");
    assert!(text.lines().any(|l| l.starts_with("4 14 ")), "the yellow tile keeps its own colour");
    // The anti-studs line up with a standard brick's (x = 10 mod 20), the overhang doesn't move them.
    for a in of(&conns, "AntiStud") {
        let x = v3(&a["pos"])[0];
        assert!(((x - 10.0) / 20.0).fract().abs() < 1e-3 || ((x - 10.0) / 20.0).fract().abs() > 1.0 - 1e-3, "anti-stud at x {x}");
    }
}

#[test]
fn side_handles_add_no_anti_studs_outside_the_part() {
    let dir = data_dir("cr-phantom");
    let mut c = start(&dir);
    c.call("creator_new", json!({}));
    c.call("creator_add_brick", json!({ "w": 2, "d": 4, "h_plates": 3, "type": "tile", "color": 2 }));
    c.call("creator_add_accessory", json!({ "kind": "handle", "face": "right", "x": 1, "y": 1.5, "z": 0 }));
    let (_, conns) = place(&mut c, "cr-phantom", 2);
    let anti = of(&conns, "AntiStud");
    assert_eq!(anti.len(), 8);
    assert!(anti.iter().all(|a| v3(&a["pos"])[0].abs() <= 20.0), "{anti:?}");
}

#[test]
fn a_custom_stud_pushed_into_a_brick_is_a_collision() {
    let dir = data_dir("cr-collide");
    let mut c = start(&dir);
    c.call("creator_new", json!({}));
    c.call("creator_add_brick", json!({ "w": 4, "d": 2, "h_plates": 3, "color": 4 }));
    c.call("creator_add_stud", json!({ "face": "right", "x": 2, "y": 1.5, "z": 0 }));
    place(&mut c, "cr-collide", 4);
    // A 2 x 4 brick flush against the right end: the side stud pokes 4 LDU into it.
    c.call("place_part", json!({ "part": "3001", "color": 1, "x": 4, "y": 0, "z": 0 }));
    let w = warnings(&mut c);
    assert!(w.iter().any(|x| x["kind"] == "Collision"), "the stud inside the brick is reported: {w:?}");
}

#[test]
fn designs_survive_part_files_and_io_files() {
    let dir = data_dir("cr-files");
    let mut c = start(&dir);
    // A design with a decal, saved as .part, reopened, changed and exported again.
    let png = dir.join("decal.png");
    image::RgbaImage::from_fn(32, 16, |x, _| if x < 16 { image::Rgba([220, 30, 30, 255]) } else { image::Rgba([30, 30, 220, 255]) }).save(&png).unwrap();
    c.call("creator_new", json!({}));
    c.call("creator_add_brick", json!({ "w": 2, "d": 2, "h_plates": 3, "color": 15 }));
    c.call("creator_add_decal", json!({ "path": png, "face": "front", "x": 0, "y": 1.5, "z": -1 }));
    c.call("creator_add_accessory", json!({ "kind": "clip", "face": "back", "x": 0, "y": 1.5, "z": 1 }));
    let part = dir.join("deco.part");
    c.call("creator_save", json!({ "path": part }));
    let before = c.call("creator_list", json!({}))["components"].clone();
    c.call("creator_new", json!({}));
    let after = c.call("creator_open", json!({ "path": part }))["components"].clone();
    assert_eq!(before, after, "the .part comes back as it was");
    c.call("creator_add_stud", json!({ "face": "left", "x": -1, "y": 1.5, "z": 0 }));
    c.call("creator_export", json!({ "file": "cr-deco", "overwrite": true }));
    assert!(part_text(&c, "cr-deco").contains("0x2"), "the decal's colours are in the part");

    // A model of two custom pieces joined, plus a standard brick; saved as .io.
    c.call("creator_new", json!({}));
    c.call("creator_add_brick", json!({ "w": 2, "d": 2, "h_plates": 3, "color": 4 }));
    c.call("creator_export", json!({ "file": "cr-base", "overwrite": true }));
    c.call("new_model", json!({}));
    let base = c.call("place_part", json!({ "part": "cr-base.dat", "color": 4, "x": 0, "y": 0, "z": 0 }))["index"].as_u64().unwrap();
    let deco = c.call("place_part", json!({ "part": "cr-deco.dat", "color": 15, "x": 0, "y": 3, "z": 0 }))["index"].as_u64().unwrap();
    c.call("place_part", json!({ "part": "3003", "color": 1, "x": 0, "y": 6, "z": 0 }));
    let w0 = warnings(&mut c);
    assert!(w0.is_empty(), "{w0:?}");
    let conns0 = c.call("list_connectors", json!({ "index": deco }))["connectors"].clone();
    let io = dir.join("custom.io");
    c.call("save_model", json!({ "path": io }));
    drop(c);

    // Opened by a fresh BrickCraft with an empty data folder: the pieces travel in the file.
    let dir2 = data_dir("cr-files-open");
    let mut d = start(&dir2);
    d.call("open_model", json!({ "path": io }));
    let parts = d.call("list_parts", json!({}))["parts"].as_array().unwrap().clone();
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().all(|p| p["description"].as_str().is_some_and(|s| !s.is_empty())), "{parts:?}");
    let conns1 = d.call("list_connectors", json!({ "index": deco }))["connectors"].clone();
    assert_eq!(conns0, conns1, "the same connectors after reopening");
    assert_eq!(warnings(&mut d), w0);
    let _ = base;
}

#[test]
fn a_part_opened_in_the_creator_and_optimised_for_printing_keeps_its_connections() {
    let dir = data_dir("cr-print");
    let mut c = start(&dir);
    // A Technic liftarm and a Technic brick: holes of both kinds, studs and anti-studs.
    for (part, name) in [("32524", "print-liftarm"), ("3701", "print-technic-brick")] {
        c.call("new_model", json!({}));
        let p = c.call("place_part", json!({ "part": part, "color": 71, "x": 0, "y": 0, "z": 0 }))["index"].as_u64().unwrap();
        let before = c.call("list_connectors", json!({ "index": p }))["connectors"].as_array().unwrap().clone();
        let opened = c.call("creator_open_part", json!({ "index": p }));
        assert_eq!(opened["components"].as_array().unwrap().len(), 1, "the part as one component: {opened}");
        c.call("creator_optimize_print", json!({}));
        let comps = c.call("creator_list", json!({}))["components"].as_array().unwrap().clone();
        assert!(comps.iter().any(|x| x["component"] == "Brick"), "a plain block replaces the detailed shape: {comps:?}");
        let (_, after) = place(&mut c, name, 71);
        // Every hole is still a hole: each original hole's line has a new hole on it (libraries
        // mark some holes more than once, so counts can differ).
        let on_line = |p: [f64; 3], q: &Value| {
            let (o, ax) = (v3(&q["pos"]), v3(&q["axis"]));
            let d = [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
            let t = d[0] * ax[0] + d[1] * ax[1] + d[2] * ax[2];
            (0..3).map(|k| (d[k] - ax[k] * t).powi(2)).sum::<f64>().sqrt() < 1.0
        };
        for kind in ["PinHole", "AxleHole"] {
            for h in of(&before, kind) {
                assert!(of(&after, kind).iter().any(|n| on_line(v3(&h["pos"]), n)), "{part}: the {kind} at {} is kept", h["pos"]);
            }
            assert_eq!(of(&after, kind).is_empty(), of(&before, kind).is_empty(), "{part}: {kind}s");
        }
        for kind in ["Stud", "AntiStud"] {
            assert_eq!(of(&after, kind).len(), of(&before, kind).len(), "{part}: {kind}s kept");
        }
    }
}

#[test]
fn optimising_keeps_half_depth_holes_blind() {
    let dir = data_dir("cr-half");
    let mut c = start(&dir);
    // A 3-stud-wide block with a blind Technic hole on each side, the solid middle between them.
    c.call("creator_new", json!({}));
    c.call("creator_add_brick", json!({ "w": 3, "d": 2, "h_plates": 3, "color": 71 }));
    c.call("creator_cut_hole", json!({ "kind": "techpin", "face": "left", "x": -1.5, "y": 1.5, "z": 0 }));
    c.call("creator_cut_hole", json!({ "kind": "techpin", "face": "right", "x": 1.5, "y": 1.5, "z": 0 }));
    let (p, before) = place(&mut c, "cr-half-src", 71);
    assert_eq!(of(&before, "PinHole").len(), 2, "two blind holes, one open end each: {before:?}");
    c.call("creator_open_part", json!({ "index": p }));
    c.call("creator_optimize_print", json!({}));
    let holes: Vec<Value> = c.call("creator_list", json!({}))["components"].as_array().unwrap().iter().filter(|x| x["kind"].as_str().is_some_and(|k| k.starts_with("Hole"))).cloned().collect();
    assert_eq!(holes.len(), 2, "still two holes, not one through hole: {holes:?}");
    for h in &holes {
        assert!(h["size"]["w_studs"].as_f64().unwrap() < 1.5, "each stays blind (about 1.2 studs deep), not 3 studs through: {h}");
    }
    let (_, after) = place(&mut c, "cr-half-print", 71);
    assert_eq!(of(&after, "PinHole").len(), 2, "{after:?}");
}
