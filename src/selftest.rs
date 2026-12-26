//! `--self-test <file.json>`: drives the editor through the same functions the UI uses and
//! records whether each part of the core loop works.

use crate::iofile::{IoFile, LEGACY_PASSWORD};
use crate::ldraw::{collect_instances, world_conns, ConnKind, Document, Line};
use crate::{export, App, HudSeen};
use eframe::egui;
use glam::{Mat4, Vec3};
use std::io::Read;
use std::path::PathBuf;

pub struct SelfTest {
    path: PathBuf,
    steps: Vec<(String, bool, String)>,
    ran: bool,
    creator_seen: bool,
    /// The build window was looked at; then its step list as a window of its own (and whether that was right).
    hud_seen: bool,
    detached: Option<bool>,
    done: bool,
}

impl SelfTest {
    pub fn new(path: PathBuf) -> SelfTest {
        SelfTest { path, steps: Vec::new(), ran: false, creator_seen: false, hud_seen: false, detached: None, done: false }
    }
    fn add(&mut self, step: &str, ok: bool, detail: impl Into<String>) {
        self.steps.push((step.to_string(), ok, detail.into()));
    }
}

pub fn tick(app: &mut App, ctx: &egui::Context) {
    ctx.request_repaint();
    let Some(mut st) = app.selftest.take() else { return };
    if app.frames >= 5 && !st.ran {
        st.ran = true;
        run_core(app, &mut st);
        run_tools(app, &mut st);
        run_technic_snap(app, &mut st);
        run_features(app, &mut st);
        run_creator(app, &mut st);
        app.tools = crate::tools::Tools::default();
        app.load_demo();
        // The Brick Creator workspace is drawn for a few frames first, then the build view.
        app.creator_demo();
        app.creator.hud = Default::default();
        app.mode = crate::Mode::Creator;
    }
    if app.frames >= 12 && st.ran && !st.creator_seen {
        st.creator_seen = true;
        let h = &app.creator.hud;
        st.add(
            "creator_hud",
            h.tool_buttons == 10 && h.sub_toolbar && h.size_field && h.viewport && h.mode_tabs,
            format!("Brick Creator: {} tool buttons, tool options bar {}, Shape / Connectivity tabs {}, size field {}, 3D view {}", h.tool_buttons, h.sub_toolbar, h.mode_tabs, h.size_field, h.viewport),
        );
        app.mode = crate::Mode::Build;
        app.hud = HudSeen::default();
    }
    if app.frames >= 24 && st.creator_seen && !st.hud_seen {
        st.hud_seen = true;
        let h = &app.hud;
        let tb = app.tools.buttons_drawn;
        let ok = h.steps_panel && h.parts_rows > 0 && h.warnings_panel && h.status_bar && h.viewport && h.palette_items > 0 && tb >= 13;
        st.add(
            "hud",
            ok,
            format!(
                "3D view {}, toolbar {} tool buttons, parts palette {} items, steps panel {}, parts list {} rows, warnings panel {}, status bar {}",
                h.viewport, tb, h.palette_items, h.steps_panel, h.parts_rows, h.warnings_panel, h.status_bar
            ),
        );
        app.bar.at(crate::sidebar::Sec::Steps).detached = true;
        app.hud = HudSeen::default();
    }
    if app.frames >= 30 && st.hud_seen && st.detached.is_none() {
        st.detached = Some(app.hud.steps_panel && app.hud.parts_rows > 0 && app.bar.has_window(crate::sidebar::Sec::Steps));
        app.bar.at(crate::sidebar::Sec::Steps).detached = false;
        app.hud = HudSeen::default();
    }
    if app.frames >= 36 && st.detached.is_some() && !st.done {
        st.done = true;
        let (out, back) = (st.detached == Some(true), app.hud.steps_panel && !app.bar.has_window(crate::sidebar::Sec::Steps));
        st.add("side_bar", out && back, format!("the step list detached into a window of its own: {out}; reattached to the bar: {back}"));
        let steps: Vec<_> = st
            .steps
            .iter()
            .map(|(s, p, d)| serde_json::json!({"step": s, "passed": p, "detail": d}))
            .collect();
        let json = serde_json::json!({"version": 1, "steps": steps});
        if let Some(d) = st.path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&st.path, serde_json::to_vec_pretty(&json).unwrap());
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
    app.selftest = Some(st);
}

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("brickcraft-selftest-{}-{name}", std::process::id()))
}

fn part_texts(doc: &Document) -> Vec<String> {
    doc.lines.iter().filter_map(|l| if let Line::Part(p) = l { Some(p.text()) } else { None }).collect()
}

