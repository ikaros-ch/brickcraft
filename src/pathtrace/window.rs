//! File > Render Image: the render window, laid out like Studio's. On the left a live preview (the
//! path tracer itself, at preview size, refining while nothing changes) to set up the shot: drag
//! to turn the camera, right-drag to pan, the wheel to zoom; move the other models in the scene;
//! click a point to focus on it. Image size below it. On the right every setting: quality,
//! background and light, surroundings, the models in the scene, device, camera, depth of field.
//! Render opens the progress window (`photo_window`) with the full-size picture.

use super::env::{self, Surround};
use super::*;
use crate::ldraw::{collect_instances, Document, Instance};
use eframe::egui;
use std::path::PathBuf;

/// Studio's image sizes (Preset list).
pub const PRESETS: [(u32, u32, &str); 18] = [
    (1080, 1080, "1:1"), (640, 480, "4:3"), (800, 600, "4:3"), (1024, 768, "4:3"), (1280, 960, "4:3"), (1600, 1200, "4:3"), (2048, 1536, "4:3"), (4096, 3072, "4:3"),
    (1620, 1080, "3:2"), (2160, 1440, "3:2"), (3240, 2160, "3:2"),
    (1024, 576, "16:9"), (1280, 720, "16:9"), (1600, 900, "16:9"), (1920, 1080, "16:9"), (2560, 1440, "16:9"), (3840, 2160, "16:9"), (4096, 2304, "16:9"),
];

/// Studio's quality steps (Custom keeps the samples typed in).
pub const QUALITIES: [(&str, u32); 3] = [("Medium", 128), ("High", 512), ("Very High", 2048)];

/// Where the key light comes from (degrees turned about the vertical from left-front).
pub const LIGHT_DIRS: [(&str, f32); 6] = [("Left-Front", 0.0), ("Front", 45.0), ("Right-Front", 90.0), ("Right-Back", 180.0), ("Left-Back", 270.0), ("Left", -45.0)];

/// Another model in the render scene: its parts around their own centre (standing on y = 0),
/// where it stands and how it is turned.
#[derive(Clone)]
pub struct Extra {
    pub name: String,
    pub path: PathBuf,
    parts: Vec<Instance>,
    pub pos: Vec3,
    pub yaw: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Camera,
    MoveModel,
    Focus,
}

/// The CARTOON tab: one slider per `CartoonSettings` field.
fn cartoon_settings(ui: &mut egui::Ui, c: &mut crate::cartoon::CartoonSettings) {
    ui.label(crate::i18n::t("Flat bands of light with dark outlines."));
    ui.add(egui::Slider::new(&mut c.bands, 1..=8).text("Light bands"));
    ui.add(egui::Slider::new(&mut c.ambient, 0.0..=1.0).text("Darkest tone"));
    ui.add(egui::Slider::new(&mut c.saturation, 0.0..=2.5).text("Colour boost"));
    ui.add(egui::Slider::new(&mut c.outline_width, 0.0..=8.0).text("Outline width"));
    ui.add(egui::Slider::new(&mut c.crease, -1.0..=1.0).text("Inner lines (low = fewer)"));
    ui.add(egui::Slider::new(&mut c.depth_edge, 0.002..=0.2).logarithmic(true).text("Edge depth step"));
    ui.add(egui::Slider::new(&mut c.supersample, 1..=4).text("Smoothing (final picture)"));
    ui.horizontal(|ui| {
        ui.color_edit_button_srgb(&mut c.outline_color);
        ui.label(crate::i18n::t("Outline colour"));
    });
    ui.horizontal(|ui| {
        ui.color_edit_button_srgba_unmultiplied(&mut c.background);
        ui.label(crate::i18n::t("Background (alpha 0 = transparent)"));
    });
    ui.label(crate::i18n::t("Light direction (towards the light, y down)"));
    ui.horizontal(|ui| {
        for v in c.light.iter_mut() {
            ui.add(egui::DragValue::new(v).speed(0.02).range(-1.0..=1.0));
        }
    });
    if ui.button(crate::i18n::t("Reset")).clicked() {
        *c = Default::default();
    }
}

/// Everything the render window keeps between frames.
#[derive(Default)]
pub struct RenderUi {
    pub open: bool,
    pub set: Settings,
    pub cam: Option<Camera>,
    pub preset: usize,
    pub custom_size: bool,
    pub quality: usize,
    pub surround: Option<Surround>,
    pub env_size: f32,
    pub models: Vec<Extra>,
    pub sel: Option<usize>,
    pub mode: Mode,
    pub tab: usize,
    pub format: usize,
    pub dof: bool,
    pub cartoon: crate::cartoon::CartoonSettings,
    preview_key: String,
    /// The quick view's mesh and the scene it was made for.
    view_mesh: Option<(String, crate::render::Mesh)>,
    tex: Option<(u32, egui::TextureHandle)>,
    scene: Option<(String, Arc<Scene>)>,
    drag_last: Option<egui::Pos2>,
    pub error: Option<String>,
    /// The graphics cards found, looked up when the Device section first needs them.
    cards: Option<Vec<String>>,
    /// It shows Play as it stands at this moment.
    pub play: bool,
    /// The light that suited Play when it was last opened, and the point that the camera's place was told from.
    suits: Option<Lighting>,
    base: glam::DVec3,
    /// Play's pieces on the graphics card, for the quick view.
    sent: Option<(crate::render::Headless, u64)>,
}

impl RenderUi {
    /// What takes much room is made anew the next time.
    fn let_go(&mut self) {
        self.open = false;
        if self.play {
            (self.sent, self.scene, self.tex) = (None, None, None);
            self.preview_key.clear();
        }
    }
}

impl Extra {
    /// A model from an .io, .ldr or .mpd file, centred on its own middle and standing on y = 0.
    pub fn load(lib: &mut Library, path: &std::path::Path) -> Result<Extra, String> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let (doc, custom) = if ext == "io" {
            let io = crate::iofile::IoFile::read(path)?;
            let primary = io.primary_ldraw().ok_or("the file has no model inside")?;
            (Document::parse(io.get(primary).unwrap()), io.custom_parts())
        } else {
            crate::roundtrip::parse_ldraw(&std::fs::read(path).map_err(|e| e.to_string())?)
        };
        for (k, v) in custom {
            lib.custom.entry(k).or_insert(v);
        }
        let subs = doc.submodels();
        let mut parts = collect_instances(&doc, &subs[0]);
        if parts.is_empty() {
            return Err(format!("{} has no parts", path.display()));
        }
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for i in &parts {
            let b = lib.part(&i.name).body().transformed(&i.m);
            lo = lo.min(b.min);
            hi = hi.max(b.max);
        }
        let shift = glam::Mat4::from_translation(Vec3::new(-(lo.x + hi.x) / 2.0, -hi.y, -(lo.z + hi.z) / 2.0));
        for i in &mut parts {
            i.m = shift * i.m;
        }
        Ok(Extra { name: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), path: path.to_path_buf(), parts, pos: Vec3::ZERO, yaw: 0.0 })
    }

    fn placed(&self) -> impl Iterator<Item = Instance> + '_ {
        let m = glam::Mat4::from_translation(self.pos) * glam::Mat4::from_rotation_y(self.yaw.to_radians());
        self.parts.iter().map(move |i| Instance { m: m * i.m, ..i.clone() })
    }
}

