//! Instruction pages: Studio's Instruction Maker layout (`model.ins` inside an .io), read, edited
//! and drawn. The XML tree is the source of truth; pages, slots and items are read from it each
//! time, and every edit changes the tree, so an unedited file is written back unchanged.
//!
//! Inside BrickCraft everything is in millimetres from the page's top-left corner. Studio's own
//! units are converted only when reading and writing items.

use crate::ldraw::*;
use crate::xml::{Doc, El};
use std::collections::BTreeMap;

/// Studio's page pixels: 96 per inch.
pub const PX_PER_MM: f32 = 96.0 / 25.4;

/// Page templates (Ins_PageDesign_TemplateT): rows x columns of step slots
/// (ExtenstionsForIns_PageDegisn_TemplateT::NumSubItems gives 1, 2, 3, 4 or 6).
pub const TEMPLATES: &[(&str, usize, usize)] = &[
    ("OneByOne", 1, 1),
    ("OneByTwo", 1, 2),
    ("TwoByOne", 2, 1),
    ("OneByThree", 1, 3),
    ("ThreeByOne", 3, 1),
    ("TwoByTwo", 2, 2),
    ("TwoByTwo_Col", 2, 2),
    ("TwoByThree", 2, 3),
    ("ThreeByTwo", 3, 2),
];

/// Paper sizes in mm, portrait (Ins_PageSetupData's static constructor).
const PAPER: &[(&str, f32, f32)] = &[("Letter", 216.0, 279.0), ("Legal", 216.0, 356.0), ("Tabloid", 279.0, 432.0), ("A2", 420.0, 594.0), ("A3", 297.0, 420.0), ("A4", 210.0, 297.0)];

pub fn grid(template: &str) -> (usize, usize) {
    TEMPLATES.iter().find(|t| t.0 == template).map(|t| (t.1, t.2)).unwrap_or(if template == "Empty" { (0, 0) } else { (1, 1) })
}

fn unit_mm(unit: &str) -> f32 {
    match unit {
        "Millimeters" | "Millimetres" => 1.0,
        "Centimeters" => 10.0,
        "Inches" => 25.4,
        "Points" => 25.4 / 72.0,
        _ => 1.0 / PX_PER_MM,
    }
}

fn floats(s: &str) -> Vec<f32> {
    s.split_whitespace().filter_map(|v| v.parse().ok()).collect()
}

fn fmt(v: f32) -> String {
    let r = (v * 10000.0).round() / 10000.0;
    if r == r.trunc() { format!("{}", r as i64) } else { format!("{r}") }
}

fn rect_attr(r: [f32; 4]) -> String {
    r.iter().map(|v| fmt(*v)).collect::<Vec<_>>().join(" ")
}

/// Page size and margins, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    pub paper: &'static str,
    pub w: f32,
    pub h: f32,
    /// Left, top, right, bottom.
    pub margins: [f32; 4],
}

impl Default for Setup {
    /// Studio's default (Ins_PageSetupData::.ctor): A4, landscape, margins 40 pixels.
    fn default() -> Setup {
        let m = 40.0 / PX_PER_MM;
        Setup { paper: "A4", w: 297.0, h: 210.0, margins: [m; 4] }
    }
}

impl Setup {
    pub fn content(&self) -> [f32; 4] {
        let m = self.margins;
        [m[0], m[1], self.w - m[0] - m[2], self.h - m[1] - m[3]]
    }
}

/// One step of the instructions, in Studio's order: a submodel's steps come before the step
/// that first places it (Studio's `SerializedIndex` counts these, submodels included).
#[derive(Clone, Debug, PartialEq)]
pub struct FlatStep {
    /// Submodel index (0 = main model) and its step.
    pub model: usize,
    pub step: usize,
    /// Parts added in this step: (part, colour, count).
    pub parts: Vec<(String, u32, usize)>,
    /// Submodels placed in this step: (submodel index, count).
    pub subs: Vec<(usize, usize)>,
}

pub fn flat_steps(doc: &Document) -> Vec<FlatStep> {
    let subs = doc.submodels();
    let find = |name: &str| {
        let n = name.trim().replace('\\', "/").to_lowercase();
        subs.iter().position(|s| !s.name.is_empty() && s.name.trim().replace('\\', "/").to_lowercase() == n)
    };
    fn walk(doc: &Document, subs: &[SubModel], k: usize, find: &dyn Fn(&str) -> Option<usize>, done: &mut Vec<bool>, out: &mut Vec<FlatStep>) {
        done[k] = true;
        let sm = &subs[k];
        let pw = doc.parts_with_steps(sm);
        for s in 0..doc.step_count(sm) {
            let mut parts: BTreeMap<(String, u32), usize> = BTreeMap::new();
            let mut placed: BTreeMap<usize, usize> = BTreeMap::new();
            for (l, _) in pw.iter().filter(|p| p.1 == s) {
                let Some(p) = doc.part(*l) else { continue };
                match find(&p.name).filter(|j| *j != k) {
                    Some(j) => {
                        if !done[j] {
                            walk(doc, subs, j, find, done, out);
                        }
                        *placed.entry(j).or_default() += 1;
                    }
                    None => *parts.entry((p.name.clone(), p.color)).or_default() += 1,
                }
            }
            out.push(FlatStep { model: k, step: s, parts: parts.into_iter().map(|((n, c), q)| (n, c, q)).collect(), subs: placed.into_iter().collect() });
        }
    }
    let mut done = vec![false; subs.len()];
    let mut out = Vec::new();
    walk(doc, &subs, 0, &find, &mut done, &mut out);
    for k in 1..subs.len() {
        if !done[k] {
            walk(doc, &subs, k, &find, &mut done, &mut out);
        }
    }
    out
}

/// Boxes of a step moved or sized by hand (mm, page coordinates). Stored on Studio's `Step`
/// element as BrickCraft's own attributes, which Studio ignores.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Boxes {
    pub picture: Option<[f32; 4]>,
    pub parts: Option<[f32; 4]>,
    pub callout: Option<[f32; 4]>,
    pub number: Option<[f32; 4]>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SlotKind {
    /// A step slot: the step it shows, if any.
    Step(Option<usize>),
    Bom,
    Cover,
    /// Pictures and text only.
    Free,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub rect: [f32; 4],
    pub kind: SlotKind,
    pub boxes: Boxes,
    /// The step picture's own camera (Step Editor's view); the default angle when None.
    pub view: Option<StepView>,
    /// Studio's Step Components switches turned off for this step: number, parts list, submodel box.
    pub hide: [bool; 3],
}

/// How a step's picture looks at the model: turn and tilt in degrees (the default is about
/// 34 and 29), and zoom (1 = the model fills the box). Kept in the Step's `BcView` attribute.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepView {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
}

impl Default for StepView {
    fn default() -> StepView {
        StepView { yaw: crate::export::VIEW_YAW.to_degrees(), pitch: crate::export::VIEW_PITCH.to_degrees(), zoom: 1.0 }
    }
}

/// BrickCraft's yaw for Studio's yaw 0 and no model turn; a positive model turn adds to it. Measured
/// against Studio on sturdyCar: Studio's default (yaw 45) is BrickCraft yaw 135, and a 270 degree turn
/// is BrickCraft yaw 45.
const STUDIO_YAW_BASE: f32 = 90.0;

/// Studio's own step camera (`StepPreview`: `cameraAngle` pitch/yaw, `modelAngle` turn about Y; the
/// names may carry a `DefaultCameraControlInfo_` prefix) as a view, so a step looks as it does in
/// Studio. None when the step has no camera (made in BrickCraft). Zoom stays auto-fit.
fn studio_view(st: &El) -> Option<StepView> {
    let sp = st.child("StepPreview")?;
    let get = |k: &str| sp.get(k).or_else(|| sp.get(&format!("DefaultCameraControlInfo_{k}"))).map(floats);
    let cam = get("cameraAngle").filter(|v| v.len() == 2)?;
    let turn = get("modelAngle").filter(|v| v.len() == 3).map_or(0.0, |v| v[1].to_degrees());
    Some(StepView { yaw: STUDIO_YAW_BASE + cam[1].to_degrees() + turn, pitch: (-cam[0].to_degrees()).clamp(-89.0, 89.0), zoom: 1.0 })
}

impl StepView {
    fn parse(s: &str) -> Option<StepView> {
        let v = floats(s);
        (v.len() == 3).then(|| StepView { yaw: v[0], pitch: v[1].clamp(-89.0, 89.0), zoom: v[2].clamp(0.1, 10.0) })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind {
    /// `size` is Studio's font size (pixels).
    Text { text: String, size: f32, color: [u8; 3], bold: bool },
    Arrow { pts: Vec<[f32; 2]>, width: f32, color: [u8; 3] },
    Image { path: String },
    /// A part drawn at its real size (1:1) with its length in studs in a circle: Studio's Size
    /// Guide (axles only there; here also beams, pins, bars, tiles, plates and bricks).
    /// `len` and `thick` are mm; `holes` the pin holes a straight beam shows.
    SizeGuide { part: String, label: String, len: f32, thick: f32, shape: GuideShape, holes: u32, color: [u8; 3] },
    /// "Turn the model over" (Studio's Flip).
    Flip,
    /// The colours of a page's parts with their names (Studio's Color Guide).
    ColorGuide { colours: Vec<([u8; 3], String)> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuideShape {
    /// Axles, pins and bars: a rod.
    Rod,
    /// Technic beams and liftarms: rounded, with holes.
    Beam,
    /// Tiles, plates and bricks: a block seen from the side.
    Block,
}

impl GuideShape {
    fn name(self) -> &'static str {
        match self {
            GuideShape::Rod => "rod",
            GuideShape::Beam => "beam",
            GuideShape::Block => "block",
        }
    }
}

/// A page's look (Studio's Page Design > Format, and Global Style for every page). Kept in
/// BrickCraft's own `BcStyle` attribute, which Studio ignores. Widths are Studio pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageStyle {
    /// Background colour of the page (None: white).
    pub fill: Option<[u8; 3]>,
    /// Border around the content area.
    pub border: Option<[u8; 3]>,
    pub border_px: f32,
    pub radius_px: f32,
    /// Lines between the step slots' columns and rows.
    pub sep_cols: bool,
    pub sep_rows: bool,
    pub sep_px: f32,
    pub sep_color: [u8; 3],
    /// Space between the step slots (mm, across and down).
    pub spacing: [f32; 2],
}

impl Default for PageStyle {
    /// Studio's Format defaults: no border (8 px when on), square corners, 4 px separator lines.
    fn default() -> PageStyle {
        PageStyle { fill: None, border: None, border_px: 8.0, radius_px: 0.0, sep_cols: false, sep_rows: false, sep_px: 4.0, sep_color: [0, 0, 0], spacing: [0.0, 0.0] }
    }
}

fn rgb_json(c: [u8; 3]) -> serde_json::Value {
    serde_json::json!(c)
}

fn json_rgb(v: &serde_json::Value) -> Option<[u8; 3]> {
    let a = v.as_array()?;
    Some([a.first()?.as_u64()? as u8, a.get(1)?.as_u64()? as u8, a.get(2)?.as_u64()? as u8])
}

impl PageStyle {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "fill": self.fill.map(rgb_json), "border": self.border.map(rgb_json), "border_px": self.border_px, "radius_px": self.radius_px,
            "sep_cols": self.sep_cols, "sep_rows": self.sep_rows, "sep_px": self.sep_px, "sep_color": rgb_json(self.sep_color), "spacing_mm": self.spacing,
        })
    }

    /// Reads the JSON form; missing fields keep `base`'s values (so tools can change one thing).
    pub fn from_json(v: &serde_json::Value, base: PageStyle) -> PageStyle {
        let f = |k: &str, d: f32| v.get(k).and_then(|x| x.as_f64()).map(|x| x as f32).unwrap_or(d);
        let b = |k: &str, d: bool| v.get(k).and_then(|x| x.as_bool()).unwrap_or(d);
        let col = |k: &str, d: Option<[u8; 3]>| match v.get(k) {
            Some(serde_json::Value::Null) => None,
            Some(x) => json_rgb(x).or(d),
            None => d,
        };
        let sp = v.get("spacing_mm").and_then(|x| x.as_array()).map(|a| [a.first().and_then(|x| x.as_f64()).unwrap_or(0.0) as f32, a.get(1).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32]);
        PageStyle {
            fill: col("fill", base.fill),
            border: col("border", base.border),
            border_px: f("border_px", base.border_px).clamp(0.0, 60.0),
            radius_px: f("radius_px", base.radius_px).clamp(0.0, 200.0),
            sep_cols: b("sep_cols", base.sep_cols),
            sep_rows: b("sep_rows", base.sep_rows),
            sep_px: f("sep_px", base.sep_px).clamp(0.0, 40.0),
            sep_color: v.get("sep_color").and_then(json_rgb).unwrap_or(base.sep_color),
            spacing: sp.map(|s| [s[0].clamp(0.0, 80.0), s[1].clamp(0.0, 80.0)]).unwrap_or(base.spacing),
        }
    }
}

