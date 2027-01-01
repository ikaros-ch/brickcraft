//! BrickCraft: an open-source common-bricks CAD and building-instructions editor.

// A Windows program, not a console one: no cmd window opens behind it. The text modes
// (--self-test, --headless, --mcp ...) still print: see `attach_console`.
// (for the long lists of what the assistant tools take)
#![recursion_limit = "256"]
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod b64;
mod builtin;
mod cartoon;
mod chain;
mod chain_tool;
mod bundle;
mod chat;
mod clutch;
mod colorcheck;
mod colours;
mod commands;
mod cornerbrick;
mod creator;
mod exchange;
mod flex;
mod follow;
mod glue;
mod ujoint;
mod export;
mod designer;
mod editor;
mod features;
mod iofile;
mod ins;
mod insextra;
mod lxf;
mod meshsimplify;
mod jointed;
mod motion;
mod obstacles;
mod onscreen;
mod mcp;
mod measure;
mod ownflex;
mod pagedesign;
mod palette;
mod point;
mod partpic;
mod pathtrace;
mod play;
mod lamp;
mod lay;
mod ldraw;
mod refimg;
mod render;
mod roundtrip;
mod sculpt;
mod selftest;
mod splitmerge;
mod spots;
mod splittable;
mod steplist;
mod studiopal;
mod tools;
mod tutorial;
mod tyres;
mod i18n;
mod icons;
mod look;
mod ribbon;
mod sets;
mod setup;
mod sidebar;
mod figures;
mod rounds;
mod shapes;
mod sockets;
mod update;
mod welcome;
mod wiring;
mod xml;

use eframe::egui::{self, Color32, Key, KeyboardShortcut, Modifiers, Pos2, Rect, Sense, Vec2 as EVec2};
use glam::{Mat4, Vec2, Vec3, Vec4};
use iofile::IoFile;
use ldraw::*;
use render::{Gpu, Look};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};

pub const APP_NAME: &str = "BrickCraft";
pub const STUD: f32 = 20.0;
pub const PLATE: f32 = 8.0;
pub const BRICK: f32 = 24.0;
pub const SNAP_RADIUS_PX: f32 = 28.0;
/// A dragged pin/axle (or hole) is turned onto a hole's (or shaft's) axis when the two axes are
/// within 45.57° of each other, either way round: cos 45.57°. The angle is the one Studio uses.
pub const SHAFT_TURN_COS: f32 = 0.6999;
pub const ORBIT_RAD_PER_PX: f32 = 0.008;
pub const ZOOM_PER_SCROLL: f32 = 0.0015;
pub const UNDO_LIMIT: usize = 200;

/// Another model to go on to, or out.
#[derive(Clone)]
pub(crate) enum Next {
    Close,
    New,
    House,
    Car,
    /// One that is picked in the dialog.
    Pick,
    Open(PathBuf),
}

#[derive(PartialEq, Clone, Copy)]
pub enum Mode {
    Build,
    Instructions,
    /// The part-making workspace (like PartDesigner).
    Creator,
    /// Driving the model about.
    Play,
}

pub struct Drag {
    line: usize,
    start_doc: Document,
    start: Vec<(usize, Mat4)>,
    grab_local: Vec3,
    moved: bool,
    /// What snaps (`Editor::drag_pieces`).
    pieces: Vec<Instance>,
}

#[derive(Default)]
pub struct HudSeen {
    pub steps_panel: bool,
    pub parts_rows: usize,
    pub warnings_panel: bool,
    pub palette_items: usize,
    pub status_bar: bool,
    pub viewport: bool,
}

pub struct App {
    /// The window-free editing core: everything the window and the MCP server both drive.
    pub ed: editor::Editor,
    gpu: Option<Gpu>,
    /// The Play workspace's picture.
    stage: play::Stage,
    /// The controllers, while Play is open.
    pads: Option<play::pads::Pads>,
    sound: play::sound::Sound,
    scans: Vec<mpsc::Receiver<(Vec<Entry>, bool)>>,
    /// How many parts each open group shows (grows with "Show more").
    cat_limit: HashMap<String, usize>,
    /// Height of the palette's category list; the bar under it is dragged to change it.
    cat_h: f32,
    search: String,
    /// The palette's chosen palette, tab and category (Studio's layout).
    pub pal: PalView,
    thumbs: HashMap<(String, u32), egui::TextureHandle>,
    thumb_budget: u32,
    drag: Option<Drag>,
    pub frames: u64,
    shot: Option<PathBuf>,
    shot_img: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
    shot_sent: bool,
    pub selftest: Option<selftest::SelfTest>,
    pub hud: HudSeen,
    /// Where to go once it is said what becomes of changes that aren't saved.
    asks: Option<Next>,
    allow_close: bool,
    show_help: bool,
    show_about: bool,
    show_debug: bool,
    /// Help > Check for Updates.
    pub upd: update::UpdateUi,
    /// File > Bundles.
    pub bundles: bundle::BundleUi,
    /// Flexible tool > My own: cables, hoses and sockets the person makes.
    pub own: ownflex::OwnUi,
    pub rb: ribbon::State,
    /// File > Render Image, Photo Realistic.
    pub photo: pathtrace::PhotoUi,
    /// The side panel's lights.
    pub lamp_ui: lamp::LampUi,
    /// File > Import > 3D model: the chosen file and the options being set.
    pub sculpt_dlg: Option<(PathBuf, sculpt::Opts)>,
    /// The OBJ / STL export options window: (format, options, selected parts only).
    pub export_dlg: Option<(String, features::ExportOpts, bool)>,
    logo: Option<egui::TextureHandle>,
    splash: Option<Splash>,
    /// Ground, panels, full screen (View menu).
    pub view: commands::ViewFlags,
    /// The palette shows colours instead of parts (its Colors tab).
    pub palette_colors: bool,
    /// Dark theme (default) or light; remembered in settings.
    pub dark: bool,
    /// The Step List's folded-open steps, search and picked steps.
    pub steplist: steplist::StepListState,
    /// The sections of the right-hand bar.
    pub bar: sidebar::SideBar,
    /// The Instruction Maker's page designer (selected page and box, the page picture).
    pub pd: pagedesign::PageDesign,
    /// The welcome screen (at start and Help > Welcome to BrickCraft).
    pub welcome: welcome::Welcome,
    /// Maximized and the grid size as last saved (None until the first frame reads them).
    ui_saved: Option<(bool, tools::GridSize)>,
    /// Reference image pictures, by name and size.
    pub refimg_tex: HashMap<String, egui::TextureHandle>,
    /// Extra 3D views beside the main one (View > Add Viewport), which show the same model.
    pub views: Vec<ExtraView>,
    /// Model > Add Selected Bricks to Palette Folder: the folder name being typed.
    folder_prompt: Option<String>,
    /// File > Add Set Palette: the set number typed, and the download running.
    set_prompt: Option<(String, Option<std::sync::Arc<std::sync::Mutex<(String, Option<Result<sets::SetParts, String>>)>>>)>,
    /// View > Expand or Collapse All Buckets: applied to every palette group next frame.
    buckets: Option<bool>,
    buckets_open: bool,
    /// When the last picture for `--screenshot` was drawn.
    shot_time: Option<std::time::Instant>,
    /// The model as it is on the graphics card.
    on_screen: onscreen::OnScreen,
    /// Whether anything drawn moves (the Movement tool).
    moves: bool,
    /// `--mcp --window`: tool calls arriving from stdin, answered in the frame loop.
    mcp: Option<mpsc::Receiver<mcp::Request>>,
    /// Help > Connect AI Assistants: the in-window Streamable-HTTP MCP server and client setup.
    show_mcp: bool,
    /// Help > AI Assistant Chat: the in-app chat with an AI found on this computer.
    chat: chat::Chat,
    mcp_http: Option<mcp::HttpServer>,
    mcp_port: u16,
    mcp_port_text: String,
    mcp_tab: usize,
}

/// Whether a palette entry matches a search: every word of the query is in its file name,
/// description or category, ignoring case and spaces ("2x4" finds "Brick 2 x 4").
/// Names people search by that the LDraw descriptions don't use: product lines and LEGO
/// element numbers → words that are in the descriptions or file names.
const SEARCH_ALIASES: &[(&str, &str)] = &[
    ("wedo", "power functions 2.0"),
    ("smarthub", "power functions 2.0 hub"),
    ("45301", "19071c01"),
    ("45302", "u9325c01"),
    ("45303", "21980"),
    ("45304", "20844"),
    ("45305", "20841"),
];

/// How well a part answers a search, best first: 0 its exact number, 1 its number with a
/// letter suffix (3001a, 3001p01), 2 its whole name, 4 what its name begins with, 6 the whole query as
/// one phrase in its name ("2 x 2"), 7 every word somewhere (what `catalogue_match` lets through).
/// One more (3 and 5) when only the name of its family stands in front ("pin" and "Technic Pin").
pub fn search_rank(part: &str, desc: &str, q: &str) -> u8 {
    let squash = |s: &str| s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let q = squash(q);
    let stem = part.to_lowercase();
    let stem = stem.trim_end_matches(".dat");
    if stem == q {
        return 0;
    }
    if stem.strip_prefix(q.as_str()).is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit())) {
        return 1;
    }
    // Marks in front of a name say that the part has another number or is only a piece of one.
    let desc = squash(desc.trim_start_matches(['=', '~', '_', '|', ' ']));
    let begins = |d: &str| match d.strip_prefix(q.as_str()) {
        Some("") => Some(2),
        Some(rest) if rest.starts_with(' ') => Some(4),
        _ => None,
    };
    // The same part with stickers on it comes last, unless they are asked for.
    if desc.contains("sticker") && !q.contains("sticker") {
        return 8;
    }
    let family = || ["technic ", "minifig "].iter().find_map(|f| desc.strip_prefix(f)).and_then(begins).map(|r| r + 1);
    begins(&desc).or_else(family).unwrap_or(if desc.contains(&q) { 6 } else { 7 })
}

pub fn catalogue_match(e: &Entry, q: &str) -> bool {
    let q = q.to_lowercase();
    let mut words: Vec<&str> = Vec::new();
    for w in q.split_whitespace() {
        match SEARCH_ALIASES.iter().find(|(a, _)| *a == w) {
            Some((_, x)) => words.extend(x.split_whitespace()),
            None => words.push(w),
        }
    }
    let q = words.join(" ");
    let hay = format!("{} {} {}", e.0, e.1, e.2).to_lowercase();
    // "2x4" finds 2 x 4, and "microbit" the micro:bit.
    let squeezed: String = hay.chars().filter(|c| !c.is_whitespace() && *c != ':').collect();
    q.split_whitespace().all(|w| hay.contains(&w.to_lowercase()) || squeezed.contains(&w.to_lowercase()))
}

/// What the part palette shows: which palette, BL Categories or Shapes, the picked category
/// (and sub category), the categories folded open in its list, and the grouped tiles.
#[derive(Default)]
pub struct PalView {
    pub name: String,
    pub bl: bool,
    pub cat: Option<(String, Option<String>)>,
    pub open: HashSet<String>,
    cache: Option<(String, Arc<Vec<studiopal::Group>>)>,
    /// The search as last typed and when; the list follows it once typing pauses, so a slow
    /// list never swallows keys.
    typed: String,
    typed_at: f64,
    applied: String,
    /// The palette's full list with descriptions, built once per palette (a search only
    /// filters it): looking every description up again made each search take seconds.
    base: Option<(String, Arc<Vec<studiopal::Item>>)>,
}

/// What a click on a category row hit.
enum RowClick {
    Arrow,
    Row,
}

/// A palette entry: (file name, description, category).
pub type Entry = (String, String, String);

/// `BRICKCRAFT_DATA_DIR` moves settings and Brick Creator parts elsewhere (tests and scripted
/// runs use it so they never touch the person's own).
pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("BRICKCRAFT_DATA_DIR").map(PathBuf::from)
}

/// Whether it is a bundle of parts (`bundle.rs`) and not a model.
fn is_brick(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("brick"))
}

fn settings_path() -> Option<PathBuf> {
    if let Some(d) = data_dir() {
        return Some(d.join("settings.json"));
    }
    // The automatic tests leave the person's own settings alone.
    if cfg!(test) {
        return None;
    }
    std::env::var("APPDATA").or_else(|_| std::env::var("HOME")).ok().map(|d| Path::new(&d).join("brickcraft").join("settings.json"))
}

fn load_settings() -> serde_json::Value {
    settings_path().map_or(serde_json::json!({}), |p| read_settings(&p))
}

fn save_settings(v: &serde_json::Value) {
    if let Some(p) = settings_path() {
        write_settings(&p, v);
    }
}

