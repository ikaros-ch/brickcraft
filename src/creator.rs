//! Brick Creator: the part-making workspace, laid out and behaving like BrickLink's
//! PartDesigner: a welcome screen, Shape and
//! Connectivity modes, the Select / Element / Brick / Stud / Bottom / Acc. / Hole / Eraser /
//! Decal tool column with a sub-toolbar per tool, drawing by dragging on a grid, an editable
//! size in the status bar, its own .part files, and Export to Studio.
//!
//! Every element is written as LDraw with the usual stud, tube, pin and axle primitives, so a
//! made part gets its snap points from its own geometry like any other part.

use crate::lamp::{Faces, Lamp};
use crate::ldraw::*;
use crate::render::{self, Camera, Gpu, Look};
use crate::{App, Mode};
use eframe::egui::{self, Color32, Key, KeyboardShortcut, Modifiers, Pos2, Rect, Sense, Vec2 as EVec2};
use glam::{Mat4, Vec2, Vec3};
use std::collections::HashMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};

/// Wall and top thickness of drawn bodies (PartDesigner's _bodyGeo.part: SHELL 4 4 4 4 . 4).
pub const WALL: f32 = 4.0;
/// Segments in a round hole (16 puts the square cell's corners on sample angles).
const SEG: usize = 16;
const ACCENT: Color32 = Color32::from_rgb(58, 136, 238);

// ---------------------------------------------------------------- tool options

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PdMode {
    Shape,
    Conn,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Element,
    Brick,
    Stud,
    Bottom,
    Acc,
    Hole,
    Eraser,
    Decal,
    Light,
}

impl Tool {
    /// PartDesigner's tool column order (ToolSubModeT), Shape mode, then BrickCraft's own.
    pub const SHAPE: [Tool; 10] = [Tool::Select, Tool::Element, Tool::Brick, Tool::Stud, Tool::Bottom, Tool::Acc, Tool::Hole, Tool::Eraser, Tool::Decal, Tool::Light];
    pub const CONN: [Tool; 5] = [Tool::Select, Tool::Stud, Tool::Bottom, Tool::Acc, Tool::Hole];
    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => "Select",
            Tool::Element => "Element",
            Tool::Brick => "Brick",
            Tool::Stud => "Stud",
            Tool::Bottom => "Bottom",
            Tool::Acc => "Acc.",
            Tool::Hole => "Hole",
            Tool::Eraser => "Eraser",
            Tool::Decal => "Decal",
            Tool::Light => "Light spot",
        }
    }
    fn icon(self, conn: bool) -> &'static str {
        match (self, conn) {
            (Tool::Select, _) => "tool-select",
            (Tool::Element, _) => "tool-element",
            (Tool::Brick, _) => "tool-brick",
            (Tool::Stud, false) => "tool-stud",
            (Tool::Stud, true) => "tool-stud-conn",
            (Tool::Bottom, false) => "tool-bottom",
            (Tool::Bottom, true) => "tool-bottom-conn",
            (Tool::Acc, false) => "tool-acc",
            (Tool::Acc, true) => "tool-acc-conn",
            (Tool::Hole, false) => "tool-hole",
            (Tool::Hole, true) => "tool-hole-conn",
            (Tool::Eraser, _) => "tool-eraser",
            (Tool::Decal, _) => "tool-decal",
            (Tool::Light, _) => "tool-light",
        }
    }
    fn hint(self) -> &'static str {
        match self {
            Tool::Select => "Select and move components (V)",
            Tool::Element => "Select studs, bottoms or accessories inside components",
            Tool::Brick => "Draw bricks, plates and tiles (M)",
            Tool::Stud => "Draw studs (O)",
            Tool::Bottom => "Draw bottom tubes, posts and teeth",
            Tool::Acc => "Draw accessories: axles, clips, handles, pins",
            Tool::Hole => "Cut holes: click for a wall-thickness hole, drag for a through-hole (H)",
            Tool::Eraser => "Erase shapes or outlines",
            Tool::Decal => "Put a picture on a face (choose it in the bar above)",
            Tool::Light => "Make a spot of the part light up, like an LED",
        }
    }
}

macro_rules! option_enum {
    ($name:ident { $($v:ident => ($label:expr, $icon:expr, $hint:expr)),* $(,)? }) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum $name { $($v),* }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$v),*];
            pub fn label(self) -> &'static str { match self { $($name::$v => $label),* } }
            pub fn icon(self) -> &'static str { match self { $($name::$v => $icon),* } }
            pub fn hint(self) -> &'static str { match self { $($name::$v => $hint),* } }
            pub fn token(self) -> String { format!("{:?}", self).to_lowercase() }
            pub fn from_token(t: &str) -> Option<$name> { Self::ALL.iter().copied().find(|v| v.token() == t) }
        }
    };
}

// Names, icons and hints from PartDesigner's tool managers (DrawBrickManager, DrawEtcManager,
// DrawBottomManager, PunchManager, EraseBrickManager constructors).
option_enum!(BrickType {
    Brick => ("Brick", "br-brick", "Drag to draw bricks"),
    Plate => ("Plate", "br-plate", "Drag to draw plates"),
    Tile => ("Tile with groove", "br-tile", "Drag to draw tiles"),
});
option_enum!(StudType {
    Regular => ("Stud", "stud-regular", "Drag to draw regular studs"),
    Hollow => ("Stud Hollow", "stud-hollow", "Drag to draw hollow studs"),
});
option_enum!(BottomType {
    Tube => ("Tube", "bot-tube", "Drag to draw bottom tubes"),
    Post => ("Post", "bot-post", "Drag to draw bottom posts"),
    Tooth => ("Tooth", "bot-tooth", "Drag to draw tooth bottoms"),
    Empty => ("Base", "bot-empty", "Drag to draw empty bottom connectivity"),
    Solid => ("Solid", "bot-empty", "A solid part, closed underneath with no tubes (for 3D printing: holes become real bores)"),
});
option_enum!(AccType {
    Axle => ("Axle", "acc-axle", "Drag to draw axles"),
    Clip => ("Clip Horizontal", "acc-clip", "Drag to draw horizontal clips"),
    Handle => ("Handle", "acc-handle", "Drag to draw handles"),
    Pin => ("Pin", "acc-pin", "Drag to draw technic pins"),
});
option_enum!(HoleType {
    Axle => ("Axle", "hole-axle", "Drag to cut axle hole"),
    AxleX => ("Axle X", "hole-axle-x", "Drag to cut axle X hole"),
    TechPin => ("Technic Pin", "hole-tech-pin", "Drag to cut technic pin hole"),
    Bar => ("Bar", "hole-bar", "Drag to cut bar hole"),
    Pin => ("Pin", "hole-pin", "Drag to cut accessory pin hole"),
    Round => ("Round Hole", "hole-tech-pin-wo-end", "Drag to cut round hole"),
});
option_enum!(EraseMode {
    Shape => ("Shape", "era-shape", "Erase shapes"),
    Line => ("Line", "era-outline", "Erase outlines"),
    Texture => ("Texture", "era-texture", "Erase texture"),
});
option_enum!(CutMode {
    Fill => ("Filling walls", "", "The cut faces get walls"),
    Subtract => ("Subtracting", "", "Remove what the eraser touches"),
    Clip => ("Clipping", "", "Keep only what the eraser touches"),
});
option_enum!(ElemFilter {
    Stud => ("Stud", "elm-stud", "Select studs only"),
    Bottom => ("Bottoms", "elm-bottom", "Select bottom components only"),
    Acc => ("Acc.", "elm-acc", "Select accessories only"),
});
option_enum!(Grid {
    Coarse => ("Coarse", "sel-grid-coarse", "Coarse grid: 1 stud x 1 brick"),
    Medium => ("Medium", "sel-grid-medium", "Medium grid: half a stud x 1 plate"),
    Fine => ("Fine", "sel-grid-fine", "Fine grid: 1 LDraw unit"),
});
option_enum!(Csg {
    Union => ("Union", "sel-union", "Click to unite"),
    Subtract => ("Subtract", "sel-subtract", "Click to subtract second selected object from first"),
    Intersect => ("Intersect", "sel-intersect", "Click to intersect"),
    Difference => ("Difference", "sel-difference", "Click to exclude"),
});
option_enum!(LengthUnit {
    Stud => ("Stud", "", "1 stud = 20 LDU"),
    Ldu => ("LDU", "", "LDraw units"),
    Mm => ("mm", "", "1 LDU = 0.4 mm"),
    Inches => ("in", "", "inches"),
});

impl BrickType {
    /// Template height (PartDesigner _drawBrick / _drawPlate / _drawTile): brick 24, plate and tile 8.
    pub fn height(self) -> f32 {
        if self == BrickType::Brick { 24.0 } else { 8.0 }
    }
}
impl StudType {
    fn prim(self) -> &'static str {
        if self == StudType::Hollow { "stud2.dat" } else { "stud.dat" }
    }
}
impl HoleType {
    /// Bore radius from PartDesigner's hole templates (primitives/punch): Technic pin core,
    /// round hole and axle 6, bar 4, accessory pin 2.
    pub fn radius(self) -> f32 {
        match self {
            HoleType::Bar => 4.0,
            HoleType::Pin => 2.0,
            _ => 6.0,
        }
    }
    /// Length a hole gets from one click: the template's own (24, Technic pin 24.2).
    pub fn template_depth(self) -> f32 {
        if self == HoleType::TechPin { 24.2 } else { 24.0 }
    }
    /// Shortest hole when dragging (PunchManager::SetMinLength: 0.2 plus the template's SHELL
    /// rims, at least 1).
    pub fn min_depth(self) -> f32 {
        if self == HoleType::TechPin { 0.2 + 2.0 * 2.11 } else { 1.0 }
    }
}

/// Technic pin holes are counterbored: radius 8, 2.1 deep at each end (_tech_pin_punch.part).
pub const RIM_RADIUS: f32 = 8.0;
pub const RIM_DEPTH: f32 = 2.1;
impl Grid {
    /// Extenstions::UnitValue(GridType): Coarse (20,24,20), Medium (10,8,10), Fine (1,1,1).
    pub fn unit(self) -> Vec3 {
        match self {
            Grid::Coarse => Vec3::new(20.0, 24.0, 20.0),
            Grid::Medium => Vec3::new(10.0, 8.0, 10.0),
            Grid::Fine => Vec3::ONE,
        }
    }
}
impl LengthUnit {
    pub fn per_ldu(self) -> f32 {
        match self {
            LengthUnit::Stud => 1.0 / 20.0,
            LengthUnit::Ldu => 1.0,
            LengthUnit::Mm => 0.4,
            LengthUnit::Inches => 0.4 / 25.4,
        }
    }
}

// ---------------------------------------------------------------- elements

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConnMark {
    Stud(StudType),
    Bottom(BottomType),
    Acc(AccType),
    Hole(HoleType),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A drawn brick, plate or tile: hollow body with studs on top and bottoms inside.
    Body { ty: BrickType, studs: Option<StudType>, bottom: Option<BottomType> },
    Studs(StudType),
    Bottom(BottomType),
    Acc(AccType),
    /// Cuts every body it passes through.
    Hole(HoleType),
    /// Connectivity only (Connectivity mode): just the connection primitive.
    Conn(ConnMark),
    /// A library or PartDesigner part, or an imported mesh, placed with `m`.
    Import(String),
    /// A picture on a face (`dir` points out of the face): drawn as small squares in the
    /// picture's own colours (LDraw direct colours), so every LDraw program shows it.
    Decal(Png),
    /// A spot that lights up (lamp.rs): a patch in the element's box, or those faces of the components
    /// there. The element's colour is the light's, as a direct colour.
    Lamp { faces: Faces, strength: f32, on: bool, name: String },
    /// A connection with no shape, kept from an optimised part: a `!BC_CONN` kind (Edge,
    /// EdgeSlot...) at the component's middle, pointing along `dir`.
    Mark(String),
}

/// PNG bytes (a decal's picture).
#[derive(Clone, PartialEq)]
pub struct Png(pub std::sync::Arc<Vec<u8>>);

impl std::fmt::Debug for Png {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Png({} bytes)", self.0.len())
    }
}

/// Largest number of squares across a decal (its longer side).
pub const DECAL_CELLS: u32 = 48;