/// BrickCraft's own page items (size guides, flips, colour guides), kept as JSON in the page's
/// `BcItems` attribute so Studio, which ignores it, still opens the file.
fn bc_items(pe: &El) -> Vec<serde_json::Value> {
    pe.get("BcItems").and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok()).and_then(|v| v.as_array().cloned()).unwrap_or_default()
}

fn set_bc_items(pe: &mut El, items: &[serde_json::Value]) {
    if items.is_empty() {
        pe.unset("BcItems");
    } else {
        pe.set("BcItems", serde_json::Value::Array(items.to_vec()).to_string());
    }
}

fn bc_item_json(id: &str, kind: &ItemKind, r: [f32; 4]) -> serde_json::Value {
    let mut v = match kind {
        ItemKind::SizeGuide { part, label, len, thick, shape, holes, color } => {
            serde_json::json!({ "kind": "size_guide", "part": part, "label": label, "len": len, "thick": thick, "shape": shape.name(), "holes": holes, "color": rgb_json(*color) })
        }
        ItemKind::Flip => serde_json::json!({ "kind": "flip" }),
        ItemKind::ColorGuide { colours } => serde_json::json!({ "kind": "color_guide", "colours": colours.iter().map(|(c, n)| serde_json::json!([rgb_json(*c), n])).collect::<Vec<_>>() }),
        _ => serde_json::json!({}),
    };
    v["id"] = serde_json::json!(id);
    v["rect"] = serde_json::json!(r);
    v
}

fn bc_item_from(v: &serde_json::Value) -> Option<(String, ItemKind, [f32; 4])> {
    let id = v.get("id")?.as_str()?.to_string();
    let r: Vec<f32> = v.get("rect")?.as_array()?.iter().filter_map(|x| x.as_f64().map(|x| x as f32)).collect();
    let r = [*r.first()?, *r.get(1)?, *r.get(2)?, *r.get(3)?];
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let f = |k: &str| v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
    let kind = match v.get("kind")?.as_str()? {
        "size_guide" => ItemKind::SizeGuide {
            part: s("part"),
            label: s("label"),
            len: f("len"),
            thick: f("thick"),
            shape: match s("shape").as_str() {
                "beam" => GuideShape::Beam,
                "block" => GuideShape::Block,
                _ => GuideShape::Rod,
            },
            holes: f("holes") as u32,
            color: v.get("color").and_then(json_rgb).unwrap_or([40, 40, 40]),
        },
        "flip" => ItemKind::Flip,
        "color_guide" => ItemKind::ColorGuide {
            colours: v.get("colours").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|e| Some((json_rgb(e.get(0)?)?, e.get(1)?.as_str()?.to_string()))).collect()).unwrap_or_default(),
        },
        _ => return None,
    };
    Some((id, kind, r))
}

impl ItemKind {
    /// BrickCraft's own items (not Studio elements).
    pub fn is_bc(&self) -> bool {
        matches!(self, ItemKind::SizeGuide { .. } | ItemKind::Flip | ItemKind::ColorGuide { .. })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub slot: usize,
    pub rect: [f32; 4],
    pub kind: ItemKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub template: String,
    pub slots: Vec<Slot>,
    pub items: Vec<Item>,
    /// Made by BrickCraft for steps no page holds; written only once the layout is edited.
    pub generated: bool,
    /// Studio's Lock Page: its boxes and items can't be changed.
    pub locked: bool,
    /// The page's look: its own (`own_style`) or the global style.
    pub style: PageStyle,
    pub own_style: bool,
}

/// The instruction layout of a model.
#[derive(Clone, Debug, Default)]
pub struct Ins {
    /// Studio's file (or BrickCraft's once edited); None = the default layout.
    pub doc: Option<Doc>,
    /// Changed since it was read: saving writes model.ins (and new pictures).
    pub edited: bool,
    /// Pictures the layout uses (`ImageResource/...` in the .io).
    pub images: Vec<(String, Vec<u8>)>,
    /// A model.ins that couldn't be read: kept as it is, and the layout can't be edited.
    pub unreadable: Option<String>,
    undo: Vec<Option<Doc>>,
    redo: Vec<Option<Doc>>,
    /// Goes up with every change (the designer redraws when it moves).
    pub rev: u64,
}

fn new_guid() -> String {
    use std::hash::{BuildHasher, Hasher};
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut parts = Vec::new();
    for k in 0..2 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0) + k);
        parts.push(h.finish());
    }
    let x = format!("{:016x}{:016x}", parts[0], parts[1]);
    format!("{}-{}-4{}-a{}-{}", &x[0..8], &x[8..12], &x[13..16], &x[17..20], &x[20..32])
}

/// Slot rectangles of a template inside the content area, with Studio's resize bars
/// ("isVertical ref1 ref2 offset" per bar; vertical bars split columns at offset from the left,
/// horizontal ones split rows at offset from the bottom).
fn slot_rects(template: &str, bars: &str, n: usize, c: [f32; 4]) -> Vec<[f32; 4]> {
    let (rows, cols) = grid(template);
    if rows * cols == 0 || n > rows * cols {
        // Custom or unknown layouts: stacked rows.
        let n = n.max(1);
        return (0..n).map(|i| [c[0], c[1] + c[3] * i as f32 / n as f32, c[2], c[3] / n as f32]).collect();
    }
    let t: Vec<&str> = bars.split_whitespace().collect();
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for b in t.chunks(4).filter(|b| b.len() == 4) {
        let Ok(off) = b[3].parse::<f32>() else { continue };
        if b[0] == "True" { xs.push(off) } else { ys.push(1.0 - off) }
    }
    xs.sort_by(f32::total_cmp);
    ys.sort_by(f32::total_cmp);
    let split = |k: usize, got: Vec<f32>| -> Vec<f32> {
        let inner: Vec<f32> = if got.len() == k - 1 { got } else { (1..k).map(|i| i as f32 / k as f32).collect() };
        std::iter::once(0.0).chain(inner).chain(std::iter::once(1.0)).collect()
    };
    let (xb, yb) = (split(cols, xs), split(rows, ys));
    let cell = |r: usize, col: usize| [c[0] + c[2] * xb[col], c[1] + c[3] * yb[r], c[2] * (xb[col + 1] - xb[col]), c[3] * (yb[r + 1] - yb[r])];
    let mut out = Vec::new();
    if template.ends_with("_Col") {
        for col in 0..cols {
            for r in 0..rows {
                out.push(cell(r, col));
            }
        }
    } else {
        for r in 0..rows {
            for col in 0..cols {
                out.push(cell(r, col));
            }
        }
    }
    out
}

