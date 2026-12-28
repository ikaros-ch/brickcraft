//! Saving an .io, .ldr or .mpd and reading an .ldr or .mpd (shared by the editor and
//! `--roundtrip`), and the headless open-and-resave check: `--roundtrip <file or folder>...`.

use crate::designer::{own_files_for, STUDIO_SIDE_FILES};
use crate::iofile::{IoFile, LDRAW_ENTRIES};
use crate::ldraw::{collect_instances, norm_name, Document, Library, Line, Places};
use crate::render::{build_mesh, Look};
use crate::export;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Stands in every part file that `ldraw_for_save` writes after a model: the block is a part, not
/// a submodel. Other programs read it as a comment.
const PART_MARK: &str = "0 !BRICKCRAFT PART";

/// Starts the lines before it that hold Studio's connection (`CONN`) and collider (`COL`) files
/// for the part, in base64.
fn side_mark(ext: &str) -> String {
    format!("0 !BRICKCRAFT {} ", ext.to_uppercase())
}

/// The model as an .ldr or .mpd saved at `path`. Parts that other computers don't have (flexible
/// ones, custom ones, the Brick Creator's) follow the model as `0 FILE` blocks, the LDraw way;
/// a model without any is written as it is.
pub fn ldraw_for_save(lib: &Library, doc: &Document, path: &Path) -> Vec<u8> {
    let parts = own_files_for(lib, doc);
    let mut d = doc.clone();
    lib.places().changed(Places::LDraw, &mut d);
    if parts.is_empty() {
        return d.serialize();
    }
    d.final_eol = true;
    if !d.lines.iter().any(|l| matches!(l, Line::Raw(r) if is_file_line(r))) {
        let stem = path.file_stem().map(|s| s.to_string_lossy()).unwrap_or("main".into());
        d.lines.insert(0, Line::Raw(format!("0 FILE {stem}.ldr")));
    }
    for (n, bytes) in parts {
        // In the document's own encoding, so the file stays one that reads back exactly.
        let text = if d.latin1 { bytes.iter().map(|&b| b as char).collect() } else { String::from_utf8_lossy(&bytes).into_owned() };
        d.lines.push(Line::Raw(format!("0 FILE {}", n.replace('/', "\\"))));
        // Studio's custom parts start with a `0 FILE` of their own, which would end this block.
        d.lines.extend(text.trim_start_matches('\u{feff}').lines().filter(|l| !is_file_line(l)).map(|l| Line::Raw(l.to_string())));
        // Without these a custom part loses most of its snap points on another computer. Short
        // lines: some programs read only the first few hundred characters of one.
        for (sub, ext) in STUDIO_SIDE_FILES {
            let data = crate::b64::encode(&lib.side_file(&n, sub, ext).unwrap_or_default());
            d.lines.extend(data.as_bytes().chunks(200).map(|c| Line::Raw(side_mark(ext) + &String::from_utf8_lossy(c))));
        }
        d.lines.extend([PART_MARK, "0 NOFILE"].map(|l| Line::Raw(l.to_string())));
    }
    d.serialize()
}

/// `0 FILE ...` or `0 NOFILE`.
fn is_file_line(l: &str) -> bool {
    let mut t = l.split_whitespace();
    t.next() == Some("0") && matches!(t.next(), Some("FILE" | "NOFILE"))
}

/// An .ldr or .mpd: the model, and the part files `ldraw_for_save` wrote after it by name, with
/// their connection and collider files (for `Library::custom`). Blocks other programs wrote stay in the model, as they are.
pub fn parse_ldraw(bytes: &[u8]) -> (Document, HashMap<String, Vec<u8>>) {
    let mut doc = Document::parse(bytes);
    let mut custom = HashMap::new();
    let is_mark = |l: &Line| matches!(l, Line::Raw(r) if r.trim() == PART_MARK);
    // The first block is the model itself.
    for sm in doc.submodels().into_iter().skip(1).rev() {
        if crate::flex::is_flex(&sm.name) || doc.lines[sm.start..sm.end].iter().any(is_mark) {
            let mut lines: Vec<Line> = doc.lines.drain(sm.start..sm.end).filter(|l| !is_mark(l) && !matches!(l, Line::Raw(r) if is_file_line(r))).collect();
            let name = norm_name(&sm.name);
            for (sub, ext) in STUDIO_SIDE_FILES {
                let (mark, mut data) = (side_mark(ext), String::new());
                lines.retain(|l| match l {
                    Line::Raw(r) => r.trim_start().strip_prefix(&mark).map(|d| data.push_str(d)).is_none(),
                    _ => true,
                });
                if let Some(b) = crate::b64::decode(&data).filter(|b| !b.is_empty()) {
                    custom.insert(format!("{sub}/{}.{ext}", name.trim_end_matches(".dat").trim_end_matches(".ldr")), b);
                }
            }
            custom.insert(name, Document { lines, bom: false, final_eol: true, ..doc }.serialize());
        }
    }
    (doc, custom)
}