/// The settings file, or no settings when there is none. Another BrickCraft (an AI assistant's, a second
/// window) may be replacing it at this moment, so what can't be read is tried again for a while: taking it
/// for empty would lose everything in it with the next save.
fn read_settings(p: &Path) -> serde_json::Value {
    for _ in 0..40 {
        match std::fs::read(p) {
            Ok(b) => {
                if let Ok(v) = serde_json::from_slice(&b) {
                    return v;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(_) => {}
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // Damaged: what is left of it is kept beside the new one.
    if p.is_file() {
        let _ = std::fs::copy(p, p.with_extension("damaged.json"));
    }
    serde_json::json!({})
}

/// Writes the settings beside the file and then puts them in its place, so that nobody ever reads half of them.
fn write_settings(p: &Path, v: &serde_json::Value) {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let Some(dir) = p.parent() else { return };
    let _ = std::fs::create_dir_all(dir);
    let new = dir.join(format!("settings-{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    if std::fs::write(&new, serde_json::to_vec_pretty(v).unwrap_or_default()).is_ok() {
        for _ in 0..40 {
            if std::fs::rename(&new, p).is_ok() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    let _ = std::fs::remove_file(&new);
}

/// Part list of an LDraw-style folder (parts/ and UnOfficial/parts/): (file name, description).
/// Read where it is, never copied. The list is cached in the settings folder, keyed by the
/// folder and its modification times, so later starts fill the palette at once.
fn scan_library(root: PathBuf) -> Vec<Entry> {
    let dirs: Vec<PathBuf> = ["parts", "UnOfficial/parts", "unofficial/parts"].iter().map(|d| root.join(d)).filter(|d| d.is_dir()).collect();
    let stamp: String = dirs
        .iter()
        .map(|d| std::fs::metadata(d).and_then(|m| m.modified()).map(|t| format!("{t:?}")).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("|");
    let index = settings_path().map(|p| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        root.to_string_lossy().to_lowercase().hash(&mut h);
        p.with_file_name(format!("parts-index2-{:016x}.json", h.finish()))
    });
    if let Some(cached) = index.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) {
        if cached["stamp"].as_str() == Some(stamp.as_str()) {
            if let Ok(v) = serde_json::from_value::<Vec<Entry>>(cached["parts"].clone()) {
                return v;
            }
        }
    }
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    for dir in &dirs {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if name.ends_with(".dat") && seen.insert(name.clone()) {
                files.push((name, e.path()));
            }
        }
    }
    // Opening a file takes long where a virus scanner looks at each, so many are opened at a time.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let read = || {
        let mut found = Vec::new();
        while let Some((name, path)) = files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            // Only the header is needed; some custom parts are megabytes long.
            let mut head = Vec::new();
            if let Ok(f) = std::fs::File::open(path) {
                use std::io::Read;
                let _ = f.take(8192).read_to_end(&mut head);
            }
            let (desc, cat) = part_header(&String::from_utf8_lossy(&head), name);
            if !(desc.starts_with('~') || desc.starts_with('=') || desc.starts_with('_') || desc.starts_with("Moved")) {
                found.push((name.clone(), desc, cat));
            }
        }
        found
    };
    let hands = (std::thread::available_parallelism().map_or(4, |n| n.get()) * 2).clamp(4, 32);
    let mut out: Vec<Entry> = std::thread::scope(|s| {
        let all: Vec<_> = (0..hands).map(|_| s.spawn(read)).collect();
        all.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    out.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
    if let Some(p) = index {
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let _ = std::fs::write(p, serde_json::to_vec(&serde_json::json!({"stamp": stamp, "parts": out})).unwrap_or_default());
    }
    out
}

/// Description and category from an LDraw part header: the first plain `0` comment (skipping
/// `0 FILE`, `0 Name:` and the like), and `0 !CATEGORY` if present, else the description's
/// first word (the LDraw library's own rule).
pub fn part_header(text: &str, name: &str) -> (String, String) {
    let mut desc = String::new();
    let mut cat = None;
    for l in text.lines().take(60) {
        let t = l.trim_start_matches('\u{feff}').trim();
        let Some(rest) = t.strip_prefix('0') else {
            if t.is_empty() {
                continue;
            }
            break;
        };
        let rest = rest.trim();
        if let Some(c) = rest.strip_prefix("!CATEGORY") {
            cat = Some(c.trim().to_string());
        } else if desc.is_empty()
            && !rest.is_empty()
            && !rest.starts_with('!')
            && !rest.starts_with("//")
            && !["FILE", "Name:", "Author:", "BFC", "NOFILE"].iter().any(|k| rest.starts_with(k))
        {
            desc = rest.to_string();
        }
    }
    if desc.is_empty() {
        desc = name.trim_end_matches(".dat").to_string();
    }
    let cat = cat.unwrap_or_else(|| desc.trim_start_matches(['~', '_', '|', '=']).split_whitespace().next().unwrap_or("Other").to_string());
    (desc, cat)
}

/// Scan a parts folder in the background; `custom` lists go under the Custom category.
fn spawn_scan(ctx: &egui::Context, root: PathBuf, custom: bool) -> mpsc::Receiver<(Vec<Entry>, bool)> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send((scan_library(root), custom));
        ctx.request_repaint();
    });
    rx
}

/// The theme (see look.rs).
pub fn apply_theme(ctx: &egui::Context, dark: bool) {
    look::apply(ctx, dark);
}

fn rgba(c: Colour) -> Color32 {
    Color32::from_rgb(c.rgba[0], c.rgba[1], c.rgba[2])
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, file: Option<PathBuf>, shot: Option<PathBuf>, selftest: Option<PathBuf>, splash: bool, mcp: bool) -> App {
        // The splash never runs in the automated modes, so their pictures and results don't change.
        let splash = (splash && shot.is_none() && selftest.is_none()).then(|| Splash::start(&cc.egui_ctx));
        let settings = load_settings();
        let sound = play::sound::Sound::new(&settings, shot.is_some() || selftest.is_some());
        let theme = settings.get("theme").and_then(|v| v.as_str()).unwrap_or("dark");
        let dark = theme != "light";
        look::set_studio(theme == "studio");
        let mcp_port = settings.get("mcp_port").and_then(|v| v.as_u64()).filter(|p| (1024..=65535).contains(p)).unwrap_or(8765) as u16;
        look::install_fonts(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx, dark);
        let configured = settings.get("ldraw").and_then(|v| v.as_str()).map(PathBuf::from);
        let configured_custom = settings.get("custom_parts").and_then(|v| v.as_str()).map(PathBuf::from);
        // Studio's bundled library and the person's Stud.io custom parts are fallbacks for
        // real sessions only; automated checks (screenshot, self-test) never look in them.
        let allow_pc = shot.is_none() && selftest.is_none();
        let welcome_now = allow_pc && !mcp && file.is_none() && welcome::on_start();
        let brick = file.clone().filter(|f| is_brick(f));
        let root = find_ldraw_dir(configured.as_deref(), allow_pc);
        let custom_root = find_custom_parts_dir(configured_custom.as_deref(), allow_pc);
        let mut scans = Vec::new();
        if let Some(r) = root.clone() {
            scans.push(spawn_scan(&cc.egui_ctx, r, false));
        }
        if let Some(r) = custom_root.clone() {
            scans.push(spawn_scan(&cc.egui_ctx, r, true));
        }
        let mut lib = Library::new(root);
        lib.set_custom_root(custom_root);
        // Parts made in the Brick Creator. Automated checks start without the person's folder
        // (the self-test points it at a temporary one).
        let designer_root = if allow_pc { designer::default_designer_dir() } else { None };
        lib.designer_root = designer_root.clone();
        let bar = if shot.is_some() || selftest.is_some() { sidebar::SideBar::default() } else { sidebar::SideBar::load() };
        let mut app = App {
            ed: editor::Editor::new(lib, designer_root.clone(), creator::Creator::new(allow_pc.then(creator::find_pd_root).flatten(), find_custom_parts_dir(None, allow_pc))),
            gpu: None,
            stage: Default::default(),
            pads: None,
            sound,
            scans,
            cat_limit: HashMap::new(),
            cat_h: 170.0,
            search: String::new(),
            pal: PalView { name: studiopal::MAIN.into(), ..Default::default() },
            thumbs: HashMap::new(),
            thumb_budget: 6,
            drag: None,
            frames: 0,
            shot,
            shot_img: Arc::new(Mutex::new(None)),
            shot_sent: false,
            selftest: selftest.map(selftest::SelfTest::new),
            hud: HudSeen::default(),
            asks: None,
            allow_close: false,
            show_help: false,
            show_about: false,
            show_debug: false,
            upd: Default::default(),
            bundles: Default::default(),
            own: Default::default(),
            rb: Default::default(),
            photo: Default::default(),
            lamp_ui: Default::default(),
            sculpt_dlg: None,
            export_dlg: None,
            logo: None,
            splash,
            // PartDesigner's primitives and Studio's custom parts folder: real sessions only.
            view: commands::ViewFlags::default(),
            palette_colors: false,
            dark,
            steplist: Default::default(),
            bar,
            pd: Default::default(),
            welcome: welcome::Welcome::start(welcome_now),
            ui_saved: None,
            refimg_tex: HashMap::new(),
            views: Vec::new(),
            folder_prompt: None,
            set_prompt: None,
            buckets: None,
            buckets_open: true,
            shot_time: None,
            on_screen: Default::default(),
            moves: false,
            mcp: mcp.then(|| mcp::listen(cc.egui_ctx.clone())),
            show_mcp: false,
            chat: chat::Chat::default(),
            mcp_http: None,
            mcp_port,
            mcp_port_text: mcp_port.to_string(),
            mcp_tab: 0,
        };
        app.ed.tools.stop_at_parts = load_settings().get("stop_at_parts").and_then(|v| v.as_bool()).unwrap_or(true);
        app.refresh_designer_entries();
        if allow_pc {
            app.ed.load_palette_lists();
            // Remembered from Help > Connect AI Assistants. Never in screenshot/self-test runs,
            // and not on top of a stdio server the client already started.
            if !mcp && settings.get("mcp_server").and_then(|v| v.as_bool()).unwrap_or(false) {
                app.mcp_start(&cc.egui_ctx);
            }
        }
        match file {
            Some(f) if !is_brick(&f) => app.open(&f),
            // Screenshots and the self-test keep the small house they were made against.
            _ if allow_pc => app.load_example(),
            _ => app.load_demo(),
        }
        app.bundles.wanted = brick;
        if app.lib.root.is_none() {
            app.status = "No parts library found: using the built-in starter parts. Choose one in Settings (the gear at the top).".into();
        }
        app
    }




    // ------------------------------------------------------------ document state












    // ------------------------------------------------------------ files

    pub fn open(&mut self, path: &Path) {
        // A bundle of parts is installed, by the next frame; the model stays.
        if is_brick(path) {
            self.bundles.wanted = Some(path.to_path_buf());
            return;
        }
        match self.load_file(path) {
            Ok(()) => {
                self.remember_recent(path);
                self.status = format!("Opened {}", path.display());
            }
            Err(e) => self.status = format!("Could not open {}: {e}", path.display()),
        }
    }




    /// Cables that found their ways while the window went on. A click or a key, that may do something to the model,
    /// waits for them; turning the view doesn't.
    fn bring_cables(&mut self, ctx: &egui::Context) {
        if self.tools.laying.is_none() {
            return;
        }
        let busy = ctx.input(|i| {
            let acts = |e: &egui::Event| match e {
                egui::Event::PointerButton { pressed, button, .. } => *pressed && *button != egui::PointerButton::Secondary,
                egui::Event::Key { pressed, .. } => *pressed,
                egui::Event::PointerMoved(_) | egui::Event::MouseMoved(_) | egui::Event::MouseWheel { .. } | egui::Event::PointerGone => false,
                _ => true,
            };
            i.events.iter().any(acts) || i.viewport().close_requested() || !i.raw.dropped_files.is_empty()
        });
        self.take_laid(busy);
        ctx.request_repaint();
    }

    fn save(&mut self, save_as: bool) {
        let target = match (&self.path, save_as) {
            (Some(p), false) => Some(p.clone()),
            _ => rfd::FileDialog::new()
                .set_file_name(format!("{}.io", self.title))
                .add_filter("BrickCraft model (.io)", &["io"])
                .add_filter("LDraw model", &["ldr", "mpd"])
                .save_file(),
        };
        if let Some(p) = target {
            self.status = match self.save_to(&p) {
                Ok(()) => {
                    self.remember_recent(&p);
                    format!("Saved {}", p.display())
                }
                Err(e) => format!("Could not save: {e}"),
            };
        }
    }

    /// On to another model, or out of the program: at once, or when it is said what becomes of changes that aren't saved.
    pub(crate) fn go_to(&mut self, ctx: &egui::Context, next: Next) {
        let stays = matches!(&next, Next::Open(p) if is_brick(p));
        if self.dirty && !stays && self.selftest.is_none() {
            self.asks = Some(next);
        } else {
            self.go(ctx, next);
        }
    }

    fn go(&mut self, ctx: &egui::Context, next: Next) {
        match next {
            Next::Close => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Next::New => drop(self.ed.exec("HandleNew")),
            Next::House => self.ed.load_example(),
            Next::Car => {
                self.ed.load_car();
                self.mode = Mode::Play;
            }
            Next::Pick => self.open_dialog(),
            Next::Open(p) => self.open(&p),
        }
    }

    fn open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("Models", &["io", "ldr", "mpd", "dat", "lxf", "lxfml", "mo"])
            .add_filter("BrickCraft model (.io)", &["io"])
            .add_filter("LDraw model", &["ldr", "mpd", "dat"])
            .add_filter("BrickCraft bundle", &["brick"])
            .pick_file()
        {
            self.open(&p);
        }
    }

    fn export_pdf(&mut self) {
        if let Some(p) = rfd::FileDialog::new().set_file_name(format!("{} instructions.pdf", self.title)).add_filter("PDF", &["pdf"]).save_file() {
            let ed = &mut self.ed;
            ed.status = match export::export_instructions(&mut ed.lib, &ed.doc, &ed.ins, &ed.title, &p) {
                Ok(n) => format!("Exported {n} pages to {}", p.display()),
                Err(e) => format!("PDF export failed: {e}"),
            };
        }
    }

    // ------------------------------------------------------------ editing












    // ------------------------------------------------------------ picking & snapping







    // ------------------------------------------------------------ viewport


    fn viewport(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        let sized = self.view_rect == rect;
        self.view_rect = rect;
        // A model that opens with the program was fitted before the window had its size.
        if self.frames < 5 && !sized {
            self.fit_view();
        }
        self.hud.viewport = true;
        let editing = self.mode == Mode::Build;

        // Camera: right-drag orbit (the model turns with the mouse), middle-drag (or
        // shift+right) pan, wheel zoom.
        let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
        if resp.dragged_by(egui::PointerButton::Secondary) && !shift {
            let d = resp.drag_delta();
            self.orbit(d.x, d.y);
        }
        if resp.dragged_by(egui::PointerButton::Middle) || resp.dragged_by(egui::PointerButton::Secondary) && shift {
            let d = resp.drag_delta();
            self.cam.pan(d.x, d.y, rect.height());
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.cam.dist = (self.cam.dist * (1.0 - scroll * ZOOM_PER_SCROLL)).clamp(20.0, 20000.0);
            }
        }

        let hover = resp.hover_pos();
        if editing {
            self.tools.lay_aside = true;
            self.view_input(&resp, hover, shift, ctrl);
            self.tools.lay_aside = false;
            // Right click (not a drag): select what's under the mouse, then the original's menu.
            if resp.secondary_clicked() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let (o, d) = self.ray_at(p);
                    let hit = self.pick(o, d);
                    self.features.menu_at = hit.map(|h| h.2).or_else(|| (d.y.abs() > 1e-6).then(|| o + d * (-o.y / d.y)));
                    if let Some((line, _, _)) = hit {
                        if !self.selection.contains(&line) {
                            self.selection = vec![line];
                            self.mesh_dirty = true;
                        }
                    }
                }
            }
            resp.context_menu(|ui| self.viewport_menu(ui));
        }

        // Movement: what moves is drawn anew for every picture, the rest stays as it is.
        let motion = self.tools.tool == tools::Tool::Motion;
        let moving = match motion {
            true => self.run_motion(ui.ctx().input(|i| i.stable_dt).min(0.05)),
            // Nothing more after that tool.
            false => self.moves.then(Vec::new),
        };
        if motion && self.motion().stirs() {
            ui.ctx().request_repaint();
        }

        // Render
        let items = if self.mesh_dirty { Some(self.view_items()) } else { None };
        if let Some(rs) = frame.wgpu_render_state() {
            if let Some(items) = items {
                // The work plane is the lowest point of the placed parts. The ghost being placed
                // doesn't count: a part reaching below its anti-studs would lower the plane under
                // itself every frame and sink away.
                let placed = tools::standing(items.iter().filter(|(i, _)| i.line != usize::MAX).map(|(i, _)| i));
                // Also round the parts that the Movement tool draws apart.
                let shown = self.visible_instances();
                let around = tools::build_box(&mut self.lib, &shown);
                let under = placed.into_iter().map(|i| tools::underside(&mut self.lib, i)).reduce(f32::max);
                // (wheels that turn are not among them)
                if !motion {
                    self.ground_y = if around.is_empty() { 0.0 } else { around.max.y };
                    // Parts being dragged don't take the ground they are put on down with them.
                    if self.drag.is_none() {
                        self.place_y = under.unwrap_or(0.0);
                    }
                }
                let grid = self.view.ground.then(|| {
                    let mut mesh = render::Mesh::default();
                    render::add_ground_grid(&mut mesh, render::ground_area(&around), self.ground_y, look::grid_rgba(self.dark));
                    mesh
                });
                self.on_screen.ground(&rs.device, grid.as_ref());
                self.on_screen.show(&mut self.ed.lib, items);
                let all = self.on_screen.on_card(&rs.device);
                self.gpu.get_or_insert_with(|| Gpu::new(rs)).show(all);
                self.mesh_dirty = false;
            }
            if let Some(parts) = moving {
                self.moves = !parts.is_empty();
                let mesh = render::build_mesh(&mut self.lib, &parts.into_iter().map(|i| (i, Look::Lit)).collect::<Vec<_>>(), true);
                self.gpu.get_or_insert_with(|| Gpu::new(rs)).upload_moving(&rs.device, &mesh);
            }
            let ppp = ui.ctx().pixels_per_point();
            let size = [(rect.width() * ppp).round() as u32, (rect.height() * ppp).round() as u32];
            let vp = self.cam.view_proj(self.aspect());
            let gpu = self.gpu.get_or_insert_with(|| Gpu::new(rs));
            let id = gpu.render(rs, size, vp, look::viewport_rgb(self.dark));
            ui.painter().image(id, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        self.draw_reference_images(ui, rect);

        // Overlays
        let painter = ui.painter_at(rect);
        if self.mode == Mode::Instructions {
            self.instruction_overlay(ui, rect);
        } else {
            let text = ui.visuals().text_color();
            let n = self.step_count();
            let label = if self.all_steps { format!("{} ({n})", crate::i18n::t("All steps")) } else { format!("{} {} / {}", crate::i18n::t("Step"), self.step + 1, n.max(self.step + 1)) };
            painter.text(rect.left_top() + EVec2::new(12.0, 10.0), egui::Align2::LEFT_TOP, label, egui::FontId::proportional(18.0), text);
            // The controls are in Help > Controls; the 3D view only says what placing needs.
            // A first-time builder also learns the camera (a near-empty model) and how to move
            // a selected part.
            let hint = if self.lamp_ui.picking {
                Some(crate::i18n::t("Click the spot that should light up  |  Esc: stop"))
            } else if self.placing.as_deref().is_some_and(|n| chain::link(n).is_some()) {
                Some(crate::i18n::t("Click to place this link  |  Quicker: the Chain tool lays all the links round your gears"))
            } else if self.placing.is_some() {
                Some("Click to place  |  R / T rotate  |  right-click or Esc to stop")
            } else if !self.selection.is_empty() {
                Some(crate::i18n::t("Arrows: move  |  Page Up / Down: up and down  |  R: turn  |  T: tip over  |  Delete: remove  |  Ctrl+C / Ctrl+V: copy"))
            } else if self.instances.len() < 4 {
                Some(crate::i18n::t("Right-drag: turn the view  |  Middle-drag or Shift+right-drag: move it  |  Scroll: zoom  |  Pick a part on the left to start"))
            } else {
                None
            };
            if let Some(h) = hint {
                let g = painter.layout(h.to_string(), egui::FontId::proportional(12.0), text.gamma_multiply(0.75), rect.width() - 24.0);
                // Beside the view buttons, or above them where it is too long for that.
                let beside = 12.0 + g.size().x + 12.0 < rect.width() / 2.0 - ribbon::VIEW_BAR_W / 2.0;
                painter.galley(rect.left_bottom() + EVec2::new(12.0, if beside { -10.0 } else { -60.0 } - g.size().y), g, text);
            }
            let ctx = ui.ctx().clone();
            self.view_widgets(&ctx, rect);
            self.draw_tipping(&painter);
            self.draw_gears(&painter, rect);
            self.draw_handles(&painter);
            self.draw_measure(&painter);
            if self.tools.tool == tools::Tool::Glue {
                self.draw_glue(&painter);
            }
            if self.tools.tool == tools::Tool::Chain {
                self.draw_chain(&painter, hover);
            }
            if let (Some(a), Some(b)) = (self.tools.box_start, hover) {
                let r = Rect::from_two_pos(a, b);
                let accent = ui.visuals().selection.bg_fill;
                painter.rect_filled(r, 0.0, accent.gamma_multiply(0.15));
                painter.rect_stroke(r, 0.0, egui::Stroke::new(1.0, accent), egui::StrokeKind::Inside);
            }
            if matches!(self.tools.tool, tools::Tool::Connect | tools::Tool::Flex) {
                let dark = self.dark;
                self.draw_spots(&painter, rect, hover, dark);
            }
            // A tyre or a motor tells what it can do.
            if let Some(card) = hover.and_then(|p| self.told_by_part(&ctx, p)) {
                card.beside_mouse(&ctx, resp.layer_id);
            }
        }
    }

    fn instruction_overlay(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let painter = ui.painter_at(rect);
        let text = ui.visuals().text_color();
        painter.text(rect.left_top() + EVec2::new(16.0, 8.0), egui::Align2::LEFT_TOP, format!("{}", self.step + 1), egui::FontId::proportional(44.0), text);
        let mut new: BTreeMap<(String, u32), usize> = BTreeMap::new();
        for i in self.instances.iter().filter(|i| i.step == self.step) {
            *new.entry((i.name.clone(), i.color)).or_default() += 1;
        }
        let n = new.len().clamp(1, 8);
        let rows = new.len().div_ceil(8).max(1);
        let box_rect = Rect::from_min_size(rect.left_top() + EVec2::new(80.0, 14.0), EVec2::new(n as f32 * 70.0 + 10.0, rows as f32 * 80.0 + 6.0));
        let (fill, edge) = if self.dark { (Color32::from_rgb(44, 45, 50), Color32::from_rgb(90, 95, 105)) } else { (Color32::from_rgb(237, 242, 252), Color32::from_rgb(150, 165, 190)) };
        painter.rect_filled(box_rect, 6.0, fill);
        painter.rect_stroke(box_rect, 6.0, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        let ctx = ui.ctx().clone();
        for (k, ((name, color), count)) in new.iter().enumerate() {
            let (r, c) = (k / 8, k % 8);
            let at = box_rect.min + EVec2::new(8.0 + c as f32 * 70.0, 4.0 + r as f32 * 80.0);
            if let Some(t) = self.thumb(&ctx, name, *color) {
                painter.image(t.id(), Rect::from_min_size(at, EVec2::splat(60.0)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
            painter.text(at + EVec2::new(2.0, 62.0), egui::Align2::LEFT_TOP, format!("{count}x"), egui::FontId::proportional(13.0), text);
        }
    }

    fn thumb(&mut self, ctx: &egui::Context, name: &str, color: u32) -> Option<egui::TextureHandle> {
        for n in std::mem::take(&mut self.ed.stale_thumbs) {
            self.thumbs.retain(|k, _| k.0 != n);
        }
        let key = (name.to_lowercase(), color);
        if let Some(t) = self.thumbs.get(&key) {
            return Some(t.clone());
        }
        // A few new pictures per frame keeps scrolling a big library smooth.
        if self.thumb_budget == 0 {
            ctx.request_repaint();
            return None;
        }
        self.thumb_budget -= 1;
        let img = export::part_picture(&mut self.ed.lib, name, color, 72, if self.dark { [44, 45, 50] } else { [246, 247, 250] });
        let ci = egui::ColorImage::from_rgb([img.width() as usize, img.height() as usize], img.as_raw());
        let t = ctx.load_texture(format!("thumb-{}-{}", key.0, color), ci, egui::TextureOptions::LINEAR);
        self.thumbs.insert(key, t.clone());
        Some(t)
    }

    // ------------------------------------------------------------ panels

    /// The logo (embedded icon256.png) as an egui texture, loaded once.
    fn logo_texture(&mut self, ctx: &egui::Context) -> egui::TextureHandle {
        self.logo
            .get_or_insert_with(|| {
                let i = icon_data();
                let img = egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba);
                ctx.load_texture("logo", img, egui::TextureOptions::LINEAR)
            })
            .clone()
    }

    /// Fixed-size part tiles that wrap to the panel width (they never widen the panel): the
    /// picture in the tile's colour (or the current one), the name under it and, for set
    /// palettes, how many the set has ("4x").
    fn part_grid(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, items: &[studiopal::Item]) {
        let accent = ui.visuals().selection.bg_fill;
        let tile_bg = ui.visuals().widgets.inactive.weak_bg_fill;
        let hover_bg = ui.visuals().widgets.hovered.weak_bg_fill;
        let text = ui.visuals().text_color();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = EVec2::splat(4.0);
            for it in items {
                let (name, desc) = (&it.part, &it.desc);
                let (tile, resp) = ui.allocate_exact_size(EVec2::new(76.0, 88.0), Sense::click());
                let rect = Rect::from_min_size(tile.min + EVec2::new(6.0, 2.0), EVec2::splat(64.0));
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let colour = it.colour.unwrap_or(self.cur_color);
                let selected = self.placing.as_deref() == Some(name.as_str()) && it.colour.is_none_or(|c| c == self.cur_color);
                let bg = if selected { accent } else if resp.hovered() { hover_bg } else { tile_bg };
                ui.painter().rect_filled(tile, 4.0, bg);
                let short: String = if desc.chars().count() > 12 { desc.chars().take(11).collect::<String>() + "…" } else { desc.clone() };
                ui.painter().text(Pos2::new(tile.center().x, tile.bottom() - 10.0), egui::Align2::CENTER_CENTER, short, egui::FontId::proportional(10.5), if selected { Color32::WHITE } else { text });
                match self.thumb(ctx, name, colour) {
                    Some(t) => {
                        ui.painter().image(t.id(), rect.shrink(3.0), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    }
                    None => {
                        let label: String = name.trim_end_matches(".dat").chars().take(9).collect();
                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(10.0), text);
                    }
                }
                if let Some(q) = it.qty {
                    ui.painter().text(tile.right_top() + EVec2::new(-4.0, 3.0), egui::Align2::RIGHT_TOP, format!("{q}x"), egui::FontId::proportional(11.0), text);
                }
                let tip = match it.colour {
                    Some(c) => format!("{desc}\n{name}\n{}", self.lib.colours.name(c)),
                    None => format!("{desc}\n{name}"),
                };
                let resp = resp.on_hover_ui(|ui| {
                    ui.label(tip);
                    if let Some(c) = self.told_by_piece(name) {
                        ui.separator();
                        point::Card { title: String::new(), ..c.clone() }.show(ui);
                    }
                });
                if resp.clicked() {
                    if let Some(c) = it.colour {
                        self.cur_color = c;
                    }
                    if let Some(kind) = flex::cable_kind(name) {
                        // A cable has no shape of its own: it is run between two sockets.
                        self.set_tool(tools::Tool::Flex);
                        self.tools.flex_kind = kind;
                        self.tools.flex_first = None;
                        self.status = i18n::t(kind.hint()).into();
                        continue;
                    }
                    if self.tools.replace_mode {
                        self.replace_selection(name);
                        continue;
                    }
                    self.placing = Some(name.clone());
                    self.make_room(name);
                    self.mode = Mode::Build;
                    self.selection.clear();
                    self.mesh_dirty = true;
                    self.status = format!("Placing {desc}: click in the scene, Esc to stop");
                }
            }
        });
    }

    /// The part palette, laid out like Studio's: INSERT / REPLACE, the palette dropdown
    /// (Main, New Parts, Custom Parts, contest and set palettes, palette folders), the tabs
    /// Shapes / BL Categories / Colors, the category list, the search box, then the tiles
    /// under one heading per category.
    fn palette(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let insert = !self.tools.replace_mode;
            if ui.selectable_label(insert, egui::RichText::new(crate::i18n::t("INSERT")).strong()).on_hover_text("Click a part to place it").clicked() {
                self.tools.replace_mode = false;
            }
            if ui.selectable_label(!insert, egui::RichText::new(crate::i18n::t("REPLACE")).strong()).on_hover_text("Click a part to put it in place of the selected parts").clicked() {
                self.tools.replace_mode = true;
                self.status = if self.selection.is_empty() { "Replace: select parts in the model, then click the new part here".into() } else { "Replace: click the new part".into() };
            }
        });
        // The palette dropdown.
        let names = self.ed.palette_names();
        if !names.iter().any(|n| n.0 == self.pal.name) {
            self.pal.name = studiopal::MAIN.into();
        }
        ui.horizontal(|ui| {
            let folder = self.pal.name.strip_prefix(studiopal::FOLDER).map(String::from);
            let w = (ui.available_width() - if folder.is_some() { 64.0 } else { 8.0 }).max(80.0);
            let mut pick = None;
            egui::ComboBox::from_id_salt("palette-choice").width(w).truncate().selected_text(&self.pal.name).show_ui(ui, |ui| {
                let mut section = 0;
                for (n, s) in &names {
                    if *s != section {
                        ui.separator();
                        section = *s;
                    }
                    if ui.selectable_label(*n == self.pal.name, n).clicked() {
                        pick = Some(n.clone());
                    }
                }
                ui.separator();
                if ui.selectable_label(false, crate::i18n::t("+ Add Palette…")).on_hover_text("A palette folder with the selected bricks").clicked() {
                    self.folder_prompt = Some(String::new());
                }
                if ui.selectable_label(false, crate::i18n::t("+ Add Set Palette…")).on_hover_text("The parts of a LEGO set by its number (from Rebrickable's free lists), or of a model file").clicked() {
                    self.set_prompt = Some((String::new(), None));
                }
            });
            if let Some(p) = pick {
                self.pal.name = p;
                self.pal.cat = None;
            }
            if let Some(f) = folder {
                if ui.small_button(crate::i18n::t("Delete")).on_hover_text("Delete this palette folder").clicked() {
                    let _ = self.ed.remove_from_folder(&f, None);
                    self.pal.name = studiopal::MAIN.into();
                }
            }
        });
        ui.horizontal(|ui| {
            let (shapes, bl) = (!self.palette_colors && !self.pal.bl, !self.palette_colors && self.pal.bl);
            if ui.selectable_label(shapes, crate::i18n::t("Shapes")).clicked() && !shapes {
                (self.palette_colors, self.pal.bl, self.pal.cat) = (false, false, None);
            }
            if ui.selectable_label(bl, crate::i18n::t("BL Categories")).clicked() && !bl {
                (self.palette_colors, self.pal.bl, self.pal.cat) = (false, true, None);
            }
            if ui.selectable_label(self.palette_colors, crate::i18n::t("Colors")).clicked() {
                self.palette_colors = true;
            }
        });
        ui.separator();
        if self.palette_colors {
            self.colour_grid(ui);
            self.hud.palette_items = self.catalogue.len();
            return;
        }
        // The palette's tiles under their headings, worked out again only when something changes.
        let now = ui.input(|i| i.time);
        if self.search != self.pal.typed {
            self.pal.typed = self.search.clone();
            self.pal.typed_at = now;
        }
        if self.search.is_empty() || now - self.pal.typed_at >= 0.3 || self.shot.is_some() || self.selftest.is_some() {
            self.pal.applied = self.search.clone();
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(320));
        }
        let q = self.pal.applied.to_lowercase();
        let key = format!("{}|{}|{}|{}|{q}", self.pal.name, self.pal.bl, self.catalogue_no, self.palette_folders.iter().map(|f| f.1.len() + 1).sum::<usize>());
        if self.pal.cache.as_ref().is_none_or(|c| c.0 != key) {
            let base_key = format!("{}|{}|{}", self.pal.name, self.catalogue_no, self.palette_folders.iter().map(|f| f.1.len() + 1).sum::<usize>());
            if self.pal.base.as_ref().is_none_or(|b| b.0 != base_key) {
                let all = self.ed.palette_items(&self.pal.name).unwrap_or_default();
                self.pal.base = Some((base_key, Arc::new(all)));
            }
            let base = self.pal.base.as_ref().unwrap().1.clone();
            let items: Vec<studiopal::Item> = if q.is_empty() {
                base.as_ref().clone()
            } else {
                base.iter().filter(|it| catalogue_match(&(it.part.clone(), it.desc.clone(), String::new()), &q)).cloned().collect()
            };
            let mut groups = self.ed.group_palette(&self.pal.name, &items, self.pal.bl);
            if !q.is_empty() {
                // Best matches first: the exact part number, then the whole phrase, then the rest;
                // the group holding the best match comes first too.
                let rank = |it: &studiopal::Item| search_rank(&it.part, &it.desc, &q);
                for g in &mut groups {
                    g.items.sort_by_key(|(it, _)| rank(it));
                }
                groups.sort_by_key(|g| g.items.first().map_or(u8::MAX, |(it, _)| rank(it)));
            }
            self.pal.cache = Some((key, Arc::new(groups)));
        }
        let groups = self.pal.cache.as_ref().unwrap().1.clone();
        if self.pal.cat.as_ref().is_some_and(|c| !groups.iter().any(|g| g.name == c.0)) {
            self.pal.cat = None;
        }
        let ctx = ui.ctx().clone();
        self.category_list(ui, &ctx, &groups);
        // A bar to drag: the category list gets taller or shorter, the tiles below the rest.
        let (bar, resp) = ui.allocate_exact_size(EVec2::new(ui.available_width(), 8.0), Sense::drag());
        let resp = resp.on_hover_cursor(egui::CursorIcon::ResizeVertical).on_hover_text("Drag to resize");
        if resp.dragged() {
            self.cat_h = (self.cat_h + resp.drag_delta().y).clamp(40.0, 700.0);
        }
        let c = if resp.hovered() || resp.dragged() { ui.visuals().widgets.active.bg_stroke.color } else { ui.visuals().widgets.noninteractive.bg_stroke.color };
        ui.painter().hline(bar.x_range(), bar.center().y, egui::Stroke::new(if resp.hovered() || resp.dragged() { 2.0 } else { 1.0 }, c));
        // The button first, from the right; the search box takes what is left, whatever the
        // button's word is in the chosen language.
        ui.allocate_ui_with_layout(EVec2::new(ui.available_width(), 22.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button(crate::i18n::t("Clear")).clicked() {
                self.search.clear();
            }
            ui.add_sized([ui.available_width().max(60.0), 20.0], egui::TextEdit::singleline(&mut self.search).hint_text(crate::i18n::t("Search parts (name or number)")));
        });
        let shown: Vec<&studiopal::Group> = groups.iter().filter(|g| self.pal.cat.as_ref().is_none_or(|c| c.0 == g.name)).collect();
        self.hud.palette_items = shown.iter().map(|g| g.items.len()).sum();
        // The first start reads thousands of files; until then only the starter parts are listed.
        let reading = !self.scans.is_empty();
        if reading {
            ui.horizontal(|ui| (ui.add(egui::Spinner::new().size(14.0)), ui.weak(i18n::t("Reading the parts library…"))));
        }
        if groups.is_empty() {
            ui.label(i18n::t(if reading { "The parts are not all here yet." } else if q.is_empty() { "This palette is empty." } else { "No parts found." }));
        }
        egui::ScrollArea::vertical().id_salt("palette").auto_shrink([false, false]).show(ui, |ui| {
            let force = self.buckets.take();
            // Recently used parts first on the Main palette, like the original's Recent bucket.
            if self.pal.name == studiopal::MAIN && q.is_empty() && self.pal.cat.is_none() && self.view.recent && !self.ed.recent_parts.is_empty() {
                let items: Vec<studiopal::Item> = self.ed.recent_parts.clone().into_iter().map(|n| studiopal::Item { desc: self.ed.lib.description(&n), part: n, colour: None, qty: None }).collect();
                egui::CollapsingHeader::new(format!("Recent ({})", items.len())).id_salt("palette-recent").default_open(true).open(force).show(ui, |ui| self.part_grid(ui, &ctx, &items));
            }
            let picked = self.pal.cat.is_some();
            for g in shown {
                let sub = self.pal.cat.as_ref().and_then(|c| c.1.clone());
                let items: Vec<studiopal::Item> = g.items.iter().filter(|(_, s)| sub.as_ref().is_none_or(|x| x == s)).map(|(it, _)| it.clone()).collect();
                let title = sub.clone().unwrap_or_else(|| g.name.clone());
                // A whole library shows a few of each until a category is picked.
                let limit = if picked { *self.cat_limit.get(&title).unwrap_or(&240) } else { 24 };
                egui::CollapsingHeader::new(egui::RichText::new(format!("{title} ({})", items.len())).strong()).id_salt(("palette-group", title.as_str())).default_open(true).open(force).show(ui, |ui| {
                    self.part_grid(ui, &ctx, &items[..items.len().min(limit)]);
                    if items.len() > limit {
                        if picked {
                            if ui.button(format!("Show more ({} more)", items.len() - limit)).clicked() {
                                self.cat_limit.insert(title.clone(), limit + 480);
                            }
                        } else if ui.button(format!("Show all {}", items.len())).clicked() {
                            self.pal.cat = Some((g.name.clone(), None));
                        }
                    }
                });
            }
        });
    }

    /// The palette's category list (Studio's upper half): a picture and name per category,
    /// an arrow to fold its sub categories open; clicking one shows only its parts.
    fn category_list(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, groups: &[studiopal::Group]) {
        let text = ui.visuals().text_color();
        let accent = ui.visuals().selection.bg_fill;
        let hover = ui.visuals().widgets.hovered.weak_bg_fill;
        // As many columns as fit; sub categories open full width under their row of cells.
        let cols = ((ui.available_width() / 150.0) as usize).max(1);
        let h = self.cat_h;
        egui::ScrollArea::vertical().id_salt("palette-cats").max_height(h).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = EVec2::new(2.0, 0.0);
            let cell = ((ui.available_width() - 2.0 * (cols - 1) as f32) / cols as f32).floor();
            for chunk in groups.chunks(cols) {
                ui.horizontal(|ui| {
                    for g in chunk {
                        let has_subs = g.subs.len() > 1 || g.subs.first().is_some_and(|s| s.0 != g.name);
                        let open = has_subs && self.pal.open.contains(&g.name);
                        let first = g.items.first().map(|i| i.0.part.clone());
                        if let Some(c) = self.category_row(ui, ctx, cell, 0.0, &g.name, first.as_deref(), self.pal.cat.as_ref().is_some_and(|c| c.0 == g.name && c.1.is_none()), has_subs.then_some(open), (text, accent, hover)) {
                            match c {
                                RowClick::Arrow if open => {
                                    self.pal.open.remove(&g.name);
                                }
                                RowClick::Arrow => {
                                    self.pal.open.insert(g.name.clone());
                                }
                                RowClick::Row => self.pal.cat = if self.pal.cat.as_ref().is_some_and(|c| c.0 == g.name && c.1.is_none()) { None } else { Some((g.name.clone(), None)) },
                            }
                        }
                    }
                });
                let opened: Vec<&studiopal::Group> = chunk.iter().filter(|g| self.pal.open.contains(&g.name) && (g.subs.len() > 1 || g.subs.first().is_some_and(|s| s.0 != g.name))).collect();
                for g in opened {
                    for (s, _, _) in &g.subs {
                        let first = g.items.iter().find(|i| &i.1 == s).map(|i| i.0.part.clone());
                        let me = Some((g.name.clone(), Some(s.clone())));
                        let w = ui.available_width();
                        if self.category_row(ui, ctx, w, 18.0, s, first.as_deref(), self.pal.cat == me, None, (text, accent, hover)).is_some() {
                            self.pal.cat = if self.pal.cat == me { None } else { me };
                        }
                    }
                }
            }
        });
    }

    /// One row of the category list; `arrow` is Some(open) when it has sub categories.
    #[allow(clippy::too_many_arguments)]
    fn category_row(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, width: f32, indent: f32, name: &str, icon: Option<&str>, selected: bool, arrow: Option<bool>, (text, accent, hover): (Color32, Color32, Color32)) -> Option<RowClick> {
        let (rect, resp) = ui.allocate_exact_size(EVec2::new(width, 26.0), Sense::click());
        if !ui.is_rect_visible(rect) {
            return None;
        }
        if selected {
            ui.painter().rect_filled(rect, 3.0, accent);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, 3.0, hover);
        }
        let x = rect.left() + indent;
        if let Some(open) = arrow {
            let c = Pos2::new(x + 6.0, rect.center().y);
            let pts = if open { vec![c + EVec2::new(-4.0, -2.0), c + EVec2::new(4.0, -2.0), c + EVec2::new(0.0, 3.0)] } else { vec![c + EVec2::new(-2.0, -4.0), c + EVec2::new(3.0, 0.0), c + EVec2::new(-2.0, 4.0)] };
            ui.painter().add(egui::Shape::convex_polygon(pts, text, egui::Stroke::NONE));
        }
        if let Some(t) = icon.and_then(|p| self.thumb(ctx, p, 71)) {
            ui.painter().image(t.id(), Rect::from_min_size(Pos2::new(x + 14.0, rect.top() + 1.0), EVec2::splat(24.0)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        ui.painter().text(Pos2::new(x + 44.0, rect.center().y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(13.0), if selected { Color32::WHITE } else { text });
        if !resp.clicked() {
            return None;
        }
        let on_arrow = arrow.is_some() && resp.interact_pointer_pos().is_some_and(|p| p.x < x + 14.0);
        Some(if on_arrow { RowClick::Arrow } else { RowClick::Row })
    }

    fn colour_grid(&mut self, ui: &mut egui::Ui) {
        let cname = self.lib.colours.name(self.cur_color);
        ui.label(format!("Current: {cname} ({})", self.cur_color));
        egui::ScrollArea::vertical().id_salt("colours").auto_shrink([false, false]).show(ui, |ui| {
            if let Some(c) = self.colour_chooser(ui) {
                self.set_selection_color(c);
            }
        });
    }

    /// The copied parts also go on the system clipboard as LDraw lines: they paste into a text
    /// editor or another LDraw program, and Ctrl+V only reaches the program when the system
    /// clipboard holds something.
    pub(crate) fn share_clipboard(&self, ctx: &egui::Context) {
        if !self.clipboard.is_empty() {
            ctx.copy_text(self.clipboard.iter().cloned().map(|mut p| (self.lib.places().changed_part(Places::LDraw, &mut p), p.text()).1).collect::<Vec<_>>().join("

"));
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if self.mode == Mode::Creator {
            self.creator_keys(ctx);
            return;
        }
        if self.mode == Mode::Play {
            self.play_keys(ctx);
            return;
        }
        if self.mode == Mode::Instructions && self.page_keys(ctx) {
            return;
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let sc = |m: Modifiers, k: Key| KeyboardShortcut::new(m, k);
        let fire = |s: KeyboardShortcut| ctx.input_mut(|i| i.consume_shortcut(&s));
        if fire(sc(Modifiers::COMMAND, Key::Z)) {
            self.undo();
        }
        if fire(sc(Modifiers::COMMAND, Key::Y)) || fire(sc(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)) {
            self.redo();
        }
        if fire(sc(Modifiers::COMMAND, Key::S)) {
            self.save(false);
        }
        if fire(sc(Modifiers::COMMAND, Key::O)) {
            self.open_dialog();
        }
        // The window turns Ctrl+C / X / V into clipboard events, not key presses.
        let (ev_copy, ev_cut, ev_paste) = clipboard_events(ctx);
        if fire(sc(Modifiers::COMMAND, Key::C)) || ev_copy {
            self.copy();
            self.share_clipboard(ctx);
        }
        if ev_cut {
            self.copy();
            self.share_clipboard(ctx);
            self.delete_selection();
        }
        if fire(sc(Modifiers::COMMAND, Key::V)) || ev_paste {
            self.paste();
        }
        // The original's Model menu keys.
        if fire(sc(Modifiers::COMMAND | Modifiers::SHIFT, Key::L)) {
            self.run_command(ctx, "HandleShowAll");
        }
        for (k, h) in [(Key::N, "HandleNew"), (Key::X, "HandleCut"), (Key::T, "HandleAddStep"), (Key::G, "HandleCreateIntoSubmodel"), (Key::U, "HandleReleaseSubmodel"), (Key::L, "HandleHideOrShow"), (Key::I, "InvertSelection")] {
            if fire(sc(Modifiers::COMMAND, k)) {
                self.run_command(ctx, h);
            }
        }
        if fire(sc(Modifiers::COMMAND, Key::A)) {
            self.selection = self.instances.iter().map(|i| i.line).collect::<HashSet<_>>().into_iter().collect();
            self.mesh_dirty = true;
        }
        if self.mode != Mode::Build {
            if fire(sc(Modifiers::NONE, Key::ArrowRight)) || fire(sc(Modifiers::NONE, Key::PageDown)) {
                self.step = (self.step + 1).min(self.step_count() - 1);
                self.mesh_dirty = true;
            }
            if fire(sc(Modifiers::NONE, Key::ArrowLeft)) || fire(sc(Modifiers::NONE, Key::PageUp)) {
                self.step = self.step.saturating_sub(1);
                self.mesh_dirty = true;
            }
            return;
        }
        if fire(sc(Modifiers::NONE, Key::Delete)) || fire(sc(Modifiers::NONE, Key::Backspace)) {
            self.delete_selection();
        }
        if fire(sc(Modifiers::NONE, Key::Escape)) {
            if !std::mem::take(&mut self.lamp_ui.picking) {
                self.escape();
            }
            self.mesh_dirty = true;
        }
        // R: 90° clockwise seen from above (LDraw Y points down, so that is +angle about +Y);
        // Shift+R: counter-clockwise. T / Shift+T: tilt about the horizontal axis facing you.
        let q = std::f32::consts::FRAC_PI_2;
        if fire(sc(Modifiers::SHIFT, Key::R)) {
            self.turn_selection(-q);
        } else if fire(sc(Modifiers::NONE, Key::R)) {
            self.turn_selection(q);
        }
        if fire(sc(Modifiers::SHIFT, Key::T)) {
            self.tip_selection(-q);
        } else if fire(sc(Modifiers::NONE, Key::T)) {
            self.tip_selection(q);
        }
        if fire(sc(Modifiers::COMMAND, Key::D)) {
            self.clone_selected();
        }
        // Move tool: arrows move along its axis by its offset. Hinge tool: arrows turn by
        // 90° (Shift 45°) about its axis.
        if self.tools.tool == tools::Tool::Move {
            let off = self.tools.move_offset;
            for (k, sgn) in [(Key::ArrowLeft, -1.0), (Key::ArrowDown, -1.0), (Key::ArrowRight, 1.0), (Key::ArrowUp, 1.0)] {
                if fire(sc(Modifiers::NONE, k)) {
                    self.ed.move_along(self.ed.tools.axis, sgn * off);
                }
            }
        }
        if self.tools.tool == tools::Tool::Hinge {
            for (m, deg) in [(Modifiers::NONE, 90.0), (Modifiers::SHIFT, 45.0)] {
                if fire(sc(m, Key::ArrowLeft)) {
                    self.hinge(-deg);
                }
                if fire(sc(m, Key::ArrowRight)) {
                    self.hinge(deg);
                }
            }
        }
        if fire(sc(Modifiers::NONE, Key::F)) {
            self.fit_view();
        }
        if fire(sc(Modifiers::NONE, Key::Z)) {
            self.zoom_to_selection();
        }
        for (k, r, f) in [(Key::ArrowLeft, -1, 0), (Key::ArrowRight, 1, 0), (Key::ArrowUp, 0, 1), (Key::ArrowDown, 0, -1)] {
            if fire(sc(Modifiers::NONE, k)) {
                self.move_selection(r, f, 0, false);
            }
        }
        for (m, tall) in [(Modifiers::NONE, false), (Modifiers::SHIFT, true)] {
            if fire(sc(m, Key::PageUp)) {
                self.move_selection(0, 0, 1, tall);
            }
            if fire(sc(m, Key::PageDown)) {
                self.move_selection(0, 0, -1, tall);
            }
        }
        if self.placing.is_some() {
            self.mesh_dirty = true;
        }
    }
}

impl eframe::App for App {
    /// Developer option for `--screenshot`: BRICKCRAFT_SHOT_CLICKS="x,y;t:text;r:x,y;k:Escape;u:Escape;d:x,y>x,y" clicks
    /// those window points (r: with the right button), types the text, presses the key (p:dualsense r2=1: as if that
    /// controller were connected and pressed so) or drags from one
    /// point to the other (one every 20 frames from frame 40), so menus and popups can be photographed.
    /// The real mouse is left out: passing over the window, it would spoil the clicks.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if self.shot.is_none() {
            return;
        }
        // (BRICKCRAFT_SHOT_TIMES=<file>: how many milliseconds each picture took)
        if let Some(f) = std::env::var_os("BRICKCRAFT_SHOT_TIMES") {
            let now = std::time::Instant::now();
            if let Some(before) = self.shot_time.replace(now)
                && let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(f)
            {
                use std::io::Write;
                let _ = writeln!(f, "{} {:.2}", self.frames, (now - before).as_secs_f64() * 1000.0);
            }
        }
        let Ok(spec) = std::env::var("BRICKCRAFT_SHOT_CLICKS") else { return };
        raw.focused = true;
        raw.events.retain(|e| !matches!(e, egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. } | egui::Event::PointerGone | egui::Event::MouseMoved(_)));
        for (k, p) in spec.split(';').enumerate() {
            if let Some(text) = p.strip_prefix("t:") {
                if self.frames == 40 + 20 * k as u64 {
                    raw.events.push(egui::Event::Text(text.to_string()));
                }
                continue;
            }
            let at = 40 + 20 * k as u64;
            if let Some(pad) = p.strip_prefix("p:") {
                if self.frames == at {
                    self.pads.get_or_insert_with(|| play::pads::Pads::watch(ctx.clone())).pretend(pad);
                }
                continue;
            }
            // (u: lets a key go that k: pressed)
            let key = |by: &str| p.strip_prefix(by).and_then(egui::Key::from_name);
            if let Some((key, pressed)) = key("k:").map(|k| (k, true)).or(key("u:").map(|k| (k, false))) {
                if self.frames == at {
                    raw.events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE });
                }
                continue;
            }
            let (p, button) = p.strip_prefix("r:").map_or((p, egui::PointerButton::Primary), |p| (p, egui::PointerButton::Secondary));
            let point = |p: &str| p.split_once(',').and_then(|(x, y)| Some(Pos2::new(x.trim().parse().ok()?, y.trim().parse().ok()?)));
            if let Some((a, b)) = p.strip_prefix("d:").and_then(|p| p.split_once('>')).and_then(|(a, b)| Some((point(a)?, point(b)?))) {
                let k = self.frames as f32 - at as f32;
                let pos = a + (b - a) * ((k - 2.0) / 12.0).clamp(0.0, 1.0);
                let press = |pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE };
                if (0.0..=16.0).contains(&k) {
                    raw.events.push(egui::Event::PointerMoved(pos));
                }
                if k == 0.0 || k == 16.0 {
                    raw.events.push(press(k == 0.0));
                }
                continue;
            }
            let Some(pos) = point(p) else { continue };
            let ev = |pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE };
            if self.frames == at {
                raw.events.extend([egui::Event::PointerMoved(pos), ev(true)]);
            } else if self.frames == at + 2 {
                raw.events.push(ev(false));
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frames += 1;
        if self.mode != Mode::Play {
            self.pads = None;
            self.sound.stop();
        }
        self.bring_cables(&ctx);
        // Tool calls from the MCP client run here, on the same Editor the window shows.
        if let Some(rx) = &self.mcp {
            let calls: Vec<mcp::Request> = rx.try_iter().collect();
            self.ed.take_laid(!calls.is_empty());
            for (msg, reply) in calls {
                let r = mcp::handle(&mut self.ed, &msg);
                let _ = reply.send(r);
            }
        }
        if let Some(server) = &self.mcp_http {
            let calls: Vec<mcp::Request> = server.try_requests();
            self.ed.take_laid(!calls.is_empty());
            for (msg, reply) in calls {
                let r = mcp::handle(&mut self.ed, &msg);
                let _ = reply.send(r);
            }
        }
        // No thumbnail rendering while the intro plays: it would make it stutter.
        self.thumb_budget = if self.splash.is_some() { 0 } else { 6 };
        let mut got = Vec::new();
        self.scans.retain(|rx| match rx.try_recv() {
            Ok(list) => {
                got.push(list);
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for (list, custom) in got {
            if custom {
                // The list from the start, but not over a newer one from after a bundle came.
                if self.bundles_seen == 0 {
                    self.set_custom(list);
                }
            } else {
                self.lib_entries = list;
            }
            self.rebuild_catalogue();
        }
        // While the splash is up, keys only dismiss it.
        if self.splash.is_some() {
            Splash::frame(&mut self.splash, &ctx);
        } else {
            self.keys(&ctx);
        }

        if self.shot.is_none() && self.selftest.is_none() {
            ribbon::edge_resize(&ctx);
            // Remember a maximized window and the grid size for next time.
            let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            match self.ui_saved {
                None => {
                    let want = load_settings().get("grid").and_then(|v| v.as_str()).map(str::to_string);
                    if let Some(g) = tools::GridSize::ALL.into_iter().find(|g| Some(format!("{g:?}")) == want) {
                        self.tools.grid = g;
                    }
                    self.ui_saved = Some((max, self.tools.grid));
                }
                Some(s) if s != (max, self.tools.grid) => {
                    let mut st = load_settings();
                    st["maximized"] = serde_json::json!(max);
                    st["grid"] = serde_json::json!(format!("{:?}", self.tools.grid));
                    save_settings(&st);
                    self.ui_saved = Some((max, self.tools.grid));
                }
                _ => {}
            }
        }
        // Unsaved-changes guard on close.
        if ctx.input(|i| i.viewport().close_requested()) && self.dirty && !self.allow_close && self.shot.is_none() && self.selftest.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.asks = Some(Next::Close);
        }
        if let Some(next) = self.asks.clone() {
            use crate::i18n::t;
            egui::Window::new(t("Unsaved changes")).id(egui::Id::new("unsaved")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0; 2]).order(egui::Order::Foreground).show(&ctx, |ui| {
                ui.label(format!("{} \"{}\"?", t("Save the changes to"), self.title));
                ui.horizontal(|ui| {
                    if ui.button(t("Save")).clicked() {
                        self.asks = None;
                        self.save(false);
                        if !self.dirty {
                            self.go(&ctx, next.clone());
                        }
                    }
                    if ui.button(t("Don't save")).clicked() {
                        self.asks = None;
                        self.go(&ctx, next.clone());
                    }
                    if ui.button(t("Cancel")).clicked() {
                        self.asks = None;
                    }
                });
            });
        }
        if self.splash.is_none() {
            self.welcome_window(&ctx);
        }
        self.set_palette_window(&ctx);
        if let Some(mut name) = self.folder_prompt.take() {
            let mut keep = true;
            egui::Window::new("Add Selected Bricks to Palette Folder").collapsible(false).resizable(true).show(&ctx, |ui| {
                ui.label(crate::i18n::t("Folder"));
                ui.text_edit_singleline(&mut name);
                for (f, _) in self.ed.palette_folders.clone() {
                    if ui.selectable_label(f == name, &f).clicked() {
                        name = f;
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::t("Add")).clicked() {
                        let parts = self.ed.selected_part_names();
                        self.ed.status = match self.ed.add_to_folder(&name, &parts) {
                            Ok(n) => format!("Added {n} part(s) to the folder {}", name.trim()),
                            Err(e) => e,
                        };
                        keep = false;
                    }
                    if ui.button(crate::i18n::t("Cancel")).clicked() {
                        keep = false;
                    }
                });
            });
            if keep {
                self.folder_prompt = Some(name);
            }
        }
        if self.show_about {
            let logo = self.logo_texture(&ctx);
            let mut open = true;
            egui::Window::new("About").open(&mut open).collapsible(false).resizable(true).show(&ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add(egui::Image::new(&logo).fit_to_exact_size(EVec2::splat(96.0)));
                    ui.heading(APP_NAME);
                    ui.label(format!("Version {}", crate::update::shown()));
                    ui.label(crate::i18n::t("Open-source common-bricks CAD and building-instructions editor."));
                });
            });
            self.show_about = open;
        }
        if self.show_debug {
            let text = self.debug_info();
            let mut open = true;
            egui::Window::new("Debug Info").open(&mut open).collapsible(false).show(&ctx, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(&text).monospace()));
                if ui.button(crate::i18n::t("Copy")).clicked() {
                    ui.ctx().copy_text(text.clone());
                }
            });
            self.show_debug = open;
        }
        self.sculpt_window(&ctx);
        self.export_window(&ctx);
        self.tutorial_window(&ctx);
        if self.show_help {
            let mut open = true;
            egui::Window::new("Controls").open(&mut open).show(&ctx, |ui| {
                for (k, v) in [
                    ("Left click", "select a part (Shift or Ctrl+click adds / removes; see the Select mode)"),
                    ("Left drag on empty space", "box select"),
                    ("Left drag on a part", "move it; with Snap on it snaps to studs, pin and axle holes"),
                    ("Handles on the selection", "centre cube: drag freely; arrows: drag along X / Y / Z; curved arrows: click to turn 90° (Shift 45°)"),
                    ("Right drag", "orbit: the model turns with the mouse"),
                    ("Middle drag / Shift+right drag", "pan"),
                    ("Mouse wheel", "zoom"),
                    ("Axis ball (top right)", "click an end: look along that axis, again: from the other side; drag: orbit"),
                    ("Arrow keys", "move one stud (camera-relative)"),
                    ("Page Up / Page Down", "move one plate up / down (Shift: one brick)"),
                    ("R / Shift+R", "turn 90° clockwise / counter-clockwise seen from above"),
                    ("T / Shift+T", "tilt 90° toward / away from you; a beam, gear or wheel on a pin turns over on it"),
                    ("Ctrl+D", "clone the selection"),
                    ("Move tool: arrows", "move along the chosen axis by the typed offset"),
                    ("Hinge tool: arrows", "turn about the chosen axis 90° (Shift 45°)"),
                    ("Del", "delete"),
                    ("Ctrl+C / Ctrl+V", "copy / paste"),
                    ("Ctrl+Z / Ctrl+Y", "undo / redo"),
                    ("F", "fit the model in view"),
                    ("Esc", "back to Select / clear selection"),
                ] {
                    ui.horizontal(|ui| {
                        ui.strong(k);
                        ui.label(v);
                    });
                }
            });
            self.show_help = open;
        }

        self.tick_play(&ctx);
        self.stats_window(&ctx);
        self.designer_window(&ctx);
        self.prefs_windows(&ctx);
        self.update_window(&ctx);
        self.bundle_changes(&ctx);
        self.bundle_window(&ctx);
        self.own_window(&ctx);
        self.render_window(&ctx);
        self.photo_window(&ctx);
        self.mcp_window(&ctx);
        self.chat_window(&ctx);
        if self.mode == Mode::Creator {
            self.creator_ui(ui, frame);
        } else {
            self.main_panels(ui, frame, &ctx);
        }

        if self.selftest.is_some() {
            selftest::tick(self, &ctx);
        }
        if let Some(path) = self.shot.clone() {
            ctx.request_repaint();
            let clicks = std::env::var("BRICKCRAFT_SHOT_CLICKS").map_or(0, |s| s.split(';').count() as u64);
            if self.frames >= 120.max(40 + 20 * clicks) && !self.shot_sent {
                self.shot_sent = true;
                let slot = self.shot_img.clone();
                let c2 = ctx.clone();
                ctx.request_screenshot(move |img| {
                    *slot.lock().unwrap() = Some(img);
                    c2.request_repaint();
                });
            }
            if let Some(img) = self.shot_img.lock().unwrap().take() {
                let [w, h] = img.size;
                let px: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
                if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, px) {
                    if let Some(d) = path.parent() {
                        let _ = std::fs::create_dir_all(d);
                    }
                    let _ = buf.save(&path);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

impl App {
    fn main_panels(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame, ctx: &egui::Context) {
        if self.mode == Mode::Play && self.view.fullscreen {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.play_view(ui, frame));
            return;
        }
        self.chrome(ui);
        let w = ctx.content_rect().width();
        if self.mode == Mode::Play {
            self.play_bar(ui);
            egui::Panel::right("play-side").frame(Self::float_frame(ctx)).default_size(280.0).size_range(220.0..=(w * 0.4).max(240.0)).show(ui, |ui| Self::card(ui, |ui| self.play_side(ui)));
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.play_view(ui, frame));
            return;
        }
        self.bottom_bar(ui);
        // Size limits keep the 3D view on screen whatever the panels hold.
        if self.mode == Mode::Instructions {
            // The Instruction Maker: pages (Navigator), the page, the selection (Inspector).
            if self.view.ins_nav {
                egui::Panel::left("ins-nav").frame(Self::float_frame(ctx)).default_size(270.0).size_range(200.0..=(w * 0.35).max(240.0)).show(ui, |ui| Self::card(ui, |ui| self.page_navigator(ui)));
            }
            if self.view.ins_insp {
                egui::Panel::right("ins-insp").frame(Self::float_frame(ctx)).default_size(250.0).size_range(180.0..=(w * 0.3).max(220.0)).show(ui, |ui| Self::card(ui, |ui| self.page_inspector(ui)));
            }
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.page_designer(ui));
            return;
        }
        if self.view.palette {
            // Expanded (View > Expand Building Palette): about half the window.
            let range = if self.view.palette_wide { (w * 0.45)..=(w * 0.6) } else { 200.0..=(w * 0.4).max(240.0) };
            egui::Panel::left(if self.view.palette_wide { "palette-wide" } else { "palette" }).default_size(if self.view.palette_wide { w * 0.5 } else { 300.0 }).frame(Self::float_frame(ctx)).size_range(range).show(ui, |ui| Self::card(ui, |ui| fixed_area(ui, |ui| self.palette(ui))));
        }
        if self.view.side {
            let bar = egui::Panel::right("side").frame(Self::float_frame(ctx)).default_size(self.bar.width).size_range(200.0..=(w * 0.45).max(240.0)).show(ui, |ui| Self::card(ui, |ui| fixed_area(ui, |ui| self.side(ui))));
            self.bar.width = bar.response.rect.width();
        }
        self.section_windows(ctx, frame);
        self.remember_bar(ctx);
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            if self.views.is_empty() {
                self.viewport(ui, frame);
                return;
            }
            // Split view: the main view on the left, the others stacked on the right.
            let r = ui.available_rect_before_wrap();
            let split = r.left() + r.width() * 0.6;
            let main = Rect::from_min_max(r.min, Pos2::new(split - 1.0, r.max.y));
            ui.scope_builder(egui::UiBuilder::new().max_rect(main), |ui| self.viewport(ui, frame));
            let n = self.views.len();
            for k in 0..n {
                let h = r.height() / n as f32;
                let cell = Rect::from_min_max(Pos2::new(split + 1.0, r.top() + h * k as f32 + if k > 0 { 1.0 } else { 0.0 }), Pos2::new(r.right(), r.top() + h * (k + 1) as f32));
                ui.scope_builder(egui::UiBuilder::new().max_rect(cell), |ui| self.extra_view(ui, frame, k));
            }
        });
    }
}