fn colour3(s: &str) -> [u8; 3] {
    let v = floats(&s.replace(':', " "));
    if v.len() >= 3 {
        let k = if v.iter().take(3).all(|x| *x <= 1.0) { 255.0 } else { 1.0 };
        [(v[0] * k) as u8, (v[1] * k) as u8, (v[2] * k) as u8]
    } else {
        [0, 0, 0]
    }
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Escapes text the way Studio unescapes it (System.Uri.UnescapeDataString).
fn pct_encode(s: &str) -> String {
    s.bytes().map(|c| if c.is_ascii_alphanumeric() || b"-_.~".contains(&c) { (c as char).to_string() } else { format!("%{c:02X}") }).collect()
}

impl Ins {
    /// The layout stored in a Studio .io (none when it has no model.ins).
    pub fn from_io(io: &crate::iofile::IoFile) -> Ins {
        let images = io.entries.iter().filter(|e| e.0.starts_with("ImageResource/")).cloned().collect();
        let mut ins = Ins { images, ..Default::default() };
        if let Some(b) = io.get("model.ins") {
            match std::str::from_utf8(b).map_err(|e| e.to_string()).and_then(Doc::parse) {
                Ok(d) => ins.doc = Some(d),
                Err(e) => ins.unreadable = Some(e),
            }
        }
        ins
    }

    pub fn setup(&self) -> Setup {
        let Some(ps) = self.doc.as_ref().and_then(|d| d.root.child("GlobalSetting")).and_then(|g| g.child("PageSetup")) else { return Setup::default() };
        let text = |t: &str| ps.child(t).map(|e| e.text()).unwrap_or_default();
        let unit = unit_mm(&text("LengthUnit"));
        let paper = text("PaperType");
        let (a, b, name) = match PAPER.iter().find(|p| p.0 == paper) {
            Some(p) => (p.1, p.2, p.0),
            None => {
                let v = floats(&text("CustomSize"));
                if v.len() == 2 { (v[0] * unit, v[1] * unit, "Custom") } else { (210.0, 297.0, "A4") }
            }
        };
        let portrait = text("IsPortrait") == "True";
        let (w, h) = if portrait { (a.min(b), a.max(b)) } else { (a.max(b), a.min(b)) };
        let m = floats(&text("Margins"));
        let margins = if m.len() == 4 { [m[0] * unit, m[2] * unit, m[1] * unit, m[3] * unit] } else { Setup::default().margins };
        Setup { paper: name, w, h, margins }
    }

    /// Every page, with BrickCraft's own pages for steps no page holds. `steps` = flat step count.
    /// The style every page has unless it has its own (Global Style).
    pub fn global_style(&self) -> PageStyle {
        self.doc
            .as_ref()
            .and_then(|d| d.root.child("GlobalSetting"))
            .and_then(|g| g.get("BcStyle"))
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
            .map(|v| PageStyle::from_json(&v, PageStyle::default()))
            .unwrap_or_default()
    }

    pub fn pages(&self, steps: usize) -> Vec<Page> {
        let setup = self.setup();
        let content = setup.content();
        let global = self.global_style();
        let mut pages = Vec::new();
        let mut shown = vec![false; steps];
        if let Some(d) = &self.doc {
            if let Some(list) = d.root.child("Pages") {
                for (pi, pe) in list.elements().filter(|e| e.tag == "Page").enumerate() {
                    let template = pe.get("template").unwrap_or("OneByOne").to_string();
                    let slots_el: Vec<&El> = pe.elements().filter(|e| e.tag == "Slot").collect();
                    let own = pe.get("BcStyle").and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok()).map(|v| PageStyle::from_json(&v, global));
                    let style = own.unwrap_or(global);
                    // Slot spacing: each slot gives up half the gap on every side.
                    let (gx, gy) = (style.spacing[0] / 2.0, style.spacing[1] / 2.0);
                    let rects: Vec<[f32; 4]> = slot_rects(&template, pe.get("resizeBars").unwrap_or(""), slots_el.len(), content)
                        .into_iter()
                        .map(|r| if slots_el.len() > 1 { [r[0] + gx, r[1] + gy, (r[2] - 2.0 * gx).max(5.0), (r[3] - 2.0 * gy).max(5.0)] } else { r })
                        .collect();
                    let mut page = Page { template, slots: Vec::new(), items: Vec::new(), generated: false, locked: pe.get("IsLocked") == Some("True"), style, own_style: own.is_some() };
                    for v in bc_items(pe) {
                        if let Some((id, kind, rect)) = bc_item_from(&v) {
                            page.items.push(Item { id, slot: 0, rect, kind });
                        }
                    }
                    for (si, se) in slots_el.iter().enumerate() {
                        let rect = rects.get(si).copied().unwrap_or(content);
                        let kind = if se.get("BcCover") == Some("True") {
                            SlotKind::Cover
                        } else if let Some(st) = se.child("Step") {
                            let k = st.get("SerializedIndex").and_then(|v| v.parse::<usize>().ok()).filter(|k| *k < steps);
                            if let Some(k) = k {
                                shown[k] = true;
                            }
                            SlotKind::Step(k)
                        } else if se.child("BOM").is_some() {
                            SlotKind::Bom
                        } else if se.elements().count() == 0 {
                            SlotKind::Step(None)
                        } else {
                            SlotKind::Free
                        };
                        let boxes = se.child("Step").map(|st| {
                            let r = |k: &str| st.get(k).map(floats).filter(|v| v.len() == 4).map(|v| [v[0], v[1], v[2], v[3]]);
                            Boxes { picture: r("BcPicture"), parts: r("BcParts"), callout: r("BcCallout"), number: r("BcNumber") }
                        });
                        let (cx, cy) = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
                        for (ki, ie) in se.elements().enumerate() {
                            let id = ie.get("GUID").map(String::from).unwrap_or_else(|| format!("p{pi}s{si}e{ki}"));
                            let rv = floats(ie.get("Rect").or(ie.get("rect")).unwrap_or(""));
                            let item = match ie.tag.as_str() {
                                "Text" if rv.len() == 4 => {
                                    // Text: box size in mm, its centre offset from the slot centre (y up).
                                    let raw = ie.get("TextValue").unwrap_or("");
                                    Some((ItemKind::Text { text: pct_decode(raw), size: ie.get("FontSize").and_then(|v| v.parse().ok()).unwrap_or(14.0), color: colour3(ie.get("FontColor").unwrap_or("0 0 0")), bold: ie.get("FontStyle").is_some_and(|s| s.contains("Bold")) }, [cx + rv[0] - rv[2] / 2.0, cy - rv[1] - rv[3] / 2.0, rv[2], rv[3]]))
                                }
                                "Arrow" => {
                                    // Points in pixels from the slot centre (y up).
                                    let p = floats(ie.get("PointList").unwrap_or(""));
                                    let pts: Vec<[f32; 2]> = p.chunks(2).filter(|c| c.len() == 2).map(|c| [cx + c[0] / PX_PER_MM, cy - c[1] / PX_PER_MM]).collect();
                                    if pts.len() < 2 || pts.windows(2).all(|w| (w[0][0] - w[1][0]).abs() + (w[0][1] - w[1][1]).abs() < 0.01) {
                                        None
                                    } else {
                                        let bb = bounds(&pts);
                                        Some((ItemKind::Arrow { pts, width: ie.get("Thickness").and_then(|v| v.parse().ok()).unwrap_or(2.0), color: colour3(ie.get("Color").unwrap_or("0 0 0")) }, bb))
                                    }
                                }
                                "Image" if rv.len() == 4 => {
                                    let (w, h) = (rv[2] / PX_PER_MM, rv[3] / PX_PER_MM);
                                    Some((ItemKind::Image { path: ie.get("imagePath").unwrap_or("").to_string() }, [cx + rv[0] / PX_PER_MM - w / 2.0, cy - rv[1] / PX_PER_MM - h / 2.0, w, h]))
                                }
                                _ => None,
                            };
                            if let Some((kind, r)) = item {
                                page.items.push(Item { id, slot: si, rect: r, kind });
                            }
                        }
                        let step = se.child("Step");
                        let view = step.and_then(|st| st.get("BcView").and_then(StepView::parse).or_else(|| studio_view(st)));
                        let off = |a: &str| step.is_some_and(|st| st.get(a) == Some("False"));
                        let hide = [off("IsVisibleStepNumber"), off("IsVisiblePartsList"), off("IsVisibleSubModelPreview")];
                        page.slots.push(Slot { rect, kind, boxes: boxes.unwrap_or_default(), view, hide });
                    }
                    pages.push(page);
                }
            }
        }
        let fresh = self.doc.is_none();
        let one = |kind: SlotKind| Page { template: "OneByOne".into(), slots: vec![Slot { rect: content, kind, boxes: Boxes::default(), view: None, hide: [false; 3] }], items: Vec::new(), generated: true, locked: false, style: global, own_style: false };
        if fresh {
            // The cover (the model) first, then its parts list, then the steps.
            pages.push(one(SlotKind::Cover));
            pages.push(one(SlotKind::Bom));
        }
        for (k, s) in shown.iter().enumerate() {
            if !s {
                pages.push(one(SlotKind::Step(Some(k))));
            }
        }
        pages
    }

    // ------------------------------------------------------------ edits

    /// The tree to edit: Studio's, or a new one holding the default layout.
    fn edit(&mut self, steps: usize) -> Result<&mut El, String> {
        if let Some(e) = &self.unreadable {
            return Err(format!("this file's instruction layout could not be read ({e}), so it is left as it is"));
        }
        self.undo.push(self.doc.clone());
        self.redo.clear();
        self.edited = true;
        self.rev += 1;
        if self.doc.is_none() {
            let pages = self.pages(steps);
            let mut root = El::new("Instruction");
            let mut gs = El::new("GlobalSetting");
            let mut ps = El::new("PageSetup");
            for (t, v) in [("PaperType", "A4"), ("LengthUnit", "Pixels"), ("CustomSize", "1122.52 793.7"), ("IsPortrait", "False"), ("Margins", "40 40 40 40"), ("UseCMYKColorTable", "False")] {
                let mut e = El::new(t);
                e.set_text(v);
                ps.push(e);
            }
            gs.push(ps);
            root.push(gs);
            let mut list = El::new("Pages");
            for p in &pages {
                let mut slot = El::new("Slot").with("GUID", new_guid());
                match p.slots[0].kind {
                    SlotKind::Cover => slot.set("BcCover", "True"),
                    SlotKind::Bom => slot.push(El::new("BOM").with("id", "1").with("index", "0").with("Depth", "1")),
                    SlotKind::Step(k) => slot.push(step_el(k.unwrap_or(0))),
                    SlotKind::Free => {}
                }
                let mut page = El::new("Page").with("GUID", new_guid()).with("template", "OneByOne").with("IsLocked", "False");
                page.push(slot);
                list.push(page);
            }
            root.push(list);
            self.doc = Some(Doc::new(root));
        }
        Ok(&mut self.doc.as_mut().unwrap().root)
    }

    /// A page to change; a locked page (Lock Page) refuses.
    fn page_el(&mut self, steps: usize, page: usize) -> Result<&mut El, String> {
        if self.pages(steps).get(page).is_some_and(|p| p.locked) {
            return Err(format!("page {} is locked (unlock it to change it)", page + 1));
        }
        self.page_el_any(steps, page)
    }

    fn page_el_any(&mut self, steps: usize, page: usize) -> Result<&mut El, String> {
        let n = self.pages(steps).len();
        if page >= n {
            return Err(format!("there are {n} pages"));
        }
        // Pages BrickCraft made for steps no page held become real ones first.
        self.materialize_generated(steps)?;
        let root = self.edit(steps)?;
        let list = root.child_mut("Pages").ok_or("the layout has no pages")?;
        list.elements_mut().filter(|e| e.tag == "Page").nth(page).ok_or_else(|| format!("there is no page {}", page + 1))
    }

    fn materialize_generated(&mut self, steps: usize) -> Result<(), String> {
        if self.doc.is_none() {
            return Ok(());
        }
        let extra: Vec<usize> = self.pages(steps).iter().filter(|p| p.generated).filter_map(|p| if let SlotKind::Step(k) = p.slots[0].kind { k } else { None }).collect();
        if extra.is_empty() {
            return Ok(());
        }
        let root = self.edit(steps)?;
        let list = root.child_mut("Pages").ok_or("the layout has no pages")?;
        for k in extra {
            list.push(step_page("OneByOne", &[Some(k)]));
        }
        self.undo.pop();
        Ok(())
    }

    /// Steps flow through the step slots of the pages in order; pages are added for the rest.
    fn reflow(&mut self, steps: usize) {
        let Some(d) = self.doc.as_mut() else { return };
        let Some(list) = d.root.child_mut("Pages") else { return };
        let mut next = 0usize;
        let mut emptied = Vec::new();
        for (pi, page) in list.elements_mut().filter(|e| e.tag == "Page").enumerate() {
            let had_steps = page.elements().any(|s| s.tag == "Slot" && s.child("Step").is_some());
            for slot in page.elements_mut().filter(|e| e.tag == "Slot") {
                // The same rule `pages` reads with: a slot holding a step, or nothing at all.
                let is_step = slot.get("BcCover") != Some("True") && (slot.child("Step").is_some() || slot.elements().count() == 0);
                if !is_step {
                    continue;
                }
                let at = slot.elements().position(|e| e.tag == "Step");
                if next < steps {
                    match slot.child_mut("Step") {
                        Some(st) => st.set("SerializedIndex", next.to_string()),
                        None => slot.insert(0, step_el(next)),
                    }
                    next += 1;
                } else if let Some(i) = at {
                    slot.remove(i);
                }
            }
            // A page whose steps all moved to earlier pages goes (one added empty stays).
            if had_steps && page.elements().all(|e| e.tag == "Slot" && e.elements().count() == 0) {
                emptied.push(pi);
            }
        }
        for pi in emptied.into_iter().rev() {
            let k = list.elements().enumerate().filter(|(_, e)| e.tag == "Page").nth(pi).map(|(i, _)| i).unwrap();
            list.remove(k);
        }
        while next < steps {
            list.push(step_page("OneByOne", &[Some(next)]));
            next += 1;
        }
    }

    pub fn add_page(&mut self, steps: usize, at: usize, template: &str) -> Result<usize, String> {
        if template != "Empty" && !TEMPLATES.iter().any(|t| t.0 == template) {
            return Err(format!("unknown template {template}"));
        }
        let n = self.pages(steps).len();
        self.materialize_generated(steps)?;
        let root = self.edit(steps)?;
        let list = root.child_mut("Pages").ok_or("the layout has no pages")?;
        let (r, c) = grid(template);
        let at = at.min(n);
        list.insert(at, step_page(template, &vec![None; r * c]));
        self.reflow(steps);
        Ok(at)
    }

    pub fn remove_page(&mut self, steps: usize, page: usize) -> Result<(), String> {
        self.page_el(steps, page)?;
        let root = &mut self.doc.as_mut().unwrap().root;
        let list = root.child_mut("Pages").unwrap();
        let k = list.elements().enumerate().filter(|(_, e)| e.tag == "Page").nth(page).map(|(i, _)| i).unwrap();
        list.remove(k);
        self.reflow(steps);
        Ok(())
    }

    /// Changes how many steps a page holds (its template); steps flow on to the next pages.
    pub fn set_template(&mut self, steps: usize, page: usize, template: &str) -> Result<(), String> {
        if !TEMPLATES.iter().any(|t| t.0 == template) {
            return Err(format!("unknown template {template} (one of {})", TEMPLATES.iter().map(|t| t.0).collect::<Vec<_>>().join(", ")));
        }
        let pe = self.page_el(steps, page)?;
        let (r, c) = grid(template);
        let want = r * c;
        pe.set("template", template);
        pe.set("resizeBars", "");
        let have = pe.elements().filter(|e| e.tag == "Slot").count();
        for _ in have..want {
            pe.push(El::new("Slot").with("GUID", new_guid()));
        }
        for _ in want..have {
            let last = pe.elements().enumerate().filter(|(_, e)| e.tag == "Slot").last().map(|(i, _)| i).unwrap();
            // Keep the page's pictures and text: they move to its first slot.
            let gone = pe.remove(last).unwrap();
            let keep: Vec<El> = gone.elements().filter(|e| matches!(e.tag.as_str(), "Text" | "Arrow" | "Image")).cloned().collect();
            if let Some(first) = pe.elements_mut().find(|e| e.tag == "Slot") {
                for k in keep {
                    first.push(k);
                }
            }
        }
        for s in pe.elements_mut().filter(|e| e.tag == "Slot") {
            for k in ["refResizeBarLeft", "refResizeBarRight", "refResizeBarTop", "refResizeBarBottom"] {
                if s.has(k) {
                    s.set(k, "-1");
                }
            }
        }
        self.reflow(steps);
        Ok(())
    }

    /// Moves or sizes a step's box (picture, parts, callout or number) by hand. mm, page coordinates.
    pub fn set_box(&mut self, steps: usize, page: usize, slot: usize, which: &str, r: [f32; 4]) -> Result<(), String> {
        let attr = match which {
            "picture" => "BcPicture",
            "parts" => "BcParts",
            "callout" => "BcCallout",
            "number" => "BcNumber",
            w => return Err(format!("unknown box {w} (picture, parts, callout or number)")),
        };
        let pe = self.page_el(steps, page)?;
        let se = pe.elements_mut().filter(|e| e.tag == "Slot").nth(slot).ok_or_else(|| format!("page {} has no slot {}", page + 1, slot + 1))?;
        let st = se.child_mut("Step").ok_or("that slot holds no step")?;
        st.set(attr, rect_attr(r));
        Ok(())
    }

    /// Lock Page: a locked page's boxes and items can't be changed.
    pub fn set_locked(&mut self, steps: usize, page: usize, locked: bool) -> Result<(), String> {
        let pe = self.page_el_any(steps, page)?;
        pe.set("IsLocked", if locked { "True" } else { "False" });
        Ok(())
    }

    /// Sets a page's own style (`page` Some) or the global style (None); `style` None takes a
    /// page back to the global style.
    pub fn set_style(&mut self, steps: usize, page: Option<usize>, style: Option<PageStyle>) -> Result<(), String> {
        match page {
            Some(p) => {
                let pe = self.page_el(steps, p)?;
                match style {
                    Some(s) => pe.set("BcStyle", s.to_json().to_string()),
                    None => pe.unset("BcStyle"),
                }
            }
            None => {
                let root = self.edit(steps)?;
                if root.child("GlobalSetting").is_none() {
                    root.insert(0, El::new("GlobalSetting"));
                }
                let gs = root.child_mut("GlobalSetting").unwrap();
                match style {
                    Some(s) => gs.set("BcStyle", s.to_json().to_string()),
                    None => gs.unset("BcStyle"),
                }
            }
        }
        Ok(())
    }

    /// Insert > Bill of Materials: a parts-list page after `at`; returns its index.
    pub fn add_bom_page(&mut self, steps: usize, at: usize) -> Result<usize, String> {
        let n = self.pages(steps).len();
        self.materialize_generated(steps)?;
        let root = self.edit(steps)?;
        let list = root.child_mut("Pages").ok_or("the layout has no pages")?;
        let mut slot = El::new("Slot").with("GUID", new_guid());
        slot.push(El::new("BOM").with("id", "1").with("index", "0").with("Depth", "1"));
        let mut page = El::new("Page").with("GUID", new_guid()).with("template", "OneByOne").with("IsLocked", "False");
        page.push(slot);
        let at = at.min(n);
        let k = list.elements().enumerate().filter(|(_, e)| e.tag == "Page").nth(at).map(|(i, _)| i).unwrap_or(list.elements().count());
        list.insert(k, page);
        Ok(at)
    }

    /// Adds a text, arrow or picture to a page; returns its id.
    pub fn add_item(&mut self, steps: usize, page: usize, kind: ItemKind, r: [f32; 4]) -> Result<String, String> {
        if kind.is_bc() {
            let pe = self.page_el(steps, page)?;
            let mut items = bc_items(pe);
            let id = format!("bc-{}", new_guid());
            items.push(bc_item_json(&id, &kind, r));
            set_bc_items(pe, &items);
            return Ok(id);
        }
        let setup = self.setup();
        let p = self.pages(steps).get(page).cloned().ok_or_else(|| format!("there is no page {}", page + 1))?;
        let slot_rect = p.slots.first().map(|s| s.rect).unwrap_or(setup.content());
        let (cx, cy) = (slot_rect[0] + slot_rect[2] / 2.0, slot_rect[1] + slot_rect[3] / 2.0);
        let pe = self.page_el(steps, page)?;
        let page_guid = match pe.get("GUID") {
            Some(g) => g.to_string(),
            None => {
                let g = new_guid();
                pe.set("GUID", g.clone());
                g
            }
        };
        if pe.elements().all(|e| e.tag != "Slot") {
            pe.push(El::new("Slot").with("GUID", new_guid()));
        }
        let id = new_guid();
        let el = item_el(&id, &page_guid, &kind, r, cx, cy);
        pe.elements_mut().find(|e| e.tag == "Slot").unwrap().push(el);
        Ok(id)
    }

    /// Moves or sizes an item (text and pictures take a box; arrows get `pts`).
    pub fn move_item(&mut self, steps: usize, page: usize, id: &str, r: [f32; 4], pts: Option<Vec<[f32; 2]>>) -> Result<(), String> {
        let p = self.pages(steps).get(page).cloned().ok_or_else(|| format!("there is no page {}", page + 1))?;
        let item = p.items.iter().find(|i| i.id == id).cloned().ok_or_else(|| format!("page {} has no item {id}", page + 1))?;
        if item.kind.is_bc() {
            let pe = self.page_el(steps, page)?;
            let mut items = bc_items(pe);
            for v in items.iter_mut().filter(|v| v.get("id").and_then(|x| x.as_str()) == Some(id)) {
                v["rect"] = serde_json::json!(r);
            }
            set_bc_items(pe, &items);
            return Ok(());
        }
        let sr = p.slots[item.slot].rect;
        let (cx, cy) = (sr[0] + sr[2] / 2.0, sr[1] + sr[3] / 2.0);
        let kind = match (item.kind, pts) {
            (ItemKind::Arrow { width, color, .. }, Some(pts)) => ItemKind::Arrow { pts, width, color },
            (ItemKind::Arrow { pts, width, color }, None) => {
                let bb = bounds(&pts);
                let sx = if bb[2] > 0.0 { r[2] / bb[2] } else { 1.0 };
                let sy = if bb[3] > 0.0 { r[3] / bb[3] } else { 1.0 };
                ItemKind::Arrow { pts: pts.iter().map(|q| [r[0] + (q[0] - bb[0]) * sx, r[1] + (q[1] - bb[1]) * sy]).collect(), width, color }
            }
            (k, _) => k,
        };
        let pe = self.page_el(steps, page)?;
        let se = pe.elements_mut().filter(|e| e.tag == "Slot").nth(item.slot).unwrap();
        let ie = se.elements_mut().enumerate().find(|(k, e)| e.get("GUID") == Some(id) || format!("p{page}s{}e{k}", item.slot) == id).map(|(_, e)| e).ok_or("item not found")?;
        let fresh = item_el(id, ie.get("ParentGUID").unwrap_or(""), &kind, r, cx, cy);
        for k in ["Rect", "rect", "PointList"] {
            if let Some(v) = fresh.get(k) {
                if ie.has(k) || k != "rect" {
                    ie.set(if ie.has("rect") && k == "Rect" { "rect" } else { k }, v);
                }
            }
        }
        Ok(())
    }

    /// The camera of a step's picture (None: back to the default angle).
    pub fn set_step_view(&mut self, steps: usize, page: usize, slot: usize, view: Option<StepView>) -> Result<(), String> {
        let pe = self.page_el(steps, page)?;
        let se = pe.elements_mut().filter(|e| e.tag == "Slot").nth(slot).ok_or_else(|| format!("page {} has no slot {}", page + 1, slot + 1))?;
        let st = se.child_mut("Step").ok_or("that slot holds no step")?;
        match view {
            Some(v) => st.set("BcView", format!("{} {} {}", fmt(v.yaw), fmt(v.pitch.clamp(-89.0, 89.0)), fmt(v.zoom.clamp(0.1, 10.0)))),
            None => st.unset("BcView"),
        }
        Ok(())
    }

    /// Studio's Step Components switch: shows or hides a step's number, parts list or submodel box
    /// (`IsVisibleStepNumber` / `IsVisiblePartsList` / `IsVisibleSubModelPreview`).
    pub fn set_step_component(&mut self, steps: usize, page: usize, slot: usize, component: &str, visible: bool) -> Result<(), String> {
        let attr = match component {
            "number" => "IsVisibleStepNumber",
            "parts" => "IsVisiblePartsList",
            "submodel" => "IsVisibleSubModelPreview",
            _ => return Err("component is number, parts or submodel".into()),
        };
        let pe = self.page_el(steps, page)?;
        let se = pe.elements_mut().filter(|e| e.tag == "Slot").nth(slot).ok_or_else(|| format!("page {} has no slot {}", page + 1, slot + 1))?;
        let st = se.child_mut("Step").ok_or("that slot holds no step")?;
        st.set(attr, if visible { "True" } else { "False" });
        Ok(())
    }

    /// Puts a step's box back where BrickCraft places it by itself.
    pub fn clear_box(&mut self, steps: usize, page: usize, slot: usize, which: &str) -> Result<(), String> {
        let attr = match which {
            "picture" => "BcPicture",
            "parts" => "BcParts",
            "callout" => "BcCallout",
            _ => "BcNumber",
        };
        let pe = self.page_el(steps, page)?;
        let se = pe.elements_mut().filter(|e| e.tag == "Slot").nth(slot).ok_or("no such slot")?;
        let st = se.child_mut("Step").ok_or("that slot holds no step")?;
        st.unset(attr);
        Ok(())
    }

    /// Changes a text item's words, size and weight.
    pub fn set_item_text(&mut self, steps: usize, page: usize, id: &str, text: &str, size: f32, bold: bool) -> Result<(), String> {
        let p = self.pages(steps).get(page).cloned().ok_or_else(|| format!("there is no page {}", page + 1))?;
        let item = p.items.iter().find(|i| i.id == id).cloned().ok_or_else(|| format!("page {} has no item {id}", page + 1))?;
        let pe = self.page_el(steps, page)?;
        let se = pe.elements_mut().filter(|e| e.tag == "Slot").nth(item.slot).unwrap();
        let ie = se.elements_mut().enumerate().find(|(k, e)| e.get("GUID") == Some(id) || format!("p{page}s{}e{k}", item.slot) == id).map(|(_, e)| e).ok_or("item not found")?;
        if ie.tag != "Text" {
            return Err("that item is not a text".into());
        }
        ie.set("TextValue", pct_encode(text));
        ie.set("FontSize", fmt(size));
        ie.set("FontStyle", if bold { "Bold" } else { "Normal" });
        Ok(())
    }

    pub fn remove_item(&mut self, steps: usize, page: usize, id: &str) -> Result<(), String> {
        let p = self.pages(steps).get(page).cloned().ok_or_else(|| format!("there is no page {}", page + 1))?;
        let item = p.items.iter().find(|i| i.id == id).cloned().ok_or_else(|| format!("page {} has no item {id}", page + 1))?;
        if item.kind.is_bc() {
            let pe = self.page_el(steps, page)?;
            let mut items = bc_items(pe);
            items.retain(|v| v.get("id").and_then(|x| x.as_str()) != Some(id));
            set_bc_items(pe, &items);
            return Ok(());
        }
        let pe = self.page_el(steps, page)?;
        let se = pe.elements_mut().filter(|e| e.tag == "Slot").nth(item.slot).unwrap();
        let k = se.elements().enumerate().find(|(k, e)| e.get("GUID") == Some(id) || format!("p{page}s{}e{k}", item.slot) == id).map(|(k, _)| k).ok_or("item not found")?;
        se.remove(k);
        Ok(())
    }

    /// Paper (Letter, Legal, Tabloid, A2, A3, A4), orientation and margins (mm).
    pub fn set_setup(&mut self, steps: usize, paper: &str, portrait: bool, margin_mm: f32) -> Result<(), String> {
        if !PAPER.iter().any(|p| p.0 == paper) {
            return Err(format!("unknown paper {paper} (one of {})", PAPER.iter().map(|p| p.0).collect::<Vec<_>>().join(", ")));
        }
        let root = self.edit(steps)?;
        if root.child("GlobalSetting").is_none() {
            root.insert(0, El::new("GlobalSetting"));
        }
        let gs = root.child_mut("GlobalSetting").unwrap();
        if gs.child("PageSetup").is_none() {
            gs.insert(0, El::new("PageSetup"));
        }
        let ps = gs.child_mut("PageSetup").unwrap();
        let unit = ps.child("LengthUnit").map(|e| e.text()).unwrap_or_else(|| "Pixels".into());
        let m = margin_mm / unit_mm(&unit);
        for (t, v) in [("PaperType", paper.to_string()), ("IsPortrait", if portrait { "True" } else { "False" }.to_string()), ("Margins", rect_attr([m; 4]))] {
            if ps.child(t).is_none() {
                ps.push(El::new(t));
            }
            ps.child_mut(t).unwrap().set_text(&v);
        }
        Ok(())
    }

    /// Whether step pictures draw the earlier steps' parts paler, so the new ones stand out
    /// (BrickCraft's own setting, kept in the layout; Studio ignores it).
    pub fn highlight_new(&self) -> bool {
        self.doc.as_ref().and_then(|d| d.root.child("GlobalSetting")).and_then(|g| g.child("BcHighlightNew")).is_some_and(|e| e.text() == "True")
    }

    pub fn set_highlight_new(&mut self, steps: usize, on: bool) -> Result<(), String> {
        let root = self.edit(steps)?;
        if root.child("GlobalSetting").is_none() {
            root.insert(0, El::new("GlobalSetting"));
        }
        let gs = root.child_mut("GlobalSetting").unwrap();
        if gs.child("BcHighlightNew").is_none() {
            gs.push(El::new("BcHighlightNew"));
        }
        gs.child_mut("BcHighlightNew").unwrap().set_text(if on { "True" } else { "False" });
        Ok(())
    }

    /// Back to the default layout (Reset Layout); saving then writes it.
    pub fn reset(&mut self, steps: usize) -> Result<(), String> {
        if self.unreadable.is_some() {
            return Err("this file's instruction layout could not be read, so it is left as it is".into());
        }
        let keep = self.doc.take();
        self.edit(steps)?;
        let last = self.undo.len() - 1;
        self.undo[last] = keep;
        Ok(())
    }

    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(d) => {
                self.redo.push(std::mem::replace(&mut self.doc, d));
                self.edited = true;
                self.rev += 1;
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(d) => {
                self.undo.push(std::mem::replace(&mut self.doc, d));
                self.edited = true;
                self.rev += 1;
                true
            }
            None => false,
        }
    }

    /// Entries the .io gets when the layout was edited.
    pub fn entries(&self) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        if let Some(d) = &self.doc {
            out.push(("model.ins".to_string(), d.write().into_bytes()));
        }
        out.extend(self.images.iter().cloned());
        out
    }

    pub fn add_image_bytes(&mut self, png: Vec<u8>) -> String {
        let n = (1..).find(|k| !self.images.iter().any(|e| e.0 == format!("ImageResource/{k}.png"))).unwrap();
        let path = format!("ImageResource/{n}.png");
        self.images.push((path.clone(), png));
        path
    }

    pub fn image(&self, path: &str) -> Option<&[u8]> {
        self.images.iter().find(|e| e.0.eq_ignore_ascii_case(path)).map(|e| e.1.as_slice())
    }
}

