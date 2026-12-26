//! Help > Start Tutorial: a guided build of a small snail, stage by stage, each stage checked
//! before the next.
//!
//! Stage 1 is the start dialog, 2..=18 are missions, 19 is the finish dialog. Every mission
//! from 6 on starts from a fixed scene, so Prev/Next can jump anywhere. The model that was open
//! is put aside while the tutorial runs and comes back, unchanged, when it ends.

use crate::editor::Editor;
use crate::ldraw::Document;
use glam::{EulerRot, Mat4, Quat, Vec3};

pub const FIRST_MISSION: usize = 2;
pub const LAST_MISSION: usize = 18;
pub const FINISH: usize = 19;

pub struct Stage {
    pub progress: f32,
    pub title: &'static str,
    pub text: &'static str,
    /// Done by pressing Next (no check).
    pub manual: bool,
}

const fn s(progress: f32, title: &'static str, text: &'static str, manual: bool) -> Stage {
    Stage { progress, title, text, manual }
}

/// Index = stage number.
pub const STAGES: [Stage; 20] = [
    s(0.0, "", "", true),
    s(0.0, "First steps", "A short tour: get around the 3D view, then put together a little snail.", true),
    s(0.10, "Get closer", "Roll the mouse wheel to move the camera in and out.", false),
    s(0.13, "Look around", "Hold the right mouse button and move the mouse to swing round the model.", false),
    s(0.16, "Slide the view", "Hold the middle mouse button (the wheel) and move the mouse to slide the view sideways.", false),
    s(0.20, "Your first build", "Now the snail itself, one part at a time.", true),
    s(0.25, "Pick a part", "Click the 1 x 2 brick so it lights up.", false),
    s(0.30, "Turn it", "Press R to give the 1 x 2 brick a quarter turn (Shift+R turns it back).", false),
    s(0.35, "Put it down", "Drag the 1 x 2 brick onto the centre of the 2 x 3 plate, lying across it.", false),
    s(0.40, "The body", "Add the inverted 45 2 x 2 slope behind the brick and both 1 x 3 slopes in front of it.", false),
    s(0.45, "The head and shell", "Stack the other 1 x 2 brick and the 33 3 x 2 slope on top.", false),
    s(0.51, "Find parts", "In the parts search box, type: antenna small", false),
    s(0.53, "From the palette", "Drag two lever bases and two levers out of the palette to give the snail its feelers.", false),
    s(0.60, "Several at once", "Keep Ctrl held and click all four feeler parts.", false),
    s(0.70, "Paint them", "With the feelers picked, click Black in the colour palette.", false),
    s(0.75, "A red shell", "Make the shell Red.", false),
    s(0.80, "Tilt a feeler", "Pick one feeler and lean it over with the Hinge tool.", false),
    s(0.90, "Well done!", "Your snail is finished.", true),
    s(0.95, "Keep it", "File > Save stores it; File > Export As makes copies for other programs.", true),
    s(1.0, "That's all", "The tour is over and your own model is back.", true),
];

/// The model that was open, put aside while the tutorial runs.
struct Saved {
    doc: Document,
    path: Option<std::path::PathBuf>,
    io: Option<crate::iofile::IoFile>,
    title: String,
    dirty: bool,
    undo: Vec<Document>,
    redo: Vec<Document>,
    model: usize,
    step: usize,
    cam: crate::render::Camera,
    ins: crate::ins::Ins,
    refimgs: crate::refimg::RefImages,
}

#[derive(Default)]
pub struct Tutorial {
    /// 0 = not running.
    pub stage: usize,
    /// The current mission's check passed.
    pub passed: bool,
    /// Ran to the end at least once .
    pub completed: bool,
    cam0: Option<crate::render::Camera>,
    rot0: Option<Mat4>,
    saved: Option<Saved>,
}

impl Tutorial {
    pub fn running(&self) -> bool {
        self.stage != 0
    }
}

// ---- Scenes (LDraw coordinates, -Y up), one for each stage.

const BRICK: &str = "3004.dat";
const PLATE: &str = "3021.dat";
const INV45: &str = "3660.dat";
const SLOPE13: &str = "4286.dat";
const SLOPE33: &str = "3298.dat";
const LEVER_BASE: &str = "4592.dat";
const LEVER: &str = "4593.dat";

