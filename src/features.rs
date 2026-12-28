//! Studio-style editing features beyond the toolbar: view presets, step tools, submodels,
//! colour tools, measuring, statistics and exports (CSV, BrickLink XML, OBJ, STL).

use crate::ldraw::*;
use crate::render::{self, Look};
use crate::{App, Mode, PLATE, STUD};
use eframe::egui::{self, Color32, Pos2, Stroke, Vec2 as EVec2};
use glam::{Mat4, Vec3};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::f32::consts::{FRAC_PI_2, PI};
use std::fmt::Write as _;

/// 1 LDU = 0.4 mm (LDraw specification).
pub const MM_PER_LDU: f32 = 0.4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewPreset {
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
    Iso,
}

impl ViewPreset {
    pub const ALL: [ViewPreset; 7] = [ViewPreset::Front, ViewPreset::Back, ViewPreset::Left, ViewPreset::Right, ViewPreset::Top, ViewPreset::Bottom, ViewPreset::Iso];
    /// (yaw, pitch). LDraw's front view looks from -Z with +X to the right.
    pub fn angles(self) -> (f32, f32) {
        match self {
            ViewPreset::Front => (PI, 0.0),
            ViewPreset::Back => (0.0, 0.0),
            ViewPreset::Left => (-FRAC_PI_2, 0.0),
            ViewPreset::Right => (FRAC_PI_2, 0.0),
            ViewPreset::Top => (PI, 1.55),
            ViewPreset::Bottom => (PI, -1.55),
            ViewPreset::Iso => (PI + 0.785, 0.52),
        }
    }
}

/// LDraw colour code → BrickLink colour ID, only for colours whose mapping is well known.
/// Anything else is left out of the BrickLink list with a remark (estimated table).
pub const BRICKLINK_COLOURS: &[(u32, u32)] = &[
    (0, 11), (1, 7), (2, 6), (3, 39), (4, 5), (5, 47), (6, 8), (7, 9), (8, 10), (9, 62),
    (10, 36), (11, 40), (12, 25), (13, 23), (14, 3), (15, 1), (17, 38), (18, 33), (19, 2),
    (22, 24), (25, 4), (26, 71), (27, 34), (28, 69), (70, 88), (71, 86), (72, 85), (73, 42),
    (84, 150), (85, 89), (191, 110), (226, 103), (272, 63), (288, 80), (308, 120), (320, 59),
    (33, 14), (34, 20), (36, 17), (43, 15), (46, 19), (47, 12),
];

pub fn bricklink_colour(ldraw: u32) -> Option<u32> {
    BRICKLINK_COLOURS.iter().find(|c| c.0 == ldraw).map(|c| c.1)
}