/// One extra 3D view (View > Add Viewport): its own camera over the same model.
pub struct ExtraView {
    pub cam: render::Camera,
    pub name: &'static str,
    gpu: Option<Gpu>,
}

impl App {
    /// View > Add Viewport: up to three more views, starting as Top, Front and Right.
    pub fn add_viewport(&mut self) -> bool {
        use features::ViewPreset;
        let k = self.views.len();
        if k >= 3 {
            return false;
        }
        let (preset, name) = [(ViewPreset::Top, "Top"), (ViewPreset::Front, "Front"), (ViewPreset::Right, "Right")][k];
        let (yaw, pitch) = preset.angles();
        let cam = render::Camera { yaw, pitch, ..self.cam };
        self.views.push(ExtraView { cam, name, gpu: None });
        self.mesh_dirty = true;
        true
    }

    /// One extra view: orbit (right drag), pan (middle drag), zoom (wheel), click to select.
    fn extra_view(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame, k: usize) {
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        let shift = ui.input(|i| i.modifiers.shift);
        let mut cam = self.views[k].cam;
        if resp.dragged_by(egui::PointerButton::Secondary) && !shift {
            let d = resp.drag_delta();
            cam.yaw += d.x * ORBIT_RAD_PER_PX;
            cam.pitch = (cam.pitch + d.y * ORBIT_RAD_PER_PX).clamp(-1.55, 1.55);
        }
        if resp.dragged_by(egui::PointerButton::Middle) || resp.dragged_by(egui::PointerButton::Secondary) && shift {
            let d = resp.drag_delta();
            cam.pan(d.x, d.y, rect.height());
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                cam.dist = (cam.dist * (1.0 - scroll * ZOOM_PER_SCROLL)).clamp(20.0, 20000.0);
            }
        }
        let aspect = rect.width() / rect.height().max(1.0);
        if resp.clicked() && self.tools.tool != tools::Tool::Motion {
            if let Some(p) = resp.interact_pointer_pos() {
                let ndc = Vec2::new((p.x - rect.min.x) / rect.width() * 2.0 - 1.0, 1.0 - (p.y - rect.min.y) / rect.height() * 2.0);
                let (o, d) = cam.ray(ndc, aspect);
                let add = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                match self.pick(o, d) {
                    Some((line, _, _)) if add => {
                        if !self.selection.contains(&line) {
                            self.selection.push(line);
                        }
                    }
                    Some((line, _, _)) => self.selection = vec![line],
                    None if !add => self.selection.clear(),
                    None => {}
                }
                self.mesh_dirty = true;
            }
        }
        self.views[k].cam = cam;
        if let Some(rs) = frame.wgpu_render_state() {
            let gpu = self.views[k].gpu.get_or_insert_with(|| Gpu::new(rs));
            if let Some(main) = &self.gpu {
                gpu.show_as(main);
            }
            let ppp = ui.ctx().pixels_per_point();
            let size = [(rect.width() * ppp).round() as u32, (rect.height() * ppp).round() as u32];
            let id = gpu.render(rs, size, cam.view_proj(aspect), look::viewport_rgb(self.dark));
            ui.painter().image(id, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        let text = ui.visuals().text_color();
        ui.painter().text(rect.left_top() + EVec2::new(10.0, 8.0), egui::Align2::LEFT_TOP, self.views[k].name, egui::FontId::proportional(14.0), text);
        let close = Rect::from_min_size(Pos2::new(rect.right() - 26.0, rect.top() + 6.0), EVec2::splat(20.0));
        if ui.put(close, egui::Button::new("x").small()).on_hover_text("Delete this viewport").clicked() {
            self.views.remove(k.min(self.views.len() - 1));
        }
    }
}

/// The startup animation. This is the only place it is loaded: replace assets/splash.gif
/// and rebuild to change it.
const SPLASH_GIF: &[u8] = include_bytes!("../assets/splash.gif");
/// The whole intro lasts exactly SPLASH_ANIM + SPLASH_HOLD + SPLASH_FADE = 1.7 s from its
/// first frame, whatever the GIF's own timing (its frames are stretched or squeezed).
pub const SPLASH_ANIM: f32 = 1.3;
pub const SPLASH_HOLD: f32 = 0.1;
pub const SPLASH_FADE: f32 = 0.3;
/// Frames are shrunk to at most this many pixels a side while decoding (speed, memory).
const SPLASH_MAX_SIDE: u32 = 400;

/// Frame delays (seconds) read from the GIF's block structure without decoding pixels, so
/// the timeline is known before the first frame is ready.
fn gif_delays(b: &[u8]) -> Vec<f32> {
    let mut out = Vec::new();
    if b.len() < 13 || &b[..3] != b"GIF" {
        return out;
    }
    let skip_blocks = |mut i: usize| -> usize {
        while i < b.len() {
            let n = b[i] as usize;
            i += 1;
            if n == 0 {
                break;
            }
            i += n;
        }
        i
    };
    let mut i = 13;
    if b[10] & 0x80 != 0 {
        i += 3 * (1usize << ((b[10] & 7) + 1));
    }
    let mut pending = 0.1f32;
    while i < b.len() {
        match b[i] {
            0x21 => {
                if b.get(i + 1) == Some(&0xF9) && i + 5 < b.len() {
                    pending = u16::from_le_bytes([b[i + 4], b[i + 5]]) as f32 / 100.0;
                }
                i = skip_blocks(i + 2);
            }
            0x2C => {
                if i + 10 > b.len() {
                    break;
                }
                let flags = b[i + 9];
                i += 10;
                if flags & 0x80 != 0 {
                    i += 3 * (1usize << ((flags & 7) + 1));
                }
                i = skip_blocks(i + 1);
                out.push(pending.max(0.02));
                pending = 0.1;
            }
            _ => break,
        }
    }
    out
}

/// The bundled intro's frame timing (for the self-test).
pub fn gif_delays_for_test() -> Vec<f32> {
    gif_delays(SPLASH_GIF)
}

/// Where the intro is `t` seconds after its first frame: (frame index, opacity, finished).
/// Playback follows the clock only; it never waits for decoding.
pub fn splash_at(t: f32, delays: &[f32]) -> (usize, f32, bool) {
    let n = delays.len().max(1);
    let total: f32 = delays.iter().sum::<f32>().max(1e-3);
    let anim_t = (t / SPLASH_ANIM).clamp(0.0, 1.0) * total;
    let mut idx = n - 1;
    let mut acc = 0.0;
    for (k, d) in delays.iter().enumerate() {
        acc += d;
        if anim_t < acc {
            idx = k;
            break;
        }
    }
    let end = SPLASH_ANIM + SPLASH_HOLD + SPLASH_FADE;
    (idx, ((end - t) / SPLASH_FADE).clamp(0.0, 1.0), t >= end)
}

/// Decodes a GIF frame by frame (shrunk to `max_side`), calling `emit` with each frame.
fn decode_splash(gif: &[u8], max_side: u32, mut emit: impl FnMut(egui::ColorImage)) -> Result<usize, String> {
    use image::AnimationDecoder;
    let dec = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(gif)).map_err(|e| e.to_string())?;
    let mut n = 0;
    for f in dec.into_frames() {
        let mut img = f.map_err(|e| e.to_string())?.into_buffer();
        if img.width().max(img.height()) > max_side {
            img = image::imageops::resize(&img, max_side, max_side * img.height() / img.width().max(1), image::imageops::FilterType::Triangle);
        }
        let size = [img.width() as usize, img.height() as usize];
        emit(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()));
        n += 1;
    }
    if n == 0 { Err("no frames".into()) } else { Ok(n) }
}

