//! `--measure-mechanics [mechanics.json]`: measure what the build actually does and compare it
//! with the mechanics sheet. Every measurement drives the window-free editor the way a person
//! or an AI assistant would (placing parts, the Connect tool, the arrow-key move, undo, saving,
//! exporting) through the same MCP tool calls, and reads the result back from the model or the
//! written file. Values that need the window (camera, key bindings, timings) are listed as not
//! measured. Each measured row of the sheet gets `observed` and `measured_by`; a measured value
//! that matches loses its `estimated` mark. Exit code 1 when any measurement disagrees.

use crate::editor::Editor;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn call(ed: &mut Editor, name: &str, args: Value) -> Result<Value, String> {
    let r = crate::mcp::tool_call(ed, &json!({ "name": name, "arguments": args }));
    let text = r["content"][0]["text"].as_str().unwrap_or("").to_string();
    if r["isError"] == json!(true) {
        return Err(format!("{name}: {text}"));
    }
    Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

/// Position (LDraw, LDU) of the k-th part of the model.
fn pos(ed: &Editor, k: usize) -> glam::Vec3 {
    ed.instances[k].m.w_axis.truncate()
}

fn fresh(ed: &mut Editor) -> Result<(), String> {
    call(ed, "new_model", json!({ "title": "measure" })).map(|_| ())
}

/// Places a part; returns its index for the other tools (its line in the model).
fn place(ed: &mut Editor, part: &str, x: f32, y: f32, z: f32) -> Result<usize, String> {
    let r = call(ed, "place_part", json!({ "part": part, "x": x, "y": y, "z": z, "units": "ldu" }))?;
    r["index"].as_u64().map(|v| v as usize).ok_or("place_part gave no index".into())
}

/// The first connector of `kind` on part `index`.
fn connector(ed: &mut Editor, index: usize, kind: &str) -> Result<usize, String> {
    let c = call(ed, "list_connectors", json!({ "index": index }))?;
    c["connectors"].as_array().into_iter().flatten().find(|r| r["kind"] == kind).and_then(|r| r["connector"].as_u64()).map(|v| v as usize).ok_or(format!("part {index} has no {kind}"))
}

/// Snaps a second copy of `part` onto the first with the Connect tool; returns how far up it went.
fn stacked_height(ed: &mut Editor, part: &str) -> Result<f32, String> {
    fresh(ed)?;
    let a = place(ed, part, 0.0, 0.0, 0.0)?;
    let b = place(ed, part, 200.0, 0.0, 0.0)?;
    let (from, to) = (connector(ed, b, "AntiStud")?, connector(ed, a, "Stud")?);
    call(ed, "connect", json!({ "index": b, "from": from, "onto": a, "to": to }))?;
    Ok(pos(ed, 0).y - pos(ed, 1).y)
}

/// Warnings of `kind` the model check reports now.
fn warnings(ed: &mut Editor, kind: &str) -> Result<usize, String> {
    let w = call(ed, "check_model", json!({}))?;
    let text = w.to_string().to_lowercase();
    Ok(text.matches(kind).count())
}

/// The largest offset (0.05 LDU steps up to `max`) for which `ok(offset)` still holds.
fn threshold(max: f32, mut ok: impl FnMut(f32) -> Result<bool, String>) -> Result<f32, String> {
    let mut best = 0.0;
    let mut o = 0.0;
    while o <= max + 1e-4 {
        if ok(o)? {
            best = o;
        } else {
            break;
        }
        o += 0.05;
    }
    Ok((best * 100.0f32).round() / 100.0)
}

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("brickcraft-measure-{}-{name}", std::process::id()))
}

/// Copies the lists of parts libraries (`scan_library`) from one settings folder to another.
/// They hold the dates of the library they were made from, so an old one is never used.
fn copy_lists(from: &Path, to: &Path) {
    for f in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let name = f.file_name();
        if name.to_string_lossy().starts_with("parts-index") {
            let _ = std::fs::copy(f.path(), to.join(name));
        }
    }
}

