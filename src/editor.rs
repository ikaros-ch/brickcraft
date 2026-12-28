//! The window-free editing core. Everything that changes a model (files, parts, selection,
//! steps, colours, submodels, the Brick Creator's part) lives here, so the window, the MCP
//! server (`--mcp`) and scripted runs (`--headless`) all go through the same code.

use crate::ldraw::*;
use crate::render::Camera;
use crate::{creator, designer, features, iofile::IoFile, tools, Entry, Mode};
use eframe::egui::{Pos2, Rect, Vec2 as EVec2};
use glam::Mat4;
use std::collections::HashSet;
use std::path::PathBuf;

pub struct Editor {
    pub doc: Document,
    pub path: Option<PathBuf>,
    pub io: Option<IoFile>,
    pub title: String,
    pub dirty: bool,
    pub lib: Library,
    pub model: usize,
    pub step: usize,
    pub all_steps: bool,
    pub selection: Vec<usize>,
    pub cam: Camera,
    pub mesh_dirty: bool,
    pub instances: Vec<Instance>,
    /// Goes up whenever the model may look different, for pictures that are kept.
    pub changes: u64,
    /// Goes up with each edit and with each model opened.
    pub edits: u64,
    pub warnings: Vec<Warning>,
    pub placing: Option<String>,
    pub ghost: Option<Mat4>,
    pub place_rot: Mat4,
    pub cur_color: u32,
    /// (file name, description, category) of every part in the palette.
    pub catalogue: Vec<Entry>,
    /// Goes up with every new list, so what was worked out from the old one is done again.
    pub catalogue_no: usize,
    pub lib_entries: Vec<Entry>,
    pub custom_entries: Vec<Entry>,
    pub custom_names: HashSet<String>,
    /// Palette groups in display order with their part counts.
    pub categories: Vec<(String, usize)>,
    pub undo: Vec<Document>,
    pub redo: Vec<Document>,
    pub status: String,
    pub mode: Mode,
    pub view_rect: Rect,
    pub clipboard: Vec<PartLine>,
    pub tools: tools::Tools,
    pub features: features::Features,
    pub designer: designer::Designer,
    pub creator: creator::Creator,
    /// Parts whose file changed: the window drops their cached pictures.
    pub stale_thumbs: Vec<String>,
    /// The instruction pages (Studio's model.ins, or the default layout).
    pub ins: crate::ins::Ins,
    /// Reference images in the building area (Model > Add Reference Image).
    pub refimgs: crate::refimg::RefImages,
    /// Recently used parts (newest first) and palette folders (name, parts).
    pub recent_parts: Vec<String>,
    /// Height of the work plane: the lowest point of the build (LDraw y points down), 0 when empty.
    pub ground_y: f32,
    /// Where a part dropped on the empty floor puts its anti-studs: the lowest underside of the
    /// placed parts. Wheels or pins hanging below don't move it off the plate grid.
    pub place_y: f32,
    pub palette_folders: Vec<(String, Vec<String>)>,
    /// Save those lists in settings (real sessions and MCP; never automated checks).
    pub remember: bool,
    /// The windowless GPU renderer for render_view, made on first use.
    pub offscreen: Option<Result<crate::render::Headless, String>>,
    /// How many bundle changes it has taken in (`take_bundles`).
    pub bundles_seen: u64,
    /// Headless runs read the parts library on a thread: (library, custom parts), None for a list that
    /// stays as it is.
    pub catalogue_job: Option<std::thread::JoinHandle<(Option<Vec<Entry>>, Option<Vec<Entry>>)>>,
    /// Split and Merge: palette parts by (family, smaller side, larger side), valid for a
    /// catalogue of that many entries.
    pub block_index: Option<(usize, std::collections::HashMap<(String, u32, u32), Vec<String>>)>,
    /// Studio's Split/Merge table, read from the person's install on first use.
    pub split_table: Option<std::sync::Arc<crate::splittable::Table>>,
    /// Part weights for the clutch-power test, read from the person's install on first use.
    pub clutch_weights: Option<std::sync::Arc<crate::clutch::Weights>>,
    /// The Play workspace: the model as something to drive.
    pub play: Option<crate::play::Play>,
    /// The model that Play's second player drives, when it is another than the open one.
    pub guest: Option<crate::play::two::Guest>,
    /// Help > Start Tutorial: the stage, and the model put aside meanwhile.
    pub tutorial: crate::tutorial::Tutorial,
    /// Studio's part categories and palettes, read from the person's install on first use.
    pub studio_cat: Option<std::sync::Arc<crate::studiopal::Catalog>>,
    pub studio_palettes: Option<Vec<crate::studiopal::Palette>>,
    /// Which colours each part is made in (Color Validator), read on first use.
    pub colour_avail: Option<std::sync::Arc<crate::colorcheck::Avail>>,
}