impl crate::App {
    /// Opens the render window on the current view.
    pub fn open_render_window(&mut self) {
        self.render_side();
        let r = &mut self.photo.ui;
        r.open = true;
        let first = r.cam.is_none();
        if first {
            r.preset = if r.play { 12 } else { 2 };
            r.quality = 0;
            r.set.samples = QUALITIES[0].1;
            r.env_size = 1.0;
            r.surround = Some(Surround::None);
        }
        if self.photo.ui.play {
            let light = self.ed.play().light();
            let r = &mut self.photo.ui;
            if r.suits != Some(light) {
                (r.suits, r.set.lighting) = (Some(light), light);
            }
            r.set.focus = None;
        }
        // (the car has driven on since)
        if first || self.photo.ui.play {
            self.take_view_cam();
        }
    }

    /// The window as this workspace has it.
    fn render_side(&mut self) {
        let play = self.mode == crate::Mode::Play;
        let p = &mut self.photo;
        if p.ui.play != play {
            std::mem::swap(&mut p.ui, &mut p.other);
            p.ui.play = play;
            p.other.let_go();
        }
    }

    /// Whether the time stands still in Play, so that the picture is of this moment.
    pub fn play_poses(&self) -> bool {
        self.photo.ui.play && self.photo.ui.open
    }

    /// The picture shows what the view does.
    fn take_view_cam(&mut self) {
        let (w, h) = self.render_size();
        let aspect = w as f32 / h.max(1) as f32;
        if self.photo.ui.play {
            self.photo.ui.cam = Some(self.ed.play_camera(aspect));
            self.photo.ui.base = self.ed.play().base();
        } else {
            self.photo.ui.cam = Some(self.ed.cam_for(aspect));
        }
    }

    /// The parts the render shows: this model's visible parts and the other models in the scene
    /// where they stand.
    fn render_parts(&mut self) -> Vec<Instance> {
        let parts = self.ed.visible_instances();
        let mut parts = self.ed.fallen(parts, &self.photo.ui.set);
        for e in &self.photo.ui.models {
            parts.extend(e.placed());
        }
        parts
    }

    /// What the scene holds: changes when the model, the other models or the surroundings do.
    fn scene_key(&self) -> String {
        let r = &self.photo.ui;
        if r.play {
            return format!("{}|play|{:?}", crate::render::seams_on(), self.ed.play.as_ref().map(|p| p.stand()));
        }
        format!(
            "{}|{}|{:?}|{}",
            crate::render::seams_on(),
            self.ed.changes,
            r.models.iter().map(|m| (m.path.clone(), m.pos.to_array().map(|v| v.round() as i64), (m.yaw * 10.0).round() as i64)).collect::<Vec<_>>(),
            r.surround.as_ref().map(Surround::key).unwrap_or_default() + if r.set.settle { "|settle" } else { "" } + if r.set.cables_fall { "|cables" } else { "" }
        )
    }

    /// The scene as a plain mesh (the quick view), made again only when the scene changes. The
    /// cartoon has no `lights`.
    fn view_mesh_now(&mut self, lights: bool) {
        let key = format!("{lights}|{}", self.scene_key());
        if self.photo.ui.view_mesh.as_ref().is_some_and(|m| m.0 == key) {
            return;
        }
        use crate::render::{Look, Vertex};
        let look = if lights { Look::Lit } else { Look::Normal };
        let items: Vec<(Instance, Look)> = self.render_parts().into_iter().map(|i| (i, look)).collect();
        let mut mesh = crate::render::build_mesh(&mut self.ed.lib, &items, true);
        let surround = self.photo.ui.surround.clone().unwrap_or(Surround::None);
        // The forest's LEGO trees are parts: made again with the model's own.
        if let Some(bb) = mesh.bbox {
            let trees = surround.trees(bb.min, bb.max);
            if !trees.is_empty() {
                let mut all = items.clone();
                all.extend(super::tree_instances(&mut self.ed.lib, bb.max.y, &trees).into_iter().map(|i| (i, Look::Normal)));
                mesh = crate::render::build_mesh(&mut self.ed.lib, &all, true);
                mesh.bbox = Some(bb);
            }
        }
        if let Some(bb) = mesh.bbox {
            let mut tris = surround.tris(bb.min, bb.max).unwrap_or_else(|e| {
                self.photo.ui.error = Some(e);
                Vec::new()
            });
            // The endless plate, in the quick view a plain one (its studs or holes show in the render).
            if let Some(g) = surround.ground(bb.min, bb.max) {
                let r = (bb.max - bb.min).max_element().max(200.0) * 12.0;
                let (c, m) = ((bb.min + bb.max) / 2.0, super::Material::surround(g.albedo.into(), 0.3, 0.05, [0.0; 3]));
                let at = |x: f32, z: f32| Vec3::new(c.x + x, g.y, c.z + z);
                tris.push(([at(-r, -r), at(r, r), at(r, -r)], m));
                tris.push(([at(-r, -r), at(-r, r), at(r, r)], m));
            }
            for (v, m) in tris {
                let n = (v[1] - v[0]).cross(v[2] - v[0]).normalize_or_zero();
                // Linear colour back to the screen's, lamps bright.
                let c = (m.albedo + m.emit).min(Vec3::ONE).powf(1.0 / 2.2);
                for p in v {
                    mesh.opaque.push(Vertex { pos: p.into(), nrm: n.into(), col: [c.x, c.y, c.z, 1.0] });
                }
            }
        }
        self.photo.ui.view_mesh = Some((key, mesh));
    }

