//! The places where parts connect, as the Connect and Flexible tools show them: one for each open end
//! of a hole, each tip of a pin or axle, each stud... Every snap type has its own shape and colour.
//! What fits together shares them: filled on the side that goes in, hollow on the side that takes it.

use crate::ldraw::{closed_end, placed, whole, Conn, ConnKind, Instance, Library, PartGeom};
use crate::meshsimplify::ray_tri;
use crate::tools::Tool;
use eframe::egui::{epaint::PathShape, Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2 as EVec2};
use glam::{IVec3, Vec2, Vec3};
use std::collections::{HashMap, HashSet};
use std::f32::consts::TAU;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub struct Spot {
    /// The part's line, and its place among the parts these were made for (a submodel's share a line).
    pub line: usize,
    pub part: usize,
    /// The connection from this place: the axis of a hole or clip leads in, that of a tip out.
    pub conn: Conn,
    /// Where its mark is drawn and clicked, and the way that side of the part faces (zero: no way).
    pub at: Vec3,
    pub out: Vec3,
    /// Something sits there already.
    pub used: bool,
}

/// How far (LDU) from a place something may lie and still be the thing that sits there.
const REACH: f32 = 2.5;

/// Faint marks only show this near the mouse (pixels), or a big model would be full of them.
const NEAR_MOUSE: f32 = 90.0;

/// The places of one part, in its own frame.
pub fn of_part(g: &PartGeom) -> Vec<Spot> {
    let mut out: Vec<Spot> = Vec::new();
    // A hole listed in pieces gives the same ends again for each, and a slot (32009) is a row of holes that
    // lie half over each other.
    let mut add = |conn: Conn, at: Vec3, way: Vec3| {
        let apart = if conn.kind == ConnKind::PinHole { 8.0 } else { 0.6 };
        if !out.iter().any(|s| s.conn.kind == conn.kind && s.at.distance(at) < apart && s.out.distance(way) < 1.0) {
            out.push(Spot { line: 0, part: 0, conn, at, out: way, used: false });
        }
    };
    let body = g.body();
    for c in &g.conns {
        // Round the rim or the tyre: in the middle lies the mark of the axle's hole.
        if c.kind.rolls() {
            let (u, v) = c.axis.any_orthonormal_pair();
            for d in [u, v, -u, -v] {
                add(*c, c.pos + d * ((body.max - body.min).dot(d.abs()) / 2.0), d);
            }
            continue;
        }
        if !c.kind.axial() {
            // A pin's tip is listed as a stud too, and a hole's mouth as an anti-stud.
            if !g.conns.iter().any(|k| k.holds(c)) {
                let top = if c.kind == ConnKind::Stud { c.axis * 4.0 } else { Vec3::ZERO };
                add(*c, crate::flex::dot(c) + top, c.axis);
            }
            continue;
        }
        let w = whole(&g.conns, c);
        let len = w.hi - w.lo;
        let ends = [(w.pos + w.axis * w.lo, -w.axis), (w.pos + w.axis * w.hi, w.axis)];
        // Where a hole of another kind goes on, or a shaft does, there is no end.
        let goes_on = |(p, d): (Vec3, Vec3)| g.conns.iter().any(|k| k.kind != c.kind && k.kind.axial() && k.kind.male() == c.kind.male() && k.covers(p + d * 2.0, d));
        let open = match c.kind {
            ConnKind::Pin => [false, true],
            ConnKind::Clip => [true, true],
            ConnKind::PinHole | ConnKind::AxleHole => {
                let into = closed_end(g, &w).map(|e| e.0);
                ends.map(|e| into.is_none_or(|i| i.dot(e.1) < 0.0) && !goes_on(e))
            }
            // A handle's bar runs on into the part: there it has no tip.
            _ => ends.map(|(p, d)| (body.min * d).max(body.max * d).element_sum() < p.dot(d) + 1.0 && !goes_on((p, d))),
        };
        for ((p, d), _) in ends.into_iter().zip(open).filter(|e| e.1) {
            let conn = match c.kind {
                ConnKind::Pin => w,
                k if k.male() => Conn { pos: p, axis: d, lo: -len, hi: 0.0, ..w },
                _ => Conn { pos: p, axis: -d, lo: 0.0, hi: len, ..w },
            };
            add(conn, p, d);
        }
        if open == [false, false] {
            let mid = (ends[0].0 + ends[1].0) / 2.0;
            add(Conn { pos: mid, lo: -len / 2.0, hi: len / 2.0, ..w }, mid, Vec3::ZERO);
        }
    }
    out
}