impl Editor {
    pub fn new(lib: Library, designer_root: Option<PathBuf>, creator: creator::Creator) -> Editor {
        Editor {
            doc: Document::new_empty("Untitled"),
            path: None,
            io: None,
            title: "Untitled".into(),
            dirty: false,
            lib,
            model: 0,
            step: 0,
            all_steps: true,
            selection: Vec::new(),
            cam: Camera::default(),
            mesh_dirty: true,
            instances: Vec::new(),
            changes: 0,
            edits: 0,
            warnings: Vec::new(),
            placing: None,
            ghost: None,
            place_rot: Mat4::IDENTITY,
            cur_color: 4,
            catalogue: Vec::new(),
            catalogue_no: 0,
            lib_entries: Vec::new(),
            custom_entries: Vec::new(),
            custom_names: HashSet::new(),
            categories: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            status: String::new(),
            mode: Mode::Build,
            view_rect: Rect::from_min_size(Pos2::ZERO, EVec2::new(800.0, 600.0)),
            clipboard: Vec::new(),
            tools: tools::Tools::default(),
            features: features::Features::default(),
            designer: designer::Designer::new(designer_root),
            stale_thumbs: Vec::new(),
            ins: Default::default(),
            refimgs: Default::default(),
            recent_parts: Vec::new(),
            ground_y: 0.0,
            place_y: 0.0,
            palette_folders: Vec::new(),
            remember: false,
            offscreen: None,
            bundles_seen: 0,
            catalogue_job: None,
            block_index: None,
            split_table: None,
            clutch_weights: None,
            play: None,
            guest: None,
            tutorial: Default::default(),
            studio_cat: None,
            studio_palettes: None,
            colour_avail: None,
            creator,
        }
    }

    /// The editor for `--mcp` and `--headless`: the person's parts library, custom parts and
    /// Brick Creator folder, as a real session finds them, with no window and an empty model.
    pub fn headless() -> Editor {
        let settings = crate::load_settings();
        let path = |k: &str| settings.get(k).and_then(|v| v.as_str()).map(PathBuf::from);
        let ours = crate::data_dir().is_none();
        let root = find_ldraw_dir(path("ldraw").as_deref(), true);
        let mut lib = Library::new(root);
        lib.set_custom_root(find_custom_parts_dir(path("custom_parts").as_deref(), true));
        let designer_root = match crate::data_dir() {
            Some(d) => Some(d.join("CustomParts")),
            None => designer::default_designer_dir(),
        };
        lib.designer_root = designer_root.clone();
        // Studio's own custom parts folder only for the person's real session.
        let studio = if ours { find_custom_parts_dir(None, true) } else { None };
        let mut ed = Editor::new(lib, designer_root, creator::Creator::new(creator::find_pd_root(), studio));
        ed.refresh_designer_entries();
        ed.set_doc(Document::new_empty("Untitled"), None, None, "Untitled".into());
        ed.load_palette_lists();
        let (root, custom) = (ed.lib.root.clone(), ed.lib.custom_root.clone());
        ed.catalogue_job = Some(std::thread::spawn(move || (root.map(crate::scan_library), custom.map(crate::scan_library))));
        ed.rebuild_catalogue();
        ed
    }

    /// Takes the headless library scan into the palette once it is done (`wait`: until it is).
    /// The window's first scan is on its own threads; later ones (a new bundle) come this way too.
    pub fn ensure_catalogue(&mut self, wait: bool) {
        if !self.catalogue_job.as_ref().is_some_and(|j| wait || j.is_finished()) {
            return;
        }
        let (lib, custom) = self.catalogue_job.take().unwrap().join().unwrap_or_default();
        if let Some(list) = lib {
            self.lib_entries = list;
        }
        if let Some(list) = custom {
            self.set_custom(list);
        }
        self.rebuild_catalogue();
    }