/// Startup animation: the GIF on its own backdrop, 1.7 s in all, then it fades into the
/// main window. Frames stream in while decoding; a late frame is skipped, never waited for.
pub struct Splash {
    rx: mpsc::Receiver<egui::ColorImage>,
    frames: Vec<egui::TextureHandle>,
    delays: Vec<f32>,
    start: Option<f64>,
    /// Backdrop: the GIF's own corner colour (white until the first frame arrives).
    bg: Color32,
}

impl Splash {
    fn start(ctx: &egui::Context) -> Splash {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = decode_splash(SPLASH_GIF, SPLASH_MAX_SIDE, |img| {
                let _ = tx.send(img);
                ctx.request_repaint();
            });
            ctx.request_repaint();
        });
        Splash { rx, frames: Vec::new(), delays: gif_delays(SPLASH_GIF), start: None, bg: Color32::WHITE }
    }

    /// Draws one frame on top of everything; clears `slot` when finished or skipped.
    fn frame(slot: &mut Option<Splash>, ctx: &egui::Context) {
        let Some(s) = slot.as_mut() else { return };
        ctx.request_repaint();
        let now = ctx.input(|i| i.time);
        let skip = ctx.input(|i| {
            i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. } | egui::Event::PointerButton { pressed: true, .. }))
        });
        while let Ok(img) = s.rx.try_recv() {
            if s.frames.is_empty() {
                s.bg = img.pixels.first().map(|c| Color32::from_rgb(c.r(), c.g(), c.b())).unwrap_or(Color32::WHITE);
            }
            let tex = ctx.load_texture(format!("splash-{}", s.frames.len()), img, egui::TextureOptions::LINEAR);
            s.frames.push(tex);
        }
        // Give up quietly if no frame is ready within half a second (or decoding failed).
        if skip || s.frames.is_empty() && now > 0.5 {
            *slot = None;
            return;
        }
        let t = if s.frames.is_empty() { 0.0 } else { (now - *s.start.get_or_insert(now)) as f32 };
        let delays = if s.delays.is_empty() { vec![0.1; s.frames.len().max(1)] } else { s.delays.clone() };
        let (idx, fade, done) = splash_at(t, &delays);
        if done {
            *slot = None;
            return;
        }
        let current = s.frames.get(idx.min(s.frames.len().saturating_sub(1))).cloned();
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("splash"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                // Covers the window so a click dismisses the splash instead of editing.
                ui.allocate_rect(screen, Sense::click());
                let bg = s.bg.gamma_multiply(fade);
                if let Some(tex) = current {
                    let size = tex.size_vec2();
                    let scale = (screen.width() / size.x).min(screen.height() / size.y);
                    let r = Rect::from_center_size(screen.center(), size * scale);
                    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                    // The backdrop only around the picture: both fade out as one layer, so the
                    // picture's square never shows against the rest of the window.
                    for b in [Rect::from_min_max(screen.min, Pos2::new(screen.max.x, r.min.y)), Rect::from_min_max(Pos2::new(screen.min.x, r.max.y), screen.max), Rect::from_min_max(Pos2::new(screen.min.x, r.min.y), Pos2::new(r.min.x, r.max.y)), Rect::from_min_max(Pos2::new(r.max.x, r.min.y), Pos2::new(screen.max.x, r.max.y))] {
                        ui.painter().rect_filled(b, 0.0, bg);
                    }
                    ui.painter().image(tex.id(), r, uv, Color32::WHITE.gamma_multiply(fade));
                } else {
                    ui.painter().rect_filled(screen, 0.0, bg);
                }
            });
    }
}