/// The open ends of a part's pin holes as places for a stud, where its file lists none.
pub fn mouths(g: &PartGeom) -> &[Conn] {
    g.mouths.get_or_init(|| {
        if !g.conns.iter().any(|c| c.kind == ConnKind::PinHole) {
            return Vec::new();
        }
        let ends = g.spots.get_or_init(|| of_part(g)).iter().filter(|s| s.conn.kind == ConnKind::PinHole && s.out != Vec3::ZERO);
        ends.filter(|s| !listed(g, s)).filter_map(|s| mouth(g, s)).map(|(pos, axis)| Conn { kind: ConnKind::AntiStud, pos, axis, lo: 0.0, hi: 0.0 }).collect()
    })
}

/// Whether the part's file has a place for a stud at this end of a pin hole.
fn listed(g: &PartGeom, s: &Spot) -> bool {
    g.conns.iter().any(|c| c.kind == ConnKind::AntiStud && c.axis.dot(s.out) > 0.9 && c.pos.distance(s.at) < 2.6)
}

/// Where a stud goes in at this end of a pin hole, and which way the end faces. Not into a hollow stud's narrow
/// hole, nor deep in the part (a wheel's hub), where the brick below the stud doesn't get.
fn mouth(g: &PartGeom, s: &Spot) -> Option<(Vec3, Vec3)> {
    let (u, v) = s.out.any_orthonormal_pair();
    // The faces round the end, seen from it.
    let round = |t: &[Vec3; 3]| [(u, -9.0, 9.0), (v, -9.0, 9.0), (s.out, -3.0, 8.0)].iter().all(|(d, lo, hi)| t.iter().any(|p| p.dot(*d) > *lo) && t.iter().any(|p| p.dot(*d) < *hi));
    let faces: Vec<[Vec3; 3]> = g.tris.iter().map(|(t, _)| t.map(|p| p - s.at)).filter(round).collect();
    // How far each line of a ring gets that starts 2.5 in front of the end.
    let ring = |r: f32, d: Vec3| {
        let from = (0..16).map(move |k| Vec2::from_angle(k as f32 * TAU / 16.0 + 0.1) * r).map(|p| s.out * 2.5 + u * p.x + v * p.y);
        from.map(|o| faces.iter().filter_map(|t| ray_tri(o, d, t)).fold(f32::MAX, f32::min)).collect::<Vec<_>>()
    };
    if ring(5.0, -s.out).iter().filter(|d| **d < 5.0).count() > 4 || ring(9.0, s.out).iter().filter(|d| **d < 5.5).count() >= 8 {
        return None;
    }
    // The hole may be listed without its rim: the stud's brick lies on the face round it.
    let mut face = ring(8.7, -s.out);
    face.sort_by(f32::total_cmp);
    let rim = 2.5 - face[8];
    Some((s.at + s.out * if rim > 0.3 { rim } else { 0.0 }, s.out))
}

/// Pins and axles, and the holes for them.
pub fn on_shaft(k: ConnKind) -> bool {
    matches!(k, ConnKind::Pin | ConnKind::Axle | ConnKind::PinHole | ConnKind::AxleHole)
}

/// Whether a part is built on studs, so that it doesn't turn by itself to go on a pin: it has studs on it
/// and places for them below, or many of one kind. A pin's tip and the ends of its holes don't count, and
/// one or two places more are found in the middle of many a gear, bush and wheel and in a beam's slot.
pub fn stays_upright(conns: &[Conn]) -> bool {
    let shafts: Vec<&Conn> = conns.iter().filter(|c| on_shaft(c.kind)).collect();
    let on = |c: &Conn, pin: bool| {
        shafts.iter().any(|s| {
            let off = c.pos - s.pos;
            (s.kind == ConnKind::Pin) == pin && s.axis.dot(c.axis).abs() > 0.99 && (off - s.axis * off.dot(s.axis)).length() < 2.5
        })
    };
    let studs = conns.iter().filter(|c| c.kind == ConnKind::Stud && !on(c, true)).count();
    let below = conns.iter().filter(|c| c.kind == ConnKind::AntiStud && !on(c, false)).count();
    studs > 0 && below > 0 || studs > 4 || below > 2 && below * 4 > shafts.len()
}

/// A placed part's connections and, after those, its mouths.
pub fn with_mouths(lib: &mut Library, i: &Instance) -> Vec<Conn> {
    let g = lib.part(&i.name);
    [placed(&g.conns, &i.m), placed(mouths(&g), &i.m)].concat()
}