/// A decal as LDraw quads: the picture shrunk to at most DECAL_CELLS squares across, equal
/// neighbours in a row merged, see-through pixels left out.
pub fn decal_text(s: &mut String, e: &Elem, png: &Png) {
    let Ok(img) = image::load_from_memory(&png.0) else { return };
    let img = img.into_rgba8();
    let (w0, h0) = (img.width().max(1) as f32, img.height().max(1) as f32);
    let k = (DECAL_CELLS as f32 / w0.max(h0)).min(1.0);
    let (nx, ny) = (((w0 * k).round() as u32).max(1), ((h0 * k).round() as u32).max(1));
    let small = image::imageops::resize(&img, nx, ny, image::imageops::FilterType::Triangle);
    let n = e.dir.normalize_or_zero();
    let f = -n;
    let up = if n.y.abs() > 0.5 { Vec3::Z } else { Vec3::NEG_Y };
    let right = f.cross(up);
    let down = -up;
    let size = e.size();
    let extent = |v: Vec3| (v.x.abs() * size.x + v.y.abs() * size.y + v.z.abs() * size.z).max(0.1);
    let (w, h) = (extent(right), extent(down));
    let c = e.center() + n * 0.05;
    let at = |u: f32, v: f32| c + right * (u - 0.5) * w + down * (v - 0.5) * h;
    for y in 0..ny {
        let mut x = 0;
        while x < nx {
            let p = small.get_pixel(x, y);
            if p[3] < 128 {
                x += 1;
                continue;
            }
            let rgb = [p[0], p[1], p[2]];
            let mut x1 = x + 1;
            while x1 < nx && { let q = small.get_pixel(x1, y); q[3] >= 128 && [q[0], q[1], q[2]] == rgb } {
                x1 += 1;
            }
            let (u0, u1, v0, v1) = (x as f32 / nx as f32, x1 as f32 / nx as f32, y as f32 / ny as f32, (y + 1) as f32 / ny as f32);
            let col = format!("0x2{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
            let q = [at(u0, v0), at(u1, v0), at(u1, v1), at(u0, v1)];
            s.push_str(&format!("4 {col} {} {} {} {}\n", n3(q[0]), n3(q[1]), n3(q[2]), n3(q[3])));
            x = x1;
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Elem {
    pub kind: Kind,
    pub min: Vec3,
    pub max: Vec3,
    /// Accessories stick out along it, holes run inward along it (axis-aligned unit vector).
    pub dir: Vec3,
    pub color: u32,
    pub m: Mat4,
    pub outline: bool,
}

impl Elem {
    pub fn new(kind: Kind, min: Vec3, max: Vec3, color: u32) -> Elem {
        Elem { kind, min: min.min(max), max: min.max(max), dir: Vec3::NEG_Y, color, m: Mat4::IDENTITY, outline: true }
    }
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }
    /// The light it is.
    pub fn lamp(&self) -> Option<Lamp> {
        let Kind::Lamp { faces, strength, on, name } = &self.kind else { return None };
        let [_, r, g, b] = self.color.to_be_bytes();
        Some(Lamp { faces: *faces, area: Some((self.min, self.max)), color: [r, g, b], strength: *strength, on: *on, name: name.clone() })
    }
    /// Makes it that light, where it is.
    pub fn set_lamp(&mut self, l: Lamp) {
        let [r, g, b] = l.color;
        self.color = u32::from_be_bytes([2, r, g, b]);
        self.kind = Kind::Lamp { faces: l.faces, strength: l.strength, on: l.on, name: l.name };
    }
    pub fn is_conn(&self) -> bool {
        matches!(self.kind, Kind::Conn(_))
    }
    pub fn translate(&mut self, d: Vec3) {
        self.min += d;
        self.max += d;
        self.m = Mat4::from_translation(d) * self.m;
    }
    pub fn label(&self) -> String {
        match &self.kind {
            Kind::Body { ty, .. } => crate::i18n::t(ty.label()).to_string(),
            Kind::Studs(t) => crate::i18n::t(t.label()).to_string(),
            Kind::Bottom(t) => crate::i18n::t(t.label()).to_string(),
            Kind::Acc(t) => crate::i18n::t(t.label()).to_string(),
            Kind::Hole(t) => format!("{} hole", crate::i18n::t(t.label())),
            Kind::Conn(c) => format!("{c:?} connectivity"),
            Kind::Import(n) => n.clone(),
            Kind::Decal(_) => "Decal".into(),
            Kind::Lamp { name, .. } => format!("{} ({name})", crate::i18n::t("Light spot")),
            Kind::Mark(k) => format!("{} connection", k.split(':').next().unwrap_or(k)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Piece {
    Whole,
    Studs,
    Bottom,
}

/// A round hole: centre, axis (0 x, 1 y, 2 z), radius and the span it covers on its axis.
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    pub c: Vec3,
    pub ax: usize,
    pub r: f32,
    pub lo: f32,
    pub hi: f32,
    /// A counterbore ends at this axis position on a bore of this radius (a flat ring).
    pub step: Option<(f32, f32)>,
    /// Not a hole: the underside of a brick, plate or tile at height `c.y`, covering
    /// x0..x1, z0..z1. Studs under it are left out (they would poke into it).
    pub cover: Option<[f32; 4]>,
    /// With `cover`: the whole body's box (a hole is open where it reaches its surface).
    pub body: Option<(Vec3, Vec3)>,
}

fn axis_of(v: Vec3) -> usize {
    let a = v.abs();
    if a.x >= a.y && a.x >= a.z {
        0
    } else if a.y >= a.z {
        1
    } else {
        2
    }
}

fn unit(ax: usize) -> Vec3 {
    [Vec3::X, Vec3::Y, Vec3::Z][ax]
}

fn hollow(size: Vec3) -> bool {
    size.x > 2.0 * WALL + 1.0 && size.z > 2.0 * WALL + 1.0 && size.y > WALL + 1.0
}

pub fn cuts_of(elems: &[Elem]) -> Vec<Cut> {
    elems
        .iter()
        .filter_map(|e| match e.kind {
            Kind::Hole(t) => {
                let ax = axis_of(e.dir);
                let (c, lo, hi) = (e.center(), e.min[ax], e.max[ax]);
                let mut v = vec![Cut { c, ax, r: t.radius(), lo, hi, step: None, cover: None, body: None }];
                if t == HoleType::TechPin && hi - lo > 2.0 * RIM_DEPTH + 0.1 {
                    v.push(Cut { c, ax, r: RIM_RADIUS, lo, hi: lo + RIM_DEPTH, step: Some((lo + RIM_DEPTH, t.radius())), cover: None, body: None });
                    v.push(Cut { c, ax, r: RIM_RADIUS, lo: hi - RIM_DEPTH, hi, step: Some((hi - RIM_DEPTH, t.radius())), cover: None, body: None });
                }
                Some(v)
            }
            // A body's underside covers the studs it sits on. Its span is kept far off the axis
            // so no face or bore reads it as a hole.
            Kind::Body { .. } => Some(vec![Cut { c: Vec3::new(0.0, e.max.y, 0.0), ax: 1, r: 0.0, lo: -1e6, hi: -1e6 + 1.0, step: None, cover: Some([e.min.x, e.max.x, e.min.z, e.max.z]), body: Some((e.min, e.max)) }]),
            _ => None,
        })
        .flatten()
        .collect()
}

// ---------------------------------------------------------------- LDraw writing

fn n3(p: Vec3) -> String {
    format!("{} {} {}", fmt_num(p.x), fmt_num(p.y), fmt_num(p.z))
}
fn quad(s: &mut String, p: [Vec3; 4]) {
    let _ = writeln!(s, "4 16 {} {} {} {}", n3(p[0]), n3(p[1]), n3(p[2]), n3(p[3]));
}
fn tri(s: &mut String, p: [Vec3; 3]) {
    let _ = writeln!(s, "3 16 {} {} {}", n3(p[0]), n3(p[1]), n3(p[2]));
}
fn edge(s: &mut String, a: Vec3, b: Vec3) {
    let _ = writeln!(s, "2 24 {} {}", n3(a), n3(b));
}
/// A sub-file reference whose local X, Y and Z axes land on `cx`, `cy`, `cz`.
fn sub(s: &mut String, pos: Vec3, cx: Vec3, cy: Vec3, cz: Vec3, name: &str) {
    let _ = writeln!(
        s,
        "1 16 {} {} {} {} {} {} {} {} {} {} {}",
        n3(pos),
        fmt_num(cx.x),
        fmt_num(cy.x),
        fmt_num(cz.x),
        fmt_num(cx.y),
        fmt_num(cy.y),
        fmt_num(cz.y),
        fmt_num(cx.z),
        fmt_num(cy.z),
        fmt_num(cz.z),
        name
    );
}
fn box_edges(s: &mut String, a: Vec3, b: Vec3) {
    let c = Vec3::new;
    for (p, q) in [
        (c(a.x, a.y, a.z), c(b.x, a.y, a.z)),
        (c(b.x, a.y, a.z), c(b.x, a.y, b.z)),
        (c(b.x, a.y, b.z), c(a.x, a.y, b.z)),
        (c(a.x, a.y, b.z), c(a.x, a.y, a.z)),
        (c(a.x, b.y, a.z), c(b.x, b.y, a.z)),
        (c(b.x, b.y, a.z), c(b.x, b.y, b.z)),
        (c(b.x, b.y, b.z), c(a.x, b.y, b.z)),
        (c(a.x, b.y, b.z), c(a.x, b.y, a.z)),
        (c(a.x, a.y, a.z), c(a.x, b.y, a.z)),
        (c(b.x, a.y, a.z), c(b.x, b.y, a.z)),
        (c(b.x, a.y, b.z), c(b.x, b.y, b.z)),
        (c(a.x, a.y, b.z), c(a.x, b.y, b.z)),
    ] {
        edge(s, p, q);
    }
}

fn ang(i: usize) -> f32 {
    i as f32 / SEG as f32 * std::f32::consts::TAU
}

fn ring_pt(c: Vec3, ax: usize, at: f32, r: f32, a: f32) -> Vec3 {
    let (ua, va) = ((ax + 1) % 3, (ax + 2) % 3);
    let mut p = c;
    p[ax] = at;
    p[ua] = c[ua] + r * a.cos();
    p[va] = c[va] + r * a.sin();
    p
}

/// A flat rectangle (the box `lo..hi`, flat on axis `ax`) with the round holes that pierce it
/// cut out: each hole sits in a square cell filled around the circle, the rest is quads.
pub fn face(s: &mut String, ax: usize, lo: Vec3, hi: Vec3, cuts: &[Cut], outline: bool) {
    let (ua, va) = ((ax + 1) % 3, (ax + 2) % 3);
    let at = lo[ax];
    let pt = |u: f32, v: f32| {
        let mut p = Vec3::ZERO;
        p[ax] = at;
        p[ua] = u;
        p[va] = v;
        p
    };
    let (u0, u1, v0, v1) = (lo[ua], hi[ua], lo[va], hi[va]);
    if u1 - u0 < 0.01 || v1 - v0 < 0.01 {
        return;
    }
    // (centre u, centre v, radius, cell half-size)
    let holes: Vec<(f32, f32, f32, f32)> = cuts
        .iter()
        .filter(|c| c.ax == ax && c.lo <= at + 0.01 && c.hi >= at - 0.01)
        .filter_map(|c| {
            let (cu, cv) = (c.c[ua], c.c[va]);
            let h = (c.r + 2.0).min(cu - u0).min(u1 - cu).min(cv - v0).min(v1 - cv);
            (h > c.r + 0.05).then_some((cu, cv, c.r, h))
        })
        .collect();
    // A counterbore and its bore pierce the same face: only the wider one shows there.
    let mut holes = holes;
    holes.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mut kept: Vec<(f32, f32, f32, f32)> = Vec::new();
    for h in holes {
        if !kept.iter().any(|k| (k.0 - h.0).abs() < 0.01 && (k.1 - h.1).abs() < 0.01) {
            kept.push(h);
        }
    }
    let holes = kept;
    let mut us = vec![u0, u1];
    let mut vs = vec![v0, v1];
    for &(cu, cv, _, h) in &holes {
        us.extend([cu - h, cu + h]);
        vs.extend([cv - h, cv + h]);
    }
    for l in [&mut us, &mut vs] {
        l.sort_by(|a, b| a.total_cmp(b));
        l.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    }
    for wu in us.windows(2) {
        for wv in vs.windows(2) {
            let (cu, cv) = ((wu[0] + wu[1]) * 0.5, (wv[0] + wv[1]) * 0.5);
            let inside = holes.iter().any(|&(hu, hv, _, h)| (cu - hu).abs() < h - 0.005 && (cv - hv).abs() < h - 0.005);
            if !inside {
                quad(s, [pt(wu[0], wv[0]), pt(wu[1], wv[0]), pt(wu[1], wv[1]), pt(wu[0], wv[1])]);
            }
        }
    }
    for &(cu, cv, r, h) in &holes {
        let c = pt(cu, cv);
        let sq = |a: f32| ring_pt(c, ax, at, h / a.cos().abs().max(a.sin().abs()), a);
        for i in 0..SEG {
            let (a0, a1) = (ang(i), ang(i + 1));
            quad(s, [ring_pt(c, ax, at, r, a0), ring_pt(c, ax, at, r, a1), sq(a1), sq(a0)]);
            if outline {
                edge(s, ring_pt(c, ax, at, r, a0), ring_pt(c, ax, at, r, a1));
            }
        }
    }
}

fn pipe(s: &mut String, c: Vec3, ax: usize, r: f32, from: f32, to: f32) {
    for i in 0..SEG {
        let (a0, a1) = (ang(i), ang(i + 1));
        quad(s, [ring_pt(c, ax, from, r, a0), ring_pt(c, ax, from, r, a1), ring_pt(c, ax, to, r, a1), ring_pt(c, ax, to, r, a0)]);
    }
}

fn disc(s: &mut String, c: Vec3, ax: usize, r: f32, at: f32) {
    let mut m = c;
    m[ax] = at;
    for i in 0..SEG {
        tri(s, [m, ring_pt(c, ax, at, r, ang(i)), ring_pt(c, ax, at, r, ang(i + 1))]);
    }
}

fn annulus(s: &mut String, c: Vec3, ax: usize, r0: f32, r1: f32, at: f32) {
    for i in 0..SEG {
        let (a0, a1) = (ang(i), ang(i + 1));
        quad(s, [ring_pt(c, ax, at, r0, a0), ring_pt(c, ax, at, r0, a1), ring_pt(c, ax, at, r1, a1), ring_pt(c, ax, at, r1, a0)]);
    }
}

/// The body of a drawn brick: hollow (4 LDU walls and top, open underneath) when it is big
/// enough, solid otherwise; holes cut through its faces and lined with a tube.
pub fn body_shell(s: &mut String, mn: Vec3, mx: Vec3, cuts: &[Cut], outline: bool) {
    body_shell_as(s, mn, mx, cuts, outline, false);
}

/// `body_shell`, or a solid block closed underneath (`solid`: holes are bores through solid).
pub fn body_shell_as(s: &mut String, mn: Vec3, mx: Vec3, cuts: &[Cut], outline: bool, solid: bool) {
    let hol = !solid && hollow(mx - mn);
    let v = Vec3::new;
    face(s, 1, v(mn.x, mn.y, mn.z), v(mx.x, mn.y, mx.z), cuts, outline);
    face(s, 0, v(mn.x, mn.y, mn.z), v(mn.x, mx.y, mx.z), cuts, outline);
    face(s, 0, v(mx.x, mn.y, mn.z), v(mx.x, mx.y, mx.z), cuts, outline);
    face(s, 2, v(mn.x, mn.y, mn.z), v(mx.x, mx.y, mn.z), cuts, outline);
    face(s, 2, v(mn.x, mn.y, mx.z), v(mx.x, mx.y, mx.z), cuts, outline);
    let (i0, i1) = (v(mn.x + WALL, mn.y + WALL, mn.z + WALL), v(mx.x - WALL, mx.y, mx.z - WALL));
    if hol {
        for (a, b) in [
            (v(mn.x, mx.y, mn.z), v(mx.x, mx.y, i0.z)),
            (v(mn.x, mx.y, i1.z), v(mx.x, mx.y, mx.z)),
            (v(mn.x, mx.y, i0.z), v(i0.x, mx.y, i1.z)),
            (v(i1.x, mx.y, i0.z), v(mx.x, mx.y, i1.z)),
        ] {
            face(s, 1, a, b, &[], false);
        }
        face(s, 0, v(i0.x, i0.y, i0.z), v(i0.x, i1.y, i1.z), cuts, false);
        face(s, 0, v(i1.x, i0.y, i0.z), v(i1.x, i1.y, i1.z), cuts, false);
        face(s, 2, v(i0.x, i0.y, i0.z), v(i1.x, i1.y, i0.z), cuts, false);
        face(s, 2, v(i0.x, i0.y, i1.z), v(i1.x, i1.y, i1.z), cuts, false);
        face(s, 1, v(i0.x, i0.y, i0.z), v(i1.x, i0.y, i1.z), cuts, false);
        if outline {
            box_edges(s, v(i0.x, mx.y, i0.z), v(i1.x, mx.y, i1.z));
        }
    } else {
        face(s, 1, v(mn.x, mx.y, mn.z), v(mx.x, mx.y, mx.z), cuts, outline);
    }
    // Hole linings, capped where a hole ends inside solid material.
    let solid_at = |p: Vec3| {
        let inside = (0..3).all(|k| p[k] > mn[k] + 0.01 && p[k] < mx[k] - 0.01);
        let in_cavity = hol && (0..3).all(|k| p[k] > i0[k] - 0.01 && p[k] < i1[k] + 0.01);
        inside && !in_cavity
    };
    for c in cuts {
        let (ua, va) = ((c.ax + 1) % 3, (c.ax + 2) % 3);
        let fits = c.c[ua] - c.r > mn[ua] && c.c[ua] + c.r < mx[ua] && c.c[va] - c.r > mn[va] && c.c[va] + c.r < mx[va];
        let (from, to) = (c.lo.max(mn[c.ax]), c.hi.min(mx[c.ax]));
        if !fits || to - from < 0.1 {
            continue;
        }
        pipe(s, c.c, c.ax, c.r, from, to);
        if let Some((at, inner)) = c.step {
            annulus(s, c.c, c.ax, inner, c.r, at);
            continue;
        }
        for end in [from, to] {
            let mut p = c.c;
            p[c.ax] = end;
            if solid_at(p) {
                disc(s, c.c, c.ax, c.r, end);
            }
        }
    }
    if outline {
        box_edges(s, mn, mx);
    }
}

/// Studs on the 20 LDU grid over a footprint, standing on `top`; none where a vertical hole is.
pub fn studs_text(s: &mut String, mn: Vec3, mx: Vec3, top: f32, ty: StudType, cuts: &[Cut]) {
    let (nx, nz) = (((mx.x - mn.x) / 20.0 + 0.01).floor() as i32, ((mx.z - mn.z) / 20.0 + 0.01).floor() as i32);
    for i in 0..nx {
        for k in 0..nz {
            let (x, z) = (mn.x + 10.0 + 20.0 * i as f32, mn.z + 10.0 + 20.0 * k as f32);
            if cuts.iter().any(|c| c.cover.is_none() && c.ax == 1 && c.lo <= top + 0.01 && Vec2::new(c.c.x - x, c.c.z - z).length() < c.r + 6.0) {
                continue;
            }
            // Covered by a part sitting on these studs.
            if cuts.iter().any(|c| c.cover.is_some_and(|r| (c.c.y - top).abs() < 0.5 && x > r[0] + 0.5 && x < r[1] - 0.5 && z > r[2] + 0.5 && z < r[3] - 0.5)) {
                continue;
            }
            sub(s, Vec3::new(x, top, z), Vec3::X, Vec3::Y, Vec3::Z, ty.prim());
        }
    }
}

/// Bottom tubes / posts / teeth hanging from `bottom` up `height`: tubes between studs when
/// both sides are 2+ studs, posts along a 1-stud-wide part (as LDraw bricks do it).
pub fn bottoms_text(s: &mut String, mn: Vec3, mx: Vec3, bottom: f32, height: f32, ty: BottomType) {
    let (nx, nz) = (((mx.x - mn.x) / 20.0).round() as i32, ((mx.z - mn.z) / 20.0).round() as i32);
    let (cx, cz) = ((mn.x + mx.x) * 0.5, (mn.z + mx.z) * 0.5);
    let mut pts = Vec::new();
    let wide = nx >= 2 && nz >= 2;
    if wide {
        for i in 1..nx {
            for k in 1..nz {
                pts.push((mn.x + 20.0 * i as f32, mn.z + 20.0 * k as f32));
            }
        }
    } else if nx >= 2 {
        pts.extend((1..nx).map(|i| (mn.x + 20.0 * i as f32, cz)));
    } else if nz >= 2 {
        pts.extend((1..nz).map(|k| (cx, mn.z + 20.0 * k as f32)));
    }
    let sy = (height / 4.0).max(0.01);
    for (x, z) in pts {
        let p = Vec3::new(x, bottom, z);
        match ty {
            BottomType::Tube if wide => sub(s, p, Vec3::X, Vec3::Y * sy, Vec3::Z, "stud4.dat"),
            BottomType::Tube | BottomType::Post => sub(s, p, Vec3::X, Vec3::Y * sy, Vec3::Z, "stud3.dat"),
            BottomType::Tooth => body_shell(s, Vec3::new(x - 1.0, bottom - height, z - 3.0), Vec3::new(x + 1.0, bottom, z + 3.0), &[], false),
            BottomType::Empty => sub(s, p, Vec3::X, Vec3::Y * 0.25, Vec3::Z, "stud4.dat"),
            BottomType::Solid => {}
        }
    }
}

/// A connection with no LDraw primitive, as a marker line the part reader turns into one.
fn conn_marker(s: &mut String, kind: &str, pos: Vec3, axis: Vec3, lo: f32, hi: f32) {
    let _ = writeln!(s, "0 !BC_CONN {kind} {} {} {} {}", n3(pos), n3(axis), fmt_num(lo), fmt_num(hi));
}

/// Studs standing out of a side (or bottom) face along `n`: one per 20 LDU cell of the face,
/// each based on the face and pointing out of it.
fn side_studs_text(s: &mut String, e: &Elem, ty: StudType) {
    let n = e.dir.normalize_or(Vec3::NEG_Y);
    let ax = axis_of(n);
    let (ua, va) = ((ax + 1) % 3, (ax + 2) % 3);
    let size = e.size();
    let (nu, nv) = (((size[ua] / 20.0) + 0.01).floor().max(1.0) as i32, ((size[va] / 20.0) + 0.01).floor().max(1.0) as i32);
    let (u, w) = perp(n);
    let base = e.center() - n * (size[ax] * 0.5);
    for i in 0..nu {
        for k in 0..nv {
            let mut p = base;
            p[ua] = e.min[ua] + (size[ua] - 20.0 * (nu - 1) as f32) * 0.5 + 20.0 * i as f32;
            p[va] = e.min[va] + (size[va] - 20.0 * (nv - 1) as f32) * 0.5 + 20.0 * k as f32;
            // stud.dat rises along its -Y: that goes out of the face.
            sub(s, p, u, -n, w, ty.prim());
        }
    }
}

/// One bottom component at the middle of its footprint (a single tube, post, tooth or base
/// put where it was asked for).
fn bottom_single(s: &mut String, c: Vec3, bottom: f32, height: f32, ty: BottomType) {
    let p = Vec3::new(c.x, bottom, c.z);
    let sy = (height / 4.0).max(0.01);
    match ty {
        BottomType::Tube => sub(s, p, Vec3::X, Vec3::Y * sy, Vec3::Z, "stud4.dat"),
        BottomType::Post => sub(s, p, Vec3::X, Vec3::Y * sy, Vec3::Z, "stud3.dat"),
        BottomType::Tooth => body_shell(s, Vec3::new(c.x - 1.0, bottom - height, c.z - 3.0), Vec3::new(c.x + 1.0, bottom, c.z + 3.0), &[], false),
        BottomType::Empty => sub(s, p, Vec3::X, Vec3::Y * 0.25, Vec3::Z, "stud4.dat"),
        BottomType::Solid => {}
    }
}

fn perp(n: Vec3) -> (Vec3, Vec3) {
    let u = if n.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
    let u = (u - n * u.dot(n)).normalize();
    (u, n.cross(u))
}

fn acc_text(s: &mut String, e: &Elem, ty: AccType) {
    let n = e.dir;
    let ax = axis_of(n);
    let len = e.size()[ax];
    let p = e.center() - n * len * 0.5;
    let (u, w) = perp(n);
    let (a, b) = (p[ax], p[ax] + n[ax] * len);
    match ty {
        // axle.dat runs 0..1 along its Y; connect.dat runs along -Y from its point.
        AccType::Axle => sub(s, p, u, n * len, w, "axle.dat"),
        AccType::Pin => sub(s, p, u, -n, w, "connect.dat"),
        AccType::Handle => {
            pipe(s, p, ax, 4.0, a, b);
            disc(s, p, ax, 4.0, b);
            // A bar (handle) along its length, from the face out.
            conn_marker(s, "Bar", p, n, 0.0, len);
        }
        AccType::Clip => {
            pipe(s, p, ax, 6.0, a, b);
            pipe(s, p, ax, 4.0, a, b);
            annulus(s, p, ax, 4.0, 6.0, a);
            annulus(s, p, ax, 4.0, 6.0, b);
            // A bar goes through the clip's ring along its axis.
            conn_marker(s, "Clip", p + n * len * 0.5, n, -len * 0.5, len * 0.5);
        }
    }
}

/// Connection primitives of a hole: pin-hole rims at both ends, or the axle-hole shape along it.
fn hole_text(s: &mut String, e: &Elem, ty: HoleType, cuts: &[Cut]) {
    let n = e.dir;
    let ax = axis_of(n);
    let depth = e.size()[ax];
    let entry = e.center() - n * depth * 0.5;
    let exit = e.center() + n * depth * 0.5;
    let (u, w) = perp(n);
    // An end is open where it reaches a body's surface. Without the bodies (a hole on its own):
    // a blind hole (one click: the template's depth) has one open end, a hole cut short by
    // the part or made through has two.
    let bodies: Vec<(Vec3, Vec3)> = cuts.iter().filter_map(|c| c.body).collect();
    let open_at = |p: Vec3| {
        let ax = axis_of(n);
        bodies.iter().any(|(lo, hi)| {
            (0..3).all(|k| k == ax || (p[k] > lo[k] - 0.01 && p[k] < hi[k] + 0.01)) && ((p[ax] - lo[ax]).abs() < 0.5 || (p[ax] - hi[ax]).abs() < 0.5)
        }) && !bodies.iter().any(|(lo, hi)| (0..3).all(|k| p[k] > lo[k] + 0.5 && p[k] < hi[k] - 0.5))
    };
    let through = if bodies.is_empty() { (depth - ty.template_depth()).abs() > 0.3 } else { open_at(exit) };
    match ty {
        // The bore itself is cut by the body; each open end is a pin hole facing out, running
        // the hole's whole depth in (a pin can go all the way through).
        HoleType::TechPin | HoleType::Round => {
            conn_marker(s, "PinHole", entry, -n, -depth, 0.0);
            if through {
                conn_marker(s, "PinHole", exit, n, -depth, 0.0);
            }
            // A Technic hole also takes a stud at each open end, from any side (as beam and
            // Technic brick holes do).
            conn_marker(s, "AntiStud", entry, -n, 0.0, 0.0);
            if through {
                conn_marker(s, "AntiStud", exit, n, 0.0, 0.0);
            }
        }
        HoleType::Axle | HoleType::AxleX => sub(s, entry, u, n * depth, w, "axlehole.dat"),
        // A bar hole takes a bar (or a handle, or a minifigure accessory) along its length.
        HoleType::Bar => conn_marker(s, "Clip", entry + n * depth * 0.5, n, -depth * 0.5, depth * 0.5),
        // The small pin hole is a decorative 4 LDU bore: nothing standard fits it.
        HoleType::Pin => {}
    }
}

/// LDraw text of one element, split into the pieces the Element tool can pick.
pub fn pieces(e: &Elem, cuts: &[Cut]) -> Vec<(Piece, String)> {
    let mut out = Vec::new();
    let mut s = String::new();
    match &e.kind {
        Kind::Body { studs, bottom, .. } => {
            let mine: Vec<Cut> = cuts
                .iter()
                .copied()
                .filter(|c| (0..3).all(|k| k == c.ax || (c.c[k] > e.min[k] && c.c[k] < e.max[k])) && c.hi > e.min[c.ax] && c.lo < e.max[c.ax])
                .collect();
            body_shell_as(&mut s, e.min, e.max, &mine, e.outline, *bottom == Some(BottomType::Solid));
            out.push((Piece::Whole, std::mem::take(&mut s)));
            if let Some(t) = studs {
                // Its own holes, and the undersides of other parts covering its studs.
                let mut with_covers = mine.clone();
                with_covers.extend(cuts.iter().copied().filter(|c| c.cover.is_some() && !(c.cover == Some([e.min.x, e.max.x, e.min.z, e.max.z]) && (c.c.y - e.max.y).abs() < 0.01)));
                studs_text(&mut s, e.min, e.max, e.min.y, *t, &with_covers);
                out.push((Piece::Studs, std::mem::take(&mut s)));
            }
            if let (Some(t), true) = (bottom, hollow(e.size())) {
                bottoms_text(&mut s, e.min, e.max, e.max.y, e.size().y - WALL, *t);
                out.push((Piece::Bottom, std::mem::take(&mut s)));
            }
            return out;
        }
        Kind::Studs(t) | Kind::Conn(ConnMark::Stud(t)) if e.dir.y > -0.5 => side_studs_text(&mut s, e, *t),
        Kind::Studs(t) | Kind::Conn(ConnMark::Stud(t)) => studs_text(&mut s, e.min, e.max, e.max.y, *t, cuts),
        Kind::Bottom(t) | Kind::Conn(ConnMark::Bottom(t)) => {
            let (nx, nz) = ((e.size().x / 20.0).round() as i32, (e.size().z / 20.0).round() as i32);
            if nx < 2 && nz < 2 {
                bottom_single(&mut s, e.center(), e.max.y, e.size().y, *t);
            } else {
                bottoms_text(&mut s, e.min, e.max, e.max.y, e.size().y, *t);
            }
        }
        Kind::Acc(t) | Kind::Conn(ConnMark::Acc(t)) => acc_text(&mut s, e, *t),
        Kind::Hole(t) | Kind::Conn(ConnMark::Hole(t)) => hole_text(&mut s, e, *t, cuts),
        Kind::Import(name) => {
            let m = e.m;
            sub(&mut s, m.w_axis.truncate(), m.x_axis.truncate(), m.y_axis.truncate(), m.z_axis.truncate(), name);
        }
        Kind::Decal(png) => decal_text(&mut s, e, png),
        Kind::Lamp { .. } => {
            let mut l = e.lamp().unwrap();
            l.name = crate::lamp::valid_name(&l.name).unwrap_or("Light".into());
            // A patch is made of real faces, for every LDraw program to show; they are what lights up.
            for [a, b, c] in l.patch() {
                let (b, c) = if (b - a).cross(c - a).dot(e.dir) < 0.0 { (c, b) } else { (b, c) };
                let _ = writeln!(s, "3 {} {} {} {}", fmt_color(e.color), n3(a), n3(b), n3(c));
                l.faces = Faces::Color(e.color);
            }
            let _ = writeln!(s, "0 !BC_LAMP {}", l.text());
        }
        // "ThreePin:1:12": its name, how it is turned and where its dot is.
        Kind::Mark(k) => {
            let mut t = k.split(':');
            let name = t.next().unwrap_or(k);
            let mut n = || t.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            conn_marker(&mut s, name, e.center(), e.dir, n(), n());
        }
    }
    out.push((Piece::Whole, s));
    out
}

// ---------------------------------------------------------------- boxes

pub type Bx = (Vec3, Vec3);

pub fn overlap(a: Bx, b: Bx) -> bool {
    (0..3).all(|k| a.0[k] < b.1[k] - 0.01 && b.0[k] < a.1[k] - 0.01)
}

/// `a` minus `b` as up to six boxes.
pub fn subtract(a: Bx, b: Bx) -> Vec<Bx> {
    if !overlap(a, b) {
        return vec![a];
    }
    let mut out = Vec::new();
    let mut rest = a;
    for k in [0, 2, 1] {
        if b.0[k] > rest.0[k] + 0.01 {
            let mut p = rest;
            p.1[k] = b.0[k];
            out.push(p);
            rest.0[k] = b.0[k];
        }
        if b.1[k] < rest.1[k] - 0.01 {
            let mut p = rest;
            p.0[k] = b.1[k];
            out.push(p);
            rest.1[k] = b.1[k];
        }
    }
    out
}

pub fn intersect(a: Bx, b: Bx) -> Option<Bx> {
    overlap(a, b).then(|| (a.0.max(b.0), a.1.min(b.1)))
}

/// Replaces an element by the pieces of its box (a body keeps its studs only where its top
/// survives and its bottoms only where its underside does).
fn split_into(e: &Elem, boxes: Vec<Bx>) -> Vec<Elem> {
    boxes
        .into_iter()
        .map(|(a, b)| {
            let mut p = e.clone();
            if let Kind::Body { studs, bottom, .. } = &mut p.kind {
                if (a.y - e.min.y).abs() > 0.01 {
                    *studs = None;
                }
                if (b.y - e.max.y).abs() > 0.01 {
                    *bottom = None;
                }
            }
            p.min = a;
            p.max = b;
            p
        })
        .collect()
}

fn boxy(e: &Elem) -> bool {
    matches!(e.kind, Kind::Body { .. } | Kind::Studs(_) | Kind::Bottom(_) | Kind::Conn(ConnMark::Stud(_)) | Kind::Conn(ConnMark::Bottom(_)))
}

/// Eraser: subtract (or, clipping, keep only) the box from every element it touches.
pub fn erase_box(elems: &mut Vec<Elem>, b: Bx, clip: bool) -> usize {
    let mut touched = 0;
    let mut out = Vec::new();
    for e in elems.drain(..) {
        let eb = (e.min, e.max);
        if !overlap(eb, b) {
            if clip {
                touched += 1;
            } else {
                out.push(e);
            }
            continue;
        }
        touched += 1;
        if boxy(&e) {
            let boxes = if clip { intersect(eb, b).into_iter().collect() } else { subtract(eb, b) };
            out.extend(split_into(&e, boxes));
        } else {
            let c = e.center();
            let inside = (0..3).all(|k| c[k] >= b.0[k] && c[k] <= b.1[k]);
            if inside == clip {
                out.push(e);
            }
        }
    }
    *elems = out;
    touched
}

pub fn ray_box(o: Vec3, d: Vec3, mn: Vec3, mx: Vec3) -> Option<(f32, Vec3)> {
    let (mut tmin, mut tmax, mut n) = (f32::MIN, f32::MAX, Vec3::ZERO);
    for k in 0..3 {
        if d[k].abs() < 1e-9 {
            if o[k] < mn[k] || o[k] > mx[k] {
                return None;
            }
            continue;
        }
        let (mut t0, mut t1) = ((mn[k] - o[k]) / d[k], (mx[k] - o[k]) / d[k]);
        let mut s = -1.0;
        if t0 > t1 {
            std::mem::swap(&mut t0, &mut t1);
            s = 1.0;
        }
        if t0 > tmin {
            tmin = t0;
            n = Vec3::ZERO;
            n[k] = s;
        }
        tmax = tmax.min(t1);
    }
    (tmin <= tmax && tmin > 0.0).then_some((tmin, n))
}

/// Rounds to the grid like PartDesigner's Vector3Util::Round (Unity Mathf.Round: halves go to
/// the even neighbour).
fn snap(v: f32, g: f32) -> f32 {
    if g <= 0.0 { v } else { (v / g).round_ties_even() * g }
}

/// Footprint of a drawn brick, PartDesigner's DrawBrickManager::UpdateDrawBox rule: the first
/// stud cell is centred on the press point (rounded to the draw grid `g`), then whole studs
/// are added towards the mouse, each once the mouse passes the middle of that cell.
pub fn footprint(a: Vec3, b: Vec3, g: f32) -> (f32, f32, f32, f32) {
    let span = |a: f32, b: f32| {
        let c = snap(a, g);
        let d = (snap(b - c + 10.0, 20.0) - 10.0).abs().max(10.0);
        if b > c { (c - 10.0, c + d) } else { (c - d, c + 10.0) }
    };
    let (x0, x1) = span(a.x, b.x);
    let (z0, z1) = span(a.z, b.z);
    (x0, x1, z0, z1)
}

// ---------------------------------------------------------------- files

fn kind_tokens(k: &Kind) -> String {
    let opt = |o: Option<String>| o.unwrap_or_else(|| "none".into());
    match k {
        Kind::Body { ty, studs, bottom } => format!("body {} {} {}", ty.token(), opt(studs.map(|s| s.token())), opt(bottom.map(|b| b.token()))),
        Kind::Studs(t) => format!("studs {}", t.token()),
        Kind::Bottom(t) => format!("bottom {}", t.token()),
        Kind::Acc(t) => format!("acc {}", t.token()),
        Kind::Hole(t) => format!("hole {}", t.token()),
        Kind::Conn(ConnMark::Stud(t)) => format!("conn-stud {}", t.token()),
        Kind::Conn(ConnMark::Bottom(t)) => format!("conn-bottom {}", t.token()),
        Kind::Conn(ConnMark::Acc(t)) => format!("conn-acc {}", t.token()),
        Kind::Conn(ConnMark::Hole(t)) => format!("conn-hole {}", t.token()),
        Kind::Import(_) => "import".into(),
        Kind::Decal(p) => format!("decal {}", crate::b64::encode(&p.0)),
        Kind::Lamp { faces, strength, on, .. } => format!("lamp {} {strength} {}", faces.text(), *on as u8),
        Kind::Mark(k) => format!("mark {k}"),
    }
}

/// One element as a meta line of a saved .part file.
pub fn elem_line(e: &Elem) -> String {
    let m: Vec<String> = e.m.to_cols_array().iter().map(|v| fmt_num(*v)).collect();
    let name = if let Kind::Import(name) | Kind::Lamp { name, .. } = &e.kind { name.as_str() } else { "-" };
    format!("0 !BRICKCRAFT ELEM {} {} {} {} {} {} {} {}", kind_tokens(&e.kind), n3(e.min), n3(e.max), n3(e.dir), e.color, e.outline as u8, m.join(" "), name)
}

pub fn parse_elem_line(l: &str) -> Option<Elem> {
    let t: Vec<&str> = l.split_whitespace().collect();
    if t.len() < 4 || t[1] != "!BRICKCRAFT" || t[2] != "ELEM" {
        return None;
    }
    let mut i = 3;
    let mut next = || {
        let v = t.get(i).copied();
        i += 1;
        v
    };
    let kind = match next()? {
        "body" => {
            let ty = BrickType::from_token(next()?)?;
            let studs = StudType::from_token(next()?);
            let bottom = BottomType::from_token(next()?);
            Kind::Body { ty, studs, bottom }
        }
        "studs" => Kind::Studs(StudType::from_token(next()?)?),
        "bottom" => Kind::Bottom(BottomType::from_token(next()?)?),
        "acc" => Kind::Acc(AccType::from_token(next()?)?),
        "hole" => Kind::Hole(HoleType::from_token(next()?)?),
        "conn-stud" => Kind::Conn(ConnMark::Stud(StudType::from_token(next()?)?)),
        "conn-bottom" => Kind::Conn(ConnMark::Bottom(BottomType::from_token(next()?)?)),
        "conn-acc" => Kind::Conn(ConnMark::Acc(AccType::from_token(next()?)?)),
        "conn-hole" => Kind::Conn(ConnMark::Hole(HoleType::from_token(next()?)?)),
        "import" => Kind::Import(String::new()),
        "decal" => Kind::Decal(Png(std::sync::Arc::new(crate::b64::decode(next()?)?))),
        "mark" => Kind::Mark(next()?.to_string()),
        "lamp" => Kind::Lamp { faces: Faces::read(next()?)?, strength: next()?.parse().ok()?, on: next()? == "1", name: String::new() },
        _ => return None,
    };
    let mut f = || -> Option<f32> { next()?.parse().ok() };
    let min = Vec3::new(f()?, f()?, f()?);
    let max = Vec3::new(f()?, f()?, f()?);
    let dir = Vec3::new(f()?, f()?, f()?);
    // Not as a number with a point: a direct colour has more digits than those keep.
    let color = parse_color(next()?)?;
    let mut f = || -> Option<f32> { next()?.parse().ok() };
    let outline = f()? != 0.0;
    let mut m = [0f32; 16];
    for v in m.iter_mut() {
        *v = f()?;
    }
    let rest = t.get(i..).map(|r| r.join(" ")).unwrap_or_default();
    let mut kind = kind;
    if let Kind::Import(name) | Kind::Lamp { name, .. } = &mut kind {
        *name = rest;
    }
    Some(Elem { kind, min, max, dir, color, m: Mat4::from_cols_array(&m), outline })
}

/// Splits LDraw text into `0 FILE` sections (name, lines); text without them is one section "".
pub fn sections(text: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for l in text.lines() {
        let t = l.trim();
        if let Some(n) = t.strip_prefix("0 FILE ") {
            out.push((n.trim().to_lowercase(), Vec::new()));
        } else if t == "0 NOFILE" {
            continue;
        } else {
            if out.is_empty() {
                out.push((String::new(), Vec::new()));
            }
            out.last_mut().unwrap().1.push(t.to_string());
        }
    }
    out
}

fn parse_ref(l: &str) -> Option<(u32, Mat4, String)> {
    let t: Vec<&str> = l.split_whitespace().collect();
    if t.len() < 15 || t[0] != "1" {
        return None;
    }
    let n: Vec<f32> = t[2..14].iter().map(|v| v.parse().unwrap_or(0.0)).collect();
    let m = Mat4::from_cols_array(&[n[3], n[6], n[9], 0.0, n[4], n[7], n[10], 0.0, n[5], n[8], n[11], 0.0, n[0], n[1], n[2], 1.0]);
    Some((parse_color(t[1]).unwrap_or(16), m, t[14..].join(" ")))
}

/// Opens a .part file: one this workspace saved (its element lines), or a PartDesigner one,
/// read structurally: sub-files drawn with its brick tool become drawn bodies (sized from
/// their "WxDxH_drawbrick/plate/tile" names), other references (accessories, library parts)
/// are placed as they are. Returns the elements, the file's own sub-files (to register as
/// virtual parts) and its description.
pub fn read_part_file(text: &str) -> (Vec<Elem>, Vec<(String, String)>, String) {
    let secs = sections(text);
    let desc = secs
        .first()
        .and_then(|s| {
            s.1.iter().find_map(|l| {
                l.strip_prefix("0 Description:")
                    .map(|d| d.trim().to_string())
                    .or_else(|| l.strip_prefix("0 ").filter(|d| !d.contains(':') && !d.starts_with('!') && !d.starts_with("BFC")).map(|d| d.trim().to_string()))
            })
        })
        .unwrap_or_default();
    let subfiles: Vec<(String, String)> = secs.iter().skip(1).map(|(n, ls)| (n.clone(), ls.join("\n"))).collect();
    let ours: Vec<Elem> = secs.first().map(|s| s.1.iter().filter_map(|l| parse_elem_line(l)).collect()).unwrap_or_default();
    if !ours.is_empty() {
        return (ours, subfiles, desc);
    }
    let by_name: HashMap<String, &Vec<String>> = secs.iter().map(|(n, l)| (n.clone(), l)).collect();
    let mut elems = Vec::new();
    if let Some((_, main)) = secs.first() {
        walk_part(main, Mat4::IDENTITY, 16, &by_name, &mut elems, 0);
    }
    (elems, subfiles, desc)
}

fn walk_part(lines: &[String], m: Mat4, color: u32, by_name: &HashMap<String, &Vec<String>>, out: &mut Vec<Elem>, depth: u32) {
    if depth > 16 {
        return;
    }
    for l in lines {
        let Some((c, lm, name)) = parse_ref(l) else { continue };
        let c = if c == 16 { color } else { c };
        let wm = m * lm;
        let lname = name.to_lowercase();
        let section = by_name.get(&lname);
        let drawn = section.is_some_and(|s| s.iter().any(|l| l.to_lowercase().contains("_bodygeo")));
        let dims: Option<(f32, f32, f32)> = lname.split('_').next().and_then(|d| {
            let d: Vec<f32> = d.split('x').filter_map(|v| v.parse().ok()).collect();
            (d.len() == 3).then(|| (d[0], d[1], d[2]))
        });
        let ty = if lname.contains("_drawplate") {
            BrickType::Plate
        } else if lname.contains("_drawtile") {
            BrickType::Tile
        } else {
            BrickType::Brick
        };
        if let (true, Some((w, d, h))) = (drawn, dims) {
            // A sub-file drawn with the brick tool: origin at its bottom centre, studs up (-Y).
            let has = |s: &str| section.is_some_and(|b| b.iter().any(|l| l.to_lowercase().contains(s)));
            let studs = if has("_studhollow") {
                Some(StudType::Hollow)
            } else if has("_stud.part") {
                Some(StudType::Regular)
            } else {
                None
            };
            let bottom = if has("_bottom_tube") {
                Some(BottomType::Tube)
            } else if has("_bottom_post") {
                Some(BottomType::Post)
            } else {
                None
            };
            let (sx, sz, sy) = (w * 20.0, d * 20.0, h * ty.height());
            let mut bb = Aabb::empty();
            for p in (Aabb { min: Vec3::new(-sx / 2.0, -sy, -sz / 2.0), max: Vec3::new(sx / 2.0, 0.0, sz / 2.0) }).corners() {
                bb.add(wm.transform_point3(p));
            }
            out.push(Elem::new(Kind::Body { ty, studs, bottom }, bb.min, bb.max, c));
        } else if let Some(sub) = section {
            walk_part(sub, wm, c, by_name, out, depth + 1);
        } else if !lname.starts_with("_bodygeo") && !lname.starts_with("_bottom") && !lname.starts_with("_stud") {
            let mut e = Elem::new(Kind::Import(name.clone()), wm.transform_point3(Vec3::splat(-10.0)), wm.transform_point3(Vec3::splat(10.0)), c);
            e.m = wm;
            out.push(e);
        }
    }
}

/// Writes LDraw text with every point moved by `m`, inlining sub-files `local` knows (parts
/// that live only in this design or in PartDesigner's folder) so the result stands alone.
pub fn transform_text(text: &str, m: Mat4, color: u32, local: &dyn Fn(&str) -> Option<String>, out: &mut String, depth: u32) {
    if depth > 24 {
        return;
    }
    let col = |c: &str| -> String { if c == "16" && color != 16 { color.to_string() } else { c.to_string() } };
    for l in text.lines() {
        let t: Vec<&str> = l.split_whitespace().collect();
        match t.first().copied() {
            Some("1") if t.len() >= 15 => {
                let Some((c, lm, name)) = parse_ref(l) else { continue };
                let wm = m * lm;
                let c = if c == 16 { color } else { c };
                if let Some(body) = local(&name) {
                    transform_text(&body, wm, c, local, out, depth + 1);
                } else {
                    let _ = writeln!(
                        out,
                        "1 {} {} {} {} {} {} {} {} {} {} {} {}",
                        c,
                        n3(wm.w_axis.truncate()),
                        fmt_num(wm.x_axis.x),
                        fmt_num(wm.y_axis.x),
                        fmt_num(wm.z_axis.x),
                        fmt_num(wm.x_axis.y),
                        fmt_num(wm.y_axis.y),
                        fmt_num(wm.z_axis.y),
                        fmt_num(wm.x_axis.z),
                        fmt_num(wm.y_axis.z),
                        fmt_num(wm.z_axis.z),
                        name
                    );
                }
            }
            Some("0") if t.get(1) == Some(&"!BC_CONN") && t.len() >= 9 => {
                let v = |i: usize| t.get(i).and_then(|x| x.parse::<f32>().ok()).unwrap_or(0.0);
                let p = m.transform_point3(Vec3::new(v(3), v(4), v(5)));
                let a = m.transform_vector3(Vec3::new(v(6), v(7), v(8))).normalize_or_zero();
                let _ = writeln!(out, "0 !BC_CONN {} {} {} {} {}", t[2], n3(p), n3(a), fmt_num(v(9)), fmt_num(v(10)));
            }
            // A light: its box goes along, and 16 is the colour of what it is on.
            Some("0") if t.get(1) == Some(&"!BC_LAMP") => {
                let Some(mut l) = Lamp::read(&t[2..].join(" ")) else { continue };
                if let Some((lo, hi)) = l.area {
                    let b = Aabb { min: lo, max: hi }.transformed(&m);
                    l.area = Some([b.min, b.max].map(|p| (p * 1000.0).round() / 1000.0).into());
                }
                if l.faces == Faces::Color(16) {
                    l.faces = Faces::Color(color);
                }
                let _ = writeln!(out, "0 !BC_LAMP {}", l.text());
            }
            Some(k @ ("2" | "3" | "4" | "5")) => {
                let n = match k {
                    "2" => 2,
                    "3" => 3,
                    _ => 4,
                };
                if t.len() < 2 + 3 * n {
                    continue;
                }
                let pts: Vec<String> = (0..n)
                    .map(|i| {
                        let p = Vec3::new(t[2 + 3 * i].parse().unwrap_or(0.0), t[3 + 3 * i].parse().unwrap_or(0.0), t[4 + 3 * i].parse().unwrap_or(0.0));
                        n3(m.transform_point3(p))
                    })
                    .collect();
                let _ = writeln!(out, "{} {} {}", k, col(t[1]), pts.join(" "));
            }
            _ => {}
        }
    }
}

/// Wavefront OBJ (Y up) to LDraw triangles (Y down), scaled so its largest side is `fit` LDU
/// and standing on the ground, centred.
pub fn obj_to_ldraw(text: &str, fit: f32) -> Option<String> {
    let mut vs: Vec<Vec3> = Vec::new();
    let mut faces: Vec<Vec<usize>> = Vec::new();
    for l in text.lines() {
        let t: Vec<&str> = l.split_whitespace().collect();
        match t.first().copied() {
            Some("v") if t.len() >= 4 => vs.push(Vec3::new(t[1].parse().ok()?, -t[2].parse::<f32>().ok()?, t[3].parse().ok()?)),
            Some("f") if t.len() >= 4 => {
                let idx: Vec<usize> = t[1..]
                    .iter()
                    .filter_map(|w| {
                        let i: i64 = w.split('/').next()?.parse().ok()?;
                        Some(if i < 0 { (vs.len() as i64 + i) as usize } else { (i - 1) as usize })
                    })
                    .collect();
                faces.push(idx);
            }
            _ => {}
        }
    }
    if vs.is_empty() || faces.is_empty() {
        return None;
    }
    let mut bb = Aabb::empty();
    for v in &vs {
        bb.add(*v);
    }
    let k = fit / (bb.max - bb.min).max_element().max(1e-6);
    let c = bb.center();
    let place = |v: Vec3| Vec3::new((v.x - c.x) * k, (v.y - bb.max.y) * k, (v.z - c.z) * k);
    let mut s = String::from("0 Imported mesh\n0 BFC NOCERTIFY\n");
    for f in faces {
        for i in 1..f.len().saturating_sub(1) {
            if let (Some(a), Some(b), Some(d)) = (vs.get(f[0]), vs.get(f[i]), vs.get(f[i + 1])) {
                tri(&mut s, [place(*a), place(*b), place(*d)]);
            }
        }
    }
    Some(s)
}

/// yyyyMd_hhmmss as PartDesigner's ExportStudioWindow::CreateDefaultFileName writes it (it uses
/// local time; this uses UTC, as the standard library has no time zones).
pub fn stamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    // "hh" in .NET is the 12-hour clock.
    let h12 = match rem / 3600 % 12 {
        0 => 12,
        h => h,
    };
    format!("{y}{m}{d}_{h12:02}{:02}{:02}", rem / 60 % 60, rem % 60)
}

/// PartDesigner names parts "m" + this computer's id hash in hex; ours hashes the computer and
/// user names (the same for every part made on this computer).
pub fn machine_number() -> u32 {
    let id = format!("{}|{}", std::env::var("COMPUTERNAME").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default());
    id.bytes().fold(0x811c9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

// ---------------------------------------------------------------- workspace state

pub struct DragState {
    pub tool: Tool,
    pub start: Vec3,
    pub normal: Vec3,
    pub hit: Option<usize>,
    pub press: Pos2,
    pub moved: bool,
    /// Select tool: every element as it was when the drag began.
    pub orig: Vec<Elem>,
    /// Resize handle: (axis, +1 / -1 side).
    pub handle: Option<(usize, f32)>,
    pub last_erase: Option<Vec3>,
    pub box_select: bool,
}

impl DragState {
    pub fn new(tool: Tool, start: Vec3, normal: Vec3, hit: Option<usize>, press: Pos2) -> DragState {
        DragState { tool, start, normal, hit, press, moved: false, orig: Vec::new(), handle: None, last_erase: None, box_select: false }
    }
}

pub struct ExportForm {
    pub name: String,
    pub file: String,
    pub bl_item: String,
    pub selected_only: bool,
    pub to_studio: bool,
    pub overwrite: bool,
    pub error: String,
}

#[derive(Default)]
pub struct CreatorHud {
    pub tool_buttons: usize,
    pub sub_toolbar: bool,
    pub size_field: bool,
    pub viewport: bool,
    pub mode_tabs: bool,
}

pub struct Creator {
    pub elems: Vec<Elem>,
    pub sel: Vec<(usize, Piece)>,
    pub mode: PdMode,
    pub tool: Tool,
    pub brick: BrickType,
    pub height: f32,
    pub stud: StudType,
    pub bottom: BottomType,
    pub acc: AccType,
    pub hole: HoleType,
    pub erase: EraseMode,
    pub cut: CutMode,
    /// Eraser box (EraseBrickManager::.ctor: Coarse grid across, Medium grid deep = 20 x 8 x 20).
    pub erase_size: Vec3,
    pub filter: ElemFilter,
    pub grid: Grid,
    pub snap: bool,
    pub unit: LengthUnit,
    pub color: u32,
    pub cam: Camera,
    gpu: Option<Gpu>,
    pub rect: Rect,
    pub lib: Option<Library>,
    pub mesh_dirty: bool,
    rev: u64,
    /// (element, piece, virtual part name) drawn this revision.
    pub names: Vec<(usize, Piece, String)>,
    undo: Vec<Vec<Elem>>,
    redo: Vec<Vec<Elem>>,
    clipboard: Vec<Elem>,
    pub drag: Option<DragState>,
    pub ghost: Option<Elem>,
    pub show_welcome: bool,
    pub show_wizard: bool,
    pub show_import: bool,
    pub show_export: bool,
    pub show_more: bool,
    pub show_ground: bool,
    import_search: String,
    import_fit: f32,
    pub export: ExportForm,
    pub path: Option<PathBuf>,
    pub desc: String,
    pub dirty: bool,
    icons: HashMap<&'static str, egui::TextureHandle>,
    previews: HashMap<PathBuf, Option<egui::TextureHandle>>,
    /// PartDesigner's install folder (its primitives and samples are read in place).
    pub pd_root: Option<PathBuf>,
    /// PartDesigner's accessory gallery: (category, part files).
    pub more: Vec<(String, Vec<String>)>,
    /// A PartDesigner accessory chosen in "More": the Acc tool places it.
    pub more_pick: Option<String>,
    pub hud: CreatorHud,
    pub status: String,
    /// Studio's custom parts folder for Export to Studio (None in automated runs).
    pub studio_custom: Option<PathBuf>,
    /// The picture the Decal tool puts on faces: (file name, PNG).
    pub decal: Option<(String, Png)>,
    pub hover: Option<(Vec3, Vec3, Option<usize>)>,
    /// What the Light tool makes: a round or square spot this wide, or (`All`) the faces that are there.
    pub light: Lamp,
    pub light_size: f32,
}

impl Creator {
    pub fn new(pd_root: Option<PathBuf>, studio_custom: Option<PathBuf>) -> Creator {
        let more = pd_root.as_ref().map(|r| read_accessories(r)).unwrap_or_default();
        Creator {
            elems: Vec::new(),
            sel: Vec::new(),
            mode: PdMode::Shape,
            tool: Tool::Brick,
            brick: BrickType::Brick,
            height: 24.0,
            stud: StudType::Regular,
            bottom: BottomType::Tube,
            acc: AccType::Axle,
            hole: HoleType::TechPin,
            erase: EraseMode::Shape,
            cut: CutMode::Fill,
            erase_size: Vec3::new(20.0, 8.0, 20.0),
            filter: ElemFilter::Stud,
            grid: Grid::Medium,
            snap: true,
            unit: LengthUnit::Stud,
            color: 15,
            cam: Camera { target: Vec3::new(0.0, -12.0, 0.0), yaw: 0.65, pitch: 0.55, dist: 360.0, ..Camera::default() },
            gpu: None,
            rect: Rect::from_min_size(Pos2::ZERO, EVec2::new(800.0, 600.0)),
            lib: None,
            mesh_dirty: true,
            rev: 0,
            names: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            clipboard: Vec::new(),
            drag: None,
            ghost: None,
            show_welcome: true,
            show_wizard: false,
            show_import: false,
            show_export: false,
            show_more: false,
            show_ground: true,
            import_search: String::new(),
            import_fit: 4.0,
            export: ExportForm { name: String::new(), file: String::new(), bl_item: String::new(), selected_only: false, to_studio: studio_custom.is_some(), overwrite: false, error: String::new() },
            path: None,
            desc: String::new(),
            dirty: false,
            icons: HashMap::new(),
            previews: HashMap::new(),
            pd_root,
            more,
            more_pick: None,
            hud: CreatorHud::default(),
            status: String::new(),
            studio_custom,
            decal: None,
            hover: None,
            light: Lamp { faces: Faces::Round, area: None, color: [255; 3], strength: 30.0, on: false, name: "Light".into() },
            light_size: 8.0,
        }
    }

    pub fn grid_unit(&self) -> Vec3 {
        if self.snap { self.grid.unit() } else { Vec3::ZERO }
    }

    pub fn push_undo(&mut self) {
        self.undo.push(self.elems.clone());
        if self.undo.len() > crate::UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn changed(&mut self) {
        self.mesh_dirty = true;
        self.dirty = true;
        let n = self.elems.len();
        self.sel.retain(|(i, _)| *i < n);
    }

    pub fn undo(&mut self) {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.elems, prev));
            self.sel.clear();
            self.changed();
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.elems, next));
            self.sel.clear();
            self.changed();
        }
    }

    pub fn selected(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.sel.iter().map(|s| s.0).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Bounding box of the selection, or of everything.
    pub fn bounds(&self, only_sel: bool) -> Option<Aabb> {
        let idx: Vec<usize> = if only_sel { self.selected() } else { (0..self.elems.len()).collect() };
        let mut b = Aabb::empty();
        for i in idx {
            if let Some(e) = self.elems.get(i) {
                b.add(e.min);
                b.add(e.max);
            }
        }
        (!b.is_empty()).then_some(b)
    }

    pub fn delete_selection(&mut self) {
        if self.sel.is_empty() {
            return;
        }
        self.push_undo();
        let mut whole: Vec<usize> = Vec::new();
        for (i, p) in self.sel.clone() {
            match (p, self.elems.get_mut(i).map(|e| &mut e.kind)) {
                (Piece::Studs, Some(Kind::Body { studs, .. })) => *studs = None,
                (Piece::Bottom, Some(Kind::Body { bottom, .. })) => *bottom = None,
                _ => whole.push(i),
            }
        }
        whole.sort_unstable_by(|a, b| b.cmp(a));
        whole.dedup();
        for i in whole {
            self.elems.remove(i);
        }
        self.sel.clear();
        self.changed();
    }

    pub fn move_selection(&mut self, d: Vec3) {
        self.move_by(d, true);
    }

    /// Moves the selection; `undo` false while a field is being dragged (one undo per drag).
    pub fn move_by(&mut self, d: Vec3, undo: bool) {
        let idx = self.selected();
        if idx.is_empty() {
            return;
        }
        if undo {
            self.push_undo();
        }
        for i in idx {
            self.elems[i].translate(d);
        }
        self.changed();
    }

    /// Quarter turn of the selection about the vertical axis through its centre.
    pub fn rotate_selection(&mut self, ccw: bool) {
        let idx = self.selected();
        let Some(b) = self.bounds(true) else { return };
        self.push_undo();
        let c = b.center();
        let a = if ccw { -std::f32::consts::FRAC_PI_2 } else { std::f32::consts::FRAC_PI_2 };
        let r = Mat4::from_translation(Vec3::new(c.x, 0.0, c.z)) * Mat4::from_rotation_y(a) * Mat4::from_translation(Vec3::new(-c.x, 0.0, -c.z));
        for i in idx {
            let e = &mut self.elems[i];
            let (p, q) = (r.transform_point3(e.min), r.transform_point3(e.max));
            // Round away the floating point error so corners stay on the grid.
            e.min = (p.min(q) * 1000.0).round() / 1000.0;
            e.max = (p.max(q) * 1000.0).round() / 1000.0;
            e.dir = r.transform_vector3(e.dir).round();
            e.m = r * e.m;
        }
        self.changed();
    }

    /// Mirror the selection (or everything) left-right (`ax` 0) or front-back (`ax` 2).
    pub fn mirror(&mut self, ax: usize) {
        let all = self.sel.is_empty();
        let idx: Vec<usize> = if all { (0..self.elems.len()).collect() } else { self.selected() };
        let Some(b) = self.bounds(!all) else { return };
        self.push_undo();
        let c = b.center()[ax];
        let mut s = Vec3::ONE;
        s[ax] = -1.0;
        let r = Mat4::from_translation(unit(ax) * c) * Mat4::from_scale(s) * Mat4::from_translation(-unit(ax) * c);
        for i in idx {
            let e = &mut self.elems[i];
            let (p, q) = (r.transform_point3(e.min), r.transform_point3(e.max));
            e.min = p.min(q);
            e.max = p.max(q);
            e.dir = r.transform_vector3(e.dir);
            e.m = r * e.m;
        }
        self.changed();
    }

    pub fn duplicate(&mut self) {
        let idx = self.selected();
        if idx.is_empty() {
            return;
        }
        self.push_undo();
        let off = Vec3::new(20.0, 0.0, 0.0);
        let start = self.elems.len();
        for i in idx {
            let mut e = self.elems[i].clone();
            e.translate(off);
            self.elems.push(e);
        }
        self.sel = (start..self.elems.len()).map(|i| (i, Piece::Whole)).collect();
        self.changed();
    }

    pub fn copy(&mut self) {
        self.clipboard = self.selected().into_iter().map(|i| self.elems[i].clone()).collect();
    }

    pub fn paste(&mut self) {
        if self.clipboard.is_empty() {
            return;
        }
        self.push_undo();
        let start = self.elems.len();
        for mut e in self.clipboard.clone() {
            e.translate(Vec3::new(20.0, 0.0, 20.0));
            self.elems.push(e);
        }
        self.sel = (start..self.elems.len()).map(|i| (i, Piece::Whole)).collect();
        self.changed();
    }

    /// Sets the size of the one selected element, keeping its left, front and bottom.
    pub fn set_size(&mut self, size: Vec3, undo: bool) {
        let idx = self.selected();
        if idx.len() != 1 || matches!(self.elems[idx[0]].kind, Kind::Import(_)) {
            return;
        }
        if undo {
            self.push_undo();
        }
        let e = &mut self.elems[idx[0]];
        // What is flat, such as a decal or a light, stays flat.
        let was = e.size();
        let s = Vec3::select(was.cmplt(Vec3::ONE), was, size.max(Vec3::ONE));
        let bottom = e.max.y;
        e.max.x = e.min.x + s.x;
        e.max.z = e.min.z + s.z;
        e.min.y = bottom - s.y;
        self.changed();
    }

    /// Boolean operations of the Select tool between the first selected element and the others.
    pub fn csg(&mut self, op: Csg) -> String {
        let idx = self.selected();
        if idx.len() < 2 {
            return "Select two or more components first".into();
        }
        if op == Csg::Union {
            return format!("{} components belong to one part (they export together)", idx.len());
        }
        self.push_undo();
        let first = self.elems[idx[0]].clone();
        let others: Vec<Bx> = idx[1..].iter().map(|&i| (self.elems[i].min, self.elems[i].max)).collect();
        let mut keep: Vec<Elem> = vec![first.clone()];
        for b in &others {
            let mut next = Vec::new();
            for e in keep {
                let eb = (e.min, e.max);
                let boxes = if op == Csg::Intersect { intersect(eb, *b).into_iter().collect() } else { subtract(eb, *b) };
                next.extend(split_into(&e, boxes));
            }
            keep = next;
        }
        let mut extra = Vec::new();
        if op == Csg::Difference {
            for &i in &idx[1..] {
                let e = self.elems[i].clone();
                extra.extend(split_into(&e, subtract((e.min, e.max), (first.min, first.max))));
            }
        }
        let mut rm: Vec<usize> = if op == Csg::Difference { idx.clone() } else { vec![idx[0]] };
        rm.sort_unstable_by(|a, b| b.cmp(a));
        for i in rm {
            self.elems.remove(i);
        }
        let start = self.elems.len();
        self.elems.extend(keep);
        self.elems.extend(extra);
        self.sel = (start..self.elems.len()).map(|i| (i, Piece::Whole)).collect();
        self.changed();
        format!("{} done", crate::i18n::t(op.label()))
    }

    pub fn new_design(&mut self) {
        self.elems.clear();
        self.sel.clear();
        self.undo.clear();
        self.redo.clear();
        self.path = None;
        self.desc.clear();
        self.dirty = false;
        self.mesh_dirty = true;
    }

    /// The design as a .part file: element lines, the geometry (for other LDraw programs) and
    /// any imported meshes as sub-files.
    pub fn text(&self) -> String {
        let name = self.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "untitled.part".into());
        let desc = if self.desc.is_empty() { "Brick Creator part" } else { &self.desc };
        let mut s = format!("0 FILE {name}\n0 Description: {desc}\n0 Name: {name}\n0 Author: BrickCraft\n0 BFC CERTIFY CCW\n");
        for e in &self.elems {
            s.push_str(&elem_line(e));
            s.push('\n');
        }
        let cuts = cuts_of(&self.elems);
        for e in &self.elems {
            for (_, t) in pieces(e, &cuts) {
                transform_text(&t, Mat4::IDENTITY, e.color, &|_| None, &mut s, 0);
            }
        }
        s.push_str("0 NOFILE\n");
        if let Some(lib) = &self.lib {
            for e in &self.elems {
                if let Kind::Import(n) = &e.kind {
                    let key = norm_name(n);
                    if let (true, Some(b)) = (key.starts_with("bc-import-"), lib.custom.get(&key)) {
                        let _ = write!(s, "0 FILE {key}\n{}\n0 NOFILE\n", String::from_utf8_lossy(b).trim_end());
                    }
                }
            }
        }
        s
    }
}

fn read_accessories(root: &Path) -> Vec<(String, Vec<String>)> {
    let Ok(text) = std::fs::read_to_string(root.join("primitives").join("accessories.txt")) else { return Vec::new() };
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(rest) = l.strip_prefix("!!NAME:") {
            out.push((rest.split(':').next().unwrap_or("").trim().to_string(), Vec::new()));
        } else if let Some(last) = out.last_mut() {
            last.1.push(l.to_string());
        }
    }
    out
}

/// PartDesigner's install folder: the path Studio recorded, else the usual place.
pub fn find_pd_root() -> Option<PathBuf> {
    let recorded = std::env::var("LOCALAPPDATA").ok().and_then(|d| std::fs::read_to_string(Path::new(&d).join("Stud.io").join("partDesignerPath.txt")).ok());
    recorded.map(|s| PathBuf::from(s.trim())).into_iter().chain([PathBuf::from("C:/Program Files/PartDesigner")]).find(|p| p.join("primitives").is_dir())
}

/// A PartDesigner primitive (`_name.part`) from its folders, read where it is.
pub fn pd_file(root: &Path, name: &str) -> Option<Vec<u8>> {
    let n = norm_name(name);
    ["system", "parts", "p", "conn", "punch", ""].iter().find_map(|d| std::fs::read(root.join("primitives").join(d).join(&n)).ok())
}



fn clean_import_name(stem: &str) -> String {
    let s: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    format!("bc-import-{s}.dat")
}

// ---------------------------------------------------------------- the App side

impl App {


















    fn cr_viewport(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        self.creator.rect = rect;
        self.creator.hud.viewport = true;
        let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
        if resp.dragged_by(egui::PointerButton::Secondary) && !shift {
            let d = resp.drag_delta();
            let cam = &mut self.creator.cam;
            cam.yaw += d.x * crate::ORBIT_RAD_PER_PX;
            cam.pitch = (cam.pitch + d.y * crate::ORBIT_RAD_PER_PX).clamp(-1.55, 1.55);
        }
        if resp.dragged_by(egui::PointerButton::Middle) || resp.dragged_by(egui::PointerButton::Secondary) && shift {
            let d = resp.drag_delta();
            self.creator.cam.pan(d.x, d.y, rect.height());
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.creator.cam.dist = (self.creator.cam.dist * (1.0 - scroll * crate::ZOOM_PER_SCROLL)).clamp(20.0, 20000.0);
            }
        }
        let hover = resp.hover_pos();
        self.creator.hover = hover.and_then(|h| {
            let (o, d) = self.cr_ray(h);
            self.cr_pick(o, d)
        });
        self.cr_input(&resp, hover, shift || ctrl);

        // The mesh is rebuilt only when the design, the selection or the drag preview changes.
        let rebuild = self.creator.mesh_dirty || self.creator.ghost.is_some() || self.creator.gpu.is_none();
        if self.creator.mesh_dirty || self.creator.lib.is_none() {
            self.cr_regenerate();
        }
        let items = if rebuild { self.cr_view_items() } else { Vec::new() };
        if let Some(rs) = frame.wgpu_render_state() {
            let dark = self.dark;
            let cr = &mut self.ed.creator;
            let gpu = cr.gpu.get_or_insert_with(|| Gpu::new(rs));
            if rebuild {
                let lib = cr.lib.as_mut().unwrap();
                let mut mesh = render::build_mesh(lib, &items, true);
                if cr.show_ground {
                    render::add_ground_grid(&mut mesh, 16, 0.0, crate::look::grid_rgba(dark));
                }
                gpu.upload(rs, &mesh);
            }
            cr.mesh_dirty = false;
            let ppp = ui.ctx().pixels_per_point();
            let size = [(rect.width() * ppp).round() as u32, (rect.height() * ppp).round() as u32];
            let vp = cr.cam.view_proj(rect.width() / rect.height().max(1.0));
            let id = gpu.render(rs, size, vp, crate::look::viewport_rgb(dark));
            ui.painter().image(id, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        self.cr_overlays(ui, rect, hover);
    }






    fn cr_overlays(&mut self, ui: &mut egui::Ui, rect: Rect, hover: Option<Pos2>) {
        let painter = ui.painter_at(rect);
        let text = ui.visuals().text_color();
        // The face under the mouse and the snapped point a tool would use.
        if let (Some((p, n, hit)), true) = (self.creator.hover, self.creator.drag.is_none() && !matches!(self.creator.tool, Tool::Select | Tool::Light)) {
            if let Some(s) = self.cr_to_screen(self.cr_anchor(p, n)) {
                painter.circle_stroke(s, 5.0, egui::Stroke::new(1.5, ACCENT));
            }
            if let Some(e) = hit.and_then(|i| self.creator.elems.get(i)) {
                let ax = axis_of(n);
                let (ua, va) = ((ax + 1) % 3, (ax + 2) % 3);
                let at = if n[ax] < 0.0 { e.min[ax] } else { e.max[ax] };
                let corner = |u: f32, v: f32| {
                    let mut q = Vec3::ZERO;
                    q[ax] = at;
                    q[ua] = u;
                    q[va] = v;
                    q
                };
                let pts: Vec<Pos2> = [corner(e.min[ua], e.min[va]), corner(e.max[ua], e.min[va]), corner(e.max[ua], e.max[va]), corner(e.min[ua], e.max[va])]
                    .iter()
                    .filter_map(|q| self.cr_to_screen(*q))
                    .collect();
                if pts.len() == 4 {
                    painter.add(egui::Shape::closed_line(pts, egui::Stroke::new(1.5, ACCENT.gamma_multiply(0.8))));
                }
            }
        }
        for (_, _, s) in self.cr_handles() {
            let r = Rect::from_center_size(s, EVec2::splat(9.0));
            painter.rect_filled(r, 1.0, Color32::WHITE);
            painter.rect_stroke(r, 1.0, egui::Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
        }
        if let (Some(ds), Some(h)) = (&self.creator.drag, hover) {
            if ds.box_select {
                let r = Rect::from_two_pos(ds.press, h);
                painter.rect_filled(r, 0.0, ACCENT.gamma_multiply(0.15));
                painter.rect_stroke(r, 0.0, egui::Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
            }
        }
        // Connectivity mode: every connection point the geometry gives.
        if self.creator.mode == PdMode::Conn {
            let cols = [Color32::from_rgb(250, 200, 20), Color32::from_rgb(60, 150, 255), Color32::from_rgb(70, 210, 90), Color32::from_rgb(190, 90, 230)];
            for i in 0..self.creator.elems.len() {
                for c in self.cr_conns(i) {
                    if let Some(s) = self.cr_to_screen(c.pos) {
                        let k = match c.kind {
                            ConnKind::Stud => 0,
                            ConnKind::AntiStud => 1,
                            ConnKind::Pin | ConnKind::Axle | ConnKind::Bar => 2,
                            ConnKind::PinHole | ConnKind::AxleHole | ConnKind::Hinge | ConnKind::Clip | ConnKind::Joint(..) => 3,
                        };
                        painter.circle_filled(s, 4.0, cols[k]);
                    }
                }
            }
            for (k, l) in ["Stud", "Anti-stud", "Pin / axle", "Pin / axle hole"].iter().enumerate() {
                let at = rect.right_top() + EVec2::new(-150.0, 14.0 + 18.0 * k as f32);
                painter.circle_filled(at, 5.0, cols[k]);
                painter.text(at + EVec2::new(12.0, 0.0), egui::Align2::LEFT_CENTER, *l, egui::FontId::proportional(13.0), text);
            }
        }
        let hint = match self.creator.tool {
            Tool::Select => "Click to select  |  drag to move  |  white squares resize  |  drag on empty space: box select  |  Del delete",
            Tool::Element => "Click a component to pick its studs, bottoms or accessories  |  Del removes them",
            Tool::Brick => "Drag on the ground or a top face to draw  |  height in the bar above",
            Tool::Stud => "Drag on the ground or a top face to draw studs",
            Tool::Bottom => "Click a brick to change its bottoms, or drag on the ground",
            Tool::Acc => "Click a face to add, drag outward for longer axles and handles",
            Tool::Hole => "Click a face: wall-thickness hole  |  drag: through-hole",
            Tool::Eraser => "Click or drag over components to erase",
            Tool::Decal => "Click a face to put the chosen picture on it (Eraser > Texture removes it)",
            Tool::Light => "Click the spot that should light up  |  the bar above has its name, colour and strength",
        };
        painter.text(rect.left_bottom() + EVec2::new(12.0, -10.0), egui::Align2::LEFT_BOTTOM, format!("{hint}  |  right-drag orbit, middle-drag pan, wheel zoom"), egui::FontId::proportional(12.0), text.gamma_multiply(0.75));
    }

    fn cr_icon(&mut self, ctx: &egui::Context, name: &'static str) -> Option<egui::TextureHandle> {
        if let Some(t) = self.creator.icons.get(name) {
            return Some(t.clone());
        }
        let img = crate::icons::creator_icon(name)?;
        let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
        let t = ctx.load_texture(format!("pd-{name}"), ci, egui::TextureOptions::LINEAR);
        self.creator.icons.insert(name, t.clone());
        Some(t)
    }

    /// An icon button with its label under it (PartDesigner's tool column style).
    #[allow(clippy::too_many_arguments)]
    fn cr_icon_button(&mut self, ui: &mut egui::Ui, icon: &'static str, label: &str, on: bool, hint: &str, size: f32, enabled: bool) -> bool {
        let tex = self.cr_icon(ui.ctx(), icon);
        let tint = if self.dark || on { Color32::WHITE } else { Color32::from_gray(40) };
        let w = (size + 26.0).max(56.0);
        let (rect, resp) = ui.allocate_exact_size(EVec2::new(w, size + if label.is_empty() { 10.0 } else { 24.0 }), if enabled { Sense::click() } else { Sense::hover() });
        let (sel_fill, hov_fill, text) = (ACCENT, ui.visuals().widgets.hovered.weak_bg_fill, ui.visuals().text_color());
        if on {
            ui.painter().rect_filled(rect, 4.0, sel_fill);
        } else if resp.hovered() && enabled {
            ui.painter().rect_filled(rect, 4.0, hov_fill);
        }
        let alpha = if enabled { 1.0 } else { 0.35 };
        let ir = Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 5.0 + size / 2.0), EVec2::splat(size));
        if let Some(t) = tex {
            ui.painter().image(t.id(), ir, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint.gamma_multiply(alpha));
        }
        if !label.is_empty() {
            let col = if on { Color32::WHITE } else { text.gamma_multiply(alpha) };
            ui.painter().text(Pos2::new(rect.center().x, rect.bottom() - 9.0), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(11.0), col);
        }
        let resp = resp.on_hover_text(hint);
        enabled && resp.clicked()
    }



    fn cr_tool_column(&mut self, ui: &mut egui::Ui) {
        let conn = self.creator.mode == PdMode::Conn;
        let tools: Vec<Tool> = if conn { Tool::CONN.to_vec() } else { Tool::SHAPE.to_vec() };
        let mut n = 0;
        ui.add_space(6.0);
        ui.vertical_centered(|ui| {
            for t in tools {
                let on = self.creator.tool == t;
                if self.cr_icon_button(ui, t.icon(conn), crate::i18n::t(t.label()), on, t.hint(), 24.0, true) {
                    self.cr_set_tool(t);
                }
                n += 1;
                ui.add_space(2.0);
            }
        });
        self.creator.hud.tool_buttons = n;
    }

    /// The bar under the mode tabs: options of the current tool, colour and position.
    fn cr_sub_toolbar(&mut self, ui: &mut egui::Ui) {
        self.creator.hud.sub_toolbar = true;
        let conn = self.creator.mode == PdMode::Conn;
        ui.horizontal(|ui| {
            ui.set_min_height(52.0);
            macro_rules! choices {
                ($field:ident, $list:expr) => {
                    for &v in $list.iter() {
                        let on = self.creator.$field == v;
                        if self.cr_icon_button(ui, v.icon(), crate::i18n::t(v.label()), on, v.hint(), 28.0, true) {
                            self.creator.$field = v;
                            self.creator.more_pick = None;
                        }
                    }
                };
            }
            match self.creator.tool {
                Tool::Select => {
                    for &g in Grid::ALL {
                        let on = self.creator.grid == g;
                        if self.cr_icon_button(ui, g.icon(), crate::i18n::t(g.label()), on, g.hint(), 24.0, true) {
                            self.creator.grid = g;
                        }
                    }
                    let on = self.creator.snap;
                    if self.cr_icon_button(ui, "sel-snap", "Snap", on, "Snap to grid", 24.0, true) {
                        self.creator.snap = !self.creator.snap;
                    }
                    ui.separator();
                    let ok = self.creator.selected().len() >= 2;
                    for &op in Csg::ALL {
                        if self.cr_icon_button(ui, op.icon(), crate::i18n::t(op.label()), false, op.hint(), 24.0, ok) {
                            self.creator.status = self.creator.csg(op);
                        }
                    }
                }
                Tool::Element => choices!(filter, ElemFilter::ALL),
                Tool::Brick => {
                    for &v in BrickType::ALL {
                        let on = self.creator.brick == v;
                        if self.cr_icon_button(ui, v.icon(), crate::i18n::t(v.label()), on, v.hint(), 28.0, true) {
                            self.creator.brick = v;
                            self.creator.height = v.height();
                        }
                    }
                    ui.separator();
                    ui.label("Y");
                    let k = self.creator.unit.per_ldu();
                    let mut h = self.creator.height * k;
                    if ui.add(egui::DragValue::new(&mut h).speed(0.05).range((8.0 * k)..=(960.0 * k)).max_decimals(3)).on_hover_text("Height of what you draw").changed() {
                        self.creator.height = (h / k).max(8.0);
                    }
                    ui.label(crate::i18n::t(self.creator.unit.label()));
                }
                Tool::Stud => choices!(stud, StudType::ALL),
                Tool::Bottom => {
                    let list = if conn { [BottomType::Empty, BottomType::Tube, BottomType::Post] } else { [BottomType::Tube, BottomType::Post, BottomType::Tooth] };
                    choices!(bottom, list);
                }
                Tool::Acc => {
                    let list: Vec<AccType> = if conn { vec![AccType::Axle, AccType::Pin] } else { AccType::ALL.to_vec() };
                    choices!(acc, list);
                    let more_on = self.creator.more_pick.is_some();
                    let hint = if conn { "More accessory connectivities" } else { "More accessory components" };
                    let has = !self.creator.more.is_empty();
                    if self.cr_icon_button(ui, "acc-more", "More", more_on, hint, 28.0, has) {
                        self.creator.show_more = true;
                    }
                    if let Some(p) = &self.creator.more_pick {
                        ui.label(format!("Placing {p}"));
                    }
                }
                Tool::Hole => {
                    let list: Vec<HoleType> = if conn { vec![HoleType::Axle, HoleType::TechPin, HoleType::Round] } else { HoleType::ALL.to_vec() };
                    choices!(hole, list);
                }
                Tool::Eraser => {
                    choices!(erase, EraseMode::ALL);
                    if self.creator.erase == EraseMode::Shape {
                        ui.separator();
                        for &m in CutMode::ALL {
                            if ui.selectable_label(self.creator.cut == m, crate::i18n::t(m.label())).on_hover_text(m.hint()).clicked() {
                                self.creator.cut = m;
                            }
                        }
                        ui.separator();
                        ui.label(crate::i18n::t("Size"));
                        let k = self.creator.unit.per_ldu();
                        for (i, axis) in [0usize, 2, 1].into_iter().enumerate() {
                            if i > 0 {
                                ui.label("x");
                            }
                            let mut v = self.creator.erase_size[axis] * k;
                            if ui.add(egui::DragValue::new(&mut v).speed(0.05).range(k..=(400.0 * k)).max_decimals(2)).changed() {
                                self.creator.erase_size[axis] = (v / k).max(1.0);
                            }
                        }
                        ui.label(crate::i18n::t(self.creator.unit.label()));
                    }
                }
                Tool::Decal => {
                    if ui.button(crate::i18n::t("Choose picture…")).clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg", "bmp", "gif"]).pick_file() {
                            match self.cr_load_decal(&p) {
                                Ok(()) => self.creator.status = "Click a face to put the picture on it".into(),
                                Err(e) => self.creator.status = e,
                            }
                        }
                    }
                    ui.label(match &self.creator.decal {
                        Some((n, _)) => format!("{n}: click a face"),
                        None => "Choose a picture, then click a face".into(),
                    });
                }
                Tool::Light => {
                    for (f, what) in [(Faces::Round, "A round spot"), (Faces::Square, "A square spot"), (Faces::All, "The faces there")] {
                        ui.selectable_value(&mut self.creator.light.faces, f, crate::i18n::t(what));
                    }
                    if self.creator.light.faces != Faces::All {
                        let k = self.creator.unit.per_ldu();
                        let mut v = self.creator.light_size * k;
                        if ui.add(egui::DragValue::new(&mut v).speed(0.02).range(k..=(400.0 * k)).max_decimals(2)).on_hover_text(crate::i18n::t("Size")).changed() {
                            self.creator.light_size = v / k;
                        }
                    }
                }
            }
            ui.separator();
            // The chosen light, or the next one.
            let one = self.creator.selected();
            let i = one.first().copied().filter(|i| one.len() == 1 && self.creator.elems[*i].lamp().is_some());
            if i.is_some() || self.creator.tool == Tool::Light {
                let was = i.map_or_else(|| self.creator.light.clone(), |i| self.creator.elems[i].lamp().unwrap());
                let mut l = was.clone();
                crate::lamp::fields(ui, &mut l, 110.0);
                // Dragging a number, picking a colour or typing a name is one undo step.
                let held = ui.input(|i| i.pointer.any_down()) || ui.ctx().egui_wants_keyboard_input();
                let new = l != was;
                match i {
                    Some(i) if new => {
                        if !self.lamp_ui.drag {
                            self.creator.push_undo();
                        }
                        self.creator.elems[i].set_lamp(l);
                        self.creator.changed();
                    }
                    None => self.creator.light = l,
                    _ => {}
                }
                self.lamp_ui.drag = held && (self.lamp_ui.drag || new);
                ui.separator();
            }
            // Colour of new components (and of the selection). A new light has its own, above.
            let lights = self.creator.tool == Tool::Light;
            for c in [15u32, 0, 4, 1, 14, 2, 71, 72, 19, 25, 70, 5].into_iter().filter(|_| !lights) {
                let rgba = self.lib.colours.get(c).rgba;
                let (r, resp) = ui.allocate_exact_size(EVec2::splat(16.0), Sense::click());
                ui.painter().rect_filled(r, 3.0, Color32::from_rgb(rgba[0], rgba[1], rgba[2]));
                if self.creator.color == c {
                    ui.painter().rect_stroke(r.expand(1.5), 3.0, egui::Stroke::new(2.0, ACCENT), egui::StrokeKind::Outside);
                }
                if resp.on_hover_text(self.lib.colours.name(c)).clicked() {
                    self.creator.color = c;
                    let idx = self.creator.selected();
                    if !idx.is_empty() {
                        self.creator.push_undo();
                        for i in idx {
                            let e = &mut self.ed.creator.elems[i];
                            match e.lamp() {
                                Some(l) => e.set_lamp(Lamp { color: [rgba[0], rgba[1], rgba[2]], ..l }),
                                None => e.color = c,
                            }
                        }
                        self.creator.changed();
                    }
                }
            }
            // Absolute position of the selection: centre X / Z, bottom height above the ground.
            if let Some(b) = self.creator.bounds(true) {
                ui.separator();
                ui.label(crate::i18n::t("Absolute"));
                let k = self.creator.unit.per_ldu();
                let mut p = [b.center().x * k, -b.max.y * k, b.center().z * k];
                let before = p;
                let mut first = false;
                for (l, v) in ["X", "Y", "Z"].iter().zip(p.iter_mut()) {
                    ui.label(*l);
                    let r = ui.add(egui::DragValue::new(v).speed(0.05).max_decimals(3));
                    first |= r.drag_started() || (r.changed() && !r.dragged());
                }
                if p != before {
                    let d = Vec3::new((p[0] - before[0]) / k, -(p[1] - before[1]) / k, (p[2] - before[2]) / k);
                    self.creator.move_by(d, first);
                }
            }
        });
    }

    fn cr_status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let n = self.creator.elems.len();
            let s = self.creator.selected().len();
            ui.label(if s > 0 {
                format!("{s} selected")
            } else if n == 1 {
                "1 total component".into()
            } else {
                format!("{n} total components")
            });
            ui.separator();
            ui.label(crate::i18n::t("Size:"));
            self.creator.hud.size_field = true;
            let k = self.creator.unit.per_ldu();
            match self.creator.bounds(s > 0) {
                Some(b) => {
                    let sz = b.max - b.min;
                    let mut v = [sz.x * k, sz.z * k, sz.y * k];
                    let before = v;
                    let editable = s == 1;
                    let mut first = false;
                    for (i, x) in v.iter_mut().enumerate() {
                        if i > 0 {
                            ui.label("x");
                        }
                        let r = ui.add_enabled(editable, egui::DragValue::new(x).speed(0.05).max_decimals(2));
                        first |= r.drag_started() || (r.changed() && !r.dragged());
                    }
                    if editable && v != before {
                        self.creator.set_size(Vec3::new(v[0] / k, v[2] / k, v[1] / k), first);
                    }
                }
                None => {
                    ui.label("0 x 0 x 0");
                }
            }
            egui::ComboBox::from_id_salt("pd-unit").selected_text(self.creator.unit.label()).width(56.0).show_ui(ui, |ui| {
                for &u in LengthUnit::ALL {
                    ui.selectable_value(&mut self.creator.unit, u, crate::i18n::t(u.label()));
                }
            });
            ui.separator();
            let title = self.creator.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Untitled part".into());
            ui.label(format!("{title}{}", if self.creator.dirty { " •" } else { "" }));
            ui.separator();
            ui.label(&self.creator.status);
        });
    }


    fn cr_text_icon_button(&mut self, ui: &mut egui::Ui, icon: &'static str, label: &str) -> bool {
        let tint = if self.dark { Color32::WHITE } else { Color32::from_gray(40) };
        match self.cr_icon(ui.ctx(), icon) {
            Some(t) => ui.add(egui::Button::image_and_text(egui::Image::new(&t).fit_to_exact_size(EVec2::splat(16.0)).tint(tint), label)).clicked(),
            None => ui.button(label).clicked(),
        }
    }

    pub fn creator_ui(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.creator.hud.mode_tabs = true;
        self.chrome(ui);
        let t = crate::look::current(&ctx);
        egui::Panel::top("pd-sub").frame(egui::Frame::NONE.fill(t.panel_header).inner_margin(egui::Margin::symmetric(12, 4)).stroke(egui::Stroke::new(1.0, t.border))).show_separator_line(false).show(ui, |ui| self.cr_sub_toolbar(ui));
        egui::Panel::bottom("pd-status").show(ui, |ui| {
            self.hud.status_bar = true;
            self.cr_status_bar(ui);
        });
        egui::Panel::left("pd-tools").default_size(76.0).resizable(false).show(ui, |ui| self.cr_tool_column(ui));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.cr_viewport(ui, frame));
        self.cr_windows(&ctx);
    }

    pub fn creator_keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let sc = KeyboardShortcut::new;
        let fire = |s: KeyboardShortcut| ctx.input_mut(|i| i.consume_shortcut(&s));
        if fire(sc(Modifiers::COMMAND, Key::Z)) {
            self.creator.undo();
        }
        if fire(sc(Modifiers::COMMAND, Key::Y)) || fire(sc(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)) {
            self.creator.redo();
        }
        if fire(sc(Modifiers::COMMAND | Modifiers::ALT, Key::S)) {
            self.cr_save(true);
        }
        if fire(sc(Modifiers::COMMAND, Key::S)) {
            self.cr_save(false);
        }
        if fire(sc(Modifiers::COMMAND, Key::O)) {
            self.cr_open_dialog();
        }
        if fire(sc(Modifiers::COMMAND, Key::N)) {
            self.cr_new();
        }
        let (ev_copy, ev_cut, ev_paste) = crate::clipboard_events(ctx);
        if fire(sc(Modifiers::COMMAND, Key::C)) || ev_copy {
            self.creator.copy();
            // Text on the system clipboard, so the next Ctrl+V reaches the program.
            ctx.copy_text("BrickCraft Brick Creator elements".into());
        }
        if fire(sc(Modifiers::COMMAND, Key::X)) || ev_cut {
            self.creator.copy();
            ctx.copy_text("BrickCraft Brick Creator elements".into());
            self.creator.delete_selection();
        }
        if fire(sc(Modifiers::COMMAND, Key::V)) || ev_paste {
            self.creator.paste();
        }
        if fire(sc(Modifiers::COMMAND, Key::D)) {
            self.creator.duplicate();
        }
        if fire(sc(Modifiers::COMMAND, Key::A)) {
            self.creator.sel = (0..self.creator.elems.len()).map(|i| (i, Piece::Whole)).collect();
            self.creator.mesh_dirty = true;
        }
        if fire(sc(Modifiers::COMMAND, Key::B)) {
            self.creator.show_ground = !self.creator.show_ground;
            self.creator.mesh_dirty = true;
        }
        if fire(sc(Modifiers::NONE, Key::Tab)) {
            let m = if self.creator.mode == PdMode::Shape { PdMode::Conn } else { PdMode::Shape };
            self.cr_set_mode(m);
        }
        // KeyboardShortCutManager defaults: V select, M brick, O stud, H hole.
        for (k, t) in [(Key::V, Tool::Select), (Key::M, Tool::Brick), (Key::O, Tool::Stud), (Key::H, Tool::Hole)] {
            if fire(sc(Modifiers::NONE, k)) {
                self.cr_set_tool(t);
            }
        }
        if fire(sc(Modifiers::NONE, Key::Delete)) || fire(sc(Modifiers::NONE, Key::Backspace)) {
            self.creator.delete_selection();
        }
        if fire(sc(Modifiers::NONE, Key::Escape)) {
            if self.creator.drag.is_some() || self.creator.more_pick.is_some() {
                self.creator.drag = None;
                self.creator.ghost = None;
                self.creator.more_pick = None;
            } else {
                self.creator.sel.clear();
            }
            self.creator.mesh_dirty = true;
        }
        if fire(sc(Modifiers::NONE, Key::F)) {
            self.cr_fit();
        }
        // A / D turn about the vertical axis (R too); arrows move by the grid, camera-relative.
        if fire(sc(Modifiers::NONE, Key::D)) || fire(sc(Modifiers::NONE, Key::R)) {
            self.creator.rotate_selection(false);
        }
        if fire(sc(Modifiers::NONE, Key::A)) {
            self.creator.rotate_selection(true);
        }
        let g = self.creator.grid.unit().x;
        let d = self.creator.cam.dir();
        let (fwd, right) = if d.x.abs() > d.z.abs() { (Vec3::X * -d.x.signum(), Vec3::Z * -d.x.signum()) } else { (Vec3::Z * -d.z.signum(), Vec3::X * d.z.signum()) };
        for (k, v) in [(Key::ArrowLeft, -right), (Key::ArrowRight, right), (Key::ArrowUp, fwd), (Key::ArrowDown, -fwd)] {
            if fire(sc(Modifiers::NONE, k)) {
                self.creator.move_selection(v * g);
            }
            if fire(sc(Modifiers::SHIFT, k)) {
                self.creator.move_selection(v * 20.0);
            }
        }
        if fire(sc(Modifiers::NONE, Key::PageUp)) {
            self.creator.move_selection(Vec3::new(0.0, -8.0, 0.0));
        }
        if fire(sc(Modifiers::NONE, Key::PageDown)) {
            self.creator.move_selection(Vec3::new(0.0, 8.0, 0.0));
        }
    }

    // ------------------------------------------------------------ windows

    fn cr_windows(&mut self, ctx: &egui::Context) {
        if self.creator.show_welcome {
            self.cr_welcome(ctx);
        }
        if self.creator.show_wizard {
            let mut open = true;
            let mut chosen = None;
            egui::Window::new("Create New").collapsible(false).resizable(true).open(&mut open).anchor(egui::Align2::CENTER_CENTER, EVec2::ZERO).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for (title, sub, enabled) in [("Minifig", "Printed minifig parts (with decals: next update)", false), ("Parts", "Start from a part of the library", true), ("Start from scratch", "An empty workspace", true)] {
                        ui.vertical(|ui| {
                            let b = egui::Button::new(egui::RichText::new(title).size(18.0).strong()).min_size(EVec2::new(180.0, 110.0));
                            if ui.add_enabled(enabled, b).on_hover_text(sub).clicked() {
                                chosen = Some(title);
                            }
                            ui.small(sub);
                        });
                    }
                });
            });
            if let Some(t) = chosen {
                self.creator.show_wizard = false;
                self.creator.new_design();
                self.creator.show_import = t == "Parts";
            } else if !open {
                self.creator.show_wizard = false;
            }
        }
        if self.creator.show_import {
            self.cr_import_window(ctx);
        }
        if self.creator.show_export {
            self.cr_export_window(ctx);
        }
        if self.creator.show_more {
            let mut open = true;
            let mut pick = None;
            egui::Window::new("More accessories").open(&mut open).default_width(320.0).show(ctx, |ui| {
                ui.label(crate::i18n::t("Accessories from your PartDesigner, read from its own folder. Click one, then click a face."));
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for (cat, files) in &self.creator.more {
                        ui.collapsing(cat, |ui| {
                            for f in files {
                                let label = f.trim_start_matches('_').trim_end_matches(".part").replace('_', " ");
                                if ui.button(label).clicked() {
                                    pick = Some(f.clone());
                                }
                            }
                        });
                    }
                });
            });
            if let Some(p) = pick {
                self.creator.more_pick = Some(p);
                self.creator.tool = Tool::Acc;
                self.creator.show_more = false;
            } else if !open {
                self.creator.show_more = false;
            }
        }
    }

    fn cr_preview(&mut self, ctx: &egui::Context, png: &Path) -> Option<egui::TextureHandle> {
        if let Some(t) = self.creator.previews.get(png) {
            return t.clone();
        }
        let t = image::open(png).ok().map(|img| {
            let img = img.thumbnail(160, 120).to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            ctx.load_texture(format!("pd-prev-{}", png.display()), ci, egui::TextureOptions::LINEAR)
        });
        self.creator.previews.insert(png.to_path_buf(), t.clone());
        t
    }

    fn cr_welcome(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let samples: Vec<PathBuf> = self.creator.pd_root.as_ref().map(|r| (1..=4).map(|k| r.join("Sample").join(format!("sample{k}.part"))).filter(|p| p.is_file()).collect()).unwrap_or_default();
        let mut action: Option<&str> = None;
        let mut open_sample: Option<PathBuf> = None;
        egui::Window::new("Brick Creator").collapsible(false).resizable(true).open(&mut open).anchor(egui::Align2::CENTER_CENTER, EVec2::ZERO).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(170.0);
                    ui.heading(crate::i18n::t("Brick Creator"));
                    ui.small("Make your own parts");
                    ui.add_space(16.0);
                    for (icon, label) in [("welcome-create-new", "Create New"), ("welcome-import", "Import"), ("welcome-open", "Open")] {
                        if self.cr_text_icon_button(ui, icon, label) {
                            action = Some(label);
                        }
                        ui.add_space(6.0);
                    }
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.strong(crate::i18n::t("Recent"));
                    if samples.is_empty() {
                        ui.label(crate::i18n::t("PartDesigner's samples show here when it is installed."));
                    }
                    egui::Grid::new("pd-recent").spacing(EVec2::new(10.0, 10.0)).show(ui, |ui| {
                        for (k, p) in samples.iter().enumerate() {
                            let tex = self.cr_preview(ui.ctx(), &p.with_extension("png"));
                            ui.vertical(|ui| {
                                let clicked = match &tex {
                                    Some(t) => ui.add(egui::Button::image(egui::Image::new(t).fit_to_exact_size(EVec2::new(150.0, 100.0)))).clicked(),
                                    None => ui.button(p.file_name().unwrap_or_default().to_string_lossy()).clicked(),
                                };
                                ui.small(format!("Sample {}", k + 1));
                                if clicked {
                                    open_sample = Some(p.clone());
                                }
                            });
                            if k % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
                });
            });
        });
        match action {
            Some("Create New") => {
                self.creator.show_welcome = false;
                self.creator.show_wizard = true;
            }
            Some("Import") => {
                self.creator.show_welcome = false;
                self.creator.show_import = true;
            }
            Some(_) => {
                self.creator.show_welcome = false;
                self.cr_open_dialog();
            }
            None => {}
        }
        if let Some(p) = open_sample {
            self.creator.show_welcome = false;
            if let Err(e) = self.cr_open(&p) {
                self.creator.status = format!("Could not open: {e}");
            }
        }
        if !open {
            self.creator.show_welcome = false;
        }
    }

    fn cr_import_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut chosen: Option<String> = None;
        let mut file = false;
        egui::Window::new("Import").open(&mut open).default_width(420.0).show(ctx, |ui| {
            ui.strong(crate::i18n::t("Library parts"));
            ui.add(egui::TextEdit::singleline(&mut self.creator.import_search).hint_text(crate::i18n::t("Search parts (name or number)")));
            let q = self.creator.import_search.to_lowercase();
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                let mut shown = 0;
                for (name, desc, cat) in &self.catalogue {
                    if !q.is_empty() && !name.to_lowercase().contains(&q) && !desc.to_lowercase().contains(&q) {
                        continue;
                    }
                    if shown >= 200 {
                        ui.small("…refine the search to see more");
                        break;
                    }
                    shown += 1;
                    if ui.selectable_label(false, format!("{desc}  ({name}, {cat})")).clicked() {
                        chosen = Some(name.clone());
                    }
                }
            });
            ui.separator();
            ui.strong(crate::i18n::t("3D file"));
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Fit a mesh into"));
                ui.add(egui::DragValue::new(&mut self.creator.import_fit).range(1.0..=48.0).speed(0.1));
                ui.label(crate::i18n::t("studs (its largest side)"));
            });
            if ui.button(crate::i18n::t("Choose a file (.obj, .dat, .ldr, .part)…")).clicked() {
                file = true;
            }
        });
        if let Some(n) = chosen {
            self.creator.show_import = false;
            self.cr_import_part(&n);
        } else if file {
            if let Some(p) = rfd::FileDialog::new().add_filter("3D and part files", &["obj", "dat", "ldr", "part"]).pick_file() {
                self.creator.show_import = false;
                if let Err(e) = self.cr_import_file(&p) {
                    self.creator.status = format!("Could not import: {e}");
                }
            }
        } else if !open {
            self.creator.show_import = false;
        }
    }





    pub(crate) fn cr_open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter("Part files", &["part"]).add_filter("3D files", &["obj", "dat", "ldr"]).pick_file() {
            let r = if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("part")) { self.cr_open(&p) } else { self.cr_import_file(&p) };
            if let Err(e) = r {
                self.creator.status = format!("Could not open: {e}");
            }
        }
    }


    pub(crate) fn cr_save(&mut self, save_as: bool) {
        // PartDesigner's own samples are never written over.
        let in_pd = |p: &Path| self.creator.pd_root.as_ref().is_some_and(|r| p.starts_with(r));
        let path = match &self.creator.path {
            Some(p) if !save_as && p.extension().is_some_and(|e| e == "part") && !in_pd(p) => Some(p.clone()),
            _ => rfd::FileDialog::new().add_filter("Part files", &["part"]).set_file_name("my-part.part").save_file(),
        };
        if let Some(p) = path {
            if let Err(e) = self.cr_save_to(&p) {
                self.creator.status = format!("Could not save: {e}");
            }
        }
    }


    fn cr_export_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut go = false;
        let studio = self.creator.studio_custom.clone();
        egui::Window::new("Export to BrickCraft").collapsible(false).resizable(true).open(&mut open).show(ctx, |ui| {
            let f = &mut self.creator.export;
            egui::Grid::new("pd-export").num_columns(2).spacing(EVec2::new(10.0, 8.0)).show(ui, |ui| {
                ui.label(crate::i18n::t("Part name"));
                ui.text_edit_singleline(&mut f.name);
                ui.end_row();
                ui.label(crate::i18n::t("File name"));
                ui.text_edit_singleline(&mut f.file);
                ui.end_row();
                ui.label(crate::i18n::t("BrickLink item no."));
                ui.add(egui::TextEdit::singleline(&mut f.bl_item).hint_text(crate::i18n::t("optional")));
                ui.end_row();
            });
            ui.checkbox(&mut f.selected_only, crate::i18n::t("Export selected components only"));
            ui.add_enabled(studio.is_some(), egui::Checkbox::new(&mut f.to_studio, "Also copy it to Studio's custom parts, so it can be used there too"));
            if let Some(s) = &studio {
                ui.small(s.join("parts").display().to_string());
            }
            ui.small("It goes into BrickCraft's custom parts and the parts palette (Brick Creator group).");
            if !f.error.is_empty() {
                ui.colored_label(Color32::from_rgb(240, 90, 80), &f.error);
                if f.error.contains("already in") {
                    ui.checkbox(&mut f.overwrite, crate::i18n::t("Overwrite it"));
                }
            }
            ui.horizontal(|ui| {
                if ui.button(crate::i18n::t("Okay")).clicked() {
                    go = true;
                }
                if ui.button(crate::i18n::t("Cancel")).clicked() {
                    self.creator.show_export = false;
                }
            });
        });
        if go {
            match self.cr_export() {
                Ok(n) => {
                    self.creator.show_export = false;
                    self.creator.status = format!("Exported {n}: it is in the Brick Creator group of the parts palette");
                }
                Err(e) => self.creator.export.error = e,
            }
        }
        if !open {
            self.creator.show_export = false;
        }
    }





}