fn bounds(pts: &[[f32; 2]]) -> [f32; 4] {
    let (mut a, mut b) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in pts {
        a = [a[0].min(p[0]), a[1].min(p[1])];
        b = [b[0].max(p[0]), b[1].max(p[1])];
    }
    [a[0], a[1], b[0] - a[0], b[1] - a[1]]
}

fn step_el(k: usize) -> El {
    let mut st = El::new("Step").with("GUID", new_guid()).with("SerializedIndex", k.to_string()).with("RectOffset", "0 0 0 0");
    st.push(El::new("StepPreview").with("Depth", "-100"));
    st.push(El::new("StepNumber").with("Depth", "-30"));
    st.push(El::new("PartList").with("Rect", "0 0 0 0").with("Depth", "-70"));
    let mut sp = El::new("SubmodelPreview").with("Depth", "-80").with("Position", "0 0");
    sp.push(El::new("Multiplier").with("Position", "0 0"));
    st.push(sp);
    st
}

fn step_page(template: &str, steps: &[Option<usize>]) -> El {
    let mut page = El::new("Page").with("GUID", new_guid()).with("template", template).with("IsLocked", "False");
    for k in steps {
        let mut slot = El::new("Slot").with("GUID", new_guid());
        if let Some(k) = k {
            slot.push(step_el(*k));
        }
        page.push(slot);
    }
    page
}