impl crate::editor::Editor {
    /// Palette = custom parts, then the library, then built-in parts the library lacks.
    /// Groups: Custom first, then the categories alphabetically, like Studio's part palette.
    fn rebuild_catalogue(&mut self) {
        let mut names: HashSet<String> = HashSet::new();
        let mut all = Vec::new();
        let builtin = builtin::catalogue().into_iter().map(|(n, d)| {
            let c = d.split_whitespace().next().unwrap_or("Other").to_string();
            (n, d, c)
        });
        for e in self.designer.entries.iter().chain(&self.custom_entries).chain(&self.lib_entries).cloned().chain(builtin) {
            if names.insert(e.0.clone()) {
                all.push(e);
            }
        }
        self.catalogue = all;
        self.catalogue_no += 1;
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for e in &self.catalogue {
            *counts.entry(e.2.clone()).or_default() += 1;
        }
        let custom = counts.remove("Custom");
        self.categories = custom.map(|n| ("Custom".to_string(), n)).into_iter().chain(counts).collect();
    }

    /// Record an edit whose "before" state was saved earlier (drags).
    pub fn push_undo_doc(&mut self, before: Document) {
        self.take_laid(true);
        self.undo.push(before);
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn load_demo(&mut self) {
        self.set_doc(Document::parse(builtin::demo_model().as_bytes()), None, None, "Example House".into());
    }

    /// The model shown at start and from Start > Example house: the Medieval House (420 parts),
    /// built into the program. Without a parts library its parts can't be drawn, so then the
    /// small built-in house (which the starter parts cover) stays. Saving asks for a file.
    pub fn load_example(&mut self) {
        const HOUSE: &[u8] = include_bytes!("../assets/medieval-house.io");
        if self.lib.root.is_none() {
            return self.load_demo();
        }
        let Ok(io) = IoFile::from_bytes(HOUSE) else { return self.load_demo() };
        let Some(doc) = io.primary_ldraw().and_then(|p| io.get(p)).map(Document::parse) else { return self.load_demo() };
        self.lib.set_custom(io.custom_parts());
        self.set_doc(doc, None, Some(io), "Medieval House".into());
    }

    pub fn sm(&self) -> SubModel {
        let subs = self.doc.submodels();
        subs[self.model.min(subs.len() - 1)].clone()
    }

    pub fn step_count(&self) -> usize {
        self.doc.step_count(&self.sm())
    }

    /// The small car to drive in Play: a motor for the wheels at the back, a servo that steers those in front.
    pub fn load_car(&mut self) {
        self.set_doc(Document::parse(include_bytes!("../assets/example-car.ldr")), None, None, crate::i18n::t("Example Car").into());
    }

    pub fn set_doc(&mut self, doc: Document, path: Option<PathBuf>, io: Option<IoFile>, title: String) {
        self.ins = match &io {
            Some(io) => ins::Ins::from_io(io),
            None => Default::default(),
        };
        self.refimgs = io.as_ref().map(refimg::RefImages::from_io).unwrap_or_default();
        let (was, now) = (self.lib.places(), path.as_deref().map_or(Places::Studio, Places::of));
        self.clipboard.iter_mut().for_each(|p| was.changed_part(now, p));
        self.lib.set_places(now);
        self.doc = doc;
        self.tools.laying = None;
        self.edits += 1;
        self.ground_y = 0.0;
        self.place_y = 0.0;
        self.path = path;
        self.io = io;
        self.title = title;
        self.dirty = false;
        self.model = 0;
        self.selection.clear();
        self.undo.clear();
        self.redo.clear();
        self.placing = None;
        self.all_steps = true;
        // Tool state refers to the old file's lines.
        self.tools.unstable = None;
        self.tools.clutch = None;
        self.tools.tipping = None;
        self.tools.connect_first = None;
        self.tools.replace_mode = false;
        self.tools.handle_drag = None;
        self.tools.box_start = None;
        self.features.measure.clear();
        self.features.playing = None;
        self.refresh();
        self.step = self.step_count() - 1;
        self.fit_view();
    }

    pub fn refresh(&mut self) {
        self.collect();
        self.warnings = analyse(&mut self.lib, &self.instances);
        self.selection.retain(|l| self.doc.part(*l).is_some());
    }

    /// Lists the parts to draw again.
    pub fn collect(&mut self) {
        let sm = self.sm();
        self.instances = collect_instances(&self.doc, &sm);
        self.mesh_dirty = true;
        self.changes += 1;
    }

    pub fn changed(&mut self) {
        self.doc.drop_lone_glue();
        self.follow_cables();
        self.settled();
    }

    /// The model is another one, with nothing left to follow: Undo and Redo bring the cables back as they were.
    fn settled(&mut self) {
        self.dirty = true;
        self.edits += 1;
        // Stability marks describe the model as it was; run the check again after edits.
        self.tools.unstable = None;
        self.tools.clutch = None;
        self.tools.tipping = None;
        self.refresh();
    }

    pub fn push_undo(&mut self) {
        self.take_laid(true);
        self.undo.push(self.doc.clone());
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self) {
        self.take_laid(true);
        if let Some(d) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.doc, d));
            self.selection.clear();
            self.settled();
        }
    }

    pub fn redo(&mut self) {
        self.take_laid(true);
        if let Some(d) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.doc, d));
            self.selection.clear();
            self.settled();
        }
    }

    pub fn visible(&self, i: &Instance) -> bool {
        (self.all_steps && self.mode == Mode::Build || i.step <= self.step) && !self.doc.part(i.line).is_some_and(|p| p.hidden)
    }

    /// Right-drag orbit: the model turns with the mouse (drag right, its front moves right;
    /// drag down, it tips toward you).
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.cam.yaw += dx * ORBIT_RAD_PER_PX;
        self.cam.pitch = (self.cam.pitch + dy * ORBIT_RAD_PER_PX).clamp(-1.55, 1.55);
    }

    pub fn fit_view(&mut self) {
        self.cam = self.fitted(self.aspect());
        self.mesh_dirty = true;
    }

    /// Steps the view back when the part about to be placed is too big for it: in an empty model
    /// so far that it fits well, in a model that has parts only when it wouldn't fit at all.
    pub fn make_room(&mut self, name: &str) {
        let b = self.lib.part(name).bbox();
        if b.is_empty() {
            return;
        }
        let (aspect, size, empty) = (self.aspect(), b.max - b.min, self.instances.is_empty());
        let half = Vec3::new(size.x, 0.0, size.z) * if empty { 0.8 } else { 0.5 };
        let mut cam = self.cam;
        // It will stand on the ground (up is minus y).
        cam.fit(Aabb { min: -half - Vec3::Y * size.y, max: half }, aspect);
        if cam.dist > self.cam.dist {
            if empty {
                self.cam.target = cam.target;
            }
            self.cam.dist = cam.dist;
            self.mesh_dirty = true;
        }
    }

    /// The build view's camera for a picture `aspect` times as wide as high. A model that was fitted to
    /// the view is fitted to the picture; a view that was zoomed or moved stays as it is.
    pub fn cam_for(&mut self, aspect: f32) -> render::Camera {
        let here = self.fitted(self.aspect());
        let as_fitted = self.cam.target.distance(here.target) < 0.1 && (self.cam.dist / here.dist - 1.0).abs() < 1e-3;
        if as_fitted { self.fitted(aspect) } else { self.cam }
    }

    /// The camera, from the side it looks from now, with the whole model in view.
    fn fitted(&mut self, aspect: f32) -> render::Camera {
        let mut bb = Aabb::empty();
        for i in &self.instances {
            let b = self.lib.part(&i.name).bbox().transformed(&i.m);
            bb.add(b.min);
            bb.add(b.max);
        }
        if bb.is_empty() {
            bb = Aabb { min: Vec3::new(-80.0, -48.0, -80.0), max: Vec3::new(80.0, 0.0, 80.0) };
        }
        let mut cam = self.cam;
        cam.fit(bb, aspect);
        cam
    }

    pub fn load_file(&mut self, path: &Path) -> Result<(), String> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let title = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if ext == "lxf" || ext == "lxfml" {
            // LDD files become LDraw models; saving asks for an .io or LDraw file.
            let map = lxf::Mapping::find(self.lib.root.as_deref());
            let (mut doc, unmapped) = lxf::import(&lxf::read_lxfml(path)?, &title, &map)?;
            map.places().changed(Places::Studio, &mut doc);
            self.lib.set_custom(HashMap::new());
            self.set_doc(doc, None, None, title);
            self.status = match (&map.source, unmapped) {
                (None, _) => "Opened without LDD's part table (ldraw.xml not found): parts may sit off their places".into(),
                (_, 0) => format!("Opened {} LDD parts", self.instances.len()),
                (_, n) => format!("Opened; {n} part(s) are not in LDD's table and may sit off their places"),
            };
            return Ok(());
        }
        // .mo: Studio's File > Export As > Mosaic writes the model with its normal saver.
        if ext == "io" || ext == "mo" {
            let io = IoFile::read(path)?;
            let primary = io.primary_ldraw().ok_or("the file has no model.ldr inside")?;
            let doc = Document::parse(io.get(primary).unwrap());
            self.lib.set_custom(io.custom_parts());
            self.set_doc(doc, Some(path.to_path_buf()), Some(io), title);
        } else {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let (doc, custom) = roundtrip::parse_ldraw(&bytes);
            self.lib.set_custom(custom);
            self.set_doc(doc, Some(path.to_path_buf()), None, title);
        }
        Ok(())
    }

    /// Bytes of the model as a Studio .io container (entries we don't regenerate stay as they were).
    /// The model as a Studio .io. Entries we don't regenerate stay as they were; the instruction
    /// layout (model.ins) and its pictures are written only when the layout was edited.
    pub fn io_bytes(&mut self, encrypted: Option<bool>) -> IoFile {
        let mut io = roundtrip::io_for_save(&mut self.lib, &self.doc, self.io.clone(), encrypted);
        if self.ins.edited {
            for (name, bytes) in self.ins.entries() {
                io.set_entry(&name, bytes);
            }
        }
        if self.refimgs.edited {
            self.refimgs.write_into(&mut io);
        }
        io
    }

    pub fn save_to(&mut self, path: &Path) -> Result<(), String> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == "io" {
            let io = self.io_bytes(None);
            io.write(path)?;
            self.io = Some(io);
        } else {
            std::fs::write(path, roundtrip::ldraw_for_save(&self.lib, &self.doc, path)).map_err(|e| e.to_string())?;
        }
        // From now on it is a model of the other kind: some parts have their place written another way there.
        let (was, now) = (self.lib.places(), Places::of(path));
        if was != now {
            for d in std::iter::once(&mut self.doc).chain(&mut self.undo).chain(&mut self.redo) {
                was.changed(now, d);
            }
            self.clipboard.iter_mut().for_each(|p| was.changed_part(now, p));
            self.lib.set_places(now);
            self.edits += 1;
            self.refresh();
        }
        self.path = Some(path.to_path_buf());
        self.title = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        self.dirty = false;
        Ok(())
    }

    fn selected_parts(&self) -> Vec<usize> {
        self.selection.iter().copied().filter(|l| self.doc.part(*l).is_some()).collect()
    }

    pub fn add_part(&mut self, name: &str, m: Mat4, color: u32) -> usize {
        self.push_undo();
        let sm = self.sm();
        let step = if self.all_steps && self.mode == Mode::Build { self.step_count() - 1 } else { self.step };
        let step = step.max(self.step);
        let glow = lamp::lit(&self.lib.part(name), |l| l.on);
        let (idx, n) = self.doc.insert_part(&sm, step, PartLine { color, m, name: name.to_string(), orig: None, hidden: false, glow, glue: None, play: None });
        for s in self.selection.iter_mut() {
            if *s >= idx {
                *s += n;
            }
        }
        self.selection = vec![idx];
        self.changed();
        self.note_recent(&[name.to_string()]);
        idx
    }

    pub fn delete_selection(&mut self) {
        let mut sel = self.selected_parts();
        if sel.is_empty() {
            return;
        }
        self.push_undo();
        sel.sort_unstable_by(|a, b| b.cmp(a));
        for l in sel {
            self.doc.lines.remove(l);
        }
        self.selection.clear();
        self.changed();
    }

    /// The height of the ground, the workplane (y points down): the lowest point of the shown parts'
    /// bodies, cables aside (`tools::standing`); 0 with nothing shown.
    pub fn ground_level(&mut self) -> f32 {
        let shown = self.visible_instances();
        let around = tools::build_box(&mut self.lib, &shown);
        if around.is_empty() { 0.0 } else { around.max.y }
    }

    /// Apply a world transform to every selected part and what is glued to it (one undo step).
    pub fn transform_selection(&mut self, t: Mat4) {
        let sel = self.moving();
        if sel.is_empty() {
            return;
        }
        self.push_undo();
        for l in sel {
            if let Some(p) = self.doc.part_mut(l) {
                p.m = t * p.m;
            }
        }
        self.changed();
    }

    /// Move one stud (or plate) in the camera-relative direction given by the arrow keys.
    pub fn move_selection(&mut self, right: i32, fwd: i32, up: i32, tall: bool) {
        let d = self.cam.dir();
        let (fx, fz) = if d.x.abs() > d.z.abs() { (-d.x.signum(), 0.0) } else { (0.0, -d.z.signum()) };
        let (rx, rz) = (-fz, fx);
        let (gx, gy) = self.grid_steps();
        let step_y = if tall { BRICK } else { gy };
        let v = Vec3::new(
            (right as f32 * rx + fwd as f32 * fx) * gx,
            -(up as f32) * step_y,
            (right as f32 * rz + fwd as f32 * fz) * gx,
        );
        if self.placing.is_none() {
            self.transform_selection(Mat4::from_translation(v));
        }
    }

    fn pivot(&mut self) -> Vec3 {
        let sel = self.selected_parts();
        let mut bb = Aabb::empty();
        for l in &sel {
            let p = self.doc.part(*l).unwrap().clone();
            let b = self.lib.part(&p.name).body().transformed(&p.m);
            bb.add(b.min);
            bb.add(b.max);
        }
        if bb.is_empty() { Vec3::ZERO } else { bb.center() }
    }

    pub fn rotate_selection(&mut self, axis: Vec3, angle: f32) {
        let r = Mat4::from_axis_angle(axis, angle);
        if self.placing.is_some() {
            self.place_rot = r * self.place_rot;
            return;
        }
        // Turn about the selection's own centre...
        let c = self.pivot();
        let mut t = Mat4::from_translation(c) * r * Mat4::from_translation(-c);
        // ...then, for whole quarter turns, snap back so its studs sit on the stud grid.
        let quarter = (angle / std::f32::consts::FRAC_PI_2).round();
        if (angle / std::f32::consts::FRAC_PI_2 - quarter).abs() < 1e-3 {
            if let Some(p) = self.selected_parts().first().and_then(|l| self.doc.part(*l)).cloned() {
                let g = self.lib.part(&p.name);
                let after = t * p.m;
                let shift = match g.conns.iter().find(|k| matches!(k.kind, ConnKind::Stud | ConnKind::AntiStud)) {
                    Some(k) => {
                        let w = after.transform_point3(k.pos);
                        let on = |v: f32| ((v - 10.0) / STUD).round() * STUD + 10.0 - v;
                        Vec3::new(on(w.x), (w.y / PLATE).round() * PLATE - w.y, on(w.z))
                    }
                    None => {
                        let w = after.w_axis.truncate();
                        let on = |v: f32, g: f32| (v / g).round() * g - v;
                        Vec3::new(on(w.x, 10.0), on(w.y, 4.0), on(w.z, 10.0))
                    }
                };
                // A turn about the vertical axis never changes height: snapping it to the
                // plate grid would lift a part off a build that sits between grid lines.
                let shift = if axis.y.abs() > 0.99 { Vec3::new(shift.x, 0.0, shift.z) } else { shift };
                t = Mat4::from_translation(shift) * t;
            }
        }
        self.transform_selection(t);
    }

    pub fn set_selection_color(&mut self, c: u32) {
        self.cur_color = c;
        let sel = self.selected_parts();
        if sel.is_empty() {
            return;
        }
        self.push_undo();
        for l in sel {
            if let Some(p) = self.doc.part_mut(l) {
                p.color = c;
            }
        }
        self.changed();
    }

    fn copy(&mut self) {
        self.clipboard = self.selected_parts().iter().filter_map(|l| self.doc.part(*l).cloned()).collect();
    }

    fn paste(&mut self) {
        if self.clipboard.is_empty() {
            return;
        }
        self.push_undo();
        let sm = self.sm();
        let step = self.step;
        let mut new_sel = Vec::new();
        let mut parts = self.clipboard.clone();
        self.doc.glue_copies(&mut parts);
        for mut p in parts {
            p.orig = None;
            p.m = Mat4::from_translation(Vec3::new(STUD, 0.0, 0.0)) * p.m;
            let (idx, n) = self.doc.insert_part(&sm, step, p);
            for s in new_sel.iter_mut() {
                if *s >= idx {
                    *s += n;
                }
            }
            new_sel.push(idx);
        }
        self.selection = new_sel;
        self.changed();
    }

    pub fn new_step(&mut self) {
        self.all_steps = false;
        self.step = self.step_count();
        self.mesh_dirty = true;
    }

    pub fn aspect(&self) -> f32 {
        self.view_rect.width() / self.view_rect.height().max(1.0)
    }

    pub fn ray_at(&self, p: Pos2) -> (Vec3, Vec3) {
        let r = self.view_rect;
        let ndc = Vec2::new((p.x - r.min.x) / r.width() * 2.0 - 1.0, 1.0 - (p.y - r.min.y) / r.height() * 2.0);
        self.cam.ray(ndc, self.aspect())
    }

    pub fn to_screen(&self, p: Vec3) -> Option<(Pos2, f32)> {
        let c = self.cam.view_proj(self.aspect()) * Vec4::new(p.x, p.y, p.z, 1.0);
        if c.w <= 0.0 {
            return None;
        }
        let r = self.view_rect;
        Some((Pos2::new(r.min.x + (c.x / c.w + 1.0) * 0.5 * r.width(), r.min.y + (1.0 - c.y / c.w) * 0.5 * r.height()), c.w))
    }

    /// The visible part under the ray: (line, distance along ray, hit point in the frame of the
    /// line's part, which for a submodel is the submodel's). The nearest surface; where the ray meets
    /// none (through a hole, just beside a thin part) the nearest box.
    pub fn pick(&mut self, o: Vec3, d: Vec3) -> Option<(usize, f32, Vec3)> {
        let (k, t) = self.pick_instance(o, d)?;
        let line = self.instances[k].line;
        Some((line, t, self.doc.part(line)?.m.inverse().transform_point3(o + d * t)))
    }

    /// The part a ray meets first, by its number among the parts, and how far along.
    pub fn pick_instance(&mut self, o: Vec3, d: Vec3) -> Option<(usize, f32)> {
        let (seen, boxed) = self.meets(o, d, &[]);
        seen.or(boxed)
    }

    /// The part whose surface a ray meets first (none where it only passes close by one).
    pub fn seen_part(&mut self, o: Vec3, d: Vec3) -> Option<usize> {
        self.meets(o, d, &[]).0.map(|s| s.0)
    }

    /// The nearest surface a ray meets on a part that isn't in `without` (cables aside): how far along, and
    /// which way it faces.
    fn surface(&mut self, o: Vec3, d: Vec3, without: &[usize]) -> Option<(f32, Vec3)> {
        let cables = self.instances.iter().filter(|i| flex::is_flex(&i.name)).map(|i| i.line);
        let without: Vec<usize> = without.iter().copied().chain(cables).collect();
        let (n, t) = self.meets(o, d, &without).0?;
        let i = self.instances[n].clone();
        let inv = i.m.inverse();
        let (lo, ld) = (inv.transform_point3(o), inv.transform_vector3(d));
        let g = self.lib.part(&i.name);
        let (face, _) = g.tris.iter().find(|(f, _)| meshsimplify::ray_tri(lo, ld, f) == Some(t))?;
        let out = i.m.transform_vector3((face[1] - face[0]).cross(face[2] - face[0])).normalize_or_zero();
        Some((t, if out.dot(d) > 0.0 { -out } else { out }))
    }

    /// The nearest surface, and the nearest box, that a ray meets: the part's number and how far along.
    #[allow(clippy::type_complexity)]
    fn meets(&mut self, o: Vec3, d: Vec3, without: &[usize]) -> (Option<(usize, f32)>, Option<(usize, f32)>) {
        let (mut seen, mut boxed): (Option<(usize, f32)>, Option<(usize, f32)>) = (None, None);
        for (n, i) in self.instances.clone().into_iter().enumerate() {
            if !self.visible(&i) || without.contains(&i.line) {
                continue;
            }
            let inv = i.m.inverse();
            let (lo, ld) = (inv.transform_point3(o), inv.transform_vector3(d));
            let g = self.lib.part(&i.name);
            let b = g.bbox();
            let (mut t0, mut t1) = (0.0f32, f32::MAX);
            let mut hit = true;
            for k in 0..3 {
                if ld[k].abs() < 1e-9 {
                    if lo[k] < b.min[k] || lo[k] > b.max[k] {
                        hit = false;
                    }
                    continue;
                }
                let (a, c) = ((b.min[k] - lo[k]) / ld[k], (b.max[k] - lo[k]) / ld[k]);
                t0 = t0.max(a.min(c));
                t1 = t1.min(a.max(c));
            }
            if !hit || t0 > t1 {
                continue;
            }
            if boxed.is_none_or(|b| t0 < b.1) {
                boxed = Some((n, t0));
            }
            // Only a box that starts before the surface found so far can hold a nearer one.
            let limit = seen.map_or(f32::MAX, |s| s.1);
            if t0 < limit {
                let near = g.tris.iter().filter_map(|(t, _)| meshsimplify::ray_tri(lo, ld, t)).fold(limit, f32::min);
                if near < limit {
                    seen = Some((n, near));
                }
            }
        }
        (seen, boxed)
    }

    /// What a line called `name` moves, each placed in its own frame: a part is just itself; a
    /// submodel is its pieces (its name is no part in the library).
    fn pieces(&self, name: &str) -> Vec<Instance> {
        let wanted = norm_name(name);
        match self.doc.submodels().into_iter().find(|s| !s.name.is_empty() && norm_name(&s.name) == wanted) {
            Some(s) => collect_instances(&self.doc, &s),
            None => vec![Instance { line: usize::MAX, step: 0, m: Mat4::IDENTITY, color: 0, name: name.to_string(), glow: None, glue: None }],
        }
    }

    /// Whether something sits at point `t` of part `on` already, other than the lines being moved: a pin's
    /// half that is in a hole takes no more, nor does a hole with a pin in it or a stud with a brick on it.
    fn taken(&mut self, t: &Conn, on: &Instance, all: &[Instance], moving: &[usize]) -> bool {
        // A screw has room until what it holds reaches its tip.
        if t.kind == ConnKind::Bar && self.lib.part(&on.name).screw() {
            let (head, tip) = t.span_along(t.axis);
            return ldraw::stacked(&self.on_line(t, all, moving), t, head, t.axis) > tip - 0.5;
        }
        if !t.kind.rolls() && !t.kind.in_diff() && !matches!(t.kind, ConnKind::Pin | ConnKind::PinHole | ConnKind::Axle | ConnKind::Stud | ConnKind::AntiStud | ConnKind::Clip) {
            return false;
        }
        // A pin or hole where it is pointed at, a little way from its ends.
        let at = match t.kind {
            ConnKind::Clip => t.pos + t.axis * ((t.lo + t.hi) / 2.0),
            k if k.axial() && t.hi - t.lo > 6.0 => t.pos + t.axis * 0.0f32.clamp(t.lo + 3.0, t.hi - 3.0),
            _ => t.pos,
        };
        // Where a pin hole opens a stud finds no room if there is a pin in it.
        let mouth = t.kind == ConnKind::AntiStud && world_conns(&mut self.lib, on).iter().any(|k| k.kind == ConnKind::PinHole && k.holds(t));
        for i in all {
            if std::ptr::eq(i, on) || moving.contains(&i.line) || !self.visible(i) {
                continue;
            }
            let (b, p) = (self.lib.part(&i.name).bbox(), i.m.inverse().transform_point3(at));
            let near = p.cmpge(b.min - 3.0).all() && p.cmple(b.max + 3.0).all();
            let filled = |c: &Conn| mouth && c.kind.male() && c.covers(at - t.axis * 4.0, t.axis);
            if near && spots::with_mouths(&mut self.lib, i).iter().any(|c| filled(c) || t.kind.mates(c.kind) && if t.kind.axial() { c.covers(at, t.axis) } else { c.pos.distance(at) < 1.5 }) {
                return true;
            }
        }
        false
    }

    /// The connections of the shown parts that `shaft` may run through, other than the lines being moved.
    pub fn on_line(&mut self, shaft: &Conn, all: &[Instance], moving: &[usize]) -> Vec<Conn> {
        let mut out = Vec::new();
        for i in all {
            if moving.contains(&i.line) || !self.visible(i) {
                continue;
            }
            let b = self.lib.part(&i.name).bbox().transformed(&i.m);
            let off = b.center() - shaft.pos;
            if (off - shaft.axis * off.dot(shaft.axis)).length() < (b.max - b.min).length() / 2.0 + 3.0 {
                out.extend(ldraw::deep_conns(&mut self.lib, i));
            }
        }
        out
    }

    /// `m`, moved along the shaft or hole `t` of part `on` to where `piece` goes beside what is on that line
    /// already. An axle goes on through a beam into the gear or motor behind it, up to its stop; a gear or a
    /// beam goes on an axle up against its neighbour, not into it.
    fn along_axle(&mut self, piece: &Instance, m: Mat4, (on, t, rd): (&Instance, &Conn, Vec3), all: &[Instance], moving: &[usize]) -> Mat4 {
        let me = Instance { m: m * piece.m, ..piece.clone() };
        let line = |c: &Conn| {
            let off = c.pos - t.pos;
            c.axis.dot(t.axis).abs() > 0.995 && (off - t.axis * off.dot(t.axis)).length() < ldraw::AXIAL_SIDE_TOLERANCE
        };
        let hole = |c: &Conn| matches!(c.kind, ConnKind::PinHole | ConnKind::AxleHole);
        let own: Vec<Conn> = ldraw::deep_conns(&mut self.lib, &me).into_iter().filter(|c| spots::on_shaft(c.kind) && line(c)).collect();
        // Away from you: what you point at is the end that is nearest to you.
        let into = if t.axis.dot(rd) >= 0.0 { t.axis } else { -t.axis };
        // The other parts' holes on this line, each whole.
        let mut holes: Vec<(f32, f32, Conn, Instance)> = Vec::new();
        for i in all.iter().filter(|i| !moving.contains(&i.line)) {
            let b = self.lib.part(&i.name).bbox().transformed(&i.m);
            let off = b.center() - t.pos;
            if !self.visible(i) || (off - t.axis * off.dot(t.axis)).length() > (b.max - b.min).length() / 2.0 + 3.0 {
                continue;
            }
            let conns = ldraw::deep_conns(&mut self.lib, i);
            for c in conns.iter().filter(|c| hole(c) && line(c)) {
                let w = whole(&conns, c);
                let (a, b) = w.span_along(into);
                if !holes.iter().any(|h| h.0 == a && h.1 == b && h.3.line == i.line) {
                    holes.push((a, b, w, i.clone()));
                }
            }
        }
        holes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let by = if hole(t) && !own.is_empty() && own.iter().all(|c| c.kind == ConnKind::Axle) {
            let ((s0, s1), (h0, h1)) = (whole(&own, &own[0]).span_along(into), whole(&ldraw::deep_conns(&mut self.lib, on), t).span_along(into));
            let (mut end, mut stopped) = (s1, false);
            for (a, b, w, i) in &holes {
                if w.kind != ConnKind::AxleHole || *a < h1 - 1.0 || *a > h0 + s1 - s0 - 5.0 {
                    continue;
                }
                match ldraw::way_in(&mut self.lib, i, w) {
                    Some((way, _)) if way.dot(into) < 0.0 => break,
                    Some((_, deep)) => {
                        (end, stopped) = (a + deep, true);
                        break;
                    }
                    None => end = end.max(*b),
                }
            }
            // Its other end stays outside. Past the stop it comes back to it.
            let by = end.min(h0 + s1 - s0) - s1;
            if stopped { by } else { by.max(0.0) }
        } else if t.kind == ConnKind::Axle {
            let (s0, s1) = whole(&ldraw::deep_conns(&mut self.lib, on), t).span_along(into);
            let on_it = |c: &&Conn| hole(c) && { let (a, b) = c.span_along(into); b.min(s1) - a.max(s0) > 0.5 };
            let Some((a0, a1)) = own.iter().find(on_it).map(|c| whole(&own, c).span_along(into)) else { return m };
            let clear = |by: f32| holes.iter().all(|h| (a1 + by).min(h.1) - (a0 + by).max(h.0) < 0.5);
            let holds = |by: f32| (a1 + by).min(s1) - (a0 + by).max(s0) >= ((a1 - a0) / 2.0).min(10.0) - 0.5;
            let ways = holes.iter().flat_map(|h| [h.1 - a0, h.0 - a1]).filter(|by| clear(*by) && holds(*by));
            // Beside its neighbour also where a gap would stay that no part goes in: the thinnest bush is 10.
            let gap = clear(0.0);
            ways.min_by(|a, b| a.abs().total_cmp(&b.abs())).filter(|by| !gap || by.abs() < 9.5).unwrap_or(0.0)
        } else {
            0.0
        };
        if by == 0.0 {
            return m;
        }
        let there = Mat4::from_translation(into * by) * m;
        let mut bumps = |m: Mat4| self.bumps(std::slice::from_ref(piece), m, all, moving);
        if !bumps(there) || bumps(m) { there } else { m }
    }

    /// Whether `pieces`, placed by `m`, run into a shown part other than the lines being moved.
    fn bumps(&mut self, pieces: &[Instance], m: Mat4, all: &[Instance], moving: &[usize]) -> bool {
        let own: Vec<Instance> = pieces.iter().map(|p| Instance { line: usize::MAX, m: m * p.m, ..p.clone() }).collect();
        let mut near: Vec<Instance> = Vec::new();
        let boxes: Vec<Aabb> = own.iter().map(|i| self.lib.part(&i.name).body().transformed(&i.m)).collect();
        for i in all {
            let b = self.lib.part(&i.name).body().transformed(&i.m);
            if !moving.contains(&i.line) && self.visible(i) && boxes.iter().any(|a| a.min.cmplt(b.max).all() && b.min.cmplt(a.max).all()) {
                near.push(i.clone());
            }
        }
        ldraw::runs_into(&mut self.lib, &own, &near)
    }

    /// What snaps when the parts in `lines` are dragged by `line`, placed in that one's frame: the part
    /// itself, and of the others those that are screwed to it. A board goes where its screws go.
    pub fn drag_pieces(&mut self, line: usize, lines: &[usize]) -> Vec<Instance> {
        let Some(held) = self.doc.part(line).cloned() else { return Vec::new() };
        let lines: HashSet<usize> = lines.iter().copied().collect();
        let parts: Vec<Instance> = self.instances.iter().filter(|i| lines.contains(&i.line)).cloned().collect();
        let screws: Vec<bool> = parts.iter().map(|i| self.lib.part(&i.name).screw()).collect();
        let mut with = self.doc.mates(&[line]);
        if screws.contains(&true) {
            let conns: Vec<Vec<Conn>> = parts.iter().map(|i| world_conns(&mut self.lib, i)).collect();
            let mut next: Vec<usize> = (0..parts.len()).filter(|k| with.contains(&parts[*k].line)).collect();
            while let Some(a) = next.pop() {
                for b in 0..parts.len() {
                    if (screws[a] || screws[b]) && !with.contains(&parts[b].line) && conns[a].iter().any(|x| conns[b].iter().any(|y| x.joins_axially(y))) {
                        with.push(parts[b].line);
                        next.extend((0..parts.len()).filter(|k| parts[*k].line == parts[b].line));
                    }
                }
            }
        }
        let back = held.m.inverse();
        let mut out = Vec::new();
        for l in with {
            let Some(p) = self.doc.part(l).cloned() else { continue };
            out.extend(self.pieces(&p.name).into_iter().map(|i| Instance { line: l, m: back * p.m * i.m, ..i }));
        }
        out
    }

    /// The heights that the part held and all that moves with it stand at: `pieces`, turned by `rot`, and
    /// the others in `moving`.
    fn stands_at(&mut self, pieces: &[Instance], rot: Mat4, moving: &[usize]) -> (f32, f32) {
        let mut all: Vec<Instance> = pieces.iter().map(|p| Instance { m: rot * p.m, ..p.clone() }).collect();
        if let Some(held) = pieces.first().filter(|p| moving.contains(&p.line)).and_then(|p| self.doc.part(p.line)) {
            let back = rot * held.m.inverse();
            let others = self.instances.iter().filter(|i| moving.contains(&i.line) && !pieces.iter().any(|p| p.line == i.line) && self.visible(i));
            all.extend(others.map(|i| Instance { m: back * i.m, ..i.clone() }));
        }
        let mut low = |parts: Vec<&Instance>| parts.into_iter().map(|i| tools::underside(&mut self.lib, i)).fold(f32::MIN, f32::max);
        let held = |i: &&Instance| moving.is_empty() || i.line == all[0].line;
        (low(tools::standing(all.iter().filter(held))), low(tools::standing(&all)))
    }

    /// Where a part with rotation `rot` lands for the mouse at `mouse`: the nearest matching
    /// connection point (stud/anti-stud, pin/hole, axle/hole) on screen, else the ground grid.
    pub fn snap(&mut self, name: &str, rot: Mat4, mouse: Pos2, grab_local: Option<Vec3>, exclude: &[usize]) -> Option<Mat4> {
        let pieces = self.pieces(name);
        self.snap_pieces(&pieces, rot, mouse, grab_local, exclude)
    }

    /// `snap` for the pieces of a submodel, or for a part and what is screwed to it.
    pub fn snap_pieces(&mut self, pieces: &[Instance], rot: Mat4, mouse: Pos2, grab_local: Option<Vec3>, exclude: &[usize]) -> Option<Mat4> {
        let mut body = Aabb::empty();
        // The moving connectors, each with the piece it belongs to.
        let mut own: Vec<(Conn, usize)> = Vec::new();
        // Where its pin holes take a stud: it doesn't stand on the ground with those.
        let mut mouths: Vec<Vec3> = Vec::new();
        let screws: Vec<bool> = pieces.iter().map(|p| self.lib.part(&p.name).screw()).collect();
        for (k, p) in pieces.iter().enumerate() {
            let placed = Instance { m: rot * p.m, ..p.clone() };
            let b = self.lib.part(&p.name).body().transformed(&placed.m);
            body.add(b.min);
            body.add(b.max);
            let conns = spots::with_mouths(&mut self.lib, &placed);
            mouths.extend(conns[self.lib.part(&p.name).conns.len()..].iter().map(|c| c.pos));
            own.extend(conns.into_iter().map(|c| (c, k)));
        }
        let grab = grab_local.map_or_else(|| body.center(), |g| rot.transform_point3(g));
        // The one nearest to where the part is held first: a submodel has many to go through.
        own.sort_by(|a, b| a.0.pos.distance(grab).total_cmp(&b.0.pos.distance(grab)));
        // A submodel's connectors already joined inside it (a pin in its own hole) are not free. A screw
        // goes on through what it holds. Looked up when first asked for.
        let mut known: Vec<Option<bool>> = vec![None; own.len()];
        let mut free = |n: usize| {
            *known[n].get_or_insert_with(|| {
                let (a, k) = &own[n];
                let filled = |b: &Conn| a.kind == ConnKind::AntiStud && b.kind.male() && b.covers(a.pos - a.axis * 4.0, a.axis);
                pieces.len() == 1 || a.kind == ConnKind::Bar && screws[*k] || !own.iter().any(|(b, j)| j != k && (filled(b) || a.kind.mates(b.kind) && if a.kind.axial() { a.joins_axially(b) } else { a.pos.distance(b.pos) < 1.0 }))
            })
        };
        // Its connector (and piece) and the spot to snap to, which way is up for a plug there, and the
        // part it is on.
        let mut best: Option<(f32, Conn, usize, Conn, Vec3, Instance)> = None;
        // Snap off: skip the connectors and go straight to the ground grid.
        let candidates = if self.tools.snap_on { self.instances.clone() } else { Vec::new() };
        // Studs and anti-studs on a face turned away from you (a plate's underside seen from
        // above) lose to the ones you can see, so a part goes on top unless you look from below.
        let (ro, rd) = self.ray_at(mouse);
        // Which of its connectors go on `t`: a pin, axle or hole is up to ~45° off, a hinge's two sides
        // are in line, and a stud points into the opening of the anti-stud. A tyre turns onto its rim.
        let fits = |o: &Conn, t: &Conn| {
            let d = o.axis.dot(t.axis);
            o.kind.mates(t.kind)
                && (o.kind.keyed() || o.kind.ball() || o.kind.rolls() || matches!(o.kind, ujoint::FORK | ujoint::PEGS) || if o.kind.axial() { d.abs() >= SHAFT_TURN_COS } else if o.kind.pivot() { d.abs() > 0.9 } else { d < -0.9 })
        };
        // A screw turns to go in however it is held, also with the boards and washers on it, and so does what
        // goes on one by a screw hole, a pin hole or its only hole. With more than that it keeps its turn: a model with a
        // screw or a board somewhere doesn't turn over.
        let (screw, ring) = (pieces.len() == 1 && screws[0], pieces.len() == 1 && own.len() == 1);
        let hangs = |k: usize| own.iter().any(|(c, j)| *j == k && c.kind == ConnKind::Clip && own.iter().any(|(b, s)| screws[*s] && b.joins_axially(c)));
        let loose = screw || ring || exclude.len() <= pieces.len() && (pieces.len() == 1 || (0..pieces.len()).all(|k| screws[k] || hangs(k)));
        let holed = loose && (ring || own.iter().any(|w| matches!(w.0.kind, ConnKind::Clip | ConnKind::PinHole)));
        // So does a tool that goes into a figure's hand, which is tilted as its arm is.
        let tool = pieces.len() == 1 && !screws[0] && own.iter().any(|w| w.0.kind == ConnKind::Bar);
        // A pin's tip is listed as a stud too: it only goes into an opening you see, not in from below.
        let tips: Vec<bool> = own.iter().map(|(o, k)| own.iter().any(|(p, j)| j == k && p.kind == ConnKind::Pin && p.holds(o))).collect();
        // So does a pin, an axle and what goes on one: a beam, a gear, a wheel.
        let technic = pieces.len() == 1 && exclude.len() <= 1 && !screws[0] && !spots::stays_upright(&self.lib.part(&pieces[0].name).conns);
        let swings = |o: &Conn, t: &Conn| technic && spots::on_shaft(o.kind) && spots::on_shaft(t.kind) && o.kind.mates(t.kind);
        let turns = |(o, k): &(Conn, usize), t: &Conn, on_screw: bool, hand: bool| {
            let by_screw = screws[*k] && o.kind == ConnKind::Bar || on_screw && t.kind == ConnKind::Bar && (ring || matches!(o.kind, ConnKind::Clip | ConnKind::PinHole));
            (loose && by_screw || hand && t.kind == ConnKind::Clip) && o.kind.mates(t.kind) || swings(o, t)
        };
        for i in &candidates {
            if exclude.contains(&i.line) || !self.visible(i) {
                continue;
            }
            let conns = spots::with_mouths(&mut self.lib, i);
            let g = self.lib.part(&i.name);
            let (listed, on_screw, hand) = (g.conns.len(), holed && g.screw(), tool && figures::is_one(&g.desc));
            // Pins and pin holes this part can go on or in: not on the studs that stand for them.
            // Worked out for the first point near the mouse, as a submodel has many to try.
            let mut pins: Option<Vec<Conn>> = None;
            for (n, &t) in conns.iter().enumerate() {
                // Most points are nowhere near the mouse. Without this, a big plate lags behind it.
                if !t.kind.axial() && self.to_screen(t.pos).is_none_or(|(p, _)| p.distance(mouse) >= SNAP_RADIUS_PX) {
                    continue;
                }
                // Nor is most of the length of a pin, axle or hole.
                if t.kind.axial() {
                    let end = |s: f32| self.to_screen(t.pos + t.axis * s).map(|e| e.0);
                    if let (Some(a), Some(b)) = (end(t.lo.min(0.0)), end(t.hi.max(0.0))) {
                        let k = ((mouse - a).dot(b - a) / (b - a).length_sq().max(1e-6)).clamp(0.0, 1.0);
                        if (a + (b - a) * k).distance(mouse) >= SNAP_RADIUS_PX {
                            continue;
                        }
                    }
                }
                // A head goes on the neck, not on the stud that the neck ends in.
                if crate::figures::neck(&conns, &t).is_some_and(|j| own.iter().any(|(o, _)| o.kind.mates(j.kind))) {
                    continue;
                }
                // The one nearest to where the part is held, of those that go there as it is held if there are any.
                // (a differential is open on all sides)
                let hidden = !t.kind.axial() && !t.kind.rolls() && !t.kind.in_diff() && t.axis.dot(rd) > 0.2;
                // A brick doesn't jump in below a beam, nor below anything that lies on the ground. A plug
                // only goes into its own socket: an engine's mount belongs under the engine.
                if hidden && !t.kind.plug() && (n >= listed || t.axis.y > 0.9 && t.pos.y > self.place_y - 4.0) {
                    continue;
                }
                let mut nearest = |goes: &dyn Fn(&(Conn, usize)) -> bool| {
                    let found = own.iter().enumerate().find(|(n, w)| goes(w) && !(hidden && tips[*n]) && free(*n)).map(|w| *w.1)?;
                    // Of an axle pin held in the middle the pin goes in a pin hole, not the axle.
                    let pin = |w: &&(Conn, usize)| w.0.kind == ConnKind::Pin && goes(w) && w.0.pos.distance(grab) < found.0.pos.distance(grab) + 5.0;
                    Some(if (found.0.kind, t.kind) == (ConnKind::Axle, ConnKind::PinHole) { own.iter().find(pin).copied().unwrap_or(found) } else { found })
                };
                let as_held = nearest(&|w| fits(&w.0, &t));
                let Some((o, k)) = as_held.or_else(|| nearest(&|w| turns(w, &t, on_screw, hand))) else { continue };
                let pins = pins.get_or_insert_with(|| {
                    let takes = |k: &&Conn| own.iter().any(|(o, _)| matches!((o.kind, k.kind), (ConnKind::Pin, ConnKind::PinHole) | (ConnKind::PinHole, ConnKind::Pin)) && fits(o, k));
                    conns.iter().filter(|k| matches!(k.kind, ConnKind::Pin | ConnKind::PinHole)).filter(takes).copied().collect()
                });
                if pins.iter().any(|k| k.holds(&t)) {
                    continue;
                }
                // A pin goes in up to its collar wherever along the hole you point (a screw to its head); an
                // axle's depth follows the hole's own point.
                let to_stop = o.kind == ConnKind::Pin || screws[k] && o.kind == ConnKind::Bar;
                let t = if t.kind != ConnKind::PinHole || to_stop { slide_along_shaft(t, ro, rd) } else { t };
                let swung = as_held.is_none() && swings(&o, &t);
                if let Some((sp, depth)) = self.to_screen(t.pos) {
                    let px = sp.distance(mouse);
                    // Of two holes the one whose opening you point at: behind it may lie the inside of the other.
                    let into = if to_stop { t.kind == ConnKind::PinHole } else { o.kind == ConnKind::Axle && !t.kind.male() };
                    let off = if into {
                        let w = whole(&conns, &t);
                        let ends = [(w.axis, w.hi), (-w.axis, -w.lo)].into_iter().filter(|(out, _)| out.dot(rd) < 0.2);
                        ends.filter_map(|(out, end)| self.to_screen(w.pos + out * end)).map(|(p, _)| p.distance(mouse)).fold(f32::MAX, f32::min)
                    } else {
                        px
                    };
                    if px.min(off) >= SNAP_RADIUS_PX {
                        continue;
                    }
                    // A board turns only where nothing else there takes it as it is held. A pin, an axle or a beam
                    // turns where you point: only at much the same place the one that takes it as it is comes first.
                    let last = if hidden || as_held.is_none() && !screw && !ring && !swung { SNAP_RADIUS_PX } else if swung { SNAP_RADIUS_PX / 3.0 } else { 0.0 };
                    // In a differential a gear goes where it meshes, also with an axle there already.
                    let first = if t.kind.in_diff() { SNAP_RADIUS_PX / 2.0 } else { 0.0 };
                    let score = off + depth * 0.002 + last - first;
                    if best.as_ref().is_none_or(|b| score < b.0) {
                        // An axle has room beside what is on it, so there it only loses to what is free.
                        let used = self.taken(&t, i, &candidates, exclude);
                        let score = score + if used { SNAP_RADIUS_PX } else { 0.0 };
                        if (!used || t.kind == ConnKind::Axle) && best.as_ref().is_none_or(|b| score < b.0) {
                            best = Some((score, o, k, t, flex::plug_up(&i.m, &t), i.clone()));
                        }
                    }
                }
            }
        }
        // Held over the part itself and not near its socket (an engine's is underneath): a plug still
        // goes there, to the nearest one that is free.
        if best.is_none() && own.iter().any(|w| w.0.kind.plug()) && !candidates.is_empty() {
            if let Some(i) = self.meets(ro, rd, exclude).0.map(|(n, _)| self.instances[n].clone()) {
                for t in world_conns(&mut self.lib, &i) {
                    let Some(n) = own.iter().enumerate().position(|(n, w)| w.0.kind.plug() && w.0.kind.mates(t.kind) && free(n)) else { continue };
                    let Some((sp, _)) = self.to_screen(t.pos) else { continue };
                    let score = sp.distance(mouse);
                    if best.as_ref().is_none_or(|b| score < b.0) && !self.taken(&t, &i, &candidates, exclude) {
                        best = Some((score, own[n].0, own[n].1, t, flex::plug_up(&i.m, &t), i.clone()));
                    }
                }
            }
        }
        if let Some((_, o, k, t, up, on)) = best {
            // The piece that holds a connector, as it is held now.
            let held = |k: usize| Instance { m: rot * pieces[k].m, ..pieces[k].clone() };
            if matches!(o.kind, ujoint::FORK | ujoint::PEGS) {
                let stay: Vec<Instance> = candidates.iter().filter(|i| !exclude.contains(&i.line)).cloned().collect();
                // (usize::MAX: a part that is not in the model yet)
                if let Some(t) = ujoint::seat(&mut self.lib, &Instance { line: usize::MAX, ..held(k) }, &on, &stay) {
                    return Some(t * rot);
                }
            }
            if o.kind.axial() {
                // Of a pin's halves first the one that goes in away from you: you point at the end of
                // the hole that you see.
                let toward = |o: &Conn| o.kind == ConnKind::Pin && o.axis.dot(t.axis) * t.axis.dot(rd) < 0.0;
                let on_screw = self.lib.part(&on.name).screw();
                let hand = tool && figures::is_one(&self.lib.part(&on.name).desc);
                let mut ways: Vec<&(Conn, usize)> = own.iter().enumerate().filter(|(n, w)| w.0.kind == o.kind && (fits(&w.0, &t) || turns(w, &t, on_screw, hand)) && free(*n)).map(|w| w.1).collect();
                // Already nearest first.
                ways.sort_by_key(|w| (toward(&w.0), !fits(&w.0, &t)));
                let (moving, staying): (Vec<Conn>, Vec<Conn>) = if on_screw || screws.contains(&true) { (own.iter().map(|w| w.0).collect(), self.on_line(&t, &candidates, exclude)) } else { Default::default() };
                // Turned onto the other's axis by the smaller turn (either end first), or right over
                // when that is the only way in. A screw goes in from the side you see. Of a board that turns to
                // fit you go on seeing the same side, unless there is only room for it the other way round or
                // after a quarter turn. A tool turns the smaller way, if there is room.
                let away = |c: &Conn| c.axis.dot(rd) >= 0.0;
                let swung = !fits(&o, &t) && swings(&o, &t);
                // A pin and an axle go in from the side you see, as a screw does.
                let inserts = screw || swung && o.kind.male();
                let first = (screw || !fits(&o, &t) && !hand) && (o.axis.dot(t.axis) >= 0.0) != ((inserts || away(&o)) == away(&t));
                // A hand or a clip holds a stick where you hold it, in half-stud steps from its end.
                let open = t.kind == ConnKind::Clip && !on_screw && !screws.contains(&true) && ldraw::way_in(&mut self.lib, &on, &t).is_none();
                let gripped = |o: &Conn| {
                    if !open || o.hi - o.lo <= t.hi - t.lo {
                        return *o;
                    }
                    let s = (o.lo + (((grab - o.pos).dot(o.axis) - o.lo) / 10.0).round() * 10.0).clamp(o.lo, o.hi);
                    Conn { pos: o.pos + o.axis * s, lo: o.lo - s, hi: o.hi - s, ..*o }
                };
                let way = |lib: &mut Library, over: bool| ways.iter().find_map(|(o, k)| put_on(lib, (&held(*k), &gripped(o), &moving), (&on, &t, &staying), over)).map(|m| m * rot);
                let m = way(&mut self.lib, first);
                let turned = !screw && (!ring || hand || swung) && !fits(&o, &t);
                let other = if turned || m.is_none() { way(&mut self.lib, !first) } else { None };
                // How deep an axle, or a part on one, goes beside what is on that line already.
                let deep = |app: &mut Self, m: Mat4| if technic && !on_screw { app.along_axle(&pieces[0], m, (&on, &t, rd), &candidates, exclude) } else { m };
                if turned {
                    let round = |m: Option<Mat4>, side: f32| m.map(|m| Mat4::from_translation(t.pos) * Mat4::from_quat(glam::Quat::from_axis_angle(t.axis, side * std::f32::consts::FRAC_PI_2)) * Mat4::from_translation(-t.pos) * m);
                    let ways = [m, other, round(m, 1.0), round(m, -1.0), round(other, 1.0), round(other, -1.0)];
                    for m in ways.into_iter().flatten() {
                        let m = deep(self, m);
                        if !self.bumps(pieces, m, &candidates, exclude) {
                            return Some(m);
                        }
                    }
                }
                if let Some(m) = m.or(other) {
                    return Some(deep(self, m));
                }
            }
            // A plug turns to go into its socket whichever way the part is held.
            let q = match o.kind {
                _ if o.kind.keyed() => flex::plug_turn(&o, flex::plug_up(&held(k).m, &o), &t, up),
                _ if o.kind.rolls() => tyres::turn(&o, &t),
                _ => glam::Quat::IDENTITY,
            };
            return Some(Mat4::from_translation(t.pos) * Mat4::from_quat(q) * Mat4::from_translation(-o.pos) * rot);
        }
        // Ground: anti-studs sit on the stud grid, on the work plane (the build's lowest point).
        let gy = self.place_y;
        let (ro, rd) = self.ray_at(mouse);
        if rd.y.abs() < 1e-6 {
            return None;
        }
        // The part held stays under the mouse, also when what goes along stands lower.
        let (held, low) = self.stands_at(pieces, rot, exclude);
        let y = gy - low;
        let t = (y + held - ro.y) / rd.y;
        // Another part's surface in front of that spot: it goes beside it, or on top.
        let wall = if self.tools.snap_on { self.surface(ro, rd, exclude).filter(|w| t <= 0.0 || w.0 < t) } else { None };
        if t <= 0.0 && wall.is_none() {
            return None;
        }
        let p = ro + rd * wall.map_or(t, |w| w.0);
        let y = if wall.is_some_and(|w| w.1.y < -0.7) { p.y - low } else { y };
        // The way out from the wall, and where the part's middle is then: its side against the wall.
        let beside = wall.filter(|w| w.1.y.abs() <= 0.7).map(|(_, n)| {
            let k = if n.x.abs() >= n.z.abs() { 0 } else { 2 };
            (k, n[k].signum(), p[k] - if n[k] > 0.0 { body.min[k] } else { body.max[k] })
        });
        // On the grid, a step further out rather than into the wall.
        let on_grid = |k: usize, v: f32, at: f32, step: f32| match beside {
            Some((b, way, clear)) if b == k => {
                let v = clear + at;
                if step > 0.0 { (((v - 10.0) / step * way - 0.01).ceil() * way) * step + 10.0 } else { v }
            }
            _ if step > 0.0 => ((v - 10.0) / step).round() * step + 10.0,
            _ => v,
        };
        let anti = own.iter().enumerate().find(|(n, o)| o.0.kind == ConnKind::AntiStud && o.0.axis.y > 0.9 && !mouths.contains(&o.0.pos) && free(*n)).map(|o| o.1 .0);
        let tr = match anti {
            Some(a) => {
                let want = p + (a.pos - grab) * Vec3::new(1.0, 0.0, 1.0);
                // Grid on: anti-studs land on grid points (stud centres for the stud grid).
                let g = if self.tools.grid_on { self.grid_steps().0 } else { 0.0 };
                Vec3::new(on_grid(0, want.x, a.pos.x, g) - a.pos.x, y, on_grid(2, want.z, a.pos.z, g) - a.pos.z)
            }
            None => {
                let want = p - grab * Vec3::new(1.0, 0.0, 1.0);
                let g = if self.tools.grid_on { self.grid_steps().0 / 2.0 } else { 0.0 };
                Vec3::new(on_grid(0, want.x + 10.0, 10.0, g) - 10.0, y, on_grid(2, want.z + 10.0, 10.0, g) - 10.0)
            }
        };
        Some(Mat4::from_translation(tr) * rot)
    }

    pub fn place_ghost(&mut self) -> Option<usize> {
        let (name, m) = (self.placing.clone()?, self.ghost?);
        let c = self.cur_color;
        let idx = self.add_part(&name, m, c);
        self.status = format!("Placed {}", self.lib.description(&name));
        Some(idx)
    }

    fn view_items(&mut self) -> Vec<(Instance, Look)> {
        let sel: HashSet<usize> = self.selection.iter().copied().collect();
        let motion = self.tools.tool == tools::Tool::Motion;
        let colliding = if motion { HashSet::new() } else { self.colliding_lines() };
        // Gear Ratios: gears in their train's colour, everything else faded behind them.
        let gear_paint: Option<HashMap<usize, u32>> = self.tools.gears_on.then(|| {
            let r = self.gear_report_now();
            r.gears.iter().map(|g| (g.line, crate::tools::GEAR_TRAIN_CODES[g.train % crate::tools::GEAR_TRAIN_CODES.len()])).collect()
        });
        let mut items: Vec<(Instance, Look)> = self
            .instances
            .iter()
            .enumerate()
            .filter(|(_, i)| self.visible(i))
            .flat_map(|(k, i)| self.drawn_still(k, i).into_iter().map(move |own| (k, i, own)))
            .map(|(k, i, own)| {
                let look = match self.look_at(k, &sel, &colliding) {
                    Look::Normal => Look::Lit,
                    l => l,
                };
                let look = match (&gear_paint, look) {
                    (Some(gp), Look::Lit) => gp.get(&i.line).map(|c| Look::Paint(*c)).unwrap_or(Look::Ghost),
                    (_, l) => l,
                };
                (own, look)
            })
            .collect();
        if let (Some(name), Some(m)) = (&self.placing, self.ghost) {
            items.push((Instance { line: usize::MAX, step: 0, m, color: self.cur_color, name: name.clone(), glow: None, glue: None }, Look::Ghost));
        }
        items
    }
}