/// The places of all parts in `inst`, in the world, and which of them are taken.
pub fn of_model(lib: &mut Library, inst: &[Instance]) -> Vec<Spot> {
    const CELL: f32 = 20.0;
    let cell = |p: Vec3| (p / CELL).floor().as_ivec3();
    let mut near: HashMap<IVec3, Vec<(usize, Conn)>> = HashMap::new();
    let mut found: Vec<Spot> = Vec::new();
    for (n, i) in inst.iter().enumerate() {
        let g = lib.part(&i.name);
        for c in placed(&g.conns, &i.m) {
            let steps = ((c.hi - c.lo) / CELL).ceil().max(0.0) as i32;
            let mut at: Vec<IVec3> = (0..=steps).map(|k| cell(c.pos + c.axis * (c.lo + (c.hi - c.lo) * k as f32 / steps.max(1) as f32))).collect();
            at.dedup();
            for k in at {
                near.entry(k).or_default().push((n, c));
            }
        }
        let turn = |v: Vec3| i.m.transform_vector3(v).normalize_or_zero();
        found.extend(g.spots.get_or_init(|| of_part(&g)).iter().map(|s| {
            let conn = Conn { pos: i.m.transform_point3(s.conn.pos), axis: turn(s.conn.axis), ..s.conn };
            Spot { line: i.line, part: n, conn, at: i.m.transform_point3(s.at), out: turn(s.out), used: false }
        }));
    }
    for s in &mut found {
        let (kind, shaft) = (s.conn.kind, s.conn.kind.axial());
        // A little way into the hole, or down from the tip.
        let p = if shaft { s.at - s.out * 4.0 } else { s.conn.pos };
        let there = |c: &Conn| {
            if shaft && c.kind.axial() {
                kind.mates(c.kind) && c.covers(p, s.conn.axis)
            } else {
                (kind.mates(c.kind) || kind == ConnKind::PinHole && c.kind == ConnKind::Stud) && c.pos.distance(if shaft { s.at } else { p }) < REACH
            }
        };
        let mut around = (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| IVec3::new(x, y, z))));
        s.used = around.any(|d| near.get(&(cell(p) + d)).is_some_and(|v| v.iter().any(|(m, c)| *m != s.part && there(c))));
    }
    found
}

/// Whether the Connect tool can put these two together. A stud also goes into a pin hole.
pub fn fits(a: ConnKind, b: ConnKind) -> bool {
    a.mates(b) || matches!((a, b), (ConnKind::Stud, ConnKind::PinHole) | (ConnKind::PinHole, ConnKind::Stud))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Family {
    Stud,
    Pin,
    Axle,
    Bar,
    Ball,
    Hinge,
    Cable,
    Tyre,
}

/// A connection's family, and whether it is the side that goes in.
fn family(k: ConnKind) -> (Family, bool) {
    match k {
        ConnKind::Stud => (Family::Stud, true),
        ConnKind::AntiStud => (Family::Stud, false),
        ConnKind::Pin => (Family::Pin, true),
        ConnKind::PinHole => (Family::Pin, false),
        ConnKind::Axle => (Family::Axle, true),
        ConnKind::AxleHole => (Family::Axle, false),
        ConnKind::Bar => (Family::Bar, true),
        ConnKind::Clip => (Family::Bar, false),
        ConnKind::Hinge => (Family::Hinge, true),
        ConnKind::Joint(_, side) if k.mark().is_some() => (Family::Cable, side == 0 && k.keyed()),
        // Of Studio's pairs the odd one is the ball, the hand or the tongue.
        ConnKind::Joint(1, side) => (Family::Ball, side % 2 != 0),
        ConnKind::Joint(_, side) => (Family::Hinge, side % 2 != 0),
        ConnKind::Rim(..) => (Family::Tyre, true),
        ConnKind::Tyre(..) => (Family::Tyre, false),
    }
}

fn colour(f: Family) -> Color32 {
    match f {
        Family::Stud => Color32::from_rgb(255, 208, 30),
        Family::Pin => Color32::from_rgb(64, 160, 255),
        Family::Axle => Color32::from_rgb(255, 92, 70),
        Family::Bar => Color32::from_rgb(90, 220, 100),
        Family::Ball => Color32::from_rgb(255, 120, 215),
        Family::Hinge => Color32::from_rgb(176, 136, 255),
        Family::Cable => Color32::from_rgb(60, 225, 215),
        Family::Tyre => Color32::from_rgb(255, 150, 40),
    }
}

/// What a connection is called.
pub fn name(k: ConnKind) -> &'static str {
    match family(k) {
        (Family::Stud, true) => "Stud",
        (Family::Stud, false) => "Anti-stud",
        (Family::Pin, true) => "Pin",
        (Family::Pin, false) => "Pin hole",
        (Family::Axle, true) => "Axle",
        (Family::Axle, false) => "Axle hole",
        (Family::Bar, true) => "Bar",
        (Family::Bar, false) => "Clip",
        (Family::Ball, true) => "Ball",
        (Family::Ball, false) => "Ball socket",
        (Family::Hinge, _) => "Hinge",
        (Family::Cable, true) => "Plug",
        (Family::Cable, false) => "Socket",
        (Family::Tyre, true) => "Rim",
        (Family::Tyre, false) => "Tyre",
    }
}