/// Moves this run to a new settings folder, so the person's settings, recent parts and Brick Creator
/// folder stay as they are. The lists of parts come along: making one reads every file of the library.
/// Gives the new folder, and the one a script set (it gets the lists made here).
fn own_folder(name: &str) -> (PathBuf, Option<PathBuf>) {
    let (tmp, script) = (temp(name), crate::data_dir());
    let _ = std::fs::create_dir_all(&tmp);
    if let Some(d) = crate::settings_path().as_deref().and_then(Path::parent) {
        copy_lists(d, &tmp);
    }
    // SAFETY: set before any other thread starts.
    unsafe { std::env::set_var("BRICKCRAFT_DATA_DIR", &tmp) };
    (tmp, script)
}

fn zip_entry(path: &Path, name: &str, password: Option<&[u8]>) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::fs::File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut f = match password {
        Some(p) => z.by_name_decrypt(name, p).map_err(|e| e.to_string())?,
        None => z.by_name(name).map_err(|e| e.to_string())?,
    };
    let mut out = Vec::new();
    f.read_to_end(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// x extent of an STL file (binary or text), in the file's units.
fn stl_width(b: &[u8]) -> Option<f32> {
    let mut xs: Vec<f32> = Vec::new();
    if b.starts_with(b"solid") && b.windows(6).any(|w| w == b"vertex") {
        for l in String::from_utf8_lossy(b).lines() {
            if let Some(r) = l.trim().strip_prefix("vertex") {
                xs.push(r.split_whitespace().next()?.parse().ok()?);
            }
        }
    } else {
        let n = u32::from_le_bytes(b.get(80..84)?.try_into().ok()?) as usize;
        for t in 0..n {
            for v in 0..3 {
                let at = 84 + t * 50 + 12 + v * 12;
                xs.push(f32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
            }
        }
    }
    let (lo, hi) = xs.iter().fold((f32::MAX, f32::MIN), |(a, z), x| (a.min(*x), z.max(*x)));
    (hi > lo).then_some(hi - lo)
}

/// Every measurement: (sheet name, observed value, how).
fn measurements(ed: &mut Editor) -> Vec<(&'static str, Result<Value, String>, &'static str)> {
    let mut out: Vec<(&'static str, Result<Value, String>, &'static str)> = Vec::new();

    out.push(("stud pitch", (|| {
        fresh(ed)?;
        let a = place(ed, "3001", 0.0, 0.0, 0.0)?;
        let c = call(ed, "list_connectors", json!({ "index": a }))?;
        let studs: Vec<[f64; 3]> = c["connectors"].as_array().into_iter().flatten().filter(|r| r["kind"] == "Stud").filter_map(|r| serde_json::from_value(r["pos"].clone()).ok()).collect();
        let mut best = f64::MAX;
        for a in &studs {
            for b in &studs {
                let d = ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
                if d > 0.5 {
                    best = best.min(d);
                }
            }
        }
        Ok(json!(best.round()))
    })(), "the studs list_connectors finds on a placed 3001, nearest pair"));

    out.push(("brick height", stacked_height(ed, "3001").map(|h| json!(h.round())), "Connect tool: a 3001's anti-stud onto another 3001's stud, rise measured"));
    out.push(("plate height", stacked_height(ed, "3024").map(|h| json!(h.round())), "Connect tool: a 3024's anti-stud onto another 3024's stud, rise measured"));

    out.push(("stud match tolerance", threshold(3.0, |o| {
        fresh(ed)?;
        place(ed, "3001", 0.0, 0.0, 0.0)?;
        place(ed, "3001", o, 24.0, 0.0)?;
        Ok(warnings(ed, "not connected")? == 0)
    }).map(|v| json!(v)), "a 3001 on a 3001 shifted sideways in 0.05 LDU steps: largest shift the model check still calls connected"));

    out.push(("collision tolerance", threshold(4.0, |o| {
        fresh(ed)?;
        place(ed, "3001", 0.0, 0.0, 0.0)?;
        place(ed, "3001", 80.0 - o, 0.0, 0.0)?;
        Ok(warnings(ed, "collision")? == 0)
    }).map(|v| json!(v)), "two 3001s side by side pushed into each other in 0.05 LDU steps: largest overlap with no collision warning"));

    // The arrow keys and Page Up call Editor::move_selection with the chosen grid.
    for (name, g) in [("grid coarse", crate::tools::GridSize::Coarse), ("grid medium (default)", crate::tools::GridSize::Medium), ("grid medium plate", crate::tools::GridSize::MediumPlate), ("grid fine", crate::tools::GridSize::Fine)] {
        out.push((name, (|| {
            fresh(ed)?;
            place(ed, "3001", 0.0, 0.0, 0.0)?;
            ed.tools.grid_on = true;
            ed.tools.grid = g;
            call(ed, "select", json!({ "mode": "all" }))?;
            let a = pos(ed, 0);
            ed.move_selection(1, 0, 0, false);
            let b = pos(ed, 0);
            ed.move_selection(0, 0, 1, false);
            let c = pos(ed, 0);
            let fmt = |v: f32| if v.fract() == 0.0 { format!("{}", v as i32) } else { format!("{v}") };
            Ok(json!(format!("{} / {}", fmt((b - a).length()), fmt((c - b).length()))))
        })(), "arrow key then Page Up (Editor::move_selection) on a placed part, distance moved"));
    }
    ed.tools.grid = crate::tools::GridSize::Medium;

    out.push(("undo levels", (|| {
        fresh(ed)?;
        place(ed, "3001", 0.0, 0.0, 0.0)?;
        call(ed, "select", json!({ "mode": "all" }))?;
        for _ in 0..260 {
            call(ed, "move_selection", json!({ "dx": 20, "units": "ldu" }))?;
        }
        let mut n = 0;
        while !ed.undo.is_empty() && n < 1000 {
            call(ed, "undo", json!({}))?;
            n += 1;
        }
        Ok(json!(n))
    })(), "260 moves, then undo until nothing is left, counted"));

    out.push(("new .info content", (|| {
        fresh(ed)?;
        place(ed, "3001", 0.0, 0.0, 0.0)?;
        place(ed, "3001", 0.0, 24.0, 0.0)?;
        let p = temp("info.io");
        call(ed, "save_model", json!({ "path": p.to_string_lossy() }))?;
        let info = zip_entry(&p, ".info", Some(b"soho0909")).or_else(|_| zip_entry(&p, ".info", None));
        let _ = std::fs::remove_file(&p);
        let v: Value = serde_json::from_slice(&info?).map_err(|e| e.to_string())?;
        Ok(json!(format!("{{\"version\":{},\"total_parts\":N}}", v["version"]).replace("N}", if v["total_parts"] == json!(2) { "N}" } else { "?}" })))
    })(), "a 2-part model saved as .io, its .info entry read back (total_parts must be 2)"));

    out.push(("legacy .io password", (|| {
        // An old Studio file: model.ldr inside a zip locked with the legacy password.
        let p = temp("legacy.io");
        let ldr = b"0 FILE model.ldr\r\n0 legacy\r\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\r\n".to_vec();
        std::fs::write(&p, crate::iofile::write_zip(&[("model.ldr".into(), ldr)], Some(b"soho0909"))).map_err(|e| e.to_string())?;
        // Checked with the zip crate too: locked without the password, readable with it.
        if zip_entry(&p, "model.ldr", None).is_ok() || zip_entry(&p, "model.ldr", Some(b"soho0909")).is_err() {
            return Err("the test file is not locked with the password".into());
        }
        let opened = call(ed, "open_model", json!({ "path": p.to_string_lossy() }));
        let _ = std::fs::remove_file(&p);
        opened?;
        if ed.instances.len() != 1 {
            return Err(format!("the locked file opened with {} parts instead of 1", ed.instances.len()));
        }
        Ok(json!("soho0909"))
    })(), "a .io whose model.ldr is locked with that password (PKWARE, checked with the zip crate) opens with its one part"));

    out.push(("keep untouched .io entries byte-for-byte", (|| {
        fresh(ed)?;
        place(ed, "3001", 0.0, 0.0, 0.0)?;
        let (a, b) = (temp("rt1.io"), temp("rt2.io"));
        call(ed, "save_model", json!({ "path": a.to_string_lossy() }))?;
        call(ed, "open_model", json!({ "path": a.to_string_lossy() }))?;
        call(ed, "save_model", json!({ "path": b.to_string_lossy() }))?;
        let same = zip_entry(&a, "model.ldr", None).ok() == zip_entry(&b, "model.ldr", None).ok();
        let _ = (std::fs::remove_file(&a), std::fs::remove_file(&b));
        Ok(json!(same))
    })(), "saved .io reopened and saved unedited, model.ldr compared"));

    out.push(("pdf page size", (|| {
        fresh(ed)?;
        place(ed, "3001", 0.0, 0.0, 0.0)?;
        let p = temp("i.pdf");
        call(ed, "export", json!({ "format": "pdf", "path": p.to_string_lossy() }))?;
        let b = std::fs::read(&p).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&p);
        let t = String::from_utf8_lossy(&b);
        let at = t.find("/MediaBox").ok_or("no MediaBox in the PDF")?;
        let nums: Vec<f32> = t[at..].split(['[', ']']).nth(1).unwrap_or("").split_whitespace().filter_map(|n| n.parse().ok()).collect();
        if nums.len() != 4 {
            return Err("unreadable MediaBox".into());
        }
        Ok(json!(format!("{}x{} pt", (nums[2] - nums[0]).round(), (nums[3] - nums[1]).round())))
    })(), "exported instructions PDF, first page's MediaBox"));

    for (name, ty) in [("drawn brick height", "brick"), ("drawn plate height", "plate"), ("drawn tile height", "tile")] {
        out.push((name, (|| {
            call(ed, "creator_new", json!({}))?;
            let r = call(ed, "creator_add_brick", json!({ "w": 2, "d": 2, "type": ty }))?;
            let h = r["size"]["h_plates"].as_f64().ok_or("no size in the answer")?;
            Ok(json!(h * 8.0))
        })(), "Brick Creator: a 2 x 2 drawn with only its type given, height read back (plates x 8 LDU)"));
    }

    out.push(("mm per LDU", (|| {
        fresh(ed)?;
        place(ed, "3001", 0.0, 0.0, 0.0)?;
        let p = temp("b.stl");
        call(ed, "export", json!({ "format": "stl", "path": p.to_string_lossy() }))?;
        let b = std::fs::read(&p).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&p);
        let w = stl_width(&b).ok_or("unreadable STL")?;
        Ok(json!(((w as f64 / 80.0) * 1000.0).round() / 1000.0))
    })(), "a 3001 (80 LDU long) exported as STL, its length in the file / 80"));

    out
}

