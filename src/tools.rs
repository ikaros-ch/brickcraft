//! The tools (Select, Hinge, Move, Clone, Hide, Connect | Collision, Snap, Grid |
//! Render, Stability, Instruction | Mosaic), its options strip, the on-piece handles and the
//! selected-piece status line. Every edit goes through `push_undo`.

use crate::ldraw::*;
use crate::render::{self, Look};
use crate::{export, App, Mode, BRICK, PLATE, STUD};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2 as EVec2};
use glam::{Mat4, Vec3};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, TAU};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Hinge,
    Move,
    Clone,
    Hide,
    Connect,
    /// Click two parts: they stay together from then on (`glue.rs`).
    Glue,
    /// Click gears or tread sprockets: a chain is laid round them (`chain_tool.rs`).
    Chain,
    Render,
    Stability,
    Instruction,
    Mosaic,
    Measure,
    /// Paint bucket (the Color Palette's): click parts to give them the current colour.
    Paint,
    /// Eyedropper: click a part to make its colour the current one.
    Eyedrop,
    /// Flexible part: click two connectors to run a cable, hose, string or band between them.
    Flex,
    /// Movement: the motors turn what is connected to them.
    Motion,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SelectMode {
    Single,
    Connected,
    SameColour,
    SamePart,
    SamePartColour,
}

impl SelectMode {
    pub const ALL: [SelectMode; 5] = [SelectMode::Single, SelectMode::Connected, SelectMode::SameColour, SelectMode::SamePart, SelectMode::SamePartColour];
    pub fn label(self) -> &'static str {
        match self {
            SelectMode::Single => "Single",
            SelectMode::Connected => "Connected",
            SelectMode::SameColour => "Same colour",
            SelectMode::SamePart => "Same part",
            SelectMode::SamePartColour => "Same part + colour",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GridSize {
    Coarse,
    Medium,
    MediumPlate,
    Fine,
}

impl GridSize {
    pub const ALL: [GridSize; 4] = [GridSize::Coarse, GridSize::Medium, GridSize::MediumPlate, GridSize::Fine];
    /// (horizontal step, vertical step) in LDU: Studio's GridExtensions table (Coarse 20/24,
    /// Medium 10/12, Medium plate 10/8, Fine 1/1). Arrows move by the first, Page Up/Down by
    /// the second (KeyboardShortCutManager::HandleMove).
    pub fn steps(self) -> (f32, f32) {
        match self {
            GridSize::Coarse => (STUD, BRICK),
            GridSize::Medium => (STUD / 2.0, BRICK / 2.0),
            GridSize::MediumPlate => (STUD / 2.0, PLATE),
            GridSize::Fine => (1.0, 1.0),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            GridSize::Coarse => "Coarse (1 stud / 1 brick)",
            GridSize::Medium => "Medium (½ stud / ½ brick)",
            GridSize::MediumPlate => "Plate (½ stud / 1 plate)",
            GridSize::Fine => "Fine (1 LDraw unit)",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColourSet {
    Basic,
    Greys,
    AllSolid,
}

impl ColourSet {
    pub fn label(self) -> &'static str {
        match self {
            ColourSet::Basic => "Basic colours",
            ColourSet::Greys => "Black, greys and white",
            ColourSet::AllSolid => "All solid colours",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RenderBg {
    White,
    LightGrey,
    Dark,
    Transparent,
}

impl RenderBg {
    pub fn rgba(self) -> [u8; 4] {
        match self {
            RenderBg::White => [255, 255, 255, 255],
            RenderBg::LightGrey => [235, 238, 242, 255],
            RenderBg::Dark => [38, 40, 44, 255],
            RenderBg::Transparent => [255, 255, 255, 0],
        }
    }
}

/// What the Hinge tool turns the selection about.
#[derive(Clone, Debug)]
pub struct Held {
    pub at: Vec3,
    axis: Vec3,
    /// It turns any way.
    ball: bool,
    /// The lines of the parts that hang on nothing but the selection: they go along.
    pub along: Vec<usize>,
    /// It is half of a universal joint: its cross turns with it.
    bend: Option<crate::ujoint::Bend>,
}

impl Held {
    /// Which of the three axes its own is nearest to.
    fn nearest(&self) -> usize {
        let a = self.axis.abs();
        if a.y >= a.x.max(a.z) - 1e-3 { 1 } else if a.x >= a.z { 0 } else { 2 }
    }

    /// Whether arc `a` turns it.
    fn turns(&self, a: usize) -> bool {
        self.ball || a == self.nearest()
    }

    /// What arc `a` turns it about: the way of that axis' arrow.
    fn about(&self, a: usize) -> Vec3 {
        let n = axis_dir(a);
        if !self.turns(a) || self.ball { n } else if self.axis.dot(n) < 0.0 { -self.axis } else { self.axis }
    }

    /// What the buttons and arrow keys turn it about, + clockwise from the + side of the picked axis; across that one, of
    /// the axis that is nearest.
    fn signed(&self, picked: usize) -> Vec3 {
        let mut n = hinge_axis(picked);
        if self.ball {
            return n;
        }
        if self.axis.dot(n).abs() < 0.01 {
            n = hinge_axis(self.nearest());
        }
        if self.axis.dot(n) < 0.0 { -self.axis } else { self.axis }
    }
}

/// Handles drawn on the selection: the pivot, axis arrows, and Studio's rotate arcs (one per
/// axis; `true` is the end that turns the part the positive way about that axis).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Handle {
    Cube,
    Axis(usize),
    Ring(usize, bool),
}

pub struct RingDrag {
    bend: Option<crate::ujoint::Bend>,
    about: Vec3,
    pivot: Vec3,
    start_doc: Document,
    pub starts: Vec<(usize, Mat4)>,
    start_mouse: Pos2,
    /// Degrees turned so far (what the label shows).
    pub applied: f32,
}

pub struct HandleDrag {
    axis: usize,
    start_doc: Document,
    pub starts: Vec<(usize, Mat4)>,
    start_mouse: Pos2,
    applied: f32,
}

pub struct Tools {
    pub tool: Tool,
    /// With the mouse in the window: cables find their new ways while it goes on, and come in with `take_laid`.
    pub lay_aside: bool,
    pub laying: Option<std::thread::JoinHandle<crate::lay::Laid>>,
    pub select_mode: SelectMode,
    pub collisions_on: bool,
    pub snap_on: bool,
    /// Movement: what moves stops where another part is in its way.
    pub stop_at_parts: bool,
    pub grid_on: bool,
    pub grid: GridSize,
    /// 0 = X, 1 = Y (up), 2 = Z.
    pub axis: usize,
    pub hinge_angle: f32,
    /// Rotate left / right: degrees per click (any angle).
    pub turn_angle: f32,
    /// Dragging along a rotate arc turns the selection freely.
    pub ring_drag: Option<RingDrag>,
    /// Why a universal joint couldn't bend to what was clicked.
    pub joint_says: Option<&'static str>,
    /// Hinge pivot: the connector joining the selection to the rest (Studio's hinge tool)
    /// instead of the selection's centre.
    pub hinge_on_joint: bool,
    /// What holds the selection, for the model and the selection as they were.
    pub hinge_cache: Option<(String, Option<Held>)>,
    pub move_offset: f32,
    pub clone_stack: bool,
    pub clone_offset: [f32; 3],
    pub connect_first: Option<(usize, Conn)>,
    /// The part clicked first with the Glue tool, as long as it is the selection.
    pub glue_first: Option<usize>,
    pub chain: crate::chain_tool::State,
    /// Flexible tool: the kind, its slack (0..1), whether it falls to the ground, and the first end picked.
    pub flex_kind: crate::flex::FlexKind,
    pub flex_slack: f32,
    pub flex_falls: bool,
    pub flex_first: Option<(usize, Conn)>,
    /// The Flexible tool shows every socket, with its name: the window of one's own sockets is open.
    pub all_sockets: bool,
    /// Where the parts in view connect (`Editor::tool_spots`).
    pub spots: Option<crate::spots::Seen>,
    pub render_bg: RenderBg,
    pub render_scale: u32,
    pub unstable: Option<HashSet<usize>>,
    /// Clutch-power test result: the colour of every visible part by its index in
    /// `instances` (marks or Trans-Clear), and the number of warnings and cautions.
    pub clutch: Option<(HashMap<usize, u32>, usize, usize)>,
    /// Centre-of-mass test result, one entry per connected structure (part indices are into
    /// `instances`).
    pub tipping: Option<Vec<crate::clutch::Tipping>>,
    /// Gear Ratios is on: gears coloured by train with their ratios drawn over the view.
    pub gears_on: bool,
    /// The Movement tool's mechanism (`Editor::motion`).
    pub motion: Option<crate::motion::Motion>,
    /// The gear report and the model state it was made for.
    pub gear_cache: Option<(String, crate::motion::ratios::GearReport)>,
    /// What the part under the mouse tells.
    pub rest: Option<crate::point::Rest>,
    pub mosaic_img: Option<image::RgbaImage>,
    pub mosaic_name: String,
    pub mosaic_width: u32,
    pub mosaic_set: ColourSet,
    pub mosaic_tiles: bool,
    pub box_start: Option<Pos2>,
    pub handle_drag: Option<HandleDrag>,
    pub replace_mode: bool,
    pub buttons_drawn: usize,
}

impl Default for Tools {
    fn default() -> Self {
        Tools {
            tool: Tool::Select,
            lay_aside: false,
            laying: None,
            select_mode: SelectMode::Single,
            collisions_on: true,
            snap_on: true,
            stop_at_parts: true,
            grid_on: true,
            grid: GridSize::Medium,
            axis: 1,
            hinge_angle: 90.0,
            turn_angle: 90.0,
            joint_says: None,
            ring_drag: None,
            hinge_on_joint: true,
            hinge_cache: None,
            move_offset: STUD,
            clone_stack: true,
            clone_offset: [STUD, 0.0, 0.0],
            connect_first: None,
            glue_first: None,
            chain: Default::default(),
            flex_kind: crate::flex::FlexKind::Cable,
            flex_slack: 0.25,
            flex_falls: false,
            flex_first: None,
            all_sockets: false,
            spots: None,
            render_bg: RenderBg::White,
            render_scale: 2,
            unstable: None,
            clutch: None,
            tipping: None,
            gears_on: false,
            motion: None,
            gear_cache: None,
            rest: None,
            mosaic_img: None,
            mosaic_name: String::new(),
            mosaic_width: 32,
            mosaic_set: ColourSet::Basic,
            mosaic_tiles: false,
            box_start: None,
            handle_drag: None,
            replace_mode: false,
            buttons_drawn: 0,
        }
    }
}

/// World direction for a user-facing axis: X, Y (up = LDraw -Y), Z.
pub fn axis_dir(a: usize) -> Vec3 {
    [Vec3::X, Vec3::NEG_Y, Vec3::Z][a.min(2)]
}

/// Axis to turn about so a positive angle is clockwise seen from the +X side, from above,
/// and from the +Z side. LDraw's Y points down, so "clockwise from above" is +angle about +Y.
pub fn hinge_axis(a: usize) -> Vec3 {
    [Vec3::NEG_X, Vec3::Y, Vec3::NEG_Z][a.min(2)]
}

/// Studio's handle colours: X orange, Y (up) cyan, Z green.
pub(crate) const AXIS_COLOURS: [Color32; 3] = [Color32::from_rgb(245, 120, 70), Color32::from_rgb(60, 205, 235), Color32::from_rgb(150, 215, 80)];
/// The pivot marker: Studio's yellow hexagon.
const PIVOT_COLOUR: Color32 = Color32::from_rgb(250, 215, 30);
const AXIS_NAMES: [&str; 3] = ["X", "Y (up)", "Z"];

/// Gear Ratios: each train's colour, on screen and as the LDraw colour its gears are painted.
pub const GEAR_TRAIN_RGB: [Color32; 6] = [
    Color32::from_rgb(255, 138, 24),
    Color32::from_rgb(54, 174, 220),
    Color32::from_rgb(220, 70, 160),
    Color32::from_rgb(110, 200, 70),
    Color32::from_rgb(250, 210, 40),
    Color32::from_rgb(150, 110, 230),
];
pub const GEAR_TRAIN_CODES: [u32; 6] = [25, 322, 26, 10, 14, 22];

// ---------------------------------------------------------------- icons

#[derive(Clone, Copy)]
pub(crate) enum Icon {
    Select,
    Hinge,
    Move,
    Clone,
    Hide,
    Connect,
    Glue,
    Chain,
    Collision,
    Snap,
    Grid,
    Render,
    Stability,
    Mosaic,
    Measure,
    Motion,
    Save,
    Undo,
    Redo,
    Gear,
    Chat,
    Plug,
    Perspective,
    Ground,
    Cube,
    Home,
    Fit,
    Steps,
    Flex,
    /// A steering wheel: the Play workspace.
    Drive,
    Pause,
    Upright,
    Flip,
    /// A ramp and a cone: things for Play's floor.
    Ramp,
    Track,
    Hills,
}

fn arc(c: Pos2, r: f32, a0: f32, a1: f32, n: usize) -> Vec<Pos2> {
    (0..=n).map(|i| {
        let a = a0 + (a1 - a0) * i as f32 / n as f32;
        c + EVec2::new(a.cos(), a.sin()) * r
    }).collect()
}

fn arrow_head(p: &egui::Painter, tip: Pos2, dir: EVec2, size: f32, col: Color32) {
    let d = dir.normalized();
    let n = EVec2::new(-d.y, d.x);
    p.add(egui::Shape::convex_polygon(vec![tip, tip - d * size + n * size * 0.55, tip - d * size - n * size * 0.55], col, Stroke::NONE));
}

pub(crate) fn paint_icon(p: &egui::Painter, r: Rect, icon: Icon, col: Color32) {
    let c = r.center();
    let s = r.width() * 0.5 - 5.0;
    let st = Stroke::new(1.7, col);
    let at = |x: f32, y: f32| c + EVec2::new(x * s, y * s);
    match icon {
        Icon::Select => {
            let pts = [(-0.55, -0.85), (-0.55, 0.6), (-0.18, 0.25), (0.08, 0.85), (0.32, 0.72), (0.06, 0.14), (0.52, 0.14)];
            p.add(egui::Shape::closed_line(pts.iter().map(|q| at(q.0, q.1)).collect(), st));
        }
        Icon::Hinge => {
            let pts = arc(c, s * 0.75, -3.6, 0.2, 20);
            let (a, b) = (pts[pts.len() - 2], pts[pts.len() - 1]);
            p.add(egui::Shape::line(pts, st));
            arrow_head(p, b, b - a, 5.0, col);
            p.circle_filled(c, 2.2, col);
        }
        Icon::Move => {
            for d in [EVec2::X, -EVec2::X, EVec2::Y, -EVec2::Y] {
                p.line_segment([c, c + d * s], st);
                arrow_head(p, c + d * s, d, 4.5, col);
            }
        }
        Icon::Clone => {
            p.rect_stroke(Rect::from_min_max(at(-0.8, -0.8), at(0.3, 0.3)), 1.5, st, egui::StrokeKind::Middle);
            p.rect_stroke(Rect::from_min_max(at(-0.3, -0.3), at(0.8, 0.8)), 1.5, st, egui::StrokeKind::Middle);
        }
        Icon::Hide => {
            p.add(egui::Shape::line(arc(at(0.0, 0.9), s * 1.25, -2.35, -0.79, 14), st));
            p.add(egui::Shape::line(arc(at(0.0, -0.9), s * 1.25, 0.79, 2.35, 14), st));
            p.circle_filled(c, s * 0.3, col);
            p.line_segment([at(-0.85, 0.85), at(0.85, -0.85)], Stroke::new(2.0, col));
        }
        Icon::Connect => {
            p.circle_stroke(at(-0.55, 0.45), s * 0.3, st);
            p.circle_filled(at(0.55, -0.45), s * 0.3, col);
            p.line_segment([at(-0.3, 0.25), at(0.3, -0.25)], st);
        }
        Icon::Glue => {
            // A drop.
            let mut pts = arc(at(0.0, 0.3), s * 0.55, -0.45, std::f32::consts::PI + 0.45, 18);
            pts.push(at(0.0, -0.9));
            p.add(egui::Shape::closed_line(pts, st));
            p.add(egui::Shape::line(arc(at(0.0, 0.3), s * 0.28, 0.2, 1.4, 6), st));
        }
        Icon::Chain => {
            // Round a large wheel and a small one.
            let mut pts = arc(at(-0.35, 0.0), s * 0.6, 1.7, std::f32::consts::TAU - 1.7, 16);
            pts.extend(arc(at(0.7, 0.0), s * 0.35, -1.45, 1.45, 10));
            p.add(egui::Shape::dashed_line(&[pts.clone(), vec![pts[0]]].concat(), Stroke::new(2.4, col), 3.0, 1.6));
            p.circle_filled(at(-0.35, 0.0), s * 0.18, col);
            p.circle_filled(at(0.7, 0.0), s * 0.12, col);
        }
        Icon::Collision => {
            p.circle_stroke(at(-0.3, 0.0), s * 0.6, st);
            p.circle_stroke(at(0.3, 0.0), s * 0.6, st);
        }
        Icon::Snap => {
            p.add(egui::Shape::line(arc(at(0.0, 0.1), s * 0.55, 0.0, std::f32::consts::PI, 12), Stroke::new(3.0, col)));
            p.line_segment([at(-0.55, 0.1), at(-0.55, -0.75)], Stroke::new(3.0, col));
            p.line_segment([at(0.55, 0.1), at(0.55, -0.75)], Stroke::new(3.0, col));
        }
        Icon::Grid => {
            for k in [-0.8, -0.27, 0.27, 0.8] {
                p.line_segment([at(k, -0.8), at(k, 0.8)], Stroke::new(1.2, col));
                p.line_segment([at(-0.8, k), at(0.8, k)], Stroke::new(1.2, col));
            }
        }
        Icon::Render => {
            p.rect_stroke(Rect::from_min_max(at(-0.85, -0.45), at(0.85, 0.7)), 2.0, st, egui::StrokeKind::Middle);
            p.rect_filled(Rect::from_min_max(at(-0.35, -0.7), at(0.2, -0.45)), 1.0, col);
            p.circle_stroke(at(0.0, 0.12), s * 0.32, st);
        }
        Icon::Flex => {
            let pts: Vec<Pos2> = (0..=24).map(|k| {
                let x = -0.9 + 1.8 * k as f32 / 24.0;
                at(x, 0.45 * (x * 3.4).sin() + 0.1)
            }).collect();
            p.add(egui::Shape::line(pts, Stroke::new(2.6, col)));
            p.circle_filled(at(-0.9, 0.1 + 0.45 * (-0.9f32 * 3.4).sin()), 2.6, col);
            p.circle_filled(at(0.9, 0.1 + 0.45 * (0.9f32 * 3.4).sin()), 2.6, col);
        }
        Icon::Stability => {
            p.rect_stroke(Rect::from_min_max(at(-0.55, -0.15), at(0.55, 0.5)), 1.0, st, egui::StrokeKind::Middle);
            p.rect_stroke(Rect::from_min_max(at(-0.3, -0.8), at(0.3, -0.15)), 1.0, st, egui::StrokeKind::Middle);
            p.line_segment([at(-0.9, 0.75), at(0.9, 0.75)], Stroke::new(2.0, col));
        }
        Icon::Drive => {
            p.circle_stroke(c, s * 0.95, Stroke::new(2.6, col));
            p.circle_filled(c, s * 0.24, col);
            for a in [std::f32::consts::FRAC_PI_2, 3.4, -0.26] {
                p.line_segment([c, at(a.cos() * 0.92, a.sin() * 0.92)], Stroke::new(2.6, col));
            }
        }
        Icon::Pause => {
            for x in [-0.42, 0.42] {
                p.rect_filled(Rect::from_center_size(at(x, 0.0), EVec2::new(s * 0.36, s * 1.5)), 1.5, col);
            }
        }
        Icon::Ramp => {
            p.add(egui::Shape::closed_line(vec![at(-1.0, 0.8), at(0.35, 0.8), at(0.35, -0.1)], st));
            p.line_segment([at(0.5, 0.8), at(1.05, 0.8)], st);
            p.add(egui::Shape::line(vec![at(0.58, 0.8), at(0.77, -0.8), at(0.97, 0.8)], st));
            p.line_segment([at(0.68, 0.1), at(0.87, 0.1)], st);
        }
        Icon::Track => {
            // A track from above, with its start line.
            let bend = [(-0.55, 0.85), (-1.0, 0.45), (-0.95, -0.45), (-0.5, -0.85), (0.05, -0.55), (0.35, -0.1), (0.8, -0.2), (1.05, 0.25), (0.75, 0.8)];
            p.add(egui::Shape::closed_line(bend.map(|(x, y)| at(x, y)).to_vec(), st));
            p.line_segment([at(0.1, 0.5), at(0.1, 1.1)], st);
        }
        Icon::Hills => {
            // Two hills with a way over them, and the sun.
            p.add(egui::Shape::line([(-1.1, 0.8), (-0.55, -0.1), (-0.35, -0.2), (-0.15, -0.05), (0.3, 0.8)].map(|(x, y)| at(x, y)).to_vec(), st));
            p.add(egui::Shape::line([(0.0, 0.2), (0.4, -0.55), (0.6, -0.55), (1.1, 0.8)].map(|(x, y)| at(x, y)).to_vec(), st));
            p.line_segment([at(-1.1, 0.8), at(1.1, 0.8)], st);
            p.circle_filled(at(-0.6, -0.75), s * 0.2, col);
        }
        Icon::Upright => {
            p.line_segment([at(-0.95, 0.9), at(0.95, 0.9)], st);
            p.rect_stroke(Rect::from_min_max(at(-0.6, 0.1), at(0.6, 0.45)), 2.0, st, egui::StrokeKind::Middle);
            for x in [-0.4, 0.4] {
                p.circle_filled(at(x, 0.62), s * 0.22, col);
            }
            p.line_segment([at(0.0, -0.95), at(0.0, -0.4)], st);
            arrow_head(p, at(0.0, -0.12), EVec2::new(0.0, 1.0), 5.0, col);
        }
        Icon::Flip => {
            for (y, way) in [(-0.35, 1.0), (0.35, -1.0)] {
                p.line_segment([at(-0.8 * way, y), at(0.6 * way, y)], st);
                arrow_head(p, at(0.9 * way, y), EVec2::new(way, 0.0), 5.5, col);
            }
        }
        Icon::Motion => {
            p.add(egui::Shape::convex_polygon(vec![at(-0.3, -0.45), at(0.5, 0.0), at(-0.3, 0.45)], col, Stroke::NONE));
            for from in [-0.4f32, 2.74] {
                let pts: Vec<Pos2> = (0..=10).map(|k| from + 2.2 * k as f32 / 10.0).map(|a| at(a.cos() * 0.92, a.sin() * 0.92)).collect();
                let (tip, back) = (pts[10], pts[9]);
                p.add(egui::Shape::line(pts, st));
                arrow_head(p, tip, tip - back, 5.0, col);
            }
        }
        Icon::Measure => {
            p.rect_stroke(Rect::from_min_max(at(-0.95, -0.35), at(0.95, 0.35)), 1.0, st, egui::StrokeKind::Middle);
            for (k, x) in [-0.6f32, -0.2, 0.2, 0.6].iter().enumerate() {
                let len = if k % 2 == 0 { 0.0 } else { 0.15 };
                p.line_segment([at(*x, -0.35), at(*x, -len)], Stroke::new(1.2, col));
            }
        }
        Icon::Save => {
            p.rect_stroke(Rect::from_min_max(at(-0.85, -0.85), at(0.85, 0.85)), 2.0, st, egui::StrokeKind::Middle);
            p.rect_stroke(Rect::from_min_max(at(-0.45, -0.85), at(0.45, -0.25)), 1.0, st, egui::StrokeKind::Middle);
            p.rect_stroke(Rect::from_min_max(at(-0.45, 0.2), at(0.45, 0.85)), 1.0, st, egui::StrokeKind::Middle);
        }
        Icon::Undo | Icon::Redo => {
            let f = if matches!(icon, Icon::Undo) { 1.0 } else { -1.0 };
            let a = |x: f32, y: f32| at(x * f, y);
            let pts: Vec<Pos2> = arc(a(0.0, 0.2), s * 0.8, -2.6, 0.2, 18).into_iter().map(|q| if f < 0.0 { Pos2::new(2.0 * c.x - q.x, q.y) } else { q }).collect();
            let (u, v) = (pts[1], pts[0]);
            p.add(egui::Shape::line(pts, st));
            arrow_head(p, v, v - u, 5.0, col);
        }
        Icon::Gear => {
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                let d = EVec2::new(a.cos(), a.sin());
                p.line_segment([c + d * s * 0.7, c + d * s * 1.0], Stroke::new(2.6, col));
            }
            p.circle_stroke(c, s * 0.62, st);
            p.circle_filled(c, s * 0.2, col);
        }
        Icon::Chat => {
            p.add(egui::Shape::closed_line(vec![at(-0.9, -0.7), at(0.9, -0.7), at(0.9, 0.3), at(-0.1, 0.3), at(-0.6, 0.85), at(-0.6, 0.3), at(-0.9, 0.3)], st));
            for x in [-0.4f32, 0.0, 0.4] {
                p.circle_filled(at(x, -0.2), 1.4, col);
            }
        }
        Icon::Plug => {
            p.line_segment([at(-0.4, -0.9), at(-0.4, -0.35)], Stroke::new(2.2, col));
            p.line_segment([at(0.4, -0.9), at(0.4, -0.35)], Stroke::new(2.2, col));
            p.rect_stroke(Rect::from_min_max(at(-0.75, -0.35), at(0.75, 0.3)), 2.0, st, egui::StrokeKind::Middle);
            p.line_segment([at(0.0, 0.3), at(0.0, 0.9)], Stroke::new(2.2, col));
        }
        Icon::Perspective => {
            p.add(egui::Shape::closed_line(vec![at(-0.9, -0.5), at(0.9, -0.8), at(0.9, 0.8), at(-0.9, 0.5)], st));
            p.line_segment([at(-0.9, -0.5), at(-0.9, 0.5)], st);
            p.line_segment([at(0.0, -0.65), at(0.0, 0.65)], Stroke::new(1.2, col));
        }
        Icon::Ground => {
            p.add(egui::Shape::closed_line(vec![at(-0.5, -0.4), at(0.5, -0.4), at(0.95, 0.7), at(-0.95, 0.7)], st));
            p.line_segment([at(0.0, -0.4), at(0.0, 0.7)], Stroke::new(1.2, col));
            p.line_segment([at(-0.72, 0.15), at(0.72, 0.15)], Stroke::new(1.2, col));
        }
        Icon::Cube => {
            let top = vec![at(0.0, -0.9), at(0.85, -0.45), at(0.0, 0.0), at(-0.85, -0.45)];
            p.add(egui::Shape::closed_line(top, st));
            p.line_segment([at(-0.85, -0.45), at(-0.85, 0.5)], st);
            p.line_segment([at(0.85, -0.45), at(0.85, 0.5)], st);
            p.line_segment([at(0.0, 0.0), at(0.0, 0.95)], st);
            p.line_segment([at(-0.85, 0.5), at(0.0, 0.95)], st);
            p.line_segment([at(0.85, 0.5), at(0.0, 0.95)], st);
        }
        Icon::Home => {
            p.add(egui::Shape::line(vec![at(-0.9, 0.0), at(0.0, -0.85), at(0.9, 0.0)], st));
            p.add(egui::Shape::line(vec![at(-0.6, -0.1), at(-0.6, 0.8), at(0.6, 0.8), at(0.6, -0.1)], st));
        }
        Icon::Fit => {
            for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                p.line_segment([at(sx * 0.85, sy * 0.85), at(sx * 0.85, sy * 0.4)], st);
                p.line_segment([at(sx * 0.85, sy * 0.85), at(sx * 0.4, sy * 0.85)], st);
            }
            p.rect_stroke(Rect::from_min_max(at(-0.3, -0.3), at(0.3, 0.3)), 1.0, st, egui::StrokeKind::Middle);
        }
        Icon::Steps => {
            for (k, w) in [0.9f32, 0.6, 0.3].iter().enumerate() {
                let y = -0.6 + k as f32 * 0.6;
                p.rect_stroke(Rect::from_min_max(at(-w, y - 0.2), at(*w, y + 0.2)), 1.0, st, egui::StrokeKind::Middle);
            }
        }
        Icon::Mosaic => {
            let cols = [
                Color32::from_rgb(200, 40, 40), Color32::from_rgb(250, 200, 10), Color32::from_rgb(30, 90, 170),
                Color32::from_rgb(0, 133, 43), Color32::from_rgb(244, 244, 244), Color32::from_rgb(214, 121, 35),
                Color32::from_rgb(27, 42, 52), Color32::from_rgb(151, 203, 217), Color32::from_rgb(160, 165, 169),
            ];
            for (k, cc) in cols.iter().enumerate() {
                let (i, j) = ((k % 3) as f32, (k / 3) as f32);
                let m = at(-0.9 + i * 0.62, -0.9 + j * 0.62);
                p.rect_filled(Rect::from_min_size(m, EVec2::splat(s * 0.56)), 1.0, *cc);
            }
        }
    }
}

// ---------------------------------------------------------------- the toolbar

impl App {
    /// Options for the active tool, in one row under the ribbon.
    pub(crate) fn tool_strip(&mut self, ui: &mut egui::Ui) {
        let axis_pick = |ui: &mut egui::Ui, axis: &mut usize| {
            for (k, name) in AXIS_NAMES.iter().enumerate() {
                ui.selectable_value(axis, k, egui::RichText::new(*name).color(AXIS_COLOURS[k]));
            }
        };
        match self.tools.tool {
            Tool::Select => {}
            Tool::Hinge => {
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Hinge about"));
                    axis_pick(ui, &mut self.tools.axis);
                    ui.separator();
                    ui.label(crate::i18n::t("Pivot"));
                    ui.selectable_value(&mut self.tools.hinge_on_joint, true, crate::i18n::t("Joint")).on_hover_text(
                        "Turn about the pin, axle, hinge or stud joining the selection to the rest of the model, along that connector's own axis. What hangs only on the selection goes along.",
                    );
                    ui.selectable_value(&mut self.tools.hinge_on_joint, false, crate::i18n::t("Selection centre"));
                    ui.separator();
                    for (label, a) in [("-90°", -90.0), ("-45°", -45.0), ("+45°", 45.0), ("+90°", 90.0)] {
                        if ui.button(label).clicked() {
                            self.hinge(a);
                        }
                    }
                    ui.separator();
                    ui.add(egui::DragValue::new(&mut self.tools.hinge_angle).suffix("°").range(-360.0..=360.0).speed(1.0));
                    if ui.button(crate::i18n::t("Apply angle")).clicked() {
                        self.ed.hinge(self.ed.tools.hinge_angle);
                    }
                    ui.add(egui::Label::new(egui::RichText::new(crate::i18n::t("Positive turns clockwise as seen from the axis' + side (from above for Y). ← / → keys step 90°, Shift 45°.")).weak()).truncate());
                });
            }
            Tool::Move => {
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Move along"));
                    axis_pick(ui, &mut self.tools.axis);
                    ui.separator();
                    ui.add(egui::DragValue::new(&mut self.tools.move_offset).suffix(" LDU").speed(1.0));
                    if ui.button("-").clicked() {
                        self.ed.move_along(self.ed.tools.axis, -self.ed.tools.move_offset);
                    }
                    if ui.button("+").clicked() {
                        self.ed.move_along(self.ed.tools.axis, self.ed.tools.move_offset);
                    }
                    ui.label(crate::i18n::t("Arrow keys move by this offset (20 LDU = 1 stud, 8 = 1 plate)."));
                });
            }
            Tool::Clone => {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.tools.clone_stack, crate::i18n::t("Stack on top"));
                    if !self.tools.clone_stack {
                        ui.label(crate::i18n::t("Offset X / Y (up) / Z:"));
                        for v in self.tools.clone_offset.iter_mut() {
                            ui.add(egui::DragValue::new(v).speed(1.0));
                        }
                    }
                    if ui.button(crate::i18n::t("Clone selection  (Ctrl+D)")).clicked() {
                        self.clone_selected();
                    }
                });
            }
            Tool::Hide => {
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::t("Hide selection")).clicked() {
                        let sel = self.selection.clone();
                        self.set_hidden(&sel, true);
                    }
                    if ui.button(crate::i18n::t("Hide others")).clicked() {
                        let keep: HashSet<usize> = self.selection.iter().copied().collect();
                        let others: Vec<usize> = self.instances.iter().map(|i| i.line).filter(|l| !keep.contains(l)).collect();
                        self.set_hidden(&others, true);
                    }
                    if ui.button(crate::i18n::t("Show all")).clicked() {
                        self.show_all();
                    }
                    ui.label(format!("{} hidden. Click a part to hide it.", self.hidden_count()));
                });
            }
            Tool::Flex => {
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("flex-kind").selected_text(self.tools.flex_kind.shown()).height(440.0).show_ui(ui, |ui| {
                        for k in crate::flex::FlexKind::all() {
                            ui.selectable_value(&mut self.tools.flex_kind, k, k.shown());
                        }
                    });
                    if self.tools.flex_kind != crate::flex::FlexKind::Band {
                        ui.add(egui::Slider::new(&mut self.tools.flex_slack, 0.0..=1.0).text(crate::i18n::t("Slack")));
                        ui.checkbox(&mut self.tools.flex_falls, crate::i18n::t("Falls to the ground")).on_hover_text(crate::i18n::t("It hangs down from its ends and lies on the ground, still connected"));
                    }
                    let lay = ui.button(crate::i18n::t("Lay again"));
                    if lay.on_hover_text(crate::i18n::t("Lays the selected flexible parts again with this slack, round the other parts or down to the ground. All of them when none is selected")).clicked() {
                        let (lines, slack, falls) = (self.selection.clone(), self.tools.flex_slack, self.tools.flex_falls);
                        self.lay_again(&lines, Some(slack), Some(falls));
                    }
                    ui.label(match &self.tools.flex_first {
                        None => crate::i18n::t(self.tools.flex_kind.hint()).to_string(),
                        Some(_) => crate::i18n::t("Now click the connector at the other end.").to_string(),
                    });
                    if self.tools.flex_first.is_some() && ui.button(crate::i18n::t("Cancel")).clicked() {
                        self.tools.flex_first = None;
                    }
                    if ui.button(crate::i18n::t("My own…")).on_hover_text(crate::i18n::t("Make your own cables and hoses, and put sockets for them on parts")).clicked() {
                        self.own.open = true;
                    }
                });
            }
            Tool::Connect => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(match &self.tools.connect_first {
                        None => crate::i18n::t("Click the part to move, or one of its marks.").to_string(),
                        Some((_, c)) => format!("{}: {}", crate::i18n::t(crate::spots::name(c.kind)), crate::i18n::t("now click where it goes. Only what fits is shown.")),
                    });
                    if self.tools.connect_first.is_some() && ui.button(crate::i18n::t("Cancel")).clicked() {
                        self.tools.connect_first = None;
                    }
                    ui.label(crate::i18n::t("A filled mark goes into the hollow one of its colour."));
                });
            }
            Tool::Glue => {
                ui.horizontal(|ui| self.glue_controls(ui));
            }
            Tool::Chain => {
                ui.horizontal_wrapped(|ui| self.chain_controls(ui));
            }
            Tool::Render => {
                // Every render setting is in the render window.
                ui.horizontal_wrapped(|ui| self.photo_controls(ui));
            }
            Tool::Motion => self.motion_controls(ui),
            Tool::Stability => {
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::t("Detached sections")).on_hover_text("Mark parts not attached to the main build").clicked() {
                        self.run_stability();
                    }
                    if ui.button(crate::i18n::t("Stability test")).on_hover_text("Studio's stability test: will each structure tip over (centre of mass over its floor), and how well each joint holds what hangs on it (clutch power)").clicked() {
                        self.run_clutch_test();
                    }
                    if ui.button(crate::i18n::t("Clear marks")).clicked() {
                        self.tools.unstable = None;
                        self.tools.clutch = None;
                        self.tools.tipping = None;
                        self.mesh_dirty = true;
                    }
                    let n = self.tools.unstable.as_ref().map(|u| u.len());
                    let tips = self.tools.tipping.as_ref().map(|t| t.iter().filter(|t| t.tips()).count()).unwrap_or(0);
                    let tip_text = match tips {
                        0 => "Balanced".to_string(),
                        n => format!("{n} structure(s) tip over (red floor)"),
                    };
                    ui.label(match (n, &self.tools.clutch) {
                        (_, Some((_, 0, 0))) => format!("{tip_text}; clutch power: every joint holds."),
                        (_, Some((_, w, c))) => format!("{tip_text}; clutch power: {w} warning(s) in red, {c} caution(s) in pink; the rest is clear."),
                        (Some(0), _) => "Every visible part is attached to the main build.".to_string(),
                        (Some(n), _) => format!("{n} part(s) marked in yellow: not attached to the main build."),
                        (None, None) => "Not run yet.".to_string(),
                    });
                });
            }
            Tool::Instruction => {
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::t("Export PDF…")).clicked() {
                        self.export_pdf();
                    }
                    if ui.button(crate::i18n::t("Back to Build")).clicked() {
                        self.mode = Mode::Build;
                        self.set_tool(Tool::Select);
                    }
                    ui.label(crate::i18n::t("Use < > or the arrow keys to page through the steps."));
                });
            }
            Tool::Paint => {
                ui.label(format!("Paint bucket: click parts to make them {}. Esc or Select to stop.", self.lib.colours.name(self.cur_color)));
            }
            Tool::Eyedrop => {
                ui.label(crate::i18n::t("Eyedropper: click a part to take its colour."));
            }
            Tool::Measure => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(match self.measured() {
                        Some(d) => crate::features::measure_text(d),
                        None => "Click two points: a stud, hole or other connector snaps exactly; otherwise the part surface or the ground.".into(),
                    });
                    if !self.features.measure.is_empty() && ui.button(crate::i18n::t("Clear")).clicked() {
                        self.features.measure.clear();
                    }
                });
            }
            Tool::Mosaic => {
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::t("Choose picture…")).clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg", "gif"]).pick_file() {
                            match image::open(&p) {
                                Ok(img) => {
                                    self.tools.mosaic_img = Some(img.into_rgba8());
                                    self.tools.mosaic_name = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                                }
                                Err(e) => self.status = format!("Could not open the picture: {e}"),
                            }
                        }
                    }
                    ui.label(if self.tools.mosaic_name.is_empty() { "no picture" } else { &self.tools.mosaic_name });
                    ui.separator();
                    ui.add(egui::Slider::new(&mut self.tools.mosaic_width, 8..=96).text("studs wide"));
                    egui::ComboBox::from_id_salt("mosaic-set").selected_text(self.tools.mosaic_set.label()).show_ui(ui, |ui| {
                        for c in [ColourSet::Basic, ColourSet::Greys, ColourSet::AllSolid] {
                            ui.selectable_value(&mut self.tools.mosaic_set, c, crate::i18n::t(c.label()));
                        }
                    });
                    ui.checkbox(&mut self.tools.mosaic_tiles, crate::i18n::t("Tiles (smooth)"));
                    if ui.add_enabled(self.tools.mosaic_img.is_some(), egui::Button::new(crate::i18n::t("Create mosaic"))).clicked() {
                        let img = self.tools.mosaic_img.clone().unwrap();
                        let n = self.ed.make_mosaic(&img, self.ed.tools.mosaic_width, self.ed.tools.mosaic_set, self.ed.tools.mosaic_tiles);
                        self.status = format!("Mosaic placed: {n} parts in a new step");
                    }
                });
            }
        }
    }

    // ------------------------------------------------------------ grid & helpers






    // ------------------------------------------------------------ Select




    // ------------------------------------------------------------ Hinge / Move / Clone




    // ------------------------------------------------------------ Hide



    // ------------------------------------------------------------ Connect





    // ------------------------------------------------------------ Render / Stability / Instruction





    // ------------------------------------------------------------ Mosaic



    // ------------------------------------------------------------ handles on the selection










    // ------------------------------------------------------------ 3D view input

    /// Mouse handling in the 3D view while building.
    pub fn view_input(&mut self, resp: &egui::Response, hover: Option<Pos2>, shift: bool, ctrl: bool) {
        if let (Some(name), Some(p)) = (self.placing.clone(), hover) {
            let g = self.ed.snap(&name, self.ed.place_rot, p, None, &[]);
            if g != self.ghost {
                self.ghost = g;
                self.mesh_dirty = true;
            }
        }
        let press = resp.interact_pointer_pos();
        if self.placing.is_some() {
            if resp.clicked() {
                self.place_ghost();
            } else if resp.secondary_clicked() {
                self.placing = None;
                self.ghost = None;
                self.mesh_dirty = true;
            }
            return;
        }
        let tool = self.tools.tool;
        // While it moves the model can only be looked at, turned and pulled.
        if tool == Tool::Motion {
            use egui::PointerButton::Primary;
            if let Some(p) = resp.ctx.input(|i| i.pointer.press_origin()).filter(|_| resp.drag_started_by(Primary)) {
                self.motion_grab(p);
            }
            if let Some(p) = press.filter(|_| resp.dragged_by(Primary)) {
                self.motion_pull(p);
            }
            if resp.drag_stopped_by(Primary) {
                self.motion_let_go();
            }
            if let Some(p) = press.filter(|_| resp.clicked()) {
                self.motion_click(p);
            }
            return;
        }
        if resp.secondary_clicked() {
            self.lamp_ui.picking = false;
        }
        if resp.clicked() {
            if let Some(p) = press {
                match tool {
                    _ if self.lamp_ui.picking => self.own_lamp_click(p),
                    Tool::Hide => {
                        let (o, d) = self.ray_at(p);
                        if let Some((l, _, _)) = self.pick(o, d) {
                            self.set_hidden(&[l], true);
                        }
                    }
                    Tool::Connect => {
                        self.connect_click(p);
                    }
                    Tool::Glue => {
                        self.glue_click(p);
                    }
                    Tool::Chain => self.chain_click(p),
                    Tool::Flex if self.own.picking => self.own_socket_click(p),
                    Tool::Flex => {
                        self.flex_click(p);
                    }
                    Tool::Measure => self.measure_click(p),
                    Tool::Paint | Tool::Eyedrop => {
                        let (o, d) = self.ray_at(p);
                        if let Some((l, _, _)) = self.pick(o, d) {
                            if tool == Tool::Paint {
                                let keep = std::mem::replace(&mut self.selection, vec![l]);
                                let c = self.cur_color;
                                self.set_selection_color(c);
                                self.selection = keep;
                            } else if let Some(c) = self.doc.part(l).map(|q| q.color) {
                                self.cur_color = c;
                                self.status = format!("Current colour: {}", self.lib.colours.name(c));
                                self.set_tool(Tool::Select);
                            }
                        }
                    }
                    _ => match self.handle_at(p) {
                        Some(Handle::Ring(a, positive)) => self.ring_turn(a, positive, shift),
                        Some(_) => {}
                        None => self.click_select(p, shift || ctrl),
                    },
                }
            }
        }
        if resp.drag_started_by(egui::PointerButton::Primary) && !matches!(tool, Tool::Hide | Tool::Connect | Tool::Glue | Tool::Chain | Tool::Flex | Tool::Measure | Tool::Paint | Tool::Eyedrop) {
            // Where the button went down: once it counts as a drag the mouse is some way off, beside a thin part.
            if let Some(p) = resp.ctx.input(|i| i.pointer.press_origin()).or(press) {
                match self.handle_at(p) {
                    Some(Handle::Axis(a)) => self.start_axis_drag(a, p),
                    Some(Handle::Cube) => {
                        if let Some(&l) = self.selection.first() {
                            let m = self.doc.part(l).map(|q| q.m).unwrap_or(Mat4::IDENTITY);
                            let grab = m.inverse().transform_point3(self.pivot_world());
                            self.start_part_drag(l, grab);
                        }
                    }
                    Some(Handle::Ring(a, _)) => self.start_ring_drag(a, p),
                    None => {
                        let (o, d) = self.ray_at(p);
                        match self.pick(o, d) {
                            Some((l, _, local)) => self.start_part_drag(l, local),
                            None => self.tools.box_start = Some(p),
                        }
                    }
                }
            }
        }
        if resp.dragged_by(egui::PointerButton::Primary) {
            if let Some(p) = hover.or(press) {
                if self.tools.ring_drag.is_some() {
                    self.update_ring_drag(p, shift);
                } else if self.tools.handle_drag.is_some() {
                    self.update_axis_drag(p);
                } else if self.drag.is_some() {
                    self.update_part_drag(p);
                }
            }
        }
        if resp.drag_stopped() {
            self.finish_axis_drag();
            self.finish_ring_drag();
            if let Some(d) = self.drag.take() {
                if d.moved {
                    self.push_undo_doc(d.start_doc);
                    self.changed();
                }
            }
            if let Some(a) = self.tools.box_start.take() {
                if let Some(b) = hover.or(press) {
                    self.box_select(Rect::from_two_pos(a, b), shift || ctrl);
                }
            }
        }
    }

    pub fn start_part_drag(&mut self, line: usize, grab_local: Vec3) {
        if !self.selection.contains(&line) {
            self.selection = vec![line];
        }
        let lines = self.moving();
        let start = lines.iter().filter_map(|s| self.doc.part(*s).map(|p| (*s, p.m))).collect();
        let pieces = self.drag_pieces(line, &lines);
        self.drag = Some(crate::Drag { line, start_doc: self.doc.clone(), start, grab_local, moved: false, pieces });
        self.mesh_dirty = true;
    }

    /// Dragging parts: with Snap on they jump to matching connectors (or the ground grid);
    /// with Snap off they slide level, rounded to the grid.
    pub fn update_part_drag(&mut self, p: Pos2) {
        let Some(drag) = self.drag.as_ref() else { return };
        let (line, grab) = (drag.line, drag.grab_local);
        let Some(start_m) = drag.start.iter().find(|s| s.0 == line).map(|s| s.1) else { return };
        let exclude: Vec<usize> = drag.start.iter().map(|s| s.0).collect();
        let new_m = if self.tools.snap_on {
            let pieces = drag.pieces.clone();
            let rot = Mat4::from_cols(start_m.x_axis, start_m.y_axis, start_m.z_axis, glam::Vec4::W);
            self.snap_pieces(&pieces, rot, p, Some(grab), &exclude)
        } else {
            let g = start_m.transform_point3(grab);
            let (o, d) = self.ray_at(p);
            (d.y.abs() > 1e-6).then(|| {
                let t = (g.y - o.y) / d.y;
                let hit = o + d * t;
                let mut delta = hit - g;
                delta.y = 0.0;
                if self.tools.grid_on {
                    let s = self.grid_steps().0;
                    delta.x = (delta.x / s).round() * s;
                    delta.z = (delta.z / s).round() * s;
                }
                Mat4::from_translation(delta) * start_m
            })
        };
        let Some(new_m) = new_m else { return };
        let delta = new_m * start_m.inverse();
        if self.doc.part(line).unwrap().m.abs_diff_eq(new_m, 1e-4) {
            return;
        }
        let starts = self.drag.as_ref().unwrap().start.clone();
        for (l, m0) in starts {
            if let Some(pl) = self.doc.part_mut(l) {
                pl.m = delta * m0;
            }
        }
        self.drag.as_mut().unwrap().moved = true;
        // Warnings are re-checked when the drag ends, not every frame.
        self.collect();
    }

    // ------------------------------------------------------------ selected-piece status line

    pub fn selection_status(&mut self, ui: &mut egui::Ui) {
        let sel: Vec<usize> = self.selection.iter().copied().filter(|l| self.doc.part(*l).is_some()).collect();
        let Some(&first) = sel.first() else {
            // The row stays, or the 3D view would move under the mouse with every click on a part.
            ui.horizontal(|ui| {
                ui.set_min_height(ui.spacing().interact_size.y);
                ui.weak(crate::i18n::t("Click a part to see what it is."));
            });
            return;
        };
        let p = self.doc.part(first).unwrap().clone();
        let g = self.lib.part(&p.name);
        let b = g.body();
        let (w, d, h) = ((b.max.x - b.min.x) / STUD, (b.max.z - b.min.z) / STUD, b.max.y - b.min.y);
        let number = p.name.trim_end_matches(".dat").trim_end_matches(".DAT").to_string();
        ui.horizontal(|ui| {
            if sel.len() > 1 {
                ui.strong(format!("{} parts selected", sel.len()));
                ui.separator();
            }
            ui.strong(&number);
            ui.label(&g.desc);
            ui.separator();
            ui.label(self.lib.colours.name(p.color));
            ui.separator();
            ui.label(format!("{} × {} studs, {} LDU high", fmt_num(d.min(w).round().max(0.0)), fmt_num(d.max(w).round()), fmt_num(h)));
            if self.selection_glued() {
                ui.separator();
                ui.label(crate::i18n::t("Glued"));
                self.unglue_button(ui);
            }
            ui.separator();
            ui.label(crate::i18n::t("Price: not available")).on_hover_text("No price data is built in.");
            ui.separator();
            let shift = ui.input(|i| i.modifiers.shift);
            let turn = self.tools.turn_angle.to_radians() * if shift { 0.5 } else { 1.0 };
            if ui.button(crate::i18n::t("Rotate left")).on_hover_text("Counter-clockwise seen from above by the angle beside (Shift: half). A beam, gear or wheel turns on its pin or axle").clicked() {
                self.turn_selection(-turn);
            }
            ui.add(egui::DragValue::new(&mut self.tools.turn_angle).range(0.1..=360.0).speed(0.5).suffix("°")).on_hover_text("Any angle: type it or drag. Dragging a rotate arc on the part also turns it freely");
            if ui.button(crate::i18n::t("Rotate right")).on_hover_text("Clockwise seen from above by the angle beside (Shift: half). A beam, gear or wheel turns on its pin or axle").clicked() {
                self.turn_selection(turn);
            }
            ui.separator();
            if ui.link("Find alternative bricks").on_hover_text("Shows parts with the same name pattern in the palette").clicked() {
                self.search = g.desc.split_whitespace().collect::<Vec<_>>().join(" ");
                self.pal.name = crate::studiopal::MAIN.into();
                self.pal.cat = None;
            }
            if ui.link("Find compatible bricks").on_hover_text("Shows parts with the same footprint in the palette").clicked() {
                self.search = format!("{} x {}", fmt_num(d.min(w).round()), fmt_num(d.max(w).round()));
                self.pal.name = crate::studiopal::MAIN.into();
                self.pal.cat = None;
            }
            if ui.link("Replace").on_hover_text("Then pick the new part in the palette").clicked() {
                self.tools.replace_mode = true;
                self.status = "Replace: pick the new part in the palette (Esc cancels).".into();
            }
            if ui.link("Copy").clicked() {
                self.copy();
                self.share_clipboard(ui.ctx());
                self.status = format!("Copied {} part(s); Ctrl+V pastes.", sel.len());
            }
            if ui.link("Mirror").on_hover_text("Mirror-image copy across the selection's centre").clicked() {
                self.mirror_selection();
            }
        });
    }


}