/// How a mark is drawn: how much larger than usual, and whether only faintly.
#[derive(Clone, Copy)]
pub struct Look {
    pub grow: f32,
    pub faint: bool,
}

/// Draws a connection's mark at `at`, lying on the side of the part that faces `out`. `eye` leads to
/// the camera and `on` says where a point is on screen. Returns the mark's radius there.
pub fn draw(p: &Painter, kind: ConnKind, (at, out, eye): (Vec3, Vec3, Vec3), look: Look, on: &dyn Fn(Vec3) -> Option<Pos2>) -> Option<f32> {
    let (f, goes_in) = family(kind);
    let eye = eye.normalize_or(Vec3::NEG_Y);
    // Balls, plugs and what faces no way stand upright on the screen.
    let upright = matches!(f, Family::Ball | Family::Cable) || out == Vec3::ZERO;
    let facing = out.dot(eye);
    // Seen from the side a flat mark is only a line: it leans towards the camera then.
    let n = if upright {
        eye
    } else if facing.abs() < 0.5 {
        (out - eye * facing).normalize_or_zero() * 0.866 + eye * 0.5
    } else {
        out
    };
    let (u, v) = n.normalize_or(eye).any_orthonormal_pair();
    let o = on(at)?;
    let (mut a, mut b) = (on(at + u)? - o, on(at + v)? - o);
    let px = a.length().max(b.length()).max(1e-3);
    if upright {
        (a, b) = (EVec2::new(px, 0.0), EVec2::new(0.0, px));
    }
    let r = (5.0 * px).clamp(4.5, 11.0) * look.grow * if look.faint { 0.58 } else { 1.0 };
    let at = |x: f32, y: f32| o + (a * x + b * y) * (r / px);
    let fade = if look.faint { 0.36 } else { 1.0 };
    let (col, dark) = (colour(f).gamma_multiply(fade), Color32::from_rgb(12, 14, 20).gamma_multiply(fade));
    let w = (r * 0.36).clamp(1.4, 3.4);
    let turn = |r: f32, t: f32| at(r * t.cos(), r * t.sin());
    let arc = |r: f32, from: f32, to: f32| (0..=20).map(|k| turn(r, from + (to - from) * k as f32 / 20.0)).collect::<Vec<_>>();
    let round = |r: f32| (0..20).map(|k| turn(r, TAU * k as f32 / 20.0)).collect::<Vec<_>>();
    let fill = |pts: Vec<Pos2>, col: Color32| {
        p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
    };
    let line = |pts: Vec<Pos2>, w: f32, closed: bool| {
        for (w, c) in [(w + 2.4, dark), (w, col)] {
            p.add(PathShape { points: pts.clone(), closed, fill: Color32::TRANSPARENT, stroke: Stroke::new(w, c).into() });
        }
    };
    let slab = |x: f32, y: f32| vec![at(-x, -y), at(x, -y), at(x, y), at(-x, y)];
    let edge = 1.5 / r;
    match (f, goes_in) {
        (Family::Stud, true) => {
            fill(round(1.0 + edge), dark);
            fill(round(1.0), col);
            p.add(Shape::closed_line(round(0.55), Stroke::new((w * 0.5).max(1.0), dark)));
        }
        (Family::Stud, false) => line(slab(0.86, 0.86), w, true),
        (Family::Pin, true) => {
            fill(round(1.0 + edge), dark);
            fill(round(1.0), col);
            p.add(Shape::line_segment([at(0.0, -1.0), at(0.0, 1.0)], Stroke::new((w * 0.7).max(1.2), dark)));
        }
        (Family::Pin, false) => line(round(0.9), w, true),
        (Family::Axle, true) => {
            for (g, c) in [(edge, dark), (0.0, col)] {
                fill(slab(1.1 + g, 0.36 + g), c);
                fill(slab(0.36 + g, 1.1 + g), c);
            }
        }
        (Family::Axle, false) => {
            line(round(1.05), w * 0.6, true);
            for (w, c) in [(w * 0.8 + 2.0, dark), (w * 0.8, col)] {
                p.add(Shape::line_segment([at(-0.6, 0.0), at(0.6, 0.0)], Stroke::new(w, c)));
                p.add(Shape::line_segment([at(0.0, -0.6), at(0.0, 0.6)], Stroke::new(w, c)));
            }
        }
        (Family::Bar, true) => {
            fill(round(0.66 + edge), dark);
            fill(round(0.66), col);
        }
        (Family::Bar, false) => line(arc(0.85, TAU * 0.14, TAU * 0.86), w * 1.15, false),
        (Family::Ball, true) => {
            fill(round(0.95 + edge), dark);
            fill(round(0.95), col);
            p.circle_filled(at(-0.3, -0.35), r * 0.24, Color32::WHITE.gamma_multiply(fade));
        }
        (Family::Ball, false) => line(arc(0.9, -TAU * 0.04, TAU * 0.54), w * 1.3, false),
        (Family::Hinge, _) => {
            let tip = [(0.0, -1.15), (1.15, 0.0), (0.0, 1.15), (-1.15, 0.0)];
            if goes_in {
                fill(tip.map(|(x, y)| at(x * (1.0 + edge * 1.3), y * (1.0 + edge * 1.3))).to_vec(), dark);
                fill(tip.map(|(x, y)| at(x, y)).to_vec(), col);
            } else {
                line(tip.map(|(x, y)| at(x * 0.85, y * 0.85)).to_vec(), w * 0.85, true);
            }
        }
        (Family::Cable, true) => {
            for x in [-0.4, 0.4] {
                line(vec![at(x, -0.3), at(x, -1.15)], w * 0.7, false);
            }
            fill(vec![at(-0.95 - edge, -0.4 - edge), at(0.95 + edge, -0.4 - edge), at(0.95 + edge, 0.9 + edge), at(-0.95 - edge, 0.9 + edge)], dark);
            fill(vec![at(-0.95, -0.4), at(0.95, -0.4), at(0.95, 0.9), at(-0.95, 0.9)], col);
        }
        (Family::Tyre, true) => {
            fill(round(0.5 + edge), dark);
            fill(round(0.5), col);
            line(round(1.0), w * 0.5, true);
        }
        (Family::Tyre, false) => line(round(0.85), w * 1.7, true),
        (Family::Cable, false) => {
            line(slab(1.0, 0.8), w * 0.75, true);
            for x in [-0.4, 0.4] {
                p.add(Shape::line_segment([at(x, -0.3), at(x, 0.3)], Stroke::new(w * 0.7, col)));
            }
        }
    }
    Some(r)
}