impl crate::editor::Editor {
    fn cr_lib(&mut self) -> &mut Library {
        if self.creator.lib.is_none() {
            let mut l = Library::new(self.lib.root.clone());
            l.set_custom_root(self.lib.custom_root.clone());
            l.designer_root = self.lib.designer_root.clone();
            self.creator.lib = Some(l);
        }
        self.creator.lib.as_mut().unwrap()
    }

    /// Registers PartDesigner primitives a name needs (and what they reference) as virtual parts.
    fn cr_load_pd(&mut self, name: &str) {
        let Some(root) = self.creator.pd_root.clone() else { return };
        let mut queue = vec![name.to_string()];
        let mut seen = std::collections::HashSet::new();
        while let Some(n) = queue.pop() {
            let key = norm_name(&n);
            if !key.starts_with('_') || !seen.insert(key.clone()) {
                continue;
            }
            if let Some(b) = pd_file(&root, &key) {
                for l in String::from_utf8_lossy(&b).lines() {
                    if let Some((_, _, r)) = parse_ref(l) {
                        queue.push(r);
                    }
                }
                self.cr_lib().put_virtual(&key, b);
            }
        }
    }

    /// Generates every element's LDraw text into the workspace's own library.
    pub fn cr_regenerate(&mut self) {
        self.creator.rev += 1;
        let rev = self.creator.rev;
        let cuts = cuts_of(&self.creator.elems);
        let elems = self.creator.elems.clone();
        let lib = self.cr_lib();
        lib.forget_prefix("bc-pd-");
        let mut names = Vec::new();
        // A light on faces of the design is looked for in every component.
        let on_faces = |e: &&Elem| matches!(e.kind, Kind::Lamp { faces: Faces::All | Faces::Color(_), .. });
        let lamps: String = elems.iter().filter(on_faces).flat_map(|e| pieces(e, &cuts)).map(|p| p.1).collect();
        for (i, e) in elems.iter().enumerate() {
            let mut whole = String::from("0 Brick Creator element\n");
            for (p, t) in pieces(e, &cuts) {
                let n = format!("bc-pd-{rev}-{i}-{}.dat", format!("{p:?}").to_lowercase());
                let lamps = if e.lamp().is_none() { lamps.as_str() } else { "" };
                lib.put_virtual(&n, format!("0 Brick Creator element\n{lamps}{t}").into_bytes());
                names.push((i, p, n));
                whole.push_str(&t);
            }
            lib.put_virtual(&format!("bc-pd-{rev}-{i}-all.dat"), whole.into_bytes());
        }
        self.creator.names = names;
    }