#[cfg(test)]
mod splash_tests {
    use super::*;

    #[test]
    fn a_gear_slides_along_an_axle_to_where_the_mouse_points() {
        // An axle along x from 0 to 200, the mouse ray straight down through x = 123.
        let axle = Conn { kind: ConnKind::Axle, pos: Vec3::ZERO, axis: Vec3::X, lo: 0.0, hi: 200.0 };
        let t = slide_along_shaft(axle, Vec3::new(123.0, -500.0, 0.0), Vec3::Y);
        assert_eq!(t.pos, Vec3::new(120.0, 0.0, 0.0), "half-stud steps along the axle");
        assert_eq!((t.lo, t.hi), (-120.0, 80.0), "the axle's ends stay where they were");
        let past = slide_along_shaft(axle, Vec3::new(400.0, -500.0, 0.0), Vec3::Y);
        assert_eq!(past.pos.x, 200.0, "never past the end");
        let stud = Conn { kind: ConnKind::Stud, ..axle };
        assert_eq!(slide_along_shaft(stud, Vec3::new(123.0, -500.0, 0.0), Vec3::Y).pos, Vec3::ZERO);
    }

    #[test]
    fn programs_that_save_at_once_never_empty_the_settings() {
        let dir = std::env::temp_dir().join(format!("brickcraft-settings-{}", std::process::id()));
        let file = dir.join("settings.json");
        let full = "C:/parts ".repeat(2000);
        write_settings(&file, &serde_json::json!({ "ldraw": full }));
        std::thread::scope(|s| {
            for who in 0..4 {
                let (file, full) = (&file, &full);
                s.spawn(move || {
                    for k in 0..60 {
                        let mut v = read_settings(file);
                        assert_eq!(v["ldraw"].as_str(), Some(full.as_str()), "program {who} read the settings as empty at its save {k}");
                        v[format!("own{who}")] = k.into();
                        write_settings(file, &v);
                    }
                });
            }
        });
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing is left beside the settings");
        // A damaged file is kept, and the next save makes a good one.
        std::fs::write(&file, b"{ \"ldraw\": ").unwrap();
        assert_eq!(read_settings(&file), serde_json::json!({}));
        assert!(dir.join("settings.damaged.json").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_puts_the_exact_number_and_the_whole_phrase_first() {
        assert_eq!(search_rank("3027.dat", "Plate  6 x 16", "3027"), 0);
        assert_eq!(search_rank("30272.dat", "Arch 4 x 12 x 6", "3027"), 7);
        assert_eq!(search_rank("3001a.dat", "Brick 2 x 4", "3001"), 1);
        assert_eq!(search_rank("3003.dat", "Brick  2 x  2", "brick 2 x 2"), 2);
        assert_eq!(search_rank("3005.dat", "Brick  1 x  1 with 2 Studs", "brick 2 x 2"), 7);
        // The part of that name, then what its name goes on from, then parts that have it on them.
        assert_eq!(search_rank("3820.dat", "=Minifig Hand", "minifig hand"), 2);
        assert_eq!(search_rank("30176.dat", "Minifig Hand Truck", "minifig hand"), 4);
        assert_eq!(search_rank("30031.dat", "Minifig Handlebars", "minifig hand"), 6);
        assert_eq!(search_rank("76382.dat", "Arm Right with Minifig Hand", "minifig hand"), 6);
        // People leave out the family in front of the name.
        assert_eq!(search_rank("4519.dat", "Technic Axle  3", "axle 3"), 3);
        assert_eq!(search_rank("2780.dat", "Technic Pin with Friction and Slots", "pin with friction"), 5);
        assert_eq!(search_rank("32009d03.dat", "Technic Beam 3 x 3.8 x 7 Bent with Sticker", "beam bent"), 8);
        assert_eq!(search_rank("76116.dat", "Arm Piece with Pin with Friction", "pin with friction"), 6);
    }

    #[test]
    fn splash_lasts_its_set_length_and_never_stalls() {
        let delays = gif_delays(SPLASH_GIF);
        let mut decoded = 0;
        let t0 = std::time::Instant::now();
        let mut first_ms = None;
        decode_splash(SPLASH_GIF, SPLASH_MAX_SIDE, |img| {
            first_ms.get_or_insert(t0.elapsed().as_millis());
            assert!(img.size[0] as u32 <= SPLASH_MAX_SIDE);
            decoded += 1;
        })
        .unwrap();
        assert_eq!(delays.len(), decoded, "frame count read from the GIF structure");
        let mut last = 0;
        let mut finished_at = None;
        for k in 0..=200 {
            let t = k as f32 / 100.0;
            let (idx, alpha, done) = splash_at(t, &delays);
            assert!(idx >= last && idx < decoded && (0.0..=1.0).contains(&alpha));
            last = idx;
            if t <= SPLASH_ANIM * 0.98 {
                assert!(idx <= ((t / SPLASH_ANIM) * decoded as f32).ceil() as usize + 1);
            }
            if done && finished_at.is_none() {
                finished_at = Some(t);
            }
        }
        assert_eq!(last, decoded - 1, "plays through to the last frame");
        assert!(finished_at.is_some_and(|t| (t - (SPLASH_ANIM + SPLASH_HOLD + SPLASH_FADE)).abs() < 0.011), "ends at the set length: {finished_at:?}");
        println!("{decoded} frames; first frame decoded after {first_ms:?} ms, all in {} ms", t0.elapsed().as_millis());
    }
}

/// Draws `add` in exactly the space left in `ui`, clipped to it, so nothing it draws can make the
/// panel or window around it grow: content sized from "the space left" that comes out a few
/// pixels too big would otherwise push it wider every frame until it fills the main window.
pub fn fixed_area<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let rect = ui.available_rect_before_wrap();
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(*ui.layout()));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let r = add(&mut child);
    ui.advance_cursor_after_rect(rect);
    r
}