/// The model in an `.io`, `.mo`, `.ldr`, `.mpd` or `.dat` file as it is written there, and the parts that it brings along.
pub fn read_model(path: &Path) -> Result<(Document, HashMap<String, Vec<u8>>), String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ext == "io" || ext == "mo" {
        let io = IoFile::read(path)?;
        let primary = io.primary_ldraw().ok_or("the file has no model inside")?;
        return Ok((Document::parse(io.get(primary).unwrap()), io.custom_parts()));
    }
    Ok(parse_ldraw(&std::fs::read(path).map_err(|e| e.to_string())?))
}

/// `--check <model>`: print the connectivity / collision warnings for a model without a
/// window. Reads only; the model file is never written.
pub fn check_model(path: &Path, lib: &mut Library) -> Result<Vec<crate::ldraw::Warning>, String> {
    lib.set_places(Places::of(path));
    let doc = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("io")) {
        let io = IoFile::read(path)?;
        lib.set_custom(io.custom_parts());
        Document::parse(io.get(io.primary_ldraw().ok_or("no model inside")?).unwrap())
    } else {
        let (doc, custom) = parse_ldraw(&std::fs::read(path).map_err(|e| e.to_string())?);
        lib.set_custom(custom);
        doc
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
    let (mut agree, mut total) = (0, 0);
    let mut by_depth = vec![0usize; crate::ldraw::DEPTHS.len()];
    let mut alarms = vec![0usize; crate::ldraw::DEPTHS.len()];
    let mut misses = vec![0usize; crate::ldraw::DEPTHS.len()];
    let mut studio_hits = 0usize;
    let mut placed = (0usize, 0usize);
    // (studio, own) disagreements per part pair.
    let mut wrong: HashMap<(String, String, bool), usize> = HashMap::new();
    for path in paths {
        lib.set_places(Places::of(path));
        let doc = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("io")) {
            let Ok(io) = IoFile::read(path) else { continue };
            lib.set_custom(io.custom_parts());
            let Some(name) = io.primary_ldraw() else { continue };
            Document::parse(io.get(name).unwrap())
        } else {
            let Ok(b) = std::fs::read(path) else { continue };
            let (doc, custom) = parse_ldraw(&b);
            lib.set_custom(custom);
            doc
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
    let mut there = doc.clone();
    lib.places().changed(Places::Studio, &mut there);
    let ldr = there.serialize();
    if io.needs_update(&ldr) {
        let sm = doc.submodels()[0].clone();
        let items: Vec<_> = collect_instances(doc, &sm).into_iter().map(|i| (i, Look::Normal)).collect();
        let mesh = build_mesh(lib, &items, true);
        let thumb = export::png_bytes(&export::raster(&mesh, 256, 256, export::VIEW_YAW, export::VIEW_PITCH, [255, 255, 255]));
        io.update_model(&ldr, items.len(), Some(thumb));
        // Flexible parts, parts made in the Brick Creator and parts from the custom parts folder
        // travel inside the file, which may already have them (in any CustomParts folder).
        let have = io.custom_parts();
        for (n, bytes) in own_files_for(lib, doc).into_iter().filter(|p| !have.contains_key(&p.0)) {
            io.entries.push((format!("CustomParts/parts/{n}"), bytes));
            if crate::flex::is_flex(&n) {
                continue;
            }
            // Studio's connection and collider files for it, as PartDesigner writes them.
            let stem = n.trim_end_matches(".dat");
            for (sub, ext) in STUDIO_SIDE_FILES {
                let side = format!("CustomParts/{sub}/{stem}.{ext}");
                if io.get(&side).is_none() {
                    io.entries.push((side, lib.side_file(&n, sub, ext).unwrap_or_default()));
                }
            }
        }
        for n in have.keys().filter(|n| n.ends_with(".dat")) {
            // (the part too, as it was shown)
            if let Some(b) = lib.from_bundle(n) {
                let own = |e: &str| crate::ldraw::norm_name(e).strip_prefix("customparts/").is_some_and(|e| e.strip_prefix("parts/").unwrap_or(e) == n);
                io.entries.iter_mut().filter(|e| own(&e.0)).for_each(|e| e.1 = b.clone());
            }
            for (sub, ext) in STUDIO_SIDE_FILES {
                let side = format!("customparts/{sub}/{}.{ext}", n.trim_end_matches(".dat"));
                if let (Some(e), Some(b)) = (io.entries.iter_mut().find(|e| crate::ldraw::norm_name(&e.0) == side), lib.installed_side(n, sub, ext)) {
                    e.1 = b;
                }
            }
        }
        if io.newer_conns() {
            // Also those BrickCraft 5.2.0 and older put in just as the parts folder has them.
            for (_, b) in io.entries.iter_mut().filter(|e| e.0.starts_with("CustomParts/") && e.0.ends_with(".conn")) {
                *b = crate::ldraw::studio_conns_for_io(b);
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
        let (doc, custom) = parse_ldraw(&orig);
        let mut lib = Library::new(None);
        lib.set_places(Places::of(path));
        lib.set_custom(custom);
        std::fs::write(&tmp, ldraw_for_save(&lib, &doc, path)).map_err(|e| e.to_string())?;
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

#[cfg(test)]
mod tests {
    use super::*;

    const AT: &str = "0 0 0 1 0 0 0 1 0 0 0 1";

    fn lib(parts: &[(&str, &[u8])]) -> Library {
        let mut l = Library::new(None);
        l.set_custom(parts.iter().map(|(n, b)| (n.to_string(), b.to_vec())).collect());
        l
    }

    /// Stud.io keeps 4185ac01 38 higher than LDraw: an .io and an .ldr of the same model look alike, whichever was saved
    /// as the other, and Undo still leads back to how it was.
    #[test]
    fn saving_as_the_other_kind_keeps_every_part_where_it_is_seen() {
        let dir = std::env::temp_dir().join("brickcraft-moved-save");
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        std::fs::write(dir.join("parts/4185ac01.dat"), "0 Wheel\n4 16 -38 0 -5 38 0 -5 38 4 5 -38 4 5\n").unwrap();
        let lib = Library::new(Some(dir.clone()));
        let mut ed = crate::editor::Editor::new(lib, None, crate::creator::Creator::new(None, None));
        let y = |ed: &mut crate::editor::Editor| {
            let i = ed.instances[0].clone();
            ed.lib.part(&i.name).bbox.unwrap().transformed(&i.m).min.y
        };
        let line = |p: &Path| {
            let doc = if Places::of(p) == Places::LDraw { Document::parse(&std::fs::read(p).unwrap()) } else { Document::parse(IoFile::read(p).unwrap().get("model.ldr").unwrap()) };
            let p = doc.lines.iter().find_map(|l| if let Line::Part(p) = l { Some(p.m.w_axis.y) } else { None });
            p.unwrap()
        };
        let (a, b, c) = (dir.join("a.ldr"), dir.join("b.io"), dir.join("c.ldr"));
        std::fs::write(&a, "0 A\n1 4 0 10 0 1 0 0 0 1 0 0 0 1 4185ac01.dat\n").unwrap();
        ed.load_file(&a).unwrap();
        assert_eq!(y(&mut ed), 10.0);
        ed.push_undo();
        ed.doc.lines.push(Line::Raw("0 STEP".into()));
        ed.save_to(&b).unwrap();
        assert_eq!((y(&mut ed), line(&b)), (10.0, 48.0), "saved as an .io");
        ed.undo();
        assert_eq!(y(&mut ed), 10.0, "and undone");
        ed.load_file(&b).unwrap();
        assert_eq!(y(&mut ed), 10.0, "opened again");
        ed.write_export("ldraw", &c).unwrap();
        assert_eq!((y(&mut ed), line(&c)), (10.0, 10.0), "exported");
        assert_eq!(ed.import_model(&c), Ok(1));
        let all: Vec<_> = ed.instances.clone();
        assert!(all.len() == 2 && all[0].m == all[1].m, "added to the .io");
    }

    #[test]
    fn custom_parts_follow_the_model_and_come_back_as_parts() {
        // A Studio custom part (a FILE line of its own, a sub-part in s/) with its binary
        // connection file and its colliders, and a cable inside a combined part.
        let conn: Vec<u8> = (0..700).map(|k| (k % 256) as u8).collect();
        let col = b"9 0 1 0 0 0 1 0 0 0 1 0 2 0 38.5 0.5 18.5 null\r\n";
        let l = lib(&[
            ("connectivity/studio.conn", &conn),
            ("collider/studio.col", col),
            ("connectivity/both.conn", b""),
            ("studio.dat", format!("0 FILE studio.dat\r\n0 Studio Part\r\n1 16 {AT} s\\sub.dat\r\n0 NOFILE\r\n").as_bytes()),
            ("s/sub.dat", b"0 Sub\n3 16 0 0 0 10 0 0 0 0 10\n"),
            ("both.dat", format!("0 Both\n1 16 {AT} bc-flex-1.dat\n1 16 {AT} 3001.dat\n").as_bytes()),
            ("bc-flex-1.dat", b"0 Flexible Hose 1.0 Studs\n3 16 0 0 0 10 0 0 0 0 10\n"),
            ("bc-flex-old.dat", b"0 Flexible Hose 2.0 Studs\n3 16 0 0 0 10 0 0 0 0 10\n"),
        ]);
        for (eol, head) in [("\r\n", "\u{feff}0 T\u{e9}st"), ("\n", "0 FILE main.ldr"), ("\n", "0 plain")] {
            // Without a last line end, and with a submodel when the model is already multi-part.
            let mut src = format!("{head}{eol}1 4 {AT} Studio.dat{eol}1 4 {AT} both.dat");
            if head.contains("FILE") {
                src += &format!("{eol}1 4 {AT} sub.ldr{eol}0 NOFILE{eol}0 FILE sub.ldr{eol}1 4 {AT} both.dat");
            }
            let saved = ldraw_for_save(&l, &Document::parse(src.as_bytes()), Path::new("dir/My Model.mpd"));
            let text = String::from_utf8(saved.clone()).unwrap();
            let files: Vec<&str> = text.lines().filter_map(|l| l.trim_start_matches('\u{feff}').strip_prefix("0 FILE ")).collect();
            let model: &[&str] = if head.contains("FILE") { &["main.ldr", "sub.ldr"] } else { &["My Model.ldr"] };
            assert_eq!(files, [model, &["bc-flex-1.dat", "both.dat", "s\\sub.dat", "studio.dat"]].concat());

            let (doc, custom) = parse_ldraw(&saved);
            assert_eq!(doc.submodels().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), model);
            let mut back = lib(&[]);
            back.set_custom(custom);
            assert_eq!(collect_instances(&doc, &doc.submodels()[0]).len(), collect_instances(&Document::parse(src.as_bytes()), &Document::parse(src.as_bytes()).submodels()[0]).len());
            for (n, desc, tris) in [("studio.dat", "Studio Part", 1), ("bc-flex-1.dat", "Flexible Hose 1.0 Studs", 1)] {
                let g = back.part(n);
                assert!(!g.missing && g.desc == desc && g.tris.len() == tris, "{n}: {} {}", g.desc, g.tris.len());
            }
            assert_eq!(back.side_file("studio.dat", "connectivity", "conn"), Some(conn.clone()));
            assert_eq!(back.side_file("studio.dat", "collider", "col"), Some(col.to_vec()));
            assert_eq!(back.side_file("both.dat", "connectivity", "conn"), None);
            assert!(!String::from_utf8_lossy(&back.custom["studio.dat"]).contains("BRICKCRAFT"), "the part file is as it was");
            assert!(text.contains("0 !BRICKCRAFT CONN ") && text.lines().all(|l| l.len() < 256), "in short lines");
            assert!(ldraw_for_save(&back, &doc, Path::new("other.ldr")) == saved, "saved again: the same bytes");
        }
    }

    #[test]
    fn an_old_latin1_model_keeps_its_letters_and_its_parts() {
        let part = "0 Größe\n3 16 0 0 0 10 0 0 0 0 10\n".as_bytes();
        let l = lib(&[("p.dat", part)]);
        let src = [b"0 Caf\xE9\n1 4 ".as_slice(), AT.as_bytes(), b" p.dat\n"].concat();
        let saved = ldraw_for_save(&l, &Document::parse(&src), Path::new("m.ldr"));
        let (doc, custom) = parse_ldraw(&saved);
        assert_eq!(doc.serialize(), [b"0 FILE m.ldr\n".as_slice(), &src].concat());
        assert_eq!(custom["p.dat"], part);
    }

    #[test]
    fn other_programs_blocks_and_models_without_own_parts_stay_as_they_are() {
        // Studio writes shapes as FILE blocks too: they are part of the document, byte for byte.
        let src = format!("0 FILE m.ldr\r\n1 16 {AT} a7606db4\r\n1 16 {AT} x.dat\r\n0 NOFILE\r\n0 FILE a7606db4\r\n3 15 0 0 0 1 0 0 0 0 1 \r\n0 NOFILE\r\n0 FILE x.dat\r\n1 16 {AT} stud.dat\r\n0 NOFILE");
        let (doc, custom) = parse_ldraw(src.as_bytes());
        assert!(custom.is_empty() && doc.submodels().len() == 3);
        // Not even a part of the same name replaces or doubles the file's own block.
        assert_eq!(ldraw_for_save(&lib(&[("x.dat", b"0 Other\n")]), &doc, Path::new("m.ldr")), src.as_bytes());
    }

    #[test]
    fn an_io_gets_each_part_once() {
        let mut l = lib(&[("bc-flex-1.dat", b"0 Flexible Hose 1.0 Studs\n3 16 0 0 0 10 0 0 0 0 10\n"), ("p.dat", b"0 P\n3 16 0 0 0 10 0 0 0 0 10\n"), ("connectivity/p.conn", b"conn")]);
        let doc = Document::parse(format!("1 4 {AT} bc-flex-1.dat\n1 4 {AT} p.dat\n").as_bytes());
        let names = |io: &IoFile| -> Vec<String> { io.entries.iter().map(|e| e.0.clone()).filter(|n| n.starts_with("CustomParts/")).collect() };
        let io = io_for_save(&mut l, &doc, None, None);
        assert_eq!(names(&io), ["CustomParts/parts/bc-flex-1.dat", "CustomParts/parts/p.dat", "CustomParts/connectivity/p.conn", "CustomParts/collider/p.col"]);
        assert_eq!(io.get("CustomParts/connectivity/p.conn"), Some(b"conn".as_slice()));
        // The parts folder's connection files are in an older layout than Studio reads in an .io,
        // unless the .io is that old itself.
        let mut hole = [0i16, 2].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        hole.extend([0u8; 56]);
        l.custom.insert("connectivity/p.conn".into(), hole.clone());
        for (info, len) in [(r#"{"version":"2.26.6_1"}"#, 65), (r#"{"version":"2.2.8_1\r"}"#, 60)] {
            let mut io = IoFile::default();
            io.set_entry(".info", info.into());
            assert_eq!(io_for_save(&mut l, &doc, Some(io), None).get("CustomParts/connectivity/p.conn").map(|b| b.len()), Some(len), "{info}");
        }
        // One that is in the .io already in the older layout is put right with the next change.
        let mut io = IoFile::default();
        io.set_entry("CustomParts/parts/p.dat", b"0 P\n".to_vec());
        io.set_entry("CustomParts/connectivity/p.conn", hole);
        assert_eq!(io_for_save(&mut l, &doc, Some(io), None).get("CustomParts/connectivity/p.conn").map(|b| b.len()), Some(65));
        // Studio keeps some of its custom files in p/: those aren't written a second time.
        let mut old = IoFile::default();
        old.set_entry("CustomParts/p/p.dat", b"0 P\n".to_vec());
        l.custom = old.custom_parts();
        assert_eq!(names(&io_for_save(&mut l, &Document::parse(format!("1 4 {AT} p.dat\n").as_bytes()), Some(old), None)), ["CustomParts/p/p.dat"]);
    }

    /// A model keeps its custom parts' connection files as they were when it was saved. Where the very same
    /// part is installed that one's count, as they may have been put right since, and saving passes them on.
    #[test]
    fn a_part_in_a_model_takes_the_connections_of_the_same_part_installed() {
        let hole = |x: f32| {
            let mut b: Vec<u8> = [0i16, 2].iter().flat_map(|v| v.to_le_bytes()).collect();
            b.extend([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, x, 0.0, 0.0f32].iter().flat_map(|v| v.to_le_bytes()));
            b.extend([&[0, 0][..], &20f32.to_le_bytes(), &[0, 0]].concat());
            b
        };
        let dir = std::env::temp_dir().join(format!("brickcraft-same-part-{}", std::process::id()));
        let mut io = IoFile::default();
        // The same part; one that was changed; the same with no connection at all by now.
        let part = |name: &str| format!("0 {name}\n3 16 0 0 0 10 0 0 0 0 10\n").into_bytes();
        for (n, installed, in_model, conn) in [("a", "A", "A", hole(7.0)), ("b", "B", "Other B", hole(7.0)), ("c", "C", "C", vec![])] {
            for (sub, ext, bytes) in [("parts", "dat", part(installed)), ("connectivity", "conn", conn)] {
                std::fs::create_dir_all(dir.join(sub)).unwrap();
                std::fs::write(dir.join(sub).join(format!("{n}.{ext}")), bytes).unwrap();
            }
            io.set_entry(&format!("CustomParts/parts/{n}.dat"), part(in_model));
            io.set_entry(&format!("CustomParts/connectivity/{n}.conn"), hole(1.0));
        }
        let mut l = Library::new(None);
        l.set_custom_root(Some(dir.clone()));
        l.set_custom(io.custom_parts());
        let holes: Vec<Vec<f32>> = ["a.dat", "b.dat", "c.dat"].iter().map(|n| l.part(n).conns.iter().map(|c| c.pos.x).collect()).collect();
        let saved = io_for_save(&mut l, &Document::parse(format!("1 4 {AT} a.dat\n").as_bytes()), Some(io), None);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(holes, [vec![7.0], vec![1.0], vec![]]);
        let new = |b: Vec<u8>| crate::ldraw::studio_conns_for_io(&b);
        for (n, want) in [("a", new(hole(7.0))), ("b", new(hole(1.0))), ("c", vec![])] {
            assert_eq!(saved.get(&format!("CustomParts/connectivity/{n}.conn")), Some(want.as_slice()), "{n}");
        }
    }

    /// A bundle's part was drawn anew: a model that brings the old one along shows the new one and is saved with it.
    /// Any other part stays as the model has it.
    #[test]
    fn an_installed_bundles_part_takes_the_place_of_the_models() {
        let dir = std::env::temp_dir().join(format!("brickcraft-bundled-{}", std::process::id()));
        let part = |name: &str| format!("0 {name}\n3 16 0 0 0 10 0 0 0 0 10\n").into_bytes();
        let mut io = IoFile::default();
        for n in ["board", "own", "changed"] {
            for (sub, ext, bytes) in [("parts", "dat", part("New")), ("connectivity", "conn", vec![])] {
                std::fs::create_dir_all(dir.join(sub)).unwrap();
                std::fs::write(dir.join(sub).join(format!("{n}.{ext}")), bytes).unwrap();
            }
        }
        io.set_entry("CustomParts/board.dat", part("Old"));
        io.set_entry("CustomParts/connectivity/board.conn", b"old".to_vec());
        ["own", "changed"].iter().for_each(|n| io.set_entry(&format!("CustomParts/parts/{n}.dat"), part("Old")));
        let mut l = Library::new(None);
        l.set_custom_root(Some(dir.clone()));
        l.bundled = std::sync::Arc::new([("board.dat".to_string(), crate::flex::hash(&part("New"))), ("changed.dat".to_string(), 7)].into());
        l.set_custom(io.custom_parts());
        let names = ["Board.dat", "own.dat", "changed.dat"].map(|n| l.part(n).desc.clone());
        let doc = Document::parse(format!("1 4 {AT} board.dat\n").as_bytes());
        let (copy, conn) = (l.copy_with(|_| true).own_file("board.dat"), l.side_file("board.dat", "connectivity", "conn"));
        let saved = io_for_save(&mut l, &doc, Some(io), None);
        let (_, custom) = parse_ldraw(&ldraw_for_save(&l, &doc, Path::new("m.ldr")));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(names, ["New", "Old", "Old"]);
        assert_eq!((copy, conn), (Some(part("New")), None));
        assert_eq!(saved.get("CustomParts/board.dat"), Some(part("New").as_slice()));
        assert_eq!(saved.get("CustomParts/connectivity/board.conn"), Some(&[][..]));
        assert_eq!(saved.get("CustomParts/parts/own.dat"), Some(part("Old").as_slice()));
        assert!(String::from_utf8_lossy(&custom["board.dat"]).contains("New"));
    }

    #[test]
    fn parts_from_the_custom_parts_folder_travel_too_but_no_other_file() {
        let dir = std::env::temp_dir().join(format!("brickcraft-folder-{}", std::process::id()));
        for (f, text) in [
            ("CustomParts/parts/board.dat", format!("0 FILE board.dat\r\n0 Board\r\n1 16 {AT} s\\half.dat\r\n")),
            ("CustomParts/parts/s/half.dat", "0 Half\n3 16 0 0 0 10 0 0 0 0 10\n".into()),
            ("CustomParts/connectivity/board.conn", "conn".into()),
            ("secret.txt", "0 secret".into()),
        ] {
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), text).unwrap();
        }
        let mut l = Library::new(None);
        l.set_custom_root(Some(dir.join("CustomParts")));
        let secret = dir.join("secret.txt");
        let doc = Document::parse(format!("1 4 {AT} Board.dat\n1 4 {AT} ..\\secret.txt\n1 4 {AT} ../../secret.txt\n1 4 {AT} {}\n", secret.display()).as_bytes());
        assert!(l.read_file("../secret.txt").is_some(), "the path does lead to the file");
        let saved = ldraw_for_save(&l, &doc, Path::new("m.ldr"));
        let io = io_for_save(&mut l, &doc, None, None);
        let _ = std::fs::remove_dir_all(&dir);

        let (_, custom) = parse_ldraw(&saved);
        let mut names: Vec<&String> = custom.keys().collect();
        names.sort();
        assert_eq!(names, ["board.dat", "connectivity/board.conn", "s/half.dat"]);
        let mut away = lib(&[]);
        away.set_custom(custom);
        assert!(!away.part("board.dat").missing && away.part("board.dat").desc == "Board");
        assert_eq!(away.side_file("board.dat", "connectivity", "conn"), Some(b"conn".to_vec()));
        let kept: Vec<&str> = io.entries.iter().map(|e| e.0.as_str()).filter(|n| n.starts_with("CustomParts/parts/")).collect();
        assert_eq!(kept, ["CustomParts/parts/board.dat", "CustomParts/parts/s/half.dat"]);
        assert_eq!(io.get("CustomParts/connectivity/board.conn"), Some(b"conn".as_slice()));
    }

    /// Another model comes in as one piece: its steps, its own submodels (also when the open model has some of these
    /// names), its cables and custom parts, what is glued and which keys drive a motor. All of it is saved.
    #[test]
    fn a_model_comes_into_another_as_a_submodel() {
        let dir = std::env::temp_dir().join(format!("brickcraft-submodel-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        std::fs::write(dir.join("parts/box.dat"), "0 Box\n4 16 -10 0 -10 10 0 -10 10 0 10 -10 0 10\n4 16 -10 24 -10 10 24 -10 10 24 10 -10 24 10\n").unwrap();
        let at = |x: i32, y: i32, z: i32, n: &str| format!("1 4 {x} {y} {z} 1 0 0 0 1 0 0 0 1 {n}");
        let car = [
            "0 FILE main.ldr".into(), "0 The car".into(), "0 Name: main.ldr".into(), "0 !BRICKCRAFT GLUE 1".into(), at(300, -24, 0, "box.dat"), "0 !BRICKCRAFT GLUE 1".into(), at(320, -24, 0, "box.dat"),
            "0 STEP".into(), at(300, -48, 0, "Wheel.ldr"), "0 !BRICKCRAFT PLAY own speed=0.50".into(), at(340, -24, 0, "bc-flex-1.dat"), "0 NOFILE".into(), String::new(),
            "0 FILE wheel.ldr".into(), "0 Name: wheel.ldr".into(), at(0, 0, 0, "box.dat"), at(0, 0, 20, "deep.ldr"), "0 NOFILE".into(), "0 FILE deep.ldr".into(), at(0, 0, 20, "box.dat"),
        ].join("\r\n");
        let cable = lib(&[("bc-flex-1.dat", b"0 Flexible Hose 1.0 Studs\n3 16 -10 0 -10 10 24 0 0 0 10\n")]);
        let file = dir.join("Red  car.mpd");
        std::fs::write(&file, ldraw_for_save(&cable, &Document::parse(car.as_bytes()), &file)).unwrap();
        let open = |text: &str| {
            let mut ed = crate::editor::Editor::new(Library::new(Some(dir.clone())), None, crate::creator::Creator::new(None, None));
            ed.set_doc(Document::parse(text.as_bytes()), None, None, "Yard".into());
            ed
        };
        let places = |ed: &crate::editor::Editor| ed.instances.iter().map(|i| (norm_name(&i.name), i.m.w_axis.truncate().to_array())).collect::<Vec<_>>();
        // Alone in an empty model it stays where it is in its file.
        let mut ed = open("0 Yard\n");
        assert_eq!(ed.import_submodel(&file), Ok(("Red car.ldr".into(), 5)));
        // Lists call it by its name.
        assert_eq!((ed.called("Red car.ldr"), ed.called("nothing.ldr")), ("Red car".into(), "Missing part nothing.ldr".into()));
        let alone = places(&ed);
        assert_eq!(alone, [("box.dat", [300., -24., 0.]), ("box.dat", [320., -24., 0.]), ("box.dat", [300., -48., 0.]), ("box.dat", [300., -48., 40.]), ("bc-flex-1.dat", [340., -24., 0.])].map(|(n, p)| (n.to_string(), p)));
        // Beside a model that has a wheel of its own, and twice.
        let mut ed = open(&format!("0 FILE Yard.ldr\n{}\n{}\n0 NOFILE\n0 FILE wheel.ldr\n{}\n0 NOFILE\n", at(0, -24, 0, "box.dat"), at(0, -48, 0, "wheel.ldr"), at(0, 0, 0, "box.dat")));
        let was = ed.doc.serialize();
        let undo = ed.undo.len();
        assert_eq!(ed.import_submodel(&file).unwrap().0, "Red car.ldr");
        assert_eq!((ed.undo.len(), ed.selection.len(), ed.instances.len()), (undo + 1, 1, 7));
        assert_eq!(ed.import_submodel(&file).unwrap().0, "Red car 2.ldr");
        let names: Vec<String> = ed.doc.submodels().iter().map(|s| s.name.clone()).collect();
        assert_eq!(names, ["Yard.ldr", "wheel.ldr", "Red car.ldr", "wheel 2.ldr", "deep.ldr", "Red car 2.ldr", "wheel 3.ldr", "deep 2.ldr"]);
        let all = places(&ed);
        assert_eq!(all.len(), 12);
        for car in [&all[2..7], &all[7..]] {
            let d: Vec<f32> = (0..3).map(|k| car[0].1[k] - alone[0].1[k]).collect();
            assert!(car.iter().zip(&alone).all(|(a, b)| a.0 == b.0 && (0..3).all(|k| (a.1[k] - b.1[k] - d[k]).abs() < 0.01)), "{car:?}");
            assert!(d[1] == 0.0, "on the same ground {d:?}");
        }
        assert!(all[2].1[0] >= 10.0 + 40.0 + 10.0 && all[7].1[0] >= all[6].1[0] + 40.0, "beside each other {all:?}");
        let sub = ed.doc.find_submodel("Red car.ldr").unwrap();
        assert_eq!(ed.doc.step_count(&sub), 2);
        let held: Vec<_> = ed.doc.parts_with_steps(&sub).iter().map(|p| ed.doc.part(p.0).unwrap()).map(|p| (p.glue, p.play.clone())).collect();
        assert_eq!(held, [(Some(1), None), (Some(1), None), (None, None), (None, Some("own speed=0.50".to_string()))]);
        // Saved and opened again, the cable with it.
        for kind in ["io", "mpd"] {
            let to = dir.join(format!("yard.{kind}"));
            ed.save_to(&to).unwrap();
            let mut again = open("0 New\n");
            again.load_file(&to).unwrap();
            assert_eq!(places(&again), all, "{kind}");
            assert!(!again.lib.part("bc-flex-1.dat").missing, "{kind}");
        }
        ed.undo();
        ed.undo();
        assert_eq!(ed.doc.serialize(), was);
        // Nothing in it, or nothing there.
        std::fs::write(dir.join("empty.ldr"), "0 Nothing\n").unwrap();
        assert!(ed.import_submodel(&dir.join("empty.ldr")).is_err() && ed.import_submodel(&dir.join("gone.io")).is_err());
        assert_eq!(ed.doc.serialize(), was);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_ldr_with_a_cable_can_be_imported_into_another_model() {
        let l = lib(&[("bc-flex-1.dat", b"0 Flexible Hose 1.0 Studs\n3 16 0 0 0 10 0 0 0 0 10\n")]);
        let p = std::env::temp_dir().join(format!("brickcraft-import-{}.ldr", std::process::id()));
        std::fs::write(&p, ldraw_for_save(&l, &Document::parse(format!("1 4 {AT} bc-flex-1.dat\n").as_bytes()), &p)).unwrap();
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let n = ed.import_model(&p);
        let _ = std::fs::remove_file(&p);
        assert_eq!(n, Ok(1));
        assert!(!ed.lib.part("bc-flex-1.dat").missing);
    }
}