    /// The Light tool on a ray: the face it meets gets a spot in front of it, or lights up itself with
    /// those it hangs together with. The new light is the selected one.
    pub fn cr_light_at(&mut self, o: Vec3, d: Vec3) -> Option<usize> {
        if self.creator.mesh_dirty || self.creator.names.is_empty() {
            self.cr_regenerate();
        }
        let rev = self.creator.rev;
        let mut best: Option<(f32, u32, usize)> = None;
        let parts: Vec<_> = (0..self.creator.elems.len()).map(|i| self.cr_lib().part(&format!("bc-pd-{rev}-{i}-all.dat"))).collect();
        for (i, g) in parts.iter().enumerate().filter(|p| self.creator.elems[p.0].lamp().is_none()) {
            if let Some((s, k)) = g.face_at(o, d).filter(|f| best.is_none_or(|b| f.0 < b.0)) {
                best = Some((s, k, i));
            }
        }
        let (s, k, on) = best?;
        let (g, at, c) = (&parts[on], o + d * s, &self.creator);
        let mut l = c.light.clone();
        let mut dir = Vec3::ZERO;
        if l.faces == Faces::All {
            // What was drawn here lights up as a whole, of an opened part what hangs together there.
            let whole = !matches!(c.elems[on].kind, Kind::Import(_));
            let same = |t: &u32| g.tris[*t as usize].1 == g.tris[k as usize].1;
            let shape = if whole { (0..g.tris.len() as u32).filter(same).collect() } else { crate::lamp::shape_at(g, k) };
            let found = crate::lamp::of_shape(g, &self.lib.colours, &shape);
            let color = if found.faces == Faces::Color(16) { crate::lamp::light_of(&self.lib.colours, c.elems[on].color) } else { found.color };
            l = Lamp { color, on: l.on, name: l.name, ..found };
        } else {
            let t = g.tris[k as usize].0;
            let thin = (t[1] - t[0]).cross(t[2] - t[0]).abs().max_position();
            dir[thin] = -d[thin].signum();
            l.area = Some(crate::lamp::spot(g, k, self.cr_anchor(at, dir), d, c.light_size));
        }
        let same = c.elems.iter().position(|e| e.lamp().is_some_and(|e| (e.faces, e.area) == (l.faces, l.area)));
        let i = if let Some(i) = same {
            i
        } else {
            let (base, mut n) = (l.name.clone(), 1);
            while c.elems.iter().any(|e| matches!(&e.kind, Kind::Lamp { name, .. } if *name == l.name)) {
                n += 1;
                l.name = format!("{base} {n}");
            }
            let (lo, hi) = l.area?;
            let mut e = Elem::new(Kind::Mark(String::new()), lo, hi, 0);
            e.dir = dir;
            e.set_lamp(l);
            self.cr_add(e)
        };
        self.creator.sel = vec![(i, Piece::Whole)];
        Some(i)
    }