/// A part placed at `p`, turned by Euler angles `e` in degrees (applied Z, X, then Y); the LDraw
/// matrix is the transpose of that rotation.
fn trs(p: [f32; 3], e: [f32; 3]) -> Mat4 {
    let q = Quat::from_euler(EulerRot::YXZ, e[1].to_radians(), e[0].to_radians(), e[2].to_radians());
    Mat4::from_rotation_translation(q.inverse(), Vec3::from(p))
}

/// The rotation of an LDraw matrix, transposed back (the way the checks read directions).
fn studio_rot(m: &Mat4) -> glam::Mat3 {
    glam::Mat3::from_mat4(*m).transpose()
}

type Piece = (&'static str, u32, [f32; 3], [f32; 3]);

/// The snail's body as it stands once stage 9 is done.
const BODY: [Piece; 5] = [
    (BRICK, 15, [-50.0, -32.0, 0.0], [0.0, 90.0, 0.0]),
    (PLATE, 15, [-50.0, -8.0, 0.0], [0.0, 0.0, 0.0]),
    (INV45, 15, [-70.0, -32.0, 0.0], [0.0, -90.0, 0.0]),
    (SLOPE13, 15, [-30.0, -32.0, -10.0], [0.0, 90.0, 0.0]),
    (SLOPE13, 15, [-30.0, -32.0, 10.0], [0.0, 90.0, 0.0]),
];

fn scene(stage: usize) -> Vec<Piece> {
    let head = |shell: u32| [(BRICK, 15, [-90.0, -56.0, 0.0], [0.0, 90.0, 0.0]), (SLOPE33, shell, [-30.0, -56.0, 0.0], [0.0, -90.0, 0.0])];
    let feelers = |c: u32, tilt: f32| {
        [
            (LEVER_BASE, c, [-90.0, -64.0, -10.0], [0.0; 3]),
            (LEVER_BASE, c, [-90.0, -64.0, 10.0], [0.0; 3]),
            (LEVER, c, [-90.0, -66.0, -10.0], [0.0; 3]),
            (LEVER, c, [-90.0, -66.0, 10.0], [tilt, 0.0, 0.0]),
        ]
    };
    let mut v: Vec<Piece> = Vec::new();
    match stage {
        6 | 7 => v.push((BRICK, 15, [0.0, -24.0, 10.0], [0.0; 3])),
        8 => v.extend([(BRICK, 15, [10.0, -24.0, 0.0], [0.0, 90.0, 0.0]), (PLATE, 15, [-50.0, -8.0, 0.0], [0.0; 3])]),
        9 => v.extend([
            BODY[0],
            BODY[1],
            (INV45, 15, [-120.0, -24.0, 0.0], [0.0; 3]),
            (SLOPE13, 15, [20.0, -24.0, 0.0], [0.0, 90.0, 0.0]),
            (SLOPE13, 15, [20.0, -24.0, 30.0], [0.0, 90.0, -10.0]),
        ]),
        10 => {
            v.extend(BODY);
            v.extend([(BRICK, 15, [10.0, -24.0, -50.0], [0.0; 3]), (SLOPE33, 15, [80.0, -24.0, 20.0], [0.0; 3])]);
        }
        11 | 12 => {
            v.extend(BODY);
            v.extend(head(15));
        }
        13 | 14 => {
            v.extend(BODY);
            v.extend(head(15));
            v.extend(feelers(15, 0.0));
        }
        15 => {
            v.extend(BODY);
            v.extend(head(15));
            v.extend(feelers(0, 0.0));
        }
        16 => {
            v.extend(BODY);
            v.extend(head(4));
            v.extend(feelers(0, 0.0));
        }
        17 | 18 => {
            v.extend(BODY);
            v.extend(head(4));
            v.extend(feelers(0, -20.0));
        }
        _ => {}
    }
    v
}

// ---- Checks (positions to 0.001 LDU, directions to 0.001).

const TOL: f32 = 0.01;
/// How far a tilted lever's origin may move in the hinge mission (LDU).
const LEVER_SWING: f32 = 12.0;

#[derive(Clone, Copy)]
struct P {
    line: usize,
    m: Mat4,
    color: u32,
}

impl P {
    fn pos(&self) -> Vec3 {
        self.m.w_axis.truncate()
    }
    // Directions in the checks' frame.
    fn up(&self) -> Vec3 {
        studio_rot(&self.m) * Vec3::Y
    }
    fn fwd(&self) -> Vec3 {
        studio_rot(&self.m) * Vec3::Z
    }
    fn right(&self) -> Vec3 {
        studio_rot(&self.m) * Vec3::X
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.001 + 1e-4 * b.abs()
}
fn at(a: Vec3, b: Vec3) -> bool {
    (a - b).abs().max_element() <= TOL
}
fn upright(p: &P) -> bool {
    near(p.up().dot(Vec3::Y), 1.0)
}

/// Brick on the middle of the plate, turned across it (fwd along the plate's right).
fn on_plate(b: &P, plate: &P) -> bool {
    at(b.pos(), plate.pos() + Vec3::new(0.0, -24.0, 0.0)) && upright(b) && near(b.up().dot(plate.up()), 1.0) && near(b.fwd().dot(plate.right()), 1.0)
}

/// Stage 9: inverted 45 behind the brick, the two 1x3 slopes in front of it.
fn body_done(b: &P, plate: &P, inv: &P, s1: &P, s2: &P) -> bool {
    let slope_ok = |s: &P| at(s.pos() + Vec3::new(-20.0, 0.0, 10.0), b.pos()) || at(s.pos() + Vec3::new(-20.0, 0.0, -10.0), b.pos());
    on_plate(b, plate)
        && at(inv.pos() + Vec3::new(20.0, 0.0, 0.0), b.pos())
        && near((s1.pos().z - s2.pos().z).abs(), 20.0)
        && slope_ok(s1)
        && slope_ok(s2)
        && upright(inv)
        && upright(s1)
        && upright(s2)
        && near(b.fwd().dot(inv.fwd()), -1.0)
        && near(b.fwd().dot(s1.fwd()), 1.0)
        && near(b.fwd().dot(s2.fwd()), 1.0)
}

/// The scene's parts by role; None when a part is missing.
struct Snail {
    base: P,
    top: Option<P>,
    plate: P,
    inv: P,
    shell: Option<P>,
    bases: Vec<P>,
    levers: Vec<P>,
}

impl Editor {
    fn parts_named(&self, name: &str) -> Vec<P> {
        self.instances.iter().filter(|i| i.name.eq_ignore_ascii_case(name)).map(|i| P { line: i.line, m: i.m, color: i.color }).collect()
    }

    /// Finds the body (stage 9 rule) with either 1x2 brick as the one on the plate.
    fn snail(&self) -> Option<Snail> {
        let bricks = self.parts_named(BRICK);
        let plate = *self.parts_named(PLATE).first()?;
        let inv = *self.parts_named(INV45).first()?;
        let slopes = self.parts_named(SLOPE13);
        let (s1, s2) = (*slopes.first()?, *slopes.get(1)?);
        let (k, base) = bricks.iter().enumerate().find(|(_, b)| body_done(b, &plate, &inv, &s1, &s2)).map(|(k, b)| (k, *b))?;
        let top = bricks.iter().enumerate().find(|(j, _)| *j != k).map(|(_, b)| *b);
        let by_z = |n: &str| {
            let mut v = self.parts_named(n);
            v.sort_by(|a, b| a.pos().z.total_cmp(&b.pos().z));
            v
        };
        Some(Snail { base, top, plate, inv, shell: self.parts_named(SLOPE33).first().copied(), bases: by_z(LEVER_BASE), levers: by_z(LEVER) })
    }

    /// Stage 10: second brick on the inverted 45, the 33 slope on the 1x3 slopes.
    fn head_done(&self) -> Option<Snail> {
        let s = self.snail()?;
        let (top, shell) = (s.top?, s.shell?);
        let ok = at(top.pos() + Vec3::new(20.0, 24.0, 0.0), s.inv.pos())
            && at(shell.pos() + Vec3::new(-40.0, 24.0, 0.0), s.inv.pos())
            && upright(&top)
            && upright(&shell)
            && near(top.fwd().dot(s.base.fwd()).abs(), 1.0)
            && near(shell.fwd().dot(s.inv.fwd()), 1.0);
        ok.then_some(s)
    }

    /// Stage 12: lever bases and levers on the top brick, one pair on each side. `lever_tol`:
    /// how far a lever's origin may be from its seat (exact, except after the hinge mission).
    fn feelers_done(&self, lever_tol: f32) -> Option<Snail> {
        let s = self.head_done()?;
        if s.bases.len() != 2 || s.levers.len() != 2 {
            return None;
        }
        let b = s.base.pos();
        let lever_at = |l: &P, dz: f32| (l.pos() + Vec3::new(40.0, 34.0, dz) - b).abs().max_element() <= lever_tol.max(TOL);
        let ok = at(s.bases[0].pos() + Vec3::new(40.0, 32.0, 10.0), b)
            && at(s.bases[1].pos() + Vec3::new(40.0, 32.0, -10.0), b)
            && lever_at(&s.levers[0], 10.0)
            && lever_at(&s.levers[1], -10.0);
        ok.then_some(s)
    }

    fn black_feelers(&self, lever_tol: f32) -> Option<Snail> {
        let s = self.feelers_done(lever_tol)?;
        s.bases.iter().chain(&s.levers).all(|p| p.color == 0).then_some(s)
    }

    /// Whether the current mission is done. `search` is the palette's search text.
    pub fn tutorial_check(&self, search: &str) -> bool {
        let t = &self.tutorial;
        let cam = &self.cam;
        match t.stage {
            2 => t.cam0.is_some_and(|c| c.dist != cam.dist),
            3 => t.cam0.is_some_and(|c| c.yaw != cam.yaw || c.pitch != cam.pitch),
            4 => t.cam0.is_some_and(|c| c.target != cam.target),
            6 => self.selection.len() == 1,
            7 => {
                let b = self.parts_named(BRICK);
                self.selection.len() == 1 && b.len() == 1 && t.rot0.is_some_and(|r| (r.x_axis - b[0].m.x_axis).length() > 1e-3 || (r.z_axis - b[0].m.z_axis).length() > 1e-3)
            }
            8 => matches!((self.parts_named(BRICK).first(), self.parts_named(PLATE).first()), (Some(b), Some(p)) if on_plate(b, p)),
            9 => self.snail().is_some(),
            10 => self.head_done().is_some(),
            11 => search.trim().eq_ignore_ascii_case("antenna small"),
            12 => self.feelers_done(0.0).is_some(),
            13 => self.feelers_done(0.0).is_some_and(|s| self.selection.len() == 4 && s.bases.iter().chain(&s.levers).all(|p| self.selection.contains(&p.line))),
            14 => self.black_feelers(0.0).is_some(),
            15 => self.black_feelers(0.0).is_some_and(|s| s.shell.is_some_and(|p| p.color == 4)),
            // The original turns a lever about its ball, so the lever's origin stays put.
            // BrickCraft's Hinge tool does the same with pivot Joint (the bump5000 hinge point);
            // with pivot Selection centre, or a library without that joint, it turns about the
            // lever's centre, which moves the origin a few LDU: allowed here.
            16 => self.black_feelers(LEVER_SWING).is_some_and(|s| s.shell.is_some_and(|p| p.color == 4) && s.levers.iter().any(|l| !near(l.up().dot(s.plate.up()), 1.0))),
            _ => false,
        }
    }

    /// Help > Start Tutorial: puts the open model aside and shows the start dialog.
    pub fn tutorial_start(&mut self) {
        if self.tutorial.saved.is_none() {
            let saved = Saved {
                doc: std::mem::replace(&mut self.doc, Document::new_empty("Tutorial")),
                path: self.path.take(),
                io: self.io.take(),
                title: std::mem::take(&mut self.title),
                dirty: self.dirty,
                undo: std::mem::take(&mut self.undo),
                redo: std::mem::take(&mut self.redo),
                model: self.model,
                step: self.step,
                cam: self.cam,
                ins: std::mem::take(&mut self.ins),
                refimgs: std::mem::take(&mut self.refimgs),
            };
            self.tutorial.saved = Some(saved);
        }
        self.set_doc(Document::new_empty("Tutorial"), None, None, "Tutorial".into());
        self.tutorial_go(1);
    }

    /// Goes to a stage (1..=19) and builds its scene. Past the last stage ends the tutorial.
    pub fn tutorial_go(&mut self, stage: usize) {
        if stage == 0 || stage > FINISH {
            self.tutorial_finish();
            return;
        }
        if !self.tutorial.running() && self.tutorial.saved.is_none() {
            self.tutorial_start();
        }
        self.tutorial.stage = stage;
        self.tutorial.passed = false;
        if stage >= FIRST_MISSION && stage <= LAST_MISSION {
            let mut doc = Document::new_empty("Tutorial");
            let sm = doc.submodels()[0].clone();
            for (name, color, p, e) in scene(stage) {
                doc.insert_part(&sm, 0, crate::ldraw::PartLine { color, m: trs(p, e), name: name.to_string(), orig: None, hidden: false, glow: None, glue: None, play: None });
            }
            let cam = self.cam;
            self.set_doc(doc, None, None, "Tutorial".into());
            // Camera missions start from where the camera already is.
            if stage <= 5 {
                self.cam = cam;
            }
            if stage == 7 {
                self.selection = self.parts_named(BRICK).iter().map(|p| p.line).collect();
            }
        }
        if stage == 17 {
            self.tutorial.completed = true;
        }
        self.tutorial.cam0 = Some(self.cam);
        self.tutorial.rot0 = self.parts_named(BRICK).first().map(|p| p.m);
        self.dirty = false;
    }

    pub fn tutorial_next(&mut self) {
        self.tutorial_go(self.tutorial.stage + 1);
    }

    pub fn tutorial_prev(&mut self) {
        self.tutorial_go(self.tutorial.stage.saturating_sub(1).max(1));
    }

    /// Ends the tutorial and brings back the model that was open, as it was.
    pub fn tutorial_finish(&mut self) {
        self.tutorial.stage = 0;
        self.tutorial.passed = false;
        if let Some(s) = self.tutorial.saved.take() {
            self.set_doc(s.doc, s.path, s.io, s.title);
            self.ins = s.ins;
            self.refimgs = s.refimgs;
            self.dirty = s.dirty;
            self.undo = s.undo;
            self.redo = s.redo;
            self.model = s.model;
            self.refresh();
            self.step = s.step.min(self.step_count().saturating_sub(1));
            self.cam = s.cam;
        }
    }

    /// Per frame: runs the current mission's check and remembers when it passed.
    pub fn tutorial_poll(&mut self, search: &str) -> bool {
        if self.tutorial.running() && !self.tutorial.passed && !STAGES[self.tutorial.stage].manual && self.tutorial_check(search) {
            self.tutorial.passed = true;
        }
        self.tutorial.passed
    }

    /// Selftest/MCP: the parts of the finished snail (stage 16's goal), to compare scenes with.
    #[allow(dead_code)]
    pub fn tutorial_snail() -> Vec<(&'static str, u32, Mat4)> {
        scene(16).into_iter().map(|(n, c, p, e)| (n, c, trs(p, e))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The finished snail meets every rule up to the hinge, and each stage's own start does not.
    #[test]
    fn scenes_follow_the_rules() {
        let pieces = |st: usize| -> Vec<P> { scene(st).iter().enumerate().map(|(k, (_, c, p, e))| P { line: k, m: trs(*p, *e), color: *c }).collect() };
        let snail = pieces(16);
        assert!(on_plate(&snail[0], &snail[1]));
        assert!(body_done(&snail[0], &snail[1], &snail[2], &snail[3], &snail[4]));
        let start8 = pieces(8);
        assert!(!on_plate(&start8[0], &start8[1]));
        let start9 = pieces(9);
        assert!(on_plate(&start9[0], &start9[1]) && !body_done(&start9[0], &start9[1], &start9[2], &start9[3], &start9[4]));
        // Stage 17's tilted lever is no longer upright: the hinge rule passes.
        let done = pieces(17);
        assert_eq!(done.len(), 11);
        assert!(!near(done[10].up().dot(done[1].up()), 1.0) && near(done[9].up().dot(done[1].up()), 1.0));
    }
}