/// One connection test: part `b` is snapped by its connector of kind `kb` onto `a`'s connector
/// of kind `ka` with the Connect tool, then the model check must find them joined and not
/// colliding.
struct Case {
    label: &'static str,
    a: &'static str,
    ka: &'static str,
    b: &'static str,
    kb: &'static str,
}

const CASES: &[Case] = &[
    Case { label: "brick on brick", a: "3001", ka: "Stud", b: "3001", kb: "AntiStud" },
    Case { label: "plate on brick", a: "3001", ka: "Stud", b: "3024", kb: "AntiStud" },
    Case { label: "tile on plate", a: "3020", ka: "Stud", b: "3070b", kb: "AntiStud" },
    Case { label: "round plate on plate", a: "3020", ka: "Stud", b: "4073", kb: "AntiStud" },
    Case { label: "round brick on plate", a: "3020", ka: "Stud", b: "3062b", kb: "AntiStud" },
    Case { label: "jumper on plate", a: "3020", ka: "Stud", b: "3794b", kb: "AntiStud" },
    Case { label: "slope on brick", a: "3001", ka: "Stud", b: "3039", kb: "AntiStud" },
    Case { label: "technic brick on brick", a: "3001", ka: "Stud", b: "3700", kb: "AntiStud" },
    Case { label: "brick under plate", a: "3020", ka: "AntiStud", b: "3003", kb: "Stud" },
    Case { label: "pin in beam", a: "32524", ka: "PinHole", b: "2780", kb: "Pin" },
    Case { label: "long pin in beam", a: "32524", ka: "PinHole", b: "6558", kb: "Pin" },
    Case { label: "pin in technic brick", a: "3700", ka: "PinHole", b: "2780", kb: "Pin" },
    Case { label: "axle in beam", a: "32524", ka: "PinHole", b: "3706", kb: "Axle" },
    Case { label: "axle in cross block", a: "6536", ka: "AxleHole", b: "3706", kb: "Axle" },
    Case { label: "axle in 24 tooth gear", a: "3648b", ka: "AxleHole", b: "3706", kb: "Axle" },
    Case { label: "bush on axle", a: "3706", ka: "Axle", b: "3713", kb: "AxleHole" },
    Case { label: "axle pin in beam", a: "32524", ka: "PinHole", b: "3749", kb: "Pin" },
    Case { label: "bar in clip", a: "61252", ka: "Clip", b: "30374", kb: "Bar" },
    Case { label: "bar in pin hole", a: "32524", ka: "PinHole", b: "30374", kb: "Bar" },
    Case { label: "minifig hand on arm", a: "3818", ka: "Joint(6, 8)", b: "3820", kb: "Joint(6, 9)" },
    Case { label: "hinge plates", a: "2429", ka: "Joint(6, 60)", b: "2430", kb: "Joint(6, 61)" },
    Case { label: "turntable", a: "3680", ka: "Joint(6, 70)", b: "3679", kb: "Joint(6, 71)" },
    Case { label: "click hinge", a: "44301", ka: "Joint(6, 27)", b: "44302", kb: "Joint(6, 26)" },
    Case { label: "ball in socket", a: "39370", ka: "Joint(1, 22)", b: "52629", kb: "Joint(1, 23)" },
    Case { label: "tyre on rim", a: "56145", ka: "Rim", b: "44309", kb: "Tyre" },
    Case { label: "tyre with offset centre", a: "55982", ka: "Rim", b: "56891", kb: "Tyre" },
    Case { label: "tyre on stepped rim", a: "6595", ka: "Rim", b: "6594", kb: "Tyre" },
    Case { label: "rim in tyre", a: "4084", ka: "Tyre", b: "4624", kb: "Rim" },
];