    /// Connection points of one element, from its own geometry.
    pub fn cr_conns(&mut self, i: usize) -> Vec<Conn> {
        if self.creator.mesh_dirty || self.creator.names.is_empty() {
            self.cr_regenerate();
        }
        let n = format!("bc-pd-{}-{i}-all.dat", self.creator.rev);
        self.cr_lib().part(&n).conns.clone()
    }

    fn cr_view_items(&mut self) -> Vec<(Instance, Look)> {
        let mut items = Vec::new();
        let glows: Vec<_> = self.creator.names.clone().iter().map(|n| crate::lamp::lit(&self.cr_lib().part(&n.2), |_| true)).collect();
        let c = &self.creator;
        for ((i, p, n), glow) in c.names.iter().zip(glows) {
            let e = &c.elems[*i];
            let sel = c.sel.iter().any(|(si, sp)| si == i && (*sp == Piece::Whole || sp == p));
            let look = if sel {
                Look::Selected
            } else if (c.mode == PdMode::Conn) != e.is_conn() {
                Look::Ghost
            } else {
                Look::Lit
            };
            items.push((Instance { line: *i, step: 0, m: Mat4::IDENTITY, color: e.color, name: n.clone(), glow }, look));
        }
        if let Some(g) = c.ghost.clone() {
            let ps = pieces(&g, &cuts_of(&c.elems));
            let lib = self.cr_lib();
            for (k, (_, t)) in ps.iter().enumerate() {
                let n = format!("bc-ghost-{k}.dat");
                lib.put_virtual(&n, format!("0 ghost\n{t}").into_bytes());
                items.push((Instance { line: usize::MAX, step: 0, m: Mat4::IDENTITY, color: g.color, name: n, glow: None }, Look::Ghost));
            }
        }
        items
    }