/// The parts that say where the workplane is: cables and other flexible parts hang where they like,
/// so they only count when there is nothing else.
pub fn standing<'a>(parts: impl IntoIterator<Item = &'a Instance>) -> Vec<&'a Instance> {
    let (flex, rigid): (Vec<_>, Vec<_>) = parts.into_iter().partition(|i| crate::flex::is_flex(&i.name));
    if rigid.is_empty() { flex } else { rigid }
}

/// The height a part stands at: its lowest anti-stud that opens downward, or its lowest point (y points down).
pub fn underside(lib: &mut Library, i: &Instance) -> f32 {
    let open = world_conns(lib, i).iter().filter(|c| c.kind == ConnKind::AntiStud && c.axis.y > 0.9).map(|c| c.pos.y).reduce(f32::max);
    open.unwrap_or_else(|| lib.part(&i.name).body().transformed(&i.m).max.y)
}

/// The box round the bodies of the standing parts: the workplane is at its bottom (y points down).
pub fn build_box<'a>(lib: &mut Library, parts: impl IntoIterator<Item = &'a Instance>) -> Aabb {
    let mut all = Aabb::empty();
    for i in standing(parts) {
        let b = lib.part(&i.name).body().transformed(&i.m);
        all.add(b.min);
        all.add(b.max);
    }
    all
}

impl crate::editor::Editor {
    pub fn set_tool(&mut self, tool: Tool) {
        self.tools.tool = tool;
        self.tools.connect_first = None;
        self.tools.glue_first = None;
        self.tools.chain.start();
        self.placing = None;
        self.ghost = None;
        match tool {
            Tool::Instruction => self.open_instructions(),
            _ if self.mode == Mode::Instructions => self.mode = Mode::Build,
            _ => {}
        }
        if tool == Tool::Stability {
            self.run_stability();
        }
        if tool == Tool::Motion {
            // From the start, and with nothing to edit by a slip.
            self.tools.motion = None;
            self.selection.clear();
        }
        self.mesh_dirty = true;
    }

    /// Esc: ends whatever is going on (placing, Replace, a half-made connection or cable, any tool)
    /// and goes back to Select; with nothing going on it drops the selection.
    pub fn escape(&mut self) {
        let busy = self.tools.tool != Tool::Select || self.placing.is_some() || self.tools.replace_mode || self.tools.connect_first.is_some() || self.tools.flex_first.is_some();
        // A measured line is drawn under every tool, and only the Measure tool can clear it.
        self.features.measure.clear();
        if busy {
            if self.placing.is_some() {
                self.status = "Stopped placing.".into();
            }
            self.tools.replace_mode = false;
            self.tools.flex_first = None;
            self.set_tool(Tool::Select);
        } else {
            self.selection.clear();
            self.mesh_dirty = true;
        }
    }

    /// The selected parts fall as one piece, straight down, onto the workplane.
    pub fn drop_selection(&mut self) {
        let sel: HashSet<usize> = self.moving().into_iter().collect();
        if sel.is_empty() {
            self.status = crate::i18n::t("Select the parts that should fall.").into();
            return;
        }
        let plane = self.ground_level();
        let own = build_box(&mut self.lib, self.instances.iter().filter(|i| sel.contains(&i.line)));
        let fall = plane - own.max.y;
        // Never upwards (a cable may hang below the plane), and no undo step for rounding.
        if own.is_empty() || fall <= 0.01 {
            self.status = crate::i18n::t("Already on the workplane.").into();
            return;
        }
        self.transform_selection(Mat4::from_translation(Vec3::Y * fall));
        self.status = crate::i18n::t("Dropped to the workplane.").into();
    }

    /// Horizontal and vertical step for moves (1 LDU each with the grid off).
    pub fn grid_steps(&self) -> (f32, f32) {
        if self.tools.grid_on { self.tools.grid.steps() } else { (1.0, 1.0) }
    }

    pub fn hidden_count(&self) -> usize {
        self.doc.lines.iter().filter(|l| matches!(l, Line::Part(p) if p.hidden)).count()
    }

    /// Lines with any part drawn in red when collision display is on.
    pub fn colliding_lines(&self) -> HashSet<usize> {
        if !self.tools.collisions_on {
            return HashSet::new();
        }
        self.warnings.iter().filter(|w| w.kind == "Collision").flat_map(|w| w.lines.iter().copied()).collect()
    }

    pub fn look_for(&self, line: usize, selected: &HashSet<usize>, colliding: &HashSet<usize>) -> Look {
        if selected.contains(&line) {
            Look::Selected
        } else if colliding.contains(&line) {
            Look::Colliding
        } else if self.tools.unstable.as_ref().is_some_and(|u| u.contains(&line)) {
            Look::Unstable
        } else {
            Look::Normal
        }
    }

    /// Look of `self.instances[idx]`: as `look_for` its line, then the clutch-power colour
    /// (parts inside a submodel share their line, so the test's marks go by instance).
    pub fn look_at(&self, idx: usize, selected: &HashSet<usize>, colliding: &HashSet<usize>) -> Look {
        let Some(i) = self.instances.get(idx) else { return Look::Normal };
        match self.look_for(i.line, selected, colliding) {
            Look::Normal => match self.tools.clutch.as_ref().and_then(|c| c.0.get(&idx)) {
                Some(code) => Look::Paint(*code),
                None => Look::Normal,
            },
            l => l,
        }
    }

    /// Clutch-power colour of the first part drawn for document line `line`.
    pub fn clutch_colour(&self, line: usize) -> Option<u32> {
        let idx = self.instances.iter().position(|i| i.line == line)?;
        self.tools.clutch.as_ref()?.0.get(&idx).copied()
    }

    pub fn visible_instances(&self) -> Vec<Instance> {
        self.instances.iter().filter(|i| self.visible(i)).cloned().collect()
    }

    /// Lines picked by one click on `line`, following the select mode.
    pub fn select_group(&mut self, line: usize) -> Vec<usize> {
        let Some(p) = self.doc.part(line).cloned() else { return vec![] };
        let vis = self.visible_instances();
        let mut out: BTreeSet<usize> = BTreeSet::new();
        match self.tools.select_mode {
            SelectMode::Single => {
                out.insert(line);
            }
            SelectMode::Connected => {
                let (roots, _) = connectivity(&mut self.lib, &vis);
                let mine: HashSet<usize> = vis.iter().zip(&roots).filter(|(i, _)| i.line == line).map(|(_, r)| *r).collect();
                out.extend(vis.iter().zip(&roots).filter(|(_, r)| mine.contains(r)).map(|(i, _)| i.line));
            }
            mode => {
                for i in &vis {
                    if let Some(q) = self.doc.part(i.line) {
                        let same_part = q.name.eq_ignore_ascii_case(&p.name);
                        let same_col = q.color == p.color;
                        let take = match mode {
                            SelectMode::SameColour => same_col,
                            SelectMode::SamePart => same_part,
                            _ => same_part && same_col,
                        };
                        if take {
                            out.insert(i.line);
                        }
                    }
                }
            }
        }
        out.into_iter().collect()
    }

    /// A click in the 3D view: pick, then replace (or with `add`, toggle) the selection.
    pub fn click_select(&mut self, pos: Pos2, add: bool) {
        let (o, d) = self.ray_at(pos);
        match self.pick(o, d) {
            Some((l, _, _)) => {
                let group = self.select_group(l);
                if add {
                    if group.iter().all(|g| self.selection.contains(g)) {
                        self.selection.retain(|s| !group.contains(s));
                    } else {
                        for g in group {
                            if !self.selection.contains(&g) {
                                self.selection.push(g);
                            }
                        }
                    }
                } else {
                    self.selection = group;
                }
            }
            None if !add => self.selection.clear(),
            None => {}
        }
        self.mesh_dirty = true;
    }

    /// Box select: every visible part whose centre is inside the screen rectangle.
    pub fn box_select(&mut self, r: Rect, add: bool) {
        if !add {
            self.selection.clear();
        }
        for i in self.visible_instances() {
            let c = i.m.transform_point3(self.lib.part(&i.name).bbox().center());
            if let Some((p, _)) = self.to_screen(c) {
                if r.contains(p) && !self.selection.contains(&i.line) {
                    self.selection.push(i.line);
                }
            }
        }
        self.mesh_dirty = true;
    }

    /// Turn the selection by `deg` about the connector joining it to the rest, as Studio's hinge tool does, with what
    /// hangs only on it; about the chosen axis through its own centre when nothing joins it, or when that is picked.
    pub fn hinge(&mut self, deg: f32) {
        if self.tools.hinge_on_joint && self.placing.is_none() {
            match self.hinge_on() {
                Some(h) => {
                    let n = h.signed(self.tools.axis);
                    self.turn_held(&h, n, deg.to_radians());
                }
                None => {
                    self.rotate_selection(hinge_axis(self.tools.axis), deg.to_radians());
                    self.status = crate::i18n::t("Nothing holds the selection: turned about its centre.").into();
                }
            }
            return;
        }
        self.rotate_selection(hinge_axis(self.tools.axis), deg.to_radians());
    }

    /// The connector the selection hangs on: (point, axis), the axis signed like the picked hinge axis so + still turns
    /// clockwise from its + side. A ball turns about the picked axis itself.
    pub fn hinge_joint(&mut self) -> Option<(Vec3, Vec3)> {
        self.hinge_on().map(|h| (h.at, h.signed(self.tools.axis)))
    }

    /// Turns the selection and what hangs only on it by `angle` (radians) about `n` through its connection.
    fn turn_held(&mut self, h: &Held, n: Vec3, angle: f32) {
        let picked = self.selection.clone();
        self.selection.extend(&h.along);
        let turn = Mat4::from_axis_angle(n, angle);
        let bent = h.bend.as_ref().map(|b| (b.turned(turn), b.cross));
        self.transform_selection(bent.map_or(Mat4::from_translation(h.at) * turn * Mat4::from_translation(-h.at), |b| b.0.0));
        if let Some(((_, m), cross)) = bent {
            if let Some(p) = self.doc.part_mut(cross) {
                (p.m, p.orig) = (m, None);
            }
            self.changed();
        }
        self.selection = picked;
        self.mesh_dirty = true;
        self.status = crate::i18n::t("Turned about its connection.").into();
    }

    /// What holds the selection while the Hinge tool turns about that: its arcs do so too. (Worked out again after edits.)
    fn hinge_held(&mut self) -> Option<Held> {
        if self.tools.tool != Tool::Hinge || !self.tools.hinge_on_joint || self.placing.is_some() {
            return None;
        }
        let shown = self.instances.iter().filter(|i| self.visible(i)).count();
        let key = format!("{}/{shown}/{:?}", self.model_key(), self.selection);
        if self.tools.hinge_cache.as_ref().is_none_or(|c| c.0 != key) {
            let h = self.hinge_on();
            self.tools.hinge_cache = Some((key, h));
        }
        self.tools.hinge_cache.as_ref().and_then(|c| c.1.clone())
    }

