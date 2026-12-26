//! Brick Creator: make new parts as LDraw files. Block maker (bricks, plates, tiles, boxes,
//! Technic-style blocks of any size), combine the selection into one part, and true
//! mirror-image copies. Parts are saved in their own folder, show in the palette under
//! "Brick Creator", and travel inside the models that use them (see roundtrip.rs).

use crate::builtin::{box_text, header, reference, ID, INTO_FROM_NEG_Z, INTO_FROM_POS_Z};
use crate::ldraw::*;
use crate::{App, Entry, PLATE, STUD};
use eframe::egui;
use glam::{Mat4, Vec3};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BlockKind {
    Brick,
    Plate,
    Tile,
    Box,
    Technic,
}

impl BlockKind {
    pub const ALL: [BlockKind; 5] = [BlockKind::Brick, BlockKind::Plate, BlockKind::Tile, BlockKind::Box, BlockKind::Technic];
    /// (height in plates, studs, underside tubes, pin holes) for the preset.
    pub fn preset(self) -> (u32, bool, bool, bool) {
        match self {
            BlockKind::Brick => (3, true, true, false),
            BlockKind::Plate => (1, true, true, false),
            BlockKind::Tile => (1, false, true, false),
            BlockKind::Box => (3, false, false, false),
            BlockKind::Technic => (3, true, true, true),
        }
    }
}

pub struct Designer {
    pub open: bool,
    /// Folder holding parts/ for designed parts.
    pub root: Option<PathBuf>,
    pub kind: BlockKind,
    pub w: u32,
    pub d: u32,
    pub h: u32,
    pub studs: bool,
    pub tubes: bool,
    pub holes: bool,
    pub desc: String,
    pub combine_name: String,
    pub entries: Vec<Entry>,
    preview: Option<(String, egui::TextureHandle)>,
}

impl Designer {
    pub fn new(root: Option<PathBuf>) -> Designer {
        Designer {
            open: false,
            root,
            kind: BlockKind::Brick,
            w: 4,
            d: 2,
            h: 3,
            studs: true,
            tubes: true,
            holes: false,
            desc: String::new(),
            combine_name: String::new(),
            entries: Vec::new(),
            preview: None,
        }
    }

    /// File name for the current block settings.
    pub fn block_name(&self) -> String {
        let kind = format!("{:?}", self.kind).to_lowercase();
        format!("bc-{kind}-{}x{}x{}{}{}{}.dat", self.d, self.w, self.h, if self.studs { "" } else { "-ns" }, if self.tubes { "" } else { "-nt" }, if self.holes { "-h" } else { "" })
    }

    pub fn block_desc(&self) -> String {
        if !self.desc.trim().is_empty() {
            return self.desc.trim().to_string();
        }
        let kind = format!("{:?}", self.kind);
        let tall = if self.h % 3 == 0 && self.h > 0 { format!("{} brick{}", self.h / 3, if self.h == 3 { "" } else { "s" }) } else { format!("{} plate{}", self.h, if self.h == 1 { "" } else { "s" }) };
        format!("{kind} {} x {} ({tall} high){}{}", self.d, self.w, if self.studs { "" } else { ", no studs" }, if self.holes { ", pin holes" } else { "" })
    }
}

/// BrickCraft's own custom parts folder, laid out like the original's (parts\ inside):
/// %LOCALAPPDATA%\BrickCraft\CustomParts. Parts made in the Brick Creator go here.
pub fn default_designer_dir() -> Option<PathBuf> {
    if let Some(d) = crate::data_dir() {
        return Some(d.join("CustomParts"));
    }
    let base = std::env::var("LOCALAPPDATA").or_else(|_| std::env::var("HOME")).ok()?;
    let dir = Path::new(&base).join("BrickCraft").join("CustomParts");
    // Parts made before the folder moved (%APPDATA%\brickcraft\brick-creator) come along once.
    if let Ok(old) = std::env::var("APPDATA").map(|a| Path::new(&a).join("brickcraft").join("brick-creator").join("parts")) {
        if let Ok(rd) = std::fs::read_dir(&old) {
            for e in rd.flatten() {
                let to = dir.join("parts").join(e.file_name());
                if !to.exists() && std::fs::create_dir_all(dir.join("parts")).is_ok() {
                    let _ = std::fs::copy(e.path(), to);
                }
            }
        }
    }
    Some(dir)
}

/// Files Studio keeps beside each custom part: (folder, extension). PartDesigner writes them empty
/// for parts whose studs and tubes are LDraw primitives (seen in the owner's Stud.io folder).
pub const STUDIO_SIDE_FILES: [(&str, &str); 2] = [("connectivity", "conn"), ("collider", "col")];