/// The marks of the snap types among `kinds`, in pairs that go together, down from `at`.
pub fn legend(p: &Painter, at: Pos2, kinds: impl Iterator<Item = ConnKind>, dark: bool) {
    let mut pairs: Vec<(Family, [Option<ConnKind>; 2])> = Vec::new();
    for k in kinds {
        let (f, goes_in) = family(k);
        let n = pairs.iter().position(|x| x.0 == f).unwrap_or_else(|| {
            pairs.push((f, [None; 2]));
            pairs.len() - 1
        });
        pairs[n].1[usize::from(!goes_in)].get_or_insert(k);
    }
    pairs.sort_by_key(|x| x.0 as u8);
    if pairs.is_empty() {
        return;
    }
    let (back, text) = if dark { (Color32::from_rgba_unmultiplied(24, 26, 33, 225), Color32::from_gray(235)) } else { (Color32::from_rgba_unmultiplied(250, 251, 253, 235), Color32::from_gray(30)) };
    let rows: Vec<_> = pairs
        .iter()
        .map(|(_, k)| {
            let mut both: Vec<String> = k.iter().flatten().map(|k| crate::i18n::t(name(*k)).to_string()).collect();
            both.dedup();
            p.layout_no_wrap(both.join("  +  "), FontId::proportional(13.0), text)
        })
        .collect();
    let wide = rows.iter().map(|r| r.size().x).fold(0.0, f32::max);
    p.rect_filled(Rect::from_min_size(at, EVec2::new(wide + 70.0, rows.len() as f32 * 22.0 + 10.0)), 8.0, back);
    for (n, ((_, kinds), words)) in pairs.iter().zip(rows).enumerate() {
        let y = at.y + 16.0 + 22.0 * n as f32;
        for (k, x) in kinds.iter().zip([17.0, 41.0]) {
            if let Some(k) = k {
                draw(p, *k, (Vec3::ZERO, Vec3::Z, Vec3::Z), Look { grow: 1.0, faint: false }, &|v| Some(Pos2::new(at.x + x + v.x * 1.5, y + v.y * 1.5)));
            }
        }
        p.galley(Pos2::new(at.x + 58.0, y - words.size().y / 2.0), words, text);
    }
}