    /// The quick view from `cam`, `w` x `h` pixels, over the chosen background: on the graphics
    /// card, in software when there is none.
    fn quick_view(&mut self, cam: Camera, w: u32, h: u32) -> image::RgbaImage {
        if self.photo.ui.play {
            let r = &mut self.photo.ui;
            let seen = self.ed.play_quick(&cam, &r.set, [w, h], &mut r.sent);
            r.error = seen.as_ref().err().cloned();
            return seen.unwrap_or_else(|_| image::RgbaImage::new(w, h));
        }
        self.view_mesh_now(true);
        let bg: [u8; 4] = match self.photo.ui.set.background {
            Background::Colour(c) => [c[0], c[1], c[2], 255],
            Background::Transparent => [0, 0, 0, 0],
            Background::Environment => [237, 240, 245, 255],
        };
        let vp = cam.view_proj(w as f32 / h.max(1) as f32);
        let mesh = &self.photo.ui.view_mesh.as_ref().unwrap().1;
        let f = |c: u8| c as f32 / 255.0;
        if let Ok(g) = self.ed.offscreen.get_or_insert_with(crate::render::Headless::new) {
            if let Ok(img) = g.picture(mesh, [w, h], vp, [f(bg[0]), f(bg[1]), f(bg[2]), f(bg[3])]) {
                return img;
            }
        }
        crate::export::raster_view(mesh, w, h, vp, cam.view(), bg)
    }

    /// The cartoon look from `cam` on the same mesh as the quick view (software, so the preview
    /// passes supersample 1 to stay quick). The window's own background replaces nothing: the
    /// cartoon settings hold theirs.
    fn cartoon_view(&mut self, cam: Camera, w: u32, h: u32, supersample: u32) -> image::RgbaImage {
        self.view_mesh_now(false);
        let s = crate::cartoon::CartoonSettings { supersample, ..self.photo.ui.cartoon.clone() };
        crate::cartoon::render(&self.photo.ui.view_mesh.as_ref().unwrap().1, w, h, cam.view_proj(w as f32 / h.max(1) as f32), cam.view(), &s)
    }

    /// The render scene (path tracer), made again only when the scene changes.
    fn render_scene_now(&mut self) -> Arc<Scene> {
        let mut key = self.scene_key();
        let (size, cam) = (self.render_size(), self.photo.ui.cam.unwrap_or(self.ed.cam));
        if self.photo.ui.play {
            // (how finely each thing is built depends on how large it is seen)
            key += &format!("|{size:?}|{:?}", (cam.target, cam.yaw, cam.pitch, cam.dist, cam.fov, cam.ortho));
        }
        if let Some((k, s)) = &self.photo.ui.scene {
            if *k == key {
                return s.clone();
            }
        }
        if self.photo.ui.play {
            let sc = Arc::new(self.ed.play_scene(&cam, size.into()));
            self.photo.ui.scene = Some((key, sc.clone()));
            return sc;
        }
        let parts = self.render_parts();
        let surround = self.photo.ui.surround.clone().unwrap_or(Surround::None);
        let mut err = None;
        let sc = {
            let surround_fn = |lo: Vec3, hi: Vec3| surround.build(lo, hi);
            if let Surround::Custom(p, _) = &surround {
                if let Err(e) = env::load_obj(p, 1.0, Vec3::ZERO, Vec3::ONE) {
                    err = Some(e);
                }
            }
            Arc::new(scene_with(&mut self.ed.lib, &parts, &surround_fn))
        };
        self.photo.ui.error = err;
        self.photo.ui.scene = Some((key, sc.clone()));
        sc
    }

    /// The size the picture is rendered at.
    fn render_size(&self) -> (u32, u32) {
        let r = &self.photo.ui;
        if r.custom_size { (r.set.width.clamp(16, 8192), r.set.height.clamp(16, 8192)) } else { (PRESETS[r.preset].0, PRESETS[r.preset].1) }
    }

    /// The settings for the picture as the window has them.
    fn render_settings(&self) -> Settings {
        let r = &self.photo.ui;
        let (w, h) = self.render_size();
        let floor = r.set.floor && !r.play && matches!(r.surround, Some(Surround::None) | None);
        let set = Settings { width: w, height: h, floor, aperture: if r.dof { r.set.aperture } else { 0.0 }, focus: if r.dof { r.set.focus } else { None }, preview: false, ..r.set };
        if r.play { crate::play::photo::outside(set) } else { set }
    }