/// Studio's element for an item, positioned from the slot centre (cx, cy).
fn item_el(id: &str, parent: &str, kind: &ItemKind, r: [f32; 4], cx: f32, cy: f32) -> El {
    let hex = |c: [u8; 3]| format!("{} {} {}", fmt(c[0] as f32 / 255.0), fmt(c[1] as f32 / 255.0), fmt(c[2] as f32 / 255.0));
    match kind {
        ItemKind::Text { text, size, color, bold } => El::new("Text")
            .with("GUID", id)
            .with("ParentGUID", parent)
            .with("Depth", "2")
            .with("Rect", rect_attr([r[0] + r[2] / 2.0 - cx, cy - (r[1] + r[3] / 2.0), r[2], r[3]]))
            .with("Rotation", "0")
            .with("TextValue", pct_encode(text))
            .with("FontFamily", "Arial")
            .with("FontStyle", if *bold { "Bold" } else { "Normal" })
            .with("FontSize", fmt(*size))
            .with("FontColor", hex(*color))
            .with("LetterSpacing", "0")
            .with("LineHeight", "0")
            .with("HAlign", "Left")
            .with("VAlign", "Top")
            .with("ShowBorder", "False")
            .with("BorderColor", "0 0 0")
            .with("BorderThickness", "2")
            .with("BorderRadius", "0"),
        ItemKind::Arrow { pts, width, color } => {
            let sp: Vec<[f32; 2]> = pts.iter().map(|p| [(p[0] - cx) * PX_PER_MM, (cy - p[1]) * PX_PER_MM]).collect();
            let bb = bounds(&sp);
            El::new("Arrow")
                .with("GUID", id)
                .with("ParentGUID", parent)
                .with("Depth", "2")
                .with("Rect", rect_attr(bb))
                .with("Rotation", "0")
                .with("StartStyle", "NoHeads")
                .with("EndStyle", "TriangleFilled")
                .with("Thickness", fmt(*width))
                .with("Color", hex(*color))
                .with("PointList", sp.iter().map(|p| format!("{} {}", fmt(p[0]), fmt(p[1]))).collect::<Vec<_>>().join(" "))
        }
        ItemKind::Image { path } => El::new("Image")
            .with("GUID", id)
            .with("ParentGUID", parent)
            .with("depth", "1")
            .with("rect", rect_attr([(r[0] + r[2] / 2.0 - cx) * PX_PER_MM, (cy - (r[1] + r[3] / 2.0)) * PX_PER_MM, r[2] * PX_PER_MM, r[3] * PX_PER_MM]))
            .with("rotation", "0")
            .with("fliped_H", "False")
            .with("fliped_V", "False")
            .with("opacity", "1")
            .with("imagePath", path.clone()),
        // BrickCraft's own items live in the page's BcItems attribute, never as elements.
        ItemKind::SizeGuide { .. } | ItemKind::Flip | ItemKind::ColorGuide { .. } => El::new("BcItem").with("GUID", id),
    }
}