/// The places of the parts in view and what they were worked out from, and which of them the camera
/// doesn't see.
pub struct Seen {
    key: u64,
    spots: Arc<Vec<Spot>>,
    hidden: Vec<bool>,
    /// Which is looked at when: the few sockets and wires for cables before all the rest.
    order: Vec<usize>,
    /// The camera that `hidden` is for, as far as `done`.
    cam: [f32; 8],
    done: usize,
}

impl crate::editor::Editor {
    /// The places of the parts in view, worked out again when one of them changed.
    fn spots(&mut self) -> Arc<Vec<Spot>> {
        let inst = self.visible_instances();
        let mut h = DefaultHasher::new();
        for i in &inst {
            (i.line, Arc::as_ptr(&self.lib.part(&i.name)) as usize, i.m.to_cols_array().map(f32::to_bits)).hash(&mut h);
        }
        let key = h.finish();
        if self.tools.spots.as_ref().is_none_or(|s| s.key != key) {
            let spots = Arc::new(of_model(&mut self.lib, &inst));
            let mut order: Vec<usize> = (0..spots.len()).collect();
            order.sort_by_key(|k| spots[*k].conn.kind.mark().is_none());
            self.tools.spots = Some(Seen { key, hidden: vec![false; spots.len()], order, spots, cam: [f32::NAN; 8], done: 0 });
        }
        self.tools.spots.as_ref().unwrap().spots.clone()
    }

    /// Looks which places a part hides from the camera, for a few milliseconds a time: each looks through
    /// the whole model. Until its turn comes the answer for the last view stands. Whether all are done.
    fn look_through(&mut self) -> bool {
        let spots = self.spots();
        let c = &self.cam;
        let cam = [c.target.x, c.target.y, c.target.z, c.yaw, c.pitch, c.dist, c.fov, f32::from(u8::from(c.ortho))];
        let Some(mut seen) = self.tools.spots.take() else { return true };
        if seen.cam != cam {
            (seen.cam, seen.done) = (cam, 0);
        }
        if seen.done < spots.len() {
            let parts: Vec<_> = self.visible_instances().iter().map(|i| (i.m.inverse(), self.lib.part(&i.name))).collect();
            let start = std::time::Instant::now();
            while seen.done < spots.len() && start.elapsed().as_millis() < 4 {
                let k = seen.order[seen.done];
                let s = &spots[k];
                let eye = self.to_eye(s.at);
                // A ball or a socket lies inside its own part.
                let inside = !s.conn.kind.axial() && !s.conn.kind.rolls() && !matches!(s.conn.kind, ConnKind::Stud | ConnKind::AntiStud);
                let from = s.at + s.out * 0.6 + eye * 0.4;
                seen.hidden[k] = parts.iter().enumerate().any(|(n, (back, g))| !(inside && n == s.part) && g.meets(back.transform_point3(from), back.transform_vector3(eye)));
                seen.done += 1;
            }
        }
        let all = seen.done == spots.len();
        self.tools.spots = Some(seen);
        all
    }

    /// The places the tool in hand shows, each with whether only faintly: taken already, out of sight, on
    /// the part that is picked, or a joint that nothing here goes with (Studio lists one under every 2x2
    /// brick) or a rim or tyre without the other. Once one is picked only what fits it is left.
    pub fn tool_spots(&mut self) -> Vec<(Spot, bool)> {
        let all = self.tools.all_sockets;
        let cable = Some(self.tools.flex_kind).filter(|k| self.tools.tool == Tool::Flex && (all || k.plugged()));
        let first = self.tools.connect_first.filter(|_| self.tools.tool == Tool::Connect);
        let spots = self.spots();
        let hidden = self.tools.spots.as_ref().map_or(&[][..], |s| &s.hidden);
        let shown = |s: &Spot| {
            cable.is_none_or(|k| s.conn.kind.mark().is_some_and(|w| all || k.takes(w))) && first.is_none_or(|(l, c)| s.line == l || fits(c.kind, s.conn.kind))
        };
        let pairs = |k: ConnKind| k.pivot() || k.rolls();
        let joints: HashSet<ConnKind> = spots.iter().map(|s| s.conn.kind).filter(|k| pairs(*k)).collect();
        let alone = |k: ConnKind| self.tools.tool == Tool::Connect && pairs(k) && !joints.iter().any(|j| k.mates(*j));
        let faint = |(n, s): (usize, &Spot)| {
            s.used || hidden[n] || s.out.dot(self.to_eye(s.at)) < 0.0 || first.is_some_and(|f| f.0 == s.line) || alone(s.conn.kind)
        };
        spots.iter().enumerate().filter(|s| shown(s.1)).map(|s| (*s.1, faint(s))).collect()
    }

