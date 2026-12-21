//! Saving an .io (shared by the editor and `--roundtrip`), and the headless
//! open-and-resave check: `--roundtrip <file or folder>...`.

use crate::iofile::{IoFile, LDRAW_ENTRIES};
use crate::ldraw::{collect_instances, Document, Library, Line};
use crate::render::{build_mesh, Look};
use crate::export;
use std::path::{Path, PathBuf};

/// `--check <model>`: print the connectivity / collision warnings for a model without a
/// window. Reads only; the model file is never written.
pub fn check_model(path: &Path, lib: &mut Library) -> Result<Vec<crate::ldraw::Warning>, String> {
    let doc = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("io")) {
        let io = IoFile::read(path)?;
        lib.set_custom(io.custom_parts());
        Document::parse(io.get(io.primary_ldraw().ok_or("no model inside")?).unwrap())
    } else {
        Document::parse(&std::fs::read(path).map_err(|e| e.to_string())?)
    };
    let sm = doc.submodels()[0].clone();
    let inst = collect_instances(&doc, &sm);
    let w = crate::ldraw::analyse(lib, &inst);
    let count = |k: &str| w.iter().filter(|x| x.kind == k).count();
    println!(
        "{}: {} parts, {} Not connected, {} Collision, {} Missing part",
        path.display(),
        inst.len(),
        count("Not connected"),
        count("Collision"),
        count("Missing part")
    );
    for x in &w {
        let names: Vec<String> = x.lines.iter().filter_map(|l| inst.iter().find(|i| i.line == *l)).map(|i| format!("{} @{:?}", i.name, i.m.w_axis.truncate())).collect();
        println!("  {}: {} [{}]", x.kind, x.text, names.join(" | "));
    }
    Ok(w)
}

/// `--compare-collisions <model>...`: how often BrickCraft's own shape test agrees with Studio's
/// collider boxes on the part pairs of real models (as placed and nudged). Returns
/// (agreeing, judged).
pub fn compare_collisions(paths: &[PathBuf], lib: &mut Library) -> (usize, usize) {
    use std::collections::HashMap;
    let (mut agree, mut total) = (0, 0);
    let mut by_depth = vec![0usize; crate::ldraw::DEPTHS.len()];
    let mut alarms = vec![0usize; crate::ldraw::DEPTHS.len()];
    let mut misses = vec![0usize; crate::ldraw::DEPTHS.len()];
    let mut studio_hits = 0usize;
    let mut placed = (0usize, 0usize);
    // (studio, own) disagreements per part pair.
    let mut wrong: HashMap<(String, String, bool), usize> = HashMap::new();
    for path in paths {
        let doc = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("io")) {
            let Ok(io) = IoFile::read(path) else { continue };
            lib.set_custom(io.custom_parts());
            let Some(name) = io.primary_ldraw() else { continue };
            Document::parse(io.get(name).unwrap())
        } else {
            let Ok(b) = std::fs::read(path) else { continue };
            Document::parse(&b)
        };
        let sm = doc.submodels()[0].clone();
        let inst = collect_instances(&doc, &sm);
        let v = crate::ldraw::compare_verdicts(lib, &inst);
        let ok = v.iter().filter(|x| x.studio == x.own).count();
        println!("{}: {ok} of {} agree", path.display(), v.len());
        agree += ok;
        studio_hits += v.iter().filter(|x| x.studio).count();
        placed.0 += v.iter().filter(|x| x.as_placed && x.studio == x.own).count();
        placed.1 += v.iter().filter(|x| x.as_placed).count();
        for (k, n) in by_depth.iter_mut().enumerate() {
            *n += v.iter().filter(|x| x.own_at[k] == x.studio).count();
            alarms[k] += v.iter().filter(|x| x.own_at[k] && !x.studio).count();
            misses[k] += v.iter().filter(|x| !x.own_at[k] && x.studio).count();
        }
        total += v.len();
        for x in v.iter().filter(|x| x.studio != x.own) {
            let (p, q) = if x.parts.0 <= x.parts.1 { x.parts.clone() } else { (x.parts.1.clone(), x.parts.0.clone()) };
            *wrong.entry((p, q, x.studio)).or_default() += 1;
        }
    }
    let mut w: Vec<_> = wrong.into_iter().collect();
    w.sort_by(|a, b| b.1.cmp(&a.1));
    for ((p, q, studio), n) in w.iter().take(25) {
        println!("  {n:4}x {p} + {q}: Studio says {}, BrickCraft says {}", if *studio { "collision" } else { "fine" }, if *studio { "fine" } else { "collision" });
    }
    for (k, d) in crate::ldraw::DEPTHS.iter().enumerate() {
        println!("  depth {d}: {} agree ({:.1}%), {} false alarms, {} missed", by_depth[k], 100.0 * by_depth[k] as f64 / total.max(1) as f64, alarms[k], misses[k]);
    }
    println!("Studio calls {studio_hits} of {total} placements a collision (judging by body boxes alone would agree {:.1}%)", 100.0 * studio_hits as f64 / total.max(1) as f64);
    println!("As the models have them: {} of {} agree", placed.0, placed.1);
    println!("{agree} of {total} placements agree ({:.1}%)", 100.0 * agree as f64 / total.max(1) as f64);
    (agree, total)
}