    /// What the selection hangs on. Of several connectors it is one that leads to the most parts; there a hinge or a
    /// ball wins over a pin or an axle, and these over a stud.
    fn hinge_on(&mut self) -> Option<Held> {
        let sel: HashSet<usize> = self.moving().into_iter().collect();
        if sel.is_empty() {
            return None;
        }
        let vis = self.visible_instances();
        let whole = crate::ldraw::connectivity(&mut self.lib, &vis).0;
        let (mine, rest): (Vec<usize>, Vec<usize>) = (0..vis.len()).partition(|k| sel.contains(&vis[*k].line));
        let own: HashSet<usize> = mine.iter().map(|k| whole[*k]).collect();
        // The rest of what it belongs to, and into which pieces that falls without it.
        let rest: Vec<usize> = rest.into_iter().filter(|k| own.contains(&whole[*k])).collect();
        let others: Vec<Instance> = rest.iter().map(|k| vis[*k].clone()).collect();
        let piece = crate::ldraw::connectivity(&mut self.lib, &others).0;
        let mut size: HashMap<usize, usize> = HashMap::new();
        piece.iter().for_each(|p| *size.entry(*p).or_default() += 1);
        let theirs: Vec<(usize, Conn)> = others.iter().zip(&piece).flat_map(|(i, p)| world_conns(&mut self.lib, i).into_iter().map(|c| (*p, c))).collect();
        // (how many parts it leads to and what kind it is, that piece, the point, the axis, and whether it is a ball)
        let mut best: Option<((usize, u8), usize, Vec3, Vec3, bool)> = None;
        for &i in &mine {
            for a in world_conns(&mut self.lib, &vis[i]) {
                for (p, b) in &theirs {
                    let jointed = matches!(a.kind, ConnKind::Hinge | ConnKind::Joint(..));
                    let near = if a.kind.ball() { crate::motion::BALL } else { 1.0 };
                    let (rank, at, axis) = if a.kind.axial() && (a.joins_axially(b) || b.joins_axially(&a)) {
                        // The middle of where the two overlap along the shaft. What turns freely wins over an axle's cross.
                        let (a0, a1) = a.span_along(a.axis);
                        let (b0, b1) = b.span_along(a.axis);
                        let mid = (a0.max(b0) + a1.min(b1)) * 0.5;
                        let cross = matches!((a.kind, b.kind), (ConnKind::Axle, ConnKind::AxleHole) | (ConnKind::AxleHole, ConnKind::Axle));
                        (if cross { 2 } else { 3 }, a.pos + a.axis * (mid - a.pos.dot(a.axis)), a.axis)
                    } else if !a.kind.axial() && a.kind.mates(b.kind) && crate::ujoint::in_line(&a, b) && a.pos.distance(b.pos) < near {
                        (if jointed { 4 } else { 1 }, a.pos, a.axis)
                    } else {
                        continue;
                    };
                    let score = (size[p], rank);
                    if best.is_none_or(|x| score > x.0) && axis.length() > 1e-3 {
                        best = Some((score, *p, at, axis.normalize(), a.kind.ball()));
                    }
                }
            }
        }
        let (score, main, at, axis, ball) = best?;
        // (a submodel goes along as a whole or not at all, and never what is bigger than what stays)
        let stays: HashSet<usize> = (0..others.len()).filter(|k| piece[*k] == main || size[&piece[*k]] > score.0).map(|k| others[k].line).collect();
        let mut along: Vec<usize> = others.iter().map(|i| i.line).filter(|l| !stays.contains(l)).collect();
        along.sort_unstable();
        along.dedup();
        // (half of a universal joint turns any way, as far as that bends)
        let pick = |of: &[usize]| of.iter().map(|k| vis[*k].clone()).collect::<Vec<_>>();
        let bend = crate::ujoint::bend_of(&mut self.lib, &pick(&mine), &others).filter(|b| b.at().distance(at) < 1.0 && !along.contains(&b.cross));
        Some(Held { at, axis, ball: ball || bend.is_some(), along, bend })
    }

    /// The hole of the selected beam, gear or wheel that a pin or an axle holds: its middle, from end to end
    /// of the part, and its axis. None for anything built on studs.
    fn held_on_shaft(&mut self) -> Option<(Vec3, Vec3)> {
        let sel: HashSet<usize> = self.moving().into_iter().collect();
        if sel.is_empty() || self.placing.is_some() {
            return None;
        }
        let (mine, rest): (Vec<Instance>, Vec<Instance>) = self.visible_instances().into_iter().partition(|i| sel.contains(&i.line));
        if mine.iter().any(|i| crate::spots::stays_upright(&self.lib.part(&i.name).conns)) {
            return None;
        }
        let theirs: Vec<Conn> = rest.iter().flat_map(|i| world_conns(&mut self.lib, i)).filter(|c| matches!(c.kind, ConnKind::Pin | ConnKind::Axle)).collect();
        let own: Vec<Conn> = mine.iter().flat_map(|i| world_conns(&mut self.lib, i)).filter(|c| matches!(c.kind, ConnKind::PinHole | ConnKind::AxleHole)).collect();
        let hole = own.iter().find(|h| theirs.iter().any(|t| h.joins_axially(t) || t.joins_axially(h)))?;
        // A hole is often described as two halves, and a frame has one in each side.
        let (lo, hi) = own.iter().filter(|h| {
            let off = h.pos - hole.pos;
            h.axis.dot(hole.axis).abs() > 0.99 && (off - hole.axis * off.dot(hole.axis)).length() < 0.5
        }).map(|h| h.span_along(hole.axis)).fold((f32::MAX, f32::MIN), |(a, b), (c, d)| (a.min(c), b.max(d)));
        Some((hole.pos + hole.axis * ((lo + hi) * 0.5 - hole.pos.dot(hole.axis)), hole.axis))
    }

    /// Rotate left and right, and R: clockwise seen from above. What sits on a pin or an axle stays on it
    /// and turns there, clockwise as you see it.
    pub fn turn_selection(&mut self, angle: f32) {
        let Some((at, axis)) = self.held_on_shaft() else { return self.rotate_selection(Vec3::Y, angle) };
        let away = if axis.y.abs() > 0.99 { axis.y > 0.0 } else { axis.dot(self.cam.dir()) < 0.0 };
        let r = Mat4::from_axis_angle(if away { axis } else { -axis }, angle);
        self.transform_selection(Mat4::from_translation(at) * r * Mat4::from_translation(-at));
        self.status = crate::i18n::t("Turned on its pin. T turns it over.").into();
    }

    /// T: tips the selection over, away from you. What sits on a pin or an axle stays on it with its other
    /// side out.
    pub fn tip_selection(&mut self, angle: f32) {
        let d = self.cam.dir();
        let right = Vec3::new(-d.z, 0.0, d.x);
        let tilt = if right.x.abs() > right.z.abs() { Vec3::X * right.x.signum() } else { Vec3::Z * right.z.signum() };
        let Some((at, axis)) = self.held_on_shaft() else { return self.rotate_selection(tilt, angle) };
        let level = axis.cross(Vec3::Y);
        let over = if level.length() > 0.1 { level.normalize() } else { tilt };
        self.transform_selection(Mat4::from_translation(at) * Mat4::from_axis_angle(over, std::f32::consts::PI) * Mat4::from_translation(-at));
        self.status = crate::i18n::t("Turned over on its pin. R turns it.").into();
    }

    pub fn move_along(&mut self, axis: usize, amount: f32) {
        self.transform_selection(Mat4::from_translation(axis_dir(axis) * amount));
    }

    /// Duplicate the selection (one undo step); the copies become the selection.
    pub fn clone_selected(&mut self) -> usize {
        let sel: Vec<usize> = self.selection.iter().copied().filter(|l| self.doc.part(*l).is_some()).collect();
        if sel.is_empty() {
            return 0;
        }
        let offset = if self.tools.clone_stack {
            let mut bb = Aabb::empty();
            for l in &sel {
                let p = self.doc.part(*l).unwrap().clone();
                let b = self.lib.part(&p.name).body().transformed(&p.m);
                bb.add(b.min);
                bb.add(b.max);
            }
            Vec3::new(0.0, -(bb.max.y - bb.min.y), 0.0)
        } else {
            let o = self.tools.clone_offset;
            Vec3::new(o[0], -o[1], o[2])
        };
        self.push_undo();
        let step = if self.all_steps && self.mode == Mode::Build { self.step_count() - 1 } else { self.step };
        let mut parts: Vec<PartLine> = sel.iter().map(|l| self.doc.part(*l).unwrap().clone()).collect();
        self.doc.glue_copies(&mut parts);
        let mut new_sel: Vec<usize> = Vec::new();
        for mut p in parts {
            p.orig = None;
            p.hidden = false;
            p.m = Mat4::from_translation(offset) * p.m;
            let sm = self.sm();
            let (idx, n) = self.doc.insert_part(&sm, step, p);
            for s in new_sel.iter_mut() {
                if *s >= idx {
                    *s += n;
                }
            }
            new_sel.push(idx);
        }
        let count = new_sel.len();
        self.selection = new_sel;
        self.changed();
        count
    }

    /// Hide or show lines (one undo step). Doesn't touch the file text.
    pub fn set_hidden(&mut self, lines: &[usize], hidden: bool) {
        if lines.is_empty() {
            return;
        }
        self.push_undo();
        for l in lines {
            if let Some(Line::Part(p)) = self.doc.lines.get_mut(*l) {
                p.hidden = hidden;
            }
        }
        if hidden {
            self.selection.retain(|s| !lines.contains(s));
        }
        self.mesh_dirty = true;
        self.refresh();
    }

    pub fn show_all(&mut self) {
        let lines: Vec<usize> = self.doc.lines.iter().enumerate().filter(|(_, l)| matches!(l, Line::Part(p) if p.hidden)).map(|(i, _)| i).collect();
        self.set_hidden(&lines, false);
    }

    /// Connectors of every visible part, in world space, with their line.
    pub fn visible_connectors(&mut self) -> Vec<(usize, Conn)> {
        let mut out = Vec::new();
        for i in self.visible_instances() {
            for c in world_conns(&mut self.lib, &i) {
                out.push((i.line, c));
                if out.len() > 6000 {
                    return out;
                }
            }
        }
        out
    }

    /// Flexible tool click: the first connector, then the second makes the part between them.
    pub fn flex_click(&mut self, pos: Pos2) -> Option<usize> {
        let Some((line, mut c)) = self.connectors_at(pos).first().copied() else {
            self.status = "Nothing connects there; click one of the marks.".into();
            return None;
        };
        // A hose leaves a hole the way the hole opens.
        if matches!(c.kind, ConnKind::PinHole | ConnKind::AxleHole | ConnKind::Clip) {
            c = Conn { axis: -c.axis, lo: -c.hi, hi: -c.lo, ..c };
        }
        let Some((first_line, a)) = self.tools.flex_first.take() else {
            self.tools.flex_first = Some((line, c));
            return None;
        };
        let spec = match self.flex_spec(self.tools.flex_kind, (first_line, a), (line, c), self.tools.flex_slack) {
            Ok(s) => s,
            Err(e) => {
                self.status = e;
                return None;
            }
        };
        let col = self.flex_color(&spec);
        Some(self.add_flexible(&crate::flex::FlexSpec { falls: self.tools.flex_falls, ..spec }, col))
    }

    /// What to bend between two parts' connectors, or why that can't be done.
    pub fn flex_spec(&mut self, kind: crate::flex::FlexKind, mut from: (usize, Conn), mut to: (usize, Conn), slack: f32) -> Result<crate::flex::FlexSpec, String> {
        if kind.check_ends(&from.1, &to.1)? {
            std::mem::swap(&mut from, &mut to);
        }
        let ((fl, a), (tl, b)) = (from, to);
        let (ra, rb) = (self.band_radius(fl, a), self.band_radius(tl, b));
        let (ua, ub) = (self.up_at(fl, &a), self.up_at(tl, &b));
        Ok(crate::flex::FlexSpec { kind, a: a.pos, da: a.axis, b: b.pos, db: b.axis, slack, ra, rb, ua, ub, falls: false })
    }

    /// The part on `line` that has connector `c`: a submodel's parts share its line.
    fn part_with(&mut self, line: usize, c: &Conn) -> Option<Instance> {
        let of: Vec<Instance> = self.instances.iter().filter(|i| i.line == line).cloned().collect();
        of.into_iter().find(|i| crate::spots::with_mouths(&mut self.lib, i).iter().any(|k| k.kind == c.kind && (k.pos.distance(c.pos) < 0.5 || k.kind.axial() && k.covers(c.pos, c.axis))))
    }

    /// Which way is up for a plug at connector `c` of the part on `line` (`flex::plug_up`).
    fn up_at(&mut self, line: usize, c: &Conn) -> Vec3 {
        crate::flex::plug_up(&self.part_with(line, c).map_or(Mat4::IDENTITY, |i| i.m), c)
    }

    /// How far a band wrapped round the part at a connector sits from its axle: just inside
    /// the rim of a pulley or wheel, snug round a bare axle.
    pub fn band_radius(&mut self, line: usize, c: Conn) -> f32 {
        let Some(i) = self.instances.iter().find(|i| i.line == line).cloned() else { return 4.0 };
        let b = self.lib.part(&i.name).body().transformed(&i.m);
        let e = b.max - b.min;
        let ax = c.axis.normalize_or(Vec3::Z).abs();
        let across = (e - ax * e.dot(ax)).max_element();
        (across * 0.5 * 0.85).max(4.0)
    }

    /// The colour a new flexible part gets: the chosen one, but LEGO's cables go on in the colour of
    /// the wire they start at (SPIKE's is white, the others' black) and EV3's are black.
    pub fn flex_color(&mut self, s: &crate::flex::FlexSpec) -> u32 {
        use crate::flex::FlexKind;
        match s.kind {
            FlexKind::Ev3 => return 0,
            FlexKind::PoweredUp | FlexKind::PowerFunctions => {}
            _ => return self.cur_color,
        }
        for i in &self.instances.clone() {
            let at = i.m.inverse().transform_point3(s.a);
            let g = self.lib.part(&i.name);
            if g.conns.iter().any(|c| c.kind.wire_end().is_some_and(|w| w.ends_with("Wire")) && c.pos.distance(at) < 0.5) {
                let far = |t: &[Vec3; 3]| t.iter().map(|p| p.distance(at)).sum::<f32>();
                return g.tris.iter().filter(|t| t.1 != 16).min_by(|a, b| far(&a.0).total_cmp(&far(&b.0))).map_or(0, |t| t.1);
            }
        }
        0
    }

    /// Make a flexible part and place it in the current step (one undo step). It goes round what is in
    /// its way, or down to the ground.
    pub fn add_flexible(&mut self, spec: &crate::flex::FlexSpec, color: u32) -> usize {
        let others = self.instances.clone();
        let ground = self.cable_ground();
        let (name, len, through) = self.lay(spec, &others, ground);
        let line = self.add_part(&name, Mat4::from_translation(spec.a), color);
        self.status = format!("Added: {}, {:.1} studs ({:.0} cm) long", spec.kind.shown(), len, len * 0.8) + &self.no_clear_way(through.iter().map(|k| &others[*k]));
        line
    }