/// The app icon, built into the program.
const ICON_PNG: &[u8] = include_bytes!("../assets/icon256.png");

fn icon_data() -> egui::IconData {
    let img = image::load_from_memory(ICON_PNG).expect("embedded icon is a valid PNG").into_rgba8();
    let (width, height) = img.dimensions();
    egui::IconData { rgba: img.into_raw(), width, height }
}

/// A Windows program has no console of its own. When it was started from a terminal, write to
/// that terminal; when its output is redirected (a pipe, a file) the handles are already there.
#[cfg(windows)]
fn attach_console() {
    use std::os::windows::io::IntoRawHandle;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(pid: u32) -> i32;
        fn GetStdHandle(which: u32) -> isize;
        fn SetStdHandle(which: u32, handle: isize) -> i32;
    }
    // ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE and STD_ERROR_HANDLE.
    unsafe {
        if AttachConsole(u32::MAX) == 0 {
            return;
        }
        for which in [-11i32 as u32, -12i32 as u32] {
            let h = GetStdHandle(which);
            if h == 0 || h == -1 {
                if let Ok(f) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
                    SetStdHandle(which, f.into_raw_handle() as isize);
                }
            }
        }
    }
}

/// An axle, bar, pin or hole is a line, not a point: a gear or wheel goes where the mouse points
/// along it (in half-stud steps), not only onto its one recorded end.
pub fn slide_along_shaft(t: Conn, ro: Vec3, rd: Vec3) -> Conn {
    if !matches!(t.kind, ConnKind::Axle | ConnKind::Bar | ConnKind::Clip | ConnKind::Pin | ConnKind::PinHole) || t.hi - t.lo <= 10.0 {
        return t;
    }
    let a = t.axis.normalize_or_zero();
    let w = t.pos - ro;
    let (b, d, e) = (a.dot(rd), a.dot(w), rd.dot(w));
    let denom = 1.0 - b * b;
    let s = if denom > 1e-6 { (b * e - d) / denom } else { 0.0 };
    // In a hole for a bar its two mouths count, and they are seldom half studs apart.
    let s = match t.kind {
        ConnKind::Clip if (s - t.lo).abs() < 5.0 => t.lo,
        ConnKind::Clip if (s - t.hi).abs() < 5.0 => t.hi,
        _ => ((s / 10.0).round() * 10.0).clamp(t.lo, t.hi),
    };
    Conn { pos: t.pos + a * s, lo: t.lo - s, hi: t.hi - s, ..t }
}