    /// Mouse ray through a screen point of the workspace view.
    pub fn cr_pick_ray(&self, p: Pos2) -> (Vec3, Vec3) {
        self.cr_ray(p)
    }

    fn cr_ray(&self, p: Pos2) -> (Vec3, Vec3) {
        let r = self.creator.rect;
        let ndc = Vec2::new((p.x - r.left()) / r.width() * 2.0 - 1.0, 1.0 - (p.y - r.top()) / r.height() * 2.0);
        self.creator.cam.ray(ndc, r.width() / r.height().max(1.0))
    }

    pub fn cr_to_screen(&self, p: Vec3) -> Option<Pos2> {
        let r = self.creator.rect;
        let c = self.creator.cam.view_proj(r.width() / r.height().max(1.0)) * p.extend(1.0);
        (c.w > 1e-3).then(|| Pos2::new(r.left() + (c.x / c.w + 1.0) * 0.5 * r.width(), r.top() + (1.0 - c.y / c.w) * 0.5 * r.height()))
    }

    /// What the mouse points at: (point, outward normal, element); an element's box, else the ground.
    pub fn cr_pick(&self, o: Vec3, d: Vec3) -> Option<(Vec3, Vec3, Option<usize>)> {
        let c = &self.creator;
        let mut best: Option<(f32, Vec3, Option<usize>)> = None;
        for (i, e) in c.elems.iter().enumerate() {
            if (c.mode == PdMode::Shape && e.is_conn()) || matches!(e.kind, Kind::Hole(_)) {
                continue;
            }
            if let Some((t, n)) = ray_box(o, d, e.min, e.max) {
                if best.is_none_or(|b| t < b.0) {
                    best = Some((t, n, Some(i)));
                }
            }
        }
        if d.y.abs() > 1e-6 {
            let t = -o.y / d.y;
            if t > 0.0 && best.is_none_or(|b| t < b.0) {
                best = Some((t, Vec3::NEG_Y, None));
            }
        }
        best.map(|(t, n, i)| (o + d * t, n, i))
    }

    fn cr_plane_point(&self, p: Pos2, y: f32) -> Option<Vec3> {
        let (o, d) = self.cr_ray(p);
        (d.y.abs() > 1e-6).then(|| o + d * ((y - o.y) / d.y))
    }

    /// Distance along the line `a + t n` closest to the mouse ray.
    fn cr_along(&self, p: Pos2, a: Vec3, n: Vec3) -> f32 {
        let (o, d) = self.cr_ray(p);
        let w = a - o;
        let (b, dd, e) = (n.dot(d), n.dot(w), d.dot(w));
        let den = 1.0 - b * b;
        if den.abs() < 1e-6 { 0.0 } else { (b * e - dd) / den }
    }

    /// The element a drag with the current drawing tool would make (`cur`: the mouse now).
    pub(crate) fn cr_draft(&self, ds: &DragState, cur: Option<Pos2>) -> Option<Elem> {
        let c = &self.creator;
        let g = c.grid_unit();
        let conn = c.mode == PdMode::Conn;
        // Studs and bottoms take the colour of the part they're put on.
        let host_col = ds.hit.and_then(|i| c.elems.get(i)).map(|e| e.color).unwrap_or(c.color);
        match ds.tool {
            Tool::Brick | Tool::Stud | Tool::Bottom => {
                let base = ds.start.y;
                let p = cur.and_then(|m| self.cr_plane_point(m, base)).unwrap_or(ds.start);
                let (x0, x1, z0, z1) = footprint(ds.start, p, g.x.clamp(1.0, 20.0));
                let (lo, hi) = (Vec3::new(x0, 0.0, z0), Vec3::new(x1, 0.0, z1));
                Some(match ds.tool {
                    Tool::Brick => {
                        let studs = (c.brick != BrickType::Tile).then_some(StudType::Regular);
                        Elem::new(Kind::Body { ty: c.brick, studs, bottom: Some(BottomType::Tube) }, lo.with_y(base - c.height), hi.with_y(base), c.color)
                    }
                    Tool::Stud => {
                        let k = if conn { Kind::Conn(ConnMark::Stud(c.stud)) } else { Kind::Studs(c.stud) };
                        let n = ds.normal;
                        if n.y > -0.5 {
                            // A side (or underside) stud: one stud cell on the face, standing out of it.
                            let ax = axis_of(n);
                            let mut half = Vec3::splat(10.0);
                            half[ax] = 0.0;
                            let mut e = Elem::new(k, ds.start - half, ds.start + half + n * 4.0, host_col);
                            e.dir = n;
                            e
                        } else {
                            Elem::new(k, lo.with_y(base - 4.0), hi.with_y(base), host_col)
                        }
                    }
                    _ => {
                        let k = if conn { Kind::Conn(ConnMark::Bottom(c.bottom)) } else { Kind::Bottom(c.bottom) };
                        Elem::new(k, lo.with_y(base - 20.0), hi.with_y(base), host_col)
                    }
                })
            }
            Tool::Acc => {
                let n = ds.normal;
                let ax = axis_of(n);
                let ty = c.acc;
                let (minl, fixed, r) = match ty {
                    AccType::Axle => (10.0, None, 6.0),
                    AccType::Pin => (20.0, Some(20.0), 6.0),
                    AccType::Handle => (8.0, None, 4.0),
                    AccType::Clip => (8.0, Some(8.0), 6.0),
                };
                let len = fixed.unwrap_or_else(|| {
                    let t = match (ds.moved, cur) {
                        (true, Some(m)) => self.cr_along(m, ds.start, n),
                        // "Long" without a mouse (the tool interface): two studs.
                        (true, None) => 40.0,
                        _ => 20.0,
                    };
                    snap(t, g[ax].max(1.0)).max(minl)
                });
                let mut half = Vec3::splat(r);
                half[ax] = 0.0;
                let (a, b) = (ds.start - half, ds.start + half + n * len);
                let k = if conn { Kind::Conn(ConnMark::Acc(ty)) } else { Kind::Acc(ty) };
                let mut e = Elem::new(k, a, b, c.color);
                e.dir = n;
                Some(e)
            }
            Tool::Decal => {
                // The picture fills most of the face it is put on, keeping its shape.
                let (_, png) = c.decal.clone()?;
                let host = ds.hit.and_then(|i| c.elems.get(i))?;
                let img = image::load_from_memory(&png.0).ok()?;
                let aspect = img.width().max(1) as f32 / img.height().max(1) as f32;
                let n = ds.normal;
                let ax = axis_of(n);
                let (a1, a2) = ((ax + 1) % 3, (ax + 2) % 3);
                // Width runs along the face's horizontal axis (x or z), height along the other.
                let (hor, ver) = if ax == 1 { (0, 2) } else if a1 == 1 { (a2, a1) } else { (a1, a2) };
                let (fw, fh) = (host.size()[hor] * 0.8, host.size()[ver] * 0.8);
                let (mut w, mut h) = (fw, fw / aspect);
                if h > fh {
                    h = fh;
                    w = fh * aspect;
                }
                let mut half = Vec3::ZERO;
                half[hor] = w / 2.0;
                half[ver] = h / 2.0;
                let mut centre = ds.start;
                for k in [hor, ver] {
                    centre[k] = centre[k].clamp(host.min[k] + half[k], host.max[k] - half[k]);
                }
                let mut e = Elem::new(Kind::Decal(png), centre - half, centre + half, c.color);
                e.max[ax] += 0.1;
                e.dir = n;
                e.outline = false;
                Some(e)
            }
            Tool::Hole => {
                let n = -ds.normal;
                let ax = axis_of(n);
                let host = ds.hit.and_then(|i| c.elems.get(i))?;
                let thick = if n[ax] > 0.0 { host.max[ax] - ds.start[ax] } else { ds.start[ax] - host.min[ax] };
                // PunchManager: one click gives the template's length, dragging sets the length
                // (at least SetMinLength's); the cut never goes past the component.
                let depth = match (ds.moved, cur) {
                    (true, Some(m)) => snap(self.cr_along(m, ds.start, n), g[ax].max(1.0)).max(c.hole.min_depth()),
                    // "Through" without a mouse (the tool interface): right through the part.
                    (true, None) => thick,
                    _ => c.hole.template_depth(),
                };
                let depth = depth.min(thick);
                let mut half = Vec3::splat(c.hole.radius());
                half[ax] = 0.0;
                let (a, b) = (ds.start - half, ds.start + half + n * depth);
                let k = if conn { Kind::Conn(ConnMark::Hole(c.hole)) } else { Kind::Hole(c.hole) };
                let mut e = Elem::new(k, a, b, c.color);
                e.dir = n;
                Some(e)
            }
            _ => None,
        }
    }

    /// Where a tool acts on a picked point: snapped to the grid in the face's plane.
    pub fn cr_anchor(&self, p: Vec3, n: Vec3) -> Vec3 {
        let g = self.creator.grid_unit();
        let ax = axis_of(n);
        let mut a = p;
        for k in 0..3 {
            if k != ax && g[k] > 0.0 {
                // On a side face heights snap to half plates (a stud centred on a brick's side).
                a[k] = snap(p[k], if k == 1 { g[k].min(if ax == 1 { 8.0 } else { 4.0 }) } else { g[k].min(10.0) });
            }
        }
        a
    }

    pub fn cr_add(&mut self, e: Elem) -> usize {
        self.creator.push_undo();
        self.creator.elems.push(e);
        self.creator.changed();
        self.creator.elems.len() - 1
    }

    /// One action of a drawing tool at a world point (the mouse and the self-test both use it).
    /// `moved` is a drag: through-holes, longer accessories.
    pub fn cr_draw_at(&mut self, start: Vec3, normal: Vec3, hit: Option<usize>, moved: bool) -> Option<usize> {
        let mut ds = DragState::new(self.creator.tool, start, normal, hit, Pos2::ZERO);
        ds.moved = moved;
        let e = self.cr_draft(&ds, None)?;
        // The same component again in the same place adds nothing (a second stud there).
        if let Some(i) = self.creator.elems.iter().position(|x| x.kind == e.kind && (x.min - e.min).length() < 0.01 && (x.max - e.max).length() < 0.01 && x.dir == e.dir) {
            self.creator.status = format!("There is already a {} there", e.label().to_lowercase());
            return Some(i);
        }
        Some(self.cr_add(e))
    }

    /// Draws with the Brick or Stud tool from one world corner to another.
    pub fn cr_draw_rect(&mut self, a: Vec3, b: Vec3) -> usize {
        let c = &self.creator;
        let (x0, x1, z0, z1) = footprint(a, b, c.grid_unit().x.clamp(1.0, 20.0));
        let base = a.y;
        let e = match c.tool {
            Tool::Stud => Elem::new(Kind::Studs(c.stud), Vec3::new(x0, base - 4.0, z0), Vec3::new(x1, base, z1), c.color),
            _ => {
                let studs = (c.brick != BrickType::Tile).then_some(StudType::Regular);
                Elem::new(Kind::Body { ty: c.brick, studs, bottom: Some(BottomType::Tube) }, Vec3::new(x0, base - c.height, z0), Vec3::new(x1, base, z1), c.color)
            }
        };
        self.cr_add(e)
    }

    pub fn cr_erase_at(&mut self, p: Vec3, n: Vec3, hit: Option<usize>) {
        let (erase, s, clip) = (self.creator.erase, self.creator.erase_size, self.creator.cut == CutMode::Clip);
        match erase {
            EraseMode::Line => {
                if let Some(i) = hit {
                    self.creator.push_undo();
                    self.creator.elems[i].outline = false;
                    self.creator.changed();
                }
            }
            EraseMode::Texture => {
                let near = |e: &Elem| matches!(e.kind, Kind::Decal(_) | Kind::Lamp { .. }) && (0..3).all(|k| p[k] >= e.min[k] - 0.5 && p[k] <= e.max[k] + 0.5);
                let before = self.creator.elems.len();
                if self.creator.elems.iter().any(near) {
                    self.creator.push_undo();
                    self.creator.elems.retain(|e| !near(e));
                    self.creator.sel.clear();
                    self.creator.changed();
                }
                let gone = before - self.creator.elems.len();
                self.creator.status = if gone == 0 { "No decal or light there".into() } else { format!("Erased {gone} decal(s) or light(s)") };
            }
            EraseMode::Shape => {
                if hit.is_none() {
                    return;
                }
                let ax = axis_of(n);
                let mut lo = self.cr_anchor(p, n) - s / 2.0;
                let mut hi = lo + s;
                lo[ax] = p[ax].min(p[ax] - n[ax] * s[ax]);
                hi[ax] = p[ax].max(p[ax] - n[ax] * s[ax]);
                self.creator.push_undo();
                let touched = erase_box(&mut self.creator.elems, (lo, hi), clip);
                self.creator.sel.clear();
                self.creator.changed();
                self.creator.status = format!("Erased from {touched} component(s)");
            }
        }
    }

    fn cr_click(&mut self, p: Vec3, n: Vec3, hit: Option<usize>, add: bool) {
        let tool = self.creator.tool;
        if tool == Tool::Eraser {
            self.cr_erase_at(p, n, hit);
            return;
        }
        let c = &mut self.creator;
        match tool {
            Tool::Select => {
                if !add {
                    c.sel.clear();
                }
                if let Some(i) = hit {
                    if let Some(k) = c.sel.iter().position(|s| s.0 == i) {
                        c.sel.remove(k);
                    } else {
                        c.sel.push((i, Piece::Whole));
                    }
                }
                c.mesh_dirty = true;
            }
            Tool::Element => {
                if !add {
                    c.sel.clear();
                }
                if let Some(i) = hit {
                    let piece = match (&c.elems[i].kind, c.filter) {
                        (Kind::Body { studs: Some(_), .. }, ElemFilter::Stud) => Some(Piece::Studs),
                        (Kind::Body { bottom: Some(_), .. }, ElemFilter::Bottom) => Some(Piece::Bottom),
                        (Kind::Studs(_), ElemFilter::Stud) | (Kind::Bottom(_), ElemFilter::Bottom) | (Kind::Acc(_), ElemFilter::Acc) => Some(Piece::Whole),
                        (Kind::Import(n), ElemFilter::Acc) if n.starts_with('_') => Some(Piece::Whole),
                        _ => None,
                    };
                    match piece {
                        Some(pc) => c.sel.push((i, pc)),
                        None => c.status = format!("No {} on this component", crate::i18n::t(c.filter.label()).to_lowercase()),
                    }
                }
                c.mesh_dirty = true;
            }
            Tool::Bottom => {
                if let Some(i) = hit {
                    let ty = c.bottom;
                    if matches!(c.elems[i].kind, Kind::Body { bottom, .. } if bottom != Some(ty)) {
                        c.push_undo();
                        if let Kind::Body { bottom, .. } = &mut c.elems[i].kind {
                            *bottom = Some(ty);
                        }
                        c.changed();
                        c.status = format!("Bottom set to {}", crate::i18n::t(ty.label()));
                    }
                }
            }
            _ => {}
        }
    }

    fn cr_input(&mut self, resp: &egui::Response, hover: Option<Pos2>, add: bool) {
        let tool = self.creator.tool;
        if resp.drag_started_by(egui::PointerButton::Primary) {
            let press = resp.interact_pointer_pos().or(hover).unwrap_or_default();
            let (o, d) = self.cr_ray(press);
            match self.cr_pick(o, d) {
                Some((p, n, hit)) => {
                    let mut ds = DragState::new(tool, self.cr_anchor(p, n), n, hit, press);
                    match tool {
                        Tool::Select => {
                            if let Some(h) = self.cr_handle_at(press) {
                                ds.handle = Some(h);
                                ds.orig = self.creator.elems.clone();
                            } else if let Some(i) = hit {
                                if !self.creator.sel.iter().any(|s| s.0 == i) {
                                    self.creator.sel = vec![(i, Piece::Whole)];
                                }
                                ds.orig = self.creator.elems.clone();
                                ds.start = p;
                            } else {
                                ds.box_select = true;
                            }
                        }
                        Tool::Brick | Tool::Stud if n.y > -0.5 => {
                            self.creator.status = "Draw on the ground or on a top face".into();
                            return;
                        }
                        Tool::Hole if !hit.is_some_and(|i| matches!(self.creator.elems[i].kind, Kind::Body { .. })) => {
                            self.creator.status = "Cut holes into a drawn brick, plate or tile".into();
                            return;
                        }
                        _ => {}
                    }
                    self.creator.drag = Some(ds);
                }
                None if tool == Tool::Select => {
                    let mut ds = DragState::new(tool, Vec3::ZERO, Vec3::NEG_Y, None, press);
                    ds.box_select = true;
                    self.creator.drag = Some(ds);
                }
                None => {}
            }
        }
        if let (Some(cur), true) = (hover.or(resp.interact_pointer_pos()), resp.dragged_by(egui::PointerButton::Primary)) {
            if let Some(mut ds) = self.creator.drag.take() {
                if cur.distance(ds.press) > 4.0 {
                    ds.moved = true;
                }
                match ds.tool {
                    Tool::Select if ds.handle.is_some() && ds.moved => self.cr_resize_drag(&ds, cur),
                    Tool::Select if !ds.box_select && ds.moved => {
                        if let Some(p) = self.cr_plane_point(cur, ds.start.y) {
                            let g = self.creator.grid_unit();
                            let dlt = p - ds.start;
                            let dlt = Vec3::new(snap(dlt.x, g.x), 0.0, snap(dlt.z, g.z));
                            let idx = self.creator.selected();
                            self.creator.elems = ds.orig.clone();
                            for i in idx {
                                self.creator.elems[i].translate(dlt);
                            }
                            self.creator.mesh_dirty = true;
                        }
                    }
                    Tool::Eraser if self.creator.erase == EraseMode::Shape => {
                        if let Some((p, n, hit @ Some(_))) = self.creator.hover {
                            let a = self.cr_anchor(p, n);
                            if ds.last_erase.is_none_or(|l| l.distance(a) > 0.5) {
                                self.cr_erase_at(p, n, hit);
                                ds.last_erase = Some(a);
                            }
                        }
                    }
                    Tool::Brick | Tool::Stud | Tool::Bottom | Tool::Acc | Tool::Hole => {
                        self.creator.ghost = self.cr_draft(&ds, Some(cur));
                        self.creator.mesh_dirty = true;
                    }
                    _ => {}
                }
                self.creator.drag = Some(ds);
            }
        }
        if resp.drag_stopped_by(egui::PointerButton::Primary) {
            if let Some(ds) = self.creator.drag.take() {
                let cur = hover.unwrap_or(ds.press);
                self.creator.ghost = None;
                self.creator.mesh_dirty = true;
                match ds.tool {
                    Tool::Select if ds.box_select => {
                        let r = Rect::from_two_pos(ds.press, cur);
                        if !add {
                            self.creator.sel.clear();
                        }
                        for i in 0..self.creator.elems.len() {
                            if self.cr_to_screen(self.creator.elems[i].center()).is_some_and(|p| r.contains(p)) {
                                self.creator.sel.push((i, Piece::Whole));
                            }
                        }
                    }
                    Tool::Select if ds.moved && !ds.orig.is_empty() && ds.orig != self.creator.elems => {
                        let now = std::mem::replace(&mut self.creator.elems, ds.orig.clone());
                        self.creator.push_undo();
                        self.creator.elems = now;
                        self.creator.changed();
                    }
                    Tool::Bottom if self.creator.mode == PdMode::Shape && ds.hit.is_some() && !ds.moved => self.cr_click(ds.start, ds.normal, ds.hit, add),
                    Tool::Acc if self.creator.more_pick.is_some() => self.cr_place_more(ds.start),
                    Tool::Brick | Tool::Stud | Tool::Bottom | Tool::Acc | Tool::Hole => {
                        if let Some(e) = self.cr_draft(&ds, Some(cur)) {
                            let (label, sz) = (e.label(), e.size());
                            self.cr_add(e);
                            self.creator.status = format!("Drew {label}  {} x {} x {}", fmt_num(sz.x / 20.0), fmt_num(sz.z / 20.0), fmt_num(sz.y / 20.0));
                        }
                    }
                    _ => {}
                }
            }
        }
        if resp.clicked_by(egui::PointerButton::Primary) {
            let Some(h) = hover else { return };
            let (o, d) = self.cr_ray(h);
            match (tool, self.cr_pick(o, d)) {
                (Tool::Light, _) => {
                    self.creator.status = match self.cr_light_at(o, d) {
                        Some(i) => format!("Drew {}", self.creator.elems[i].label()),
                        None => "There is no part there.".into(),
                    };
                }
                (Tool::Select | Tool::Element | Tool::Eraser, Some((p, n, hit))) => self.cr_click(p, n, hit, add),
                (Tool::Select | Tool::Element, None) => {
                    self.creator.sel.clear();
                    self.creator.mesh_dirty = true;
                }
                (Tool::Bottom, Some((p, n, Some(i)))) if self.creator.mode == PdMode::Shape => self.cr_click(p, n, Some(i), add),
                (Tool::Acc, Some((p, n, _))) if self.creator.more_pick.is_some() => {
                    let a = self.cr_anchor(p, n);
                    self.cr_place_more(a);
                }
                (Tool::Brick | Tool::Stud | Tool::Bottom | Tool::Acc | Tool::Hole, Some((p, n, hit))) => {
                    let ok = match tool {
                        Tool::Brick | Tool::Stud => n.y < -0.5,
                        Tool::Hole => hit.is_some_and(|i| matches!(self.creator.elems[i].kind, Kind::Body { .. })),
                        _ => true,
                    };
                    if !ok {
                        self.creator.status = if tool == Tool::Hole { "Cut holes into a drawn brick, plate or tile".into() } else { "Draw on the ground or on a top face".into() };
                    } else if let Some(i) = self.cr_draw_at(self.cr_anchor(p, n), n, hit, false) {
                        self.creator.status = format!("Drew {}", self.creator.elems[i].label());
                    }
                }
                _ => {}
            }
        }
    }

    fn cr_place_more(&mut self, at: Vec3) {
        let Some(name) = self.creator.more_pick.clone() else { return };
        self.cr_load_pd(&name);
        let b = self.cr_lib().part(&name).bbox();
        let m = Mat4::from_translation(at);
        let mut e = Elem::new(Kind::Import(name.clone()), m.transform_point3(b.min), m.transform_point3(b.max), self.creator.color);
        e.m = m;
        self.cr_add(e);
        self.creator.status = format!("Placed {name}");
    }