// ------------------------------------------------------------ drawing

#[derive(Clone, Debug, PartialEq)]
pub enum Pic {
    /// A flat step: its submodel up to that step, seen from its own camera if it has one.
    Step(usize, Option<StepView>),
    Part(String, u32),
    /// A whole submodel (callouts).
    Sub(usize),
    /// The whole model (cover).
    Model,
    /// A picture from the .io (ImageResource/...).
    File(String),
}

/// What a page is drawn from, in mm (page coordinates, y down). Every output draws these.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Rect { r: [f32; 4], fill: Option<[u8; 3]>, stroke: Option<([u8; 3], f32)> },
    Pic { r: [f32; 4], pic: Pic },
    /// `y` is the top of the text; `size` its height in mm.
    Text { x: f32, y: f32, size: f32, bold: bool, color: [u8; 3], text: String },
    Line { pts: Vec<[f32; 2]>, width: f32, color: [u8; 3], head: bool },
    /// A closed outline (rounded boxes, circles, part silhouettes), filled and/or outlined.
    Poly { pts: Vec<[f32; 2]>, fill: Option<[u8; 3]>, stroke: Option<([u8; 3], f32)> },
}

/// A rectangle with rounded corners as an outline (mm).
pub fn rounded(r: [f32; 4], radius: f32) -> Vec<[f32; 2]> {
    let rad = radius.min(r[2] / 2.0).min(r[3] / 2.0).max(0.0);
    if rad < 0.05 {
        return vec![[r[0], r[1]], [r[0] + r[2], r[1]], [r[0] + r[2], r[1] + r[3]], [r[0], r[1] + r[3]]];
    }
    let corners = [(r[0] + r[2] - rad, r[1] + rad, -90.0f32), (r[0] + r[2] - rad, r[1] + r[3] - rad, 0.0), (r[0] + rad, r[1] + r[3] - rad, 90.0), (r[0] + rad, r[1] + rad, 180.0)];
    let mut out = Vec::new();
    for (cx, cy, a0) in corners {
        for k in 0..=6 {
            let a = (a0 + 15.0 * k as f32).to_radians();
            out.push([cx + rad * a.cos(), cy + rad * a.sin()]);
        }
    }
    out
}

fn circle(c: [f32; 2], rad: f32) -> Vec<[f32; 2]> {
    (0..24).map(|k| {
        let a = k as f32 / 24.0 * std::f32::consts::TAU;
        [c[0] + rad * a.cos(), c[1] + rad * a.sin()]
    }).collect()
}

/// A size guide's drawing inside its box: the part at 1:1, its length in a circle, "1:1".
fn size_guide_shapes(r: [f32; 4], label: &str, len: f32, thick: f32, shape: GuideShape, holes: u32, color: [u8; 3], out: &mut Vec<Shape>) {
    let black = [0, 0, 0];
    out.push(Shape::Rect { r, fill: Some([255, 255, 255]), stroke: Some((black, 0.4)) });
    let (x0, yc) = (r[0] + 3.0, r[1] + r[3] / 2.0);
    let body = [x0, yc - thick / 2.0, len, thick];
    match shape {
        GuideShape::Rod => out.push(Shape::Poly { pts: rounded(body, thick * 0.2), fill: Some(color), stroke: Some(([30, 30, 30], 0.15)) }),
        GuideShape::Block => out.push(Shape::Poly { pts: rounded(body, 0.3), fill: Some(color), stroke: Some(([30, 30, 30], 0.15)) }),
        GuideShape::Beam => {
            out.push(Shape::Poly { pts: rounded(body, thick / 2.0), fill: Some(color), stroke: Some(([30, 30, 30], 0.15)) });
            for k in 0..holes {
                let cx = x0 + thick / 2.0 + k as f32 * 8.0;
                out.push(Shape::Poly { pts: circle([cx, yc], 2.4), fill: Some([245, 245, 245]), stroke: Some(([30, 30, 30], 0.15)) });
            }
        }
    }
    let cc = [x0 + len + 6.0, yc];
    out.push(Shape::Poly { pts: circle(cc, 3.2), fill: Some([255, 255, 255]), stroke: Some((black, 0.3)) });
    out.push(Shape::Text { x: cc[0] - text_width(label, 3.4) / 2.0, y: yc - 1.7, size: 3.4, bold: false, color: black, text: label.to_string() });
    out.push(Shape::Text { x: cc[0] + 4.5, y: yc - 1.9, size: 3.8, bold: false, color: black, text: "1:1".into() });
}

/// The box a size guide needs (mm) for a part `len` long and `thick` thick.
pub fn size_guide_size(len: f32, thick: f32) -> [f32; 2] {
    [len + 22.0, thick.max(7.0) + 4.0]
}

/// Studio's default step look (GlobalStyle): step number 60 px, parts list on light blue with a
/// 2 px black border, submodel previews on cream, 8 px padding.
const PAD: f32 = 8.0 / PX_PER_MM;
const NUMBER_PX: f32 = 60.0;
const PARTS_BG: [u8; 3] = [214, 239, 255];
const CALLOUT_BG: [u8; 3] = [255, 245, 218];
const BORDER: f32 = 2.0 / PX_PER_MM;
/// Parts list cell: picture and count.
const CELL: f32 = 17.0;

pub fn text_width(text: &str, size: f32) -> f32 {
    text.chars().map(|c| if c.is_ascii_digit() { 0.56 } else if c.is_uppercase() { 0.68 } else if c == ' ' { 0.28 } else { 0.52 }).sum::<f32>() * size
}

/// The boxes of a step as they are drawn: picture, parts list, callout, number (mm).
pub fn step_boxes(slot: &Slot, st: &FlatStep) -> Boxes {
    let r = slot.rect;
    let num_h = NUMBER_PX / PX_PER_MM * 0.72;
    let number = slot.boxes.number.unwrap_or([r[0] + PAD, r[1] + PAD, text_width("00", num_h).max(num_h), num_h]);
    let n = st.parts.len();
    let parts = if n == 0 {
        None
    } else {
        Some(slot.boxes.parts.unwrap_or_else(|| {
            let per_row = (((r[2] * 0.62) / CELL).floor() as usize).max(1);
            let cols = n.min(per_row);
            let rows = n.div_ceil(per_row);
            let x = if slot.hide[0] { number[0] } else { number[0] + number[2] + PAD };
            [x, r[1] + PAD, cols as f32 * CELL + 2.0 * PAD, rows as f32 * (CELL + 4.0) + 2.0 * PAD]
        }))
    };
    let callout = if st.subs.is_empty() { None } else { Some(slot.boxes.callout.unwrap_or([r[0] + r[2] - PAD - 46.0, r[1] + PAD, 46.0, 36.0])) };
    let band = (number[1] + number[3]).max(parts.map(|p| p[1] + p[3]).unwrap_or(0.0)).max(callout.map(|c| c[1] + c[3]).unwrap_or(0.0)) - r[1];
    let picture = slot.boxes.picture.unwrap_or(if band < r[3] * 0.5 { [r[0] + PAD, r[1] + band + PAD, r[2] - 2.0 * PAD, r[3] - band - 2.0 * PAD] } else { [r[0] + PAD, r[1] + PAD, r[2] - 2.0 * PAD, r[3] - 2.0 * PAD] });
    Boxes { picture: Some(picture), parts, callout, number: Some(number) }
}

/// Everything on one page, in drawing order.
/// The size a builder reads off a part's name: "1×16" for "Technic Brick 1 x 16 with Holes",
/// "10" for "Technic Axle 10" (empty when the name has none).
pub fn size_label(desc: &str) -> String {
    let words: Vec<&str> = desc.split_whitespace().collect();
    let num = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit() || c == '.');
    // "a x b" or "a x b x c": the first run of numbers joined by x.
    for i in 0..words.len() {
        if num(words[i]) && words.get(i + 1) == Some(&"x") && words.get(i + 2).is_some_and(|w| num(w)) {
            let mut dims = vec![words[i], words[i + 2]];
            if words.get(i + 3) == Some(&"x") && words.get(i + 4).is_some_and(|w| num(w)) {
                dims.push(words[i + 4]);
            }
            return dims.join("×");
        }
    }
    // An axle, beam or liftarm length: the number right after the word.
    for k in ["Axle", "Beam", "Liftarm"] {
        if let Some(i) = words.iter().position(|w| *w == k) {
            if let Some(w) = words.get(i + 1).filter(|w| num(w)) {
                return w.to_string();
            }
        }
    }
    String::new()
}