    /// For the status line: that there is no clear way, and what a flexible part goes through.
    fn no_clear_way<'a>(&mut self, through: impl IntoIterator<Item = &'a Instance>) -> String {
        let names: BTreeSet<String> = through.into_iter().map(|i| self.lib.description(&i.name)).collect();
        if names.is_empty() {
            return String::new();
        }
        let more = if names.len() > 3 { "…" } else { "" };
        format!("; {}: {} {}{more}", crate::i18n::t("no clear way"), crate::i18n::t("it goes through"), names.into_iter().take(3).collect::<Vec<_>>().join(", "))
    }

    /// These parts as something for a cable to be laid among.
    fn among(&mut self, parts: &[Instance]) -> Vec<crate::lay::Other> {
        crate::lay::among(&mut self.lib, parts)
    }

    /// The ground that cables fall to: the workplane. With nothing but cables shown that is their own lowest
    /// point; then it is the lowest of the hidden parts.
    pub fn cable_ground(&mut self) -> f32 {
        if self.instances.iter().any(|i| !crate::flex::is_flex(&i.name) && self.visible(i)) {
            return self.ground_level();
        }
        let all = self.instances.clone();
        let b = build_box(&mut self.lib, &all);
        if b.is_empty() { 0.0 } else { b.max.y }
    }

    /// Finds the way for a flexible part among `others` and makes its file: its name, how long it is in
    /// studs, and which of the others it goes through.
    pub fn lay(&mut self, spec: &crate::flex::FlexSpec, others: &[Instance], ground: f32) -> (String, f32, Vec<usize>) {
        crate::lay::file(&mut self.lib, spec, others, ground)
    }

    /// Lets every cable, hose and string among these parts fall to the ground the others stand on, still
    /// connected: for a picture. The model keeps its own.
    pub fn let_cables_fall(&mut self, parts: &mut [Instance]) {
        let ground = build_box(&mut self.lib, &*parts).max.y;
        let flexible: Vec<usize> = (0..parts.len()).filter(|k| crate::flex::is_flex(&parts[*k].name)).collect();
        let specs: Vec<_> = flexible.into_iter().filter_map(|k| Some((k, crate::flex::FlexSpec { falls: true, ..self.laid(&parts[k])?.0 }))).collect();
        crate::lay::each(&mut self.lib, parts, &specs, ground);
    }

    /// What the flexible part `i` was asked to do, and the line it lies along.
    pub fn laid(&self, i: &Instance) -> Option<(crate::flex::FlexSpec, Vec<Vec3>)> {
        crate::lay::laid(&self.lib, i)
    }

    /// The lines of the parts that the flexible part on `line` goes through.
    pub fn in_the_way(&mut self, line: usize) -> Vec<usize> {
        let (mine, others): (Vec<Instance>, Vec<Instance>) = self.instances.iter().cloned().partition(|i| i.line == line);
        let Some((s, way)) = mine.first().and_then(|i| self.laid(i)) else { return Vec::new() };
        let hit: BTreeSet<usize> = crate::lay::through(&s, &way, &self.among(&others)).into_iter().map(|k| others[k].line).collect();
        hit.into_iter().collect()
    }

    /// The flexible parts of `all` that have a line of their own here. One inside a submodel shares the
    /// submodel's, and may stand among other parts in every copy: it is laid where the submodel is edited.
    pub fn flexible(&self, all: &[Instance]) -> Vec<usize> {
        (0..all.len()).filter(|k| crate::flex::is_flex(&all[*k].name) && self.doc.part(all[*k].line).is_some_and(|p| p.name == all[*k].name)).collect()
    }

    /// Lays the flexible parts on `lines` again, or all of them when none of those is one, round the other
    /// parts or down to the ground (one undo step). Slack and falling stay as each has them unless given.
    /// Returns their lines.
    pub fn lay_again(&mut self, lines: &[usize], slack: Option<f32>, falls: Option<bool>) -> Vec<usize> {
        let mut all = self.instances.clone();
        let mut picked = self.flexible(&all);
        if picked.iter().any(|k| lines.contains(&all[*k].line)) {
            picked.retain(|k| lines.contains(&all[*k].line));
        }
        let was: Vec<_> = picked.into_iter().filter_map(|k| self.laid(&all[k]).map(|l| (k, l))).collect();
        let specs: Vec<_> = was.iter().map(|(k, (s, _))| (*k, crate::flex::FlexSpec { slack: slack.unwrap_or(s.slack), falls: falls.unwrap_or(s.falls), ..*s })).collect();
        if specs.is_empty() {
            self.status = crate::i18n::t("There is no flexible part here to lay again.").into();
            return Vec::new();
        }
        let ground = self.cable_ground();
        let through = crate::lay::each(&mut self.lib, &mut all, &specs, ground);
        // One that lies the same as before keeps its file.
        let same = |ed: &Self, i: &Instance, (s, way): &(crate::flex::FlexSpec, Vec<Vec3>)| {
            ed.laid(i).is_some_and(|(t, new)| (t.slack, t.falls, new.len()) == (s.slack, s.falls, way.len()) && new.iter().zip(way).all(|(p, q)| p.distance(*q) < 0.01))
        };
        let other: Vec<usize> = was.iter().filter(|(k, l)| !same(self, &all[*k], l)).map(|w| w.0).collect();
        if !other.is_empty() {
            self.push_undo();
            for k in other {
                if let Some(p) = self.doc.part_mut(all[k].line) {
                    (p.name, p.m) = (all[k].name.clone(), all[k].m);
                }
            }
            self.changed();
        }
        let blocked = self.no_clear_way(through.iter().flatten().map(|k| &all[*k]));
        self.status = format!("{}: {}{blocked}", crate::i18n::t("Flexible parts laid again"), specs.len());
        specs.iter().map(|s| all[s.0].line).collect()
    }

    /// Lays flexible parts again when an edit moved what they are connected to, put something in their
    /// way or changed the ground they lie on. The others stay exactly as they are. `undo` holds the model
    /// as it was before the edit, so undoing brings the old bend back with the part.
    pub fn follow_cables(&mut self) {
        use crate::flex::is_flex;
        if !self.doc.lines.iter().any(|l| matches!(l, Line::Part(p) if is_flex(&p.name))) {
            return;
        }
        let sm = self.sm();
        let Some((prev, then)) = self.undo.last().and_then(|d| Some((d, d.submodels().into_iter().nth(self.model)?))).filter(|p| p.1.name == sm.name) else { return };
        let (old, mut new) = (collect_instances(prev, &then), collect_instances(&self.doc, &sm));
        // The same lines, moved: adding or removing parts moves nothing.
        let moves = prev.lines.len() == self.doc.lines.len() && old.len() == new.len();
        // What is new or stands somewhere else, and what is gone from where it was.
        let spot = |i: &Instance| (i.name.clone(), i.m.to_cols_array().map(|v| (v * 1000.0).round() as i64));
        let mut count: HashMap<_, i32> = HashMap::new();
        old.iter().for_each(|i| *count.entry(spot(i)).or_default() += 1);
        let fresh: Vec<bool> = new.iter().map(|i| { let n = count.entry(spot(i)).or_default(); *n -= 1; *n < 0 }).collect();
        let gone: Vec<Instance> = old.iter().filter(|i| count.get_mut(&spot(i)).is_some_and(|n| { *n -= 1; *n >= 0 })).filter(|i| !is_flex(&i.name)).cloned().collect();
        if !fresh.contains(&true) && gone.is_empty() {
            return;
        }
        let cables = self.flexible(&new);
        if cables.is_empty() {
            return;
        }
        self.collect();
        let edit = crate::follow::Edit { cables, moves, ground: self.cable_ground(), old, new, fresh, gone };
        if self.tools.lay_aside {
            // Finding the ways takes a while: the window goes on meanwhile.
            let named: HashSet<String> = edit.new.iter().filter(|i| is_flex(&i.name)).map(|i| norm_name(&i.name)).collect();
            let mut lib = self.lib.copy_with(|n| named.contains(n) || crate::flex::is_plug(n));
            self.tools.laying = Some(std::thread::spawn(move || edit.follow(&mut lib)));
        } else {
            let laid = edit.follow(&mut self.lib);
            self.put_laid(laid);
        }
    }

    fn put_laid(&mut self, laid: crate::lay::Laid) {
        for c in laid.cables {
            self.lib.put_made(&c.name, c.bytes, c.shape);
            if let Some(p) = self.doc.part_mut(c.line).filter(|p| p.name == c.was) {
                (p.name, p.m) = (c.name, c.m);
            }
        }
        let blocked = self.no_clear_way(&laid.through);
        if !blocked.is_empty() {
            self.status = format!("{}: {}{blocked}", crate::i18n::t("Flexible parts laid again"), laid.n);
        }
    }

    /// Puts the cables that were laid while the window went on into the model once they are ready, or waits
    /// for them: before anything else is done to the model.
    pub fn take_laid(&mut self, wait: bool) {
        if !self.tools.laying.as_ref().is_some_and(|l| wait || l.is_finished()) {
            return;
        }
        if let Some(Ok(laid)) = self.tools.laying.take().map(|l| l.join()).filter(|l| l.as_ref().is_ok_and(|l| l.n > 0)) {
            self.put_laid(laid);
            self.settled();
        }
    }

    /// The part under the mouse.
    fn part_at(&mut self, pos: Pos2) -> Option<usize> {
        let (o, d) = self.ray_at(pos);
        self.pick(o, d).map(|p| p.0)
    }

    /// The plug of part `line` and the socket on `onto` that it goes into (or the other way round), when
    /// they have such a pair: free ones first, then the nearest to `pos`.
    fn plug_between(&mut self, line: usize, onto: Option<usize>, pos: Pos2) -> Option<(usize, Conn, usize, Conn)> {
        let all = self.tool_places();
        let mut best: Option<((bool, f32), (usize, Conn, usize, Conn))> = None;
        for (a, _) in all.iter().filter(|s| s.0.line == line && s.0.conn.kind.plug()) {
            for (b, used) in all.iter().filter(|s| s.0.line != line && onto.is_none_or(|o| s.0.line == o) && a.conn.kind.mates(s.0.conn.kind)) {
                // Before the other part is picked it is the first one's own place that counts.
                let at = if onto.is_some() { b.at } else { a.at };
                let score = (*used, self.to_screen(at).map_or(f32::MAX, |p| p.0.distance(pos)));
                if best.as_ref().is_none_or(|x| score < x.0) {
                    best = Some((score, (a.line, a.conn, b.line, b.conn)));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Two parts that have a plug for each other (an engine and its mount, a clutch and a gearbox) join
    /// by a click on each, wherever: their marks may lie underneath or among many others.
    fn connect_parts(&mut self, pos: Pos2) -> Option<bool> {
        let line = self.part_at(pos)?;
        match self.tools.connect_first {
            Some((first, _)) if first != line => {
                let (a, x, b, y) = self.plug_between(first, Some(line), pos)?;
                self.tools.connect_first = None;
                Some(self.join_connectors((a, x), (b, y)))
            }
            _ => {
                let (a, x, ..) = self.plug_between(line, None, pos)?;
                self.tools.connect_first = Some((a, x));
                Some(false)
            }
        }
    }

    /// Connect tool click. Returns true when two parts were joined.
    pub fn connect_click(&mut self, pos: Pos2) -> bool {
        let near = self.connectors_at(pos);
        // Off the marks, or on one that doesn't go with the first: then the parts themselves count.
        let marked = match (near.first(), self.tools.connect_first) {
            (None, _) => false,
            (Some(n), Some((first, a))) => n.0 != first && near.iter().any(|n| n.0 != first && a.kind.mates(n.1.kind)) || n.0 == first && self.part_at(pos).is_none_or(|p| p == first),
            _ => true,
        };
        if !marked {
            if let Some(joined) = self.connect_parts(pos) {
                return joined;
            }
        }
        let Some(&(line, c)) = near.first() else {
            let picked = self.tools.connect_first.is_some();
            self.status = if picked { "Nothing there fits; click one of the marks." } else { "Nothing connects there; click one of the marks." }.into();
            return false;
        };
        let Some((first_line, a)) = self.tools.connect_first else {
            self.tools.connect_first = Some((line, c));
            return false;
        };
        if line == first_line {
            self.tools.connect_first = Some((line, c));
            return false;
        }
        self.tools.connect_first = None;
        if self.doc.mates(&[first_line]).contains(&line) {
            self.status = crate::i18n::t("They are glued together already.").into();
            return false;
        }
        // Another part's mark may lie over the wanted one: then the next nearest that does go on.
        let joined = near.into_iter().any(|next| next.0 != first_line && self.join_connectors((first_line, a), next));
        if let Some(why) = self.tools.joint_says.take() {
            if !joined {
                self.status = crate::i18n::t(why).into();
            }
        } else if !joined {
            self.status = format!("This {} doesn't go into that {} from there.", crate::spots::name(a.kind).to_lowercase(), crate::spots::name(c.kind).to_lowercase());
        }
        joined
    }

    /// Move part `line` so its connector `a` sits on connector `b` of the part on `onto`, turned to
    /// match. False when the two don't go together.
    pub fn join_connectors(&mut self, (line, a): (usize, Conn), (onto, b): (usize, Conn)) -> bool {
        let (Some(i), Some(on)) = (self.part_with(line, &a), self.part_with(onto, &b)) else { return false };
        // What is glued to the part comes along.
        let lines = self.doc.mates(&[line]);
        if lines.contains(&onto) {
            return false;
        }
        // A pin's tip and a hole's mouth are listed as studs too: those two mean the pin and the hole,
        // and a stud that goes into a hole takes the mouth's.
        // So do a neck's stud and a head's opening.
        let mut meant = |i: &Instance, c: Conn| {
            let all = crate::spots::with_mouths(&mut self.lib, i);
            let neck = crate::figures::neck(&all, &c);
            neck.into_iter().chain(all.into_iter().filter(|k| k.holds(&c) || c.holds(k) && k.pos.distance(c.pos) < 3.0)).chain([c]).collect::<Vec<_>>()
        };
        let (xs, ys) = (meant(&i, a), meant(&on, b));
        let Some((x, y)) = xs.iter().find_map(|x| ys.iter().find(|y| x.kind.mates(y.kind)).map(|y| (*x, *y))) else { return false };
        // A universal joint that a shaft holds already bends towards the other one.
        match self.bend_joint((line, &x), (onto, &y)) {
            Some(Ok(())) => {
                self.status = crate::i18n::t("Joined: the joint bends to that shaft.").into();
                return true;
            }
            Some(Err(e)) => {
                self.tools.joint_says = Some(e);
                return false;
            }
            None => {}
        }
        let t = if matches!(x.kind, crate::ujoint::FORK | crate::ujoint::PEGS) {
            let all = self.instances.clone();
            match crate::ujoint::seat(&mut self.lib, &i, &on, &all) {
                Some(t) => t,
                None => return false,
            }
        } else if x.kind.axial() {
            let screw = self.lib.part(&i.name).screw() || self.lib.part(&on.name).screw();
            let all = self.instances.clone();
            let (moving, staying) = if screw { (world_conns(&mut self.lib, &i), self.on_line(&y, &all, &lines)) } else { Default::default() };
            let ways: Vec<Mat4> = [false, true].into_iter().filter_map(|over| put_on(&mut self.lib, (&i, &x, &moving), (&on, &y, &staying), over)).collect();
            // A pin or screw goes in at the end of the hole that was picked: from there towards the hole's middle.
            let pin = screw || x.kind == ConnKind::Pin || y.kind == ConnKind::Pin;
            let way = |c: &Conn, picked: &Conn| if c.kind == ConnKind::PinHole { c.pos + c.axis * ((c.lo + c.hi) / 2.0) - picked.pos } else { c.axis };
            // A stick goes into a hand or a clip on the side where there is room.
            let stick = !screw && (x.kind == ConnKind::Bar || y.kind == ConnKind::Bar);
            let pieces: Vec<Instance> = if stick { all.iter().filter(|p| lines.contains(&p.line)).cloned().collect() } else { Vec::new() };
            let goes = |t: &&Mat4| if stick { !self.bumps(&pieces, **t, &all, &lines) } else { !pin || t.transform_vector3(way(&x, &a)).dot(way(&y, &b)) > -0.1 };
            match ways.iter().find(goes).or(ways.first()) {
                Some(t) => *t,
                None => return false,
            }
        } else if matches!(x.kind, ConnKind::Joint(..)) && !x.kind.keyed() && x.kind.tyre_ways(y.kind).is_none() {
            // By the smaller turn: a door or a head goes in the way up it is held. Studio lists both halves
            // of a joint pointing the same way.
            let (from, to) = (x.axis.normalize(), y.axis.normalize());
            let turn = glam::Quat::from_rotation_arc(from, if from.dot(to) > -0.01 { to } else { -to });
            let mut ways = [0.0, 2.0, 1.0, -1.0].map(|quarters: f32| {
                let swing = glam::Quat::from_axis_angle(to, quarters * std::f32::consts::FRAC_PI_2);
                Mat4::from_translation(y.pos) * Mat4::from_quat(swing * turn) * Mat4::from_translation(-x.pos)
            });
            // What hangs on a hinge swings round to where there is room: a door that opens to the other side.
            if matches!(x.kind, ConnKind::Joint(6, _)) {
                // An arm on the wrong shoulder would lie inside the torso: it turns round there, still upright.
                if crate::figures::limb(x.kind) {
                    let (ga, gb) = (self.lib.part(&i.name), self.lib.part(&on.name));
                    let within = |t: &Mat4| {
                        let (a, b) = (ga.body().transformed(&(*t * i.m)), gb.body().transformed(&on.m));
                        crate::ldraw::bodies_cross(&ga, &(*t * i.m), &gb, &on.m, a.min.max(b.min), a.max.min(b.max))
                    };
                    let up = if to.y.abs() < 0.7 { Vec3::Y } else { Vec3::X };
                    let round = Mat4::from_translation(y.pos) * Mat4::from_axis_angle(up.reject_from_normalized(to).normalize(), std::f32::consts::PI) * Mat4::from_translation(-y.pos) * ways[0];
                    if within(&ways[0]) && !within(&round) {
                        ways[0] = round;
                    }
                }
                let all = self.instances.clone();
                let pieces: Vec<Instance> = all.iter().filter(|p| lines.contains(&p.line)).cloned().collect();
                ways.into_iter().find(|t| !self.bumps(&pieces, *t, &all, &lines)).unwrap_or(ways[0])
            } else {
                ways[0]
            }
        } else {
            let turn = if x.kind.keyed() {
                let (ux, uy) = (self.up_at(line, &x), self.up_at(onto, &y));
                crate::flex::plug_turn(&x, ux, &y, uy)
            } else {
                crate::tyres::turn(&x, &y)
            };
            Mat4::from_translation(y.pos) * Mat4::from_quat(turn) * Mat4::from_translation(-x.pos)
        };
        self.push_undo();
        for l in lines {
            if let Some(p) = self.doc.part_mut(l) {
                p.m = t * p.m;
            }
        }
        self.selection = vec![line];
        self.status = "Joined.".into();
        self.changed();
        true
    }

    /// PNG of the current camera view (hidden parts left out) with the chosen background.
    pub fn render_png(&mut self, path: &std::path::Path) -> Result<(u32, u32), String> {
        let img = self.render_view_image();
        img.save(path).map_err(|e| e.to_string())?;
        Ok(img.dimensions())
    }

    pub fn render_view_image(&mut self) -> image::RgbaImage {
        let k = self.tools.render_scale.clamp(1, 4) as f32;
        let (w, h) = ((self.view_rect.width() * k).max(16.0) as u32, (self.view_rect.height() * k).max(16.0) as u32);
        let bg = self.tools.render_bg.rgba();
        self.picture(w, h, bg).0
    }

    /// The model as the camera sees it (hidden parts and later steps left out), `w` x `h`
    /// pixels over `bg`. The Render tool and MCP's render_view both draw here: on the GPU with
    /// no window, or in software when there is no GPU or the picture is bigger than it draws.
    pub fn picture(&mut self, w: u32, h: u32, bg: [u8; 4]) -> (image::RgbaImage, &'static str) {
        let items: Vec<(Instance, Look)> = self.visible_instances().into_iter().map(|i| (i, Look::Lit)).collect();
        let mesh = render::build_mesh(&mut self.lib, &items, true);
        let (vp, view) = (self.cam.view_proj(w as f32 / h.max(1) as f32), self.cam.view());
        let f = |c: u8| c as f32 / 255.0;
        if let Ok(g) = self.offscreen.get_or_insert_with(render::Headless::new) {
            match g.picture(&mesh, [w, h], vp, [f(bg[0]), f(bg[1]), f(bg[2]), f(bg[3])]) {
                Ok(img) => return (img, "gpu"),
                Err(e) => eprintln!("picture: {e}; drawing in software"),
            }
        }
        (export::raster_view(&mesh, w, h, vp, view, bg), "software")
    }

    /// Marks every visible part that isn't attached to the main (largest) connected group.
    pub fn run_stability(&mut self) -> usize {
        // Flexible parts hang on by their ends: they never count as loose.
        let vis: Vec<Instance> = self.visible_instances().into_iter().filter(|i| !crate::flex::is_flex(&i.name)).collect();
        let (roots, _) = connectivity(&mut self.lib, &vis);
        let mut sizes: HashMap<usize, usize> = HashMap::new();
        for r in &roots {
            *sizes.entry(*r).or_default() += 1;
        }
        let main = sizes.iter().max_by_key(|(r, s)| (**s, usize::MAX - **r)).map(|(r, _)| *r);
        let marks: HashSet<usize> = vis.iter().zip(&roots).filter(|(_, r)| Some(**r) != main).map(|(i, _)| i.line).collect();
        let n = marks.len();
        self.tools.unstable = Some(marks);
        self.tools.clutch = None;
        self.tools.tipping = None;
        self.status = if n == 0 { "Stability: everything is attached.".into() } else { format!("Stability: {n} part(s) not attached to the main build (marked yellow).") };
        self.mesh_dirty = true;
        n
    }

    /// What each part weighs, read from the person's Stud.io on first use (without it, worked out from its size).
    pub fn part_weights(&mut self) -> std::sync::Arc<crate::clutch::Weights> {
        if self.clutch_weights.is_none() {
            let dir = crate::clutch::studio_data_dir(self.lib.root.as_deref());
            self.clutch_weights = Some(std::sync::Arc::new(crate::clutch::Weights::load(dir)));
        }
        self.clutch_weights.clone().unwrap()
    }

    /// Studio's clutch-power test on the visible parts (see `clutch.rs`): weak joints are
    /// painted 320 / 4 (warnings) and 5 / 351 (cautions), everything else Trans-Clear.
    /// Returns (warnings, cautions).
    pub fn run_clutch_test(&mut self) -> (usize, usize) {
        let weights = self.part_weights();
        let (at, vis): (Vec<usize>, Vec<Instance>) = self.instances.iter().enumerate().filter(|(_, i)| self.visible(i)).map(|(k, i)| (k, i.clone())).unzip();
        let (_, overlaps) = connectivity(&mut self.lib, &vis);
        let mass: Vec<f32> = vis
            .iter()
            .map(|i| {
                let b = self.lib.part(&i.name).body();
                let cols = [i.m.x_axis.truncate().length(), i.m.y_axis.truncate().length(), i.m.z_axis.truncate().length()];
                crate::clutch::grams(&mut self.lib, &weights, &i.name, (b.max - b.min) * Vec3::from(cols))
            })
            .collect();
        // Centre of mass first, as Studio's stability test does: world boxes of the
        // parts' full geometry.
        let boxes: Vec<(Vec3, Vec3)> = vis
            .iter()
            .map(|i| {
                let b = self.lib.part(&i.name).bbox();
                let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
                for k in 0..8 {
                    let c = Vec3::new(if k & 1 == 0 { b.min.x } else { b.max.x }, if k & 2 == 0 { b.min.y } else { b.max.y }, if k & 4 == 0 { b.min.z } else { b.max.z });
                    let w = i.m.transform_point3(c);
                    lo = lo.min(w);
                    hi = hi.max(w);
                }
                (lo, hi)
            })
            .collect();
        // Glue holds more than any clutch: five joints, as many as the test asks of the firmest.
        let mut links = overlaps.links;
        for pair in overlaps.glued {
            links.entry(pair).or_default().extend([100.0; 5]);
        }
        let mut tipping = crate::clutch::centre_of_mass(&boxes, &mass, &links);
        for t in &mut tipping {
            for p in &mut t.parts {
                *p = at[*p];
            }
        }
        let tips = tipping.iter().filter(|t| t.tips()).count();
        self.tools.tipping = Some(tipping);
        let keys = crate::clutch::simulate(&links, &mass);
        let (warn, caution) = crate::clutch::counts(&keys);
        let paint: HashMap<usize, u32> = at
            .iter()
            .zip(&keys)
            .map(|(i, k)| (*i, k.map(|k| crate::clutch::KEY_COLOUR[k as usize]).unwrap_or(crate::clutch::FINE_COLOUR)))
            .collect();
        self.tools.unstable = None;
        self.tools.clutch = Some((paint, warn, caution));
        let listed = if weights.source.is_some() { "weights from Studio's parts list" } else { "weights estimated (no Studio install found)" };
        let balance = if tips == 0 { "Balanced".to_string() } else { format!("{tips} structure(s) tip over") };
        self.status = if warn + caution == 0 {
            format!("{balance}; clutch power: every joint holds ({listed}).")
        } else {
            format!("{balance}; clutch power: {warn} warning(s) (red), {caution} caution(s) (pink) ({listed}).")
        };
        self.mesh_dirty = true;
        (warn, caution)
    }

    pub fn open_instructions(&mut self) {
        self.mode = Mode::Instructions;
        self.all_steps = false;
        self.step = 0;
        self.selection.clear();
        self.mesh_dirty = true;
    }

    pub fn mosaic_palette(&self, set: ColourSet) -> Vec<(u32, [u8; 3])> {
        let codes: Vec<u32> = match set {
            ColourSet::Basic => vec![0, 1, 2, 4, 5, 9, 10, 14, 15, 19, 22, 25, 28, 70, 71, 72, 191, 272, 288, 320],
            ColourSet::Greys => vec![0, 72, 71, 15],
            ColourSet::AllSolid => self.lib.colours.palette().into_iter().filter(|c| self.lib.colours.get(*c).rgba[3] == 255 && *c < 512).collect(),
        };
        codes.into_iter().map(|c| (c, { let k = self.lib.colours.get(c).rgba; [k[0], k[1], k[2]] })).collect()
    }

    /// Turns a picture into 1×1 plates (or tiles) lying flat, `width` studs wide, in a new
    /// step beside the model. One undo step. Returns the number of parts placed.
    // ponytail: one 1×1 part per pixel; merge runs into 1×2/1×4 plates to cut part count.
    pub fn make_mosaic(&mut self, img: &image::RgbaImage, width: u32, set: ColourSet, tiles: bool) -> usize {
        let width = width.clamp(1, 128);
        let height = ((img.height() as f32 * width as f32 / img.width().max(1) as f32).round() as u32).clamp(1, 128);
        let small = image::imageops::resize(img, width, height, image::imageops::FilterType::Triangle);
        let pal = self.mosaic_palette(set);
        let nearest = |p: [u8; 3]| {
            pal.iter()
                .min_by_key(|(_, c)| {
                    let rm = (p[0] as i32 + c[0] as i32) / 2;
                    let (dr, dg, db) = (p[0] as i32 - c[0] as i32, p[1] as i32 - c[1] as i32, p[2] as i32 - c[2] as i32);
                    ((512 + rm) * dr * dr >> 8) + 4 * dg * dg + ((767 - rm) * db * db >> 8)
                })
                .map(|c| c.0)
                .unwrap_or(15)
        };
        // Beside the model, on the ground, on the stud grid.
        let mut bb = Aabb::empty();
        for i in &self.instances {
            let b = self.lib.part(&i.name).bbox().transformed(&i.m);
            bb.add(b.min);
            bb.add(b.max);
        }
        let (x0, z0) = if bb.is_empty() { (0.0, 0.0) } else { (((bb.max.x + 40.0) / STUD).ceil() * STUD, (bb.min.z / STUD).floor() * STUD) };
        let part = if tiles { "3070b.dat" } else { "3024.dat" };
        let plate = |name: &str, color: u32, pos: Vec3| PartLine { color, m: Mat4::from_translation(pos), name: name.into(), orig: None, hidden: false, glow: None, glue: None, play: None };
        // Two backing layers of 2x2 plates hold the pixels together like a real build: the
        // upper one under the pixels, the lower one shifted a stud to bridge its seams.
        let mut lines: Vec<PartLine> = Vec::new();
        let (cx, cz) = (width.div_ceil(2), height.div_ceil(2));
        let bridge = |n: u32| -> Vec<f32> { if n <= 1 { vec![20.0] } else { (0..n - 1).map(|i| 40.0 * i as f32 + 40.0).collect() } };
        for bx in bridge(cx) {
            for bz in bridge(cz) {
                lines.push(plate("3022.dat", 72, Vec3::new(x0 + bx, -PLATE, z0 + bz)));
            }
        }
        for i in 0..cx {
            for k in 0..cz {
                lines.push(plate("3022.dat", 72, Vec3::new(x0 + 40.0 * i as f32 + 20.0, -2.0 * PLATE, z0 + 40.0 * k as f32 + 20.0)));
            }
        }
        let mut count = 0;
        for j in 0..height {
            for i in 0..width {
                let px = small.get_pixel(i, j).0;
                if px[3] < 128 {
                    continue;
                }
                let color = nearest([px[0], px[1], px[2]]);
                // Seen from above, +X is right and +Z is up, so row 0 goes to the far side.
                let pos = Vec3::new(x0 + 10.0 + STUD * i as f32, -3.0 * PLATE, z0 + 10.0 + STUD * (height - 1 - j) as f32);
                lines.push(plate(part, color, pos));
                count += 1;
            }
        }
        self.push_undo();
        let step = self.step_count();
        let sm = self.sm();
        let mut rest = lines.into_iter();
        if let Some(first) = rest.next() {
            // One insert opens the new step; the rest follow it in one splice (fast).
            let (idx, _) = self.doc.insert_part(&sm, step, first);
            self.doc.lines.splice(idx + 1..idx + 1, rest.map(Line::Part));
        }
        self.selection.clear();
        self.changed();
        count
    }

    fn handles_active(&self) -> bool {
        self.mode == Mode::Build
            && self.placing.is_none()
            && !self.selection.is_empty()
            && matches!(self.tools.tool, Tool::Select | Tool::Move | Tool::Hinge | Tool::Clone)
    }

    /// Screen geometry of the handles: pivot, axis-arrow tips, rotate-arc polylines.
    fn handle_geom(&mut self) -> Option<(Pos2, [Pos2; 3], [Vec<Pos2>; 3])> {
        if !self.handles_active() {
            return None;
        }
        // In the Hinge tool they sit on the connection, with one arc about its axis (a ball has all three).
        let held = self.hinge_held();
        let c = held.as_ref().map_or_else(|| self.pivot_world(), |h| h.at);
        let (pc, _) = self.to_screen(c)?;
        let len = self.cam.dist * 0.12;
        let mut tips = [pc; 3];
        for (a, tip) in tips.iter_mut().enumerate() {
            *tip = self.to_screen(c + held.as_ref().map_or(axis_dir(a), |h| h.about(a)) * len)?.0;
        }
        // Studio's rotate arcs: a short arc per axis just outside the selection, on the side
        // facing the viewer, from its negative end to its positive end.
        let bb = self.selection_box();
        let size = if bb.is_empty() { len } else { (bb.max - bb.min).length() * 0.5 };
        let r = (size * 0.62).clamp(self.cam.dist * 0.04, self.cam.dist * 0.16);
        let toward = self.cam.dir();
        let ring = |app: &crate::editor::Editor, a: usize| -> Vec<Pos2> {
            if held.as_ref().is_some_and(|h| !h.turns(a)) {
                return vec![];
            }
            let n = held.as_ref().map_or(axis_dir(a), |h| h.about(a));
            let mut w = toward - n * toward.dot(n);
            if w.length() < 0.2 {
                w = if a == 1 { Vec3::X } else { Vec3::NEG_Y };
                w -= n * w.dot(n);
            }
            let w = w.normalize();
            let v = n.cross(w);
            (0..=14)
                .filter_map(|k| {
                    let t = (k as f32 / 14.0 - 0.5) * RING_SPAN;
                    app.to_screen(c + (w * t.cos() + v * t.sin()) * r).map(|p| p.0)
                })
                .collect()
        };
        Some((pc, tips, [ring(self, 0), ring(self, 1), ring(self, 2)]))
    }

    /// The selection's bounding box (world space).
    fn selection_box(&mut self) -> Aabb {
        let mut bb = Aabb::empty();
        for l in self.selection.clone() {
            if let Some(p) = self.doc.part(l).cloned() {
                let b = self.lib.part(&p.name).body().transformed(&p.m);
                bb.add(b.min);
                bb.add(b.max);
            }
        }
        bb
    }

    pub fn pivot_world(&mut self) -> Vec3 {
        let bb = self.selection_box();
        if bb.is_empty() { Vec3::ZERO } else { bb.center() }
    }

    pub fn handle_at(&mut self, pos: Pos2) -> Option<Handle> {
        let (pc, tips, rings) = self.handle_geom()?;
        let held = self.hinge_held().is_some();
        if !held && (pos - pc).abs().max_elem() < 9.0 {
            return Some(Handle::Cube);
        }
        let seg_dist = |p: Pos2, a: Pos2, b: Pos2| {
            let ab = b - a;
            let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
            p.distance(a + ab * t)
        };
        for (a, tip) in tips.iter().enumerate() {
            let start = pc + (*tip - pc) * 0.3;
            if !held && seg_dist(pos, start, *tip) < 7.0 {
                return Some(Handle::Axis(a));
            }
        }
        for (a, ring) in rings.iter().enumerate() {
            if let Some(k) = ring.windows(2).position(|w| seg_dist(pos, w[0], w[1]) < 8.0) {
                return Some(Handle::Ring(a, k >= ring.len() / 2));
            }
        }
        None
    }

    /// What tells the model apart from how it was before an edit.
    pub fn model_key(&self) -> String {
        format!("{}/{}/{}/{}/{}/{}", self.edits, self.model, self.undo.len(), self.redo.len(), self.doc.lines.len(), self.instances.len())
    }

    /// The gear report for the model as it is now (made again after edits).
    pub fn gear_report_now(&mut self) -> &crate::motion::ratios::GearReport {
        let key = self.model_key();
        if self.tools.gear_cache.as_ref().is_none_or(|c| c.0 != key) {
            let r = crate::motion::ratios::gear_report(&mut self.lib, &self.instances);
            self.tools.gear_cache = Some((key, r));
        }
        &self.tools.gear_cache.as_ref().unwrap().1
    }

    /// Gear Ratios overlay: each gear's pitch circle in its train's colour with arrows running
    /// round it the way and as fast as it turns, a tag on every meshing pair with its ratio, a
    /// badge on each gear, and a legend with each train's overall ratio.
    pub fn draw_gears(&self, painter: &egui::Painter, view: Rect) {
        if !self.tools.gears_on {
            return;
        }
        let Some((_, r)) = self.tools.gear_cache.as_ref() else { return };
        let ctx = painter.ctx();
        let t = ctx.input(|i| i.time) as f32;
        ctx.request_repaint();
        let font = |s: f32| egui::FontId::proportional(s);
        let pill = |p: Pos2, text: &str, accent: Color32, size: f32| {
            let g = painter.layout_no_wrap(text.to_string(), font(size), Color32::WHITE);
            let rect = Rect::from_center_size(p, g.size() + EVec2::new(16.0, 8.0));
            painter.rect_filled(rect.translate(EVec2::new(0.0, 2.0)), 10.0, Color32::from_black_alpha(60));
            painter.rect_filled(rect, 10.0, Color32::from_rgba_unmultiplied(22, 24, 30, 235));
            painter.rect_stroke(rect, 10.0, Stroke::new(1.5, accent), egui::StrokeKind::Inside);
            painter.galley(rect.center() - g.size() / 2.0, g, Color32::WHITE);
        };
        let col = |train: usize| GEAR_TRAIN_RGB[train % GEAR_TRAIN_RGB.len()];
        // (the small gears in a differential only have the colour)
        for (k, g) in r.gears.iter().enumerate().filter(|g| !g.1.inside) {
            let c = col(g.train);
            let radius = g.radius;
            let u = g.axis.any_orthonormal_vector();
            let v = g.axis.cross(u);
            let ring = |rad: f32, a: f32| g.centre + (u * a.cos() + v * a.sin()) * rad;
            let pts: Vec<Pos2> = (0..=48).filter_map(|k| self.to_screen(ring(radius, k as f32 / 48.0 * std::f32::consts::TAU)).map(|p| p.0)).collect();
            if pts.len() > 2 {
                painter.add(egui::Shape::line(pts.clone(), Stroke::new(6.0, c.gamma_multiply(0.25))));
                painter.add(egui::Shape::line(pts, Stroke::new(2.0, c)));
            }
            // Three arrows chasing round the pitch circle: direction and speed.
            let spin = t * 1.6 * g.speed.clamp(-6.0, 6.0);
            for k in 0..3 {
                let a0 = spin + k as f32 * std::f32::consts::TAU / 3.0;
                let arcp: Vec<Pos2> = (0..=6).filter_map(|j| self.to_screen(ring(radius + 4.0, a0 + j as f32 * 0.12 * g.speed.signum())).map(|p| p.0)).collect();
                if arcp.len() >= 2 {
                    let (a, b) = (arcp[arcp.len() - 2], arcp[arcp.len() - 1]);
                    painter.add(egui::Shape::line(arcp.clone(), Stroke::new(3.0, c)));
                    if (b - a).length() > 0.5 {
                        arrow_head(painter, b, b - a, 8.0, c);
                    }
                }
            }
            // The badge sits just above the gear's rim (LDraw up is -y).
            if let Some((p, _)) = self.to_screen(g.centre - Vec3::Y * (radius + 6.0)) {
                let label = if g.driver { format!("{}  DRIVER", g.label()) } else { format!("{}  ×{:.2}", g.label(), g.speed.abs()) };
                let label = if g.differential { format!("{label}  DIFFERENTIAL") } else { label };
                // With a motor: the torque it has at most.
                let label = r.does(k).map_or(label.clone(), |d| format!("{label}  {}", crate::point::numbers(&d)[1]));
                pill(p + EVec2::new(0.0, -12.0), &label, c, 12.0);
            }
        }
        for &(a, b) in r.meshes.iter().chain(&r.chained) {
            let (ga, gb) = (&r.gears[a], &r.gears[b]);
            // The pair's tag where their teeth meet, as driving → driven.
            let (from, to) = if ga.speed.abs() >= gb.speed.abs() && !gb.driver || ga.driver { (ga, gb) } else { (gb, ga) };
            let ratio = to.teeth as f32 / from.teeth as f32;
            let meet = from.centre + (to.centre - from.centre) * (from.radius / (from.radius + to.radius));
            if let Some((p, _)) = self.to_screen(meet) {
                let pair = format!("{} → {}", from.label(), to.label());
                let text = if (ratio - 1.0).abs() < 0.01 { format!("{pair}  1 : 1") } else if ratio > 1.0 { format!("{pair}  {ratio:.2} : 1 slower") } else { format!("{pair}  1 : {:.2} faster", 1.0 / ratio) };
                pill(p, &text, Color32::from_rgb(255, 214, 90), 12.5);
            }
        }
        // Legend. A train that a motor drives has two more lines: what goes in and what comes out.
        let heads: Vec<(String, String)> = r.trains.iter().enumerate().map(|(k, &(d, motor))| {
            let n = r.gears.iter().filter(|g| g.train == k && !g.inside).count();
            let driver = &r.gears[d];
            let head = format!("{} {} · {} gear{}", if motor { "Motor →" } else { "Driver" }, driver.label(), n.max(1), if n > 1 { "s" } else { "" });
            let head = if r.gears.iter().any(|g| g.train == k && g.differential) { format!("{head} · differential") } else { head };
            let line = match r.output(k) {
                None => "Single gear".to_string(),
                Some(o) => {
                    let s = r.gears[o].speed.abs();
                    let dir = if r.gears[o].speed < 0.0 { "turns the other way" } else { "same direction" };
                    let out = r.gears[o].label();
                    if (s - 1.0).abs() < 0.01 { format!("Output {out}: 1 : 1, {dir}") } else if s < 1.0 { format!("Output {out}: {:.2} : 1 slower, ×{:.2} torque, {dir}", 1.0 / s, 1.0 / s) } else { format!("Output {out}: ×{s:.2} faster, {dir}") }
                }
            };
            (head, line)
        }).collect();
        let more: Vec<Vec<String>> = (0..r.trains.len()).map(|k| r.told(k)).collect();
        let small = |s: &str| painter.layout_no_wrap(s.to_string(), font(11.5), Color32::from_gray(200)).size().x;
        let w = more.iter().flatten().chain(heads.iter().map(|h| &h.1)).map(|s| small(s) + 44.0).fold(300.0, f32::max);
        let high = |k: usize| 40.0 + more[k].len() as f32 * 16.0;
        let rows: f32 = (0..more.len()).map(high).sum::<f32>().max(40.0);
        // Top left, under the step title (the orientation cube is top right).
        let panel = Rect::from_min_size(view.left_top() + EVec2::new(14.0, 48.0), EVec2::new(w, 44.0 + rows));
        painter.rect_filled(panel.translate(EVec2::new(0.0, 3.0)), 12.0, Color32::from_black_alpha(70));
        painter.rect_filled(panel, 12.0, Color32::from_rgba_unmultiplied(20, 22, 28, 240));
        painter.text(panel.left_top() + EVec2::new(16.0, 12.0), egui::Align2::LEFT_TOP, "GEAR RATIOS", font(13.0), Color32::from_rgb(255, 214, 90));
        if r.trains.is_empty() {
            painter.text(panel.left_top() + EVec2::new(16.0, 40.0), egui::Align2::LEFT_TOP, "No gears in this model.", font(12.5), Color32::from_gray(210));
        }
        for k in 0..heads.len() {
            let y = panel.top() + 40.0 + (0..k).map(high).sum::<f32>();
            let c = col(k);
            painter.rect_filled(Rect::from_min_size(Pos2::new(panel.left() + 14.0, y + 2.0), EVec2::new(5.0, high(k) - 10.0)), 2.0, c);
            let (head, line) = &heads[k];
            painter.text(Pos2::new(panel.left() + 28.0, y), egui::Align2::LEFT_TOP, head, font(12.5), Color32::WHITE);
            painter.text(Pos2::new(panel.left() + 28.0, y + 17.0), egui::Align2::LEFT_TOP, line, font(11.5), Color32::from_gray(200));
            for (n, s) in more[k].iter().enumerate() {
                painter.text(Pos2::new(panel.left() + 28.0, y + 33.0 + n as f32 * 16.0), egui::Align2::LEFT_TOP, s, font(11.5), Color32::from_rgb(255, 214, 90));
            }
        }
    }

    /// Centre-of-mass overlay: each structure's floor box (green when balanced, red when it
    /// tips, fading with the margin) and its centre of mass dropped onto that floor.
    pub fn draw_tipping(&self, painter: &egui::Painter) {
        let Some(list) = self.tools.tipping.as_ref() else { return };
        for t in list {
            let [r, g, b, a] = t.rgba();
            let col = Color32::from_rgba_unmultiplied((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8, (a.min(1.0) * 160.0) as u8);
            let edge = Color32::from_rgb((r * 220.0) as u8, (g * 200.0) as u8, (b * 200.0) as u8);
            let (lo, hi) = (t.support_min, t.support_max);
            let y = hi.y;
            let corners = [Vec3::new(lo.x, y, lo.z), Vec3::new(hi.x, y, lo.z), Vec3::new(hi.x, y, hi.z), Vec3::new(lo.x, y, hi.z)];
            let pts: Vec<Pos2> = corners.iter().filter_map(|c| self.to_screen(*c).map(|p| p.0)).collect();
            if pts.len() == 4 {
                painter.add(egui::Shape::convex_polygon(pts.clone(), col, Stroke::new(2.0, edge)));
            }
            let floor = Vec3::new(t.com.x, y, t.com.z);
            if let (Some((pc, _)), Some((pf, _))) = (self.to_screen(t.com), self.to_screen(floor)) {
                painter.line_segment([pc, pf], Stroke::new(1.5, edge));
                painter.circle_filled(pc, 5.0, edge);
                painter.circle_stroke(pf, 6.0, Stroke::new(2.0, edge));
            }
        }
    }

    /// Studio's look: thin axis arrows, a dotted arc per axis with an arrowhead at each end and
    /// a dot in the middle (the hovered one brighter, with its axis line through the pivot), and
    /// a yellow hexagon at the pivot.
    pub fn draw_handles(&mut self, painter: &egui::Painter) {
        let Some((pc, tips, rings)) = self.handle_geom() else { return };
        let hover = painter.ctx().pointer_hover_pos().and_then(|p| self.handle_at(p));
        let held = self.hinge_held().is_some();
        for (a, tip) in tips.iter().enumerate().filter(|_| !held) {
            let on = hover == Some(Handle::Axis(a));
            let col = if on { AXIS_COLOURS[a] } else { AXIS_COLOURS[a].gamma_multiply(0.8) };
            painter.line_segment([pc + (*tip - pc) * 0.3, *tip], Stroke::new(if on { 3.0 } else { 2.0 }, col));
            arrow_head(painter, *tip, *tip - pc, if on { 12.0 } else { 10.0 }, col);
        }
        for (a, ring) in rings.iter().enumerate() {
            if ring.len() < 3 {
                continue;
            }
            let on = matches!(hover, Some(Handle::Ring(h, _)) if h == a);
            let col = if on { AXIS_COLOURS[a] } else { AXIS_COLOURS[a].gamma_multiply(0.85) };
            if on {
                // The axis it turns about, through the pivot.
                let d = (tips[a] - pc).normalized() * 2000.0;
                painter.line_segment([pc - d, pc + d], Stroke::new(1.0, col.gamma_multiply(0.7)));
            }
            for p in &ring[2..ring.len() - 2] {
                painter.circle_filled(*p, if on { 2.6 } else { 2.0 }, col);
            }
            painter.circle_filled(ring[ring.len() / 2], if on { 5.0 } else { 4.0 }, col);
            let (n0, n1) = (ring.len() - 1, ring.len() - 2);
            for (tip, back, positive) in [(ring[0], ring[1], false), (ring[n0], ring[n1], true)] {
                let big = hover == Some(Handle::Ring(a, positive));
                arrow_head(painter, tip, tip - back, if big { 13.0 } else { 10.0 }, col);
            }
        }
        let hex: Vec<Pos2> = (0..6).map(|k| pc + EVec2::angled(k as f32 * TAU / 6.0 + TAU / 12.0) * 9.0).collect();
        painter.add(egui::Shape::convex_polygon(hex, PIVOT_COLOUR, Stroke::new(1.0, Color32::from_rgb(120, 95, 0))));
    }

    pub fn start_axis_drag(&mut self, axis: usize, mouse: Pos2) {
        let starts = self.moving().iter().filter_map(|l| self.doc.part(*l).map(|p| (*l, p.m))).collect();
        self.tools.handle_drag = Some(HandleDrag { axis, start_doc: self.doc.clone(), starts, start_mouse: mouse, applied: 0.0 });
    }

    /// Moves the selection along the dragged arrow, rounded to the grid.
    pub fn update_axis_drag(&mut self, mouse: Pos2) {
        let Some((pc, tips, _)) = self.handle_geom() else { return };
        let Some(d) = self.tools.handle_drag.as_ref() else { return };
        let a = d.axis;
        let s = tips[a] - pc;
        if s.length() < 4.0 {
            return;
        }
        let px = (mouse - d.start_mouse).dot(s.normalized());
        let world = px / s.length() * self.cam.dist * 0.12;
        let (gx, gy) = self.grid_steps();
        let g = if a == 1 { gy } else { gx };
        let amount = (world / g).round() * g;
        if (amount - d.applied).abs() < 1e-3 {
            return;
        }
        let t = Mat4::from_translation(axis_dir(a) * amount);
        let starts = d.starts.clone();
        for (l, m0) in starts {
            if let Some(p) = self.doc.part_mut(l) {
                p.m = t * m0;
            }
        }
        self.tools.handle_drag.as_mut().unwrap().applied = amount;
        self.collect();
    }

    pub fn finish_axis_drag(&mut self) {
        if let Some(d) = self.tools.handle_drag.take() {
            if d.applied != 0.0 {
                self.push_undo_doc(d.start_doc);
                self.changed();
            }
        }
    }

    /// Dragging along a rotate arc: the selection turns about that axis through its centre (or its connection) by
    /// the angle the pointer moves round it, in whole degrees (15° steps with Shift).
    pub fn start_ring_drag(&mut self, axis: usize, mouse: Pos2) {
        let starts = self.moving().iter().filter_map(|l| self.doc.part(*l).map(|p| (*l, p.m))).collect();
        let mut starts: Vec<(usize, Mat4)> = starts;
        let held = self.hinge_held();
        starts.extend(held.iter().flat_map(|h| &h.along).filter_map(|l| self.doc.part(*l).map(|p| (*l, p.m))));
        let (pivot, about) = held.as_ref().map_or_else(|| (self.pivot_world(), axis_dir(axis)), |h| (h.at, h.about(axis)));
        self.tools.ring_drag = Some(RingDrag { bend: held.and_then(|h| h.bend), about, pivot, start_doc: self.doc.clone(), starts, start_mouse: mouse, applied: 0.0 });
    }

    pub fn update_ring_drag(&mut self, mouse: Pos2, coarse: bool) {
        let Some(d) = self.tools.ring_drag.as_ref() else { return };
        let n = d.about;
        let (pivot, start) = (d.pivot, d.start_mouse);
        // Where the pointer meets the arc's plane, then the turn from the press to now about n.
        let on_plane = |app: &Self, p: Pos2| {
            let (o, dir) = app.ray_at(p);
            let den = dir.dot(n);
            (den.abs() > 1e-4).then(|| o + dir * ((pivot - o).dot(n) / den) - pivot)
        };
        let (Some(a), Some(b)) = (on_plane(self, start), on_plane(self, mouse)) else { return };
        let deg = n.dot(a.cross(b)).atan2(a.dot(b)).to_degrees();
        let step = if coarse { 15.0 } else { 1.0 };
        let deg = (deg / step).round() * step;
        if (deg - d.applied).abs() < 1e-3 {
            return;
        }
        let turn = Mat4::from_axis_angle(n, deg.to_radians());
        let bent = d.bend.as_ref().map(|b| (b.turned(turn), b.cross));
        let t = bent.map_or(Mat4::from_translation(pivot) * turn * Mat4::from_translation(-pivot), |b| b.0.0);
        let starts = d.starts.clone();
        if let Some(((_, m), cross)) = bent {
            if let Some(p) = self.doc.part_mut(cross) {
                (p.m, p.orig) = (m, None);
            }
        }
        for (l, m0) in starts {
            if let Some(p) = self.doc.part_mut(l) {
                p.m = t * m0;
                p.orig = None;
            }
        }
        self.tools.ring_drag.as_mut().unwrap().applied = deg;
        self.status = format!("Turned {deg:.0}°");
        self.collect();
    }

    pub fn finish_ring_drag(&mut self) {
        if let Some(d) = self.tools.ring_drag.take() {
            if d.applied != 0.0 {
                self.push_undo_doc(d.start_doc);
                self.changed();
            }
        }
    }

    /// Rotate arc click on one of its ends: 90° (45° with Shift) the way that end points.
    pub fn ring_turn(&mut self, axis: usize, positive: bool, shift: bool) {
        let a = if shift { FRAC_PI_4 } else { FRAC_PI_2 };
        let a = if positive { a } else { -a };
        match self.hinge_held() {
            Some(h) => self.turn_held(&h, h.about(axis), a),
            None => self.rotate_selection(axis_dir(axis), a),
        }
    }

    /// Rotate arc click: 90° clockwise about that axis (45° with Shift).
    pub fn ring_click(&mut self, axis: usize, shift: bool) {
        let a = if shift { FRAC_PI_4 } else { FRAC_PI_2 };
        self.rotate_selection(hinge_axis(axis), a);
    }

    /// Replace: keep position, rotation and colour; change the part.
    pub fn replace_selection(&mut self, name: &str) {
        self.tools.replace_mode = false;
        let sel: Vec<usize> = self.selection.iter().copied().filter(|l| self.doc.part(*l).is_some()).collect();
        if sel.is_empty() {
            return;
        }
        self.push_undo();
        for l in sel {
            if let Some(p) = self.doc.part_mut(l) {
                p.name = name.to_string();
            }
        }
        self.status = format!("Replaced with {}", self.lib.description(name));
        self.changed();
    }
}


impl crate::editor::Editor {
    /// Mirror across the X = centre plane. Positions and turns mirror; the part shapes
    /// themselves are not swapped for left/right variants (partial).
    pub fn mirror_selection(&mut self) {
        let sel: Vec<usize> = self.selection.iter().copied().filter(|l| self.doc.part(*l).is_some()).collect();
        if sel.is_empty() {
            return;
        }
        let c = self.pivot_world();
        let flip = Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
        let world = Mat4::from_translation(c) * flip * Mat4::from_translation(-c);
        // True mirror: each part becomes its mirror-image counterpart (made by the Part
        // Designer on first use), so left/right shapes really flip.
        let renamed: Vec<(usize, String)> = sel
            .iter()
            .map(|l| {
                let n = self.doc.part(*l).unwrap().name.clone();
                let m = self.mirrored_part(&n).unwrap_or(n);
                (*l, m)
            })
            .collect();
        self.push_undo();
        for (l, name) in renamed {
            if let Some(p) = self.doc.part_mut(l) {
                p.m = world * p.m * flip;
                p.name = name;
            }
        }
        self.changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The selection falls as one piece onto the workplane, which is where the lowest part stands. What
    /// stands there already stays, and one Undo brings it back up.
    #[test]
    fn a_selection_falls_to_the_workplane() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.lib.put_virtual("box.dat", b"0 box\n4 16 -10 0 -10 10 0 -10 10 24 10 -10 24 10\n4 16 10 0 -10 -10 0 -10 -10 24 10 10 24 10\n".to_vec());
        let at = |x: f32, y: f32| Mat4::from_translation(Vec3::new(x, y, 0.0));
        let (low, a, b) = (ed.add_part("box.dat", at(0.0, 40.0), 15), ed.add_part("box.dat", at(60.0, -100.0), 15), ed.add_part("box.dat", at(80.0, -130.0), 15));
        let y = |ed: &crate::editor::Editor, l: usize| ed.doc.part(l).unwrap().m.w_axis.y;
        // A drop after one that found nothing to do must not still say so.
        ed.selection = vec![low];
        ed.drop_selection();
        let idle = ed.status.clone();
        ed.selection = vec![a, b];
        ed.drop_selection();
        assert_eq!((y(&ed, low), y(&ed, a), y(&ed, b)), (40.0, 40.0, 10.0));
        assert_ne!(ed.status, idle);
        ed.drop_selection();
        ed.selection = vec![low];
        ed.drop_selection();
        assert_eq!((y(&ed, low), y(&ed, a), y(&ed, b)), (40.0, 40.0, 10.0), "they stand there already");
        ed.undo();
        assert_eq!((y(&ed, low), y(&ed, a), y(&ed, b)), (40.0, -100.0, -130.0));
    }

    /// A cable sags where it likes: it neither lowers the workplane nor is what a selection lands on.
    #[test]
    fn a_hanging_cable_does_not_lower_the_workplane() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let tri = b"0 box\n4 16 -10 0 -10 10 0 -10 10 24 10 -10 24 10\n";
        ed.lib.put_virtual("box.dat", tri.to_vec());
        ed.lib.put_virtual("bc-flex-hose.dat", tri.to_vec());
        let at = |y: f32| Mat4::from_translation(Vec3::new(0.0, y, 0.0));
        let (_, a) = (ed.add_part("box.dat", at(0.0), 15), ed.add_part("box.dat", at(-100.0), 15));
        ed.add_part("bc-flex-hose.dat", at(200.0), 15);
        ed.selection = vec![a];
        ed.drop_selection();
        assert_eq!(ed.doc.part(a).unwrap().m.w_axis.y, 0.0);
    }

    /// Esc left most tools on. It ends whatever is going on and goes back to Select; only the next one
    /// drops the selection.
    #[test]
    fn esc_goes_back_to_select() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.lib.put_virtual("knob.dat", b"0 knob\n4 16 -9 0 -9 9 0 -9 9 0 9 -9 0 9\n0 !BC_CONN Stud 0 0 0 0 -1 0\n".to_vec());
        let line = ed.add_part("knob.dat", Mat4::IDENTITY, 15);
        for tool in [Tool::Connect, Tool::Glue, Tool::Chain, Tool::Flex, Tool::Measure, Tool::Hinge, Tool::Clone, Tool::Hide, Tool::Paint, Tool::Eyedrop, Tool::Move] {
            ed.selection = vec![line];
            ed.set_tool(tool);
            if tool == Tool::Connect {
                let at = ed.to_screen(Vec3::Y * -4.0).unwrap().0;
                ed.connect_click(at);
                assert!(ed.tools.connect_first.is_some(), "half way through connecting");
            }
            ed.escape();
            assert!(ed.tools.tool == Tool::Select && ed.tools.connect_first.is_none(), "{tool:?}");
            assert_eq!(ed.selection, [line], "{tool:?}: the selection stays");
        }
        ed.escape();
        assert!(ed.selection.is_empty());
        // A part on its way in from the palette is let go, and the tool with it.
        ed.set_tool(Tool::Hinge);
        ed.placing = Some("knob.dat".into());
        ed.escape();
        assert!(ed.placing.is_none() && ed.tools.tool == Tool::Select);
        // Neither Replace nor a measured line outlives it, and the Brick Creator lets go of its tool too.
        (ed.tools.replace_mode, ed.features.measure) = (true, vec![Vec3::ZERO]);
        ed.escape();
        assert!(!ed.tools.replace_mode && ed.features.measure.is_empty());
        ed.cr_set_tool(crate::creator::Tool::Brick);
        ed.cr_escape();
        assert!(ed.creator.tool == crate::creator::Tool::Select);
    }

    /// A beam turns on the pin that holds it to the rest, not on one of its own, which goes along; a part that nothing
    /// holds turns about its middle.
    #[test]
    fn hinge_turns_a_part_about_what_holds_it() {
        let mut ed = crate::editor::Editor::headless();
        let solid = |x: i32| crate::motion::tests::solid([-x, -10, -10], [x, 10, 10]);
        let holes = "0 !BC_CONN PinHole -40 0 0 0 1 0 -10 10\n0 !BC_CONN PinHole 40 0 0 0 1 0 -10 10\n";
        ed.lib.put_virtual("beam.dat", format!("0 Beam\n{}{holes}", solid(50)).into_bytes());
        ed.lib.put_virtual("peg.dat", format!("0 Peg\n{}0 !BC_CONN Pin 0 0 0 0 1 0 -20 20\n", solid(5)).into_bytes());
        let mut put = |name: &str, x: f32, y: f32| ed.add_part(name, Mat4::from_translation(Vec3::new(x, y, 0.0)), 4);
        // The beam's own peg comes first in the file; the other one leads on to two more beams.
        let (own, beam, pin, _under, far) = (put("peg.dat", -40.0, 0.0), put("beam.dat", 0.0, 0.0), put("peg.dat", 40.0, 10.0), put("beam.dat", 80.0, 20.0), put("peg.dat", 120.0, 20.0));
        let at = |ed: &crate::editor::Editor, l: usize| ed.doc.part(l).unwrap().m.w_axis.truncate();
        assert!(ed.tools.hinge_on_joint, "that is how the tool starts");
        ed.selection = vec![beam];
        ed.hinge(90.0);
        assert!((at(&ed, beam).x - 40.0).abs() < 0.1 && (at(&ed, own).x - 40.0).abs() < 0.1 && at(&ed, own).z.abs() > 79.0, "{} {}", at(&ed, beam), at(&ed, own));
        assert!((at(&ed, pin) - Vec3::new(40.0, 10.0, 0.0)).length() < 0.01 && (at(&ed, far) - Vec3::new(120.0, 20.0, 0.0)).length() < 0.01);
        assert_eq!(ed.selection, [beam]);
        ed.undo();
        assert!(at(&ed, beam).length() < 0.01 && (at(&ed, own).x + 40.0).abs() < 0.01, "one step back");
        // The arc on the part does the same: one, about the pin, to click or to drag.
        ed.set_tool(Tool::Hinge);
        ed.selection = vec![beam];
        let (centre, _, rings) = ed.handle_geom().unwrap();
        let joint = ed.hinge_joint().unwrap().0;
        assert!(centre.distance(ed.to_screen(joint).unwrap().0) < 0.1);
        assert_eq!(rings.clone().map(|r| r.is_empty()), [true, false, true]);
        let (from, to) = (rings[1][3], rings[1][11]);
        assert!(matches!(ed.handle_at(from), Some(Handle::Ring(1, false))));
        ed.start_ring_drag(1, from);
        ed.update_ring_drag(to, false);
        ed.finish_ring_drag();
        let away = |ed: &crate::editor::Editor, l: usize| at(ed, l).with_y(0.0).distance(Vec3::new(40.0, 0.0, 0.0));
        assert!(at(&ed, beam).z.abs() > 5.0 && (away(&ed, beam) - 40.0).abs() < 0.1 && (away(&ed, own) - 80.0).abs() < 0.1, "{} {}", at(&ed, beam), at(&ed, own));
        ed.undo();
        ed.selection = vec![beam];
        ed.ring_turn(1, true, false);
        assert!(at(&ed, beam).z.abs() > 39.0 && (away(&ed, own) - 80.0).abs() < 0.1);
        ed.undo();
        ed.set_tool(Tool::Select);
        let alone = ed.add_part("beam.dat", Mat4::from_translation(Vec3::new(0.0, 0.0, 400.0)), 4);
        ed.selection = vec![alone];
        ed.hinge(90.0);
        assert!((at(&ed, alone) - Vec3::new(0.0, 0.0, 400.0)).length() < 0.01);
    }

    #[test]
    fn hinge_y_is_clockwise_from_above() {
        // Seen from above (LDraw -Y), +X is right and +Z is up on screen; clockwise turns
        // the 3 o'clock point (+X) to 6 o'clock (-Z).
        let r = Mat4::from_axis_angle(hinge_axis(1), FRAC_PI_2);
        let p = r.transform_point3(Vec3::new(10.0, 0.0, 0.0));
        assert!((p - Vec3::new(0.0, 0.0, -10.0)).length() < 1e-4, "{p:?}");
    }

    /// Dragged near a board's slot or joined with Connect, the micro:bit goes in tip first with its
    /// lights on the right side, however it (or the board) was turned before. So does the OLED.
    #[test]
    fn a_micro_bit_goes_into_every_board_the_one_way_it_fits() {
        // Which way the micro:bit's lights (or the OLED's far edge) face on the board.
        let boards = [
            ("microbit", "哪吒扩展板V1", -Vec3::Y),
            ("microbit", "me67ba613_2024627_030005", -Vec3::Y),
            ("microbit", "wukong~2", Vec3::Z),
            ("microbit", "Cutebot Pro", Vec3::Z),
            ("microbit", "Cutebot Pro with Ports", Vec3::Z),
            ("microbit", "TPBOT", Vec3::X),
            ("Octopus OLED Display", "wukong~2", -Vec3::Z),
            ("Octopus OLED Display", "Cutebot Pro", Vec3::Z),
        ];
        for (plug, board, faces) in boards {
            let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
            for (f, d) in [("plug.dat", plug), ("board.dat", board)] {
                ed.lib.put_virtual(f, format!("0 {d}\n4 16 -9 0 -9 9 0 -9 9 0 9 -9 0 9\n").into_bytes());
            }
            let own = *ed.lib.part("plug.dat").conns.iter().find(|c| c.kind.keyed()).expect(plug);
            for (yaw, tilt) in [(0.0, 0.0), (1.1, 0.0), (0.4, 1.3)] {
                let bm = Mat4::from_translation(Vec3::new(30.0, -90.0, 10.0)) * Mat4::from_rotation_y(yaw) * Mat4::from_rotation_x(tilt);
                ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
                let on = ed.add_part("board.dat", bm, 15);
                let inst = ed.instances.iter().find(|i| i.line == on).cloned().unwrap();
                let slot = world_conns(&mut ed.lib, &inst).into_iter().find(|c| c.kind.mates(own.kind)).expect(board);
                ed.cam.target = slot.pos;
                let at = ed.to_screen(slot.pos).unwrap().0;
                for k in 0..12 {
                    let rot = Mat4::from_rotation_z(FRAC_PI_2 * (k / 4) as f32) * Mat4::from_rotation_y(FRAC_PI_2 * (k % 4) as f32 + 0.2);
                    let check = |m: Mat4, how: &str| {
                        let (p, d) = (m.transform_point3(own.pos), m.transform_vector3(own.axis));
                        let up = crate::flex::plug_up(&m, &Conn { axis: d, lo: 0.0, ..own });
                        assert!(p.distance(slot.pos) < 0.01, "{how} {plug} on {board}: {p} not at {}", slot.pos);
                        assert!(d.dot(slot.axis) < -0.999, "{how} {plug} on {board}: tip first");
                        assert!(up.dot(bm.transform_vector3(faces)) > 0.999, "{how} {plug} on {board}: faces {up}");
                    };
                    check(ed.snap("plug.dat", rot, at, None, &[]).unwrap(), "dragged");
                    let line = ed.add_part("plug.dat", Mat4::from_translation(Vec3::new(500.0, -40.0, 0.0)) * rot, 15);
                    let mine = ed.instances.iter().find(|i| i.line == line).cloned().unwrap();
                    let a = world_conns(&mut ed.lib, &mine).into_iter().find(|c| c.kind == own.kind).unwrap();
                    ed.join_connectors((line, a), (on, slot));
                    check(ed.doc.part(line).unwrap().m, "joined");
                    ed.undo();
                    ed.undo();
                }
            }
        }
    }

    /// A pin goes in up to its collar, and no shaft through the closed end of a hole (WeDo 2.0's motor
    /// and hub): dragged from either side or joined, whichever way round it is held. The same for a
    /// part put on a pin.
    #[test]
    fn pins_go_in_to_the_collar_and_no_shaft_through_a_closed_end() {
        use std::f32::consts::PI;
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        // Shafts lie along X, with the connectors the library has for a pin, a long pin (its collar is off
        // the middle) and an axle. A pin's tips are studs too.
        for (name, half, conns) in [
            ("pin.dat", 20, "Pin 0 0 0 -1 0 0 0 20|Pin 0 0 0 1 0 0 0 20|Pin 20 0 0 1 0 0 -20 0|Pin -20 0 0 -1 0 0 -20 0|Stud 16 0 0 1 0 0|Stud -16 0 0 -1 0 0"),
            ("long.dat", 30, "Pin -10 0 0 -1 0 0 0 20|Pin 10 0 0 1 0 0 0 20|Pin -10 0 0 1 0 0 0 20|Pin -30 0 0 -1 0 0 -20 0|Pin 30 0 0 1 0 0 -40 0|Stud 26 0 0 1 0 0|Stud -26 0 0 -1 0 0"),
            ("axle.dat", 40, "Axle 40 0 0 1 0 0 -80 0"),
        ] {
            let c: String = conns.split('|').map(|c| format!("0 !BC_CONN {c}\n")).collect();
            ed.lib.put_virtual(name, format!("0 shaft\n4 16 -{half} -5 0 {half} -5 0 {half} 5 0 -{half} 5 0\n{c}").into_bytes());
        }
        // A hole from z -20 to 0, in pieces as real parts have it, with a place for a stud at its mouth:
        // open at both ends like a beam's, or closed at z 0 like a motor's.
        let hole = "0 block\n4 16 -9 -9 -20 -9 9 -20 -9 9 0 -9 -9 0\n0 !BC_CONN PinHole 0 0 -10 0 0 -1 -8 10\n0 !BC_CONN PinHole 0 0 0 0 0 -1 0 20\n0 !BC_CONN AntiStud 0 0 -20 0 0 -1\n";
        ed.lib.put_virtual("open.dat", format!("{hole}0 !BC_CONN AntiStud 0 0 0 0 0 1\n").into_bytes());
        ed.lib.put_virtual("closed.dat", format!("{hole}4 16 -9 -9 0 9 -9 0 9 9 0 -9 9 0\n").into_bytes());
        let turned = Mat4::from_rotation_y;
        // Where a part runs along z.
        let run = |ed: &mut crate::editor::Editor, name: &str, m: Mat4| {
            let b = ed.lib.part(name).body().transformed(&m);
            (b.min.z.round() as i32, b.max.z.round() as i32)
        };
        let start = |ed: &mut crate::editor::Editor, part: &str, m: Mat4| {
            ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
            ed.add_part(part, m, 15)
        };
        let mut wrong = Vec::new();
        let mut check = |what: String, got: (i32, i32), want: &[(i32, i32)]| {
            if !want.contains(&got) {
                wrong.push(format!("{what}: z {got:?}, not {want:?}"));
            }
        };
        for (shaft, len) in [("pin.dat", 40), ("long.dat", 60), ("axle.dat", 80)] {
            for (block, yaw, mouth) in [("closed.dat", PI, -20), ("open.dat", PI, -20), ("open.dat", 0.0, 0)] {
                // An axle has no collar: how deep it goes into an open hole is up to the hole's point.
                if (block, shaft) == ("open.dat", "axle.dat") {
                    continue;
                }
                // In to the bottom, or to the collar at one of these ends (a long pin by either half).
                let seats = |ends: &[i32]| -> Vec<(i32, i32)> {
                    let of = |f: &i32| match (block, shaft) {
                        ("closed.dat", _) => vec![(-len, 0)],
                        (_, "pin.dat") => vec![(f - 20, f + 20)],
                        _ => vec![(f - 40, f + 20), (f - 20, f + 40)],
                    };
                    ends.iter().flat_map(of).collect()
                };
                for quarter in [FRAC_PI_2, -FRAC_PI_2] {
                    let on = start(&mut ed, block, Mat4::IDENTITY);
                    (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::Z * mouth as f32, yaw, 0.4);
                    let at = ed.to_screen(ed.cam.target).unwrap().0;
                    let m = ed.snap(shaft, turned(quarter), at, None, &[]).unwrap();
                    check(format!("{shaft} dragged to {block} from {mouth}, turned {quarter}"), run(&mut ed, shaft, m), &seats(&[mouth]));
                    // Joined by any point of each: at the end of the hole that was picked, if one was.
                    let loose = Mat4::from_translation(Vec3::new(300.0, 0.0, 500.0)) * turned(quarter);
                    let line = ed.add_part(shaft, loose, 15);
                    let of = |ed: &mut crate::editor::Editor, l: usize| {
                        let i = ed.instances.iter().find(|i| i.line == l).cloned().unwrap();
                        world_conns(&mut ed.lib, &i)
                    };
                    for a in of(&mut ed, line) {
                        for b in of(&mut ed, on) {
                            ed.join_connectors((line, a), (on, b));
                            let m = ed.doc.part(line).unwrap().m;
                            let picked = b.pos.z.round() as i32;
                            check(format!("{shaft} joined {a:?} to {block} {b:?}"), run(&mut ed, shaft, m), &seats(if picked == -10 { &[-20, 0] } else { std::slice::from_ref(&picked) }));
                            ed.doc.part_mut(line).unwrap().m = loose;
                            ed.changed();
                        }
                    }
                }
            }
        }
        // A block put on a pin (along z, collar at 0) from its tip: its mouth at the collar.
        for block in ["open.dat", "closed.dat"] {
            for quarter in [0.0, PI] {
                for aim in [-20.0, -12.0] {
                    start(&mut ed, "pin.dat", turned(FRAC_PI_2));
                    (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::Z * aim, PI, 0.4);
                    let at = ed.to_screen(ed.cam.target).unwrap().0;
                    let m = ed.snap(block, turned(quarter), at, None, &[]).unwrap();
                    check(format!("{block} on the pin, mouse at {aim}, turned {quarter}"), run(&mut ed, block, m), &[(-20, 0)]);
                    if block == "closed.dat" {
                        let z = m.transform_point3(Vec3::Z * -20.0).z.round() as i32;
                        check(format!("its mouth, mouse at {aim}, turned {quarter}"), (z, z), &[(0, 0)]);
                    }
                }
            }
        }
        // The Connect tool, clicked on the pin's tip and on the hole's mouth: there both parts have a stud's
        // point as well.
        start(&mut ed, "closed.dat", Mat4::IDENTITY);
        let line = ed.add_part("pin.dat", Mat4::from_translation(Vec3::X * 60.0) * turned(FRAC_PI_2), 15);
        (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::new(30.0, 0.0, -20.0), PI, 0.4);
        for p in [Vec3::new(60.0, 0.0, -16.0), Vec3::new(0.0, 0.0, -20.0)] {
            let at = ed.to_screen(p).unwrap().0;
            ed.connect_click(at);
        }
        let m = ed.doc.part(line).unwrap().m;
        check(format!("clicked with Connect ({})", ed.status), run(&mut ed, "pin.dat", m), &[(-40, 0)]);
        assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
    }

    /// The nearest point to the mouse may be one that the part can't go on as it is held: then the next
    /// nearest counts. A brick held over a WeDo hub's side holes fell to the floor inside the hub.
    #[test]
    fn a_point_the_part_cannot_face_does_not_drop_it_to_the_floor() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        // A pin, and beside it a place for a stud that points the pin's way.
        ed.lib.put_virtual("post.dat", b"0 post\n4 16 -9 -9 0 9 -9 0 9 9 0 -9 9 0\n0 !BC_CONN AntiStud 0 8 0 0 0 -1\n0 !BC_CONN Pin 0 0 0 0 0 -1 0 20\n".to_vec());
        // A block with a hole along z and a stud on top.
        ed.lib.put_virtual("block.dat", b"0 block\n4 16 -9 -9 -20 -9 9 -20 -9 9 0 -9 -9 0\n0 !BC_CONN PinHole 0 0 0 0 0 -1 0 20\n0 !BC_CONN Stud 0 -9 -10 0 -1 0\n".to_vec());
        ed.add_part("post.dat", Mat4::IDENTITY, 15);
        (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::Y * 8.0, std::f32::consts::PI, 0.4);
        let at = ed.to_screen(ed.cam.target).unwrap().0;
        let m = ed.snap("block.dat", Mat4::IDENTITY, at, None, &[]).unwrap();
        assert!(m.w_axis.truncate().length() < 0.1, "not on the pin but at {}", m.w_axis);
    }

    /// Of a hole you see the opening. Its closed end inside the part can lie behind the opening of the hole
    /// beside it: on the WeDo motor a pin went into the lower hole when you clicked the right one.
    #[test]
    fn a_pin_goes_into_the_hole_whose_opening_you_point_at() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let cam = crate::render::Camera { target: Vec3::ZERO, yaw: 0.9, pitch: 0.5, ..Default::default() };
        // Two holes that go 20 in from the face at x 0. The second one, listed in two pieces, ends right behind
        // the middle of the view, and the first one's opening is a little beside that.
        let first = Vec3::NEG_Y * 3.0;
        let inner = cam.dir() * (-20.0 / cam.dir().x);
        let second = inner + Vec3::X * 20.0;
        let hole = |p: Vec3, lo: f32, hi: f32| format!("0 !BC_CONN PinHole {} {} {} 1 0 0 {lo} {hi}\n", p.x, p.y, p.z);
        let (one, two) = (hole(first, -20.0, 0.0), hole(second, -18.0, 0.0) + &hole(inner, 0.0, 2.0));
        let side = "4 16 0 -60 -9 0 -60 9 0 -50 9 0 -50 -9\n";
        ed.lib.put_virtual("both.dat", format!("0 both\n{side}{one}{two}").into_bytes());
        ed.lib.put_virtual("second.dat", format!("0 second\n{side}{two}").into_bytes());
        ed.lib.put_virtual("peg.dat", b"0 peg\n4 16 0 -8 -8 0 8 -8 0 8 8 0 -8 8\n0 !BC_CONN Pin 0 0 0 -1 0 0 0 20\n".to_vec());
        for (part, what, point, want) in [
            ("both.dat", "at the first opening, off its middle", inner, first),
            ("both.dat", "at the second opening", second, second),
            ("second.dat", "at the inside of the only hole", inner, second),
        ] {
            ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
            ed.add_part(part, Mat4::IDENTITY, 15);
            ed.cam = cam;
            let at = ed.to_screen(point).unwrap().0;
            let m = ed.snap("peg.dat", Mat4::IDENTITY, at, None, &[]).unwrap();
            assert!(m.w_axis.truncate().distance(want) < 0.1, "pointing {what}: the pin is at {}, not at {want}", m.w_axis);
        }
    }

    /// A submodel's name is no part in the library, so it never snapped. It goes by its pieces'
    /// connectors, held where it is grabbed, and not by those already taken inside it.
    #[test]
    fn a_submodel_snaps_by_the_connectors_of_its_pieces() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        // Two side walls, so the parts have a box to be picked by.
        let side = "4 16 -9 -9 -20 -9 9 -20 -9 9 0 -9 -9 0\n4 16 9 -9 -20 9 9 -20 9 9 0 9 -9 0\n";
        ed.lib.put_virtual("holed.dat", format!("0 holed\n{side}0 !BC_CONN PinHole 0 0 0 0 0 -1 0 20\n").into_bytes());
        ed.lib.put_virtual("peg.dat", format!("0 peg\n{side}0 !BC_CONN Pin 0 0 0 0 0 -1 0 20\n").into_bytes());
        // Two holes 40 apart, the first with a pin of the submodel's own in it; the submodel stands
        // turned a quarter round the holes' axis, away from the pin it is to go on.
        let mpd = "0 FILE main.ldr\n1 15 300 0 0 0 -1 0 1 0 0 0 0 1 sub.ldr\n1 15 0 0 0 1 0 0 0 1 0 0 0 1 peg.dat\n0 NOFILE\n0 FILE sub.ldr\n1 15 0 0 0 1 0 0 0 1 0 0 0 1 holed.dat\n1 15 0 0 0 1 0 0 0 1 0 0 0 1 peg.dat\n1 15 40 0 0 1 0 0 0 1 0 0 0 1 holed.dat\n0 NOFILE\n";
        ed.set_doc(crate::ldraw::Document::parse(mpd.as_bytes()), None, None, "main".into());
        let line = ed.instances.iter().find(|i| i.name == "holed.dat").unwrap().line;
        let m0 = ed.doc.part(line).unwrap().m;
        let rot = Mat4::from_cols(m0.x_axis, m0.y_axis, m0.z_axis, glam::Vec4::W);
        (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::ZERO, std::f32::consts::PI, 0.4);
        let at = ed.to_screen(Vec3::ZERO).unwrap().0;
        // Held by either piece, the free hole (the second's) goes on the pin.
        for held in [0.0, 40.0] {
            let spot = m0.transform_point3(Vec3::new(held, 0.0, -10.0));
            let (o, d) = ed.ray_at(ed.to_screen(spot).unwrap().0);
            let (hit, t, grab) = ed.pick(o, d).unwrap();
            assert_eq!(hit, line);
            assert!(m0.transform_point3(grab).distance(o + d * t) < 0.01, "the grab is in the line's frame: {grab}");
            let m = ed.snap("sub.ldr", rot, at, Some(grab), &[line]).unwrap();
            assert!(m.transform_point3(Vec3::X * 40.0).length() < 0.1, "held at {held}: the submodel is at {}", m.w_axis);
        }
    }

    /// An upright pin went through the top of a brick: its tip is listed as a stud, and took the anti-stud
    /// below from the closed side. From below it does go in (in a WeDo car one holds a slope).
    #[test]
    fn a_stud_or_a_pins_tip_goes_in_only_where_an_anti_stud_opens() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let top = "4 16 -10 -24 -10 10 -24 -10 10 -24 10 -10 -24 10\n4 16 -10 -24 -10 10 -24 -10 10 0 -10 -10 0 -10\n";
        ed.lib.put_virtual("box.dat", format!("0 box\n{top}0 !BC_CONN AntiStud 0 0 0 0 1 0\n").into_bytes());
        let ends = "0 !BC_CONN Pin 0 0 0 0 1 0 0 20\n0 !BC_CONN Pin 0 0 0 0 -1 0 0 20\n0 !BC_CONN Stud 0 20 0 0 1 0\n0 !BC_CONN Stud 0 -20 0 0 -1 0\n";
        ed.lib.put_virtual("peg.dat", format!("0 peg\n4 16 -6 -20 0 6 -20 0 6 20 0 -6 20 0\n{ends}").into_bytes());
        // Its stud points down, so it could only come through the box's top.
        ed.lib.put_virtual("knob.dat", b"0 knob\n4 16 -6 0 -6 6 0 -6 6 0 6 -6 0 6\n0 !BC_CONN Stud 0 0 0 0 1 0\n".to_vec());
        ed.add_part("box.dat", Mat4::from_translation(Vec3::Y * -60.0), 15);
        for (part, above, want) in [("peg.dat", true, None), ("peg.dat", false, Some(-40.0)), ("knob.dat", true, None), ("knob.dat", false, None)] {
            (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::Y * -60.0, 0.4, if above { 0.6 } else { -0.6 });
            let at = ed.to_screen(Vec3::Y * -60.0).unwrap().0;
            let got = ed.snap(part, Mat4::IDENTITY, at, None, &[]).map(|m| m.w_axis.truncate()).filter(|p| p.x.abs() < 0.1 && p.z.abs() < 0.1 && p.y < -30.0).map(|p| p.y);
            assert_eq!(got, want, "{part} seen from {}", if above { "above" } else { "below" });
        }
    }

    /// A beam went on the half of a pin that was in another beam already, and so into that beam. It goes on the
    /// free half, whichever of the two you point at, and a pin goes into the hole that is free.
    #[test]
    fn what_is_taken_already_takes_no_more() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let side = "4 16 -9 -9 0 -9 9 0 -9 9 20 -9 -9 20\n4 16 9 -9 0 9 9 0 9 9 20 9 -9 20\n";
        ed.lib.put_virtual("beam.dat", format!("0 beam\n{side}0 !BC_CONN PinHole 0 0 0 0 0 1 0 20\n").into_bytes());
        ed.lib.put_virtual("pin.dat", b"0 pin\n4 16 -6 0 -20 6 0 -20 6 0 20 -6 0 20\n0 !BC_CONN Pin 0 0 0 0 0 1 0 20\n0 !BC_CONN Pin 0 0 0 0 0 -1 0 20\n".to_vec());
        ed.lib.put_virtual("knob.dat", b"0 knob\n4 16 -9 0 -9 9 0 -9 9 0 9 -9 0 9\n0 !BC_CONN Stud 0 0 0 0 -1 0\n".to_vec());
        ed.lib.put_virtual("cap.dat", b"0 cap\n4 16 -9 0 -9 9 0 -9 9 0 9 -9 0 9\n0 !BC_CONN AntiStud 0 0 0 0 1 0\n0 !BC_CONN Stud 0 -8 0 0 -1 0\n".to_vec());
        ed.add_part("beam.dat", Mat4::IDENTITY, 15);
        ed.add_part("pin.dat", Mat4::IDENTITY, 15);
        (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::ZERO, FRAC_PI_2, 0.2);
        for z in [-12.0, 4.0, 12.0] {
            let at = ed.to_screen(Vec3::Z * z).unwrap().0;
            let m = ed.snap("beam.dat", Mat4::IDENTITY, at, None, &[]).unwrap();
            assert!(m.w_axis.truncate().distance(Vec3::Z * -20.0) < 0.1, "pointing at {z}: the beam is at {}", m.w_axis);
        }
        // An axle pin's axle half in another part counts as well, but a gear still goes on an axle where one is.
        ed.lib.put_virtual("arm.dat", format!("0 arm\n{side}0 !BC_CONN AxleHole 0 0 0 0 0 1 0 20\n").into_bytes());
        ed.lib.put_virtual("axlepin.dat", b"0 axlepin\n4 16 -6 0 -20 6 0 -20 6 0 20 -6 0 20\n0 !BC_CONN Axle 0 0 0 0 0 1 0 20\n0 !BC_CONN Pin 0 0 0 0 0 -1 0 20\n".to_vec());
        ed.add_part("arm.dat", Mat4::from_translation(Vec3::Y * 200.0), 15);
        ed.add_part("axlepin.dat", Mat4::from_translation(Vec3::Y * 200.0), 15);
        ed.cam.target = Vec3::Y * 200.0;
        for z in [-12.0, 4.0, 12.0] {
            let at = ed.to_screen(Vec3::new(0.0, 200.0, z)).unwrap().0;
            let m = ed.snap("beam.dat", Mat4::IDENTITY, at, None, &[]).unwrap();
            assert!(m.w_axis.truncate().distance(Vec3::new(0.0, 200.0, -20.0)) < 0.1, "axle pin, pointing at {z}: the beam is at {}", m.w_axis);
        }
        let at = ed.to_screen(Vec3::new(0.0, 200.0, 10.0)).unwrap().0;
        assert!(ed.snap("arm.dat", Mat4::IDENTITY, at, None, &[]).unwrap().w_axis.truncate().distance(Vec3::Y * 200.0) < 20.1);
        ed.cam.target = Vec3::ZERO;
        // The pin itself may go back into its own hole.
        let pin = ed.instances.iter().find(|i| i.name == "pin.dat").unwrap().line;
        let at = ed.to_screen(Vec3::Z * 2.0).unwrap().0;
        assert!(ed.snap("pin.dat", Mat4::IDENTITY, at, None, &[pin]).unwrap().w_axis.truncate().length() < 20.1);
        // A cap on a knob: the next one goes on the cap, not over it.
        ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
        ed.add_part("knob.dat", Mat4::IDENTITY, 15);
        ed.add_part("cap.dat", Mat4::IDENTITY, 15);
        (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::ZERO, 0.4, 0.5);
        let at = ed.to_screen(Vec3::Y).unwrap().0;
        assert_eq!(ed.snap("cap.dat", Mat4::IDENTITY, at, None, &[]).unwrap().w_axis.truncate().round(), Vec3::Y * -8.0);
    }

    /// A part with pin holes (a sensor) went past a brick's studs unless its file lists places for studs at
    /// the holes. A stud goes into every open end of a pin hole, whichever of the two is moved. On the
    /// ground the part still stands on its lowest point.
    #[test]
    fn studs_go_into_pin_holes() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        // A hole along y between faces at -16 and 0, and a foot that reaches lower.
        let sensor = "4 16 -9 -16 -9 -9 0 -9 -9 0 9 -9 -16 9\n4 16 9 -16 -9 9 0 -9 9 0 9 9 -16 9\n4 16 29 0 -9 29 8 -9 29 8 9 29 0 9\n0 !BC_CONN PinHole 0 -16 0 0 1 0 0 16\n";
        ed.lib.put_virtual("sensor.dat", format!("0 sensor\n{sensor}").into_bytes());
        ed.lib.put_virtual("shut.dat", format!("0 shut\n{sensor}4 16 -9 0 -9 9 0 -9 9 0 9 -9 0 9\n").into_bytes());
        ed.lib.put_virtual("knob.dat", b"0 knob\n4 16 -9 0 -9 9 0 -9 9 0 9 -9 0 9\n4 16 -9 0 -9 9 0 -9 9 24 -9 -9 24 -9\n0 !BC_CONN Stud 0 0 0 0 -1 0\n".to_vec());
        ed.lib.put_virtual("peg.dat", b"0 peg\n4 16 -6 -20 0 6 -20 0 6 20 0 -6 20 0\n0 !BC_CONN Pin 0 0 0 0 1 0 0 20\n0 !BC_CONN Pin 0 0 0 0 -1 0 0 20\n0 !BC_CONN Stud 0 16 0 0 1 0\n0 !BC_CONN Stud 0 -16 0 0 -1 0\n".to_vec());
        let spot = Vec3::Y * -60.0;
        // What is there, what is moved, seen from above?, whether it goes there.
        for (there, part, above, joins) in [
            (vec!["knob.dat"], "sensor.dat", true, true),
            (vec!["knob.dat"], "shut.dat", true, false),
            (vec!["sensor.dat"], "knob.dat", false, true),
            (vec!["shut.dat"], "knob.dat", false, false),
            // The stud, or the hole, is taken.
            (vec!["knob.dat", "sensor.dat"], "sensor.dat", true, false),
            (vec!["sensor.dat", "peg.dat"], "knob.dat", false, false),
        ] {
            ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
            for p in &there {
                ed.add_part(p, Mat4::from_translation(spot), 15);
            }
            (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (spot, 0.4, if above { 0.6 } else { -0.6 });
            let at = ed.to_screen(spot).unwrap().0;
            let got = ed.snap(part, Mat4::IDENTITY, at, None, &[]).is_some_and(|m| m.w_axis.truncate().distance(spot) < 0.1);
            assert_eq!(got, joins, "{part} to {there:?}");
        }
        // Side by side on the ground, half a stud apart, as before.
        ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
        (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::ZERO, 0.4, 0.6);
        let at = ed.to_screen(Vec3::new(31.0, 0.0, 0.0)).unwrap().0;
        assert_eq!(ed.snap("sensor.dat", Mat4::IDENTITY, at, Some(Vec3::ZERO), &[]).unwrap().w_axis.truncate(), Vec3::new(30.0, -8.0, 0.0));
    }

    /// A screw goes in head last from the side you see, up to its head and however it is held. What it holds
    /// stacks up on the shaft: board, washer, beam. A board with its screw in it goes on a beam by the
    /// screw, dragged by either. A minifig's tool still goes into the hand where you point.
    #[test]
    fn pins_axles_and_what_goes_on_them_turn_to_go_in() {
        use std::f32::consts::PI;
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let slab = |x: i32, y: [i32; 2], z: i32| format!("4 16 -{x} {0} -{z} {x} {0} -{z} {x} {0} {z} -{x} {0} {z}\n4 16 -{x} {1} -{z} {x} {1} -{z} {x} {1} {z} -{x} {1} {z}\n", y[0], y[1]);
        ed.lib.put_virtual("pin.dat", b"0 pin\n3 16 -20 -2 0 20 -2 0 20 2 0\n0 !BC_CONN Pin 0 0 0 1 0 0 0 20\n0 !BC_CONN Pin 0 0 0 -1 0 0 0 20\n".to_vec());
        ed.lib.put_virtual("axlepin.dat", b"0 axle pin\n3 16 -20 -2 0 20 -2 0 20 2 0\n0 !BC_CONN Axle 0 0 0 -1 0 0 0 20\n0 !BC_CONN Pin 0 0 0 1 0 0 0 20\n".to_vec());
        ed.lib.put_virtual("axle.dat", b"0 axle\n3 16 -30 -2 0 30 -2 0 30 2 0\n0 !BC_CONN Axle 0 0 0 1 0 0 -30 30\n".to_vec());
        ed.lib.put_virtual("beam.dat", format!("0 beam\n{}0 !BC_CONN PinHole -20 0 0 0 1 0 0 20\n0 !BC_CONN PinHole 0 0 0 0 1 0 0 20\n0 !BC_CONN AxleHole 20 0 0 0 1 0 0 20\n0 !BC_CONN AntiStud 0 20 0 0 1 0\n0 !BC_CONN AntiStud 10 18 0 0 1 0\n", slab(30, [0, 20], 10)).into_bytes());
        ed.lib.put_virtual("gear.dat", format!("0 gear\n{}0 !BC_CONN AxleHole 0 0 0 0 1 0 0 20\n", slab(20, [0, 20], 20)).into_bytes());
        ed.lib.put_virtual("brick.dat", format!("0 brick\n{}0 !BC_CONN Stud 0 0 0 0 -1 0\n0 !BC_CONN AntiStud 0 24 0 0 1 0\n0 !BC_CONN PinHole 0 10 -10 0 0 1 0 20\n", slab(20, [0, 24], 10)).into_bytes());
        let views = [(0.4, 0.5), (0.4 + PI, 0.5), (1.2, 0.3), (0.4, -0.5)];
        // The beam stands on its side, its holes from front to back; the part from the palette lies along x.
        let wall = Mat4::from_translation(Vec3::Y * -100.0) * Mat4::from_rotation_x(FRAC_PI_2);
        let mut look = |ed: &mut crate::editor::Editor, there: (&str, Mat4), at: Vec3, (yaw, pitch): (f32, f32)| {
            ed.set_doc(crate::ldraw::Document::new_empty("t"), None, None, "t".into());
            ed.add_part(there.0, there.1, 15);
            (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (at, yaw, pitch);
            let mouse = ed.to_screen(at).unwrap().0;
            (mouse, ed.ray_at(mouse).1)
        };
        for view in views {
            for (part, x, half) in [("pin.dat", 0.0, None), ("axlepin.dat", 0.0, Some(Vec3::X)), ("axlepin.dat", 20.0, Some(Vec3::NEG_X)), ("axle.dat", 20.0, None), ("axle.dat", 0.0, None)] {
                // Pointing at the end of the hole that is in view.
                let hole = [0.0, 20.0].map(|y| wall.transform_point3(Vec3::new(x, y, 0.0)));
                let (_, rd) = look(&mut ed, ("beam.dat", wall), hole[0], view);
                let open = if (hole[1] - hole[0]).dot(rd) > 0.0 { hole[0] } else { hole[1] };
                let (mouse, rd) = look(&mut ed, ("beam.dat", wall), open, view);
                let m = ed.snap(part, Mat4::IDENTITY, mouse, None, &[]).unwrap();
                ed.add_part(part, m, 4);
                assert!(ed.warnings.is_empty(), "{part} at x {x} from {view:?}: {m}, {:?}", ed.warnings);
                if part != "axle.dat" {
                    assert!(m.w_axis.truncate().distance(open) < 0.01, "{part} at x {x} from {view:?}: its collar is at {}, the opening at {open}", m.w_axis);
                }
                if let Some(h) = half {
                    assert!(m.transform_vector3(h).dot(rd) > 0.0, "{part} at x {x} from {view:?}: the wrong half is in the hole");
                }
            }
            // A beam and a gear lying flat go on a pin and an axle that stick out to the front.
            for (part, on) in [("beam.dat", "pin.dat"), ("gear.dat", "axle.dat")] {
                let (mouse, _) = look(&mut ed, (on, Mat4::from_translation(Vec3::Y * -100.0) * Mat4::from_rotation_y(FRAC_PI_2)), Vec3::new(0.0, -100.0, 10.0), view);
                let m = ed.snap(part, Mat4::IDENTITY, mouse, None, &[]).unwrap();
                ed.add_part(part, m, 4);
                assert!(ed.warnings.is_empty(), "{part} on {on} from {view:?}: {m}, {:?}", ed.warnings);
            }
            // A brick stays upright.
            let (mouse, _) = look(&mut ed, ("pin.dat", Mat4::from_translation(Vec3::Y * -100.0)), Vec3::new(10.0, -100.0, 0.0), view);
            let m = ed.snap("brick.dat", Mat4::IDENTITY, mouse, None, &[]).unwrap();
            assert!(m.y_axis.y > 0.999 && m.x_axis.x > 0.999, "the brick turned: {m}");
        }
    }

    #[test]
    fn an_axle_goes_on_into_the_motor_behind_and_what_goes_on_it_up_to_its_neighbour() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let slab = |x: i32, y: [i32; 2], z: i32| format!("4 16 -{x} {0} -{z} {x} {0} -{z} {x} {0} {z} -{x} {0} {z}\n4 16 -{x} {1} -{z} {x} {1} -{z} {x} {1} {z} -{x} {1} {z}\n", y[0], y[1]);
        ed.lib.put_virtual("axle.dat", b"0 axle\n3 16 -30 -2 0 30 -2 0 30 2 0\n0 !BC_CONN Axle 0 0 0 1 0 0 -30 30\n".to_vec());
        ed.lib.put_virtual("beam.dat", format!("0 beam\n{}0 !BC_CONN PinHole 0 0 0 0 1 0 0 20\n0 !BC_CONN PinHole 20 0 0 0 1 0 0 20\n", slab(30, [0, 20], 10)).into_bytes());
        ed.lib.put_virtual("gear.dat", format!("0 gear\n{}0 !BC_CONN AxleHole 0 0 0 0 1 0 0 20\n", slab(20, [0, 20], 20)).into_bytes());
        // A hole 22 deep, closed by a wall.
        ed.lib.put_virtual("motor.dat", format!("0 motor\n{}0 !BC_CONN AxleHole 0 0 0 0 -1 0 0 22\n", slab(20, [-22, -40], 20)).into_bytes());
        // Everything stands with its holes from front (+z) to back: the motor, the beam in front of it.
        let wall = Mat4::from_translation(Vec3::Y * -100.0) * Mat4::from_rotation_x(FRAC_PI_2);
        let span = |m: Mat4, a: Vec3, b: Vec3| { let (a, b) = (m.transform_point3(a).z, m.transform_point3(b).z); (a.min(b), a.max(b)) };
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 0.1 && (a.1 - b.1).abs() < 0.1;
        for (yaw, pitch) in [(0.4, 0.5), (-0.5, 0.3), (0.2, -0.4)] {
            ed.set_doc(crate::ldraw::Document::new_empty("t"), None, None, "t".into());
            ed.add_part("motor.dat", wall, 7);
            ed.add_part("beam.dat", wall, 14);
            let at = Vec3::new(0.0, -100.0, 20.0);
            (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (at, yaw, pitch);
            let mouse = ed.to_screen(at).unwrap().0;
            let m = ed.snap("axle.dat", Mat4::IDENTITY, mouse, None, &[]).unwrap();
            let got = span(m, Vec3::X * -30.0, Vec3::X * 30.0);
            assert!(near(got, (-22.0, 38.0)), "the axle reaches from {got:?} at {yaw}, {pitch}");
            ed.add_part("axle.dat", m, 71);
            assert!(ed.warnings.is_empty(), "{:?}", ed.warnings);
            // A gear on what sticks out: against the beam, however near the tip or the beam you point.
            for z in [24.0, 30.0, 37.0] {
                let mouse = ed.to_screen(Vec3::new(0.0, -100.0, z)).unwrap().0;
                let m = ed.snap("gear.dat", Mat4::IDENTITY, mouse, None, &[]).unwrap();
                let got = span(m, Vec3::ZERO, Vec3::Y * 20.0);
                assert!((got.0 - 20.0).abs() < 0.6 || got.0 > 28.9 && got.0 < 31.0, "pointing at {z} the gear is at {got:?} at {yaw}, {pitch}");
            }
        }
        // A beam held by its end is not in the hub of the shorter one behind it: that is an overlap.
        let solid = |x0: i32, x1: i32| {
            let (a, b) = ([(x0, -10), (x1, -10), (x1, 10), (x0, 10)], [0, 20]);
            let ends: String = b.iter().map(|y| format!("4 16 {}\n", a.map(|(x, z)| format!("{x} {y} {z}")).join(" "))).collect();
            let sides: String = (0..4).map(|k| { let (p, q) = (a[k], a[(k + 1) % 4]); format!("4 16 {} 0 {} {} 0 {} {} 20 {} {} 20 {}\n", p.0, p.1, q.0, q.1, q.0, q.1, p.0, p.1) }).collect();
            format!("0 beam\n{ends}{sides}0 !BC_CONN AxleHole 0 0 0 0 1 0 0 20\n").into_bytes()
        };
        ed.lib.put_virtual("short.dat", solid(-10, 40));
        ed.lib.put_virtual("long.dat", solid(-14, 150));
        ed.set_doc(crate::ldraw::Document::new_empty("t"), None, None, "t".into());
        ed.add_part("short.dat", wall, 14);
        ed.add_part("axle.dat", Mat4::from_translation(Vec3::new(0.0, -100.0, 10.0)) * Mat4::from_rotation_y(FRAC_PI_2), 71);
        let long = ed.add_part("long.dat", Mat4::from_translation(Vec3::Z * 20.0) * wall, 14);
        assert!(ed.warnings.is_empty(), "{:?}", ed.warnings);
        ed.selection = [long].into_iter().collect();
        ed.transform_selection(Mat4::from_translation(Vec3::Z * -12.0));
        assert!(ed.warnings.iter().any(|w| w.kind == "Collision"), "12 deep in the beam behind it: {:?}", ed.warnings);
        // Without a motor behind it an axle goes where it always went.
        ed.set_doc(crate::ldraw::Document::new_empty("t"), None, None, "t".into());
        ed.add_part("beam.dat", wall, 14);
        let mouse = ed.to_screen(Vec3::new(0.0, -100.0, 20.0)).unwrap().0;
        let m = ed.snap("axle.dat", Mat4::IDENTITY, mouse, None, &[]).unwrap();
        ed.add_part("axle.dat", m, 71);
        assert!(ed.warnings.is_empty(), "{:?}", ed.warnings);
    }

    #[test]
    fn a_beam_on_a_pin_turns_on_it_and_turns_over_on_it() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let slab = |x: i32, y: [i32; 2], z: i32| format!("4 16 -{x} {0} -{z} {x} {0} -{z} {x} {0} {z} -{x} {0} {z}\n4 16 -{x} {1} -{z} {x} {1} -{z} {x} {1} {z} -{x} {1} {z}\n", y[0], y[1]);
        ed.lib.put_virtual("pin.dat", b"0 pin\n3 16 -20 -2 0 20 -2 0 20 2 0\n0 !BC_CONN Pin 0 0 0 1 0 0 0 20\n0 !BC_CONN Pin 0 0 0 -1 0 0 0 20\n".to_vec());
        // Its hole is described as two halves, as many parts' are.
        ed.lib.put_virtual("beam.dat", format!("0 beam\n{}0 !BC_CONN PinHole -20 10 0 0 1 0 0 10\n0 !BC_CONN PinHole -20 10 0 0 -1 0 0 10\n0 !BC_CONN PinHole 20 0 0 0 1 0 0 20\n", slab(30, [0, 20], 10)).into_bytes());
        ed.lib.put_virtual("brick.dat", format!("0 brick\n{}0 !BC_CONN Stud 0 0 0 0 -1 0\n0 !BC_CONN AntiStud 0 24 0 0 1 0\n0 !BC_CONN PinHole 0 10 -10 0 0 1 0 20\n", slab(20, [0, 24], 10)).into_bytes());
        // A pin from back to front, and the beam's left hole on the half that sticks out to the front (+z).
        let pin = Mat4::from_translation(Vec3::Y * -100.0) * Mat4::from_rotation_y(FRAC_PI_2);
        let on = Mat4::from_translation(Vec3::new(20.0, -100.0, 20.0)) * Mat4::from_rotation_x(-FRAC_PI_2);
        for yaw in [0.3, 0.3 + std::f32::consts::PI] {
            let start = |ed: &mut crate::editor::Editor, part: &str, m: Mat4| {
                ed.set_doc(crate::ldraw::Document::new_empty("t"), None, None, "t".into());
                ed.add_part("pin.dat", pin, 15);
                ed.add_part(part, m, 14);
                let line = ed.instances.last().unwrap().line;
                ed.selection = [line].into_iter().collect();
                (ed.cam.yaw, ed.cam.pitch) = (yaw, 0.3);
                line
            };
            let line = start(&mut ed, "beam.dat", on);
            assert!(ed.warnings.is_empty(), "{:?}", ed.warnings);
            // R four times goes round once, clockwise: from the front (+z) the free end is on the left and goes up first.
            for want in [Vec3::new(0.0, -140.0, 10.0), Vec3::new(-40.0, -100.0, 10.0), Vec3::new(0.0, -60.0, 10.0), Vec3::new(40.0, -100.0, 10.0)] {
                ed.turn_selection(FRAC_PI_2);
                let m = ed.doc.part(line).unwrap().m;
                let free = m.transform_point3(Vec3::new(20.0, 10.0, 0.0));
                let want = if yaw < 1.0 { want } else { Vec3::new(want.x, -200.0 - want.y, want.z) };
                assert!(free.distance(want) < 0.01, "yaw {yaw}: the free end is at {free}, not {want}");
                assert!(ed.warnings.is_empty(), "{:?}", ed.warnings);
            }
            // T: the other side out, still in the same place on the pin.
            ed.tip_selection(FRAC_PI_2);
            let m = ed.doc.part(line).unwrap().m;
            assert!(m.y_axis.z > 0.99, "it isn't turned over: {m}");
            assert!(m.transform_point3(Vec3::new(20.0, 10.0, 0.0)).distance(Vec3::new(40.0, -100.0, 10.0)) < 0.01, "{m}");
            assert!(ed.warnings.is_empty(), "{:?}", ed.warnings);
            // A brick on the same pin turns about the upright axis, as anywhere.
            let line = start(&mut ed, "brick.dat", Mat4::from_translation(Vec3::new(0.0, -110.0, 10.0)));
            ed.turn_selection(FRAC_PI_2);
            assert!(ed.doc.part(line).unwrap().m.y_axis.y > 0.99, "a brick stays upright");
        }
    }

    #[test]
    fn the_view_steps_back_for_a_part_that_is_too_big_for_it() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let bx = |r: f32, h: f32| format!("0 box\n4 16 -{r} -{h} -{r} {r} -{h} -{r} {r} -{h} {r} -{r} -{h} {r}\n4 16 -{r} 0 -{r} {r} 0 -{r} {r} 0 {r} -{r} 0 {r}\n").into_bytes();
        ed.lib.put_virtual("robot.dat", bx(150.0, 220.0));
        ed.lib.put_virtual("small.dat", bx(10.0, 8.0));
        ed.fit_view();
        let start = ed.cam;
        ed.make_room("small.dat");
        assert_eq!((ed.cam.dist, ed.cam.target), (start.dist, start.target), "a small part leaves the view as it is");
        ed.make_room("robot.dat");
        let (vp, aspect) = (ed.cam.view_proj(ed.aspect()), ed.aspect());
        for k in 0..8 {
            let c = Vec3::new(if k & 1 == 0 { -150.0 } else { 150.0 }, if k & 2 == 0 { -220.0 } else { 0.0 }, if k & 4 == 0 { -150.0 } else { 150.0 });
            let p = vp.project_point3(c);
            assert!(p.x.abs() < 1.0 && p.y.abs() < 1.0 && (0.0..1.0).contains(&p.z), "corner {c} is outside the view ({p}) at aspect {aspect}");
        }
        // With parts there the view keeps looking at the same spot.
        let mut doc = Document::new_empty("t");
        doc.lines.push(Line::Part(crate::ldraw::PartLine { color: 4, m: Mat4::IDENTITY, name: "small.dat".into(), orig: None, hidden: false, glow: None, glue: None, play: None }));
        ed.set_doc(doc, None, None, "t".into());
        ed.fit_view();
        let near = ed.cam;
        ed.make_room("robot.dat");
        assert!(ed.cam.dist > near.dist && ed.cam.target == near.target);
    }

    #[test]
    fn screws_go_in_to_the_head_and_what_they_hold_stacks_up() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        // Boxes round the holes and shafts: half width, from y to y.
        let tube = |r: f32, a: f32, b: f32| format!("4 16 -{r} {a} -{r} -{r} {b} -{r} -{r} {b} {r} -{r} {a} {r}\n4 16 {r} {a} -{r} {r} {b} -{r} {r} {b} {r} {r} {a} {r}\n");
        // The screw lies along z, its head at the front.
        let shaft = "4 16 -3 0 -25 3 0 -25 3 0 0 -3 0 0\n4 16 -7 -7 0 7 -7 0 7 7 0 -7 7 0\n4 16 -7 -7 4 7 -7 4 7 7 4 -7 7 4\n0 !BC_CONN Bar 0 0 0 0 0 -1 0 25\n";
        ed.lib.put_virtual("screw.dat", format!("0 Test Screw\n{shaft}").into_bytes());
        ed.lib.put_virtual("tool.dat", format!("0 Test Tool\n{shaft}").into_bytes());
        ed.lib.put_virtual("hand.dat", format!("0 hand\n{}0 !BC_CONN Clip 0 0 0 0 1 0 0 6\n", tube(9.0, 0.0, 6.0)).into_bytes());
        ed.lib.put_virtual("board.dat", format!("0 board\n{}0 !BC_CONN Clip 0 0 0 0 1 0 0 4\n0 !BC_CONN Clip 40 0 0 0 1 0 0 4\n", tube(20.0, 0.0, 4.0)).into_bytes());
        ed.lib.put_virtual("washer.dat", format!("0 washer\n{}0 !BC_CONN Clip 0 0 0 0 1 0 0 1.25\n", tube(9.0, 0.0, 1.25)).into_bytes());
        ed.lib.put_virtual("beam.dat", format!("0 beam\n{}0 !BC_CONN PinHole 0 0 0 0 1 0 0 20\n", tube(10.0, 0.0, 20.0)).into_bytes());
        // A board on a base: its narrow hole goes on in the base as a pin hole, which it closes for a pin.
        let rim = [[-10.0, 10.0, -10.0, -3.3], [-10.0, 10.0, 3.3, 10.0], [-10.0, -3.3, -3.3, 3.3], [3.3, 10.0, -3.3, 3.3]].map(|[a, b, c, d]| format!("4 16 {a} 8 {c} {b} 8 {c} {b} 8 {d} {a} 8 {d}\n")).concat();
        ed.lib.put_virtual("module.dat", format!("0 module\n{}{}{rim}0 !BC_CONN Clip 0 0 0 0 1 0 0 8\n0 !BC_CONN PinHole 0 8 0 0 1 0 0 20\n", tube(3.3, 0.0, 8.0), tube(10.0, 8.0, 28.0)).into_bytes());
        let at = |y: f32| Mat4::from_translation(Vec3::Y * y);
        let look = |ed: &mut crate::editor::Editor, p: Vec3, pitch: f32| {
            (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (p, 0.4, pitch);
            ed.to_screen(p).unwrap().0
        };
        let fresh = |ed: &mut crate::editor::Editor| ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
        let down = Mat4::from_rotation_x(FRAC_PI_2);
        assert!(down.transform_vector3(Vec3::NEG_Z).distance(Vec3::Y) < 1e-5, "the tip points down");
        // Into a board's or a beam's hole, from above and from below, held any way.
        for (part, thick) in [("board.dat", 4.0), ("beam.dat", 20.0), ("washer.dat", 1.25), ("module.dat", 28.0)] {
            for (pitch, mouth, tip) in [(0.6, -100.0, 1.0), (-0.6, -100.0 + thick, -1.0)] {
                for rot in [Mat4::IDENTITY, down, down.inverse(), Mat4::from_rotation_y(1.0)] {
                    fresh(&mut ed);
                    ed.add_part(part, at(-100.0), 15);
                    let p = look(&mut ed, Vec3::Y * mouth, pitch);
                    let m = ed.snap("screw.dat", rot, p, None, &[]).unwrap();
                    let (head, dir) = (m.w_axis.truncate(), m.transform_vector3(Vec3::NEG_Z));
                    assert!(head.distance(Vec3::Y * mouth) < 0.01 && dir.y * tip > 0.999, "{part} from pitch {pitch}: head at {head}, tip to {dir}");
                }
            }
        }
        // It goes in from the side you see also when you point into the hole, not at its edge.
        for (pitch, deep, mouth) in [(0.6, [4.0, 9.0, 16.0], -100.0), (-0.6, [24.0, 19.0, 12.0], -72.0)] {
            for y in deep {
                fresh(&mut ed);
                ed.add_part("module.dat", at(-100.0), 15);
                let p = look(&mut ed, Vec3::Y * (-100.0 + y), pitch);
                let head = ed.snap("screw.dat", down, p, None, &[]).unwrap().w_axis.truncate();
                assert!(head.distance(Vec3::Y * mouth) < 0.01, "from pitch {pitch}, pointing at {y}: head at {head}, not {mouth}");
            }
        }
        // And its board comes against the head when it is put on a screw that stands with its tip down.
        for along in [3.0, 12.0, 22.0] {
            fresh(&mut ed);
            ed.add_part("screw.dat", at(-100.0) * down, 15);
            let p = look(&mut ed, Vec3::Y * (-100.0 + along), -0.3);
            let top = ed.snap("module.dat", Mat4::IDENTITY, p, None, &[]).unwrap().w_axis.truncate();
            assert!(top.distance(Vec3::Y * -100.0) < 0.01, "pointing at {along}: the module is at {top}");
        }
        // Stacked on a screw that stands with its tip down, wherever along the shaft you point.
        fresh(&mut ed);
        ed.add_part("screw.dat", at(-100.0) * down, 15);
        for (part, top) in [("board.dat", -100.0), ("washer.dat", -96.0), ("beam.dat", -94.75)] {
            for along in [6.0, 14.0, 22.0] {
                let p = look(&mut ed, Vec3::Y * (-100.0 + along), -0.3);
                let m = ed.snap(part, Mat4::IDENTITY, p, None, &[]).unwrap();
                assert!(m.w_axis.truncate().distance(Vec3::Y * top) < 0.01, "{part}, pointing at {along}: at {}, not {top}", m.w_axis);
            }
            ed.add_part(part, at(top), 15);
        }
        // The shaft is full: nothing more goes on, and it is all one thing without a collision.
        let p = look(&mut ed, Vec3::Y * -80.0, -0.3);
        assert!(ed.snap("washer.dat", Mat4::IDENTITY, p, None, &[]).is_none_or(|m| m.w_axis.truncate().distance(Vec3::Y * m.w_axis.y) > 1.0));
        assert!(ed.warnings.is_empty(), "{:?}", ed.warnings);
        // Board, screw and washer dragged together to a beam, by the board and by the screw.
        for held in ["board.dat", "screw.dat"] {
            fresh(&mut ed);
            let beam = ed.add_part("beam.dat", at(-100.0), 15);
            let away = Mat4::from_translation(Vec3::new(200.0, -300.0, 40.0));
            for (part, m) in [("board.dat", Mat4::IDENTITY), ("washer.dat", at(4.0)), ("screw.dat", down)] {
                ed.add_part(part, away * m, 15);
            }
            let lines: Vec<usize> = ed.instances.iter().map(|i| i.line).filter(|l| *l != beam).collect();
            let line = ed.instances.iter().find(|i| i.name == held).unwrap().line;
            let start = ed.doc.part(line).unwrap().m;
            let pieces = ed.drag_pieces(line, &lines);
            let p = look(&mut ed, Vec3::Y * -100.0, 0.6);
            let m = ed.snap_pieces(&pieces, Mat4::from_cols(start.x_axis, start.y_axis, start.z_axis, glam::Vec4::W), p, Some(Vec3::ZERO), &lines).unwrap();
            let tops: Vec<(String, Vec3)> = ed.instances.iter().filter(|i| i.line != beam).map(|i| (i.name.clone(), (m * start.inverse() * i.m).w_axis.truncate())).collect();
            for (name, want) in [("board.dat", -105.25), ("washer.dat", -101.25), ("screw.dat", -105.25)] {
                let got = tops.iter().find(|t| t.0 == name).unwrap().1;
                assert!(got.distance(Vec3::Y * want) < 0.01, "held by the {held}: the {name} is at {got}, not {want}");
            }
        }
        // The hand holds the tool where it is pointed at, not up to its wide end.
        fresh(&mut ed);
        ed.add_part("hand.dat", at(-100.0), 15);
        let p = look(&mut ed, Vec3::Y * -100.0, 0.6);
        let m = ed.snap("tool.dat", down, p, None, &[]).unwrap();
        println!("tool in hand: {}", m.w_axis);
    }

    /// A deep hole for a bar is listed from one end only: the bar goes in at either.
    #[test]
    fn a_bar_goes_into_either_end_of_a_deep_hole() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.lib.put_virtual("tower.dat", b"0 tower\n4 16 -20 0 -20 20 0 -20 20 120 -20 -20 120 -20\n0 !BC_CONN Clip 0 120 0 0 -1 0 0 120\n".to_vec());
        ed.lib.put_virtual("bar.dat", b"0 bar\n4 16 -4 0 0 4 0 0 4 80 0 -4 80 0\n0 !BC_CONN Bar 0 0 0 0 1 0 0 80\n".to_vec());
        for (end, pitch) in [(0.0, 0.7), (120.0, -0.7)] {
            for turned in [Mat4::IDENTITY, Mat4::from_rotation_x(std::f32::consts::PI)] {
                ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
                ed.add_part("tower.dat", Mat4::from_translation(Vec3::Y * -300.0), 15);
                let at = Vec3::Y * (end - 300.0);
                (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (at, 0.4, pitch);
                let mouse = ed.to_screen(at).unwrap().0;
                let m = ed.snap("bar.dat", turned, mouse, None, &[]).unwrap();
                ed.add_part("bar.dat", m, 4);
                assert!(ed.warnings.is_empty(), "at the end {end}: the bar is at {}, {:?}", m.w_axis, ed.warnings);
                // Its one end is at this mouth, or it is all the way in.
                let (a, b) = (m.w_axis.y, m.transform_point3(Vec3::Y * 80.0).y);
                assert!((a - at.y).abs().min((b - at.y).abs()) < 0.1 || a.min(b) > -300.1 && a.max(b) < -179.9, "at the end {end}: the bar runs from {a} to {b}");
            }
        }
    }

    /// A hand holds a stick over its whole width: not by the very tip, half of it empty. With the mouse it
    /// holds it where you do, with Connect by the end that was clicked, on the side where there is room.
    #[test]
    fn a_hand_holds_a_stick_over_its_whole_width() {
        use crate::ldraw::world_conns;
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.lib.put_virtual("hand.dat", b"0 hand\n4 16 -6 -5 6 6 -5 6 6 5 6 -6 5 6\n0 !BC_CONN Clip 0 0 0 0 1 0 -5.5 5.5\n".to_vec());
        let stick = |len: i32| format!("0 stick\n{}0 !BC_CONN Bar 0 0 0 0 1 0 0 {len}\n", crate::shapes::tests::block([-4.0, 0.0, -4.0], [4.0, len as f32, 4.0])).into_bytes();
        ed.lib.put_virtual("broom.dat", stick(70));
        ed.lib.put_virtual("hilt.dat", stick(8));
        ed.lib.put_virtual("wall.dat", format!("0 wall\n0 !BC_CONN Stud 20 -270 20 0 -1 0\n{}", crate::shapes::tests::block([-30.0, -270.0, -25.0], [30.0, -262.0, 35.0])).into_bytes());
        let hand = Mat4::from_translation(Vec3::Y * -300.0);
        // How far the hand (at -300) reaches over the stick, and the stick over the hand.
        let held = |ed: &mut crate::editor::Editor, name: &str, m: Mat4| {
            let bar = world_conns(&mut ed.lib, &Instance { name: name.into(), m, line: 0, step: 0, color: 0, glow: None, glue: None })[0];
            let (lo, hi) = bar.span_along(Vec3::Y);
            assert!((bar.pos - Vec3::Y * bar.pos.y).length() < 0.01, "{name} beside the hand: {bar:?}");
            (lo + 300.0, hi + 300.0)
        };
        let spot = |ed: &mut crate::editor::Editor, line: usize, n: usize| {
            let all = ed.instances.clone();
            crate::spots::of_model(&mut ed.lib, &all).iter().filter(|s| s.line == line).nth(n).unwrap().conn
        };
        let whole = |(lo, hi): (f32, f32)| if hi - lo > 11.0 { lo < -5.4 && hi > 5.4 } else { lo > -5.6 && hi < 5.6 };
        for (part, len) in [("broom.dat", 70.0), ("hilt.dat", 8.0)] {
            for turned in [Mat4::IDENTITY, Mat4::from_rotation_x(std::f32::consts::PI)] {
                for grab in [0.0f32, 30.0, len] {
                    let grab = Vec3::Y * grab.min(len);
                    ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
                    ed.add_part("hand.dat", hand, 14);
                    (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::Y * -300.0, 0.4, 0.3);
                    let mouse = ed.to_screen(Vec3::Y * -300.0).unwrap().0;
                    let m = ed.snap(part, turned, mouse, Some(grab), &[]).unwrap();
                    let at = held(&mut ed, part, m);
                    assert!(whole(at), "{part} held at {grab}: {at:?} along the hand");
                    assert!((m.transform_point3(grab).y + 300.0).abs() < 11.0, "{part} held at {grab} is at {}", m.transform_point3(grab));
                }
                // Connect, by either end of the stick.
                for end in [0, 1] {
                    ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
                    let onto = ed.add_part("hand.dat", hand, 14);
                    let line = ed.add_part(part, Mat4::from_translation(Vec3::X * 90.0) * turned, 6);
                    let (a, b) = (spot(&mut ed, line, end), spot(&mut ed, onto, 0));
                    assert!(ed.join_connectors((line, a), (onto, b)));
                    let m = ed.doc.part(line).unwrap().m;
                    assert!(whole(held(&mut ed, part, m)), "{part} by its end {end}: {:?}", held(&mut ed, part, m));
                }
            }
        }
        // A figure's hand is tilted as its arm is. A stick turns to go into it however it is held, by the smaller
        // turn; into another clip only when it is held about that way.
        ed.lib.put_virtual("fig.dat", b"0 Minifig Hand\n4 16 -6 -5 6 6 -5 6 6 5 6 -6 5 6\n0 !BC_CONN Clip 0 0 0 0 1 0 -5.5 5.5\n".to_vec());
        for (onto, tilt, goes) in [("hand.dat", 30.0f32, true), ("hand.dat", 59.0, false), ("fig.dat", 30.0, true), ("fig.dat", 59.0, true), ("fig.dat", -59.0, true), ("fig.dat", 90.0, true)] {
            for wall in [false, true] {
                ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
                let m = hand * Mat4::from_rotation_x(tilt.to_radians());
                ed.add_part(onto, m, 14);
                if wall && onto == "fig.dat" && tilt.abs() == 59.0 {
                    ed.add_part("wall.dat", Mat4::from_translation(Vec3::Y * -16.0), 15);
                }
                (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::Y * -300.0, 0.4, 0.3);
                let mouse = ed.to_screen(Vec3::Y * -300.0).unwrap().0;
                let got = ed.snap("broom.dat", Mat4::IDENTITY, mouse, Some(Vec3::Y * 20.0), &[]).unwrap();
                let (along, way) = (m.y_axis.truncate(), got.y_axis.truncate());
                let held = (got.transform_point3(Vec3::Y * 20.0) - m.w_axis.truncate()).length() < 0.01 && way.dot(along).abs() > 0.999;
                assert_eq!(held, goes, "{onto} tilted {tilt}: {got}");
                // Down, but for a wall under it.
                assert!(!held || tilt == 90.0 || (way.y > 0.0) != (wall && tilt.abs() == 59.0 && onto == "fig.dat"), "{onto} tilted {tilt}, wall {wall}: {way}");
            }
        }
        // Something in the way below the hand: the stick points up, whichever way up it was.
        for turned in [Mat4::IDENTITY, Mat4::from_rotation_x(std::f32::consts::PI)] {
            ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
            let onto = ed.add_part("hand.dat", hand, 14);
            ed.add_part("wall.dat", Mat4::IDENTITY, 15);
            let line = ed.add_part("broom.dat", Mat4::from_translation(Vec3::X * 90.0) * turned, 6);
            let (a, b) = (spot(&mut ed, line, 0), spot(&mut ed, onto, 0));
            assert!(ed.join_connectors((line, a), (onto, b)));
            let m = ed.doc.part(line).unwrap().m;
            let at = held(&mut ed, "broom.dat", m);
            assert!(whole(at) && at.1 < 6.0, "into the wall: {at:?}");
        }
    }

    /// A part held in front of another's side stands on the ground beside it, not inside it, and over a
    /// smooth top it stands on that.
    #[test]
    fn a_part_goes_beside_what_is_in_the_way() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let wall = |x: i32, z: i32| format!("4 16 {0} -200 {1} {0} -200 {2} {0} 0 {2} {0} 0 {1}\n4 16 {3} -200 {1} {3} -200 {2} {3} 0 {2} {3} 0 {1}\n4 16 {0} -200 {1} {3} -200 {1} {3} 0 {1} {0} 0 {1}\n4 16 {0} -200 {2} {3} -200 {2} {3} 0 {2} {0} 0 {2}\n4 16 {0} -200 {1} {3} -200 {1} {3} -200 {2} {0} -200 {2}\n", -x, -z, z, x);
        ed.lib.put_virtual("post.dat", format!("0 post\n{}", wall(40, 20)).into_bytes());
        ed.lib.put_virtual("brick.dat", b"0 brick\n4 16 -20 0 -20 20 0 -20 20 24 20 -20 24 20\n0 !BC_CONN AntiStud -10 24 -10 0 1 0\n".to_vec());
        ed.lib.put_virtual("ball.dat", b"0 ball\n4 16 -9 0 -9 9 0 -9 9 30 9 -9 30 9\n".to_vec());
        ed.add_part("post.dat", Mat4::IDENTITY, 15);
        ed.place_y = 0.0;
        for (part, half, tall) in [("brick.dat", 20.0, 24.0), ("ball.dat", 9.0, 30.0)] {
            for grid in [true, false] {
                ed.tools.grid_on = grid;
                for (at, side) in [(Vec3::new(40.0, -120.0, 5.0), Vec3::X), (Vec3::new(-40.0, -90.0, 0.0), -Vec3::X), (Vec3::new(12.0, -100.0, 20.0), Vec3::Z), (Vec3::new(0.0, -100.0, -20.0), -Vec3::Z), (Vec3::new(5.0, -200.0, 0.0), -Vec3::Y)] {
                    // From a little above, on that side.
                    ed.cam.target = at;
                    ed.cam.pitch = 0.5;
                    ed.cam.yaw = (0..64).map(|k| k as f32 * 0.0982).max_by(|a, b| {
                        let mut toward = |yaw: f32| { ed.cam.yaw = yaw; let p = ed.to_screen(at).unwrap().0; -ed.ray_at(p).1.dot(side) };
                        toward(*a).total_cmp(&toward(*b))
                    }).unwrap();
                    let mouse = ed.to_screen(at).unwrap().0;
                    let m = ed.snap(part, Mat4::IDENTITY, mouse, None, &[]).unwrap().w_axis.truncate();
                    if side.y != 0.0 {
                        assert!((m.y + tall + 200.0).abs() < 0.01, "{part}: over the top it stands at {m}");
                        continue;
                    }
                    let gap = (m - at).dot(side) - half;
                    assert!((m.y + tall).abs() < 0.01, "{part}: beside it, on the ground, not at {m}");
                    assert!((-0.01..if grid { 20.0 } else { 0.1 }).contains(&gap), "{part}, grid {grid}, on the side {side}: {gap} away, at {m}");
                }
            }
        }
        // Without Snap it goes where it is put.
        ed.tools.snap_on = false;
        ed.cam.target = Vec3::new(40.0, -20.0, 0.0);
        let mouse = ed.to_screen(ed.cam.target).unwrap().0;
        assert!(ed.snap("brick.dat", Mat4::IDENTITY, mouse, None, &[]).unwrap().w_axis.x < 40.0);
    }

    /// Nothing goes in below a tile that lies on the ground; below one that hangs in the air it does.
    #[test]
    fn a_brick_goes_on_a_tile_on_the_ground_not_under_it() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.lib.put_virtual("tile.dat", b"0 tile\n4 16 -20 0 -20 20 0 -20 20 0 20 -20 0 20\n4 16 -20 8 -20 20 8 -20 20 8 20 -20 8 20\n0 !BC_CONN AntiStud 0 8 0 0 1 0\n".to_vec());
        ed.lib.put_virtual("brick.dat", b"0 brick\n4 16 -20 0 -20 20 0 -20 20 24 20 -20 24 20\n0 !BC_CONN Stud 0 0 0 0 -1 0\n0 !BC_CONN AntiStud 0 24 0 0 1 0\n".to_vec());
        for (ground, want) in [(8.0, -24.0), (200.0, 8.0)] {
            ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
            ed.add_part("tile.dat", Mat4::IDENTITY, 15);
            ed.place_y = ground;
            (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::ZERO, 0.4, 0.7);
            let mouse = ed.to_screen(Vec3::ZERO).unwrap().0;
            let m = ed.snap("brick.dat", Mat4::IDENTITY, mouse, None, &[]).unwrap();
            assert!((m.w_axis.y - want).abs() < 0.01, "with the ground at {ground} the brick is at {}", m.w_axis);
        }
    }

    /// Several parts dragged by one that isn't the lowest: the lowest stands on the ground, not the one held.
    #[test]
    fn a_dragged_group_stands_on_its_lowest_part() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.lib.put_virtual("brick.dat", b"0 brick\n4 16 -20 0 -20 20 0 -20 20 24 20 -20 24 20\n0 !BC_CONN AntiStud 0 24 0 0 1 0\n".to_vec());
        ed.lib.put_virtual("ball.dat", b"0 ball\n4 16 -9 0 -9 9 0 -9 9 30 9 -9 30 9\n".to_vec());
        for low in ["brick.dat", "ball.dat"] {
            for glued in [false, true] {
                ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
                let [under, held] = [(low, 0.0, 0.0), ("brick.dat", 80.0, -72.0)].map(|(n, x, y)| ed.add_part(n, Mat4::from_translation(Vec3::new(x, y, 0.0)), 15));
                assert!(!glued || ed.glue_lines(&[under, held]));
                ed.place_y = 24.0;
                (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::ZERO, 0.3, 0.6);
                let lines = [held, under];
                let pieces = ed.drag_pieces(held, &lines);
                let mouse = ed.to_screen(Vec3::new(200.0, 24.0, 100.0)).unwrap().0;
                let start = ed.doc.part(held).unwrap().m;
                for turn in [0.0, 0.5] {
                    // A turned part goes down turned.
                    let was = Mat4::from_rotation_y(turn) * start;
                    ed.doc.part_mut(held).unwrap().m = was;
                    ed.doc.part_mut(under).unwrap().m = Mat4::from_rotation_y(turn);
                    ed.collect();
                    let m = ed.snap_pieces(&pieces, Mat4::from_rotation_y(turn), mouse, Some(Vec3::ZERO), &lines).unwrap();
                    let bottom = (m * was.inverse() * ed.doc.part(under).unwrap().m).w_axis.y + if low == "ball.dat" { 30.0 } else { 24.0 };
                    assert!((bottom - 24.0).abs() < 0.01, "glued {glued}, turned {turn}: the {low} under it stands at {bottom}");
                    let off = ed.to_screen(m.transform_point3(Vec3::Y * 24.0)).unwrap().0.distance(mouse);
                    let step = ed.to_screen(Vec3::new(210.0, 24.0, 110.0)).unwrap().0.distance(mouse);
                    assert!(off <= step * 1.5, "what is held stays under the mouse: {off} off, a grid step is {step}");
                }
            }
        }
    }

    /// A board that stands, as some sensors do, turns to go on a screw that stands as well, and the side you
    /// see stays in view. With a screw in it, it turns to go into a beam. It goes first to what it fits as it
    /// is held, and a beam with a screw in it doesn't turn over to go in somewhere.
    #[test]
    fn a_board_turns_onto_a_screw_and_with_one_into_a_beam() {
        use std::f32::consts::PI;
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let shaft = "4 16 -3 0 -25 3 0 -25 3 0 0 -3 0 0\n4 16 -7 -7 0 7 -7 0 7 7 0 -7 7 0\n4 16 -7 -7 4 7 -7 4 7 7 4 -7 7 4\n0 !BC_CONN Bar 0 0 0 0 0 -1 0 25\n";
        ed.lib.put_virtual("screw.dat", format!("0 Test Screw\n{shaft}").into_bytes());
        ed.lib.put_virtual("beam.dat", b"0 beam\n4 16 -10 0 -10 -10 20 -10 -10 20 10 -10 0 10\n4 16 10 0 -10 10 20 -10 10 20 10 10 0 10\n0 !BC_CONN PinHole 0 0 0 0 1 0 0 20\n".to_vec());
        // Two holes from front to back below the board, and a place for a stud under it.
        ed.lib.put_virtual("board.dat", b"0 board\n4 16 -30 -80 -4 -30 10 -4 -30 10 0 -30 -80 0\n4 16 30 -80 -4 30 10 -4 30 10 0 30 -80 0\n0 !BC_CONN Clip -20 0 -4 0 0 1 0 4\n0 !BC_CONN Clip 20 0 -4 0 0 1 0 4\n0 !BC_CONN AntiStud 0 10 -2 0 1 0\n".to_vec());
        ed.lib.put_virtual("knob.dat", b"0 knob\n4 16 -6 0 -6 6 0 -6 6 0 6 -6 0 6\n0 !BC_CONN Stud 0 0 0 0 -1 0\n".to_vec());
        let at = |y: f32| Mat4::from_translation(Vec3::Y * y);
        let down = Mat4::from_rotation_x(FRAC_PI_2);
        let look = |ed: &mut crate::editor::Editor, p: Vec3, (yaw, pitch): (f32, f32)| {
            (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (p, yaw, pitch);
            let mouse = ed.to_screen(p).unwrap().0;
            (mouse, ed.ray_at(mouse).1)
        };
        let views = [(0.4, 0.6), (0.4, -0.6), (0.4 + PI, 0.6), (0.4 + PI, -0.6)];
        let fresh = |ed: &mut crate::editor::Editor| ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
        // Where the middle of its nearest hole ends up, and whether the side that was in view still is.
        let lies = |m: Mat4, rd: Vec3, want: Vec3| {
            let hole = [-20.0, 20.0].map(|x| m.transform_point3(Vec3::new(x, 0.0, -2.0))).into_iter().min_by(|a, b| a.distance(want).total_cmp(&b.distance(want))).unwrap();
            let seen = if rd.z > 0.0 { Vec3::NEG_Z } else { Vec3::Z };
            (hole.distance(want) < 0.01, m.transform_vector3(seen).dot(rd) < 0.0, hole)
        };
        // Onto a screw that is in a beam, its tip down or up: against the beam, wherever along the shaft you point.
        for (screw, tip, want) in [(at(-100.0) * down, 1.0, -78.0), (at(-80.0) * down.inverse(), -1.0, -102.0)] {
            for view in views {
                for along in [2.0, 23.0] {
                    fresh(&mut ed);
                    ed.add_part("beam.dat", at(-100.0), 15);
                    ed.add_part("screw.dat", screw, 15);
                    let (mouse, rd) = look(&mut ed, screw.w_axis.truncate() + Vec3::Y * tip * along, view);
                    let m = ed.snap("board.dat", Mat4::IDENTITY, mouse, None, &[]).unwrap();
                    let (there, seen, hole) = lies(m, rd, Vec3::Y * want);
                    assert!(there && seen, "tip {tip}, from {view:?}, pointing at {along}: the hole is at {hole}, not {want}, in view: {seen}");
                }
            }
        }
        // With its screw in it, head in front or behind, dragged to a beam by either.
        for (screw, front) in [(Mat4::from_translation(Vec3::new(-20.0, 0.0, -4.0)) * Mat4::from_rotation_y(PI), true), (Mat4::from_translation(Vec3::new(-20.0, 0.0, 0.0)), false)] {
            for view in views {
                for held in ["board.dat", "screw.dat"] {
                    fresh(&mut ed);
                    let away = Mat4::from_translation(Vec3::new(300.0, -200.0, 60.0));
                    let lines = [ed.add_part("board.dat", away, 15), ed.add_part("screw.dat", away * screw, 15)];
                    ed.add_part("beam.dat", at(-100.0), 15);
                    let line = lines[usize::from(held == "screw.dat")];
                    let start = ed.doc.part(line).unwrap().m;
                    let pieces = ed.drag_pieces(line, &lines);
                    let (mouse, rd) = look(&mut ed, Vec3::Y * if view.1 > 0.0 { -100.0 } else { -80.0 }, view);
                    let m = ed.snap_pieces(&pieces, Mat4::from_cols(start.x_axis, start.y_axis, start.z_axis, glam::Vec4::W), mouse, None, &lines).unwrap() * start.inverse() * away;
                    // The board lies on the beam at the end where the screw's head is.
                    let near = (rd.z > 0.0) == front;
                    let want = if near == (rd.y > 0.0) { -102.0 } else { -78.0 };
                    let (there, seen, hole) = lies(m, rd, Vec3::Y * want);
                    assert!(there && seen, "head in front {front}, from {view:?}, held by the {held}: the hole is at {hole}, not {want}, in view: {seen}");
                }
            }
        }
        // What stands out in front of a board doesn't go into a long beam if the other way round there is room.
        let block = |x: [i32; 2], y: [i32; 2], z: [i32; 2]| {
            let p = |i: usize| format!("{} {} {}", x[i & 1], y[i >> 1 & 1], z[i >> 2]);
            [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]].map(|q| format!("4 16 {} {} {} {}\n", p(q[0]), p(q[1]), p(q[2]), p(q[3]))).concat()
        };
        ed.lib.put_virtual("long.dat", format!("0 long beam\n{}0 !BC_CONN PinHole 0 0 0 0 1 0 0 20\n", block([-10, 10], [0, 20], [-100, 100])).into_bytes());
        ed.lib.put_virtual("eyes.dat", format!("0 eyes\n{}{}0 !BC_CONN Clip -20 0 -4 0 0 1 0 4\n0 !BC_CONN Clip 20 0 -4 0 0 1 0 4\n", block([-60, 60], [-80, -20], [-4, 0]), block([-60, 60], [-70, -40], [-30, -4])).into_bytes());
        for screw in [at(-100.0) * down, at(-80.0) * down.inverse()] {
            for view in views {
                fresh(&mut ed);
                ed.add_part("long.dat", at(-100.0), 15);
                ed.add_part("screw.dat", screw, 15);
                let (mouse, _) = look(&mut ed, screw.w_axis.truncate(), view);
                let m = ed.snap("eyes.dat", Mat4::IDENTITY, mouse, None, &[]).unwrap();
                ed.add_part("eyes.dat", m, 15);
                assert!(m.y_axis.y.abs() < 0.1 && ed.warnings.is_empty(), "from {view:?}: {m}, {:?}", ed.warnings);
            }
        }
        // So does a part with pin holes only.
        for view in views {
            fresh(&mut ed);
            ed.add_part("screw.dat", at(-100.0) * down, 15);
            let (mouse, _) = look(&mut ed, Vec3::Y * -90.0, view);
            let m = ed.snap("beam.dat", down, mouse, None, &[]).unwrap();
            let middle = m.transform_point3(Vec3::Y * 10.0);
            assert!(m.y_axis.y.abs() > 0.999 && middle.distance(Vec3::Y * -90.0) < 0.01, "from {view:?}: the beam's middle is at {middle}");
        }
        // A housing that stands beside its hole goes into a long beam's side either way round, which is
        // seen, but has room beside it after a quarter turn.
        ed.lib.put_virtual("camera.dat", format!("0 camera\n{}{}0 !BC_CONN PinHole 0 -10 -10 0 0 1 0 20\n0 !BC_CONN PinHole 20 -10 -10 0 0 1 0 20\n", block([-40, 40], [-100, -20], [-30, 30]), block([-10, 30], [-20, 0], [-10, 10])).into_bytes());
        ed.lib.put_virtual("five.dat", format!("0 beam of five\n{}0 !BC_CONN PinHole 0 0 0 0 1 0 0 20\n", block([-10, 10], [0, 20], [-50, 50])).into_bytes());
        fresh(&mut ed);
        ed.add_part("five.dat", at(-100.0), 15);
        ed.add_part("screw.dat", at(-100.0) * down, 15);
        let line = ed.add_part("camera.dat", Mat4::from_translation(Vec3::new(0.0, -70.0, 10.0)) * down, 15);
        assert!(ed.warnings.iter().any(|w| w.kind == "Collision" && w.lines.contains(&line)), "the housing is in the beam: {:?}", ed.warnings);
        for screw in [at(-100.0) * down, at(-80.0) * down.inverse()] {
            for view in views {
                fresh(&mut ed);
                ed.add_part("long.dat", at(-100.0), 15);
                ed.add_part("screw.dat", screw, 15);
                let (mouse, _) = look(&mut ed, screw.w_axis.truncate(), view);
                let m = ed.snap("camera.dat", Mat4::IDENTITY, mouse, None, &[]).unwrap();
                ed.add_part("camera.dat", m, 15);
                let holes = [0.0, 20.0].map(|x| m.transform_point3(Vec3::new(x, -10.0, 0.0)));
                assert!(ed.warnings.is_empty() && holes.iter().any(|h| Vec3::new(h.x, 0.0, h.z).length() < 0.01), "from {view:?}: holes at {holes:?}, {:?}", ed.warnings);
            }
        }
        // A stud beside the screw takes it as it is held.
        fresh(&mut ed);
        ed.add_part("screw.dat", at(-100.0) * down, 15);
        ed.add_part("knob.dat", Mat4::from_translation(Vec3::new(8.0, -88.0, 0.0)), 15);
        let (mouse, _) = look(&mut ed, Vec3::Y * -88.0, (0.4, 0.3));
        let m = ed.snap("board.dat", Mat4::IDENTITY, mouse, None, &[]).unwrap();
        assert!(m.transform_point3(Vec3::new(0.0, 10.0, -2.0)).distance(Vec3::new(8.0, -88.0, 0.0)) < 0.01, "on the stud, not at {}", m.w_axis);
        // A beam that lies, with a screw in it, near one that stands.
        fresh(&mut ed);
        let away = Mat4::from_translation(Vec3::new(300.0, -200.0, 60.0));
        let lines = [ed.add_part("beam.dat", away, 15), ed.add_part("screw.dat", away * down, 15)];
        ed.add_part("beam.dat", at(-100.0) * down, 15);
        for line in lines {
            let start = ed.doc.part(line).unwrap().m;
            let pieces = ed.drag_pieces(line, &lines);
            assert_eq!(pieces.len(), 2);
            let (mouse, _) = look(&mut ed, Vec3::Y * -100.0, (0.4, 0.3));
            let rot = Mat4::from_cols(start.x_axis, start.y_axis, start.z_axis, glam::Vec4::W);
            let m = ed.snap_pieces(&pieces, rot, mouse, None, &lines).unwrap();
            assert!(m.y_axis.distance(rot.y_axis) < 1e-4, "the beam keeps its turn: {m}");
        }
        // Nor does a model that is dragged by one of its boards.
        fresh(&mut ed);
        ed.add_part("screw.dat", at(-100.0) * down, 15);
        let lines = [ed.add_part("board.dat", away, 15), ed.add_part("knob.dat", away, 15)];
        let (mouse, _) = look(&mut ed, Vec3::Y * -90.0, (0.4, 0.3));
        for (moved, turned) in [(&lines[..1], true), (&lines[..], false)] {
            let pieces = ed.drag_pieces(lines[0], moved);
            let m = ed.snap_pieces(&pieces, Mat4::IDENTITY, mouse, None, moved).unwrap();
            assert_eq!(m.y_axis.y < 0.9, turned, "{} parts dragged: {m}", moved.len());
        }
    }

    /// A model that fills a narrow view fills a wide picture too; what you zoomed to stays.
    #[test]
    fn a_picture_shows_what_the_view_does() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.lib.put_virtual("beam.dat", b"0 beam\n4 16 -10 0 -100 -10 20 -100 -10 20 100 -10 0 100\n4 16 10 0 -100 10 20 -100 10 20 100 10 0 100\n".to_vec());
        ed.add_part("beam.dat", Mat4::IDENTITY, 15);
        ed.view_rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(300.0, 900.0));
        ed.fit_view();
        let narrow = ed.cam;
        let wide = ed.cam_for(4.0 / 3.0);
        assert!(wide.dist < narrow.dist * 0.5 && wide.target == narrow.target && wide.yaw == narrow.yaw, "{} and {}", wide.dist, narrow.dist);
        ed.cam.yaw += 1.0;
        assert_eq!(ed.cam_for(4.0 / 3.0).dist, wide.dist, "also after turning it");
        ed.cam.dist *= 0.8;
        assert_eq!(ed.cam_for(4.0 / 3.0).dist, ed.cam.dist, "zoomed");
    }

    /// A ball turns any way in its socket, so it snaps however it is held. A hinge's two sides
    /// still have to face each other.
    #[test]
    fn a_ball_snaps_into_its_socket_however_it_is_turned() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        // Studio's connectivity records: type, subtype, the three columns of its turn and the spot.
        let joint = |t: i16, sub: i16, y: f32| {
            let mut b = [t.to_le_bytes(), sub.to_le_bytes()].concat();
            for v in [1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 1.0, 0.0, y, 0.0f32] {
                b.extend(v.to_le_bytes());
            }
            b.extend(vec![0; if t == 4 { 2 } else { 0 }]);
            b
        };
        for (name, t, sub, y) in [("cup", 1, 18, -30.0), ("ball", 1, 19, 0.0), ("leaf", 4, 60, -30.0), ("flap", 4, 61, 0.0)] {
            ed.lib.put_virtual(&format!("{name}.dat"), format!("0 {name}\n4 16 -9 -9 0 9 -9 0 9 9 0 -9 9 0\n").into_bytes());
            ed.lib.put_virtual(&format!("connectivity/{name}.conn"), joint(t, sub, y));
        }
        for (onto, part, joins) in [("cup.dat", "ball.dat", true), ("leaf.dat", "flap.dat", false)] {
            ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
            ed.add_part(onto, Mat4::IDENTITY, 15);
            let spot = Vec3::Y * -30.0;
            (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (spot, 0.6, 0.5);
            let at = ed.to_screen(spot).unwrap().0;
            let rot = Mat4::from_rotation_z(FRAC_PI_2);
            let m = ed.snap(part, rot, at, None, &[]).unwrap();
            assert_eq!(m.w_axis.truncate().distance(spot) < 0.1, joins, "{part} on {onto}: at {}", m.w_axis);
            assert!(m.x_axis.distance(rot.x_axis) < 1e-4, "{part} keeps its turn");
        }
    }

    /// The small gears of a differential go onto its pins and against its walls however they are held, with their
    /// teeth to the middle, where they mesh; also with Studio's own places for them, half a unit further out.
    #[test]
    fn small_gears_go_into_a_differential_however_they_are_held() {
        let joint = |sub: i16, dir: Vec3, off: f32| {
            let mut b = [6i16.to_le_bytes(), sub.to_le_bytes()].concat();
            let (x, z) = dir.any_orthonormal_pair();
            for v in [x, -dir, z, dir * off].into_iter().flat_map(|v| v.to_array()) {
                b.extend(v.to_le_bytes());
            }
            b.extend([0; 17]);
            b
        };
        let ways = [Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z];
        for studio in [false, true] {
            let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
            let block = |r: i32, z: i32| format!("4 16 {} {} -{z} {r} {} -{z} {r} {r} {z} {} {r} {z}\n", -r, -r, -r, -r);
            for (n, t) in [
                ("62821", format!("0 Technic Differential with One Gear 28 Tooth Bevel\n{}", block(36, 30))),
                ("6589", format!("0 Technic Gear 12 Tooth Bevel\n{}0 !BC_CONN AxleHole 0 0 0 0 0 1 0 7\n", block(16, 3))),
                ("axle", "0 Technic Axle\n3 16 -4 0 0 4 0 0 0 0 60\n0 !BC_CONN Axle 0 0 0 0 0 1 0 60\n".to_string()),
            ] {
                ed.lib.put_virtual(&format!("{n}.dat"), t.into_bytes());
            }
            if studio {
                ed.lib.put_virtual("connectivity/62821.conn", ways.map(|w| joint(119, w, 15.0)).concat());
                ed.lib.put_virtual("connectivity/6589.conn", joint(118, Vec3::NEG_Z, -2.5));
            }
            // The differential lies askew: nothing depends on the way it is turned.
            let lies = Mat4::from_translation(Vec3::new(30.0, -90.0, 10.0)) * Mat4::from_rotation_y(0.4) * Mat4::from_rotation_x(0.3);
            ed.add_part("62821.dat", lies, 7);
            // An axle on one side already: the gear still goes where it meshes.
            ed.add_part("axle.dat", lies * Mat4::from_translation(Vec3::Z * 10.0), 0);
            (ed.cam.yaw, ed.cam.pitch, ed.cam.dist) = (0.9, 0.4, 260.0);
            let mut put = Vec::new();
            for way in ways {
                let seat = lies.transform_point3(way * 15.0);
                ed.cam.target = seat;
                let at = ed.to_screen(seat).unwrap().0;
                for rot in [Mat4::IDENTITY, Mat4::from_rotation_x(FRAC_PI_2), Mat4::from_rotation_y(-FRAC_PI_2), Mat4::from_rotation_x(3.1), Mat4::from_rotation_z(0.7) * Mat4::from_rotation_y(2.0)] {
                    let m = lies.inverse() * ed.snap("6589.dat", rot, at, None, &[]).unwrap();
                    assert!(m.w_axis.truncate().distance(way * 17.0) < 0.05, "studio {studio}: held as {rot} it goes to {} instead of {}", m.w_axis, way * 17.0);
                    assert!(m.z_axis.truncate().distance(-way) < 1e-3, "studio {studio}: its teeth look to {}, on the side {way}", m.z_axis);
                    // Tooth to gap: the one on the pin stands half a tooth on.
                    let tooth = |v: Vec3| (m.x_axis.truncate().dot(v).atan2(m.y_axis.truncate().dot(v)).to_degrees()).rem_euclid(30.0);
                    let (tooth, want) = (tooth(if way.z == 0.0 { Vec3::Z } else { Vec3::Y }), if way.z == 0.0 { 15.0 } else { 0.0 });
                    assert!((tooth - want + 15.0f32).rem_euclid(30.0) - 15.0 < 0.1, "studio {studio}: {tooth} on the side {way}");
                    if put.len() < ways.len() && !put.iter().any(|p: &(Vec3, Mat4)| p.0 == way) {
                        put.push((way, lies * m));
                    }
                }
            }
            // Where one sits already no other goes.
            for (_, m) in &put {
                ed.add_part("6589.dat", *m, 19);
            }
            let (roots, _) = connectivity(&mut ed.lib, &ed.instances.clone());
            assert!(roots.iter().all(|r| *r == roots[0]), "studio {studio}: all of it holds together: {roots:?}");
            // (On the side with the axle it slides along that, as any gear does.)
            for (way, m) in put.iter().filter(|p| p.0 != Vec3::Z) {
                ed.cam.target = m.w_axis.truncate();
                let at = ed.to_screen(lies.transform_point3(*way * 15.0)).unwrap().0;
                let n = ed.snap("6589.dat", Mat4::IDENTITY, at, None, &[]).unwrap();
                assert!(put.iter().all(|p| p.1.w_axis.distance(n.w_axis) > 0.5), "studio {studio}: a second one on the side {way}: {}", n.w_axis);
            }
        }
    }

    /// The case that is closed with a gear of its own: that one goes on its end, with its slots on the case's hooks,
    /// and all five small gears find their places as in LDraw's assembled 65414c01.
    #[test]
    fn a_differential_of_seven_parts_goes_together() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        for (n, d) in [("65414", "Technic Differential Casing for 5 Internal Gears"), ("65413", "Technic Gear 28 Tooth Double Bevel with Peghole"), ("6589", "Technic Gear 12 Tooth Bevel")] {
            ed.lib.put_virtual(&format!("{n}.dat"), format!("0 {d}\n4 16 -9 -9 0 9 -9 0 9 9 0 -9 9 0\n").into_bytes());
        }
        ed.add_part("65414.dat", Mat4::from_translation(Vec3::Z * -20.0), 7);
        (ed.cam.yaw, ed.cam.pitch, ed.cam.dist) = (0.9, 0.4, 260.0);
        let mut snap = |part: &str, spot: Vec3, rot: Mat4| {
            ed.cam.target = spot;
            let at = ed.to_screen(spot).unwrap().0;
            let m = ed.snap(part, rot, at, None, &[]).unwrap();
            ed.add_part(part, m, 4);
            m
        };
        let crown = snap("65413.dat", Vec3::Z * 17.0, Mat4::from_rotation_y(2.0));
        assert!(crown.abs_diff_eq(Mat4::from_translation(Vec3::Z * 20.0), 1e-3), "{crown}");
        let s = 3f32.sqrt() / 2.0;
        for way in [Vec3::Z, Vec3::NEG_Z, Vec3::NEG_Y, Vec3::new(s, 0.5, 0.0), Vec3::new(-s, 0.5, 0.0)] {
            let m = snap("6589.dat", way * 15.0, Mat4::IDENTITY);
            assert!(m.w_axis.truncate().distance(way * 17.0) < 0.05 && m.z_axis.truncate().distance(-way) < 1e-3, "{way}: {m}");
        }
        let (roots, _) = connectivity(&mut ed.lib, &ed.instances.clone());
        assert!(roots.len() == 7 && roots.iter().all(|r| *r == roots[0]), "{roots:?}");
    }

    /// A press takes the part you see, not one whose box merely lies in front: a long bent beam's box
    /// covers everything in its bend.
    #[test]
    fn a_press_takes_the_part_you_see_not_a_box_in_front_of_it() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        // Two posts 200 apart with nothing between them, and behind the gap a small one.
        let post = |x: i32| format!("4 16 {} -9 0 {} -9 0 {} 9 0 {} 9 0\n", x - 9, x + 9, x + 9, x - 9);
        ed.lib.put_virtual("posts.dat", format!("0 posts\n{}{}", post(-100), post(100)).into_bytes());
        ed.lib.put_virtual("small.dat", format!("0 small\n{}", post(0)).into_bytes());
        let frame = ed.add_part("posts.dat", Mat4::IDENTITY, 15);
        let small = ed.add_part("small.dat", Mat4::from_translation(Vec3::Z * 50.0), 15);
        // The last one meets nothing at all: then the box counts.
        for (x, want) in [(0.0, small), (100.0, frame), (40.0, frame)] {
            assert_eq!(ed.pick(Vec3::new(x, 0.0, -500.0), Vec3::Z).unwrap().0, want, "at x {x}");
        }
    }

    /// Connect: a pin goes in at the end of the hole that was clicked, and so does a stud. Once the first
    /// is picked only what it goes with is shown.
    #[test]
    fn connect_uses_the_end_that_was_clicked() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let side = "4 16 -9 -9 0 -9 9 0 -9 9 20 -9 -9 20\n4 16 9 -9 0 9 9 0 9 9 20 9 -9 20\n";
        let mouths = "0 !BC_CONN PinHole 0 0 0 0 0 1 0 20\n0 !BC_CONN AntiStud 0 0 0 0 0 -1\n0 !BC_CONN AntiStud 0 0 20 0 0 1\n";
        ed.lib.put_virtual("holed.dat", format!("0 holed\n{side}{mouths}").into_bytes());
        // Most parts' files list the hole alone.
        ed.lib.put_virtual("bare.dat", format!("0 bare\n{side}{}", mouths.lines().next().unwrap()).into_bytes());
        ed.lib.put_virtual("peg.dat", b"0 peg\n4 16 -2 -2 0 2 -2 0 2 2 0 -2 2 0\n0 !BC_CONN Pin 0 0 0 0 0 1 0 20\n0 !BC_CONN Pin 0 0 0 0 0 -1 0 20\n".to_vec());
        ed.lib.put_virtual("knob.dat", b"0 knob\n4 16 -9 0 -9 9 0 -9 9 0 9 -9 0 9\n0 !BC_CONN Stud 0 0 0 0 -1 0\n".to_vec());
        for (part, kind, end, holed) in ["holed.dat", "bare.dat"].iter().flat_map(|h| [("peg.dat", ConnKind::Pin, 0.0, *h), ("peg.dat", ConnKind::Pin, 20.0, *h), ("knob.dat", ConnKind::Stud, 0.0, *h), ("knob.dat", ConnKind::Stud, 20.0, *h)]) {
            ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
            let hole = ed.add_part(holed, Mat4::IDENTITY, 15);
            let line = ed.add_part(part, Mat4::from_translation(Vec3::X * 90.0), 15);
            ed.tools.tool = Tool::Connect;
            // Seen from the side the hole's end is on.
            (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::X * 40.0, if end > 0.0 { 0.3 } else { std::f32::consts::PI - 0.3 }, 0.3);
            let mark = |ed: &mut crate::editor::Editor, line: usize, near: Vec3| {
                let all = ed.tool_spots();
                let s = all.iter().filter(|s| s.0.line == line).min_by(|a, b| a.0.at.distance(near).total_cmp(&b.0.at.distance(near))).unwrap().0;
                (ed.to_screen(s.at).unwrap().0, s.conn.kind)
            };
            let (from, got) = mark(&mut ed, line, Vec3::new(90.0, 0.0, 20.0 - end));
            assert_eq!(got, kind);
            ed.connect_click(from);
            let onto = mark(&mut ed, hole, Vec3::Z * end).0;
            assert!(ed.tool_spots().iter().all(|s| s.0.line == line || s.0.conn.kind == ConnKind::PinHole), "only the hole is left to click");
            assert!(ed.connect_click(onto), "{part} at {end}: {}", ed.status);
            // It stands out of the end that was clicked.
            let m = ed.doc.part(line).unwrap().m;
            let out = m.transform_vector3(if kind == ConnKind::Stud { Vec3::Y } else { Vec3::ZERO }) + if kind == ConnKind::Pin { m.w_axis.truncate() - Vec3::Z * 10.0 } else { Vec3::ZERO };
            assert!(out.z * (end - 10.0) > 0.0 && (m.w_axis.truncate() - Vec3::Z * end).length() < 0.1, "{part} at {end}: {m}");
        }
    }

    /// Connect: a door goes into its frame the way up it is held, however its joint is listed.
    #[test]
    fn connect_keeps_a_door_upright() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let joint = |sub: i16, up: f32| {
            let mut b = [6, sub].map(i16::to_le_bytes).concat();
            for v in [1.0, 0.0, 0.0, 0.0, -up, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0f32] {
                b.extend(v.to_le_bytes());
            }
            b
        };
        for (name, sub, up) in [("frame", 97, 1.0), ("door", 96, 1.0), ("other", 96, -1.0)] {
            ed.lib.put_virtual(&format!("{name}.dat"), format!("0 {name}\n4 16 -9 -9 0 9 -9 0 9 9 0 -9 9 0\n").into_bytes());
            ed.lib.put_virtual(&format!("connectivity/{name}.conn"), joint(sub, up));
        }
        for (part, held) in [("door.dat", Mat4::IDENTITY), ("other.dat", Mat4::IDENTITY), ("door.dat", Mat4::from_rotation_z(std::f32::consts::PI))] {
            ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
            let onto = ed.add_part("frame.dat", Mat4::IDENTITY, 15);
            let line = ed.add_part(part, Mat4::from_translation(Vec3::X * 90.0) * held, 15);
            let conn = |ed: &mut crate::editor::Editor, line: usize| {
                let i = ed.instances.iter().find(|i| i.line == line).unwrap().clone();
                *crate::ldraw::world_conns(&mut ed.lib, &i).iter().find(|c| matches!(c.kind, ConnKind::Joint(6, _))).unwrap()
            };
            let (from, to) = (conn(&mut ed, line), conn(&mut ed, onto));
            assert!(ed.join_connectors((line, from), (onto, to)));
            assert!(ed.doc.part(line).unwrap().m.abs_diff_eq(held, 1e-3), "{part}");
        }
        // Its handle, a stud, is no overlap in the frame's opening, on its hinge or off it: nothing is there.
        ed.lib.put_virtual("opening.dat", b"0 opening\n4 16 -40 0 -10 40 0 -10 40 0 10 -40 0 10\n4 16 -40 80 -10 40 80 -10 40 80 10 -40 80 10\n".to_vec());
        ed.lib.put_virtual("connectivity/opening.conn", joint(97, 1.0));
        ed.lib.put_virtual("handle.dat", b"0 handle\n4 16 0 10 0 30 10 0 30 70 0 0 70 0\n0 !BC_CONN Stud 25 40 2 0 0 1\n".to_vec());
        ed.lib.put_virtual("connectivity/handle.conn", joint(96, 1.0));
        let inst = |name: &str, line: usize, x: f32| Instance { name: name.into(), line, m: Mat4::from_translation(Vec3::X * x), ..ed.instances[0].clone() };
        for (x, overlaps) in [(0.0, false), (-4.0, false)] {
            let two = [inst("opening.dat", 1, 0.0), inst("handle.dat", 2, x)];
            assert_eq!(crate::ldraw::analyse(&mut ed.lib, &two).iter().any(|w| w.kind == "Collision"), overlaps, "at {x}");
        }
        // One that would swing through the wall beside the frame opens to the other side, still upright.
        let slab = |x: [i32; 2], y: [i32; 2], z: [i32; 2]| {
            let ([a, b], [c, d], [e, f]) = (x, y, z);
            let ends = [c, d].map(|y| format!("4 16 {a} {y} {e} {b} {y} {e} {b} {y} {f} {a} {y} {f}\n")).concat();
            let fronts = [e, f].map(|z| format!("4 16 {a} {c} {z} {b} {c} {z} {b} {d} {z} {a} {d} {z}\n")).concat();
            ends + &fronts + &[a, b].map(|x| format!("4 16 {x} {c} {e} {x} {c} {f} {x} {d} {f} {x} {d} {e}\n")).concat()
        };
        ed.lib.put_virtual("wide.dat", format!("0 wide\n{}", slab([0, 60], [0, 40], [-2, 2])).into_bytes());
        ed.lib.put_virtual("connectivity/wide.conn", joint(96, 1.0));
        ed.lib.put_virtual("wall.dat", format!("0 wall\n{}", slab([20, 40], [-20, 60], [-20, 20])).into_bytes());
        ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
        let onto = ed.add_part("frame.dat", Mat4::IDENTITY, 15);
        ed.add_part("wall.dat", Mat4::IDENTITY, 15);
        let line = ed.add_part("wide.dat", Mat4::from_translation(Vec3::Z * 300.0), 15);
        let of = |ed: &mut crate::editor::Editor, line: usize| {
            let i = ed.instances.iter().find(|i| i.line == line).unwrap().clone();
            *crate::ldraw::world_conns(&mut ed.lib, &i).iter().find(|c| matches!(c.kind, ConnKind::Joint(6, _))).unwrap()
        };
        let (from, to) = (of(&mut ed, line), of(&mut ed, onto));
        assert!(ed.join_connectors((line, from), (onto, to)));
        let m = ed.doc.part(line).unwrap().m;
        assert!(m.x_axis.x < -0.99 && m.y_axis.y > 0.99, "{m}");
    }

    /// Connect: an arm made for the other shoulder turns round instead of going through the torso.
    #[test]
    fn connect_puts_an_arm_outside_the_torso() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let slab = |x: [i32; 2], y: [i32; 2], z: [i32; 2]| {
            let ([a, b], [c, d], [e, f]) = (x, y, z);
            let ends = [c, d].map(|y| format!("4 16 {a} {y} {e} {b} {y} {e} {b} {y} {f} {a} {y} {f}\n")).concat();
            let fronts = [e, f].map(|z| format!("4 16 {a} {c} {z} {b} {c} {z} {b} {d} {z} {a} {d} {z}\n")).concat();
            ends + &fronts + &[a, b].map(|x| format!("4 16 {x} {c} {e} {x} {c} {f} {x} {d} {f} {x} {d} {e}\n")).concat()
        };
        let joint = |sub: i16, x: f32, axis: f32| {
            let mut b = [6, sub].map(i16::to_le_bytes).concat();
            for v in [0.0, 1.0, 0.0, -axis, 0.0, 0.0, 0.0, 0.0, 1.0, x, 10.0, 0.0f32] {
                b.extend(v.to_le_bytes());
            }
            b.extend([0; 17]);
            b
        };
        ed.lib.put_virtual("trunk.dat", format!("0 trunk\n{}", slab([-20, 20], [0, 40], [-10, 10])).into_bytes());
        ed.lib.put_virtual("connectivity/trunk.conn", [joint(10, 20.0, -1.0), joint(10, -20.0, 1.0)].concat());
        // Drawn for the shoulder at -20: it reaches further out from there.
        ed.lib.put_virtual("limb.dat", format!("0 limb\n{}", slab([-15, 0], [5, 45], [-6, 6])).into_bytes());
        ed.lib.put_virtual("connectivity/limb.conn", joint(11, 0.0, 1.0));
        for side in [-20.0, 20.0f32] {
            ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
            let onto = ed.add_part("trunk.dat", Mat4::IDENTITY, 15);
            let line = ed.add_part("limb.dat", Mat4::from_translation(Vec3::Z * 90.0), 15);
            let at = |ed: &mut crate::editor::Editor, line: usize, x: f32| {
                let i = ed.instances.iter().find(|i| i.line == line).unwrap().clone();
                *crate::ldraw::world_conns(&mut ed.lib, &i).iter().find(|c| matches!(c.kind, ConnKind::Joint(6, _)) && (c.pos.x - x).abs() < 1.0).unwrap()
            };
            let (from, to) = (at(&mut ed, line, 0.0), at(&mut ed, onto, side));
            assert!(ed.join_connectors((line, from), (onto, to)));
            let m = ed.doc.part(line).unwrap().m;
            let hand = m.transform_point3(Vec3::new(-15.0, 45.0, 0.0));
            assert!(hand.x * side.signum() > 34.0 && (hand.y - 45.0).abs() < 0.1, "at {side}: the hand is at {hand}");
        }
    }

    /// A head goes down onto the shoulders, dragged or connected, although the neck ends in a stud higher up.
    /// A brick goes onto that stud.
    #[test]
    fn a_head_goes_down_on_its_neck() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        // Studio's records: a post or a hole with its length, and a grid of one stud or one opening.
        let record = |t: i16, sub: i16, at: [f32; 3], rest: Vec<u8>| {
            let mut b = [t, sub].map(i16::to_le_bytes).concat();
            for v in [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0f32].into_iter().chain(at) {
                b.extend(v.to_le_bytes());
            }
            b.extend(rest);
            b
        };
        let round = |sub: i16, y: f32, closed: u8, long: f32| record(0, sub, [0.0, y, 0.0], [vec![0, closed], long.to_le_bytes().to_vec(), vec![0, 0]].concat());
        let grid = |t: i16, y: f32| record(t, 0, [0.0, y, 0.0], [0i16, 0, 10, 4].map(i16::to_le_bytes).concat());
        let body = |name: &str| format!("0 {name}\n4 16 -9 0 -9 9 0 -9 9 0 9 -9 0 9\n").into_bytes();
        for (file, name, conns) in [
            ("body", "Minifig Torso", [grid(3, -8.0), round(11, 0.0, 0, 12.0)].concat()),
            ("head", "Minifig Head", [grid(2, 24.0), round(10, 24.0, 1, 20.0)].concat()),
            ("brick", "Brick 1 x 1 Round", [grid(2, 24.0), round(10, 24.0, 1, 20.0)].concat()),
        ] {
            ed.lib.put_virtual(&format!("{file}.dat"), body(name));
            ed.lib.put_virtual(&format!("connectivity/{file}.conn"), conns);
        }
        for (part, y) in [("head.dat", -24.0), ("brick.dat", -32.0)] {
            ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
            let torso = ed.add_part("body.dat", Mat4::IDENTITY, 15);
            let spot = Vec3::Y * -8.0;
            (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (spot, 0.6, 0.5);
            let at = ed.to_screen(spot).unwrap().0;
            assert_eq!(ed.snap(part, Mat4::IDENTITY, at, None, &[]).unwrap().w_axis.y, y, "{part} dragged");
            let line = ed.add_part(part, Mat4::from_translation(Vec3::X * 90.0), 15);
            let stud = Conn { kind: ConnKind::Stud, pos: spot, axis: Vec3::NEG_Y, lo: 0.0, hi: 0.0 };
            let below = Conn { kind: ConnKind::AntiStud, pos: Vec3::new(90.0, 24.0, 0.0), axis: Vec3::Y, lo: 0.0, hi: 0.0 };
            assert!(ed.join_connectors((line, below), (torso, stud)));
            assert_eq!(ed.doc.part(line).unwrap().m.w_axis.y, y, "{part} connected");
            let all = ed.instances.clone();
            assert!(crate::ldraw::analyse(&mut ed.lib, &all).is_empty(), "{part} counts as connected");
        }
    }

    /// Connect: a dot of another part that doesn't go with the first pick may lie just over the one
    /// you mean.
    #[test]
    fn a_second_connect_click_takes_the_dot_that_fits() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        for (name, conn) in [("holed", "PinHole"), ("peg", "Pin"), ("other", "AxleHole")] {
            let c = format!("0 {name}\n4 16 -9 -9 0 9 -9 0 9 9 0 -9 9 0\n0 !BC_CONN {conn} 0 0 0 0 0 -1 0 20\n");
            ed.lib.put_virtual(&format!("{name}.dat"), c.into_bytes());
        }
        let line = ed.add_part("holed.dat", Mat4::from_translation(Vec3::X * 80.0), 15);
        ed.add_part("peg.dat", Mat4::IDENTITY, 15);
        ed.add_part("other.dat", Mat4::from_translation(Vec3::X * 2.0), 15);
        (ed.cam.target, ed.cam.yaw, ed.cam.pitch) = (Vec3::X * 40.0, std::f32::consts::PI, 0.4);
        // Its mark on the side of the pin's tip.
        let dot_of = |ed: &mut crate::editor::Editor, name: &str| {
            let line = ed.instances.iter().find(|i| i.name == name).unwrap().line;
            let s = ed.tool_spots().into_iter().find(|s| s.0.line == line && s.0.at.z < -10.0).unwrap().0;
            ed.to_screen(s.at).unwrap().0
        };
        let (first, pin, over) = (dot_of(&mut ed, "holed.dat"), dot_of(&mut ed, "peg.dat"), dot_of(&mut ed, "other.dat"));
        assert!(pin.distance(over) > 1.0 && pin.distance(over) < 12.0, "{pin:?} {over:?}");
        ed.connect_click(first);
        assert!(ed.connect_click(over), "{}", ed.status);
        assert!(ed.doc.part(line).unwrap().m.w_axis.truncate().length() < 21.0, "on the pin, not at {}", ed.doc.part(line).unwrap().m.w_axis);
    }
}