/// `--test-connections`: every case above, plus two that must be flagged (a brick pushed into
/// another, a brick off to the side). Prints one line per case; exit code 1 when any fails.
pub fn test_connections() -> i32 {
    let (tmp, script) = own_folder("conn-data");
    let mut ed = Editor::headless();
    ed.ensure_catalogue(true);
    if let Some(d) = &script {
        copy_lists(&tmp, d);
    }
    let mut failed = 0;
    for c in CASES {
        let r = (|| -> Result<String, String> {
            fresh(&mut ed)?;
            let a = place(&mut ed, c.a, 0.0, 0.0, 0.0)?;
            let b = place(&mut ed, c.b, 200.0, 0.0, 0.0)?;
            let (to, from) = (connector(&mut ed, a, c.ka)?, connector(&mut ed, b, c.kb)?);
            call(&mut ed, "connect", json!({ "index": b, "from": from, "onto": a, "to": to }))?;
            let (loose, hit) = (warnings(&mut ed, "not connected")?, warnings(&mut ed, "collision")?);
            if loose > 0 || hit > 0 {
                return Err(format!("after Connect: {loose} not connected, {hit} collision warning(s)"));
            }
            Ok("joined, no collision".into())
        })();
        match r {
            Ok(m) => println!("OK    {:<24} {} + {}: {m}", c.label, c.a, c.b),
            Err(e) => {
                failed += 1;
                println!("FAIL  {:<24} {} + {}: {e}", c.label, c.a, c.b);
            }
        }
    }
    // Wrong on purpose: they must be reported.
    let checks: [(&str, f32, f32, &str); 2] = [("brick pushed into a brick", 40.0, 0.0, "collision"), ("brick off to the side", 200.0, 0.0, "not connected")];
    for (label, x, y, want) in checks {
        let r = (|| -> Result<usize, String> {
            fresh(&mut ed)?;
            place(&mut ed, "3001", 0.0, 0.0, 0.0)?;
            place(&mut ed, "3001", x, y, 0.0)?;
            warnings(&mut ed, want)
        })();
        match r {
            Ok(n) if n > 0 => println!("OK    {label:<24} reported as {want}"),
            other => {
                failed += 1;
                println!("FAIL  {label:<24} not reported as {want} ({other:?})");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    println!("{} cases, {failed} failed", CASES.len() + checks.len());
    if failed > 0 { 1 } else { 0 }
}

/// Values only the window shows (camera, keys, timings, looks) or that are design notes.
const NEEDS_WINDOW: &str = "needs the window (camera, mouse, keys or timing) or is a design note; checked by the window self-test or by hand, not by this run";

pub fn run(args: &[String]) -> i32 {
    let sheet = args.first().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("mechanics.json"));
    let (tmp, script) = own_folder("data");
    let mut ed = Editor::headless();
    ed.ensure_catalogue(true);
    if let Some(d) = &script {
        copy_lists(&tmp, d);
    }
    let found = measurements(&mut ed);
    let _ = std::fs::remove_dir_all(&tmp);

    let Ok(mut doc) = std::fs::read(&sheet).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string())) else {
        eprintln!("{}: can't read the mechanics sheet", sheet.display());
        return 2;
    };
    let mut bad = 0;
    let (mut measured, mut unmeasured) = (0, 0);
    for row in doc["values"].as_array_mut().into_iter().flatten() {
        let name = row["name"].as_str().unwrap_or("").to_string();
        let Some((_, got, how)) = found.iter().find(|f| f.0 == name) else {
            unmeasured += 1;
            row["measured_by"] = json!(NEEDS_WINDOW);
            row.as_object_mut().map(|o| o.remove("observed"));
            continue;
        };
        match got {
            Ok(v) => {
                let same = match (v.as_f64(), row["value"].as_f64()) {
                    (Some(a), Some(b)) => (a - b).abs() <= 0.051,
                    _ => v == &row["value"],
                };
                measured += 1;
                println!("{} {name}: sheet {} / measured {}", if same { "OK  " } else { "DIFF" }, row["value"], v);
                row["observed"] = v.clone();
                row["measured_by"] = json!(format!("brickcraft --measure-mechanics: {how}"));
                if same {
                    row.as_object_mut().map(|o| o.remove("estimated"));
                    if row.get("source").is_none() {
                        row["source"] = json!("measured in the running build (brickcraft --measure-mechanics)");
                    }
                } else {
                    bad += 1;
                }
            }
            Err(e) => {
                unmeasured += 1;
                println!("SKIP {name}: {e}");
                row["measured_by"] = json!(format!("not measured: {e}"));
                row.as_object_mut().map(|o| o.remove("observed"));
            }
        }
    }
    doc["measured"] = json!({ "by": "brickcraft --measure-mechanics", "version": env!("CARGO_PKG_VERSION"), "measured": measured, "matching": measured - bad, "not_measured": unmeasured });
    if let Err(e) = std::fs::write(&sheet, serde_json::to_string_pretty(&doc).unwrap_or_default() + "\n") {
        eprintln!("{}: {e}", sheet.display());
        return 2;
    }
    println!("{measured} measured, {} match, {bad} differ, {unmeasured} not measurable here", measured - bad);
    if bad > 0 { 1 } else { 0 }
}

#[cfg(test)]
mod tests {
    #[test]
    fn stl_width_reads_text_and_binary() {
        let t = b"solid a\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 32 0 0\nvertex 0 5 0\nendloop\nendfacet\nendsolid a\n";
        assert_eq!(super::stl_width(t), Some(32.0));
        let mut b = vec![0u8; 80];
        b.extend(1u32.to_le_bytes());
        b.extend([0u8; 12]);
        for x in [1.0f32, 9.0, 4.0] {
            for c in [x, 0.0, 0.0] {
                b.extend(c.to_le_bytes());
            }
        }
        b.extend([0u8; 2]);
        assert_eq!(super::stl_width(&b), Some(8.0));
    }
}