/// Lowercase LDraw-friendly file name ending in .dat.
pub fn clean_name(s: &str) -> String {
    let base: String = s.trim().trim_end_matches(".dat").to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    format!("{}.dat", if base.is_empty() { "custom-part".to_string() } else { base })
}

/// LDraw text for a block `w` studs along X, `d` along Z, `h` plates high. Studs are stud.dat
/// references, underside tubes stud3/stud4 markers, pin holes peghole.dat on the ±Z faces,
/// so the usual snap-point rules apply to designed parts too.
#[allow(clippy::too_many_arguments)]
pub fn block_text(desc: &str, name: &str, w: u32, d: u32, h: u32, studs: bool, tubes: bool, holes: bool) -> String {
    let mut s = String::new();
    header(&mut s, desc, name);
    s.push_str("0 !CATEGORY Brick Creator\n");
    let (w, d) = (w.clamp(1, 48), d.clamp(1, 48));
    let (ww, dd, hh) = (w as f32 * STUD, d as f32 * STUD, h.clamp(1, 90) as f32 * PLATE);
    box_text(&mut s, -ww / 2.0, ww / 2.0, 0.0, hh, -dd / 2.0, dd / 2.0);
    if studs {
        for i in 0..w {
            for k in 0..d {
                reference(&mut s, [-ww / 2.0 + 10.0 + STUD * i as f32, 0.0, -dd / 2.0 + 10.0 + STUD * k as f32], ID, "stud.dat");
            }
        }
    }
    if tubes {
        if w >= 2 && d >= 2 {
            for i in 1..w {
                for k in 1..d {
                    reference(&mut s, [-ww / 2.0 + STUD * i as f32, hh, -dd / 2.0 + STUD * k as f32], ID, "stud4.dat");
                }
            }
        } else if w.max(d) >= 2 {
            for i in 1..w.max(d) {
                let t = -(w.max(d) as f32) * 10.0 + STUD * i as f32;
                reference(&mut s, if w >= d { [t, hh, 0.0] } else { [0.0, hh, t] }, ID, "stud3.dat");
            }
        } else {
            reference(&mut s, [0.0, hh, 0.0], ID, "stud3.dat");
        }
    }
    if holes {
        // Pin holes run along Z, between the studs, at a Technic brick's hole height.
        let y = if hh >= 24.0 { 10.0 } else { hh / 2.0 };
        let xs: Vec<f32> = if w == 1 { vec![0.0] } else { (1..w).map(|i| -ww / 2.0 + STUD * i as f32).collect() };
        for x in xs {
            reference(&mut s, [x, y, dd / 2.0], INTO_FROM_POS_Z, "peghole.dat");
            reference(&mut s, [x, y, -dd / 2.0], INTO_FROM_NEG_Z, "peghole.dat");
        }
    }
    s
}

fn matrix_text(m: &Mat4) -> String {
    let nums = [
        m.w_axis.x, m.w_axis.y, m.w_axis.z,
        m.x_axis.x, m.y_axis.x, m.z_axis.x,
        m.x_axis.y, m.y_axis.y, m.z_axis.y,
        m.x_axis.z, m.y_axis.z, m.z_axis.z,
    ];
    nums.iter().map(|v| fmt_num(*v)).collect::<Vec<_>>().join(" ")
}

/// The part files a model needs that other computers don't have (following references inside
/// them), for embedding: flexible parts and others that came with the open file, parts made in
/// the Brick Creator and parts from the custom parts folder. In a fixed order.
pub fn own_files_for(lib: &Library, doc: &Document) -> Vec<(String, Vec<u8>)> {
    let submodels: Vec<String> = doc.submodels().iter().map(|s| norm_name(&s.name)).collect();
    let mut out: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut queue: Vec<String> = doc.lines.iter().filter_map(|l| if let Line::Part(p) = l { Some(norm_name(&p.name)) } else { None }).collect();
    queue.sort_unstable();
    queue.dedup();
    while let Some(n) = queue.pop() {
        // A name that leaves the parts folders (`../`, a drive) could put any file of this
        // computer into a model that is passed on.
        let inside = Path::new(&n).components().all(|c| matches!(c, std::path::Component::Normal(_)));
        if !inside || out.contains_key(&n) || submodels.contains(&n) {
            continue;
        }
        let Some(bytes) = lib.own_file(&n) else { continue };
        for l in String::from_utf8_lossy(&bytes).lines() {
            if let Line::Part(p) = parse_line(l) {
                queue.push(norm_name(&p.name));
            }
        }
        out.insert(n, bytes);
    }
    out.into_iter().collect()
}

impl App {