/// How much of a circle each rotate arc covers (radians).
const RING_SPAN: f32 = 1.3;


#[cfg(test)]
mod plug_tests {
    use super::*;

    /// An engine stands on its mount: it got there neither by dragging (its socket is underneath, and
    /// from above the mount fell beside it) nor with Connect (the mark can't be seen). The mount has
    /// pin holes too, whose marks are the ones that get clicked. One that sits the wrong way round
    /// goes right with the same two clicks.
    #[test]
    fn a_mount_goes_under_an_engine_that_stands_on_the_ground() {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.view_rect = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1200.0, 800.0));
        let block = |name: &str, x: f32, top: f32, low: f32, z: f32, more: &str| {
            let sides: String = [[-x, -z, x, -z], [x, -z, x, z], [x, z, -x, z], [-x, z, -x, -z]].iter().map(|[a, b, c, d]| format!("4 16 {a} {top} {b} {c} {top} {d} {c} {low} {d} {a} {low} {b}\n")).collect();
            format!("0 {name}\n{sides}4 16 {0} {top} {1} {x} {top} {1} {x} {top} {z} {0} {top} {z}\n4 16 {0} {low} {1} {x} {low} {1} {x} {low} {z} {0} {low} {z}\n{more}", -x, -z).into_bytes()
        };
        ed.lib.put_virtual("engine.dat", block("Test Block Engine", 50.0, -150.0, 36.0, 80.0, ""));
        ed.lib.put_virtual("mount.dat", block("Test Cradle Mount", 90.0, 0.0, 20.0, 90.0, "0 !BC_CONN PinHole 80 10 -40 1 0 0 -10 10\n0 !BC_CONN PinHole 80 10 0 1 0 0 -10 10\n0 !BC_CONN PinHole -80 10 0 1 0 0 -10 10\n"));
        let mut joined = [0; 4];
        let right = |m: Mat4| m.w_axis.truncate().distance(Vec3::Y * 30.0) < 0.1 && m.y_axis.y > 0.99 && m.z_axis.z > 0.99;
        for (yaw, pitch) in [(0.6, 0.5), (2.2, 0.5), (4.0, 0.9), (0.6, -0.4), (1.57, 0.1)] {
            ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
            let engine = ed.add_part("engine.dat", Mat4::IDENTITY, 4);
            ed.cam.target = Vec3::Y * -60.0;
            (ed.cam.yaw, ed.cam.pitch, ed.cam.dist) = (yaw, pitch, 1200.0);
            // Pointing at the engine, not at the spot under it.
            let at = ed.to_screen(Vec3::Y * -60.0).unwrap().0;
            for quarter in [0.0, 1.0, 2.0] {
                let m = ed.snap("mount.dat", Mat4::from_rotation_y(quarter * std::f32::consts::FRAC_PI_2), at, None, &[]).unwrap();
                assert!(right(m), "dragged from {yaw} {pitch}, quarter {quarter}: {m}");
            }
            // Upside down where it is joined, and lying beside.
            let over = Mat4::from_translation(Vec3::Y * 44.0) * Mat4::from_rotation_x(std::f32::consts::PI);
            for (n, (how, there)) in [("over", over), ("beside", Mat4::from_translation(Vec3::new(300.0, 16.0, 40.0)) * Mat4::from_rotation_y(1.0))].into_iter().enumerate() {
                for hole in [false, true] {
                    ed.tools.tool = Tool::Connect;
                    let mount = ed.add_part("mount.dat", there, 72);
                    // On a pin hole's mark, or on the bare part.
                    let spot = there.transform_point3(if hole { Vec3::new(90.0, 10.0, 0.0) } else { Vec3::new(75.0, 10.0, 88.0) });
                    let p = ed.to_screen(spot).unwrap().0;
                    ed.connect_click(p);
                    if ed.tools.connect_first.is_none_or(|f| f.0 != mount) {
                        // (from there the engine is in front of it)
                        ed.tools.connect_first = None;
                        ed.undo();
                        continue;
                    }
                    assert!(ed.connect_click(at), "{how}, hole {hole}, from {yaw} {pitch}: {}", ed.status);
                    assert!(right(ed.doc.part(mount).unwrap().m), "{how}, hole {hole}: {}", ed.doc.part(mount).unwrap().m);
                    assert_eq!(ed.doc.part(engine).unwrap().m, Mat4::IDENTITY);
                    joined[n * 2 + usize::from(hole)] += 1;
                    ed.undo();
                    ed.undo();
                }
            }
        }
        assert!(joined.iter().all(|n| *n > 0), "each way was tried: {joined:?}");
        eprintln!("tried {joined:?}");
    }
}