    pub fn render_window(&mut self, ctx: &egui::Context) {
        if !self.photo.ui.open {
            return;
        }
        if self.photo.ui.play != (self.mode == crate::Mode::Play) {
            self.open_render_window();
        }
        let play = self.photo.ui.play;
        if play {
            // The camera stays where it is when the floor is drawn from another point.
            let base = self.ed.play().base();
            let r = &mut self.photo.ui;
            if let Some(c) = &mut r.cam {
                c.target += (std::mem::replace(&mut r.base, base) - base).as_vec3();
            }
        }
        let mut open = true;
        let mut start_final = false;
        let mut start_anim: Option<PathBuf> = None;
        let mut quick = false;
        let screen = ctx.content_rect();
        egui::Window::new(crate::i18n::t("Render Image")).open(&mut open).default_pos(screen.min + egui::vec2(30.0, 40.0)).default_size([(screen.width() - 60.0).min(1180.0), (screen.height() - 80.0).min(760.0)]).constrain(true).resizable(true).collapsible(false).show(ctx, |ui| crate::fixed_area(ui, |ui| {
            ui.horizontal_top(|ui| {
                let right_w = 380.0;
                let left_w = (ui.available_width() - right_w - 16.0).max(320.0);
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    self.preview_column(ui, left_w);
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(right_w);
                    // (in Play there is one kind of picture)
                    (!play).then(|| ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.photo.ui.tab, 0, egui::RichText::new(crate::i18n::t("PHOTOREAL")).strong());
                        ui.selectable_value(&mut self.photo.ui.tab, 1, egui::RichText::new(crate::i18n::t("ANIMATION")).strong());
                        ui.selectable_value(&mut self.photo.ui.tab, 2, egui::RichText::new(crate::i18n::t("CARTOON")).strong());
                    }));
                    ui.separator();
                    egui::ScrollArea::vertical().id_salt("render-settings").max_height(ui.available_height() - 44.0).show(ui, |ui| {
                        if self.photo.ui.tab == 1 {
                            self.animation_settings(ui);
                        }
                        if self.photo.ui.tab == 2 {
                            cartoon_settings(ui, &mut self.photo.ui.cartoon);
                        } else {
                            self.photo_settings(ui);
                        }
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::t("FORMAT"));
                        let names = [".png", ".jpg", ".bmp"];
                        egui::ComboBox::from_id_salt("render-format").selected_text(if self.photo.ui.tab == 1 { ".gif" } else { names[self.photo.ui.format.min(2)] }).show_ui(ui, |ui| {
                            for (k, n) in names.iter().enumerate() {
                                ui.selectable_value(&mut self.photo.ui.format, k, *n);
                            }
                        });
                        let busy = self.photo.job.as_ref().is_some_and(|j| !j.progress.lock().unwrap().done);
                        if self.photo.ui.tab == 0 && ui.button(crate::i18n::t("Quick picture…")).on_hover_text("The quick view at the image size, saved at once (no path tracing)").clicked() {
                            quick = true;
                        }
                        if self.photo.ui.tab == 1 {
                            if ui.add_enabled(!busy, egui::Button::new(egui::RichText::new(crate::i18n::t("Render Animation")).strong())).clicked() {
                                start_anim = rfd::FileDialog::new().set_file_name(format!("{} animation.gif", self.title)).add_filter("GIF", &["gif"]).save_file();
                            }
                        } else if self.photo.ui.tab == 2 {
                            quick = ui.button(egui::RichText::new(crate::i18n::t("Render")).strong()).on_hover_text("The cartoon picture at the image size, saved at once").clicked();
                        } else if ui.add_enabled(!busy, egui::Button::new(egui::RichText::new(crate::i18n::t("Render")).strong())).on_hover_text("The full-size picture, in its own window").clicked() {
                            start_final = true;
                        }
                    });
                });
            });
        }));
        if start_final {
            let sc = self.render_scene_now();
            let set = self.render_settings();
            let cam = self.photo.ui.cam.unwrap_or(self.ed.cam);
            self.photo.job = Some(Job::start(sc, cam, set, ctx.clone()));
            self.photo.tex = None;
            self.photo.open = true;
            self.status = format!("Rendering {} x {}, {} samples...", set.width, set.height, set.samples);
        }
        if quick {
            let ext = [".png", ".jpg", ".bmp"][self.photo.ui.format.min(2)].trim_start_matches('.');
            if let Some(p) = rfd::FileDialog::new().set_file_name(format!("{}.{ext}", self.title)).add_filter(ext.to_uppercase(), &[ext]).save_file() {
                let (w, h) = self.render_size();
                let cam = self.photo.ui.cam.unwrap_or(self.ed.cam);
                let img = if self.photo.ui.tab == 2 { self.cartoon_view(cam, w, h, self.photo.ui.cartoon.supersample) } else { self.quick_view(cam, w, h) };
                let saved = if ext == "png" { img.save(&p) } else { image::DynamicImage::ImageRgba8(img).to_rgb8().save(&p) };
                self.status = match saved {
                    Ok(()) => format!("Saved {w} x {h} picture to {}", p.display()),
                    Err(e) => format!("Could not save: {e}"),
                };
            }
        }
        if let Some(path) = start_anim {
            self.start_animation_from_window(ctx, path);
        }
        if !open {
            self.photo.ui.let_go();
        }
    }

    /// The preview with its tools, and the image size under it.
    fn preview_column(&mut self, ui: &mut egui::Ui, width: f32) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(crate::i18n::t("PREVIEW")).strong());
            let m = &mut self.photo.ui.mode;
            ui.selectable_value(m, Mode::Camera, crate::i18n::t("Camera")).on_hover_text("Drag to turn, right-drag to pan, wheel to zoom");
            if !self.photo.ui.play {
                ui.add_enabled_ui(!self.photo.ui.models.is_empty(), |ui| {
                    ui.selectable_value(m, Mode::MoveModel, crate::i18n::t("Move model")).on_hover_text("Drag the chosen model on the floor; right-drag turns it; hold Shift to move the camera instead");
                });
            }
            ui.selectable_value(m, Mode::Focus, crate::i18n::t("Pick focus")).on_hover_text("Click the point that should be sharp (depth of field)");
        });
        let (w, h) = self.render_size();
        let pw = width.min(900.0);
        let ph = (pw * h as f32 / w as f32).min(560.0);
        let pw = ph * w as f32 / h as f32;
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(pw, ph), egui::Sense::click_and_drag());
        // A checkerboard behind see-through parts of the picture.
        let cell = 12.0;
        for iy in 0..(rect.height() / cell).ceil() as i32 {
            for ix in 0..(rect.width() / cell).ceil() as i32 {
                let c = if (ix + iy) % 2 == 0 { egui::Color32::from_gray(205) } else { egui::Color32::from_gray(235) };
                let cr = egui::Rect::from_min_size(rect.min + egui::vec2(ix as f32 * cell, iy as f32 * cell), egui::vec2(cell, cell)).intersect(rect);
                ui.painter().rect_filled(cr, 0.0, c);
            }
        }
        self.preview_interact(ui, &resp, rect);
        // A plain 3D view of the scene, not path traced: drawn again only when the camera, the
        // models, the surroundings, the background or the size change.
        let (sw, sh) = ((pw * ui.ctx().pixels_per_point()).round().clamp(64.0, 1600.0) as u32, (ph * ui.ctx().pixels_per_point()).round().clamp(48.0, 1200.0) as u32);
        let cam = self.photo.ui.cam.unwrap_or(self.ed.cam);
        let cartoon = self.photo.ui.tab == 2;
        let key = format!("{}|{:?}|{sw}x{sh}|{:?}|{}", self.scene_key() + &if self.photo.ui.play { format!("|{:?}", self.photo.ui.set.lighting) } else { String::new() }, (cam.target, cam.yaw, cam.pitch, cam.dist, cam.fov, cam.ortho), self.photo.ui.set.background, if cartoon { format!("{:?}", self.photo.ui.cartoon) } else { String::new() });
        if key != self.photo.ui.preview_key {
            let img = if cartoon { self.cartoon_view(cam, sw, sh, 1) } else { self.quick_view(cam, sw, sh) };
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            self.photo.ui.tex = Some((0, ui.ctx().load_texture("render-preview", ci, egui::TextureOptions::LINEAR)));
            self.photo.ui.preview_key = key;
        }
        if let Some((_, t)) = &self.photo.ui.tex {
            ui.painter().image(t.id(), rect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        }
        ui.weak(crate::i18n::t("A quick view to set up the shot. Render makes the photo-real picture."));        if let Some(e) = &self.photo.ui.error {
            ui.colored_label(egui::Color32::from_rgb(220, 90, 60), e);
        }
        ui.add_space(6.0);
        ui.label(crate::i18n::t("Image size"));
        ui.horizontal(|ui| {
            let r = &mut self.photo.ui;
            egui::ComboBox::from_id_salt("size-kind").width(80.0).selected_text(crate::i18n::t(if r.custom_size { "Custom" } else { "Preset" })).show_ui(ui, |ui| {
                ui.selectable_value(&mut r.custom_size, false, crate::i18n::t("Preset"));
                if ui.selectable_value(&mut r.custom_size, true, crate::i18n::t("Custom")).clicked() {
                    (r.set.width, r.set.height) = (PRESETS[r.preset].0, PRESETS[r.preset].1);
                }
            });
            if r.custom_size {
                ui.add(egui::DragValue::new(&mut r.set.width).range(16..=8192));
                ui.label("×");
                ui.add(egui::DragValue::new(&mut r.set.height).range(16..=8192));
            } else {
                let (pw, ph, ratio) = PRESETS[r.preset];
                egui::ComboBox::from_id_salt("size-preset").width(160.0).selected_text(format!("{pw} x {ph} ({ratio})")).show_ui(ui, |ui| {
                    for (k, (w, h, q)) in PRESETS.iter().enumerate() {
                        ui.selectable_value(&mut r.preset, k, format!("{w} x {h} ({q})"));
                    }
                });
            }
            // Landscape / portrait: swaps the sides.
            let portrait = self.render_size().1 > self.render_size().0;
            let r = &mut self.photo.ui;
            if ui.selectable_label(!portrait, crate::i18n::t("Landscape")).clicked() && portrait || ui.selectable_label(portrait, crate::i18n::t("Portrait")).clicked() && !portrait {
                let (w, h) = (PRESETS[r.preset].0, PRESETS[r.preset].1);
                let (cw, ch) = if r.custom_size { (r.set.width, r.set.height) } else { (w, h) };
                r.custom_size = true;
                (r.set.width, r.set.height) = (ch, cw);
            }
        });
    }

    /// Dragging and clicking in the preview: the camera, moving the chosen model, focusing.
    fn preview_interact(&mut self, ui: &egui::Ui, resp: &egui::Response, rect: egui::Rect) {
        let mut cam = self.photo.ui.cam.unwrap_or(self.ed.cam);
        let aspect = rect.width() / rect.height().max(1.0);
        let ray_at = |cam: &Camera, p: egui::Pos2| {
            let ndc = glam::Vec2::new((p.x - rect.left()) / rect.width() * 2.0 - 1.0, 1.0 - (p.y - rect.top()) / rect.height() * 2.0);
            cam.ray(ndc, aspect)
        };
        let floor_y = self.photo.ui.view_mesh.as_ref().and_then(|m| m.1.bbox).map(|b| b.max.y).unwrap_or(0.0);
        let on_floor = |o: Vec3, d: Vec3| if d.y.abs() > 1e-5 { let t = (floor_y - o.y) / d.y; (t > 0.0).then(|| o + d * t) } else { None };
        // Shift turns the camera even while Move model is chosen.
        let mode = if ui.input(|i| i.modifiers.shift) { Mode::Camera } else { self.photo.ui.mode };
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                cam.dist = (cam.dist * (1.0 - scroll * 0.0015)).clamp(5.0, 50000.0);
            }
        }
        if resp.drag_started() {
            self.photo.ui.drag_last = resp.interact_pointer_pos();
        }
        if let (true, Some(last), Some(now)) = (resp.dragged(), self.photo.ui.drag_last, resp.interact_pointer_pos()) {
            let d = now - last;
            let primary = resp.dragged_by(egui::PointerButton::Primary);
            match (mode, self.photo.ui.sel) {
                (Mode::MoveModel, Some(k)) if k < self.photo.ui.models.len() => {
                    if primary {
                        let (o0, d0) = ray_at(&cam, last);
                        let (o1, d1) = ray_at(&cam, now);
                        if let (Some(a), Some(b)) = (on_floor(o0, d0), on_floor(o1, d1)) {
                            let m = &mut self.photo.ui.models[k];
                            m.pos += Vec3::new(b.x - a.x, 0.0, b.z - a.z);
                        }
                    } else {
                        self.photo.ui.models[k].yaw += d.x * 0.5;
                    }
                }
                _ => {
                    if primary {
                        // The same way round as the build view.
                        cam.yaw += d.x * crate::ORBIT_RAD_PER_PX;
                        cam.pitch = (cam.pitch + d.y * crate::ORBIT_RAD_PER_PX).clamp(-1.55, 1.55);
                    } else {
                        cam.pan(d.x, d.y, rect.height());
                    }
                }
            }
            self.photo.ui.drag_last = Some(now);
        }
        if resp.drag_stopped() {
            self.photo.ui.drag_last = None;
            // Snap moved models to whole LDU so the scene key settles.
            for m in &mut self.photo.ui.models {
                m.pos = m.pos.round();
            }
        }
        if resp.clicked() && mode == Mode::Focus {
            if let Some(p) = resp.interact_pointer_pos() {
                let sc = self.render_scene_now();
                let (o, d) = ray_at(&cam, p);
                if let Some(t) = sc.pick(o, d) {
                    let along = t * d.dot(-cam.dir()).max(1e-3);
                    let r = &mut self.photo.ui;
                    r.set.focus = Some(along);
                    r.dof = true;
                    if r.set.aperture <= 0.0 {
                        r.set.aperture = 0.35;
                    }
                    r.mode = Mode::Camera;
                    self.status = format!("Focus at {:.0} LDU from the camera", along);
                }
            }
        }
        if resp.clicked() && mode == Mode::MoveModel {
            // Click picks which added model to move: the nearest to where the floor was clicked.
            if let Some(p) = resp.interact_pointer_pos() {
                let (o, d) = ray_at(&cam, p);
                if let Some(at) = on_floor(o, d) {
                    let best = self.photo.ui.models.iter().enumerate().min_by(|a, b| (a.1.pos - at).length().total_cmp(&(b.1.pos - at).length())).map(|b| b.0);
                    self.photo.ui.sel = best;
                }
            }
        }
        if self.photo.ui.play {
            self.ed.play().over_ground(&mut cam);
        }
        self.photo.ui.cam = Some(cam);
    }

    /// The PHOTOREAL settings.
    fn photo_settings(&mut self, ui: &mut egui::Ui) {
        let play = self.photo.ui.play;
        egui::CollapsingHeader::new(egui::RichText::new(crate::i18n::t("RENDER QUALITY")).strong()).default_open(true).show(ui, |ui| {
            let r = &mut self.photo.ui;
            ui.horizontal(|ui| {
                for (k, (name, n)) in QUALITIES.iter().enumerate() {
                    if ui.selectable_label(r.quality == k, crate::i18n::t(*name)).clicked() {
                        r.quality = k;
                        r.set.samples = *n;
                    }
                }
                if ui.selectable_label(r.quality == 3, crate::i18n::t("Custom")).clicked() {
                    r.quality = 3;
                }
            });
            ui.add_enabled_ui(r.quality == 3, |ui| {
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Samples"));
                    ui.add(egui::DragValue::new(&mut r.set.samples).range(1..=8192));
                });
            });
            ui.checkbox(&mut r.set.denoise, crate::i18n::t("Denoise"));
        });
        egui::CollapsingHeader::new(egui::RichText::new(crate::i18n::t("DEVICE")).strong()).default_open(true).show(ui, |ui| {
            let r = &mut self.photo.ui;
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Render using"));
                ui.selectable_value(&mut r.set.gpu, false, crate::i18n::t("CPU"));
                ui.selectable_value(&mut r.set.gpu, true, crate::i18n::t("GPU"));
            });
            if r.set.gpu {
                let cards = r.cards.get_or_insert_with(super::gpu::cards).clone();
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Graphics card"));
                    let shown = match r.set.gpu_index {
                        0 => crate::i18n::t("Automatic (the best one)").to_string(),
                        k => cards.get(k as usize - 1).cloned().unwrap_or_else(|| crate::i18n::t("Automatic (the best one)").into()),
                    };
                    egui::ComboBox::from_id_salt("render-card").width(176.0).selected_text(shown).show_ui(ui, |ui| {
                        ui.selectable_value(&mut r.set.gpu_index, 0, crate::i18n::t("Automatic (the best one)"));
                        for (k, name) in cards.iter().enumerate() {
                            ui.selectable_value(&mut r.set.gpu_index, k as u32 + 1, name);
                        }
                    });
                    if ui.small_button(crate::i18n::t("Rescan")).on_hover_text("Search for graphics cards again").clicked() {
                        r.cards = None;
                    }
                });
                if cards.len() > 1 {
                    ui.add(egui::Label::new(egui::RichText::new(crate::i18n::t("This computer has more than one graphics card: pick the one to render on.")).weak()).wrap());
                }
            }
        });
        egui::CollapsingHeader::new(egui::RichText::new(crate::i18n::t("BACKGROUND & LIGHT")).strong()).default_open(true).show(ui, |ui| {
            let r = &mut self.photo.ui;
            ui.horizontal(|ui| {
                if ui.selectable_label(matches!(r.set.background, Background::Colour(_)), crate::i18n::t("Solid Color")).clicked() {
                    r.set.background = Background::Colour([255, 255, 255]);
                }
                if ui.selectable_label(r.set.background == Background::Transparent, crate::i18n::t("Transparent")).clicked() {
                    r.set.background = Background::Transparent;
                }
                if ui.selectable_label(r.set.background == Background::Environment, crate::i18n::t("Surroundings")).clicked() {
                    r.set.background = Background::Environment;
                }
            });
            if let Background::Colour(c) = &mut r.set.background {
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("BG color"));
                    let mut col = egui::Color32::from_rgb(c[0], c[1], c[2]);
                    if egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::Opaque).changed() {
                        *c = [col.r(), col.g(), col.b()];
                    }
                });
            }
            if !play {
                ui.checkbox(&mut r.set.floor, crate::i18n::t("Floor shadow"));
                ui.checkbox(&mut r.set.settle, crate::i18n::t("Fall to the ground")).on_hover_text(crate::i18n::t("The model drops onto the floor and tips over until it rests the way it would really land"));
                ui.checkbox(&mut r.set.cables_fall, crate::i18n::t("Cables fall to the ground")).on_hover_text(crate::i18n::t("In the picture only: cables, hoses and strings hang down and lie on the ground, still connected"));
            }
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Lighting"));
                egui::ComboBox::from_id_salt("light-kind").selected_text(crate::i18n::t(r.set.lighting.label())).show_ui(ui, |ui| {
                    for l in Lighting::ALL {
                        ui.selectable_value(&mut r.set.lighting, l, crate::i18n::t(l.label()));
                    }
                });
                // (the sun in Play stands where it stands)
                if play && matches!(r.set.lighting, Lighting::Daylight | Lighting::Sunset | Lighting::Cloudy | Lighting::Night) {
                    return;
                }
                let dir = LIGHT_DIRS.iter().find(|d| (d.1 - r.set.light_turn).abs() < 0.5).map(|d| d.0).unwrap_or("Custom");
                egui::ComboBox::from_id_salt("light-dir").selected_text(crate::i18n::t(dir)).show_ui(ui, |ui| {
                    for (n, t) in LIGHT_DIRS {
                        ui.selectable_value(&mut r.set.light_turn, t, crate::i18n::t(n));
                    }
                });
            });
            if !play {
                ui.weak(crate::i18n::t("The lights follow the camera."));
            }
            ui.add(egui::Slider::new(&mut r.set.light_turn, -180.0..=180.0).suffix("°").text(crate::i18n::t("Rotation")));
            ui.add(egui::Slider::new(&mut r.set.light_strength, 0.0..=3.0).text(crate::i18n::t("Intensity")));
            ui.add(egui::Slider::new(&mut r.set.exposure, 0.3..=3.0).text(crate::i18n::t("Exposure")));
            let mut corners = (r.set.corners * 100.0).round();
            let tip = "Ambient occlusion: darkens the corners and gaps where parts meet, so that each part stands out. 0 leaves it to the light alone.";
            if ui.add(egui::Slider::new(&mut corners, 0.0..=100.0).suffix(" %").text(crate::i18n::t("Shade in corners"))).on_hover_text(crate::i18n::t(tip)).changed() {
                r.set.corners = corners / 100.0;
            }
        });
        // (what is around the car in Play is what was put there)
        if !play {
            self.scene_settings(ui);
        }
        self.camera_settings(ui);
    }

    /// What is around the model in the picture, and the other models there.
    fn scene_settings(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(egui::RichText::new(crate::i18n::t("SURROUNDINGS")).strong()).default_open(true).show(ui, |ui| {
            let r = &mut self.photo.ui;
            let cur = r.surround.clone().unwrap_or(Surround::None);
            ui.horizontal(|ui| {
                if ui.selectable_label(cur == Surround::None, crate::i18n::t("None")).clicked() {
                    r.surround = Some(Surround::None);
                }
                if ui.selectable_label(cur == Surround::Showroom, crate::i18n::t("Showroom")).on_hover_text("A room with a plank floor, brick walls and ceiling lights").clicked() {
                    r.surround = Some(Surround::Showroom);
                    r.set.background = Background::Environment;
                }
                if ui.selectable_label(matches!(cur, Surround::Studs(_)), crate::i18n::t("Infinite Studs")).on_hover_text(crate::i18n::t("An endless studded plate; pick its color below")).clicked() {
                    r.surround = Some(Surround::Studs(env::STUD_GREEN));
                    r.set.background = Background::Environment;
                }
                if ui.selectable_label(matches!(cur, Surround::Technic(_)), crate::i18n::t("Technic Floor")).on_hover_text(crate::i18n::t("An endless Technic floor with pin holes; pick its color below")).clicked() {
                    r.surround = Some(Surround::Technic(env::TECHNIC_GREY));
                    r.set.background = Background::Environment;
                }
            });
            ui.horizontal(|ui| {
                if ui.selectable_label(cur == Surround::Forest(false), crate::i18n::t("Forest (Day)")).on_hover_text(crate::i18n::t("Brick trees on a green plate in daylight")).clicked() {
                    r.surround = Some(Surround::Forest(false));
                    r.set.lighting = Lighting::Daylight;
                    r.set.background = Background::Environment;
                }
                if ui.selectable_label(cur == Surround::Forest(true), crate::i18n::t("Forest (Night)")).on_hover_text(crate::i18n::t("The forest at night, with a moon and fireflies")).clicked() {
                    r.surround = Some(Surround::Forest(true));
                    r.set.lighting = Lighting::Night;
                    r.set.background = Background::Environment;
                }
                if ui.selectable_label(r.set.lighting == Lighting::Black, crate::i18n::t("Absolute Dark")).on_hover_text(crate::i18n::t("No light at all: only parts that give off light (right-click > Emit Light) are seen")).clicked() {
                    r.set.lighting = Lighting::Black;
                    r.set.background = Background::Environment;
                }
            });
            ui.horizontal(|ui| {
                if ui.selectable_label(matches!(cur, Surround::Custom(..)), crate::i18n::t("Your own…")).on_hover_text("An OBJ file (with its MTL colours): a room, a street, a table...").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("OBJ", &["obj"]).pick_file() {
                        r.surround = Some(Surround::Custom(p, r.env_size.max(0.1)));
                        r.set.background = Background::Environment;
                    }
                }
            });
            if let Surround::Studs(c) | Surround::Technic(c) = &cur {
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Floor color"));
                    let mut col = egui::Color32::from_rgb(c[0], c[1], c[2]);
                    if egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::Opaque).changed() {
                        let c = [col.r(), col.g(), col.b()];
                        r.surround = Some(if matches!(cur, Surround::Studs(_)) { Surround::Studs(c) } else { Surround::Technic(c) });
                    }
                });
            }
            if let Surround::Custom(p, s) = &cur {
                ui.weak(p.display().to_string());
                let mut size = *s;
                if ui.add(egui::Slider::new(&mut size, 0.1..=5.0).logarithmic(true).text("Size")).drag_stopped() {
                    r.env_size = size;
                    r.surround = Some(Surround::Custom(p.clone(), size));
                }
            }
        });
        egui::CollapsingHeader::new(egui::RichText::new(crate::i18n::t("MODELS IN THE SCENE")).strong()).default_open(true).show(ui, |ui| {
            ui.label(format!("This model ({})", self.title));
            let mut remove = None;
            for (k, m) in self.photo.ui.models.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.selectable_label(self.photo.ui.sel == Some(k), &m.name).clicked() {
                        self.photo.ui.sel = Some(k);
                    }
                    if ui.small_button(crate::i18n::t("Remove")).clicked() {
                        remove = Some(k);
                    }
                });
            }
            if let Some(k) = remove {
                self.photo.ui.models.remove(k);
                self.photo.ui.sel = None;
            }
            if ui.button(crate::i18n::t("Add model…")).on_hover_text("Another .io or .ldr file in the same picture").clicked() {
                if let Some(paths) = rfd::FileDialog::new().add_filter("Models", &["io", "ldr", "mpd"]).pick_files() {
                    for p in paths {
                        match Extra::load(&mut self.ed.lib, &p) {
                            Ok(mut e) => {
                                // Beside what is already there.
                                let (lo, hi) = self.photo.ui.scene.as_ref().map(|s| s.1.bounds()).unwrap_or((Vec3::ZERO, Vec3::ZERO));
                                e.pos = Vec3::new(hi.x + (hi.x - lo.x).max(80.0) * 0.8, hi.y, (lo.z + hi.z) / 2.0).round();
                                self.photo.ui.models.push(e);
                                self.photo.ui.sel = Some(self.photo.ui.models.len() - 1);
                            }
                            Err(e) => self.photo.ui.error = Some(e),
                        }
                    }
                }
            }
            if let Some(k) = self.photo.ui.sel.filter(|k| *k < self.photo.ui.models.len()) {
                let m = &mut self.photo.ui.models[k];
                ui.horizontal(|ui| {
                    ui.label("X");
                    ui.add(egui::DragValue::new(&mut m.pos.x).speed(2.0).suffix(" LDU"));
                    ui.label("Z");
                    ui.add(egui::DragValue::new(&mut m.pos.z).speed(2.0).suffix(" LDU"));
                });
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Height"));
                    let mut up = -m.pos.y;
                    if ui.add(egui::DragValue::new(&mut up).speed(1.0).suffix(" LDU")).changed() {
                        m.pos.y = -up;
                    }
                });
                ui.add(egui::Slider::new(&mut m.yaw, -180.0..=180.0).suffix("°").text("Turn"));
                ui.weak(crate::i18n::t("Or drag it in the preview (Move model); right-drag turns it."));
            }
        });
    }

    fn camera_settings(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(egui::RichText::new(crate::i18n::t("CAMERA SETUP")).strong()).default_open(true).show(ui, |ui| {
            let mut cam = self.photo.ui.cam.unwrap_or(self.ed.cam);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut cam.ortho, false, crate::i18n::t("Perspective"));
                ui.selectable_value(&mut cam.ortho, true, crate::i18n::t("Orthographic"));
            });
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Rotation"));
                // (in Play those of the car, whichever way it stands)
                let back = if self.photo.ui.play { Some(self.ed.play().behind()) } else { None };
                let sides = match back {
                    Some(b) => [("Iso", b + 3.74, 0.3), ("Back", b, 0.2), ("Front", b + 3.1416, 0.12), ("Side", b + 1.5708, 0.12), ("Top", b, 1.55)],
                    None => [("Iso", 0.6, 0.5), ("Back", 3.74, 0.5), ("Front", 0.0, 0.0), ("Side", 1.5708, 0.0), ("Top", 0.0, 1.55)],
                };
                for (name, yaw, pitch) in sides {
                    if ui.small_button(name).clicked() {
                        (cam.yaw, cam.pitch) = (yaw, pitch);
                    }
                }
            });
            ui.horizontal(|ui| {
                let (mut y, mut p) = (cam.yaw.to_degrees(), cam.pitch.to_degrees());
                ui.label("X");
                if ui.add(egui::DragValue::new(&mut p).speed(0.5).range(-89.0..=89.0)).changed() {
                    cam.pitch = p.to_radians();
                }
                ui.label("Y");
                if ui.add(egui::DragValue::new(&mut y).speed(0.5)).changed() {
                    cam.yaw = y.to_radians();
                }
            });
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Zoom"));
                let speed = cam.dist * 0.01;
                ui.add(egui::DragValue::new(&mut cam.dist).speed(speed).range(5.0..=50000.0).suffix(" LDU"));
            });
            ui.add_enabled_ui(!cam.ortho, |ui| {
                let mut f = cam.fov.to_degrees();
                if ui.add(egui::Slider::new(&mut f, 5.0..=90.0).suffix("°").text("Field of view")).changed() {
                    cam.fov = f.to_radians();
                }
            });
            self.photo.ui.cam = Some(cam);
            let take = if self.photo.ui.play { "Use Play's camera" } else { "Use the build view's camera" };
            if ui.button(crate::i18n::t(take)).clicked() {
                self.take_view_cam();
            }
        });
        egui::CollapsingHeader::new(egui::RichText::new(crate::i18n::t("DEPTH OF FIELD")).strong()).default_open(true).show(ui, |ui| {
            let cam = self.photo.ui.cam.unwrap_or(self.ed.cam);
            let r = &mut self.photo.ui;
            ui.checkbox(&mut r.dof, crate::i18n::t("Depth of field"));
            ui.add_enabled_ui(r.dof, |ui| {
                ui.add(egui::Slider::new(&mut r.set.aperture, 0.0..=1.0).text("Blur").fixed_decimals(2));
                let mut f = r.set.focus.unwrap_or(cam.dist);
                if ui.add(egui::Slider::new(&mut f, (cam.dist * 0.1).max(1.0)..=cam.dist * 3.0).text("Focus distance").suffix(" LDU")).changed() {
                    r.set.focus = Some(f);
                }
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::t("Pick focus point")).on_hover_text("Then click the point that should be sharp in the preview").clicked() {
                        r.mode = Mode::Focus;
                    }
                    if ui.button(crate::i18n::t("On the target")).clicked() {
                        r.set.focus = None;
                    }
                });
            });
        });
    }

    /// The ANIMATION settings (above the picture settings, which frames also use).
    fn animation_settings(&mut self, ui: &mut egui::Ui) {
        let p = &mut self.photo;
        if p.anim_frames == 0 {
            (p.anim_frames, p.anim_fps, p.anim_kind) = (36, 12, Some(anim::AnimKind::Turntable));
            (p.anim_width, p.anim_samples) = (480, 16);
        }
        egui::CollapsingHeader::new(egui::RichText::new(crate::i18n::t("ANIMATION")).strong()).default_open(true).show(ui, |ui| {
            let kind = p.anim_kind.unwrap_or(anim::AnimKind::Turntable);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut p.anim_kind, Some(anim::AnimKind::Turntable), "Revolve").on_hover_text("The camera goes once round the model");
                ui.selectable_value(&mut p.anim_kind, Some(anim::AnimKind::Steps), "Building sequence").on_hover_text("One frame per step, the model building up");
            });
            if kind == anim::AnimKind::Turntable {
                ui.add(egui::DragValue::new(&mut p.anim_frames).range(4..=720).suffix(" frames"));
            }
            ui.add(egui::DragValue::new(&mut p.anim_fps).range(1..=60).suffix(" fps"));
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Frame width"));
                ui.add(egui::DragValue::new(&mut p.anim_width).range(64..=3840).suffix(" px"));
                ui.label(crate::i18n::t("Samples"));
                ui.add(egui::DragValue::new(&mut p.anim_samples).range(1..=512));
            });
            ui.weak(crate::i18n::t("Small and light by default: every frame is a full render."));
            ui.checkbox(&mut p.anim_quick, crate::i18n::t("Quick frames")).on_hover_text("The view's own pictures instead of photo-real ones");
        });
    }

    fn start_animation_from_window(&mut self, ctx: &egui::Context, path: PathBuf) {
        let kind = self.photo.anim_kind.unwrap_or(anim::AnimKind::Turntable);
        let (count, fps) = (self.photo.anim_frames, self.photo.anim_fps);
        let mut set = self.render_settings();
        // The picture's shape at the animation's own, smaller size and quality.
        let (aw, asamp) = (self.photo.anim_width.max(64), self.photo.anim_samples.max(1));
        set.height = ((set.height as f32 * aw as f32 / set.width.max(1) as f32).round() as u32).max(16);
        (set.width, set.samples) = (aw, asamp);
        if self.photo.anim_quick {
            self.status = match self.ed.render_animation(kind, count, fps, false, set, &path, |_, _| true) {
                Ok((n, dir)) => format!("Saved {n} frames as {} and in {}", path.display(), dir.display()),
                Err(e) => format!("Animation failed: {e}"),
            };
            return;
        }
        let cam = self.photo.ui.cam.unwrap_or(self.ed.cam);
        let frames: Vec<(Arc<Scene>, Camera)> = match kind {
            anim::AnimKind::Turntable => {
                let sc = self.render_scene_now();
                (0..count.clamp(2, 720)).map(|k| {
                    let mut c = cam;
                    c.yaw += std::f32::consts::TAU * k as f32 / count as f32;
                    (sc.clone(), c)
                }).collect()
            }
            anim::AnimKind::Steps => {
                let all = self.render_parts();
                let last = all.iter().map(|p| p.step).max().unwrap_or(0);
                let surround = self.photo.ui.surround.clone().unwrap_or(Surround::None);
                let sf = |lo: Vec3, hi: Vec3| surround.build(lo, hi);
                // The surroundings are sized to the whole model, so they stay put as it grows.
                let whole = scene(&mut self.ed.lib, &all).bounds();
                (0..=last).map(|s| {
                    let parts: Vec<Instance> = all.iter().filter(|p| p.step <= s).cloned().collect();
                    (Arc::new(scene_with(&mut self.ed.lib, &parts, &|_, _| sf(whole.0, whole.1))), cam)
                }).collect()
            }
        };
        let n = frames.len();
        let floor = self.photo.ui.scene.as_ref().map(|s| s.1.hi.y);
        let job = anim::start(frames, Settings { floor_at: floor, ..set }, fps, path, ctx.clone());
        job.progress.lock().unwrap().unit = "frames";
        self.photo.job = Some(job);
        self.photo.tex = None;
        self.photo.open = true;
        self.status = format!("Rendering a {n}-frame animation...");
    }
}