/// Ctrl+C, Ctrl+X and Ctrl+V as the window reports them (Copy, Cut, Paste events). The parts to
/// paste are the program's own, so a picture on the system clipboard is no obstacle.
pub fn clipboard_events(ctx: &egui::Context) -> (bool, bool, bool) {
    ctx.input(|i| {
        let has = |f: fn(&egui::Event) -> bool| i.events.iter().any(f);
        (has(|e| matches!(e, egui::Event::Copy)), has(|e| matches!(e, egui::Event::Cut)), has(|e| matches!(e, egui::Event::Paste(_) | egui::Event::PasteImage(_))))
    })
}

const HELP: &str = "BrickCraft {v}: build brick models and their building instructions.

Usage: brickcraft [model.io | .ldr | .mpd | parts.brick]   open the program (with a model,
                                                 or adding a bundle of parts)

AI assistants (MCP):
  --mcp                 MCP server on stdin/stdout, one JSON-RPC message per line, no window
  --mcp --window        the same, with the window open so you watch each change
  --headless <script>   run a JSON list of tool calls and exit
  The in-window HTTP server (http://127.0.0.1:8765/mcp) is turned on in
  Help > Connect AI Assistants.

Checks:
  --check <model>...    print connection and collision warnings
  --roundtrip <file>... open, save to a temporary copy, reopen and compare
  --test-connections    snap every kind of connection pair and check it
  --self-test <report.json>   click through the program and write a report

Bundles of parts (.brick files; see docs/bundles.md):
  --install-brick <file.brick>     add a bundle's parts, sockets and cables
  --remove-brick <id>              take a bundle away again
  --make-brick <folder> [file.brick]   make a bundle from a folder

Other:
  --screenshot <out.png> [model]   save a picture of the window and exit
  --no-splash           skip the start animation
  --setup               open the installer
  --version             print the version
  --help                this text

Settings and Brick Creator parts live in %APPDATA%\\brickcraft; set BRICKCRAFT_DATA_DIR
to keep them somewhere else. LDRAWDIR points at an LDraw parts library.
BRICKCRAFT_SILENT=1 keeps Play quiet.";

fn main() -> eframe::Result {
    #[cfg(windows)]
    attach_console();
    let args: Vec<String> = std::env::args().collect();
    // BrickCraft-Setup.exe / --setup, --install, --download-library, --uninstall.
    i18n::load();
    render::set_seams(load_settings().get("seams").and_then(|v| v.as_bool()).unwrap_or(true));
    if let Some(code) = setup::from_args(&args) {
        std::process::exit(code);
    }
    if args.iter().skip(1).any(|a| ["--help", "-h", "/?", "--version", "-V"].contains(&a.as_str())) {
        if args.iter().any(|a| a == "--version" || a == "-V") {
            println!("{APP_NAME} {}", env!("CARGO_PKG_VERSION"));
        } else {
            println!("{}", HELP.replace("{v}", env!("CARGO_PKG_VERSION")));
        }
        std::process::exit(0);
    }
    let (mut shot, mut test, mut file) = (None, None, None);
    let mut no_splash = false;
    // `--creator`: start in the Brick Creator workspace (with a sample part when taking a screenshot).
    let mut start_creator = false;
    // `--instructions`: start in the Instruction Maker's page designer.
    let mut start_ins = false;
    let mut start_chat = false;
    // `--welcome`: open the welcome screen even in a screenshot run.
    let mut start_welcome = false;
    // `--viewports`: start with the split view (main view and three more).
    let mut start_views = false;
    // `--palette <name>`: start with that palette chosen in the parts palette.
    let mut start_palette: Option<String> = None;
    let mut start_updates = false;
    let mut window_size: Option<[f32; 2]> = None;
    let mut start_validator = false;
    let mut start_select = false;
    let mut start_gears = false;
    let mut start_photo = false;
    let mut start_showroom = false;
    // `--mcp`: an MCP server on stdin/stdout with no window; with `--window`, the window opens
    // and the person watches each tool call change the model.
    let (mut mcp_mode, mut mcp_window) = (false, false);
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--screenshot" if i + 1 < args.len() => {
                shot = Some(PathBuf::from(&args[i + 1]));
                i += 1;
            }
            "--self-test" if i + 1 < args.len() => {
                test = Some(PathBuf::from(&args[i + 1]));
                i += 1;
            }
            "--no-splash" => no_splash = true,
            "--mcp" => mcp_mode = true,
            "--window" => mcp_window = true,
            "--headless" if i + 1 < args.len() => {
                std::process::exit(mcp::run_script(Path::new(&args[i + 1])));
            }
            "--creator" => start_creator = true,
            "--instructions" => start_ins = true,
            "--chat" => start_chat = true,
            "--welcome" => start_welcome = true,
            "--viewports" => start_views = true,
            // `--updates`: open Help > Check for Updates at start.
            "--updates" => start_updates = true,
            // `--window-size 1100x800`: start with that window size (checks of smaller windows).
            "--window-size" if i + 1 < args.len() => {
                window_size = args[i + 1].split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]));
                i += 1;
            }
            // `--color-validator`: start on the Color Validator tab.
            "--color-validator" => start_validator = true,
            // `--select-all`: start with every part selected (pictures of the handles).
            "--select-all" => start_select = true,
            // `--gear-ratios`: start with Build > Gear Ratios on (pictures of the overlay).
            "--gear-ratios" => start_gears = true,
            // `--photoreal`: open the Render tool and start a draft photo-real render.
            "--photoreal" => start_photo = true,
            // `--render-showroom`: the render window with the showroom around the model.
            "--render-showroom" => start_showroom = true,
            "--palette" if i + 1 < args.len() => {
                start_palette = Some(args[i + 1].clone());
                i += 1;
            }
            a => file = Some(PathBuf::from(a)),
        }
        i += 1;
    }
    // `--measure-mechanics [mechanics.json]`: measure what the build does against the mechanics sheet.
    // `--test-connections`: snap simple pairs of every kind of connection and check them.
    if args.iter().any(|a| a == "--test-connections") {
        std::process::exit(measure::test_connections());
    }
    if let Some(k) = args.iter().position(|a| a == "--measure-mechanics") {
        std::process::exit(measure::run(&args[k + 1..]));
    }
    // `--roundtrip <file or folder>...`: open each model, save it unedited to a temporary
    // copy, reopen it and compare; originals are never written.
    if let Some(k) = args.iter().position(|a| a == "--roundtrip") {
        let failed = roundtrip::run(&args[k + 1..]);
        std::process::exit(if failed == 0 { 0 } else { 1 });
    }
    // `--compare-collisions <model>...`: BrickCraft's own collision test against Studio's boxes.
    if let Some(k) = args.iter().position(|a| a == "--compare-collisions") {
        let mut lib = Library::new(find_ldraw_dir(load_settings().get("ldraw").and_then(|v| v.as_str()).map(Path::new), true));
        let files: Vec<PathBuf> = args[k + 1..].iter().map(PathBuf::from).collect();
        roundtrip::compare_collisions(&files, &mut lib);
        std::process::exit(0);
    }
    // `--install-brick <file>`, `--remove-brick <id>`, `--make-brick <folder> [file.brick]`.
    if let Some(k) = args.iter().position(|a| ["--install-brick", "--remove-brick", "--make-brick"].contains(&a.as_str())) {
        let at = args.get(k + 1).map(String::as_str).unwrap_or("");
        let r = match args[k].as_str() {
            "--install-brick" => bundle::install(Path::new(at), &|_| {}),
            "--remove-brick" => bundle::remove(at),
            _ => bundle::make(Path::new(at), args.get(k + 2).map(Path::new), &[], &|_| {}).map(|m| m.1),
        };
        match r {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        std::process::exit(0);
    }
    // `--check <model>...`: print connectivity / collision warnings headlessly.
    if let Some(k) = args.iter().position(|a| a == "--check") {
        let mut lib = Library::new(find_ldraw_dir(load_settings().get("ldraw").and_then(|v| v.as_str()).map(Path::new), true));
        lib.set_custom_root(find_custom_parts_dir(load_settings().get("custom_parts").and_then(|v| v.as_str()).map(Path::new), true));
        for m in &args[k + 1..] {
            if let Err(e) = roundtrip::check_model(Path::new(m), &mut lib) {
                eprintln!("{m}: {e}");
            }
        }
        std::process::exit(0);
    }
    // `--export-pdf out.pdf [model]`: write the instruction booklet without opening a window.
    if let Some(k) = args.iter().position(|a| a == "--export-pdf") {
        let out = PathBuf::from(args.get(k + 1).cloned().unwrap_or_else(|| "instructions.pdf".into()));
        let model = args.iter().skip(1).find(|a| !a.starts_with("--") && Some(*a) != args.get(k + 1));
        // The same Editor and export as the window and MCP use.
        let mut ed = editor::Editor::headless();
        match model {
            Some(m) => {
                if let Err(e) = ed.load_file(Path::new(m)) {
                    eprintln!("{m}: {e}");
                    std::process::exit(1);
                }
            }
            None => ed.load_demo(),
        }
        match export::export_instructions(&mut ed.lib, &ed.doc, &ed.ins, &ed.title, &out) {
            Ok(n) => println!("Wrote {n} pages to {}", out.display()),
            Err(e) => eprintln!("PDF export failed: {e}"),
        }
        return Ok(());
    }
    if mcp_mode && !mcp_window {
        mcp::serve(editor::Editor::headless());
        return Ok(());
    }
    let mut vb = egui::ViewportBuilder::default().with_inner_size(window_size.unwrap_or([1440.0, 880.0])).with_title(APP_NAME).with_icon(Arc::new(icon_data())).with_decorations(false).with_min_inner_size([760.0, 480.0]);
    if shot.is_some() || test.is_some() {
        vb = vb.with_active(false);
        #[cfg(windows)]
        {
            vb = vb.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    if shot.is_none() && test.is_none() && load_settings().get("maximized").and_then(|v| v.as_bool()) == Some(true) {
        vb = vb.with_maximized(true);
    }
    let opts = eframe::NativeOptions { viewport: vb, ..Default::default() };
    let result = eframe::run_native(
        APP_NAME,
        opts,
        Box::new(move |cc| {
            // A .part file opens in the Brick Creator.
            let part = file.clone().filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("part")));
            let mut app = App::new(cc, if part.is_some() { None } else { file }, shot, test, !no_splash && !mcp_mode, mcp_mode);
            if let Some(p) = part {
                app.mode = Mode::Creator;
                app.creator.show_welcome = false;
                if let Err(e) = app.cr_open(&p) {
                    app.creator.status = format!("Could not open: {e}");
                }
            }
            if start_welcome {
                app.welcome.open = true;
            }
            if start_views {
                while app.add_viewport() {}
            }
            if app.shot.is_none() && app.selftest.is_none() && !mcp_mode && data_dir().is_none() {
                app.startup_update_check();
                setup::brick_files_at_start();
            }
            if start_validator {
                app.steplist.validator_tab = true;
            }
            if start_photo || start_showroom {
                app.open_render_window();
                if start_showroom {
                    app.photo.ui.surround = Some(pathtrace::env::Surround::Showroom);
                }
            }
            if start_gears {
                app.tools.gears_on = true;
                app.mesh_dirty = true;
            }
            if start_select {
                app.selection = app.instances.iter().map(|i| i.line).collect();
            }
            if start_updates {
                app.upd.open = true;
                app.upd.check_now = true;
            }
            if let Some(p) = start_palette.take() {
                app.pal.name = p;
            }
            app.chat.open = start_chat;
            if start_ins {
                app.run_command(&cc.egui_ctx, "HandleInstMaker");
            } else if start_creator {
                app.mode = Mode::Creator;
                if app.shot.is_some() {
                    app.creator_demo();
                }
            }
            Ok(Box::new(app))
        }),
    );
    // Help > Check for Updates > Restart now.
    update::restart_if_asked();
    result
}

#[cfg(test)]
mod palette_tests {
    #[test]
    fn part_header_reads_name_and_category() {
        let custom = "0 FILE m74022ba7_20241125_033054.dat\r\n0 Nezha Motor Block\r\n0 Name: m74022ba7.dat\r\n0 !CATEGORY Electric\r\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 box.dat\r\n";
        assert_eq!(super::part_header(custom, "m74022ba7.dat"), ("Nezha Motor Block".to_string(), "Electric".to_string()));
        let plain = "0 Brick  2 x  4\n0 Name: 3001.dat\n0 Author: x\n";
        assert_eq!(super::part_header(plain, "3001.dat"), ("Brick  2 x  4".to_string(), "Brick".to_string()));
        assert_eq!(super::part_header("", "x.dat").0, "x");
    }
}