/// Parts of the whole model (submodels expanded): (part file, colour, count).
pub fn bill_of_materials(doc: &Document) -> Vec<(String, u32, usize)> {
    let sm = doc.submodels()[0].clone();
    let mut m: BTreeMap<(String, u32), usize> = BTreeMap::new();
    for i in collect_instances(doc, &sm) {
        *m.entry((i.name.to_lowercase(), i.color)).or_default() += 1;
    }
    m.into_iter().map(|((n, c), k)| (n, c, k)).collect()
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

pub fn parts_csv(lib: &mut Library, doc: &Document) -> String {
    let mut out = String::from("Part,Description,Colour,LDraw colour,Quantity\n");
    for (name, c, n) in bill_of_materials(doc) {
        let desc = lib.description(&name);
        let _ = writeln!(out, "{},{},{},{},{}", csv_field(name.trim_end_matches(".dat")), csv_field(&desc), csv_field(&lib.colours.name(c)), c, n);
    }
    out
}

/// BrickLink wanted-list XML. Part numbers are the LDraw file names, which match BrickLink
/// for most but not all parts.
pub fn bricklink_xml(lib: &mut Library, doc: &Document) -> String {
    let mut out = String::from("<INVENTORY>\n");
    for (name, c, n) in bill_of_materials(doc) {
        let id = name.trim_end_matches(".dat");
        match bricklink_colour(c) {
            Some(bl) => {
                let _ = writeln!(out, "<ITEM><ITEMTYPE>P</ITEMTYPE><ITEMID>{id}</ITEMID><COLOR>{bl}</COLOR><MINQTY>{n}</MINQTY></ITEM>");
            }
            None => {
                let _ = writeln!(out, "<!-- {id}: colour {} (LDraw {c}) has no known BrickLink colour; {n} needed -->", lib.colours.name(c));
            }
        }
    }
    out.push_str("</INVENTORY>\n");
    out
}

pub(crate) fn model_mesh(lib: &mut Library, doc: &Document) -> render::Mesh {
    let sm = doc.submodels()[0].clone();
    let items: Vec<(Instance, Look)> = collect_instances(doc, &sm).into_iter().map(|i| (i, Look::Normal)).collect();
    render::build_mesh_exact(lib, &items, false)
}

/// What the 3D exports (OBJ, STL) write.
#[derive(Clone, Debug)]
pub struct ExportOpts {
    /// Only these lines of the model (the selected parts); None = every visible part.
    pub only: Option<Vec<usize>>,
    pub simplify: crate::meshsimplify::Level,
    /// STL: per-triangle colour in the attribute bytes.
    pub stl_colour: bool,
}

impl Default for ExportOpts {
    fn default() -> Self {
        ExportOpts { only: None, simplify: crate::meshsimplify::Level::Off, stl_colour: true }
    }
}

/// The exact-size triangles of the visible parts (hidden parts stay out), simplified as asked:
/// (result, triangle count before simplifying).
pub fn export_tris(lib: &mut Library, doc: &Document, o: &ExportOpts) -> (Vec<crate::meshsimplify::Tri>, usize) {
    let sm = doc.submodels()[0].clone();
    let items: Vec<(Instance, Look)> = collect_instances(doc, &sm)
        .into_iter()
        .filter(|i| !doc.part(i.line).is_some_and(|p| p.hidden) && o.only.as_ref().is_none_or(|s| s.contains(&i.line)))
        .map(|i| (i, Look::Normal))
        .collect();
    let mesh = render::build_mesh_exact(lib, &items, false);
    let tris: Vec<_> = mesh
        .opaque
        .chunks_exact(3)
        .chain(mesh.trans.chunks_exact(3))
        .map(|t| crate::meshsimplify::Tri { p: [0, 1, 2].map(|k| Vec3::from(t[k].pos)), col: t[0].col.map(|v| (v * 255.0).round() as u8) })
        .collect();
    let before = tris.len();
    (crate::meshsimplify::simplify(tris, o.simplify), before)
}

/// Wavefront OBJ (+ MTL text) in millimetres, Y up; the counts are (triangles before, after).
pub fn obj_export(lib: &mut Library, doc: &Document, mtl_name: &str, o: &ExportOpts) -> (String, String, (usize, usize)) {
    let (tris, before) = export_tris(lib, doc, o);
    let (obj, mtl) = crate::meshsimplify::obj_text(&tris, mtl_name, o.simplify != crate::meshsimplify::Level::Off);
    (obj, mtl, (before, tris.len()))
}

/// Binary STL in millimetres with Z up, ready for a slicer.
pub fn stl_export(lib: &mut Library, doc: &Document, o: &ExportOpts) -> (Vec<u8>, (usize, usize)) {
    let (tris, before) = export_tris(lib, doc, o);
    (crate::meshsimplify::stl_bytes(&tris, o.stl_colour), (before, tris.len()))
}

pub struct Features {
    pub playing: Option<f64>,
    pub measure: Vec<Vec3>,
    pub show_stats: bool,
    pub replace_from: Option<u32>,
    /// The point under the mouse when the 3D view's right-click menu opened.
    pub menu_at: Option<Vec3>,
}

impl Default for Features {
    fn default() -> Self {
        Features { playing: None, measure: Vec::new(), show_stats: false, replace_from: None, menu_at: None }
    }
}

impl App {
    // ------------------------------------------------------------ views



    // ------------------------------------------------------------ steps





    /// Advances the step every 0.8 s while playing; stops on the last step.
    pub fn tick_play(&mut self, ctx: &egui::Context) {
        let Some(last) = self.features.playing else { return };
        let now = ctx.input(|i| i.time);
        ctx.request_repaint();
        if now - last >= 0.8 {
            if self.step + 1 >= self.step_count() {
                self.features.playing = None;
            } else {
                self.step += 1;
                self.features.playing = Some(now);
                self.mesh_dirty = true;
            }
        }
    }

    // ------------------------------------------------------------ submodels




    // ------------------------------------------------------------ colours



    // ------------------------------------------------------------ measure





    // ------------------------------------------------------------ statistics


    pub fn stats_window(&mut self, ctx: &egui::Context) {
        if !self.features.show_stats {
            return;
        }
        let rows = self.stats_lines();
        let mut open = true;
        egui::Window::new("Model statistics").open(&mut open).resizable(true).show(ctx, |ui| {
            egui::Grid::new("stats").striped(true).show(ui, |ui| {
                for (k, v) in rows {
                    ui.label(k);
                    ui.strong(v);
                    ui.end_row();
                }
            });
        });
        self.features.show_stats = open;
    }

    // ------------------------------------------------------------ export dialogs

    pub fn export_dialog(&mut self, kind: &str) {
        if kind == "obj" || kind == "stl" {
            self.export_dlg = Some((kind.to_string(), ExportOpts::default(), false));
            return;
        }
        self.export_pick(kind, &ExportOpts::default());
    }

    /// OBJ / STL options: which parts, simplify level, STL colour.
    pub fn export_window(&mut self, ctx: &egui::Context) {
        use crate::meshsimplify::Level;
        let Some((kind, mut o, mut sel)) = self.export_dlg.take() else { return };
        let (mut open, mut go) = (true, false);
        let nsel = self.selection.len();
        egui::Window::new(format!("Export {}", kind.to_uppercase())).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            ui.add_enabled_ui(nsel > 0, |ui| {
                ui.checkbox(&mut sel, format!("Selected parts only ({nsel} selected)")).on_hover_text("Otherwise every visible part; hidden parts are never exported");
            });
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Simplify"));
                for l in Level::ALL {
                    ui.selectable_value(&mut o.simplify, l, l.label());
                }
            });
            ui.weak(crate::i18n::t("Normal removes faces nobody can see (between touching parts, inside) and joins equal corners. Aggressive also drops tiny, almost covered triangles and slivers."));
            if kind == "stl" {
                ui.checkbox(&mut o.stl_colour, crate::i18n::t("Colours in the file")).on_hover_text("Written the way VisCAM / SolidView / MeshLab read it. Slicers and many other programs ignore it.");
                ui.weak(crate::i18n::t("Some programs ignore STL colours; OBJ keeps them in a .mtl file."));
            }
            go = ui.button(crate::i18n::t("Export...")).clicked();
        });
        if go {
            o.only = (sel && nsel > 0).then(|| self.selection.clone());
            self.export_pick(&kind, &o);
        } else if open {
            self.export_dlg = Some((kind, o, sel));
        }
    }

    fn export_pick(&mut self, kind: &str, o: &ExportOpts) {
        let (filter, ext) = match kind {
            "csv" => ("Parts list (CSV)", "csv"),
            "xml" => ("BrickLink wanted list (XML)", "xml"),
            "obj" => ("3D model (OBJ)", "obj"),
            _ => ("3D print (STL)", "stl"),
        };
        let Some(p) = rfd::FileDialog::new().set_file_name(format!("{}.{ext}", self.title)).add_filter(filter, &[ext]).save_file() else { return };
        self.status = match self.write_export_with(kind, &p, o) {
            Ok(Some((a, b))) => format!("Exported {}: {a} triangles, {b} written", p.display()),
            Ok(None) => format!("Exported {}", p.display()),
            Err(e) => format!("Export failed: {e}"),
        };
    }

    pub fn play_button(&mut self, ui: &mut egui::Ui) {
        let label = crate::i18n::t(if self.features.playing.is_some() { "Stop" } else { "Play steps" });
        if ui.button(label).on_hover_text("Show the build step by step").clicked() {
            let now = ui.input(|i| i.time);
            self.toggle_play(now);
        }
        if self.mode == Mode::Build && !self.selection.is_empty() {
            if ui.small_button(crate::i18n::t("Move to previous step")).on_hover_text("Move the selected parts one step back").clicked() {
                self.move_selection_to_step(-1);
            }
            if ui.small_button(crate::i18n::t("Move to next step")).on_hover_text("Move the selected parts one step on (makes a new step after the last)").clicked() {
                self.move_selection_to_step(1);
            }
        }
    }
}