/// The container to write for `doc`: entries we don't regenerate stay as they were; the
/// model, thumbnail and part count are only refreshed when the model really changed.
pub fn io_for_save(lib: &mut Library, doc: &Document, io: Option<IoFile>, encrypted: Option<bool>) -> IoFile {
    let mut io = io.unwrap_or_default();
    if let Some(e) = encrypted {
        io.encrypted = e;
    }
    let ldr = doc.serialize();
    if io.needs_update(&ldr) {
        let sm = doc.submodels()[0].clone();
        let items: Vec<_> = collect_instances(doc, &sm).into_iter().map(|i| (i, Look::Normal)).collect();
        let mesh = build_mesh(lib, &items, true);
        let thumb = export::png_bytes(&export::raster(&mesh, 256, 256, export::VIEW_YAW, export::VIEW_PITCH, [255, 255, 255]));
        io.update_model(&ldr, items.len(), Some(thumb));
        // Flexible parts (cables, hoses, bands) travel inside the file as custom parts too.
        let used: Vec<String> = doc.lines.iter().filter_map(|l| if let Line::Part(p) = l { Some(p.name.clone()) } else { None }).filter(|n| crate::flex::is_flex(n)).collect();
        for n in used {
            let entry = format!("CustomParts/parts/{n}");
            if io.get(&entry).is_none() {
                if let Some(bytes) = lib.custom.get(&n.to_lowercase()).or_else(|| lib.custom.get(&n)).cloned() {
                    io.entries.push((entry, bytes));
                }
            }
        }
        // Parts made in the Brick Creator travel inside the file, like Studio's custom parts.
        if let Some(root) = lib.designer_root.clone() {
            let names = doc.lines.iter().filter_map(|l| if let Line::Part(p) = l { Some(p.name.clone()) } else { None });
            for (n, bytes) in crate::designer::designer_files_for(&root, names) {
                let entry = format!("CustomParts/parts/{n}");
                if io.get(&entry).is_none() {
                    io.entries.push((entry, bytes));
                    // Studio's connection and collider files for it, as PartDesigner writes them.
                    let stem = n.trim_end_matches(".dat");
                    for (sub, ext) in crate::designer::STUDIO_SIDE_FILES {
                        let side = format!("CustomParts/{sub}/{stem}.{ext}");
                        if io.get(&side).is_none() {
                            io.entries.push((side, Vec::new()));
                        }
                    }
                }
            }
        }
    }
    io
}

fn models_in(p: &Path, out: &mut Vec<PathBuf>) {
    if p.is_dir() {
        if let Ok(rd) = std::fs::read_dir(p) {
            let mut v: Vec<_> = rd.flatten().map(|e| e.path()).collect();
            v.sort();
            for e in v {
                models_in(&e, out);
            }
        }
    } else if p.extension().is_some_and(|e| ["io", "ldr", "mpd"].iter().any(|x| e.eq_ignore_ascii_case(x))) {
        out.push(p.to_path_buf());
    }
}

/// Part lines (`1 ...`) the parser could not read as parts; they are still kept verbatim.
fn unreadable_parts(doc: &Document) -> usize {
    doc.lines.iter().filter(|l| matches!(l, Line::Raw(r) if r.split_whitespace().next() == Some("1"))).count()
}