fn run_core(app: &mut App, st: &mut SelfTest) {
    // --- place a brick on the ground, the way a click in the 3D view does
    app.set_doc(Document::new_empty("Self test"), None, None, "Self test".into());
    app.cam = crate::render::Camera::default();
    app.cam.dist = 400.0;
    app.placing = Some("3001.dat".into());
    app.place_rot = Mat4::IDENTITY;
    let centre = app.view_rect.center();
    app.ghost = app.snap("3001.dat", Mat4::IDENTITY, centre, None, &[]);
    let first = app.place_ghost();
    let p1 = first.and_then(|l| app.doc.part(l)).map(|p| p.m.w_axis.truncate());

    // --- act: point at a stud of the first brick and place a second one; it must snap on
    let inst0 = app.instances.first().cloned();
    let stud = inst0.as_ref().and_then(|i| world_conns(&mut app.lib, i).into_iter().find(|c| c.kind == ConnKind::Stud));
    let mut act_ok = false;
    let mut act_detail = String::from("first brick was not placed");
    if let (Some(p1), Some(stud)) = (p1, stud) {
        if let Some((sp, _)) = app.to_screen(stud.pos) {
            app.ghost = app.snap("3001.dat", Mat4::IDENTITY, sp, None, &[]);
            let second = app.place_ghost();
            let p2 = second.and_then(|l| app.doc.part(l)).map(|p| p.m.w_axis.truncate());
            let loose = app.warnings.iter().filter(|w| w.kind == "Not connected").count();
            act_ok = p1.y == -24.0 && p2.map(|p| p.y == -48.0).unwrap_or(false) && loose == 0 && app.instances.len() == 2;
            act_detail = format!(
                "brick 1 on the ground at y={}; brick 2 snapped onto a stud at y={:?}; {} parts, {} unconnected",
                p1.y,
                p2.map(|p| p.y),
                app.instances.len(),
                loose
            );
        }
    }
    app.placing = None;
    app.ghost = None;
    st.add("act", act_ok, act_detail);

    // --- move: arrow key moves the selection one grid step; R rotates it
    let last = app.instances.last().map(|i| i.line);
    if let Some(l) = last {
        app.selection = vec![l];
        let before = app.doc.part(l).unwrap().m;
        app.move_selection(1, 0, 0, false);
        let after = app.doc.part(l).unwrap().m;
        let moved = (after.w_axis - before.w_axis).truncate().length();
        app.move_selection(0, 0, 1, false);
        let up = before.w_axis.y - app.doc.part(l).unwrap().m.w_axis.y - 0.0;
        app.rotate_selection(Vec3::Y, std::f32::consts::FRAC_PI_2);
        let rot = app.doc.part(l).unwrap().m;
        let rotated = !rot.x_axis.abs_diff_eq(after.x_axis, 1e-3);
        // Studio's default grid is Medium: arrows move 10 LDU (half a stud), Page Up 12 LDU.
        let (gx, gy) = app.grid_steps();
        st.add(
            "move",
            (moved - gx).abs() < 1e-3 && (up - gy).abs() < 1e-3 && moved > 0.0 && rotated,
            format!("arrow key moved the brick {moved} LDU, Page Up raised it {up} LDU (one step of the {:?} grid), R rotated it: {rotated}", app.tools.grid),
        );
    } else {
        st.add("move", false, "nothing to move");
    }

    // --- undo / redo
    let n_undo_before = app.doc.serialize();
    app.undo();
    let changed = app.doc.serialize() != n_undo_before;
    app.redo();
    st.add("undo", changed && app.doc.serialize() == n_undo_before, "undo restores, redo re-applies");

    // --- collision and connectivity warnings
    if let Some(i0) = app.instances.first().cloned() {
        app.add_part("3001.dat", i0.m, 1);
        let col = app.warnings.iter().filter(|w| w.kind == "Collision").count();
        app.add_part("3003.dat", Mat4::from_translation(Vec3::new(200.0, -24.0, 200.0)), 14);
        let loose = app.warnings.iter().filter(|w| w.kind == "Not connected").count();
        app.undo();
        app.undo();
        let after = app.warnings.iter().filter(|w| w.kind == "Collision").count();
        st.add(
            "warnings",
            col > 0 && loose > 0 && after == 0,
            format!("overlapping brick gave {col} collision warning(s), a floating brick gave {loose} not-connected warning(s), cleared after undo"),
        );
    }

    // --- an axle 8 through two stacked beams joins along its whole length, no collisions
    {
        let through = crate::ldraw::analyse(&mut app.lib, &crate::ldraw::axle_through_two_beams(-10.0));
        let short = crate::ldraw::analyse(&mut app.lib, &crate::ldraw::axle_through_two_beams(-120.0));
        let loose = short.iter().filter(|w| w.kind == "Not connected").count();
        st.add(
            "axle",
            through.is_empty() && loose > 0,
            format!("axle through two beams: {} warnings; axle stopping short: {loose} not-connected", through.len()),
        );
    }

    // --- Technic combinations built from the real library's parts: pins, axles, bushes, gears,
    // cross blocks and an axle pin must join and not collide; a pin off its hole and an axle
    // too short must leave a part loose. (Studio's own results are not compared yet.)
    {
        let mut bad: Vec<String> = Vec::new();
        let mut skipped = 0;
        for (name, clean, lines) in crate::ldraw::TECHNIC_CASES {
            match crate::ldraw::check_technic_case(&mut app.lib, *clean, lines) {
                Ok(()) => {}
                Err(e) if e.ends_with("is not in the parts library") => skipped += 1,
                Err(e) => bad.push(format!("{name}: {e}")),
            }
        }
        let total = crate::ldraw::TECHNIC_CASES.len();
        st.add(
            "technic",
            bad.is_empty(),
            if bad.is_empty() {
                format!("{} of {total} Technic combinations behave as expected ({skipped} skipped: parts missing from the library)", total - skipped)
            } else {
                bad.join(" | ")
            },
        );
    }

    // --- plain .io save and reopen
    let plain = tmp("plain.io");
    let want = part_texts(&app.doc);
    let ser = app.doc.serialize();
    let r = app.save_to(&plain).and_then(|_| IoFile::read(&plain));
    match r {
        Ok(io) => {
            let has = ["model.ldr", "model2.ldr", "modelv2.ldr", ".info", "thumbnail.png"].iter().all(|n| io.get(n).is_some());
            let reopened = app.load_file(&plain).map(|_| app.doc.serialize() == ser && part_texts(&app.doc) == want);
            st.add(
                "io_plain",
                has && !io.encrypted && reopened == Ok(true),
                format!("{} entries written, plain zip, reopened identical: {:?}", io.entries.len(), reopened),
            );
        }
        Err(e) => st.add("io_plain", false, e),
    }

    // --- legacy encrypted .io with every entry kind, custom part included
    let enc = tmp("legacy.io");
    let enc2 = tmp("legacy-resaved.io");
    let mut io = app.io_bytes(Some(true));
    let mut model = app.doc.serialize();
    model.extend_from_slice(b"1 14 0 -72 0 1 0 0 0 1 0 0 0 1 custom1.dat\r\n");
    for n in crate::iofile::LDRAW_ENTRIES {
        io.entries.retain(|e| e.0 != n);
        io.entries.push((n.to_string(), model.clone()));
    }
    io.entries.push(("model.lxfml".into(), b"<?xml version=\"1.0\"?><LXFML/>".to_vec()));
    io.entries.push(("model.ins".into(), b"<?xml version=\"1.0\"?><Instruction/>".to_vec()));
    io.entries.push(("CustomParts/".into(), Vec::new()));
    io.entries.push(("CustomParts/parts/custom1.dat".into(), crate::builtin::part_text("3005.dat").unwrap().replace("Brick 1 x 1", "Custom Brick").into_bytes()));
    let res = (|| -> Result<String, String> {
        io.write(&enc)?;
        let raw = std::fs::read(&enc).map_err(|e| e.to_string())?;
        let mut za = zip::ZipArchive::new(std::io::Cursor::new(raw)).map_err(|e| e.to_string())?;
        let mut sink = Vec::new();
        let locked = za.by_index(0).and_then(|mut f| f.read_to_end(&mut sink).map_err(Into::into)).is_err();
        let unlocked = za.by_index_decrypt(0, LEGACY_PASSWORD).map(|mut f| f.read_to_end(&mut sink).is_ok()).unwrap_or(false);
        app.load_file(&enc)?;
        let custom_ok = !app.warnings.iter().any(|w| w.kind == "Missing part");
        let n = app.instances.len();
        app.save_to(&enc2)?;
        let a = IoFile::read(&enc)?;
        let b = IoFile::read(&enc2)?;
        let same = a.entries == b.entries && b.encrypted;
        if locked && unlocked && custom_ok && same && n == want.len() + 1 {
            Ok(format!("password-protected zip: locked without the password, opens with it; {n} parts incl. a CustomParts part; resaved unchanged ({} entries byte-identical, still protected)", b.entries.len()))
        } else {
            Err(format!("locked {locked}, unlocked {unlocked}, custom part found {custom_ok}, resave identical {same}, parts {n}"))
        }
    })();
    match res {
        Ok(d) => st.add("io_encrypted", true, d),
        Err(e) => st.add("io_encrypted", false, e),
    }

    // --- multi-part .mpd exact round trip and submodel expansion
    let mpd = "0 FILE main.ldr\r\n0 Main\r\n0 Name: main.ldr\r\n\r\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 sub model.ldr\r\n0 STEP\r\n1 4 0 -24 0 1 0 0 0 1 0 0 0 1 sub model.ldr\r\n0 !LPUB PLI BEGIN IGN\r\n1 0x2FF8800 0 -48 0 1 0 0 0 1 0 0 0 1 3003.dat\r\n0 STEP\r\n0 NOFILE\r\n0 FILE sub model.ldr\r\n0 Sub\r\n1 16 -20 0 0 1 0 0 0 1 0 0 0 1 3004.dat\r\n1 1 20 0 0 1 0 0 0 1 0 0 0 1 3004.dat\r\n0 NOFILE";
    let d = Document::parse(mpd.as_bytes());
    let exact = d.serialize() == mpd.as_bytes();
    let subs = d.submodels();
    let inst = collect_instances(&d, &subs[0]);
    st.add(
        "mpd",
        exact && subs.len() == 2 && inst.len() == 5 && d.step_count(&subs[0]) == 2,
        format!("byte-exact round trip {exact}, {} submodels, {} parts after expanding submodels, {} steps", subs.len(), inst.len(), d.step_count(&subs[0])),
    );

    // --- PDF instructions
    app.load_demo();
    let pdf = export::pages_pdf(&mut app.ed.lib, &app.ed.doc, &app.ed.ins, "Self test");
    let pages = export::count_pages(&pdf);
    let steps = app.step_count();
    let path = tmp("instructions.pdf");
    let wrote = std::fs::write(&path, &pdf).is_ok();
    st.add(
        "pdf",
        pdf.starts_with(b"%PDF-") && pages == steps + 2 && wrote,
        format!("{pages} pages for {steps} steps (cover + steps + parts list), {} KB", pdf.len() / 1024),
    );
    for p in [plain, enc, enc2, path] {
        let _ = std::fs::remove_file(p);
    }

    // --- Page designer: four steps on one page, a text, an arrow and a moved picture box,
    // saved in the .io's model.ins and read back the same
    app.load_demo();
    let n = app.pages().len();
    let r1 = app.layout(|ins, n| ins.set_template(n, 2, "TwoByTwo"));
    let r2 = app.layout(|ins, n| ins.add_item(n, 2, crate::ins::ItemKind::Text { text: "Build the walls".into(), size: 24.0, color: [0, 0, 0], bold: true }, [120.0, 20.0, 70.0, 9.0]));
    let r3 = app.layout(|ins, n| ins.add_item(n, 2, crate::ins::ItemKind::Arrow { pts: vec![[60.0, 150.0], [100.0, 120.0]], width: 4.0, color: [200, 0, 0] }, [0.0; 4]));
    let r4 = app.layout(|ins, n| ins.set_box(n, 2, 0, "picture", [20.0, 40.0, 110.0, 60.0]));
    let before = app.pages();
    let io = tmp("layout.io");
    let saved = app.save_to(&io).is_ok();
    let reopened = app.load_file(&io).is_ok();
    let after = app.pages();
    let same = before.len() == after.len() && before.iter().zip(&after).all(|(a, b)| a.items.len() == b.items.len() && a.slots.iter().zip(&b.slots).all(|(x, y)| x.kind == y.kind && x.boxes == y.boxes));
    let text_back = after.get(2).is_some_and(|p| p.items.iter().any(|i| matches!(&i.kind, crate::ins::ItemKind::Text { text, .. } if text == "Build the walls") && (i.rect[0] - 120.0).abs() < 0.01));
    let pdf = export::pages_pdf(&mut app.ed.lib, &app.ed.doc, &app.ed.ins, "Layout test");
    let pdf_pages = export::count_pages(&pdf);
    let _ = std::fs::remove_file(&io);
    st.add(
        "page_designer",
        n == steps + 2 && r1.is_ok() && r2.is_ok() && r3.is_ok() && r4.is_ok() && saved && reopened && same && text_back && after.len() == 3 && pdf_pages == 3,
        format!("{n} pages by default; four steps on page 3 leaves {} pages; text, arrow and a moved picture box saved in the .io and read back the same {same}; the PDF follows it with {pdf_pages} pages", after.len()),
    );

    // --- Reference images: one standing at the front, saved in the .io and read back
    app.load_demo();
    let mut png = Vec::new();
    let _ = image::RgbaImage::from_pixel(64, 32, image::Rgba([30, 120, 220, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png);
    let added = app.add_reference_image("blueprint.png", png).is_ok();
    let edited = app.edit_reference_image(0, |r| {
        r.facing = crate::refimg::Facing::Front;
        r.pos = glam::Vec3::new(0.0, -100.0, -120.0);
    });
    let io = tmp("refimg.io");
    let saved = app.save_to(&io).is_ok();
    let before = app.refimgs.list.clone();
    let reopened = app.load_file(&io).is_ok();
    let same = app.refimgs.list == before && before.len() == 1;
    let _ = std::fs::remove_file(&io);
    st.add(
        "reference_images",
        added && edited.is_ok() && saved && reopened && same,
        format!("added a picture, stood it up at the front, saved the .io and read it back the same {same}"),
    );

    // --- Split view: up to three more views, each with its own camera
    let added = (0..4).filter(|_| app.add_viewport()).count();
    let names: Vec<&str> = app.views.iter().map(|v| v.name).collect();
    let own = app.views.iter().all(|v| v.cam.yaw != app.cam.yaw || v.cam.pitch != app.cam.pitch);
    app.views.clear();
    st.add("viewports", added == 3 && names == ["Top", "Front", "Right"] && own, format!("added {added} views {names:?}, each with its own camera {own}"));

    // --- Recently used parts and palette folders (kept in memory here, never in settings)
    app.load_demo();
    app.recent_parts.clear();
    let before = 0;
    let placed = app.add_part("3003.dat", Mat4::from_translation(Vec3::new(200.0, -24.0, 0.0)), 4);
    let first_one = app.recent_parts.first().is_some_and(|n| n == "3003.dat") && app.recent_parts.len() == before + 1;
    // A part already in the list moves to the front, once.
    app.recent_parts = vec!["3001.dat".into(), "3004.dat".into(), "3003.dat".into()];
    let again = app.add_part("3003.dat", Mat4::from_translation(Vec3::new(260.0, -24.0, 0.0)), 1);
    let moved = app.recent_parts == ["3003.dat", "3001.dat", "3004.dat"];
    let _ = again;
    let recent = first_one && moved;
    app.selection = vec![placed];
    let ran = app.exec("HandleAddSelectedBricksToSubmodelFolder");
    let folder = app.palette_folders.iter().any(|(n, p)| n.starts_with("Submodel: ") && p.contains(&"3003.dat".to_string()));
    let saved = app.remember;
    app.palette_folders.clear();
    app.recent_parts.clear();
    st.add("palette_lists", recent && ran && folder && !saved, format!("a placed part leads Recent ({first_one} when empty, moved to the front once when already there {moved}); Add Selected Bricks to Submodel Folder made the folder {folder}; nothing written to settings {}", !saved));
}

// ---------------------------------------------------------------- toolbar tools

fn fresh(app: &mut App) {
    app.ground_y = 0.0;
    app.place_y = 0.0;
    app.set_doc(Document::new_empty("Tool test"), None, None, "Tool test".into());
    app.tools = crate::tools::Tools::default();
    app.cam = crate::render::Camera::default();
    app.cam.dist = 420.0;
    app.cam.target = Vec3::new(0.0, -24.0, 0.0);
}

fn pos(app: &App, line: usize) -> Vec3 {
    app.doc.part(line).map(|p| p.m.w_axis.truncate()).unwrap_or(Vec3::splat(f32::NAN))
}

/// Screen point of a local point on a part.
fn screen(app: &App, line: usize, local: Vec3) -> egui::Pos2 {
    let m = app.doc.part(line).unwrap().m;
    app.to_screen(m.transform_point3(local)).map(|p| p.0).unwrap_or(egui::Pos2::ZERO)
}

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 0.01
}

/// One shaft meeting one hole in `run_technic_snap`.
struct SnapCase {
    label: &'static str,
    /// LDraw part line of the loose part, standing upright (along Y) at the origin.
    shaft: &'static str,
    /// The connector the loose part brings.
    kind: ConnKind,
    /// The fixed part and the kind of its hole that the shaft goes into.
    target: &'static str,
    hole: ConnKind,
}

/// Technic parts in the 3D view, through the same functions the mouse uses: a pin or an axle
/// dragged onto a hole of a beam, a bush, a gear or a cross block (`App::snap` + `place_ghost`)
/// and joined with two clicks of the Connect tool (`connect_click`). The shaft must end up in
/// the hole and nothing may warn. The drop is made with the part already turned to the hole
/// (what R/T gets a user to); a drop in the part's own orientation is only reported, since
/// whether Studio turns the part to the hole by itself has not been observed yet.
fn run_technic_snap(app: &mut App, st: &mut SelfTest) {
    use crate::ldraw::instances_from_lines;
    const PIN: &str = "1 1 0 0 0 0 -1 0 1 0 0 0 0 1 3673.dat";
    const AXLE: &str = "1 1 0 0 0 0 -1 0 1 0 0 0 0 1 3706.dat";
    let cases = [
        SnapCase { label: "pin in beam", shaft: PIN, kind: ConnKind::Pin, target: "32523.dat", hole: ConnKind::PinHole },
        SnapCase { label: "axle in beam", shaft: AXLE, kind: ConnKind::Axle, target: "32523.dat", hole: ConnKind::PinHole },
        SnapCase { label: "axle in bush", shaft: AXLE, kind: ConnKind::Axle, target: "3713.dat", hole: ConnKind::AxleHole },
        SnapCase { label: "axle in 8t gear", shaft: AXLE, kind: ConnKind::Axle, target: "3647.dat", hole: ConnKind::AxleHole },
        SnapCase { label: "axle in 24t gear", shaft: AXLE, kind: ConnKind::Axle, target: "3648b.dat", hole: ConnKind::AxleHole },
        SnapCase { label: "pin in cross block", shaft: PIN, kind: ConnKind::Pin, target: "6536.dat", hole: ConnKind::PinHole },
        SnapCase { label: "axle in cross block", shaft: AXLE, kind: ConnKind::Axle, target: "6536.dat", hole: ConnKind::AxleHole },
    ];
    fresh(app);
    let missing: Vec<String> = cases
        .iter()
        .flat_map(|c| [instances_from_lines(&[c.shaft])[0].name.clone(), c.target.to_string()])
        .filter(|n| app.lib.part(n).missing)
        .collect();
    if !missing.is_empty() {
        st.add("technic_snap", true, format!("skipped: {} missing from the parts library", missing.join(", ")));
        return;
    }
    // Does a `kind` connector of part `line` go through `hole`: the rule connectivity uses (same
    // line, same direction, lengths overlapping), not only the end of the shaft on the hole's point?
    fn seated(app: &mut App, line: usize, kind: ConnKind, hole: &crate::ldraw::Conn) -> bool {
        let Some(i) = app.instances.iter().find(|i| i.line == line).cloned() else { return false };
        world_conns(&mut app.lib, &i).iter().any(|c| c.kind == kind && c.joins_axially(hole))
    }
    let mut bad: Vec<String> = Vec::new();
    let mut good = 0;
    for case in &cases {
        let shaft = instances_from_lines(&[case.shaft])[0].clone();
        let shaft_axis = world_conns(&mut app.lib, &shaft).into_iter().find(|c| c.kind == case.kind).map(|c| c.axis);
        for mode in ["drop", "drop turned over", "drop tilted 30", "drop tilted 60", "connect tool"] {
            let label = case.label;
            fresh(app);
            let fixed = app.add_part(case.target, Mat4::IDENTITY, 4);
            let fi = app.instances.iter().find(|i| i.line == fixed).cloned().unwrap();
            let hole = world_conns(&mut app.lib, &fi).into_iter().filter(|c| c.kind == case.hole).max_by(|a, b| a.pos.x.total_cmp(&b.pos.x));
            let Some(hole) = hole else {
                bad.push(format!("{label} {mode}: {} has no {:?} connector", case.target, case.hole));
                continue;
            };
            // At the end of the hole you see: the file may list its other end.
            let (_, rd) = app.ray_at(app.to_screen(hole.pos).map_or(egui::Pos2::ZERO, |p| p.0));
            let mouth = if hole.axis.dot(rd) < 0.0 { hole.hi } else { hole.lo };
            let Some((at, _)) = app.to_screen(hole.pos + hole.axis * mouth) else {
                bad.push(format!("{label} {mode}: the hole is off screen"));
                continue;
            };
            let placed = if mode == "connect tool" {
                // The loose part lies far from the fixed one, turned off-axis; click its shaft, then the hole.
                let far = Mat4::from_translation(Vec3::new(140.0, -90.0, 100.0)) * Mat4::from_rotation_x(0.7) * shaft.m;
                let l = app.add_part(&shaft.name, far, 1);
                let end = app.tool_spots().into_iter().find(|s| s.0.line == l && s.0.conn.kind == case.kind);
                match end.and_then(|s| app.to_screen(s.0.at)) {
                    Some((from, _)) => {
                        let first = app.connect_click(from);
                        // The marks lie at the hole's ends, the hole's own point where its drawing has it (LDraw's
                        // beams: in the middle): click the mark nearest to that, a clear one rather than a faint one.
                        let marks = app.tool_spots().into_iter().filter(|(s, _)| s.line == fixed && s.conn.kind == case.hole && (s.at - hole.pos).cross(hole.axis).length() < 1.0).collect::<Vec<_>>();
                        let on = marks.iter().filter_map(|(s, faint)| Some((app.to_screen(s.at)?.0, if *faint { 6.0 } else { 0.0 })));
                        let mark = on.min_by(|a, b| (a.0.distance(at) + a.1).total_cmp(&(b.0.distance(at) + b.1)));
                        let joined = mark.is_some_and(|m| app.connect_click(m.0));
                        (!first && joined).then_some(l)
                    }
                    None => None,
                }
            } else {
                // "drop": the shaft turned onto the hole's axis (the part stands along Y, the hole may
                // not); "drop turned over": the same, pointing the other way along it; "tilted":
                // the drop leaned 30° / 60° off that axis (pins and axles turn by themselves from any angle).
                let rot = match shaft_axis {
                    Some(a) => {
                        let same = if a.dot(hole.axis) < 0.0 { -hole.axis } else { hole.axis };
                        let to = if mode == "drop turned over" { -same } else { same };
                        let lean = match mode {
                            "drop tilted 30" => 30f32.to_radians(),
                            "drop tilted 60" => 60f32.to_radians(),
                            _ => 0.0,
                        };
                        Mat4::from_axis_angle(hole.axis.any_orthonormal_vector(), lean)
                            * Mat4::from_quat(glam::Quat::from_rotation_arc(a.normalize(), to.normalize()))
                            * shaft.m
                    }
                    None => shaft.m,
                };
                app.placing = Some(shaft.name.clone());
                app.ghost = app.snap(&shaft.name, rot, at, None, &[]);
                let l = app.place_ghost();
                app.placing = None;
                app.ghost = None;
                l
            };
            let Some(l) = placed else {
                bad.push(format!("{label} {mode}: nothing was placed or joined ({})", app.status));
                continue;
            };
            let on_hole = seated(app, l, case.kind, &hole);
            let warns: Vec<String> = app.warnings.iter().map(|w| format!("{}: {}", w.kind, w.text)).collect();
            if on_hole && warns.is_empty() {
                good += 1;
            } else {
                let part = app.doc.part(l).map(|p| p.m).unwrap_or_default();
                bad.push(format!("{label} {mode}: seated {on_hole} at {:.1} along {:.2}, the hole at {:.1} along {:.2} ({:?}), warnings [{}]", part.w_axis.truncate(), part.x_axis.truncate(), hole.pos, hole.axis, (hole.lo, hole.hi), warns.join("; ")));
            }
        }
    }
    let total = cases.len() * 5;
    st.add(
        "technic_snap",
        bad.is_empty(),
        if bad.is_empty() {
            format!("{good} of {total} ok: drops (straight, turned over, leaned 30° and 60° and turned onto the axis) and Connect-tool joins seat without warnings (pin and axle in a beam, axle in a bush, 8t and 24t gears, pin and axle in a cross block)")
        } else {
            format!("{good} of {total} ok | {}", bad.join(" | "))
        },
    );
}
pub fn run_tools(app: &mut App, st: &mut SelfTest) {
    use crate::tools::{ColourSet, GridSize, Handle, RenderBg, SelectMode, Tool};
    use std::f32::consts::FRAC_PI_2;
    let t = |x: f32, y: f32, z: f32| Mat4::from_translation(Vec3::new(x, y, z));
    // A camera-facing point on a brick: its front lower face.
    let face = Vec3::new(0.0, 16.0, 19.0);

    // --- Select: click, shift-click, connected / same-colour modes, box select
    fresh(app);
    let a = app.add_part("3001.dat", t(-100.0, -24.0, 0.0), 4);
    let b = app.add_part("3001.dat", t(-100.0, -48.0, 0.0), 4);
    let c = app.add_part("3003.dat", t(100.0, -24.0, 0.0), 1);
    let a_face = screen(app, a, face);
    let c_face = screen(app, c, Vec3::new(0.0, 16.0, 19.0));
    app.click_select(a_face, false);
    let one = app.selection == vec![a];
    app.click_select(c_face, true);
    let two = app.selection.len() == 2 && app.selection.contains(&c);
    app.tools.select_mode = SelectMode::Connected;
    app.click_select(a_face, false);
    let connected = app.selection.len() == 2 && app.selection.contains(&b) && !app.selection.contains(&c);
    app.tools.select_mode = SelectMode::SameColour;
    app.click_select(c_face, false);
    let same_col = app.selection == vec![c];
    app.tools.select_mode = SelectMode::Single;
    // All three in view, also in a narrow window.
    app.fit_view();
    let view = app.view_rect;
    app.box_select(view, false);
    let boxed = app.selection.len() == 3;
    st.add(
        "tool_select",
        one && two && connected && same_col && boxed,
        format!("click {one}, shift-click adds {two}, connected group {connected}, same colour {same_col}, box select all {boxed}"),
    );

    // --- Rotation direction: R / rotate-right turns clockwise seen from above
    fresh(app);
    let r = app.add_part("3001.dat", t(0.0, -24.0, 0.0), 4);
    let marked = Vec3::new(30.0, 0.0, 10.0); // a stud on the brick's +X end
    app.selection = vec![r];
    app.rotate_selection(Vec3::Y, FRAC_PI_2); // what R does
    let cw = app.doc.part(r).unwrap().m.transform_point3(marked);
    app.undo();
    app.selection = vec![r];
    app.rotate_selection(Vec3::Y, -FRAC_PI_2); // Shift+R
    let ccw = app.doc.part(r).unwrap().m.transform_point3(marked);
    app.undo();
    let back = app.doc.part(r).unwrap().m.transform_point3(marked);
    // 1x2 brick: its studs land back on the stud grid after a quarter turn.
    let s12 = app.add_part("3004.dat", t(100.0, -24.0, 0.0), 14);
    app.selection = vec![s12];
    app.rotate_selection(Vec3::Y, FRAC_PI_2);
    let m12 = app.doc.part(s12).unwrap().m;
    let on_grid = [Vec3::new(-10.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0)].iter().all(|p| {
        let w = m12.transform_point3(*p);
        ((w.x - 10.0) / 20.0).fract().abs() < 1e-3 && ((w.z - 10.0) / 20.0).fract().abs() < 1e-3
    });
    st.add(
        "rotate_cw",
        close(cw, Vec3::new(10.0, -24.0, -30.0)) && close(ccw, Vec3::new(-10.0, -24.0, 30.0)) && close(back, Vec3::new(30.0, -24.0, 10.0)) && on_grid,
        format!("marked stud (30,-24,10) -> clockwise from above {cw:?} (expected (10,-24,-30)), counter-clockwise {ccw:?}; undo back {back:?}; 1x2 studs back on the grid {on_grid}"),
    );

    // --- Orbit: drag right turns the model's front to the right, drag down tips it toward you
    let probe = app.cam.target + app.cam.dir() * app.cam.dist * 0.3;
    let p0 = app.to_screen(probe).map(|p| p.0).unwrap_or_default();
    app.orbit(40.0, 0.0);
    let p1 = app.to_screen(probe).map(|p| p.0).unwrap_or_default();
    app.orbit(-40.0, 40.0);
    let p2 = app.to_screen(probe).map(|p| p.0).unwrap_or_default();
    app.orbit(0.0, -40.0);
    st.add(
        "orbit",
        p1.x > p0.x && p2.y > p0.y,
        format!("front point moved {:.0} px right on a right drag and {:.0} px down on a down drag", p1.x - p0.x, p2.y - p0.y),
    );

    // --- Hinge: typed angle and steps about a chosen axis, undoable
    fresh(app);
    let h = app.add_part("3001.dat", t(0.0, -24.0, 0.0), 4);
    app.selection = vec![h];
    app.tools.axis = 1;
    app.hinge(45.0);
    let x45 = app.doc.part(h).unwrap().m.x_axis.truncate();
    app.tools.axis = 0;
    app.hinge(90.0);
    let tilted = app.doc.part(h).unwrap().m.y_axis.truncate();
    app.undo();
    app.undo();
    let restored = app.doc.part(h).unwrap().m.abs_diff_eq(t(0.0, -24.0, 0.0), 1e-4);
    let s = std::f32::consts::FRAC_1_SQRT_2;
    st.add(
        "tool_hinge",
        close(x45, Vec3::new(s, 0.0, -s)) && tilted.y.abs() < 1e-3 && restored,
        format!("45 deg about Y (up) gives x-axis {x45:?}; 90 deg about X tips it ({tilted:?}); two undos restore {restored}"),
    );

    // --- Move: along an axis by a typed offset
    let start = pos(app, h);
    app.selection = vec![h];
    app.move_along(1, 8.0);
    let up = pos(app, h);
    app.move_along(0, 20.0);
    let right = pos(app, h);
    app.undo();
    app.undo();
    st.add(
        "tool_move",
        close(up, start + Vec3::new(0.0, -8.0, 0.0)) && close(right, up + Vec3::X * 20.0) && close(pos(app, h), start),
        format!("+8 LDU along Y (up) -> {up:?}; +20 along X -> {right:?}; undo back {:?}", pos(app, h)),
    );

    // --- Clone: stacked copy, connected, one undo step
    app.selection = vec![h];
    app.tools.clone_stack = true;
    let made = app.clone_selected();
    let copy = app.selection.first().copied().unwrap_or(usize::MAX);
    let copy_y = pos(app, copy).y;
    let loose = app.warnings.iter().filter(|w| w.kind == "Not connected").count();
    let n_after = app.instances.len();
    app.undo();
    st.add(
        "tool_clone",
        made == 1 && copy_y == -48.0 && loose == 0 && n_after == 2 && app.instances.len() == 1,
        format!("cloned {made} part on top (y={copy_y}), {loose} unconnected; undo leaves {} part", app.instances.len()),
    );

    // --- Hide: hidden parts aren't drawn or picked; Show all; undo; file text unchanged
    fresh(app);
    let ha = app.add_part("3001.dat", t(-60.0, -24.0, 0.0), 4);
    let _hb = app.add_part("3001.dat", t(60.0, -24.0, 0.0), 2);
    let ha_face = screen(app, ha, face);
    let text_before = app.doc.serialize();
    app.set_hidden(&[ha], true);
    let vis = app.instances.iter().filter(|i| app.visible(i)).count();
    let (o, d) = app.ray_at(ha_face);
    let picked_hidden = app.pick(o, d).is_some_and(|p| p.0 == ha);
    let text_same = app.doc.serialize() == text_before;
    app.show_all();
    let vis_all = app.instances.iter().filter(|i| app.visible(i)).count();
    app.undo();
    let hidden_again = app.doc.part(ha).unwrap().hidden;
    st.add(
        "tool_hide",
        vis == 1 && !picked_hidden && vis_all == 2 && hidden_again && text_same,
        format!("after hiding: {vis} visible, hidden part pickable {picked_hidden}, saved text unchanged {text_same}; Show all: {vis_all} visible; undo hides it again {hidden_again}"),
    );

    // --- Connect: click an anti-stud on one brick, then a stud on another
    fresh(app);
    let base = app.add_part("3001.dat", t(0.0, -24.0, 0.0), 4);
    let mover = app.add_part("3003.dat", t(120.0, -24.0, 40.0), 1);
    app.tools.tool = Tool::Connect;
    let conns = app.visible_connectors();
    let anti = conns.iter().filter(|(l, c)| *l == mover && c.kind == ConnKind::AntiStud).max_by(|x, y| (x.1.pos.z + x.1.pos.x).total_cmp(&(y.1.pos.z + y.1.pos.x))).map(|x| x.1);
    let stud = conns.iter().filter(|(l, c)| *l == base && c.kind == ConnKind::Stud).max_by(|x, y| (x.1.pos.z + x.1.pos.x).total_cmp(&(y.1.pos.z + y.1.pos.x))).map(|x| x.1);
    let mut joined = false;
    if let (Some(an), Some(su)) = (anti, stud) {
        let pa = app.to_screen(an.pos).map(|p| p.0).unwrap_or_default();
        let pb = app.to_screen(su.pos).map(|p| p.0).unwrap_or_default();
        app.connect_click(pa);
        joined = app.connect_click(pb);
    }
    let moved_to = pos(app, mover);
    let loose = app.warnings.iter().filter(|w| w.kind == "Not connected").count();
    app.undo();
    let undone = close(pos(app, mover), Vec3::new(120.0, -24.0, 40.0));
    app.tools.tool = Tool::Select;
    st.add(
        "tool_connect",
        joined && moved_to.y == -48.0 && loose == 0 && undone,
        format!("joined {joined}: 2x2 brick moved onto the 2x4 (now at {moved_to:?}), {loose} unconnected; undo puts it back {undone}"),
    );

    // --- Glue: two bricks apart, one dragged with the mouse and lined up with a third
    fresh(app);
    let one = app.add_part("3003.dat", t(0.0, -24.0, 0.0), 4);
    let two = app.add_part("3003.dat", t(200.0, -72.0, 60.0), 1);
    let third = app.add_part("3003.dat", t(-300.0, -24.0, 0.0), 2);
    let glued = app.glue_lines(&[one, two]);
    app.selection = vec![one];
    let from = app.to_screen(pos(app, one)).map(|p| p.0).unwrap_or_default();
    let mut apart = Vec::new();
    for snap in [true, false] {
        app.tools.snap_on = snap;
        app.start_part_drag(one, Vec3::ZERO);
        app.update_part_drag(from + egui::vec2(90.0, 30.0));
        let moved = app.drag.take().is_some_and(|d| d.moved);
        app.changed();
        apart.push((moved, pos(app, two) - pos(app, one)));
    }
    app.tools.snap_on = true;
    let low = pos(app, one).y;
    app.selection = vec![third, one, two];
    app.align_selection(0, false);
    let lined = (pos(app, one).x - pos(app, third).x).abs().min((pos(app, two).x - pos(app, third).x).abs());
    apart.push((lined < 0.1, pos(app, two) - pos(app, one)));
    st.add(
        "tool_glue",
        glued && low == -24.0 && apart.iter().all(|(moved, d)| *moved && close(*d, Vec3::new(200.0, -48.0, 60.0))),
        format!("glued {glued}; dragged with Snap, without it, and aligned (moved, apart): {apart:?}"),
    );

    // --- Collision toggle: overlapping parts drawn red only when on
    fresh(app);
    let ca = app.add_part("3001.dat", t(0.0, -24.0, 0.0), 4);
    let _cb = app.add_part("3001.dat", t(20.0, -24.0, 0.0), 1);
    let on = app.colliding_lines().len();
    let look_on = app.look_for(ca, &Default::default(), &app.colliding_lines());
    app.tools.collisions_on = false;
    let off = app.colliding_lines().len();
    app.tools.collisions_on = true;
    st.add(
        "tool_collision",
        on == 2 && look_on == crate::render::Look::Colliding && off == 0,
        format!("collision display on: {on} parts drawn red ({look_on:?}); off: {off}"),
    );

    // --- Snap toggle: with snap a brick stacks on a stud; without, it stays on the ground grid
    fresh(app);
    let sb = app.add_part("3001.dat", t(0.0, -24.0, 0.0), 4);
    let top = app.doc.part(sb).unwrap().m.transform_point3(Vec3::new(10.0, 0.0, 10.0));
    let sp = app.to_screen(top).map(|p| p.0).unwrap_or_default();
    let with = app.snap("3001.dat", Mat4::IDENTITY, sp, None, &[]).map(|m| m.w_axis.y);
    app.tools.snap_on = false;
    let without = app.snap("3001.dat", Mat4::IDENTITY, sp, None, &[]).map(|m| m.w_axis.y);
    app.tools.snap_on = true;
    st.add(
        "tool_snap",
        with == Some(-48.0) && without == Some(-24.0),
        format!("snap on: lands at y={with:?} (on the studs); snap off: y={without:?} (on the ground)"),
    );

    // --- Grid sizes change the arrow-key steps
    app.selection = vec![sb];
    let mut steps = Vec::new();
    for (g, on) in [(GridSize::Coarse, true), (GridSize::Medium, true), (GridSize::MediumPlate, true), (GridSize::Fine, true), (GridSize::Medium, false)] {
        app.tools.grid = g;
        app.tools.grid_on = on;
        let before = pos(app, sb);
        app.move_selection(1, 0, 0, false);
        app.move_selection(0, 0, 1, false);
        let d = pos(app, sb) - before;
        steps.push((d.x.abs() + d.z.abs(), -d.y));
    }
    app.tools.grid = GridSize::Medium;
    app.tools.grid_on = true;
    st.add(
        "tool_grid",
        steps == vec![(20.0, 24.0), (10.0, 12.0), (10.0, 8.0), (1.0, 1.0), (1.0, 1.0)],
        format!("(sideways, up) step per key for coarse, medium, medium plate, fine, grid off (Studio's grid table): {steps:?}"),
    );

    // --- Render: picture of the current view with a chosen background
    app.tools.render_scale = 1;
    app.tools.render_bg = RenderBg::Dark;
    let img = app.render_view_image();
    let corner_dark = img.get_pixel(0, 0).0 == RenderBg::Dark.rgba();
    let drawn = img.pixels().filter(|p| p.0 != RenderBg::Dark.rgba()).count();
    app.tools.render_bg = RenderBg::Transparent;
    let path = tmp("render.png");
    let saved = app.render_png(&path);
    let reread = image::open(&path).map(|i| i.into_rgba8().get_pixel(0, 0).0[3]).unwrap_or(255);
    let _ = std::fs::remove_file(&path);
    st.add(
        "tool_render",
        corner_dark && drawn > 500 && saved.is_ok() && reread == 0,
        format!("{}x{} picture, dark background {corner_dark}, {drawn} model pixels; transparent PNG saved {:?}, corner alpha {reread}", img.width(), img.height(), saved),
    );

    // --- Stability: a floating part is marked; marks clear after an edit
    let fl = app.add_part("3003.dat", t(200.0, -120.0, 200.0), 14);
    app.tools.tool = Tool::Stability;
    let marked_n = app.run_stability();
    let is_marked = app.tools.unstable.as_ref().is_some_and(|u| u.contains(&fl));
    let look = app.look_for(fl, &Default::default(), &Default::default());
    app.undo();
    st.add(
        "tool_stability",
        marked_n == 1 && is_marked && look == crate::render::Look::Unstable && app.tools.unstable.is_none(),
        format!("{marked_n} part marked (the floating 2x2: {is_marked}, drawn {look:?}); marks cleared after the next edit"),
    );
    app.tools.tool = Tool::Select;

    // --- Movement: a gear turned by hand turns the one it meets a third as far; a brick is held fast; the
    //     model itself stays as it is
    fresh(app);
    for (name, lines) in [
        ("st-beam", "Self-test Beam\n0 !BC_CONN PinHole 0 0 -10 0 0 1 0 20\n0 !BC_CONN PinHole 40 0 -10 0 0 1 0 20"),
        ("st-axle", "Technic Axle\n0 !BC_CONN Axle 0 0 -10 0 0 1 0 40"),
        ("st-gear8", "Technic Gear  8 Tooth\n0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20"),
        ("st-gear24", "Technic Gear 24 Tooth\n0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20"),
    ] {
        app.lib.put_virtual(&format!("{name}.dat"), format!("0 {lines}\n4 16 -30 -30 0 30 -30 0 30 30 9 -30 30 9\n").into_bytes());
    }
    let brick = app.add_part("st-beam.dat", t(0.0, 0.0, 0.0), 4);
    for x in [0.0, 40.0] {
        app.add_part("st-axle.dat", t(x, 0.0, 0.0), 0);
    }
    let small_line = app.add_part("st-gear8.dat", t(0.0, 0.0, 20.0), 7);
    let big = app.add_part("st-gear24.dat", t(40.0, 0.0, 20.0), 7);
    app.set_tool(Tool::Motion);
    let [brick, small] = [brick, small_line].map(|l| app.instances.iter().position(|i| i.line == l).unwrap_or(usize::MAX));
    app.turn_by_hand(brick);
    let held = app.motion().mech.is_none();
    app.turn_by_hand(small);
    let still = app.view_items().len();
    let moved = app.run_motion(0.25).unwrap_or_default();
    let turned = |line: usize| {
        let of = |v: &[crate::ldraw::Instance]| v.iter().find(|i| i.line == line).map_or(Mat4::ZERO, |i| i.m);
        let d = of(&moved) * of(&app.instances).inverse();
        d.x_axis.y.atan2(d.x_axis.x).to_degrees()
    };
    let (a, b) = (turned(small_line), turned(big));
    app.set_tool(Tool::Select);
    let after = app.view_items().len();
    st.add(
        "tool_movement",
        held && still == 1 && moved.len() == 4 && (a.abs() - 45.0).abs() < 0.5 && (a + 3.0 * b).abs() < 0.5 && after == 5,
        format!("the brick is held fast {held}; {} parts move, {still} stands still; the 8-tooth gear turned {a:.1} degrees and the 24-tooth one {b:.1}; {after} parts as built afterwards", moved.len()),
    );
    // A shock absorber on a frame, with an arm on its lower eye that is pulled with the mouse.
    fresh(app);
    for (name, lines) in [
        ("4255", "~Cylinder\n4 16 -8 -8 0 8 -8 0 8 58 0 -8 58 0"),
        ("4254", "~Rod\n4 16 -4 -80 0 4 -80 0 4 8 0 -4 8 0"),
        ("70038", "~Spring\n4 16 -8 0 0 8 0 0 8 44 0 -8 44 0"),
        ("73129", "Technic Shock Absorber\n1 16 0 56 0 1 0 0 0 1 0 0 0 1 70038.dat\n1 16 0 110 0 1 0 0 0 1 0 0 0 1 4254.dat\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 4255.dat\n0 !BC_CONN PinHole 0 0 -10 0 0 1 0 20\n0 !BC_CONN PinHole 0 110 -10 0 0 1 0 20"),
        ("st-tower", "Self-test Tower\n4 16 -60 -40 -20 60 -40 -20 60 40 -20 -60 40 -20\n4 16 -60 -40 -60 60 -40 -60 60 40 -60 -60 40 -60\n0 !BC_CONN PinHole 0 0 -30 0 0 1 0 20"),
        ("st-pin", "Self-test Pin\n0 !BC_CONN Pin 0 0 -40 0 0 1 0 80"),
        ("st-wheel", "Wheel\n4 16 -40 -40 30 40 -40 30 40 40 30 -40 40 30\n0 !BC_CONN PinHole 0 0 10 0 0 1 0 20"),
    ] {
        app.lib.put_virtual(&format!("{name}.dat"), format!("0 {lines}\n").into_bytes());
    }
    let shock = app.add_part("73129.dat", t(0.0, 0.0, 0.0), 0);
    app.add_part("st-tower.dat", t(0.0, 0.0, 0.0), 4);
    app.add_part("st-pin.dat", t(0.0, 0.0, 0.0), 0);
    app.add_part("st-pin.dat", t(0.0, 110.0, 0.0), 0);
    app.add_part("st-wheel.dat", t(0.0, 110.0, 0.0), 0);
    app.set_tool(Tool::Motion);
    app.motion();
    let from = app.to_screen(Vec3::new(0.0, 110.0, 30.0));
    let up = app.to_screen(Vec3::new(0.0, 60.0, 30.0));
    let now = |app: &mut App| app.motion().mech.as_ref().and_then(|m| m.squeezes().first().map(|s| s.now)).unwrap_or(-1.0);
    let (mut pulled, mut back) = (-1.0, -1.0);
    if let (Some((from, _)), Some((up, _))) = (from, up) {
        app.motion_grab(from);
        app.motion_pull(up);
        (0..60).for_each(|_| drop(app.run_motion(1.0 / 60.0)));
        pulled = now(app);
        app.motion_let_go();
        (0..120).for_each(|_| drop(app.run_motion(1.0 / 60.0)));
        back = now(app);
    }
    let drawn = app.view_items().len();
    app.set_tool(Tool::Select);
    st.add("tool_movement_spring", pulled > 19.0 && back.abs() < 0.5 && shock > 0, format!("pulled up with the mouse the spring gave way by {pulled:.1} of 20 and went back to {back:.1}; {drawn} parts stand still"));

    // --- Play: a box on four wheels, one axle with a motor, driven for two seconds
    fresh(app);
    let solid = |a: [i32; 3], b: [i32; 3]| -> String {
        let q = |p: [[i32; 3]; 4]| format!("4 16 {}\n", p.iter().flatten().map(|x| x.to_string()).collect::<Vec<_>>().join(" "));
        let side = |k: usize, at: i32| {
            let (u, v) = ((k + 1) % 3, (k + 2) % 3);
            q([(a[u], a[v]), (b[u], a[v]), (b[u], b[v]), (a[u], b[v])].map(|(x, y)| {
                let mut p = [at; 3];
                (p[u], p[v]) = (x, y);
                p
            }))
        };
        (0..3).flat_map(|k| [side(k, a[k]), side(k, b[k])]).collect()
    };
    let round: String = (0..24)
        .flat_map(|k| [-8, 8].map(|z| (k, z)))
        .map(|(k, z)| {
            let p = |k: i32| (k as f32 / 24.0 * std::f32::consts::TAU).sin_cos();
            let ((a, b), (c, d)) = (p(k), p(k + 1));
            format!("3 16 0 0 {z} {} {} {z} {} {} {z}\n", 40.0 * a, 40.0 * b, 40.0 * c, 40.0 * d)
        })
        .collect();
    for (name, text) in [
        ("st-frame", format!("Self-test Frame\n{}0 !BC_CONN PinHole -80 0 -30 0 0 1 0 60\n0 !BC_CONN PinHole 80 0 -30 0 0 1 0 60\n0 !BC_CONN AntiStud 80 0 10 0 0 1", solid([-100, -40, -30], [100, 0, 30]))),
        ("st-motor", "Self-test Motor\n0 !BC_CONN Stud 0 0 10 0 0 -1\n0 !BC_CONN AxleHole 0 0 10 0 0 1 0 20".into()),
        ("st-axle", format!("Self-test Axle\n{}0 !BC_CONN Axle 0 0 -60 0 0 1 0 120", solid([-6, -6, -60], [6, 6, 60]))),
        ("st-tyre", format!("Wheel 80 with Tyre\n{round}0 !BC_CONN AxleHole 0 0 -8 0 0 1 0 16")),
    ] {
        app.lib.put_virtual(&format!("{name}.dat"), format!("0 {text}\n").into_bytes());
    }
    app.add_part("st-frame.dat", t(0.0, 0.0, 0.0), 4);
    app.add_part("st-motor.dat", t(80.0, 0.0, 0.0), 71);
    for x in [-80.0, 80.0] {
        app.add_part("st-axle.dat", t(x, 0.0, 0.0), 0);
        for z in [-50.0, 50.0] {
            app.add_part("st-tyre.dat", t(x, 0.0, z), 0);
        }
    }
    app.mode = crate::Mode::Play;
    let drive = |app: &mut App, ahead: f64, brake: bool| {
        for _ in 0..120 {
            app.play().run(1.0 / 60.0, &crate::play::Wish { ahead, brake, ..Default::default() });
        }
        app.play().gone()[0] / 20.0
    };
    let gone = drive(app, 1.0, false);
    let speed = app.play().car.as_ref().map_or(0.0, |c| c.speed());
    drive(app, 0.0, true);
    let after = app.play().car.as_ref().map_or(1.0, |c| c.speed());
    app.play().restart();
    let start = app.play().gone()[0];
    // Without a graphics card there is no picture to look at.
    let seen = app.play_picture([300, 200]).map(|p| p.pixels().filter(|p| p[0] as u32 > 2 * p[1] as u32 && p[0] > 60).count());
    let trouble = app.play().trouble.join(" ");
    app.mode = crate::Mode::Build;
    st.add(
        "play_drives",
        gone > 30.0 && speed > 0.2 && after.abs() < 0.001 && start.abs() < 0.1 && trouble.is_empty() && seen.as_ref().map_or(true, |n| *n > 300),
        format!("{gone:.1} studs in two seconds, at {speed:.2} m/s; with the brake {after:.3} m/s; put back at {start:.1}; its red frame in the picture: {seen:?} pixels; {trouble}"),
    );

    // --- The example car drives straight on, and turns the way it is steered
    if app.lib.root.is_some() {
        app.load_car();
        app.mode = crate::Mode::Play;
        let go = |app: &mut App, right: f64| {
            app.play().restart();
            for _ in 0..if right == 0.0 { 120 } else { 60 } {
                app.play().run(1.0 / 60.0, &crate::play::Wish { ahead: 1.0, right, ..Default::default() });
            }
            app.play().gone()
        };
        let [straight, right, left] = [0.0, 1.0, -1.0].map(|r| go(app, r));
        let (parts, steps, trouble) = (app.instances.len(), app.step_count(), app.play().trouble.join(" "));
        app.mode = crate::Mode::Build;
        st.add(
            "example_car",
            parts == 62 && steps == 12 && straight[0] > 1000.0 && straight[1].abs() < 20.0 && straight[2].abs() < 1.0 && right[2] > 20.0 && (left[2] + right[2]).abs() < 3.0 && trouble.is_empty(),
            format!("{parts} parts, {steps} steps; straight on {straight:.1?}; to the right {right:.1?}; to the left {left:.1?}; {trouble}"),
        );
    }

    // --- Clutch power: a tower held by one stud is marked, the brick on top is clear; a
    //     brick seated on four studs holds
    fresh(app);
    let base = app.add_part("3001.dat", t(0.0, 0.0, 0.0), 15);
    let tower: Vec<usize> = (1..=3).map(|k| app.add_part("3003.dat", t(40.0, -24.0 * k as f32, 20.0), 4)).collect();
    let (w1, c1) = app.run_clutch_test();
    let top_clear = app.clutch_colour(tower[2]) == Some(crate::clutch::FINE_COLOUR);
    let joint_marked = [base, tower[0]].iter().any(|l| app.clutch_colour(*l).is_some_and(|k| k != crate::clutch::FINE_COLOUR));
    let top_at = app.instances.iter().position(|i| i.line == tower[2]).unwrap_or(usize::MAX);
    let look = app.look_at(top_at, &Default::default(), &Default::default());
    fresh(app);
    app.add_part("3001.dat", t(0.0, 0.0, 0.0), 15);
    app.add_part("3003.dat", t(-20.0, -24.0, 0.0), 4);
    let (w2, c2) = app.run_clutch_test();
    app.add_part("3003.dat", t(-20.0, -48.0, 0.0), 4);
    let cleared = app.tools.clutch.is_none();
    st.add(
        "tool_clutch_power",
        w1 + c1 >= 1 && top_clear && joint_marked && look == crate::render::Look::Paint(crate::clutch::FINE_COLOUR) && w2 + c2 == 0 && cleared,
        format!("one-stud tower: {w1} warning(s), {c1} caution(s), joint marked {joint_marked}, top brick clear {top_clear} ({look:?}); seated brick: {w2}/{c2}; marks cleared after an edit {cleared}"),
    );

    // --- Centre of mass: a staircase of 2x4 bricks each shifted 3 studs balances with two
    //     steps (centre 30 LDU off a 40 LDU half-width) and tips with three (60 LDU off)
    fresh(app);
    app.add_part("3001.dat", t(0.0, 0.0, 0.0), 15);
    app.add_part("3001.dat", t(60.0, -24.0, 0.0), 4);
    app.run_clutch_test();
    let two = app.tools.tipping.clone().unwrap_or_default();
    app.add_part("3001.dat", t(120.0, -48.0, 0.0), 4);
    let tip_cleared = app.tools.tipping.is_none();
    app.run_clutch_test();
    let three = app.tools.tipping.clone().unwrap_or_default();
    let r2 = two.first().map(|t| t.ratio).unwrap_or(f32::NAN);
    let r3 = three.first().map(|t| t.ratio).unwrap_or(f32::NAN);
    st.add(
        "tool_centre_of_mass",
        two.len() == 1 && !two[0].tips() && (r2 - 0.75).abs() < 0.05 && tip_cleared && three.len() == 1 && three[0].tips() && (r3 - 1.5).abs() < 0.05 && three[0].parts.len() == 3,
        format!("two steps: {} structure(s), ratio {r2:.3}; marks cleared after an edit {tip_cleared}; three steps: {} structure(s), ratio {r3:.3}, tips {}", two.len(), three.len(), three.first().is_some_and(|t| t.tips())),
    );

    // --- Hinge about the joint: a 2x2 brick on one stud turns about that stud
    fresh(app);
    app.add_part("3001.dat", t(0.0, 0.0, 0.0), 15);
    let hb = app.add_part("3003.dat", t(40.0, -24.0, 20.0), 4);
    app.selection = vec![hb];
    app.tools.axis = 1;
    app.tools.hinge_on_joint = true;
    let joint = app.hinge_joint();
    app.hinge(90.0);
    app.tools.hinge_on_joint = false;
    let c = pos(app, hb);
    let r = ((c.x - 30.0).powi(2) + (c.z - 10.0).powi(2)).sqrt();
    let moved = (c.x - 40.0).abs() + (c.z - 20.0).abs() > 5.0;
    let still_on = app.warnings.iter().all(|w| !w.lines.contains(&hb) || w.kind == "Collision");
    st.add(
        "tool_hinge_joint",
        joint.is_some_and(|(p, _)| (p.x - 30.0).abs() < 0.5 && (p.z - 10.0).abs() < 0.5) && moved && (r - 200f32.sqrt()).abs() < 0.5 && still_on,
        format!("joint {joint:?}; the brick's origin went from (40, 20) to ({:.1}, {:.1}), {r:.2} from the stud; still attached {still_on}", c.x, c.z),
    );

    // --- Instruction: switches view, exports the PDF
    app.load_demo();
    app.set_tool(Tool::Instruction);
    let in_mode = app.mode == crate::Mode::Instructions && app.step == 0;
    let pdf = export::pages_pdf(&mut app.ed.lib, &app.ed.doc, &app.ed.ins, "Tool test");
    let pages = export::count_pages(&pdf);
    app.set_tool(Tool::Select);
    st.add(
        "tool_instruction",
        in_mode && pdf.starts_with(b"%PDF") && pages == app.step_count() + 2 && app.mode == crate::Mode::Build,
        format!("instruction view {in_mode}, PDF {pages} pages, back to Build {}", app.mode == crate::Mode::Build),
    );

    // --- Mosaic: picture -> flat 1x1 plates in the nearest colours, one undo step
    fresh(app);
    let mut img = image::RgbaImage::new(8, 4);
    for (x, _, px) in img.enumerate_pixels_mut() {
        *px = if x < 4 { image::Rgba([180, 0, 0, 255]) } else { image::Rgba([30, 90, 168, 255]) };
    }
    let n = app.make_mosaic(&img, 8, ColourSet::Basic, false);
    let reds = app.doc.lines.iter().filter(|l| matches!(l, Line::Part(p) if p.color == 4 && p.name == "3024.dat")).count();
    let blues = app.doc.lines.iter().filter(|l| matches!(l, Line::Part(p) if p.color == 1)).count();
    let flat = app.instances.iter().filter(|i| i.name == "3024.dat").all(|i| i.m.w_axis.y == -24.0);
    let backing = app.instances.iter().filter(|i| i.name == "3022.dat").count();
    let loose = app.warnings.iter().filter(|w| w.kind != "Missing part").count();
    // A full-width picture stays quick to place and check.
    let mut big = image::RgbaImage::new(96, 96);
    for (x, y, px) in big.enumerate_pixels_mut() {
        *px = image::Rgba([(x * 2) as u8, (y * 2) as u8, 128, 255]);
    }
    let t0 = std::time::Instant::now();
    app.undo();
    let big_n = app.make_mosaic(&big, 96, ColourSet::AllSolid, false);
    let big_ms = t0.elapsed().as_millis();
    let big_loose = app.warnings.iter().filter(|w| w.kind == "Not connected").count();
    app.undo();
    st.add(
        "tool_mosaic",
        n == 32 && reds == 16 && blues == 16 && flat && backing > 0 && loose == 0 && big_n == 9216 && big_loose == 0 && app.instances.is_empty(),
        format!("{n} pixel plates ({reds} red, {blues} blue) flat on {backing} backing plates, {loose} warnings; a 96x96 picture placed and checked in {big_ms} ms ({big_n} pixels, {big_loose} loose); undo removes it all ({} left)", app.instances.len()),
    );

    // --- Import 3D model (Studio's sculpture): a sphere -> bricks on the grid, a step per
    //     layer, one undo step; then .mo export reads back the same; Debug Info.
    fresh(app);
    let mut sphere = crate::sculpt::Mesh::default();
    let (nu, nv) = (24, 12);
    let pt = |i: usize, j: usize| {
        let (th, ph) = (i as f32 / nu as f32 * std::f32::consts::TAU, j as f32 / nv as f32 * std::f32::consts::PI);
        Vec3::new(ph.sin() * th.cos(), ph.cos(), ph.sin() * th.sin()) * 10.0
    };
    for i in 0..nu {
        for j in 0..nv {
            let (a, b, c, d) = (pt(i, j), pt(i + 1, j), pt(i + 1, j + 1), pt(i, j + 1));
            sphere.tris.extend([[a, b, c], [a, c, d]]);
            sphere.paint.extend([crate::sculpt::Paint::Flat([0.7, 0.0, 0.0]); 2]);
        }
    }
    let so = crate::sculpt::Opts { size: 12, ..Default::default() };
    let cells = crate::sculpt::voxelize(&sphere, &so).count_solid();
    let t0 = std::time::Instant::now();
    let sn = app.import_sculpture_mesh(&sphere, &so).unwrap_or(0);
    let s_ms = t0.elapsed().as_millis();
    let covered: usize = app
        .instances
        .iter()
        .map(|i| crate::sculpt::BRICKS.iter().find(|b| b.0 == i.name).map(|b| (b.1 * b.2) as usize).unwrap_or(0))
        .sum();
    let on_grid = app.instances.iter().all(|i| {
        let p = i.m.w_axis;
        (p.y / 24.0).fract().abs() < 1e-3 && ((p.x / 10.0).fract().abs() < 1e-3) && ((p.z / 10.0).fract().abs() < 1e-3)
    });
    let ground = app.instances.iter().map(|i| i.m.w_axis.y).fold(f32::MIN, f32::max) == -24.0;
    // Bricks with a surface cell take its red; bricks wholly inside get white (as in Studio).
    let red = app.instances.iter().all(|i| i.color == 4 || i.color == 15) && app.instances.iter().filter(|i| i.color == 4).count() * 2 > app.instances.len();
    let layers: std::collections::BTreeSet<i32> = app.instances.iter().map(|i| i.m.w_axis.y as i32).collect();
    let s_steps = app.step_count();
    let s_loose = app.warnings.iter().filter(|w| w.kind == "Not connected").count();
    let mo = std::env::temp_dir().join("brickcraft-selftest.mo");
    let mo_ok = app.ed.write_export("mo", &mo).is_ok();
    let parts_before = app.instances.len();
    app.undo();
    let undone = app.instances.is_empty();
    let reread = app.load_file(&mo).is_ok() && app.instances.len() == parts_before;
    let _ = std::fs::remove_file(&mo);
    let dbg = app.debug_info();
    st.add(
        "import_3d_model",
        sn > 0 && covered == cells && on_grid && ground && red && s_steps == layers.len() && sn < cells && s_loose == 0 && undone && mo_ok && reread && dbg.contains(&crate::update::shown()),
        format!(
            "sphere -> {cells} cells in {sn} bricks ({s_ms} ms), cells covered {covered}, on grid {on_grid}, on the ground {ground}, all red {red}, {s_steps} steps for {} layers, {s_loose} not connected; undo clears {undone}; .mo written {mo_ok} and read back {reread}; debug info {} lines",
            layers.len(),
            dbg.lines().count()
        ),
    );

    // --- Help > Start Tutorial: every mission fails at its own start and passes once done
    // the way a person would (select, R, moves, palette parts, colour, hinge); the model that
    // was open comes back afterwards.
    fresh(app);
    let keep = app.add_part("3001.dat", t(0.0, -24.0, 0.0), 4);
    let keep_n = app.instances.len();
    app.tutorial_start();
    let started = app.tutorial.stage == 1 && app.instances.is_empty();
    let mut bad: Vec<String> = Vec::new();
    app.tutorial_go(2);
    let cam_still = !app.tutorial_check("");
    app.cam.dist *= 0.8;
    if !(cam_still && app.tutorial_check("")) {
        bad.push("2 zoom".into());
    }
    app.tutorial_go(4);
    app.cam.target += Vec3::X * 10.0;
    if !app.tutorial_check("") {
        bad.push("4 pan".into());
    }
    let snail = crate::editor::Editor::tutorial_snail();
    let lines_of = |app: &App, n: &str| app.instances.iter().filter(|i| i.name.eq_ignore_ascii_case(n)).map(|i| i.line).collect::<Vec<_>>();
    // Moves the scene's parts onto the finished snail's places (in order per part name).
    let settle = |app: &mut App| {
        let names: Vec<&str> = snail.iter().map(|s| s.0).collect();
        for n in names.iter().copied().collect::<std::collections::BTreeSet<_>>() {
            let goals: Vec<Mat4> = snail.iter().filter(|s| s.0 == n).map(|s| s.2).collect();
            for (l, g) in lines_of(app, n).into_iter().zip(goals) {
                app.doc.part_mut(l).unwrap().m = g;
            }
        }
        app.changed();
    };
    let (mut loose_at_15, mut hits_at_15) = (usize::MAX, usize::MAX);
    for stage in 6..=16 {
        app.tutorial_go(stage);
        if app.tutorial_check("") {
            bad.push(format!("{stage} passes at its start"));
        }
        let mut search = "";
        match stage {
            6 => app.selection = vec![app.instances[0].line],
            7 => app.rotate_selection(Vec3::Y, std::f32::consts::FRAC_PI_2),
            8 | 9 | 10 => settle(app),
            11 => search = "Antenna Small",
            12 => {
                for (n, _, m) in snail.iter().filter(|s| s.0 == "4592.dat" || s.0 == "4593.dat") {
                    app.add_part(n, *m, 15);
                }
            }
            13 => app.selection = [lines_of(app, "4592.dat"), lines_of(app, "4593.dat")].concat(),
            14 => {
                app.selection = [lines_of(app, "4592.dat"), lines_of(app, "4593.dat")].concat();
                app.set_selection_color(0);
            }
            15 => {
                app.selection = lines_of(app, "3298.dat");
                app.set_selection_color(4);
                loose_at_15 = app.warnings.iter().filter(|w| w.kind == "Not connected").count();
                hits_at_15 = app.warnings.iter().filter(|w| w.kind == "Collision").count();
            }
            16 => {
                app.selection = lines_of(app, "4593.dat").into_iter().take(1).collect();
                app.tools.hinge_on_joint = true;
                app.tools.axis = 0;
                app.hinge(-20.0);
            }
            _ => {}
        }
        if !app.tutorial_check(search) {
            bad.push(format!("{stage} still not done"));
        }
    }
    app.tutorial_go(17);
    let completed = app.tutorial.completed;
    app.tutorial_finish();
    let back = !app.tutorial.running() && app.instances.len() == keep_n && app.doc.part(keep).is_some_and(|p| p.name == "3001.dat") && app.title == "Tool test";
    st.add(
        "tutorial",
        started && bad.is_empty() && completed && back,
        format!("start dialog with an empty scene {started}; missions failing: {bad:?}; finished snail: {loose_at_15} parts BrickCraft calls not connected, {hits_at_15} collisions; marked completed {completed}; own model back {back}"),
    );

    // --- On-piece handles: centre cube, axis arrow drag, rotate arc click
    fresh(app);
    let g = app.add_part("3001.dat", t(0.0, -24.0, 0.0), 4);
    app.selection = vec![g];
    let piv = app.pivot_world();
    let pc = app.to_screen(piv).map(|p| p.0).unwrap_or_default();
    let cube = app.handle_at(pc) == Some(Handle::Cube);
    let tip = app.to_screen(piv + Vec3::X * app.cam.dist * 0.12).map(|p| p.0).unwrap_or_default();
    let near_tip = pc + (tip - pc) * 0.8;
    let arrow = app.handle_at(near_tip) == Some(Handle::Axis(0));
    app.start_axis_drag(0, near_tip);
    app.update_axis_drag(near_tip + (tip - pc) * 0.5);
    app.finish_axis_drag();
    let dragged = pos(app, g);
    app.undo();
    app.selection = vec![g];
    app.ring_click(1, false);
    let ring_cw = app.doc.part(g).unwrap().m.transform_point3(Vec3::new(30.0, 0.0, 10.0));
    app.undo();
    // Free turn: dragging along the Y arc from 0° to 37° turns it exactly 37°.
    app.selection = vec![g];
    let m_before = app.doc.part(g).unwrap().m;
    let piv = app.pivot_world();
    let b37 = glam::Quat::from_axis_angle(Vec3::NEG_Y, 37f32.to_radians()) * Vec3::X * 30.0;
    let sa = app.to_screen(piv + Vec3::X * 30.0).map(|p| p.0).unwrap_or_default();
    let sb = app.to_screen(piv + b37).map(|p| p.0).unwrap_or_default();
    app.start_ring_drag(1, sa);
    app.update_ring_drag(sb, false);
    app.finish_ring_drag();
    let m_after = app.doc.part(g).unwrap().m;
    let free = m_after.transform_point3(m_before.inverse().transform_point3(piv + Vec3::X * 30.0));
    app.undo();
    let free_ok = close(free, piv + b37) && app.doc.part(g).unwrap().m == m_before;
    st.add(
        "handles",
        cube && arrow && dragged.x > 0.0 && dragged.y == -24.0 && close(ring_cw, Vec3::new(10.0, -24.0, -30.0)) && free_ok,
        format!("cube hit {cube}, X arrow hit {arrow}, arrow drag moved the brick to {dragged:?}, Y arc click turned it clockwise ({ring_cw:?}), arc drag turned it freely by 37° {free_ok} ({free:?} vs {:?})", piv + b37),
    );

    // --- Status-line links: Replace and Mirror (undoable)
    app.selection = vec![g];
    app.replace_selection("3003.dat");
    let replaced = app.doc.part(g).is_some_and(|p| p.name == "3003.dat" && p.m.w_axis.y == -24.0);
    app.undo();
    let m0 = app.add_part("3004.dat", t(40.0, -24.0, 0.0), 1);
    app.selection = vec![g, m0];
    app.mirror_selection();
    let mirrored = pos(app, m0).x;
    let det_ok = app.doc.part(m0).unwrap().m.determinant() > 0.0;
    app.undo();
    st.add(
        "status_links",
        replaced && mirrored < 0.0 && det_ok && pos(app, m0).x == 40.0,
        format!("Replace keeps the place {replaced}; Mirror moves the 1x2 from x=40 to x={mirrored} without flipping the part inside out {det_ok}; undo restores"),
    );
    app.tools = crate::tools::Tools::default();
}

// ---------------------------------------------------------------- features & Brick Creator

fn world_points(app: &App) -> Vec<String> {
    let mut v: Vec<String> = app.instances.iter().map(|i| format!("{} {:.1} {:.1} {:.1}", i.name, i.m.w_axis.x, i.m.w_axis.y, i.m.w_axis.z)).collect();
    v.sort();
    v
}

pub fn run_features(app: &mut App, st: &mut SelfTest) {
    use crate::features::{self as f, ViewPreset};
    let t = |x: f32, y: f32, z: f32| Mat4::from_translation(Vec3::new(x, y, z));
    let scratch = tmp("designer");
    let _ = std::fs::remove_dir_all(&scratch);

    // --- Intro: fixed length, never stalls
    {
        const END: f32 = crate::SPLASH_ANIM + crate::SPLASH_HOLD + crate::SPLASH_FADE;
        let delays = crate::gif_delays_for_test();
        let (_, _, at_099) = crate::splash_at(END - 0.01, &delays);
        let (last, _, done) = crate::splash_at(END, &delays);
        let (mid, _, _) = crate::splash_at(0.5, &delays);
        st.add(
            "intro_length",
            !at_099 && done && delays.len() > 1 && mid > 0 && mid < delays.len() - 1 && last == delays.len() - 1,
            format!("{} frames; at 0.5 s frame {mid}, finished at {END} s {done} (not before {})", delays.len(), !at_099),
        );
    }

    // --- Views: presets and orthographic
    fresh(app);
    let a = app.add_part("3001.dat", t(0.0, -24.0, 0.0), 4);
    app.set_view(ViewPreset::Front);
    let o = app.to_screen(Vec3::new(0.0, -12.0, 0.0)).map(|p| p.0).unwrap_or_default();
    let px = app.to_screen(Vec3::new(40.0, -12.0, 0.0)).map(|p| p.0).unwrap_or_default();
    let up = app.to_screen(Vec3::new(0.0, -40.0, 0.0)).map(|p| p.0).unwrap_or_default();
    let front_ok = px.x > o.x + 5.0 && up.y < o.y - 5.0;
    app.set_view(ViewPreset::Top);
    let pz = app.to_screen(Vec3::new(0.0, -12.0, 40.0)).map(|p| p.0).unwrap_or_default();
    let o2 = app.to_screen(Vec3::new(0.0, -12.0, 0.0)).map(|p| p.0).unwrap_or_default();
    let top_ok = pz.y < o2.y - 5.0;
    app.set_view(ViewPreset::Iso);
    app.cam.ortho = true;
    app.tools.render_bg = crate::tools::RenderBg::White;
    app.tools.render_scale = 1;
    let img = app.render_view_image();
    let drawn = img.pixels().filter(|p| p.0 != [255, 255, 255, 255]).count();
    let c = screen(app, a, Vec3::new(0.0, 12.0, 0.0));
    app.click_select(c, false);
    let picked = app.selection == vec![a];
    app.cam.ortho = false;
    st.add(
        "views",
        front_ok && top_ok && drawn > 500 && picked,
        format!("front view: +X right and up is up {front_ok}; top view: +Z at the top {top_ok}; orthographic picture {drawn} model pixels, clicking still selects {picked}"),
    );

    // --- Split and Merge: a 2 x 4 brick becomes eight 1 x 1 bricks on its studs and joins
    // back into the same brick; a selection with a gap is refused; undo undoes each step.
    {
        fresh(app);
        let turn = Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let mut ok = true;
        let mut notes = Vec::new();
        for (label, m) in [("upright", t(0.0, -24.0, 0.0)), ("turned a quarter", t(60.0, -24.0, -20.0) * turn)] {
            fresh(app);
            let big = app.add_part("3001.dat", m, 4);
            app.selection = vec![big];
            let can_split = app.can_split();
            let split = app.split_selection();
            let units: Vec<(String, Vec3)> = app.selection.iter().filter_map(|l| app.doc.part(*l)).map(|p| (p.name.clone(), p.m.w_axis.truncate())).collect();
            let eight = units.len() == 8 && units.iter().all(|u| u.0 == "3005.dat") && app.instances.len() == 8;
            // Every unit sits on its own stud of the original: 8 distinct cells, 20 LDU apart.
            let apart = units.iter().enumerate().all(|(i, a)| units.iter().skip(i + 1).all(|b| (a.1 - b.1).length() > 19.0));
            let first = app.selection[0];
            let last = *app.selection.last().unwrap();
            let gap = {
                app.selection = vec![first, last];
                let refused = !app.can_merge() && app.merge_selection().is_err() && app.instances.len() == 8;
                app.selection = (first..=last).collect();
                refused
            };
            let can_merge = app.can_merge();
            let joined = app.merge_selection().unwrap_or(0);
            let back = app.selection.first().and_then(|l| app.doc.part(*l)).map(|p| (p.name.clone(), p.color, p.m));
            let same = back.as_ref().is_some_and(|b| b.0 == "3001.dat" && b.1 == 4 && close(b.2.w_axis.truncate(), m.w_axis.truncate()) && (b.2.x_axis - m.x_axis).length() < 1e-3);
            app.undo();
            let undo_merge = app.instances.len() == 8;
            app.undo();
            let undo_split = app.instances.len() == 1 && app.doc.part(big).is_some_and(|p| p.name == "3001.dat");
            let this = can_split && split == 1 && eight && apart && gap && can_merge && joined == 8 && same && app.instances.len() == 1 && undo_merge && undo_split;
            ok &= this;
            notes.push(format!("{label}: split {split} into {}, gap refused {gap}, merged {joined} back to {} {same}, undo {undo_merge}/{undo_split}", units.len(), back.map(|b| b.0).unwrap_or_default()));
        }
        st.add("split_merge", ok, notes.join("; "));
    }

    // --- Split and Merge from Studio's own table (read from the person's install): a corner
    // brick, a brick into plates and a half-round tile whose halves are turned units; each
    // splits to the table's units where the part's body is and merges back to the same part.
    {
        fresh(app);
        let have = crate::splittable::find_dir(app.lib.root.as_deref()).is_some();
        if !have {
            st.add("split_merge_table", true, "no Studio install with data/SplitMerge: skipped (geometry rules only)".to_string());
        } else {
            let mut ok = true;
            let mut notes = Vec::new();
            let turn = Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2);
            for (src, unit, n, m) in [("2357.dat", "3005.dat", 3usize, t(20.0, -24.0, 40.0) * turn), ("3005.dat", "3024.dat", 3, t(0.0, -24.0, 0.0)), ("1748.dat", "25269.dat", 2, t(-40.0, -8.0, 20.0))] {
                fresh(app);
                if app.lib.part(src).missing || app.lib.part(unit).missing {
                    notes.push(format!("{src}: not in the library, skipped"));
                    continue;
                }
                let big = app.add_part(src, m, 15);
                app.selection = vec![big];
                let split = app.split_selection();
                let units: Vec<crate::ldraw::PartLine> = app.selection.iter().filter_map(|l| app.doc.part(*l).cloned()).collect();
                let right = units.len() == n && units.iter().all(|u| u.name == unit && u.color == 15);
                // Every unit's body is inside the original's (within 0.6 LDU).
                let outer = app.lib.part(src).bbox().transformed(&m);
                let inside = units.iter().all(|u| {
                    let b = app.lib.part(&u.name).bbox().transformed(&u.m);
                    (b.min - outer.min).min_element() > -0.6 && (outer.max - b.max).min_element() > -0.6
                });
                // Turning one unit a quarter is allowed for symmetric 1 x 1 units only (the
                // table's default 90-degree rule; 1748 is FORWARD, so its units may not turn).
                let last = *app.selection.last().unwrap();
                let lm = app.doc.part(last).unwrap().m;
                let c = app.lib.part(unit).bbox().center();
                if let Some(Line::Part(p)) = app.doc.lines.get_mut(last) {
                    p.m = lm * crate::splittable::about_centre(c, 90.0);
                }
                let turned_ok = app.can_merge() == (src != "1748.dat");
                if let Some(Line::Part(p)) = app.doc.lines.get_mut(last) {
                    p.m = lm;
                }
                let short = turned_ok;
                let joined = app.merge_selection().unwrap_or(0);
                let back = app.selection.first().and_then(|l| app.doc.part(*l)).cloned();
                let same = back.as_ref().is_some_and(|b| b.name == src && close(b.m.w_axis.truncate(), m.w_axis.truncate()) && (b.m.x_axis - m.x_axis).length() < 1e-3);
                let this = split == 1 && right && inside && short && joined == n && same;
                ok &= this;
                notes.push(format!("{src}: split into {} {unit} {right}, inside {inside}, quarter-turned unit {short}, merged {joined} back {same}", units.len()));
            }
            st.add("split_merge_table", ok, notes.join("; "));
        }
    }

    // --- Step tools: move a part to the previous step, remove empty steps, play
    fresh(app);
    app.all_steps = false;
    app.step = 0;
    app.add_part("3001.dat", t(0.0, -24.0, 0.0), 4);
    app.step = 1;
    app.add_part("3001.dat", t(0.0, -48.0, 0.0), 1);
    app.step = 2;
    let c3 = app.add_part("3001.dat", t(0.0, -72.0, 0.0), 14);
    let before = app.step_count();
    app.selection = vec![c3];
    app.move_selection_to_step(-1);
    let after = app.step_count();
    let sm = app.sm();
    let first_step = app.doc.parts_with_steps(&sm).iter().position(|p| matches!(app.doc.lines[p.0], Line::Raw(_))).is_none();
    // An empty step: two STEP lines in a row.
    let first_step_line = app.doc.lines.iter().position(|l| matches!(l, Line::Raw(r) if crate::ldraw::is_step(r))).unwrap();
    app.doc.lines.insert(first_step_line, Line::Raw("0 STEP".into()));
    app.refresh();
    let removed = app.remove_empty_steps();
    let steps_after_clean = app.step_count();
    app.undo();
    let back = app.doc.lines.iter().filter(|l| matches!(l, Line::Raw(r) if crate::ldraw::is_step(r))).count();
    app.toggle_play(0.0);
    let playing = app.features.playing.is_some() && app.step == 0 && !app.all_steps;
    app.toggle_play(0.0);
    st.add(
        "step_tools",
        before == 3 && after == 2 && first_step && removed == 1 && steps_after_clean == 2 && back == 3 && playing,
        format!("3 steps → moving the top brick back a step leaves {after}; removed {removed} empty step; undo restores; play starts at step 1 {playing}"),
    );

    // --- Step list (like the original's): move a part onto another step, go to a step,
    // delete a step without losing its parts
    fresh(app);
    app.all_steps = false;
    app.step = 0;
    let a = app.add_part("3001.dat", t(0.0, -24.0, 0.0), 4);
    app.step = 1;
    app.add_part("3001.dat", t(0.0, -48.0, 0.0), 1);
    app.step = 2;
    app.add_part("3001.dat", t(0.0, -72.0, 0.0), 14);
    let moved = app.move_parts_to_step(&[a], 2);
    let sm = app.sm();
    let steps: Vec<usize> = app.doc.parts_with_steps(&sm).iter().map(|p| p.1).collect();
    app.go_to_step(2, false);
    let picked = app.selection.len();
    let deleted = app.delete_step(1);
    let sm = app.sm();
    let parts_left = app.doc.parts_with_steps(&sm).len();
    let steps_left = app.step_count();
    st.add(
        "step_list",
        moved == 1 && steps == vec![1, 2, 2] && picked == 2 && deleted && parts_left == 3 && steps_left == 2,
        format!("dragging the first brick onto step 3 gives steps {steps:?}; going to step 3 selects {picked} parts; deleting a step keeps all {parts_left} parts in {steps_left} steps"),
    );

    // --- Submodels: create from selection keeps every part where it was; release unpacks
    fresh(app);
    let s1 = app.add_part("3001.dat", t(0.0, -24.0, 0.0), 4);
    let s2 = app.add_part("3001.dat", t(0.0, -48.0, 0.0), 1);
    app.add_part("3003.dat", t(100.0, -24.0, 0.0), 14);
    let text0 = app.doc.serialize();
    let before = world_points(app);
    app.selection = vec![s1, s2];
    let name = app.new_submodel_name();
    let made = app.create_submodel(&name).is_some();
    let subs = app.doc.submodels().len();
    let same = world_points(app) == before;
    let top_level = app.doc.parts_with_steps(&app.sm()).len();
    let released = app.release_submodel();
    let same2 = world_points(app) == before;
    app.undo();
    app.undo();
    st.add(
        "submodels",
        made && subs == 2 && same && top_level == 2 && released == 2 && same2 && app.doc.serialize() == text0,
        format!("'{name}' made {made} ({subs} models, {top_level} top-level lines), parts unmoved {same}; release unpacks {released}, unmoved {same2}; undo restores the file text"),
    );

    // --- Colour tools: eyedropper and replace colour
    app.selection = vec![s1];
    let picked = app.pick_colour_from_selection();
    let n = app.replace_colour(4, 1);
    let blue = app.doc.part(s1).map(|p| p.color);
    app.undo();
    st.add(
        "colour_tools",
        picked == Some(4) && n == 1 && blue == Some(1) && app.doc.part(s1).map(|p| p.color) == Some(4),
        format!("eyedropper picked colour {picked:?}; replace Red with Blue changed {n} part; undo restores"),
    );

    // --- Measure: two neighbouring studs are one stud (20 LDU, 8 mm) apart
    fresh(app);
    let mb = app.add_part("3001.dat", t(0.0, -24.0, 0.0), 4);
    let m = app.doc.part(mb).unwrap().m;
    let sa = app.to_screen(m.transform_point3(Vec3::new(10.0, 0.0, 10.0))).map(|p| p.0).unwrap_or_default();
    let sb = app.to_screen(m.transform_point3(Vec3::new(30.0, 0.0, 10.0))).map(|p| p.0).unwrap_or_default();
    app.measure_click(sa);
    app.measure_click(sb);
    let d = app.measured();
    st.add(
        "measure",
        d.is_some_and(|d| (d - 20.0).abs() < 0.01),
        format!("{}", d.map(f::measure_text).unwrap_or_else(|| "no distance".into())),
    );

    // --- Exports: CSV, BrickLink XML, OBJ, STL
    app.load_demo();
    let bom = f::bill_of_materials(&app.doc);
    let csv = f::parts_csv(&mut app.ed.lib, &app.ed.doc);
    let xml = f::bricklink_xml(&mut app.ed.lib, &app.ed.doc);
    let (obj, mtl, _) = f::obj_export(&mut app.ed.lib, &app.ed.doc, "m.mtl", &Default::default());
    let (stl, _) = f::stl_export(&mut app.ed.lib, &app.ed.doc, &Default::default());
    let tris = u32::from_le_bytes([stl[80], stl[81], stl[82], stl[83]]) as usize;
    let v_lines = obj.lines().filter(|l| l.starts_with("v ")).count();
    let f_lines = obj.lines().filter(|l| l.starts_with("f ")).count();
    // STL is Z-up: the highest point is the top of the studs on the roof plates (y = -60 LDU).
    let mut max_z = f32::MIN;
    for k in 0..tris {
        for v in 1..4 {
            let at = 84 + k * 50 + v * 12 + 8;
            max_z = max_z.max(f32::from_le_bytes([stl[at], stl[at + 1], stl[at + 2], stl[at + 3]]));
        }
    }
    st.add(
        "exports",
        csv.lines().count() == bom.len() + 1
            && xml.contains("<ITEMID>3001</ITEMID><COLOR>5</COLOR><MINQTY>4</MINQTY>")
            && v_lines == tris * 3
            && f_lines == tris
            && mtl.contains("newmtl")
            && stl.len() == 84 + 50 * tris
            && (max_z - 60.0 * f::MM_PER_LDU).abs() < 0.01,
        format!("CSV {} rows, BrickLink XML lists 4 red 3001 (BrickLink colour 5), OBJ {v_lines} vertices / {f_lines} faces, STL {tris} triangles, top at {max_z:.1} mm (Z up)", csv.lines().count() - 1),
    );

    // --- Simplified export: same outline, never more triangles, no more surface
    {
        use crate::meshsimplify::{surface_area, Level};
        let mut o = f::ExportOpts::default();
        let (raw, n0) = f::export_tris(&mut app.ed.lib, &app.ed.doc, &o);
        o.simplify = Level::Normal;
        let (simp, _) = f::export_tris(&mut app.ed.lib, &app.ed.doc, &o);
        let (a0, a1) = (surface_area(&raw), surface_area(&simp));
        let top = |t: &[crate::meshsimplify::Tri]| t.iter().flat_map(|x| x.p).map(|p| p.y).fold(f32::MAX, f32::min);
        // Seen from the 6 axis directions, the outside must look the same (<= 0.1 % of pixels).
        let res = 400;
        let diff = crate::meshsimplify::view_diff(&raw, &simp, res);
        st.add(
            "export simplify",
            simp.len() <= n0 && a1 <= a0 * 1.001 && a1 > a0 * 0.5 && (top(&raw) - top(&simp)).abs() < 0.01 && diff * 1000 <= 6 * res * res,
            format!("{n0} -> {} triangles, surface {a0:.0} -> {a1:.0}, {diff} of {} view pixels differ", simp.len(), 6 * res * res),
        );
    }

    // --- Brick Creator: block maker (into a temporary folder, not the person's)
    fresh(app);
    app.designer.root = Some(scratch.clone());
    app.lib.designer_root = Some(scratch.clone());
    app.designer.kind = crate::designer::BlockKind::Brick;
    (app.designer.w, app.designer.d, app.designer.h) = (4, 2, 3);
    (app.designer.studs, app.designer.tubes, app.designer.holes) = (true, true, false);
    let saved = app.save_block();
    let name = saved.clone().unwrap_or_default();
    let g = app.lib.part(&name);
    let studs = g.conns.iter().filter(|c| c.kind == ConnKind::Stud).count();
    let anti = g.conns.iter().filter(|c| c.kind == ConnKind::AntiStud).count();
    let listed = app.designer.entries.iter().any(|e| e.0 == name && e.2 == "Brick Creator");
    let placed = app.add_part(&name, t(0.0, -24.0, 0.0), 2);
    let on_top = app.add_part("3001.dat", t(0.0, -48.0, 0.0), 4);
    let loose = app.warnings.iter().filter(|w| w.kind != "Collision").count();
    st.add(
        "designer_block",
        saved.is_ok() && studs == 8 && anti == 8 && listed && loose == 0 && placed != on_top,
        format!("saved {name}: {studs} studs and {anti} anti-studs from its geometry, in the palette {listed}; a brick snaps on it ({loose} warnings)"),
    );

    // --- Brick Creator: combine the selection into one part
    let before = app.instances.len();
    let stud_world: Vec<Vec3> = world_conns(&mut app.ed.lib, &app.ed.instances.iter().find(|i| i.line == on_top).unwrap().clone()).into_iter().filter(|c| c.kind == ConnKind::Stud).map(|c| c.pos).collect();
    app.selection = vec![placed, on_top];
    let combined = app.combine_selection("my-tower", "My tower");
    let after = app.instances.len();
    let inst = app.instances.first().cloned();
    let studs_kept = inst.map(|i| {
        let w = world_conns(&mut app.lib, &i);
        stud_world.iter().all(|p| w.iter().any(|c| c.kind == ConnKind::Stud && c.pos.distance(*p) < 0.01))
    });
    app.undo();
    st.add(
        "designer_combine",
        combined.as_deref() == Ok("my-tower.dat") && before == 2 && after == 1 && studs_kept == Some(true) && app.instances.len() == 2,
        format!("2 parts → 1 part {combined:?}; its top studs are where the top brick's were {studs_kept:?}; undo splits it again"),
    );

    // --- Brick Creator: true mirror (shapes flip, not just positions)
    fresh(app);
    let mp = app.add_part("3004.dat", t(40.0, -24.0, 0.0), 1);
    let src = world_conns(&mut app.ed.lib, &app.ed.instances[0].clone());
    app.selection = vec![mp];
    let cx = app.pivot_world().x;
    app.mirror_selection();
    let mname = app.doc.part(mp).map(|p| p.name.clone()).unwrap_or_default();
    let mirrored = world_conns(&mut app.ed.lib, &app.ed.instances[0].clone());
    let reflected = src.iter().all(|s| {
        let want = Vec3::new(2.0 * cx - s.pos.x, s.pos.y, s.pos.z);
        mirrored.iter().any(|m| m.kind == s.kind && m.pos.distance(want) < 0.01)
    });
    app.selection = vec![mp];
    app.mirror_selection();
    let back_name = app.doc.part(mp).map(|p| p.name.clone()).unwrap_or_default();
    st.add(
        "designer_mirror",
        mname == "mirror-3004.dat" && reflected && back_name == "3004.dat",
        format!("mirroring makes {mname}, every connector lands on its mirror-image spot {reflected}; mirroring again gives back {back_name}"),
    );

    // --- Designed parts travel inside saved .io files
    fresh(app);
    app.designer.root = Some(scratch.clone());
    app.lib.designer_root = Some(scratch.clone());
    app.add_part("my-tower.dat", t(0.0, 0.0, 0.0), 16);
    let io_path = tmp("designer.io");
    let saved = app.save_to(&io_path);
    let embedded = IoFile::read(&io_path).map(|io| io.get("CustomParts/parts/my-tower.dat").is_some() && io.get("CustomParts/parts/bc-brick-2x4x3.dat").is_some()).unwrap_or(false);
    app.lib.designer_root = None;
    app.designer.root = None;
    let reopened = app.load_file(&io_path).is_ok();
    let missing = app.warnings.iter().filter(|w| w.kind == "Missing part").count();
    let _ = std::fs::remove_file(&io_path);
    st.add(
        "designer_in_io",
        saved.is_ok() && embedded && reopened && missing == 0,
        format!("saved .io carries the part and the part inside it {embedded}; reopened without the designer folder: {missing} missing parts"),
    );
    let _ = std::fs::remove_dir_all(&scratch);
    app.lib.designer_root = None;
    app.designer.root = None;
    app.lib.clear_cache();
}