pub fn measure_text(d: f32) -> String {
    format!("{} LDU = {} studs = {} mm", fmt_num((d * 10.0).round() / 10.0), fmt_num((d / STUD * 100.0).round() / 100.0), fmt_num((d * MM_PER_LDU * 10.0).round() / 10.0))
}

impl crate::editor::Editor {
    pub fn set_view(&mut self, v: ViewPreset) {
        let (yaw, pitch) = v.angles();
        self.cam.yaw = yaw;
        self.cam.pitch = pitch;
        self.mesh_dirty = true;
    }

    pub fn zoom_to_selection(&mut self) {
        let mut bb = Aabb::empty();
        for l in self.selected_parts() {
            let p = self.doc.part(l).unwrap().clone();
            let b = self.lib.part(&p.name).bbox().transformed(&p.m);
            bb.add(b.min);
            bb.add(b.max);
        }
        if bb.is_empty() {
            self.fit_view();
        } else {
            self.cam.fit(bb, self.aspect());
        }
        self.mesh_dirty = true;
    }

    /// Moves the selected parts `delta` steps earlier (-1) or later (+1). One undo step.
    pub fn move_selection_to_step(&mut self, delta: i32) -> usize {
        let sm = self.sm();
        let steps: BTreeMap<usize, usize> = self.doc.parts_with_steps(&sm).into_iter().collect();
        let sel: Vec<(usize, usize)> = self.selected_parts().into_iter().filter_map(|l| steps.get(&l).map(|s| (l, (*s as i64 + delta as i64).max(0) as usize))).collect();
        self.move_parts(sel)
    }