/// A text box's lines: its own line breaks, and longer lines wrapped at spaces to fit `width`
/// mm at letter height `h` (a box narrower than 5 mm is left unwrapped).
pub fn wrap_to(text: &str, width: f32, h: f32) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut cur = String::new();
        for w in line.split(' ') {
            let next = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
            if width >= 5.0 && !cur.is_empty() && text_width(&next, h) > width {
                out.push(std::mem::replace(&mut cur, w.to_string()));
            } else {
                cur = next;
            }
        }
        out.push(cur);
    }
    out
}

/// A part's name for a small label: without the long family prefixes a builder doesn't need
/// ("Electric Power Functions 2.0 Medium Motor" is "Medium Motor"), wrapped onto at most two
/// lines of `width` characters (the second ends in "…" when it still doesn't fit).
pub fn label_lines(desc: &str, width: usize) -> Vec<String> {
    let mut d = desc.trim().trim_start_matches('~').to_string();
    for p in ["Electric Power Functions 2.0 ", "Electric Power Functions ", "Electric Mindstorms EV3 ", "Electric "] {
        if let Some(rest) = d.strip_prefix(p) {
            d = rest.to_string();
            break;
        }
    }
    let words: Vec<&str> = d.split_whitespace().collect();
    let mut lines: Vec<String> = vec![String::new()];
    for w in words {
        let n = lines.len();
        let fits = lines[n - 1].is_empty() || lines[n - 1].chars().count() + 1 + w.chars().count() <= width;
        if fits || n >= 2 {
            let cur = &mut lines[n - 1];
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(w);
        } else {
            lines.push(w.to_string());
        }
    }
    for l in &mut lines {
        if l.chars().count() > width {
            *l = l.chars().take(width - 1).collect::<String>() + "…";
        }
    }
    lines
}

/// Part names (lower-case file → description) and colour names, for the labels on pages.
pub struct PartNames<'a> {
    pub desc: &'a std::collections::HashMap<String, String>,
    pub colours: &'a ColourTable,
}

pub fn page_shapes(page: &Page, index: usize, count: usize, steps: &[FlatStep], doc: &Document, title: &str, setup: &Setup, names: &PartNames) -> Vec<Shape> {
    let desc = |n: &str| names.desc.get(&n.to_lowercase()).cloned().unwrap_or_else(|| n.trim_end_matches(".dat").to_string());
    let mut out = Vec::new();
    let black = [0, 0, 0];
    let st = page.style;
    if let Some(f) = st.fill {
        out.push(Shape::Rect { r: [0.0, 0.0, setup.w, setup.h], fill: Some(f), stroke: None });
    }
    if let Some(b) = st.border {
        let w = st.border_px / PX_PER_MM;
        let c = setup.content();
        out.push(Shape::Poly { pts: rounded([c[0] - w / 2.0, c[1] - w / 2.0, c[2] + w, c[3] + w], st.radius_px / PX_PER_MM), fill: None, stroke: Some((b, w)) });
    }
    // Separator lines halfway between neighbouring slots.
    if (st.sep_cols || st.sep_rows) && page.slots.len() > 1 {
        let w = st.sep_px / PX_PER_MM;
        for (i, a) in page.slots.iter().enumerate() {
            for b in page.slots.iter().skip(i + 1) {
                let (ar, br) = (a.rect, b.rect);
                let overlap = |a0: f32, a1: f32, b0: f32, b1: f32| a1.min(b1) - a0.max(b0);
                // b to the right of a, sharing rows: a vertical line between them.
                if st.sep_cols && overlap(ar[1], ar[1] + ar[3], br[1], br[1] + br[3]) > 1.0 && (br[0] - (ar[0] + ar[2])).abs() < 40.0 && br[0] > ar[0] {
                    let x = (ar[0] + ar[2] + br[0]) / 2.0;
                    let (y0, y1) = (ar[1].max(br[1]), (ar[1] + ar[3]).min(br[1] + br[3]));
                    out.push(Shape::Line { pts: vec![[x, y0], [x, y1]], width: w, color: st.sep_color, head: false });
                }
                if st.sep_rows && overlap(ar[0], ar[0] + ar[2], br[0], br[0] + br[2]) > 1.0 && (br[1] - (ar[1] + ar[3])).abs() < 40.0 && br[1] > ar[1] {
                    let y = (ar[1] + ar[3] + br[1]) / 2.0;
                    let (x0, x1) = (ar[0].max(br[0]), (ar[0] + ar[2]).min(br[0] + br[2]));
                    out.push(Shape::Line { pts: vec![[x0, y], [x1, y]], width: w, color: st.sep_color, head: false });
                }
            }
        }
    }
    for slot in &page.slots {
        let r = slot.rect;
        match &slot.kind {
            SlotKind::Step(Some(k)) => {
                let st = &steps[*k];
                let b = step_boxes(slot, st);
                out.push(Shape::Pic { r: b.picture.unwrap(), pic: Pic::Step(*k, slot.view) });
                let nb = b.number.unwrap();
                if !slot.hide[0] {
                    out.push(Shape::Text { x: nb[0], y: nb[1], size: nb[3], bold: true, color: black, text: format!("{}", k + 1) });
                }
                if let Some(p) = b.parts.filter(|_| !slot.hide[1]) {
                    out.push(Shape::Rect { r: p, fill: Some(PARTS_BG), stroke: Some((black, BORDER)) });
                    let per_row = (((p[2] - 2.0 * PAD) / CELL).floor() as usize).max(1);
                    for (i, (name, color, n)) in st.parts.iter().enumerate() {
                        let (row, col) = (i / per_row, i % per_row);
                        let (x, y) = (p[0] + PAD + col as f32 * CELL, p[1] + PAD + row as f32 * (CELL + 4.0));
                        out.push(Shape::Pic { r: [x + 1.0, y, CELL - 2.0, CELL - 2.0], pic: Pic::Part(name.clone(), *color) });
                        out.push(Shape::Text { x: x + 1.0, y: y + CELL - 1.5, size: 3.6, bold: true, color: black, text: format!("{n}x") });
                        // Its size, so a 1×12 and a 1×16 brick can't be mixed up.
                        let size = size_label(&desc(name));
                        if !size.is_empty() {
                            out.push(Shape::Text { x: x + 1.0, y: y + CELL + 1.6, size: 2.8, bold: false, color: [70, 70, 70], text: size });
                        }
                    }
                }
                if let Some(c) = b.callout.filter(|_| !slot.hide[2]) {
                    out.push(Shape::Rect { r: c, fill: Some(CALLOUT_BG), stroke: Some((black, BORDER)) });
                    let (j, n) = st.subs[0];
                    out.push(Shape::Pic { r: [c[0] + 2.0, c[1] + 2.0, c[2] - 4.0, c[3] - 4.0], pic: Pic::Sub(j) });
                    if n > 1 || st.subs.len() > 1 {
                        let label = st.subs.iter().map(|(_, n)| format!("{n}x")).collect::<Vec<_>>().join(" ");
                        out.push(Shape::Text { x: c[0] + c[2] - text_width(&label, 6.0) - 2.0, y: c[1] + c[3] - 8.0, size: 6.0, bold: true, color: black, text: label });
                    }
                }
            }
            SlotKind::Step(None) | SlotKind::Free => {}
            SlotKind::Cover => {
                out.push(Shape::Text { x: r[0], y: r[1], size: 11.0, bold: true, color: black, text: title.to_string() });
                let parts = collect_instances(doc, &doc.submodels()[0]).len();
                out.push(Shape::Text { x: r[0], y: r[1] + 14.0, size: 4.5, bold: false, color: black, text: format!("{parts} parts, {} steps", steps.len()) });
                out.push(Shape::Pic { r: [r[0], r[1] + 24.0, r[2], r[3] - 24.0], pic: Pic::Model });
            }
            SlotKind::Bom => {
                let mut all: BTreeMap<(String, u32), usize> = BTreeMap::new();
                for i in collect_instances(doc, &doc.submodels()[0]) {
                    *all.entry((i.name.to_lowercase(), i.color)).or_default() += 1;
                }
                let (cw, ch) = (24.0, 30.0);
                let per_row = ((r[2] / cw).floor() as usize).max(1);
                let rows = ((r[3] / ch).floor() as usize).max(1);
                let room = per_row * rows;
                for (i, ((name, color), n)) in all.iter().enumerate().take(if all.len() > room { room - 1 } else { room }) {
                    let (x, y) = (r[0] + (i % per_row) as f32 * cw, r[1] + (i / per_row) as f32 * ch);
                    out.push(Shape::Pic { r: [x + 2.0, y, cw - 4.0, cw - 6.0], pic: Pic::Part(name.clone(), *color) });
                    out.push(Shape::Text { x: x + 2.0, y: y + cw - 6.0, size: 3.6, bold: true, color: black, text: format!("{n}x") });
                    // Its name and colour, not only a number: what a builder looks for in the box.
                    out.push(Shape::Text { x: x + 9.0, y: y + cw - 5.6, size: 2.2, bold: false, color: [60, 60, 60], text: name.trim_end_matches(".dat").chars().take(12).collect() });
                    let lines = label_lines(&desc(name), 22);
                    for (k, l) in lines.iter().enumerate() {
                        out.push(Shape::Text { x: x + 2.0, y: y + cw - 2.2 + k as f32 * 2.8, size: 2.2, bold: false, color: [40, 40, 40], text: l.clone() });
                    }
                    out.push(Shape::Text { x: x + 2.0, y: y + cw - 2.2 + lines.len() as f32 * 2.8, size: 2.2, bold: false, color: [90, 90, 90], text: names.colours.name(*color).chars().take(22).collect() });
                }
                if all.len() > room {
                    out.push(Shape::Text { x: r[0], y: r[1] + r[3] - 5.0, size: 3.6, bold: false, color: black, text: format!("... and {} more", all.len() - room + 1) });
                }
            }
        }
    }
    for it in &page.items {
        match &it.kind {
            ItemKind::Text { text, size, color, bold } => {
                let h = size / PX_PER_MM;
                for (k, line) in wrap_to(text, it.rect[2], h).iter().enumerate() {
                    out.push(Shape::Text { x: it.rect[0], y: it.rect[1] + k as f32 * h * 1.25, size: h, bold: *bold, color: *color, text: line.clone() });
                }
            }
            ItemKind::Arrow { pts, width, color } => out.push(Shape::Line { pts: pts.clone(), width: width / PX_PER_MM, color: *color, head: true }),
            ItemKind::Image { path } => out.push(Shape::Pic { r: it.rect, pic: Pic::File(path.clone()) }),
            ItemKind::SizeGuide { label, len, thick, shape, holes, color, .. } => size_guide_shapes(it.rect, label, *len, *thick, *shape, *holes, *color, &mut out),
            ItemKind::Flip => {
                // A model turning over: three quarters of a circle with an arrowhead.
                let r = it.rect;
                let (c, rad) = ([r[0] + r[2] / 2.0, r[1] + r[3] / 2.0], r[2].min(r[3]) * 0.38);
                let pts: Vec<[f32; 2]> = (0..=20).map(|k| {
                    let a = (200.0 + 13.0 * k as f32).to_radians();
                    [c[0] + rad * a.cos(), c[1] + rad * a.sin()]
                }).collect();
                out.push(Shape::Line { pts, width: (rad * 0.18).max(0.6), color: black, head: true });
            }
            ItemKind::ColorGuide { colours } => {
                let r = it.rect;
                out.push(Shape::Rect { r, fill: Some([255, 255, 255]), stroke: Some((black, 0.4)) });
                let per_col = (((r[3] - 3.0) / 6.0).floor() as usize).max(1);
                for (k, (c, name)) in colours.iter().enumerate() {
                    let (col, row) = (k / per_col, k % per_col);
                    let (x, y) = (r[0] + 2.0 + col as f32 * 36.0, r[1] + 2.0 + row as f32 * 6.0);
                    out.push(Shape::Rect { r: [x, y, 4.5, 4.5], fill: Some(*c), stroke: Some(([90, 90, 90], 0.2)) });
                    out.push(Shape::Text { x: x + 6.0, y: y + 0.6, size: 3.2, bold: false, color: black, text: name.chars().take(18).collect() });
                }
            }
        }
    }
    let label = format!("{} / {count}", index + 1);
    out.push(Shape::Text { x: setup.w - setup.margins[2] - text_width(&label, 3.2), y: setup.h - setup.margins[3] / 2.0 - 1.6, size: 3.2, bold: false, color: [90, 90, 90], text: label });
    out
}