    pub fn designer_window(&mut self, ctx: &egui::Context) {
        if !self.designer.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Brick Creator").open(&mut open).default_width(360.0).show(ctx, |ui| {
            ui.heading(crate::i18n::t("Block maker"));
            ui.horizontal_wrapped(|ui| {
                for k in BlockKind::ALL {
                    if ui.selectable_label(self.designer.kind == k, format!("{k:?}")).clicked() {
                        self.designer.kind = k;
                        let (h, s, t, ho) = k.preset();
                        (self.designer.h, self.designer.studs, self.designer.tubes, self.designer.holes) = (h, s, t, ho);
                    }
                }
            });
            egui::Grid::new("block").show(ui, |ui| {
                ui.label(crate::i18n::t("Width (studs, X)"));
                ui.add(egui::DragValue::new(&mut self.designer.w).range(1..=48));
                ui.end_row();
                ui.label(crate::i18n::t("Depth (studs, Z)"));
                ui.add(egui::DragValue::new(&mut self.designer.d).range(1..=48));
                ui.end_row();
                ui.label(crate::i18n::t("Height (plates)"));
                ui.add(egui::DragValue::new(&mut self.designer.h).range(1..=90));
                ui.end_row();
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.designer.studs, crate::i18n::t("Studs on top"));
                ui.checkbox(&mut self.designer.tubes, crate::i18n::t("Tubes underneath"));
                ui.checkbox(&mut self.designer.holes, crate::i18n::t("Pin holes"));
            });
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Name"));
                let hint = self.designer.block_desc();
                ui.add(egui::TextEdit::singleline(&mut self.designer.desc).hint_text(hint).desired_width(220.0));
            });
            // Preview from the same LDraw text the part will be saved as.
            let name = self.designer.block_name();
            let key = format!("{name}|{}|{}", self.designer.block_desc(), self.cur_color);
            if self.designer.preview.as_ref().map(|p| &p.0) != Some(&key) {
                let d = &self.designer;
                let text = block_text(&d.block_desc(), "designer-preview.dat", d.w, d.d, d.h, d.studs, d.tubes, d.holes);
                self.lib.put_virtual("designer-preview.dat", text.into_bytes());
                let img = crate::export::part_picture(&mut self.ed.lib, "designer-preview.dat", self.ed.cur_color, 160, if self.dark { [44, 45, 50] } else { [246, 247, 250] });
                let ci = egui::ColorImage::from_rgb([img.width() as usize, img.height() as usize], img.as_raw());
                self.designer.preview = Some((key, ctx.load_texture("designer-preview", ci, egui::TextureOptions::LINEAR)));
            }
            if let Some((_, t)) = &self.designer.preview {
                ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(160.0, 160.0)));
            }
            ui.label(format!("File: {name}"));
            ui.horizontal(|ui| {
                if ui.button(crate::i18n::t("Save part")).clicked() {
                    if let Err(e) = self.save_block() {
                        self.status = format!("Could not save: {e}");
                    }
                }
                if ui.button(crate::i18n::t("Save and place")).clicked() {
                    match self.save_block() {
                        Ok(n) => {
                            self.placing = Some(n);
                            self.mode = crate::Mode::Build;
                        }
                        Err(e) => self.status = format!("Could not save: {e}"),
                    }
                }
            });
            ui.separator();
            ui.heading(crate::i18n::t("Combine selection"));
            ui.label(format!("{} part(s) selected; they become one part, each keeping its colour.", self.selection.len()));
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Part name"));
                ui.add(egui::TextEdit::singleline(&mut self.designer.combine_name).hint_text(crate::i18n::t("my-part")).desired_width(180.0));
            });
            if ui.add_enabled(self.selection.len() >= 2, egui::Button::new(crate::i18n::t("Combine into one part"))).clicked() {
                let name = if self.designer.combine_name.trim().is_empty() { format!("combined-{}", self.designer.entries.len() + 1) } else { self.designer.combine_name.clone() };
                if let Err(e) = self.combine_selection(&name, &name) {
                    self.status = format!("Could not combine: {e}");
                }
            }
            ui.separator();
            ui.heading(crate::i18n::t("Mirror"));
            if ui.add_enabled(!self.selection.is_empty(), egui::Button::new(crate::i18n::t("True mirror of selection"))).on_hover_text("Mirror-image parts, not just mirrored positions").clicked() {
                self.mirror_selection();
            }
            if let Some(r) = &self.designer.root {
                ui.small(format!("Designed parts are kept in {}", r.join("parts").display()));
            }
        });
        self.designer.open = open;
    }
}


impl crate::editor::Editor {
    /// Lists the designed parts for the palette ("Brick Creator" group).
    pub fn refresh_designer_entries(&mut self) {
        let mut list = Vec::new();
        if let Some(root) = &self.designer.root {
            if let Ok(rd) = std::fs::read_dir(root.join("parts")) {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().to_lowercase();
                    if !name.ends_with(".dat") {
                        continue;
                    }
                    let text = std::fs::read(e.path()).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default();
                    let (desc, _) = crate::part_header(&text, &name);
                    list.push((name, desc, "Brick Creator".to_string()));
                }
            }
        }
        list.sort_by(|a, b| a.1.cmp(&b.1));
        self.designer.entries = list;
        self.rebuild_catalogue();
    }
}


