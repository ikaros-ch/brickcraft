//! Reference images (Model > Add Reference Image): pictures placed in the building area to build
//! over or next to. Kept in the .io like Studio keeps them: `referenceImages.json` (a list) and
//! the pictures under `ReferenceImages/`. Studio's own fields are written as BrickCraft reads
//! them from Studio's files (property names); BrickCraft's exact placement goes in its own fields.

use crate::iofile::IoFile;
use glam::Vec3;
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Facing {
    /// Lying on the ground (seen from above).
    Ground,
    /// Standing, facing the front (-z).
    Front,
    /// Standing, facing the side (-x).
    Side,
}

impl Facing {
    pub fn name(self) -> &'static str {
        match self {
            Facing::Ground => "ground",
            Facing::Front => "front",
            Facing::Side => "side",
        }
    }
    pub fn parse(s: &str) -> Option<Facing> {
        [Facing::Ground, Facing::Front, Facing::Side].into_iter().find(|f| f.name() == s)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RefImage {
    /// File name under ReferenceImages/.
    pub name: String,
    pub png: Vec<u8>,
    /// Centre, LDraw units (y down).
    pub pos: Vec3,
    /// Width and height, LDraw units.
    pub size: [f32; 2],
    pub facing: Facing,
    pub opacity: f32,
    pub hidden: bool,
    pub locked: bool,
    /// Drawn over the parts.
    pub overlay: bool,
}

impl RefImage {
    /// A picture 20 studs wide lying on the ground under the model's centre.
    pub fn new(name: &str, png: Vec<u8>) -> Result<RefImage, String> {
        let img = image::load_from_memory(&png).map_err(|e| format!("not a picture: {e}"))?;
        let w = 400.0;
        let h = w * img.height() as f32 / img.width().max(1) as f32;
        Ok(RefImage { name: name.to_string(), png, pos: Vec3::ZERO, size: [w, h], facing: Facing::Ground, opacity: 0.6, hidden: false, locked: false, overlay: true })
    }

    /// Corners (world, LDU): top-left, top-right, bottom-right, bottom-left of the picture.
    pub fn corners(&self) -> [Vec3; 4] {
        let (hw, hh) = (self.size[0] / 2.0, self.size[1] / 2.0);
        let (u, v) = match self.facing {
            Facing::Ground => (Vec3::X, Vec3::Z),
            Facing::Front => (Vec3::X, Vec3::Y),
            Facing::Side => (Vec3::Z, Vec3::Y),
        };
        let c = self.pos;
        [c - u * hw - v * hh, c + u * hw - v * hh, c + u * hw + v * hh, c - u * hw + v * hh]
    }
}

#[derive(Clone, Debug, Default)]
pub struct RefImages {
    pub list: Vec<RefImage>,
    /// Changed since read: saving writes them.
    pub edited: bool,
    /// Goes up with every change.
    pub rev: u64,
}

fn v3(v: &Value) -> Option<Vec3> {
    let f = |k: &str| v.get(k).or_else(|| v.get(&k.to_uppercase())).and_then(Value::as_f64).map(|x| x as f32);
    Some(Vec3::new(f("x")?, f("y")?, f("z")?))
}

impl RefImages {
    pub fn from_io(io: &IoFile) -> RefImages {
        let mut out = RefImages::default();
        let Some(list) = io.get("referenceImages.json").and_then(|b| serde_json::from_slice::<Value>(b).ok()) else { return out };
        for r in list.as_array().into_iter().flatten() {
            let name = r.get("ImageName").and_then(Value::as_str).unwrap_or("").to_string();
            let Some(png) = io.get(&format!("ReferenceImages/{name}")).map(|b| b.to_vec()) else { continue };
            let Ok(mut ri) = RefImage::new(&name, png) else { continue };
            // BrickCraft's own fields first; otherwise Studio's, read as LDraw units (inferred).
            if let Some(p) = r.get("BcPosition").and_then(Value::as_array).filter(|a| a.len() == 3) {
                ri.pos = Vec3::new(p[0].as_f64().unwrap_or(0.0) as f32, p[1].as_f64().unwrap_or(0.0) as f32, p[2].as_f64().unwrap_or(0.0) as f32);
            } else if let Some(p) = r.get("InternalPosition").and_then(v3) {
                ri.pos = Vec3::new(p.x, -p.y, p.z);
            }
            if let Some(s) = r.get("BcSize").and_then(Value::as_array).filter(|a| a.len() == 2) {
                ri.size = [s[0].as_f64().unwrap_or(400.0) as f32, s[1].as_f64().unwrap_or(400.0) as f32];
            } else if let Some(s) = r.get("InternalScale").and_then(v3) {
                ri.size = [ri.size[0] * s.x.abs().max(0.01), ri.size[1] * s.y.abs().max(0.01)];
            }
            if let Some(f) = r.get("BcFacing").and_then(Value::as_str).and_then(Facing::parse) {
                ri.facing = f;
            }
            ri.opacity = r.get("Opacity").and_then(Value::as_f64).unwrap_or(0.6) as f32;
            ri.hidden = r.get("IsHidden").and_then(Value::as_bool).unwrap_or(false);
            ri.locked = r.get("IsLocked").and_then(Value::as_bool).unwrap_or(false);
            ri.overlay = r.get("IsOverlay").and_then(Value::as_bool).unwrap_or(true);
            out.list.push(ri);
        }
        out
    }

    /// Writes the list and pictures into the .io (old pictures removed first).
    pub fn write_into(&self, io: &mut IoFile) {
        io.entries.retain(|e| !e.0.starts_with("ReferenceImages/") && e.0 != "referenceImages.json");
        if self.list.is_empty() {
            return;
        }
        let rows: Vec<Value> = self
            .list
            .iter()
            .map(|r| {
                json!({
                    "ImageName": r.name,
                    "InternalPosition": { "x": r.pos.x, "y": -r.pos.y, "z": r.pos.z },
                    "InternalRotation": { "x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0 },
                    "InternalScale": { "x": 1.0, "y": 1.0, "z": 1.0 },
                    "IsOverlay": r.overlay,
                    "FreeScaling": false,
                    "IsLocked": r.locked,
                    "IsHidden": r.hidden,
                    "Opacity": r.opacity,
                    "CustomName": "",
                    "BcPosition": [r.pos.x, r.pos.y, r.pos.z],
                    "BcSize": r.size,
                    "BcFacing": r.facing.name(),
                })
            })
            .collect();
        io.set_entry("referenceImages.json", serde_json::to_vec_pretty(&rows).unwrap_or_default());
        for r in &self.list {
            io.set_entry(&format!("ReferenceImages/{}", r.name), r.png.clone());
        }
    }

    /// Adds a picture under a file name not used yet; returns its index.
    pub fn add(&mut self, file_name: &str, png: Vec<u8>) -> Result<usize, String> {
        let stem = file_name.rsplit(['/', '\\']).next().unwrap_or("picture").to_string();
        let stem = stem.rsplit_once('.').map(|s| s.0.to_string()).unwrap_or(stem);
        let mut name = format!("{stem}.png");
        let mut k = 2;
        while self.list.iter().any(|r| r.name.eq_ignore_ascii_case(&name)) {
            name = format!("{stem}-{k}.png");
            k += 1;
        }
        // Stored as PNG whatever it came as.
        let img = image::load_from_memory(&png).map_err(|e| format!("not a picture: {e}"))?;
        let mut bytes = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        self.list.push(RefImage::new(&name, bytes)?);
        self.touch();
        Ok(self.list.len() - 1)
    }

    pub fn touch(&mut self) {
        self.edited = true;
        self.rev += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_images_travel_in_the_io() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(40, 20, image::Rgba([200, 30, 30, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let mut r = RefImages::default();
        let k = r.add("C:/photos/car side.jpg", png.clone()).unwrap();
        assert_eq!(r.list[k].name, "car side.png");
        assert_eq!(r.list[k].size, [400.0, 200.0], "keeps the picture's shape");
        r.list[k].pos = Vec3::new(20.0, -24.0, 40.0);
        r.list[k].facing = Facing::Front;
        r.add("car side.png", png).unwrap();
        assert_eq!(r.list[1].name, "car side-2.png");
        let mut io = IoFile::default();
        r.write_into(&mut io);
        assert!(io.get("ReferenceImages/car side.png").is_some() && io.get("referenceImages.json").is_some());
        let back = RefImages::from_io(&io);
        assert_eq!(back.list, r.list);
        let c = back.list[0].corners();
        assert_eq!(c[0], Vec3::new(-180.0, -124.0, 40.0));
    }
}

// ------------------------------------------------------------ the window side

use crate::App;
use eframe::egui;

impl App {
    fn refimg_texture(&mut self, ctx: &egui::Context, r: &RefImage) -> Option<egui::TextureHandle> {
        let key = format!("{}/{}", r.name, r.png.len());
        if let Some(t) = self.refimg_tex.get(&key) {
            return Some(t.clone());
        }
        let img = image::load_from_memory(&r.png).ok()?.into_rgba8();
        let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
        let t = ctx.load_texture(format!("refimg-{key}"), ci, egui::TextureOptions::LINEAR);
        self.refimg_tex.insert(key, t.clone());
        Some(t)
    }

    /// Reference images over the 3D view, each on a grid of small pieces so perspective looks right.
    pub fn draw_reference_images(&mut self, ui: &egui::Ui, rect: egui::Rect) {
        let painter = ui.painter_at(rect);
        for r in self.ed.refimgs.list.clone() {
            if r.hidden {
                continue;
            }
            let Some(tex) = self.refimg_texture(ui.ctx(), &r) else { continue };
            let c = r.corners();
            const N: usize = 8;
            let mut mesh = egui::Mesh::with_texture(tex.id());
            let tint = egui::Color32::from_white_alpha((r.opacity.clamp(0.0, 1.0) * 255.0) as u8);
            let mut ok = true;
            for j in 0..=N {
                for i in 0..=N {
                    let (u, v) = (i as f32 / N as f32, j as f32 / N as f32);
                    let p = c[0] + (c[1] - c[0]) * u + (c[3] - c[0]) * v;
                    match self.to_screen(p) {
                        Some((s, _)) => mesh.vertices.push(egui::epaint::Vertex { pos: s, uv: egui::pos2(u, v), color: tint }),
                        None => ok = false,
                    }
                }
            }
            if !ok {
                continue;
            }
            for j in 0..N as u32 {
                for i in 0..N as u32 {
                    let a = j * (N as u32 + 1) + i;
                    let b = a + N as u32 + 1;
                    mesh.indices.extend_from_slice(&[a, a + 1, b + 1, a, b + 1, b]);
                }
            }
            painter.add(egui::Shape::mesh(mesh));
        }
    }

    pub fn add_reference_image_dialog(&mut self) {
        let Some(p) = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg", "bmp", "gif"]).pick_file() else { return };
        let name = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        self.ed.status = match std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| self.ed.add_reference_image(&name, b)) {
            Ok(_) => format!("Added the reference image {name}: place it in Reference images (right panel)"),
            Err(e) => format!("Could not add it: {e}"),
        };
    }

    /// Reference images in the right panel: place, size, fade, hide, remove.
    pub fn reference_panel(&mut self, ui: &mut egui::Ui) {
        let n = self.ed.refimgs.list.len();
        egui::CollapsingHeader::new(egui::RichText::new(format!("{} ({n})", crate::i18n::t("Reference images"))).strong()).default_open(n > 0).show(ui, |ui| {
            if ui.button(crate::i18n::t("Add reference image…")).clicked() {
                self.add_reference_image_dialog();
            }
            let mut change: Option<(usize, RefImage)> = None;
            let mut remove = None;
            for (k, r) in self.ed.refimgs.list.iter().enumerate() {
                let mut e = r.clone();
                ui.separator();
                ui.horizontal(|ui| {
                    ui.strong(&r.name);
                    if ui.small_button(crate::i18n::t("Remove")).clicked() {
                        remove = Some(k);
                    }
                });
                ui.add_enabled_ui(!r.locked, |ui| {
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt(("ri-face", k)).selected_text(e.facing.name()).show_ui(ui, |ui| {
                            for f in [Facing::Ground, Facing::Front, Facing::Side] {
                                ui.selectable_value(&mut e.facing, f, f.name());
                            }
                        });
                        let mut w = e.size[0] / 20.0;
                        if ui.add(egui::DragValue::new(&mut w).range(1.0..=400.0).speed(0.2).suffix(" studs wide")).changed() {
                            let k = e.size[1] / e.size[0];
                            e.size = [w * 20.0, w * 20.0 * k];
                        }
                    });
                    ui.horizontal(|ui| {
                        let mut s = [e.pos.x / 20.0, -e.pos.y / 8.0, e.pos.z / 20.0];
                        let mut moved = false;
                        for (i, l) in ["x", "y", "z"].iter().enumerate() {
                            moved |= ui.add(egui::DragValue::new(&mut s[i]).speed(0.1).prefix(format!("{l} "))).changed();
                        }
                        if moved {
                            e.pos = glam::Vec3::new(s[0] * 20.0, -s[1] * 8.0, s[2] * 20.0);
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.add(egui::Slider::new(&mut e.opacity, 0.05..=1.0).text("opacity"));
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut e.hidden, crate::i18n::t("Hide"));
                    ui.checkbox(&mut e.locked, crate::i18n::t("Lock"));
                });
                if e != *r {
                    change = Some((k, e));
                }
            }
            if let Some((k, e)) = change {
                let _ = self.ed.edit_reference_image(k, |r| *r = e);
            }
            if let Some(k) = remove {
                let _ = self.ed.remove_reference_image(k);
            }
        });
    }
}