    /// Reads the custom parts folder again. The library is as it was, and reading it can take minutes;
    /// its first list may still be on the way.
    pub fn rescan_custom(&mut self) {
        let (first, custom) = (self.catalogue_job.take(), self.lib.custom_root.clone());
        self.catalogue_job = Some(std::thread::spawn(move || (first.and_then(|j| j.join().ok()?.0), custom.map(crate::scan_library))));
    }

    /// Takes in the custom parts folder's list, by the names the parts are shown under.
    pub fn set_custom(&mut self, list: Vec<Entry>) {
        self.custom_names = list.iter().map(|e| e.0.clone()).collect();
        let shown = |(n, d, _): Entry| {
            let d = crate::ldraw::shown_name(&n, &d);
            (n, d, "Custom".to_string())
        };
        self.custom_entries = list.into_iter().map(shown).collect();
        self.custom_entries.sort_by(|a, b| a.1.cmp(&b.1));
    }
}

impl Editor {
    /// What lists call the part or the submodel that a line of the model names.
    pub fn called(&mut self, name: &str) -> String {
        let model = !name.to_lowercase().ends_with(".dat") && self.doc.find_submodel(name).is_some();
        if model { name.trim_end_matches(".ldr").trim_end_matches(".mpd").to_string() } else { self.lib.description(name) }
    }

    /// The instruction pages, with BrickCraft's own pages for steps no page holds.
    pub fn pages(&self) -> Vec<crate::ins::Page> {
        self.ins.pages(crate::ins::flat_steps(&self.doc).len())
    }

    /// One edit of the instruction layout (the page designer and MCP both come here).
    pub fn layout<T>(&mut self, f: impl FnOnce(&mut crate::ins::Ins, usize) -> Result<T, String>) -> Result<T, String> {
        let n = crate::ins::flat_steps(&self.doc).len();
        let r = f(&mut self.ins, n);
        if r.is_ok() {
            self.dirty = true;
        }
        r
    }
}

impl Editor {
    /// Adds a reference image (PNG or JPEG bytes) under the model's centre; returns its index.
    pub fn add_reference_image(&mut self, file_name: &str, bytes: Vec<u8>) -> Result<usize, String> {
        let k = self.refimgs.add(file_name, bytes)?;
        let mut bb = Aabb::empty();
        for i in self.instances.clone() {
            let b = self.lib.part(&i.name).body().transformed(&i.m);
            bb.add(b.min);
            bb.add(b.max);
        }
        if !bb.is_empty() {
            let c = bb.center();
            self.refimgs.list[k].pos = glam::Vec3::new(c.x, 0.0, c.z);
        }
        self.dirty = true;
        self.mesh_dirty = true;
        Ok(k)
    }

    /// Changes a reference image (moves, sizes, hides...).
    pub fn edit_reference_image(&mut self, k: usize, f: impl FnOnce(&mut crate::refimg::RefImage)) -> Result<(), String> {
        let n = self.refimgs.list.len();
        let r = self.refimgs.list.get_mut(k).ok_or_else(|| format!("there are {n} reference images"))?;
        f(r);
        r.opacity = r.opacity.clamp(0.0, 1.0);
        r.size = [r.size[0].max(1.0), r.size[1].max(1.0)];
        self.refimgs.touch();
        self.dirty = true;
        Ok(())
    }

    pub fn remove_reference_image(&mut self, k: usize) -> Result<(), String> {
        if k >= self.refimgs.list.len() {
            return Err(format!("there are {} reference images", self.refimgs.list.len()));
        }
        self.refimgs.list.remove(k);
        self.refimgs.touch();
        self.dirty = true;
        Ok(())
    }
}

impl std::ops::Deref for crate::App {
    type Target = Editor;
    fn deref(&self) -> &Editor {
        &self.ed
    }
}

impl std::ops::DerefMut for crate::App {
    fn deref_mut(&mut self) -> &mut Editor {
        &mut self.ed
    }
}