    /// Six resize handles on the one selected element: (axis, side, screen point).
    fn cr_handles(&self) -> Vec<(usize, f32, Pos2)> {
        let idx = self.creator.selected();
        if self.creator.tool != Tool::Select || idx.len() != 1 {
            return Vec::new();
        }
        let e = &self.creator.elems[idx[0]];
        if matches!(e.kind, Kind::Import(_)) {
            return Vec::new();
        }
        let c = e.center();
        let mut out = Vec::new();
        // What is flat isn't pulled thicker.
        for ax in (0..3).filter(|ax| e.size()[*ax] >= 1.0) {
            for side in [-1.0f32, 1.0] {
                let mut p = c;
                p[ax] = if side < 0.0 { e.min[ax] } else { e.max[ax] };
                if let Some(s) = self.cr_to_screen(p) {
                    out.push((ax, side, s));
                }
            }
        }
        out
    }

    fn cr_handle_at(&self, p: Pos2) -> Option<(usize, f32)> {
        self.cr_handles().into_iter().find(|h| h.2.distance(p) < 9.0).map(|h| (h.0, h.1))
    }

    fn cr_resize_drag(&mut self, ds: &DragState, cur: Pos2) {
        let Some((ax, side)) = ds.handle else { return };
        let Some(&i) = self.creator.selected().first() else { return };
        let orig = ds.orig[i].clone();
        let mut anchor = orig.center();
        anchor[ax] = if side < 0.0 { orig.min[ax] } else { orig.max[ax] };
        let t = self.cr_along(cur, anchor, unit(ax) * side);
        let step = if boxy(&orig) {
            if ax == 1 { 8.0 } else { 20.0 }
        } else {
            self.creator.grid_unit()[ax].max(1.0)
        };
        let t = snap(t, step);
        let mut e = orig.clone();
        if side < 0.0 {
            e.min[ax] = (orig.min[ax] - t).min(orig.max[ax] - step);
        } else {
            e.max[ax] = (orig.max[ax] + t).max(orig.min[ax] + step);
        }
        self.creator.elems = ds.orig.clone();
        self.creator.elems[i] = e;
        self.creator.mesh_dirty = true;
    }

    /// Reads a picture for the Decal tool (kept as PNG).
    pub fn cr_load_decal(&mut self, p: &Path) -> Result<(), String> {
        let img = image::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        let name = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        self.creator.decal = Some((name, Png(std::sync::Arc::new(png))));
        Ok(())
    }

    pub fn cr_set_tool(&mut self, t: Tool) {
        let c = &mut self.creator;
        if c.mode == PdMode::Conn && !Tool::CONN.contains(&t) {
            return;
        }
        c.tool = t;
        c.drag = None;
        c.ghost = None;
        if t != Tool::Acc {
            c.more_pick = None;
        }
        c.mesh_dirty = true;
    }

    pub fn cr_set_mode(&mut self, m: PdMode) {
        let c = &mut self.creator;
        c.mode = m;
        if m == PdMode::Conn {
            if !Tool::CONN.contains(&c.tool) {
                c.tool = Tool::Select;
            }
            if matches!(c.acc, AccType::Clip | AccType::Handle) {
                c.acc = AccType::Axle;
            }
            if !matches!(c.hole, HoleType::Axle | HoleType::TechPin | HoleType::Round) {
                c.hole = HoleType::TechPin;
            }
            if c.bottom == BottomType::Tooth {
                c.bottom = BottomType::Tube;
            }
        } else if c.bottom == BottomType::Empty {
            c.bottom = BottomType::Tube;
        }
        c.mesh_dirty = true;
    }

    pub(crate) fn cr_new(&mut self) {
        self.creator.new_design();
        self.creator.show_wizard = true;
    }

    pub fn cr_fit(&mut self) {
        let b = self.creator.bounds(false).unwrap_or(Aabb { min: Vec3::new(-40.0, -24.0, -40.0), max: Vec3::new(40.0, 0.0, 40.0) });
        self.creator.cam.fit(b);
    }

    /// Places a library part (or PartDesigner primitive) standing on the ground at the centre.
    pub fn cr_import_part(&mut self, name: &str) -> usize {
        if name.starts_with('_') {
            self.cr_load_pd(name);
        }
        let b = self.cr_lib().part(name).body();
        let m = Mat4::from_translation(Vec3::new(-b.center().x, -b.max.y, -b.center().z));
        let bb = self.cr_lib().part(name).bbox().transformed(&m);
        let mut e = Elem::new(Kind::Import(name.to_string()), bb.min, bb.max, self.creator.color);
        e.m = m;
        let i = self.cr_add(e);
        self.creator.status = format!("Imported {}", self.cr_lib().description(name));
        i
    }

    /// Optimise for 3D printing (the selection, or everything): an imported part (a detailed
    /// mesh) becomes a plain block of its size with every connection it had rebuilt as a real
    /// feature (studs, Technic and axle holes cut in, pins and axles, tubes underneath, clips and
    /// handles); decals go (a printer can't print colours). Returns (blocks made, connections
    /// kept, decals removed).
    pub fn cr_optimize_print(&mut self) -> (usize, usize, usize) {
        let idx: Vec<usize> = if self.creator.sel.is_empty() { (0..self.creator.elems.len()).collect() } else { self.creator.selected() };
        self.creator.push_undo();
        let (mut blocks, mut kept, mut decals) = (0, 0, 0);
        let mut add: Vec<Elem> = Vec::new();
        let mut gone: Vec<usize> = Vec::new();
        for &i in &idx {
            let e = self.creator.elems[i].clone();
            match &e.kind {
                Kind::Decal(_) | Kind::Lamp { .. } => {
                    gone.push(i);
                    decals += 1;
                }
                Kind::Import(name) => {
                    let conns: Vec<Conn> = self.cr_lib().part(name).conns.iter().map(|c| Conn { pos: e.m.transform_point3(c.pos), axis: e.m.transform_vector3(c.axis).normalize_or_zero(), ..*c }).collect();
                    let (lo, hi) = (e.min, e.max);
                    let centre = (lo + hi) * 0.5;
                    let under = conns.iter().any(|c| c.kind == ConnKind::AntiStud && (c.pos.y - hi.y).abs() < 2.0);
                    let mut body = Elem::new(Kind::Body { ty: BrickType::Brick, studs: None, bottom: Some(if under { BottomType::Tube } else { BottomType::Solid }) }, lo, hi, e.color);
                    body.outline = true;
                    add.push(body);
                    blocks += 1;
                    gone.push(i);
                    for c in conns {
                        let a = c.axis;
                        // Inward: towards the block's middle.
                        let inward = if (centre - c.pos).dot(a) > 0.0 { a } else { -a };
                        let across = |r: f32| {
                            let mut h = Vec3::splat(r);
                            h[axis_of(a)] = 0.0;
                            h
                        };
                        let el = match c.kind {
                            ConnKind::Stud => {
                                let mut s = Elem::new(Kind::Studs(StudType::Regular), c.pos - across(10.0), c.pos + across(10.0) - inward * 4.0, e.color);
                                s.dir = -inward;
                                if s.dir.y < -0.9 {
                                    s.min.y = c.pos.y - 4.0;
                                    s.max.y = c.pos.y;
                                }
                                Some(s)
                            }
                            ConnKind::PinHole | ConnKind::AxleHole => {
                                // Exactly the span the connection records (a half-depth hole stays
                                // half-depth), at least a pin hole's rim when it records none.
                                let ax = axis_of(a);
                                let (mut s0, mut s1) = ((c.pos + a * c.lo)[ax], (c.pos + a * c.hi)[ax]);
                                if (s1 - s0).abs() < 1.0 {
                                    let d = inward[ax] * HoleType::TechPin.template_depth();
                                    s1 = s0 + d;
                                }
                                if s0 > s1 {
                                    std::mem::swap(&mut s0, &mut s1);
                                }
                                let (s0, s1) = (s0.max(lo[ax]), s1.min(hi[ax]));
                                let ty = if c.kind == ConnKind::AxleHole { HoleType::Axle } else { HoleType::TechPin };
                                // The same bore marked again, or its other half meeting it: one hole.
                                let same = add.iter_mut().find(|x| {
                                    matches!(x.kind, Kind::Hole(_)) && axis_of(x.dir) == ax && { let d = c.pos - x.center(); (d - unit(ax) * d[ax]).length() < 1.0 } && s0 <= x.max[ax] + 0.5 && s1 >= x.min[ax] - 0.5
                                });
                                if let Some(x) = same {
                                    x.min[ax] = x.min[ax].min(s0);
                                    x.max[ax] = x.max[ax].max(s1);
                                    kept += 1;
                                    None
                                } else {
                                    let mut mn = c.pos - across(ty.radius());
                                    let mut mx = c.pos + across(ty.radius());
                                    mn[ax] = s0;
                                    mx[ax] = s1;
                                    let mut h = Elem::new(Kind::Hole(ty), mn, mx, e.color);
                                    // It goes in from the end on the block's surface.
                                    let from_lo = (s0 - lo[ax]).abs() <= (hi[ax] - s1).abs();
                                    h.dir = if from_lo { unit(ax) } else { -unit(ax) };
                                    Some(h)
                                }
                            }
                            ConnKind::Pin | ConnKind::Axle | ConnKind::Bar | ConnKind::Clip => {
                                let (ty, len) = match c.kind {
                                    ConnKind::Pin => (AccType::Pin, 20.0),
                                    ConnKind::Axle => (AccType::Axle, (c.hi - c.lo).abs().clamp(10.0, 80.0)),
                                    ConnKind::Bar => (AccType::Handle, (c.hi - c.lo).abs().clamp(8.0, 80.0)),
                                    _ => (AccType::Clip, 8.0),
                                };
                                let r = if ty == AccType::Handle { 4.0 } else { 6.0 };
                                let mut x = Elem::new(Kind::Acc(ty), c.pos - across(r), c.pos + across(r) - inward * len, e.color);
                                x.dir = -inward;
                                Some(x)
                            }
                            // The block's tubes.
                            ConnKind::AntiStud => None,
                            // BrickCraft's own plugs and sockets are kept as marks. Studio's joints
                            // (hinges, ball joints) have no shape to rebuild.
                            k => match k.mark() {
                                Some(k) => Some({
                                    let mut m = Elem::new(Kind::Mark(format!("{k}:{}:{}", c.lo, c.hi)), c.pos - Vec3::splat(1.0), c.pos + Vec3::splat(1.0), e.color);
                                    m.dir = c.axis;
                                    m
                                }),
                                None => {
                                    kept -= 1;
                                    None
                                }
                            },
                        };
                        kept += 1;
                        if let Some(el) = el {
                            add.push(el);
                        }
                    }
                }
                _ => {}
            }
        }
        gone.sort_unstable();
        for i in gone.into_iter().rev() {
            self.creator.elems.remove(i);
        }
        self.creator.elems.extend(add);
        self.creator.sel.clear();
        self.creator.changed();
        self.creator.status = format!("Optimised for 3D printing: {blocks} detailed shape(s) made into blocks with {kept} connection(s) kept, {decals} decal(s) or light(s) removed");
        (blocks, kept, decals)
    }

    /// Right-click > Open in Brick Creator: a new design holding this part as it is (its own
    /// file copied across when it lives only in the open model, like an .io's custom parts),
    /// to build on and export as a new part beside the original.
    pub fn cr_open_part(&mut self, name: &str, color: u32) {
        let key = norm_name(name);
        // The part's own file and its connection and collider files, as the open model has
        // them (an .io's custom parts are richer than other copies of the same part).
        let stem = key.trim_end_matches(".dat").trim_end_matches(".ldr").to_string();
        for k in [key.clone(), format!("connectivity/{stem}.conn"), format!("collider/{stem}.col")] {
            if let Some(bytes) = self.lib.custom.get(&k).cloned() {
                if k == key {
                    self.cr_lib().put_virtual(&k, bytes);
                } else {
                    self.cr_lib().custom.insert(k, bytes);
                }
            }
        }
        self.creator.new_design();
        self.creator.color = color;
        self.cr_import_part(name);
        let stem = key.trim_end_matches(".dat").to_string();
        self.creator.export.file = format!("{stem}-edit");
        self.creator.export.name = format!("{} (edited)", self.lib.description(name));
        self.creator.dirty = false;
        self.cr_fit();
        self.creator.status = format!("Opened {} to build on: export saves it as a new part", self.lib.description(name));
    }

    pub fn cr_import_file(&mut self, p: &Path) -> Result<(), String> {
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == "part" {
            return self.cr_open(p);
        }
        let bytes = std::fs::read(p).map_err(|e| e.to_string())?;
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_else(|| "mesh".into());
        let name = clean_import_name(&stem);
        let text = if ext == "obj" {
            obj_to_ldraw(&String::from_utf8_lossy(&bytes), self.creator.import_fit * 20.0).ok_or("no faces found in the OBJ file")?
        } else {
            String::from_utf8_lossy(&bytes).to_string()
        };
        self.cr_lib().put_virtual(&name, text.into_bytes());
        self.cr_import_part(&name);
        Ok(())
    }

    pub fn cr_open_text(&mut self, text: &str, path: Option<&Path>) -> usize {
        let (mut elems, subs, desc) = read_part_file(text);
        for (n, t) in &subs {
            self.cr_lib().put_virtual(n, t.clone().into_bytes());
        }
        for e in elems.iter_mut() {
            if let Kind::Import(n) = &e.kind {
                let n = n.clone();
                if n.starts_with('_') {
                    self.cr_load_pd(&n);
                }
                let b = self.cr_lib().part(&n).bbox().transformed(&e.m);
                e.min = b.min;
                e.max = b.max;
            }
        }
        self.creator.new_design();
        self.creator.elems = elems;
        self.creator.desc = desc;
        self.creator.path = path.map(Path::to_path_buf);
        self.creator.changed();
        self.creator.dirty = false;
        self.cr_fit();
        self.creator.elems.len()
    }

    pub fn cr_open(&mut self, p: &Path) -> Result<(), String> {
        if self.creator.pd_root.is_none() {
            self.creator.pd_root = find_pd_root();
        }
        let text = String::from_utf8_lossy(&std::fs::read(p).map_err(|e| e.to_string())?).to_string();
        let n = self.cr_open_text(&text, Some(p));
        self.creator.status = format!("Opened {} ({n} components)", p.file_name().unwrap_or_default().to_string_lossy());
        Ok(())
    }

    pub fn cr_save_to(&mut self, p: &Path) -> Result<(), String> {
        let old = self.creator.path.replace(p.to_path_buf());
        let text = self.creator.text();
        if let Err(e) = std::fs::write(p, text) {
            self.creator.path = old;
            return Err(e.to_string());
        }
        self.creator.dirty = false;
        self.creator.status = format!("Saved {}", p.display());
        Ok(())
    }

    pub(crate) fn cr_open_export(&mut self) {
        if self.creator.elems.is_empty() {
            self.creator.status = "There is no customized part to export.".into();
            return;
        }
        let desc = self.creator.desc.clone();
        let f = &mut self.creator.export;
        if f.file.is_empty() {
            f.file = format!("m{:x}_{}.dat", machine_number(), stamp());
        }
        if f.name.is_empty() {
            f.name = if desc.is_empty() { "My part".into() } else { desc };
        }
        f.error.clear();
        f.overwrite = false;
        self.creator.show_export = true;
    }

    /// The whole design (or the selection) as one standalone LDraw part: origin at the top
    /// centre of its bodies like LDraw bricks, sub-files that only exist here inlined.
    pub fn cr_part_text(&mut self, desc: &str, file: &str, only_sel: bool) -> String {
        if self.creator.lib.is_none() {
            self.cr_lib();
        }
        let idx: Vec<usize> = if only_sel && !self.creator.sel.is_empty() { self.creator.selected() } else { (0..self.creator.elems.len()).collect() };
        let (mut body, mut all) = (Aabb::empty(), Aabb::empty());
        for &i in &idx {
            let e = &self.creator.elems[i];
            all.add(e.min);
            all.add(e.max);
            if matches!(e.kind, Kind::Body { .. }) {
                body.add(e.min);
                body.add(e.max);
            }
        }
        // The origin: the middle of the first brick drawn (a tile hanging over its edge doesn't
        // move it), else of everything.
        let first = idx.iter().map(|&i| &self.creator.elems[i]).find(|e| matches!(e.kind, Kind::Body { .. }));
        let b = match first {
            Some(e) => {
                let mut f = Aabb::empty();
                f.add(e.min);
                f.add(e.max);
                f
            }
            None if body.is_empty() => all,
            None => body,
        };
        let c = b.center();
        let origin = Vec3::new((c.x / 10.0).round() * 10.0, b.min.y, (c.z / 10.0).round() * 10.0);
        let mut s = format!("0 {desc}\n0 Name: {file}\n0 Author: BrickCraft Brick Creator\n0 !CATEGORY Brick Creator\n0 BFC CERTIFY CCW\n");
        if !self.creator.export.bl_item.trim().is_empty() {
            let _ = writeln!(s, "0 BL_Item_No {}", self.creator.export.bl_item.trim());
        }
        let cuts = cuts_of(&self.creator.elems);
        let lib = self.creator.lib.as_ref();
        let local = |n: &str| -> Option<String> {
            let k = norm_name(n);
            if !(k.starts_with('_') || k.starts_with("bc-import-")) {
                return None;
            }
            lib.and_then(|l| l.custom.get(&k)).map(|b| String::from_utf8_lossy(b).to_string())
        };
        // The main colour (the first brick's) is written as 16, so the part takes the colour
        // it's placed in; components in other colours keep theirs.
        let main = first.map(|e| e.color);
        for &i in &idx {
            let e = &self.creator.elems[i];
            // A light's 16 is the colour of the component it is on.
            // ponytail: the smallest one around its middle; keep its number if that is ever the wrong one
            let around = |h: &&Elem| h.lamp().is_none() && e.center().cmpge(h.min - 0.01).all() && e.center().cmple(h.max + 0.01).all();
            let on = e.lamp().and_then(|_| self.creator.elems.iter().filter(around).min_by(|a, b| a.size().element_product().total_cmp(&b.size().element_product())));
            let col = on.unwrap_or(e).color;
            let col = if Some(col) == main { 16 } else { col };
            for (_, t) in pieces(e, &cuts) {
                transform_text(&t, Mat4::from_translation(-origin), col, &local, &mut s, 0);
            }
        }
        s
    }

    /// Triangles element `i` draws (self-test: holes add faces).
    pub fn cr_lib_tris(&mut self, i: usize) -> usize {
        if self.creator.mesh_dirty || self.creator.names.is_empty() {
            self.cr_regenerate();
        }
        let n = format!("bc-pd-{}-{i}-all.dat", self.creator.rev);
        self.cr_lib().part(&n).tris.len()
    }

    /// A small sample part (a Technic-style brick, a plate, a tile and an axle) for the
    /// `--creator --screenshot` picture.
    pub fn creator_demo(&mut self) {
        let c = &mut self.creator;
        c.show_welcome = false;
        c.new_design();
        let body = |ty, studs, bottom, a: Vec3, b: Vec3, col| Elem::new(Kind::Body { ty, studs, bottom }, a, b, col);
        c.elems.push(body(BrickType::Brick, Some(StudType::Regular), Some(BottomType::Post), Vec3::new(-40.0, -24.0, -10.0), Vec3::new(40.0, 0.0, 10.0), 4));
        for x in [-20.0, 0.0, 20.0] {
            let mut h = Elem::new(Kind::Hole(HoleType::TechPin), Vec3::new(x - 6.0, -20.0, -10.0), Vec3::new(x + 6.0, -8.0, 10.0), 4);
            h.dir = Vec3::Z;
            c.elems.push(h);
        }
        c.elems.push(body(BrickType::Plate, Some(StudType::Regular), Some(BottomType::Tube), Vec3::new(-20.0, -8.0, 30.0), Vec3::new(40.0, 0.0, 70.0), 14));
        c.elems.push(body(BrickType::Tile, None, Some(BottomType::Tube), Vec3::new(-80.0, -8.0, -20.0), Vec3::new(-50.0 - 10.0, 0.0, 20.0), 1));
        let mut ax = Elem::new(Kind::Acc(AccType::Axle), Vec3::new(40.0, -18.0, -6.0), Vec3::new(80.0, -6.0, 6.0), 0);
        ax.dir = Vec3::X;
        c.elems.push(ax);
        c.sel = vec![(0, Piece::Whole)];
        c.tool = Tool::Select;
        c.changed();
        c.dirty = false;
        self.cr_fit();
        self.creator.cam.dist *= 0.9;
    }
}


impl crate::editor::Editor {
    /// Export under a given file name, without overwriting (self-test).
    pub fn cr_export_named(&mut self, file: &str) -> Result<String, String> {
        self.creator.export.file = file.to_string();
        self.creator.export.overwrite = false;
        self.cr_export()
    }