// ---------------------------------------------------------------- Brick Creator workspace

/// The part-making workspace: drawing, studs, holes, the eraser, .part files, Connectivity
/// mode and Export to Studio, through the same functions its mouse handling calls.
pub fn run_creator(app: &mut App, st: &mut SelfTest) {
    use crate::creator::*;
    let scratch = tmp("creator");
    app.designer.root = Some(scratch.clone());
    app.lib.designer_root = Some(scratch.clone());
    app.creator.lib = None;
    app.creator.studio_custom = None;
    let count = |c: &[crate::ldraw::Conn], k: ConnKind| c.iter().filter(|x| x.kind == k).count();
    let all_conns = |app: &mut App| -> Vec<crate::ldraw::Conn> { (0..app.creator.elems.len()).flat_map(|i| app.cr_conns(i)).collect() };

    // --- Brick tool: drag across 4 x 2 cells on the ground
    app.creator.new_design();
    app.cr_set_mode(PdMode::Shape);
    app.cr_set_tool(Tool::Brick);
    app.creator.brick = BrickType::Brick;
    app.creator.height = BrickType::Brick.height();
    let b = app.cr_draw_rect(Vec3::new(-30.0, 0.0, -10.0), Vec3::new(30.0, 0.0, 10.0));
    let size = app.creator.elems[b].size();
    let c = app.cr_conns(b);
    // Stud tool on its top face: one more stud.
    app.cr_set_tool(Tool::Stud);
    app.cr_draw_rect(Vec3::new(-30.0, -24.0, -10.0), Vec3::new(-30.0, -24.0, -10.0));
    let studs_after = count(&all_conns(app), ConnKind::Stud);
    st.add(
        "creator_draw",
        size == Vec3::new(80.0, 24.0, 40.0) && count(&c, ConnKind::Stud) == 8 && count(&c, ConnKind::AntiStud) == 8 && studs_after == 9,
        format!("dragged a {} x {} brick {} LDU high: {} studs and {} anti-studs from its geometry; a stud drawn on top makes {studs_after}", size.x / 20.0, size.z / 20.0, size.y, count(&c, ConnKind::Stud), count(&c, ConnKind::AntiStud)),
    );

    // --- The mouse path: press over one ground point, release over another (screen points)
    app.creator.new_design();
    app.creator.rect = egui::Rect::from_min_size(egui::Pos2::new(76.0, 120.0), egui::vec2(1200.0, 700.0));
    app.creator.cam = crate::render::Camera { target: Vec3::new(0.0, -12.0, 0.0), yaw: 0.65, pitch: 0.55, dist: 360.0, ..Default::default() };
    app.cr_set_tool(Tool::Brick);
    // Released inside the last cell, past its middle (the rule adds a cell there).
    let (a, z) = (Vec3::new(-30.0, 0.0, -10.0), Vec3::new(35.0, 0.0, 15.0));
    let (pa, pz) = (app.cr_to_screen(a), app.cr_to_screen(z));
    let mouse = match (pa, pz) {
        (Some(pa), Some(pz)) => {
            let (o, d) = (app.cr_pick_ray(pa).0, app.cr_pick_ray(pa).1);
            let hit = app.cr_pick(o, d);
            hit.and_then(|(p, n, h)| {
                let mut ds = DragState::new(Tool::Brick, app.cr_anchor(p, n), n, h, pa);
                ds.moved = true;
                app.cr_draft(&ds, Some(pz))
            })
        }
        _ => None,
    };
    let msize = mouse.as_ref().map(|e| e.size()).unwrap_or_default();
    st.add(
        "creator_mouse_draw",
        msize == Vec3::new(80.0, 24.0, 40.0) && mouse.as_ref().is_some_and(|e| e.min.x == -40.0 && e.max.z == 20.0),
        format!("pressing over one ground point and releasing over another (screen positions) draws a {} x {} brick", msize.x / 20.0, msize.z / 20.0),
    );

    // --- Hole tool: drag on the side of a 1 x 4 brick = a Technic pin hole right through
    app.creator.new_design();
    app.cr_set_tool(Tool::Brick);
    app.cr_draw_rect(Vec3::new(-30.0, 0.0, 0.0), Vec3::new(30.0, 0.0, 0.0));
    let plain = app.cr_lib_tris(0);
    app.cr_set_tool(Tool::Hole);
    app.creator.hole = HoleType::TechPin;
    // One click: the template length (24.2), cut off at the brick's far side (20).
    let h = app.cr_draw_at(Vec3::new(0.0, -14.0, 10.0), Vec3::Z, Some(0), false);
    let depth = h.map(|i| app.creator.elems[i].size().z).unwrap_or(0.0);
    let holes = h.map(|i| count(&app.cr_conns(i), ConnKind::PinHole)).unwrap_or(0);
    let cut = app.cr_lib_tris(0);
    st.add(
        "creator_hole",
        depth == 20.0 && holes >= 1 && cut > plain,
        format!("through-hole {depth} LDU deep, {holes} pin-hole connection(s); the brick's faces went from {plain} to {cut} triangles around it"),
    );

    // --- Eraser: its default box (1 stud across, 1 plate deep) off a corner of a 4 x 2 brick
    app.creator.new_design();
    app.cr_set_tool(Tool::Brick);
    app.cr_draw_rect(Vec3::new(-30.0, 0.0, -10.0), Vec3::new(30.0, 0.0, 10.0));
    app.cr_set_tool(Tool::Eraser);
    app.creator.erase = EraseMode::Shape;
    app.creator.cut = CutMode::Fill;
    app.creator.erase_size = Vec3::new(20.0, 8.0, 20.0);
    app.cr_erase_at(Vec3::new(-30.0, -24.0, -10.0), Vec3::NEG_Y, Some(0));
    let pieces = app.creator.elems.len();
    let studs = count(&all_conns(app), ConnKind::Stud);
    app.creator.undo();
    let back = app.creator.elems.len() == 1 && count(&all_conns(app), ConnKind::Stud) == 8;
    st.add("creator_eraser", pieces > 1 && studs == 7 && back, format!("erasing a corner split the brick into {pieces} pieces with {studs} studs left; undo brings it back {back}"));

    // --- .part files: one shaped like PartDesigner's own, and our save / open round trip
    let pd = "0 FILE x.part\n0 Description: Brick 5 x 1\n1 16 10 0 -10 1 0 0 0 1 0 0 0 1 5x1x1_drawbrick.part0\n0 NOFILE\n0 FILE 5x1x1_drawbrick.part0\n1 16 0 -8 0 -1 0 0 0 1 0 0 0 -1 _bodygeo.part\n1 16 -40 -24 0 1 0 0 0 1 0 0 0 1 _stud.part\n0 NOFILE\n";
    let n = app.cr_open_text(pd, None);
    let pd_size = app.creator.elems.first().map(|e| e.size()).unwrap_or_default();
    let path = tmp("roundtrip.part");
    let saved = app.cr_save_to(&path).is_ok();
    let before = app.creator.elems.clone();
    let reopened = app.cr_open(&path).is_ok() && app.creator.elems == before;
    let _ = std::fs::remove_file(&path);
    st.add(
        "creator_part_files",
        n == 1 && pd_size == Vec3::new(100.0, 24.0, 20.0) && saved && reopened,
        format!("a PartDesigner-style file opens as {n} drawn brick {} x {} x {} LDU; saved and reopened unchanged {reopened}", pd_size.x, pd_size.z, pd_size.y),
    );

    // --- Connectivity mode: a stud connection drawn on its own
    app.creator.new_design();
    app.cr_set_mode(PdMode::Conn);
    app.cr_set_tool(Tool::Stud);
    let k = app.cr_draw_at(Vec3::new(0.0, 0.0, 0.0), Vec3::NEG_Y, None, false);
    let conn_ok = k.is_some_and(|i| app.creator.elems[i].is_conn()) && count(&all_conns(app), ConnKind::Stud) == 1;
    app.cr_set_mode(PdMode::Shape);
    st.add("creator_connectivity", conn_ok, format!("Connectivity mode drew a connection-only stud: {conn_ok}"));

    // --- Decal: a picture on the top of a brick, as squares in its own colours
    app.creator.new_design();
    app.cr_set_tool(Tool::Brick);
    app.cr_draw_rect(Vec3::new(-30.0, 0.0, -10.0), Vec3::new(30.0, 0.0, 10.0));
    let mut png = Vec::new();
    let mut pic = image::RgbaImage::from_pixel(40, 20, image::Rgba([220, 40, 40, 255]));
    for x in 20..40 {
        for y in 0..20 {
            pic.put_pixel(x, y, image::Rgba([30, 90, 200, 255]));
        }
    }
    let _ = pic.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png);
    app.creator.decal = Some(("sign.png".into(), Png(std::sync::Arc::new(png))));
    app.cr_set_tool(Tool::Decal);
    let d = app.cr_draw_at(Vec3::new(0.0, -24.0, 0.0), Vec3::NEG_Y, Some(0), false);
    let text = d.map(|i| crate::creator::pieces(&app.creator.elems[i], &[]).into_iter().map(|p| p.1).collect::<String>()).unwrap_or_default();
    let red = text.contains("4 0x2DC2828");
    let blue = text.contains("4 0x21E5AC8");
    let quads = text.lines().count();
    let tris = d.map(|i| app.cr_lib_tris(i)).unwrap_or(0);
    let path = tmp("decal.part");
    let kept = app.cr_save_to(&path).is_ok() && {
        let before = app.creator.elems.clone();
        app.cr_open(&path).is_ok() && app.creator.elems == before
    };
    let _ = std::fs::remove_file(&path);
    st.add(
        "creator_decal",
        d.is_some() && red && blue && quads == 40 && tris == 80 && kept,
        format!("a two-colour picture on the top: {quads} squares (red and blue {}), {tris} triangles drawn, kept in the .part file {kept}", red && blue),
    );

    // --- Export to Studio: the part lands in the palette and bricks snap onto it
    app.creator.new_design();
    app.cr_set_tool(Tool::Brick);
    app.cr_draw_rect(Vec3::new(-30.0, 0.0, -10.0), Vec3::new(30.0, 0.0, 10.0));
    app.creator.export.file = "selftest-part".into();
    app.creator.export.name = "Self-test part".into();
    app.creator.export.to_studio = false;
    let exported = app.cr_export();
    let name = exported.clone().unwrap_or_default();
    let listed = app.designer.entries.iter().any(|e| e.0 == name && e.2 == "Brick Creator");
    let again = app.cr_export_named("selftest-part");
    fresh(app);
    let placed = app.add_part(&name, Mat4::from_translation(Vec3::new(0.0, -24.0, 0.0)), 2);
    let top = app.add_part("3001.dat", Mat4::from_translation(Vec3::new(0.0, -48.0, 0.0)), 4);
    let loose = app.warnings.iter().filter(|w| w.kind != "Collision").count();
    st.add(
        "creator_export",
        exported.is_ok() && listed && again.is_err() && placed != top && loose == 0,
        format!("exported {name}, in the palette {listed}, a second export with that name asks first {}; a 2 x 4 brick snaps on it ({loose} warnings)", again.is_err()),
    );

    let _ = std::fs::remove_dir_all(&scratch);
    app.lib.designer_root = None;
    app.designer.root = None;
    app.lib.clear_cache();
    app.creator.new_design();
    app.creator.lib = None;
    app.refresh_designer_entries();
}