    /// Moves each (part line, target step) pair, keeping their order. One undo step.
    pub fn move_parts(&mut self, mut sel: Vec<(usize, usize)>) -> usize {
        if sel.is_empty() {
            return 0;
        }
        self.push_undo();
        sel.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        let mut moving: Vec<(PartLine, usize)> = Vec::new();
        for (l, s) in &sel {
            if let Line::Part(p) = self.doc.lines.remove(*l) {
                moving.push((p, *s));
            }
        }
        moving.reverse();
        let mut new_sel: Vec<usize> = Vec::new();
        for (p, target) in moving {
            let sm = self.sm();
            let (idx, n) = self.doc.insert_part(&sm, target, p);
            for s in new_sel.iter_mut() {
                if *s >= idx {
                    *s += n;
                }
            }
            new_sel.push(idx);
        }
        self.selection = new_sel;
        self.changed();
        sel.len()
    }

    /// Removes STEP lines that close a step with no parts. One undo step.
    pub fn remove_empty_steps(&mut self) -> usize {
        let sm = self.sm();
        let mut empty = Vec::new();
        let mut has_part = false;
        for i in sm.start..sm.end {
            match &self.doc.lines[i] {
                Line::Part(_) => has_part = true,
                Line::Raw(r) if is_step(r) => {
                    if !has_part {
                        empty.push(i);
                    }
                    has_part = false;
                }
                _ => {}
            }
        }
        if empty.is_empty() {
            return 0;
        }
        self.push_undo();
        for i in empty.iter().rev() {
            self.doc.lines.remove(*i);
        }
        self.selection.clear();
        self.changed();
        self.step = self.step.min(self.step_count() - 1);
        empty.len()
    }