    pub fn cr_export(&mut self) -> Result<String, String> {
        let f = &self.creator.export;
        let raw = f.file.trim().to_string();
        let file = if raw.to_lowercase().ends_with(".dat") { raw } else { format!("{raw}.dat") };
        let stem = file[..file.len() - 4].to_string();
        if stem.is_empty() || !stem.chars().all(|c| c.is_alphanumeric() || "-_. ".contains(c)) {
            return Err(format!("{file} contains invalid characters"));
        }
        let file = file.to_lowercase().replace(' ', "_");
        let desc = if f.name.trim().is_empty() { "Brick Creator part".to_string() } else { f.name.trim().to_string() };
        let (only, to_studio, overwrite) = (f.selected_only, f.to_studio, f.overwrite);
        let studio_dir = self.creator.studio_custom.clone().filter(|_| to_studio).map(|d| d.join("parts"));
        let ours = self.designer.root.clone().map(|r| r.join("parts").join(&file));
        let exists = ours.as_ref().is_some_and(|p| p.is_file()) || studio_dir.as_ref().is_some_and(|d| d.join(&file).is_file());
        if exists && !overwrite {
            return Err(format!("{file} is already in the custom parts folder.\nDo you want to overwrite it?"));
        }
        let text = self.cr_part_text(&desc, &file, only);
        self.designer_write(&file, &text)?;
        if let Some(d) = studio_dir {
            std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
            std::fs::write(d.join(&file), &text).map_err(|e| e.to_string())?;
            // The files Studio reads beside a custom part, as PartDesigner writes them for parts
            // whose studs and tubes are LDraw primitives (Studio finds those itself): empty.
            for (sub, ext) in crate::designer::STUDIO_SIDE_FILES {
                let dir = d.parent().unwrap_or(&d).join(sub);
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                std::fs::write(dir.join(format!("{}.{ext}", &file[..file.len() - 4])), b"").map_err(|e| e.to_string())?;
            }
        }
        self.creator.export.file.clear();
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conns(text: &str) -> Vec<Conn> {
        let mut lib = Library::new(None);
        lib.put_virtual("t.dat", format!("0 test\n{text}").into_bytes());
        lib.part("t.dat").conns.clone()
    }

    #[test]
    fn drawn_brick_gets_studs_and_anti_studs_from_geometry() {
        let e = Elem::new(Kind::Body { ty: BrickType::Brick, studs: Some(StudType::Regular), bottom: Some(BottomType::Tube) }, Vec3::new(-40.0, -24.0, -20.0), Vec3::new(40.0, 0.0, 20.0), 4);
        let t: String = pieces(&e, &[]).into_iter().map(|p| p.1).collect();
        let c = conns(&t);
        let n = |k: ConnKind| c.iter().filter(|x| x.kind == k).count();
        assert_eq!((n(ConnKind::Stud), n(ConnKind::AntiStud)), (8, 8));
        assert_eq!(t.matches("stud4.dat").count(), 3);
    }

    /// What the Brick Creator test agent found: side studs pointing up, clips and handles
    /// without connections, blind holes with a second open end.
    #[test]
    fn side_studs_clips_handles_and_blind_holes_connect_right() {
        // A stud on a brick's front face (-z) points out of that face.
        let mut st = Elem::new(Kind::Studs(StudType::Regular), Vec3::new(-10.0, -22.0, -24.0), Vec3::new(10.0, -2.0, -20.0), 4);
        st.dir = Vec3::NEG_Z;
        let c = conns(&pieces(&st, &[]).into_iter().map(|p| p.1).collect::<String>());
        let s = c.iter().find(|x| x.kind == ConnKind::Stud).expect("a stud");
        assert!(s.axis.z < -0.99, "points out of the front face: {:?}", s.axis);
        // A clip and a handle become a clip and a bar.
        for (ty, want) in [(AccType::Clip, ConnKind::Clip), (AccType::Handle, ConnKind::Bar)] {
            let mut a = Elem::new(Kind::Acc(ty), Vec3::new(-6.0, -30.0, -6.0), Vec3::new(6.0, -22.0, 6.0), 4);
            a.dir = Vec3::NEG_Y;
            let c = conns(&pieces(&a, &[]).into_iter().map(|p| p.1).collect::<String>());
            assert!(c.iter().any(|x| x.kind == want), "{ty:?} gives a {want:?}: {c:?}");
        }
        // A blind Technic hole (the template's depth) has one open end; a through one two.
        let hole = |depth: f32| {
            let mut h = Elem::new(Kind::Hole(HoleType::TechPin), Vec3::new(-6.0, -20.0, 0.0), Vec3::new(6.0, -8.0, depth), 4);
            h.dir = Vec3::Z;
            conns(&pieces(&h, &[]).into_iter().map(|p| p.1).collect::<String>()).iter().filter(|x| x.kind == ConnKind::PinHole).count()
        };
        assert_eq!(hole(HoleType::TechPin.template_depth()), 1);
        assert_eq!(hole(80.0), 2);
    }

    /// A tile laid on a plate covers its studs: those studs and their connections go.
    #[test]
    fn parts_laid_on_studs_cover_them() {
        let plate = Elem::new(Kind::Body { ty: BrickType::Plate, studs: Some(StudType::Regular), bottom: Some(BottomType::Tube) }, Vec3::new(-40.0, -8.0, -20.0), Vec3::new(40.0, 0.0, 20.0), 2);
        let tile = Elem::new(Kind::Body { ty: BrickType::Tile, studs: None, bottom: Some(BottomType::Tube) }, Vec3::new(-40.0, -16.0, -20.0), Vec3::new(0.0, -8.0, 20.0), 14);
        let studs = |cuts: &[Cut]| conns(&pieces(&plate, cuts).into_iter().map(|p| p.1).collect::<String>()).iter().filter(|c| c.kind == ConnKind::Stud).count();
        assert_eq!(studs(&cuts_of(&[plate.clone()])), 8, "alone: all 8 studs");
        assert_eq!(studs(&cuts_of(&[plate.clone(), tile.clone()])), 4, "the 2x2 tile covers 4");
    }

    #[test]
    fn holes_cut_faces_and_mark_pin_holes() {
        let body = Elem::new(Kind::Body { ty: BrickType::Brick, studs: Some(StudType::Regular), bottom: Some(BottomType::Post) }, Vec3::new(-40.0, -24.0, -10.0), Vec3::new(40.0, 0.0, 10.0), 4);
        let mut hole = Elem::new(Kind::Hole(HoleType::TechPin), Vec3::new(-6.0, -20.0, -10.0), Vec3::new(6.0, -8.0, 10.0), 4);
        hole.dir = Vec3::Z;
        let cuts = cuts_of(&[body.clone(), hole.clone()]);
        let plain: String = pieces(&body, &[]).into_iter().map(|p| p.1).collect();
        let cut: String = pieces(&body, &cuts).into_iter().map(|p| p.1).collect();
        assert!(cut.lines().count() > plain.lines().count() + 40, "faces get split around the hole");
        let ht: String = pieces(&hole, &cuts).into_iter().map(|p| p.1).collect();
        assert!(conns(&ht).iter().any(|c| c.kind == ConnKind::PinHole));
    }

    #[test]
    fn boxes_subtract_and_footprints_snap() {
        let a = (Vec3::new(0.0, -24.0, 0.0), Vec3::new(80.0, 0.0, 40.0));
        let b = (Vec3::new(20.0, -30.0, -5.0), Vec3::new(40.0, 5.0, 45.0));
        let vol = |x: &Bx| (x.1 - x.0).x * (x.1 - x.0).y * (x.1 - x.0).z;
        assert_eq!(subtract(a, b).iter().map(vol).sum::<f32>(), 80.0 * 24.0 * 40.0 - 20.0 * 24.0 * 40.0);
        // First cell centred on the press point rounded to 10 (halves to even: 5 -> 0), more
        // cells once the mouse passes a cell's middle.
        assert_eq!(footprint(Vec3::new(13.0, 0.0, 5.0), Vec3::new(55.0, 0.0, 25.0), 10.0), (0.0, 60.0, -10.0, 30.0));
        assert_eq!(footprint(Vec3::new(13.0, 0.0, 5.0), Vec3::new(13.0, 0.0, 5.0), 10.0), (0.0, 20.0, -10.0, 10.0));
        assert_eq!(footprint(Vec3::ZERO, Vec3::new(19.0, 0.0, 0.0), 10.0), (-10.0, 10.0, -10.0, 10.0));
        assert_eq!(footprint(Vec3::ZERO, Vec3::new(25.0, 0.0, 0.0), 10.0), (-10.0, 30.0, -10.0, 10.0));
        assert_eq!(footprint(Vec3::ZERO, Vec3::new(31.0, 0.0, -31.0), 10.0), (-10.0, 30.0, -30.0, 10.0));
    }

    #[test]
    fn part_files_round_trip_and_partdesigner_bricks_read() {
        let mut e = Elem::new(Kind::Body { ty: BrickType::Plate, studs: None, bottom: Some(BottomType::Tube) }, Vec3::new(0.0, -8.0, 0.0), Vec3::new(40.0, 0.0, 60.0), 14);
        e.outline = false;
        assert_eq!(parse_elem_line(&elem_line(&e)), Some(e));
        // A file shaped like PartDesigner's own: a drawn 5 x 1 brick.
        let pd = "0 FILE x.part\n0 Description: Brick 5 x 1\n1 16 10 0 -10 1 0 0 0 1 0 0 0 1 5x1x1_drawbrick.part0\n0 NOFILE\n0 FILE 5x1x1_drawbrick.part0\n1 16 0 -8 0 -1 0 0 0 1 0 0 0 -1 _bodygeo.part\n1 16 -40 -24 0 1 0 0 0 1 0 0 0 1 _stud.part\n0 NOFILE\n";
        let (els, _, desc) = read_part_file(pd);
        assert_eq!(desc, "Brick 5 x 1");
        assert_eq!(els.len(), 1);
        let b = &els[0];
        assert_eq!((b.size(), b.min.y), (Vec3::new(100.0, 24.0, 20.0), -24.0));
        assert!(matches!(b.kind, Kind::Body { ty: BrickType::Brick, studs: Some(StudType::Regular), .. }));
    }

    #[test]
    fn a_light_is_kept_in_the_part_file() {
        for faces in [Faces::Round, Faces::All, Faces::Color(16), Faces::Color(0x2FF1003)] {
            let mut e = Elem::new(Kind::Lamp { faces, strength: 12.5, on: true, name: "Front light 2".into() }, Vec3::new(-4.0, -12.0, -10.1), Vec3::new(4.0, -4.0, -10.1), 0x2FF1003);
            e.dir = Vec3::NEG_Z;
            assert_eq!(parse_elem_line(&elem_line(&e)), Some(e));
        }
    }

    fn design(elems: Vec<Elem>) -> crate::editor::Editor {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, Creator::new(None, None));
        ed.creator.elems = elems;
        ed.creator.changed();
        ed
    }

    /// Where each light of the exported part is: its name, its box and the colour of its faces.
    fn exported(ed: &mut crate::editor::Editor, others: &[(&str, &str)]) -> Vec<(String, [Vec3; 2], u32)> {
        let text = ed.cr_part_text("Lit", "lit.dat", false);
        let mut lib = Library::new(None);
        for (n, t) in others {
            lib.put_virtual(n, t.as_bytes().to_vec());
        }
        lib.put_virtual("lit.dat", text.into_bytes());
        let g = lib.part("lit.dat");
        g.lamps.iter().map(|l| {
            assert!(l.patch.is_empty(), "a spot is made of real faces, for other programs: {:?}", l.lamp);
            let b = crate::lamp::bounds(&g, &l.tris);
            (l.lamp.name.clone(), [b.min, b.max].map(|p| (p * 100.0).round() / 100.0), g.tris[l.tris[0] as usize].1)
        }).collect()
    }

    /// Drawn with the Light tool: a spot on a brick, and all of a small plate of the design.
    #[test]
    fn a_light_drawn_on_a_part_shines_there_when_it_is_exported() {
        let body = |a: [f32; 3], b: [f32; 3], c| Elem::new(Kind::Body { ty: BrickType::Tile, studs: None, bottom: Some(BottomType::Solid) }, a.into(), b.into(), c);
        let plate = Kind::Body { ty: BrickType::Plate, studs: Some(StudType::Regular), bottom: Some(BottomType::Solid) };
        let mut ed = design(vec![body([20.0, -24.0, -10.0], [80.0, 0.0, 10.0], 15), Elem::new(plate, Vec3::new(60.0, -32.0, -10.0), Vec3::new(80.0, -24.0, 10.0), 4)]);
        assert_eq!(ed.cr_light_at(Vec3::new(500.0, -12.0, -99.0), Vec3::Z), None, "nothing there");
        ed.creator.light.color = [255, 16, 3];
        let spot = ed.cr_light_at(Vec3::new(50.0, -12.0, -99.0), Vec3::Z).unwrap();
        assert_eq!(ed.creator.sel, [(spot, Piece::Whole)]);
        ed.creator.light.faces = Faces::All;
        // A click on the plate's stud: the whole plate.
        let block = ed.cr_light_at(Vec3::new(71.0, -99.0, 0.0), Vec3::Y).unwrap();
        // It takes the plate's colour, and the same light isn't made twice.
        assert_eq!((ed.creator.elems[block].lamp().unwrap().color[0] > 150, ed.cr_light_at(Vec3::new(79.0, -99.0, 9.0), Vec3::Y)), (true, Some(block)));
        // The part's middle, on top of the first brick, is at 50 -24 0 of the design.
        let v = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
        let there = [("Light".to_string(), [v(-4.0, 8.0, -10.1), v(4.0, 16.0, -10.1)], 0x2FF1003), ("Light 2".into(), [v(10.0, -12.0, -10.0), v(30.0, 0.0, 10.0)], 4)];
        assert_eq!(exported(&mut ed, &[]), there);
        // The plate may get another colour, also the part's main one.
        for (c, as_exported) in [(1, 1), (15, 16)] {
            ed.creator.elems[1].color = c;
            assert_eq!(exported(&mut ed, &[]).last().unwrap(), &("Light 2".to_string(), there[1].1, as_exported));
        }
        // In the workspace both shine too.
        ed.cr_regenerate();
        let items = ed.cr_view_items();
        let lib = ed.creator.lib.as_mut().unwrap();
        let shines = |i: &Instance, lib: &mut Library| !crate::lamp::shining(&lib.part(&i.name), i.glow.as_ref()).faces.is_empty();
        let lit: std::collections::BTreeSet<usize> = items.iter().filter(|(i, _)| shines(i, lib)).map(|(i, _)| i.line).collect();
        assert_eq!(Vec::from_iter(lit), [1, spot]);
        // A printer can't print light.
        ed.creator.sel.clear();
        ed.cr_optimize_print();
        assert!(ed.creator.elems.iter().all(|e| e.lamp().is_none()));
    }

    /// An opened part keeps the lights it has and gets another; turned, and also when it is a mesh that
    /// is copied into the new part.
    #[test]
    fn an_opened_part_keeps_its_lights_and_gets_more() {
        let block = |c: u32, a: [f32; 3], b: [f32; 3]| {
            let p = |k: usize| format!("{} {} {}", [a, b][k & 1][0], [a, b][k >> 1 & 1][1], [a, b][k >> 2 & 1][2]);
            [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]].map(|q| format!("4 {c} {}\n", q.map(p).join(" "))).concat()
        };
        let board = format!("0 Board\n0 !BC_LAMP 4 19 -5 -3 27 0 3 255 0 0 30 on LED\n{}{}{}", block(16, [-40.0, 0.0, -20.0], [40.0, 8.0, 20.0]), block(4, [20.0, -4.0, -2.0], [26.0, 0.0, 2.0]), block(16, [-30.0, -4.0, 6.0], [-26.0, 0.0, 14.0]));
        for name in ["board.dat", "bc-import-board.dat"] {
            let mut ed = design(Vec::new());
            ed.lib.put_virtual(name, board.clone().into_bytes());
            ed.cr_open_part(name, 1);
            ed.creator.sel = vec![(0, Piece::Whole)];
            ed.creator.rotate_selection(false);
            ed.creator.light.faces = Faces::All;
            // The little block of the part's own colour: it was at -28 10 and is turned by a quarter.
            let m = ed.creator.elems[0].m;
            let new = ed.cr_light_at(m.transform_point3(Vec3::new(-28.0, -60.0, 10.0)), Vec3::Y).unwrap();
            let named = Lamp { name: "Button".into(), ..ed.creator.elems[new].lamp().unwrap() };
            ed.creator.elems[new].set_lamp(named);
            let l = exported(&mut ed, &[("board.dat", &board)]);
            let sizes: Vec<(&str, Vec3, u32)> = l.iter().map(|(n, [a, b], c)| (n.as_str(), *b - *a, *c)).collect();
            assert_eq!(sizes, [("LED", Vec3::new(4.0, 4.0, 6.0), 4), ("Button", Vec3::new(8.0, 4.0, 4.0), 1)], "{name}");
        }
    }

    /// The same by an assistant.
    #[test]
    fn an_assistant_puts_a_light_on_a_new_part() {
        use serde_json::{json, Value};
        let mut ed = design(Vec::new());
        let mut call = |tool: &str, args: Value| crate::mcp::call(&mut ed, tool, &args).map(|c| serde_json::from_str::<Value>(c[0]["text"].as_str().unwrap()).unwrap());
        call("creator_add_brick", json!({ "w": 2, "d": 2, "color": 4 })).unwrap();
        let made = call("creator_add_lamp", json!({ "shape": "square", "face": "front", "y": 1.5, "size": 0.5, "name": "Front light", "color": [0, 255, 60], "strength": 20, "on": true })).unwrap();
        assert_eq!((made["index"].as_u64(), made["color"].as_str()), (Some(1), Some("0x200FF3C")), "{made}");
        for (args, says) in [
            (json!({ "shape": "round", "name": "on fire" }), "starts with a letter"),
            (json!({ "shape": "star", "name": "A" }), "shape"),
            (json!({ "shape": "round", "face": "front", "x": 9, "name": "A" }), "front face"),
        ] {
            let e = call("creator_add_lamp", args.clone()).unwrap_err();
            assert!(e.contains(says), "{args}: {e}");
        }
        assert_eq!(call("creator_list", json!({})).unwrap()["components"].as_array().unwrap().len(), 2);
        let v = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
        assert_eq!(exported(&mut ed, &[]), [("Front light".to_string(), [v(-5.0, 7.0, -20.1), v(5.0, 17.0, -20.1)], 0x200FF3C)]);
        let l = ed.creator.elems[1].lamp().unwrap();
        assert_eq!((l.color, l.strength, l.on), ([0, 255, 60], 20.0, true));
    }

    #[test]
    fn stamp_looks_like_partdesigner_names() {
        let s = stamp();
        assert!(s.len() >= 13 && s.contains('_') && s.starts_with("20"), "{s}");
    }
}

#[cfg(test)]
mod underscore_names {
    #[test]
    fn parts_named_with_underscores_resolve() {
        // PartDesigner names its pieces "_handle.part", "_handleGeo.part" and so on.
        let mut lib = crate::ldraw::Library::new(None);
        lib.put_virtual("_a_geo.part", b"0 geo
3 16 0 0 0 1 0 0 0 0 1
".to_vec());
        lib.put_virtual("_a.part", b"0 FILE _a.part
0 PE_CONN 2 3 1 0 0
1 16 0 0 0 1 0 0 0 1 0 0 0 1 _a_geo.part
0 NOFILE
".to_vec());
        let g = lib.part("_a.part");
        assert!(!g.missing && g.tris.len() == 1);
    }
}

/// The Brick Creator workspace's ribbon tabs.
pub const RIBBON_TABS: &[&str] = &["Part", "Edit", "Model", "View"];

impl App {
    pub(crate) fn cr_save_pub(&mut self, save_as: bool) {
        self.cr_save(save_as);
    }

    /// The part's file name, as the app bar shows it.
    pub(crate) fn cr_part_name(&self) -> String {
        self.creator.path.as_ref().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Untitled part".into())
    }

    pub(crate) fn cr_file_menu(&mut self, ui: &mut egui::Ui) {
        for (label, act) in [("New  (Ctrl+N)", 0), ("Open…  (Ctrl+O)", 1), ("Save  (Ctrl+S)", 2), ("Save As…  (Ctrl+Alt+S)", 3), ("-", 9), ("Import…", 4), ("Export to BrickCraft…", 5), ("-", 9), ("Welcome screen", 6), ("Back to building", 7)] {
            if label == "-" {
                ui.separator();
            } else if ui.button(crate::i18n::t(label)).clicked() {
                match act {
                    0 => self.cr_new(),
                    1 => self.cr_open_dialog(),
                    2 => self.cr_save(false),
                    3 => self.cr_save(true),
                    4 => self.creator.show_import = true,
                    5 => self.cr_open_export(),
                    6 => self.creator.show_welcome = true,
                    _ => self.mode = Mode::Build,
                }
                ui.close();
            }
        }
    }

    pub(crate) fn cr_help_menu(&mut self, ui: &mut egui::Ui) {
        ui.label(crate::i18n::t("V Select · M Brick · O Stud · H Hole · Tab Shape / Connectivity"));
        ui.label(crate::i18n::t("Arrows move one grid step (Shift: one stud) · Page Up / Down one plate · A / D turn 90°"));
        ui.label(crate::i18n::t("Right-drag orbit · middle-drag pan · wheel zoom · F fit"));
    }

    /// The groups of one Brick Creator ribbon tab.
    pub(crate) fn cr_ribbon_tab(&mut self, ui: &mut egui::Ui, tab: usize, t: &crate::look::Tokens) {
        use crate::ribbon::{big_button_with, small_button, text_width};
        let ctx = ui.ctx().clone();
        // Small buttons in columns of three; each entry is (label, tooltip).
        fn column<'a>(ui: &mut egui::Ui, items: &[(&'a str, &'a str, bool)], mut click: impl FnMut(&'a str)) {
            for col in items.chunks(3) {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let w = col.iter().map(|(l, ..)| text_width(ui, &crate::i18n::t(l), 12.0)).fold(70.0, f32::max) + 18.0;
                    for (label, tip, enabled) in col {
                        if small_button(ui, &crate::i18n::t(label), w, *enabled, tip).clicked() {
                            click(label);
                        }
                    }
                });
            }
        }
        match tab {
            0 => {
                App::group_box(ui, "Mode", t, |ui| {
                    for (m, icon, label, hint) in [(PdMode::Shape, "main-shape", "Shape", "Shape edit mode"), (PdMode::Conn, "main-connectivity", "Connectivity", "Connectivity edit mode (Tab)")] {
                        let tex = self.cr_icon(&ctx, icon);
                        let on = self.creator.mode == m;
                        let tint = if self.dark { Color32::WHITE } else { Color32::from_gray(40) };
                        if big_button_with(ui, label, on, true, hint, |p, r, _| {
                            if let Some(tex) = &tex {
                                p.image(tex.id(), r.shrink(3.0), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint);
                            }
                        })
                        .clicked()
                        {
                            self.cr_set_mode(m);
                        }
                    }
                });
                App::group_rule(ui, t);
                App::group_box(ui, "Parts", t, |ui| {
                    for (icon, label, tip) in [("main-import", "Import", "Import a part"), ("main-export", "Export", "Export to BrickCraft"), ("main-export", "3D Print", "Optimise the selection (or everything) for 3D printing: detailed shapes become plain blocks, every stud, hole, pin and axle is kept, decals go")] {
                        let tex = self.cr_icon(&ctx, icon);
                        let tint = if self.dark { Color32::WHITE } else { Color32::from_gray(40) };
                        if big_button_with(ui, label, false, true, tip, |p, r, _| {
                            if let Some(tex) = &tex {
                                p.image(tex.id(), r.shrink(3.0), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint);
                            }
                        })
                        .clicked()
                        {
                            if label == "3D Print" {
                                self.cr_optimize_print();
                            } else if icon == "main-import" {
                                self.creator.show_import = true;
                            } else {
                                self.cr_open_export();
                            }
                        }
                    }
                });
            }
            1 => {
                App::group_box(ui, "Clipboard", t, |ui| {
                    let items = [("Cut", "Ctrl+X", true), ("Copy", "Ctrl+C", true), ("Duplicate", "Ctrl+D", true), ("Paste", "Ctrl+V", true), ("Delete", "Del", true), ("Select all", "Ctrl+A", true)];
                    column(ui, &items, |l| match l {
                        "Cut" => {
                            self.creator.copy();
                            self.creator.delete_selection();
                        }
                        "Copy" => self.creator.copy(),
                        "Duplicate" => self.creator.duplicate(),
                        "Paste" => self.creator.paste(),
                        "Delete" => self.creator.delete_selection(),
                        _ => {
                            self.creator.sel = (0..self.creator.elems.len()).map(|i| (i, Piece::Whole)).collect();
                            self.creator.mesh_dirty = true;
                        }
                    });
                });
                App::group_rule(ui, t);
                App::group_box(ui, "History", t, |ui| {
                    column(ui, &[("Undo", "Ctrl+Z", true), ("Redo", "Ctrl+Y", true)], |l| if l == "Undo" { self.creator.undo() } else { self.creator.redo() });
                });
            }
            2 => {
                App::group_box(ui, "Outlines", t, |ui| {
                    column(ui, &[("Generate Outlines", "", true), ("Remove All Outlines", "", true)], |l| {
                        self.creator.push_undo();
                        let on = l == "Generate Outlines";
                        self.creator.elems.iter_mut().for_each(|e| e.outline = on);
                        self.creator.changed();
                    });
                });
                App::group_rule(ui, t);
                App::group_box(ui, "Mirror and turn", t, |ui| {
                    column(ui, &[("Mirror left-right", "Create a horizontal mirror part", true), ("Mirror front-back", "Create a vertical mirror part", true), ("Turn 90°", "D / A", true)], |l| match l {
                        "Mirror left-right" => self.creator.mirror(0),
                        "Mirror front-back" => self.creator.mirror(2),
                        _ => self.creator.rotate_selection(false),
                    });
                });
            }
            _ => {
                App::group_box(ui, "Zoom", t, |ui| {
                    column(ui, &[("Zoom In", "", true), ("Zoom Out", "", true), ("Zoom to Fit", "F", true)], |l| match l {
                        "Zoom In" => self.creator.cam.dist *= 0.8,
                        "Zoom Out" => self.creator.cam.dist *= 1.25,
                        _ => self.cr_fit(),
                    });
                });
                App::group_rule(ui, t);
                App::group_box(ui, "Display", t, |ui| {
                    let ground = if self.creator.show_ground { "Hide Ground" } else { "Show Ground" };
                    column(ui, &[(ground, "Ctrl+B", true), ("Orthogonal", "", true), ("Snap to Grid", "", true)], |l| match l {
                        "Orthogonal" => self.creator.cam.ortho = !self.creator.cam.ortho,
                        "Snap to Grid" => self.creator.snap = !self.creator.snap,
                        _ => {
                            self.creator.show_ground = !self.creator.show_ground;
                            self.creator.mesh_dirty = true;
                        }
                    });
                });
                App::group_rule(ui, t);
                App::group_box(ui, "Camera", t, |ui| {
                    let pi = std::f32::consts::PI;
                    let views = [("Front", pi, 0.0), ("Back", 0.0, 0.0), ("Left", -pi / 2.0, 0.0), ("Right", pi / 2.0, 0.0), ("Top", pi, 1.5), ("Bottom", pi, -1.5)];
                    let items: Vec<(&str, &str, bool)> = views.iter().map(|v| (v.0, "", true)).collect();
                    column(ui, &items, |l| {
                        if let Some(v) = views.iter().find(|v| v.0 == l) {
                            self.creator.cam.yaw = v.1;
                            self.creator.cam.pitch = v.2;
                        }
                    });
                });
            }
        }
    }
}