/// Instances shown by a picture.
pub fn pic_instances(pic: &Pic, doc: &Document, steps: &[FlatStep]) -> Vec<Instance> {
    let subs = doc.submodels();
    match pic {
        Pic::Step(k, _) => {
            let st = &steps[*k];
            collect_instances(doc, &subs[st.model]).into_iter().filter(|i| i.step <= st.step).collect()
        }
        Pic::Sub(j) => collect_instances(doc, &subs[*j]),
        Pic::Model => collect_instances(doc, &subs[0]),
        Pic::Part(name, color) => vec![Instance { line: 0, step: 0, m: glam::Mat4::IDENTITY, color: *color, name: name.clone(), glow: None, glue: None }],
        Pic::File(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn text_boxes_wrap_to_their_width() {
        let one = wrap_to("Turn back. Leave 1 stud free at the back end.", 0.0, 7.0);
        assert_eq!(one.len(), 1);
        let many = wrap_to("Turn back. Leave 1 stud free at the back end.", 60.0, 7.0);
        assert!(many.len() > 1 && many.iter().all(|l| text_width(l, 7.0) <= 60.0 || !l.contains(' ')));
        assert_eq!(wrap_to("a
b", 100.0, 7.0), vec!["a", "b"]);
    }

    #[test]
    fn part_labels_wrap_and_drop_family_prefixes() {
        assert_eq!(label_lines("Electric Power Functions 2.0 Medium Motor", 22), vec!["Medium Motor"]);
        assert_eq!(label_lines("Technic Gear 20 Tooth Double Bevel", 22), vec!["Technic Gear 20 Tooth", "Double Bevel"]);
        let l = label_lines("Wheel Rim 14 x 18 with Holes on Both Sides and More Words Here", 22);
        assert_eq!(l.len(), 2);
        assert!(l.iter().all(|x| x.chars().count() <= 22) && l[1].ends_with('…'));
    }

    #[test]
    fn size_labels_come_from_part_names() {
        assert_eq!(size_label("Technic Brick  1 x 16 with Holes"), "1×16");
        assert_eq!(size_label("Plate  2 x  4"), "2×4");
        assert_eq!(size_label("Windscreen  2 x  4 x  2"), "2×4×2");
        assert_eq!(size_label("Technic Axle 10"), "10");
        assert_eq!(size_label("Technic Gear 20 Tooth Bevel"), "");
    }

    use super::*;

    #[test]
    fn studio_camera_and_component_switches_are_read() {
        let step = |sp: &str, extra: &str| format!(r#"<Instruction><Pages><Page template="OneByOne"><Slot><Step SerializedIndex="0" {extra}>{sp}</Step></Slot></Page></Pages></Instruction>"#);
        let slot0 = |x: String| Ins { doc: Some(Doc::parse(&x).unwrap()), ..Default::default() }.pages(1).remove(0).slots.remove(0);
        // Studio's default camera (pitch -30, yaw 45): BrickCraft yaw 135, tilt 30.
        let d = slot0(step(r#"<StepPreview cameraAngle="-0.5235988 0.7853982" modelAngle="0 0 0" />"#, "")).view.unwrap();
        assert!((d.yaw - 135.0).abs() < 0.1 && (d.pitch - 30.0).abs() < 0.1);
        // A quarter turn (either spelling of the names) adds to the yaw.
        let t = slot0(step(r#"<StepPreview DefaultCameraControlInfo_cameraAngle="-0.5235988 0.7853982" DefaultCameraControlInfo_modelAngle="0 1.570797 0" />"#, ""));
        assert!((t.view.unwrap().yaw - 225.0).abs() < 0.1);
        // No camera in the file: BrickCraft's own default.
        assert_eq!(slot0(step("", "")).view, None);
        // Switches: only an explicit False hides.
        let h = slot0(step("", r#"IsVisibleStepNumber="False" IsVisiblePartsList="True""#));
        assert_eq!(h.hide, [true, false, false]);
        let fs = FlatStep { model: 0, step: 0, parts: vec![("3001.dat".into(), 4, 1)], subs: vec![] };
        let shown = Slot { hide: [false; 3], ..h.clone() };
        assert!(step_boxes(&h, &fs).parts.unwrap()[0] < step_boxes(&shown, &fs).parts.unwrap()[0], "parts box takes the number's corner");
        let mut ins = Ins { doc: Some(Doc::parse(&step("", "")).unwrap()), ..Default::default() };
        ins.set_step_component(1, 0, 0, "parts", false).unwrap();
        assert_eq!(ins.pages(1)[0].slots[0].hide, [false, true, false]);
    }

    #[test]
    fn studio_layout_reads_templates_steps_and_items() {
        let x = r#"<Instruction><GlobalSetting><PageSetup><PaperType>A4</PaperType><LengthUnit>Pixels</LengthUnit><IsPortrait>False</IsPortrait><Margins>40 40 40 40</Margins></PageSetup></GlobalSetting><Pages><Page template="OneByTwo" resizeBars="True -1 -1 0.25"><Slot><Step SerializedIndex="0" RectOffset="0 0 0 0" /></Slot><Slot><Step SerializedIndex="1" /><Text GUID="t1" Rect="0 0 40 10" TextValue="Hello%20there" FontSize="20" FontColor="0 0 0" /><Arrow GUID="a1" PointList="0 0 96 0" Thickness="2" Color="0 0 0" /></Slot></Page><Page template="OneByOne"><Slot><BOM id="1" /></Slot></Page></Pages></Instruction>"#;
        let ins = Ins { doc: Some(Doc::parse(x).unwrap()), ..Default::default() };
        let s = ins.setup();
        assert_eq!((s.w, s.h), (297.0, 210.0));
        let pages = ins.pages(3);
        assert_eq!(pages.len(), 3, "two pages from the file and one made for step 3");
        assert_eq!(pages[0].slots[0].kind, SlotKind::Step(Some(0)));
        assert!((pages[0].slots[0].rect[2] - s.content()[2] * 0.25).abs() < 0.01, "the resize bar sets the column split");
        assert_eq!(pages[1].slots[0].kind, SlotKind::Bom);
        assert!(pages[2].generated);
        let ItemKind::Text { text, .. } = &pages[0].items[0].kind else { panic!() };
        assert_eq!(text, "Hello there");
        let ItemKind::Arrow { pts, .. } = &pages[0].items[1].kind else { panic!() };
        assert!((pts[1][0] - pts[0][0] - 25.4).abs() < 0.01, "96 px = 25.4 mm");
    }

    #[test]
    fn edits_reflow_steps_and_write_back() {
        let mut ins = Ins::default();
        assert_eq!(ins.pages(4).len(), 6, "cover, parts list, four steps");
        ins.set_template(4, 2, "TwoByTwo").unwrap();
        let pages = ins.pages(4);
        assert_eq!(pages[2].slots.iter().filter(|s| matches!(s.kind, SlotKind::Step(Some(_)))).count(), 4, "all four steps now on page 3");
        assert_eq!(pages.len(), 3, "the emptied step pages go: cover, parts list, the four steps");
        ins.add_page(4, 3, "OneByOne").unwrap();
        assert_eq!(ins.pages(4).len(), 4, "a page added empty stays");
        ins.undo();
        let id = ins.add_item(4, 2, ItemKind::Text { text: "Build me".into(), size: 20.0, color: [0, 0, 0], bold: true }, [50.0, 40.0, 60.0, 12.0]).unwrap();
        ins.set_box(4, 2, 0, "picture", [20.0, 30.0, 100.0, 60.0]).unwrap();
        let written = ins.entries()[0].1.clone();
        let back = Ins { doc: Some(Doc::parse(std::str::from_utf8(&written).unwrap()).unwrap()), ..Default::default() };
        let p = back.pages(4);
        let item = p[2].items.iter().find(|i| i.id == id).unwrap();
        assert!((item.rect[0] - 50.0).abs() < 0.01 && (item.rect[1] - 40.0).abs() < 0.01, "{:?}", item.rect);
        assert_eq!(p[2].slots[0].boxes.picture, Some([20.0, 30.0, 100.0, 60.0]));
        assert!(String::from_utf8_lossy(&written).contains("TextValue=\"Build%20me\""));
        ins.undo();
        ins.undo();
        ins.undo();
        assert_eq!(ins.pages(4).len(), 6);
    }

    #[test]
    fn submodel_steps_come_before_the_step_that_places_them() {
        let mpd = "0 FILE main.ldr\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n0 STEP\n1 1 0 -24 0 1 0 0 0 1 0 0 0 1 sub.ldr\n0 STEP\n0 NOFILE\n0 FILE sub.ldr\n1 14 0 0 0 1 0 0 0 1 0 0 0 1 3003.dat\n0 STEP\n1 14 0 -24 0 1 0 0 0 1 0 0 0 1 3003.dat\n0 NOFILE\n";
        let doc = Document::parse(mpd.as_bytes());
        let f = flat_steps(&doc);
        let order: Vec<(usize, usize)> = f.iter().map(|s| (s.model, s.step)).collect();
        assert_eq!(order, vec![(0, 0), (1, 0), (1, 1), (0, 1)]);
        assert_eq!(f[3].subs, vec![(1, 1)]);
    }
}