    pub fn toggle_play(&mut self, now: f64) {
        self.features.playing = match self.features.playing {
            Some(_) => None,
            None => {
                self.all_steps = false;
                self.step = 0;
                self.mesh_dirty = true;
                Some(now)
            }
        };
    }

    /// A free submodel name like "Submodel 2.ldr".
    pub fn new_submodel_name(&self) -> String {
        let taken: HashSet<String> = self.doc.submodels().iter().map(|s| norm_name(&s.name)).collect();
        (1..).map(|k| format!("Submodel {k}.ldr")).find(|n| !taken.contains(&norm_name(n))).unwrap()
    }

    /// Moves the selected parts into a new submodel and puts one reference to it where they
    /// were (same step). A single-file model becomes a multi-part one. One undo step.
    pub fn create_submodel(&mut self, name: &str) -> Option<usize> {
        let sel = self.selected_parts();
        if sel.is_empty() {
            return None;
        }
        let sm = self.sm();
        let steps: BTreeMap<usize, usize> = self.doc.parts_with_steps(&sm).into_iter().collect();
        let step = sel.iter().filter_map(|l| steps.get(l)).min().copied().unwrap_or(0);
        let mut bb = Aabb::empty();
        for l in &sel {
            let p = self.doc.part(*l).unwrap().clone();
            let b = self.lib.part(&p.name).body().transformed(&p.m);
            bb.add(b.min);
            bb.add(b.max);
        }
        // The submodel's origin: bottom centre of the selection, on the stud/plate grid.
        let c = bb.center();
        let origin = Vec3::new((c.x / 10.0).round() * 10.0, (bb.max.y / PLATE).round() * PLATE, (c.z / 10.0).round() * 10.0);
        self.push_undo();
        // What the parts are glued to outside, the submodel is glued to.
        let mut held = self.doc.mates(&sel);
        let outside = held.len() > sel.len();
        held.retain(|l| self.doc.part(*l).is_some_and(|p| p.glue.is_some()));
        self.doc.glue(&held);
        let glue = held.first().filter(|_| outside).and_then(|l| self.doc.part(*l)?.glue);
        // Take the parts out first (their line numbers are still right)...
        let mut sorted = sel.clone();
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        let mut moved = Vec::new();
        for l in sorted {
            if let Line::Part(mut p) = self.doc.lines.remove(l) {
                p.orig = None;
                p.hidden = false;
                p.m = Mat4::from_translation(-origin) * p.m;
                moved.push(p);
            }
        }
        moved.reverse();
        // ...then make a single-file model multi-part.
        if !self.doc.lines.iter().any(|l| matches!(l, Line::Raw(r) if r.trim_start().starts_with("0 FILE"))) {
            let main = format!("{}.ldr", if self.title.is_empty() { "main" } else { self.title.as_str() });
            self.doc.lines.insert(0, Line::Raw(format!("0 FILE {main}")));
        }
        let title = name.trim_end_matches(".ldr");
        self.doc.lines.push(Line::Raw(format!("0 FILE {name}")));
        self.doc.lines.push(Line::Raw(format!("0 {title}")));
        self.doc.lines.push(Line::Raw(format!("0 Name: {name}")));
        self.doc.lines.extend(moved.into_iter().map(Line::Part));
        self.doc.lines.push(Line::Raw("0 NOFILE".into()));
        let sm = self.sm();
        let (idx, _) = self.doc.insert_part(&sm, step, PartLine { color: 16, m: Mat4::from_translation(origin), name: name.to_string(), orig: None, hidden: false, glow: None, glue, play: None });
        self.selection = vec![idx];
        self.changed();
        Some(idx)
    }