    /// Every place of the parts in sight and whether something is in it already.
    pub fn tool_places(&mut self) -> Vec<(Spot, bool)> {
        self.spots().iter().map(|s| (*s, s.used)).collect()
    }

    /// From `p` towards the camera.
    fn to_eye(&self, p: Vec3) -> Vec3 {
        if self.cam.ortho { self.cam.dir() } else { (self.cam.eye() - p).normalize_or_zero() }
    }

    /// The connections whose marks are within reach of `pos`, nearest first (a faint one when no other
    /// is as near).
    pub fn connectors_at(&mut self, pos: Pos2) -> Vec<(usize, Conn)> {
        let mut found: Vec<(f32, usize, Conn)> = Vec::new();
        for (s, faint) in self.tool_spots() {
            if let Some((sp, depth)) = self.to_screen(s.at) {
                let d = sp.distance(pos);
                if d < 12.0 {
                    found.push((d + depth * 0.001 + if faint { 6.0 } else { 0.0 }, s.line, s.conn));
                }
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.into_iter().map(|f| (f.1, f.2)).collect()
    }

    /// The marks of the Connect and Flexible tools, the name of the one under the mouse and what the
    /// marks mean.
    pub fn draw_spots(&mut self, p: &Painter, view: Rect, mouse: Option<Pos2>, dark: bool) {
        if !self.look_through() {
            p.ctx().request_repaint();
        }
        let mut spots = self.tool_spots();
        let under = mouse.and_then(|m| self.connectors_at(m).first().copied());
        let first = if self.tools.tool == Tool::Flex { self.tools.flex_first } else { self.tools.connect_first };
        let is = |s: &Spot, k: &Option<(usize, Conn)>| k.is_some_and(|k| k.0 == s.line && k.1.kind == s.conn.kind && k.1.pos.distance(s.conn.pos) < 0.01 && k.1.axis.dot(s.conn.axis) > 0.9);
        // For a cable with plugs there are few: the free ones out of sight show too, so that it is plain
        // where to turn the view.
        let few = self.tools.tool == Tool::Flex && (self.tools.flex_kind.plugged() || self.tools.all_sockets);
        // The clear ones lie over the faint ones.
        spots.sort_by_key(|(s, faint)| (is(s, &under) || is(s, &first), !faint));
        for (s, faint) in &spots {
            let (hit, picked) = (is(s, &under), is(s, &first));
            let Some((at, _)) = self.to_screen(s.at) else { continue };
            if *faint && !picked && first.is_none() && !(few && !s.used) && mouse.is_none_or(|m| m.distance(at) > NEAR_MOUSE) {
                continue;
            }
            let look = Look { grow: if hit || picked { 1.35 } else { 1.0 }, faint: *faint && !hit && !picked };
            let Some(r) = draw(p, s.conn.kind, (s.at, s.out, self.to_eye(s.at)), look, &|v| self.to_screen(v).map(|q| q.0)) else { continue };
            if picked {
                p.circle_stroke(at, r + 5.0, Stroke::new(2.0, Color32::WHITE));
            }
            let mark = s.conn.kind.mark().filter(|_| self.tools.all_sockets);
            // (a rim has several marks: only the one under the mouse is named)
            let named = hit && mouse.is_some_and(|m| m.distance(at) < 12.0);
            if let Some(words) = mark.or(named.then(|| crate::i18n::t(name(s.conn.kind)))) {
                let g = p.layout_no_wrap(words.to_string(), FontId::proportional(12.5), Color32::WHITE);
                let pill = Align2::LEFT_CENTER.anchor_size(at + EVec2::new(r + 8.0, 0.0), g.size() + EVec2::new(12.0, 6.0));
                p.rect_filled(pill, 6.0, Color32::from_rgba_unmultiplied(20, 22, 28, 230));
                p.galley(pill.center() - g.size() / 2.0, g, Color32::WHITE);
            }
        }
        legend(p, view.left_top() + EVec2::new(12.0, 40.0), spots.iter().filter(|s| !s.1 || few || is(&s.0, &first)).map(|s| s.0.conn.kind), dark);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Mat4;

    fn at(s: &[Spot]) -> Vec<(ConnKind, Vec3, Vec3)> {
        s.iter().map(|s| (s.conn.kind, s.at.round(), s.out.round())).collect()
    }

    /// A beam's hole is listed in three pieces and its mouths as anti-studs too: that is one mark at each
    /// end. A pin shows its tips, an axle pin one of each, and a closed hole only its mouth.
    #[test]
    fn each_open_end_and_each_tip_has_one_mark() {
        use ConnKind::*;
        let mut lib = Library::new(None);
        let wall = "4 16 -9 -9 20 9 -9 20 9 9 20 -9 9 20\n";
        let hole = "0 !BC_CONN PinHole 0 0 0 0 0 1 0 2\n0 !BC_CONN PinHole 0 0 2 0 0 1 0 16\n0 !BC_CONN PinHole 0 0 20 0 0 -1 0 2\n0 !BC_CONN AntiStud 0 0 0 0 0 -1\n";
        for (what, text, want) in [
            ("a beam's hole", hole.to_string(), vec![(PinHole, 0.0, -1.0), (PinHole, 20.0, 1.0)]),
            ("the same closed behind", format!("{hole}{wall}"), vec![(PinHole, 0.0, -1.0)]),
            ("a pin", "0 !BC_CONN Pin 0 0 0 0 0 1 0 20\n0 !BC_CONN Pin 0 0 0 0 0 -1 0 20\n0 !BC_CONN Stud 0 0 20 0 0 1\n".into(), vec![(Pin, 20.0, 1.0), (Pin, -20.0, -1.0)]),
            ("an axle pin", "0 !BC_CONN Pin 0 0 0 0 0 1 0 20\n0 !BC_CONN Axle 0 0 0 0 0 -1 0 20\n".into(), vec![(Pin, 20.0, 1.0), (Axle, -20.0, -1.0)]),
            ("a stud", "0 !BC_CONN Stud 0 0 0 0 0 1\n".into(), vec![(Stud, 4.0, 1.0)]),
            ("a pin hole that goes on as an axle hole", "0 !BC_CONN PinHole 0 0 0 0 0 1 0 20\n0 !BC_CONN AxleHole 0 0 20 0 0 1 0 20\n".into(), vec![(PinHole, 0.0, -1.0), (AxleHole, 40.0, 1.0)]),
        ] {
            // A small face in the middle, so that the part has a body.
            lib.put_virtual("a.dat", format!("0 a\n3 16 8 8 10 9 8 10 9 9 10\n{text}").into_bytes());
            let want: Vec<_> = want.into_iter().map(|(k, z, way)| (k, Vec3::Z * z, Vec3::Z * way)).collect();
            assert_eq!(at(&of_part(&lib.part("a.dat"))), want, "{what}");
        }
    }

    /// A pin takes both ends of the hole it is in, and has its other tip free.
    #[test]
    fn what_something_sits_in_is_taken() {
        let mut lib = Library::new(None);
        lib.put_virtual("hole.dat", b"0 hole\n3 16 8 8 10 9 8 10 9 9 10\n0 !BC_CONN PinHole 0 0 0 0 0 1 0 20\n".to_vec());
        lib.put_virtual("pin.dat", b"0 pin\n3 16 0 0 0 1 0 0 1 1 0\n0 !BC_CONN Pin 0 0 0 0 0 1 0 20\n0 !BC_CONN Pin 0 0 0 0 0 -1 0 20\n".to_vec());
        let put = |line: usize, name: &str, z: f32| Instance { line, step: 0, m: Mat4::from_translation(Vec3::Z * z), color: 0, name: name.into(), glow: None, glue: None };
        let used = |lib: &mut Library, inst: &[Instance]| of_model(lib, inst).iter().map(|s| (s.line, s.used)).collect::<Vec<_>>();
        assert_eq!(used(&mut lib, &[put(1, "hole.dat", 0.0), put(2, "pin.dat", 0.0)]), [(1, true), (1, true), (2, true), (2, false)]);
        assert_eq!(used(&mut lib, &[put(1, "hole.dat", 0.0), put(2, "pin.dat", 60.0)]), [(1, false), (1, false), (2, false), (2, false)]);
    }
}