/// Open, save without edits to a temporary copy, reopen, compare. The original is never written.
pub fn check_file(path: &Path, tmp_dir: &Path) -> Result<String, String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let tmp = tmp_dir.join(format!("resaved.{ext}"));
    if ext != "io" {
        let orig = std::fs::read(path).map_err(|e| format!("cannot read: {e}"))?;
        let doc = Document::parse(&orig);
        std::fs::write(&tmp, doc.serialize()).map_err(|e| e.to_string())?;
        let again = std::fs::read(&tmp).map_err(|e| e.to_string())?;
        if again != orig {
            return Err("re-saved file differs from the original".into());
        }
        let parts = doc.lines.iter().filter(|l| matches!(l, Line::Part(_))).count();
        return Ok(format!("{parts} parts, byte-identical ({} unreadable part lines kept as-is)", unreadable_parts(&doc)));
    }
    let io = IoFile::read(path)?;
    let primary = io.primary_ldraw().ok_or("no model.ldr / model2.ldr / modelv2.ldr inside")?.to_string();
    let doc = Document::parse(io.get(&primary).unwrap());
    // Every LDraw entry must survive parse + serialize exactly, not only the one we edit.
    for n in LDRAW_ENTRIES {
        if let Some(b) = io.get(n) {
            if Document::parse(b).serialize() != b {
                return Err(format!("{n} does not round-trip exactly through the LDraw parser"));
            }
        }
    }
    if io.needs_update(&doc.serialize()) {
        return Err("an unedited save would rewrite the model".into());
    }
    // The instruction layout reads into a tree that writes back exactly.
    let mut layout = String::from("no instruction layout");
    if let Some(b) = io.get("model.ins") {
        let text = std::str::from_utf8(b).map_err(|_| "model.ins is not UTF-8".to_string())?;
        let x = crate::xml::Doc::parse(text).map_err(|e| format!("model.ins does not read: {e}"))?;
        if x.write() != text {
            return Err("model.ins does not write back exactly".into());
        }
        layout = format!("layout of {} pages reads and writes back exactly", x.root.child("Pages").map(|p| p.elements().count()).unwrap_or(0));
    }
    let mut lib = Library::new(None);
    lib.set_custom(io.custom_parts());
    let saved = io_for_save(&mut lib, &doc, Some(io.clone()), None);
    saved.write(&tmp)?;
    let back = IoFile::read(&tmp).map_err(|e| format!("re-saved file does not reopen: {e}"))?;
    if back.encrypted != io.encrypted {
        return Err(format!("password protection changed ({} -> {})", io.encrypted, back.encrypted));
    }
    let names = |f: &IoFile| f.entries.iter().map(|e| e.0.clone()).collect::<Vec<_>>();
    if names(&back) != names(&io) {
        return Err(format!("entry list changed: {:?} -> {:?}", names(&io), names(&back)));
    }
    let changed: Vec<&str> = io.entries.iter().zip(&back.entries).filter(|(a, b)| a.1 != b.1).map(|(a, _)| a.0.as_str()).collect();
    if !changed.is_empty() {
        return Err(format!("entries changed: {}", changed.join(", ")));
    }
    let reopened = Document::parse(back.get(&primary).unwrap());
    if reopened.serialize() != doc.serialize() {
        return Err("reopened model differs".into());
    }
    let parts = doc.lines.iter().filter(|l| matches!(l, Line::Part(_))).count();
    let custom = io.entries.iter().filter(|e| e.0.to_lowercase().starts_with("customparts/") && !e.0.ends_with('/')).count();
    Ok(format!(
        "{} entries byte-identical, {}, model from {primary}, {parts} parts, {custom} custom-part files, {} unreadable part lines kept as-is, {layout}",
        io.entries.len(),
        if io.encrypted { "password-protected" } else { "plain zip" },
        unreadable_parts(&doc)
    ))
}

/// Runs the check on every model under `targets`; prints one line per file. Returns failures.
pub fn run(targets: &[String]) -> usize {
    let mut files = Vec::new();
    for t in targets {
        models_in(Path::new(t), &mut files);
    }
    let tmp_dir = std::env::temp_dir().join(format!("openbrick-roundtrip-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let mut failed = 0;
    for f in &files {
        match check_file(f, &tmp_dir) {
            Ok(d) => println!("PASS  {}  —  {d}", f.display()),
            Err(e) => {
                failed += 1;
                println!("FAIL  {}  —  {e}", f.display());
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp_dir);
    println!("{} files checked, {} passed, {failed} failed", files.len(), files.len() - failed);
    failed
}