    /// Puts the model of another file beside this one as a submodel, in the current step, with its steps and its own
    /// submodels. One undo step. Returns its name here and how many parts it has.
    pub fn import_submodel(&mut self, path: &Path) -> Result<(String, usize), String> {
        let (mut from, custom) = crate::roundtrip::read_model(path)?;
        Places::of(path).changed(self.lib.places(), &mut from);
        let blocks = from.submodels();
        let count = crate::ldraw::collect_instances(&from, &blocks[0]).len();
        if count == 0 {
            return Err("it has no parts".into());
        }
        let own = custom.keys().any(|k| !self.lib.custom.contains_key(k));
        for (k, v) in custom {
            self.lib.custom.entry(k).or_insert(v);
        }
        if own {
            self.lib.clear_cache();
        }
        // What it is called here: as its file. A name that is taken already gets a number.
        let mut taken: HashSet<String> = self.doc.submodels().iter().map(|s| norm_name(&s.name)).collect();
        taken.insert(norm_name(&format!("{}.ldr", self.title)));
        let mut free = |name: &str| {
            let dot = name.rfind('.').filter(|d| *d > 0).unwrap_or(name.len());
            let numbered = (2..).map(|k| format!("{} {k}{}", &name[..dot], &name[dot..]));
            let new = std::iter::once(name.to_string()).chain(numbered).find(|n| !taken.contains(&norm_name(n))).unwrap();
            taken.insert(norm_name(&new));
            new
        };
        let stem = path.file_stem().map(|s| s.to_string_lossy().split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        let name = free(&format!("{}.ldr", if stem.is_empty() { "Submodel" } else { &stem }));
        let names: Vec<String> = std::iter::once(name.clone()).chain(blocks[1..].iter().map(|b| free(&b.name))).collect();
        let new: HashMap<String, &String> = blocks.iter().zip(&names).filter(|b| !b.0.name.is_empty()).map(|(b, n)| (norm_name(&b.name), n)).collect();
        // It is held at the middle of its underside, as those that are made here.
        let mut boxed = |inst: Vec<crate::ldraw::Instance>| {
            let mut bb = Aabb::empty();
            for i in inst {
                let b = self.lib.part(&i.name).body().transformed(&i.m);
                bb.add(b.min);
                bb.add(b.max);
            }
            bb
        };
        let (bb, there) = (boxed(crate::ldraw::collect_instances(&from, &blocks[0])), boxed(self.instances.clone()));
        let round = |v: Vec3, y: f32| Vec3::new((v.x / 10.0).round() * 10.0, y, (v.z / 10.0).round() * 10.0);
        let origin = round(bb.center(), (bb.max.y / PLATE).round() * PLATE);
        // It stands beside the model, on the same ground; alone it stays where it is in its file.
        let at = if there.is_empty() {
            origin
        } else {
            let mid = there.center();
            let x = there.max.x + 2.0 * STUD + origin.x - bb.min.x;
            Vec3::new((x / 10.0).ceil() * 10.0, there.max.y + origin.y - bb.max.y, (mid.z / 10.0).round() * 10.0)
        };
        let mut lines = Vec::new();
        for (k, (b, n)) in blocks.iter().zip(&names).enumerate() {
            lines.push(Line::Raw(format!("0 FILE {n}")));
            for l in &from.lines[b.start..b.end] {
                let mut l = l.clone();
                match &mut l {
                    Line::Raw(r) if r.trim() == "0 NOFILE" || r.trim_start().starts_with("0 FILE ") => continue,
                    Line::Raw(r) if r.trim_start().starts_with("0 Name:") => *r = format!("0 Name: {n}"),
                    Line::Raw(_) => {}
                    Line::Part(p) => {
                        if let Some(n) = new.get(&norm_name(&p.name)) {
                            (p.name, p.orig) = (n.to_string(), None);
                        }
                        if k == 0 && origin != Vec3::ZERO {
                            (p.m, p.orig) = (Mat4::from_translation(-origin) * p.m, None);
                        }
                    }
                }
                lines.push(l);
            }
            while matches!(lines.last(), Some(Line::Raw(r)) if r.trim().is_empty()) {
                lines.pop();
            }
            lines.push(Line::Raw("0 NOFILE".into()));
        }
        let step = if self.all_steps && self.mode == crate::Mode::Build { self.step_count() - 1 } else { self.step };
        self.push_undo();
        if !self.doc.lines.iter().any(|l| matches!(l, Line::Raw(r) if r.trim_start().starts_with("0 FILE"))) {
            let main = format!("{}.ldr", if self.title.is_empty() { "main" } else { self.title.as_str() });
            self.doc.lines.insert(0, Line::Raw(format!("0 FILE {main}")));
        }
        // (an old file of one byte a letter has no room for every name)
        let plain = |l: &Line| match l {
            Line::Raw(r) => r.chars().all(|c| (c as u32) < 256),
            Line::Part(p) => p.name.chars().all(|c| (c as u32) < 256),
        };
        self.doc.latin1 &= lines.iter().all(plain);
        self.doc.lines.extend(lines);
        let sm = self.sm();
        let (idx, _) = self.doc.insert_part(&sm, step, PartLine { color: 16, m: Mat4::from_translation(at), name: name.clone(), orig: None, hidden: false, glow: None, glue: None, play: None });
        self.selection = vec![idx];
        self.changed();
        Ok((name, count))
    }

    /// Replaces a selected submodel reference with the parts inside it. One undo step.
    pub fn release_submodel(&mut self) -> usize {
        let Some(&line) = self.selected_parts().first() else { return 0 };
        let r = self.doc.part(line).unwrap().clone();
        let Some(sub) = self.doc.find_submodel(&r.name) else { return 0 };
        let mut inner: Vec<PartLine> = self
            .doc
            .parts_with_steps(&sub)
            .into_iter()
            .map(|(j, _)| {
                let mut q = self.doc.part(j).unwrap().clone();
                q.orig = None;
                q.m = r.m * q.m;
                if q.color == 16 {
                    q.color = r.color;
                }
                q
            })
            .collect();
        let n = inner.len();
        self.doc.glue_copies(&mut inner);
        // What the submodel is glued to, all of it stays glued to.
        if r.glue.is_some() {
            inner.iter_mut().for_each(|q| q.glue = r.glue);
        }
        self.push_undo();
        self.doc.lines.remove(line);
        for (k, q) in inner.into_iter().enumerate() {
            self.doc.lines.insert(line + k, Line::Part(q));
        }
        self.selection = (line..line + n).collect();
        self.changed();
        n
    }

    /// Every part of colour `from` in the current model becomes `to`. One undo step.
    pub fn replace_colour(&mut self, from: u32, to: u32) -> usize {
        let sm = self.sm();
        let lines: Vec<usize> = self.doc.parts_with_steps(&sm).into_iter().map(|p| p.0).filter(|l| self.doc.part(*l).is_some_and(|p| p.color == from)).collect();
        if lines.is_empty() || from == to {
            return 0;
        }
        self.push_undo();
        for l in &lines {
            self.doc.part_mut(*l).unwrap().color = to;
        }
        self.changed();
        lines.len()
    }

    /// Eyedropper: the current colour becomes the first selected part's colour.
    pub fn pick_colour_from_selection(&mut self) -> Option<u32> {
        let c = self.selected_parts().first().and_then(|l| self.doc.part(*l)).map(|p| p.color)?;
        self.cur_color = c;
        Some(c)
    }

    /// A point for the measure tool: a connector near the click, else the part surface (box),
    /// else the ground.
    pub fn measure_point(&mut self, pos: Pos2) -> Option<Vec3> {
        let mut best: Option<(f32, Vec3)> = None;
        for (_, c) in self.visible_connectors() {
            if let Some((sp, _)) = self.to_screen(c.pos) {
                let d = sp.distance(pos);
                if d < 10.0 && best.is_none_or(|b| d < b.0) {
                    best = Some((d, c.pos));
                }
            }
        }
        if let Some(b) = best {
            return Some(b.1);
        }
        let (o, d) = self.ray_at(pos);
        if let Some((l, _, local)) = self.pick(o, d) {
            return self.doc.part(l).map(|p| p.m.transform_point3(local));
        }
        (d.y.abs() > 1e-6).then(|| o + d * (-o.y / d.y)).filter(|_| -o.y / d.y > 0.0)
    }

    /// Measure click: first point, second point, then start again.
    pub fn measure_click(&mut self, pos: Pos2) {
        if self.features.measure.len() >= 2 {
            self.features.measure.clear();
        }
        if let Some(p) = self.measure_point(pos) {
            self.features.measure.push(p);
            if let Some(d) = self.measured() {
                self.status = measure_text(d);
            }
        }
    }

    pub fn measured(&self) -> Option<f32> {
        match self.features.measure.as_slice() {
            [a, b] => Some(a.distance(*b)),
            _ => None,
        }
    }

    pub fn draw_measure(&mut self, painter: &egui::Painter) {
        let pts: Vec<Pos2> = self.features.measure.iter().filter_map(|p| self.to_screen(*p).map(|s| s.0)).collect();
        let col = Color32::from_rgb(255, 220, 60);
        for p in &pts {
            painter.circle_filled(*p, 4.0, col);
        }
        if let ([a, b], Some(d)) = (pts.as_slice(), self.measured()) {
            painter.line_segment([*a, *b], Stroke::new(2.0, col));
            let mid = Pos2::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
            painter.text(mid + EVec2::new(8.0, -8.0), egui::Align2::LEFT_BOTTOM, measure_text(d), egui::FontId::proportional(14.0), col);
        }
    }

    pub fn stats_lines(&mut self) -> Vec<(String, String)> {
        let bom = bill_of_materials(&self.doc);
        let total: usize = bom.iter().map(|b| b.2).sum();
        let kinds: HashSet<&String> = bom.iter().map(|b| &b.0).collect();
        let colours: HashSet<u32> = bom.iter().map(|b| b.1).collect();
        let sm = self.doc.submodels()[0].clone();
        let mut bb = Aabb::empty();
        for i in collect_instances(&self.doc, &sm) {
            let b = self.lib.part(&i.name).body().transformed(&i.m);
            bb.add(b.min);
            bb.add(b.max);
        }
        let size = if bb.is_empty() { Vec3::ZERO } else { bb.max - bb.min };
        vec![
            ("Parts".into(), total.to_string()),
            ("Different parts".into(), kinds.len().to_string()),
            ("Part + colour lots".into(), bom.len().to_string()),
            ("Colours".into(), colours.len().to_string()),
            ("Steps (main model)".into(), self.doc.step_count(&sm).to_string()),
            ("Submodels".into(), (self.doc.submodels().len().saturating_sub(1)).to_string()),
            ("Size".into(), format!("{} × {} studs, {} bricks high", fmt_num((size.x / STUD * 10.0).round() / 10.0), fmt_num((size.z / STUD * 10.0).round() / 10.0), fmt_num((size.y / crate::BRICK * 10.0).round() / 10.0))),
            ("Size (mm)".into(), format!("{} × {} × {}", fmt_num((size.x * MM_PER_LDU).round()), fmt_num((size.z * MM_PER_LDU).round()), fmt_num((size.y * MM_PER_LDU).round()))),
            ("Hidden parts".into(), self.hidden_count().to_string()),
            ("Without BrickLink colour".into(), bom.iter().filter(|b| bricklink_colour(b.1).is_none()).count().to_string()),
        ]
    }
}