impl crate::editor::Editor {
    pub(crate) fn designer_write(&mut self, name: &str, text: &str) -> Result<PathBuf, String> {
        let root = self.designer.root.clone().ok_or("no folder for designed parts")?;
        let dir = root.join("parts");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(name);
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
        self.lib.designer_root = Some(root);
        self.lib.clear_cache();
        self.stale_thumbs.push(name.to_lowercase());
        self.refresh_designer_entries();
        Ok(path)
    }

    /// Saves the block from the current settings; returns its file name.
    pub fn save_block(&mut self) -> Result<String, String> {
        let d = &self.designer;
        let name = d.block_name();
        let text = block_text(&d.block_desc(), &name, d.w, d.d, d.h, d.studs, d.tubes, d.holes);
        self.designer_write(&name, &text)?;
        self.status = format!("Saved part {name}");
        Ok(name)
    }

    /// One new part made of the selected parts (each keeps its colour), placed where they were.
    /// One undo step. Returns the new part's file name.
    pub fn combine_selection(&mut self, name: &str, desc: &str) -> Result<String, String> {
        let sel = self.selected_parts();
        if sel.len() < 2 {
            return Err("select at least two parts".into());
        }
        let name = clean_name(name);
        let mut bb = Aabb::empty();
        for l in &sel {
            let p = self.doc.part(*l).unwrap().clone();
            let b = self.lib.part(&p.name).body().transformed(&p.m);
            bb.add(b.min);
            bb.add(b.max);
        }
        let c = bb.center();
        // Origin like LDraw bricks: top centre, on the stud/plate grid.
        let origin = Vec3::new((c.x / 10.0).round() * 10.0, (bb.min.y / PLATE).round() * PLATE, (c.z / 10.0).round() * 10.0);
        let mut text = String::new();
        header(&mut text, if desc.trim().is_empty() { "Combined part" } else { desc.trim() }, &name);
        text.push_str("0 !CATEGORY Brick Creator\n");
        for l in &sel {
            let p = self.doc.part(*l).unwrap();
            let m = Mat4::from_translation(-origin) * p.m;
            text.push_str(&format!("1 {} {} {}\n", fmt_color(p.color), matrix_text(&m), p.name));
        }
        self.designer_write(&name, &text)?;
        let sm = self.sm();
        let steps: BTreeMap<usize, usize> = self.doc.parts_with_steps(&sm).into_iter().collect();
        let step = sel.iter().filter_map(|l| steps.get(l)).min().copied().unwrap_or(0);
        self.push_undo();
        let mut sorted = sel.clone();
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        for l in sorted {
            self.doc.lines.remove(l);
        }
        let sm = self.sm();
        let (idx, _) = self.doc.insert_part(&sm, step, PartLine { color: 16, m: Mat4::from_translation(origin), name: name.clone(), orig: None, hidden: false, glow: None, glue: None, play: None });
        self.selection = vec![idx];
        self.status = format!("Combined {} parts into {name}", sel.len());
        self.changed();
        Ok(name)
    }

    /// The mirror-image counterpart of a part, made on first use ("mirror-NAME"). Mirroring a
    /// mirror gives the original back.
    pub fn mirrored_part(&mut self, name: &str) -> Result<String, String> {
        let n = norm_name(name);
        if let Some(orig) = n.strip_prefix("mirror-") {
            return Ok(orig.to_string());
        }
        let m = format!("mirror-{n}");
        let exists = self.designer.root.as_ref().is_some_and(|r| r.join("parts").join(&m).is_file());
        if !exists {
            let desc = self.lib.description(name);
            let mut text = String::new();
            header(&mut text, &format!("Mirror of {desc}"), &m);
            text.push_str("0 !CATEGORY Brick Creator\n");
            text.push_str(&format!("1 16 0 0 0 -1 0 0 0 1 0 0 0 1 {name}\n"));
            self.designer_write(&m, &text)?;
        }
        Ok(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_has_studs_and_holes_from_geometry() {
        let mut lib = Library::new(None);
        lib.put_virtual("t.dat", block_text("Test", "t.dat", 4, 1, 3, true, true, true).into_bytes());
        let g = lib.part("t.dat");
        let n = |k: ConnKind| g.conns.iter().filter(|c| c.kind == k).count();
        assert_eq!((n(ConnKind::Stud), n(ConnKind::AntiStud), n(ConnKind::PinHole)), (4, 4, 6));
        assert_eq!(clean_name("My Part!"), "my-part-.dat");
    }
}
