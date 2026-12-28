//! Things on Play's floor that a car runs into: fixed ones such as ramps, and loose ones that it pushes, knocks over
//! and lifts. Where shapes touch is worked out by parry3d; what they do to each other, and to the car, here, in the
//! same steps as the car's own joints (`drive.rs`).

use super::drive::{FALL, outermost, share};
use super::heard::Knock;
use glam::{DMat3, DMat4, DQuat, DVec3, Mat4, Vec3Swizzles};
use parry3d_f64::math::{Pose, Rotation, Vector};
use parry3d_f64::query::{ContactManifold, DefaultQueryDispatcher, PersistentQueryDispatcher};
use parry3d_f64::shape::SharedShape;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// How well plastic holds on plastic, and how much of its speed a ball keeps when it bounces.
pub const GRIP: f64 = 0.45;
const BOUNCE: f64 = 0.55;
/// Slower than this (LDU a second) nothing bounces.
const SOFT: f64 = 300.0;
/// What stays within this (LDU) for so long (seconds), with all that touches it, lies still until something that
/// doesn't comes to it.
const STILL: f64 = 1.0;
const SLEEPS: f64 = 0.4;
/// How far apart (LDU) two shapes may be to be looked at.
const NEAR: f64 = 2.0;
/// How much of what is in something else comes out again in one step, and how fast at most (LDU a second).
const MEND: f64 = 0.2;
const OUT: f64 = 200.0;

// (parry brings its own release of glam)
fn to(v: DVec3) -> Vector {
    Vector::new(v.x, v.y, v.z)
}

fn from(v: Vector) -> DVec3 {
    DVec3::new(v.x, v.y, v.z)
}

fn pose(at: DVec3, q: DQuat) -> Pose {
    Pose::from_parts(to(at), Rotation::from_xyzw(q.x, q.y, q.z, q.w))
}

/// A solid without hollows: a part of a body.
#[derive(Clone)]
pub struct Piece {
    shape: SharedShape,
    /// Where it is, seen from the middle of its body's weight; its own middle and how far it reaches from there.
    at: (DVec3, DQuat),
    mid: DVec3,
    pub reach: f64,
}

impl Piece {
    /// The solid around these points; what is flat gets a little thicker.
    pub fn around(points: &[DVec3]) -> Option<Piece> {
        let hull = |p: &[DVec3]| SharedShape::convex_hull(&p.iter().map(|p| to(*p)).collect::<Vec<_>>());
        let (low, high) = points.iter().fold((DVec3::MAX, DVec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let thick = || hull(&points.iter().flat_map(|p| DVec3::AXES.into_iter().flat_map(move |e| [*p + e, *p - e])).collect::<Vec<_>>());
        let shape = if points.len() > 3 && (high - low).min_element() > 0.5 { hull(points).or_else(thick) } else { thick() }?;
        let mid = (low + high) / 2.0;
        Some(Piece { shape, at: (DVec3::ZERO, DQuat::IDENTITY), mid, reach: points.iter().map(|p| p.distance(mid)).fold(0.0, f64::max) })
    }

    pub fn ball(mid: DVec3, radius: f64) -> Piece {
        Piece { shape: SharedShape::ball(radius), at: (mid, DQuat::IDENTITY), mid, reach: radius }
    }

    pub fn wheel(mid: DVec3, axis: DVec3, radius: f64, half: f64) -> Piece {
        Piece { shape: SharedShape::cylinder(half, radius), at: (mid, DQuat::from_rotation_arc(DVec3::Y, axis)), mid, reach: radius.hypot(half) }
    }

    pub fn moved(mut self, by: DVec3) -> Piece {
        self.at.0 += by;
        self.mid += by;
        self
    }

    /// How far it reaches from the middle of its body's weight.
    pub fn far(&self) -> f64 {
        self.mid.length() + self.reach
    }

    /// How much room it takes.
    pub fn room(&self) -> f64 {
        self.shape.mass_properties(1.0).mass()
    }

    #[cfg(test)]
    pub fn mid(&self) -> DVec3 {
        self.mid
    }

    #[cfg(test)]
    pub fn holds(&self, p: DVec3) -> bool {
        self.shape.contains_point(&pose(self.at.0, self.at.1), to(p))
    }
}

/// Those of the pieces that anything can touch: not what lies wholly inside another that is like a box.
pub fn outside<T: Clone>(all: Vec<(Piece, T)>) -> Vec<(Piece, T)> {
    let boxes: Vec<(DVec3, DVec3, f64)> = (all.iter())
        .map(|(p, _)| p.shape.compute_aabb(&pose(p.at.0, p.at.1)))
        .map(|b| (from(b.mins), from(b.maxs)))
        .map(|(low, high)| (low, high, (high - low).element_product()))
        .collect();
    let like: Vec<bool> = all.iter().zip(&boxes).map(|(p, b)| p.0.room() > 0.85 * b.2).collect();
    let hidden = |k: usize| {
        let (low, high, room) = boxes[k];
        (0..all.len()).any(|o| o != k && like[o] && (boxes[o].2, o) > (room, k) && low.cmpge(boxes[o].0 - 0.01).all() && high.cmple(boxes[o].1 + 0.01).all())
    };
    (0..all.len()).filter(|k| !hidden(*k)).map(|k| all[k].clone()).collect()
}

/// Where a body is: the middle of its weight and how it is turned.
pub type Place = (DVec3, DQuat);

/// Where two pieces touch or nearly: the point, how far they are apart, and which pieces they are.
#[derive(Clone, Copy)]
pub struct Spot {
    pub at: DVec3,
    pub gap: f64,
    /// Which way the first is pushed.
    pub way: DVec3,
    pub id: u64,
}

fn mixed(a: u64, b: u64) -> u64 {
    (a.rotate_left(23) ^ b).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

/// Where these two bodies touch, at most four places for each two pieces. `far`: how far apart that may be.
pub fn meet(a: &[Piece], pa: Place, b: &[Piece], pb: Place, far: f64, mut each: impl FnMut(usize, usize, &[Spot])) {
    let mids: Vec<DVec3> = b.iter().map(|q| pb.0 + pb.1 * q.mid).collect();
    let mut found: Vec<ContactManifold<(), ()>> = Vec::new();
    for (i, p) in a.iter().enumerate() {
        let mid = pa.0 + pa.1 * p.mid;
        let mut here: Option<Pose> = None;
        for (k, q) in b.iter().enumerate() {
            if mid.distance_squared(mids[k]) > (p.reach + q.reach + far).powi(2) {
                continue;
            }
            let one = *here.get_or_insert_with(|| pose(pa.0 + pa.1 * p.at.0, pa.1 * p.at.1));
            let two = pose(pb.0 + pb.1 * q.at.0, pb.1 * q.at.1);
            found.clear();
            if DefaultQueryDispatcher.contact_manifolds(&one.inv_mul(&two), &*p.shape, &*q.shape, far, &mut found, &mut None).is_err() {
                continue;
            }
            for m in &found {
                let way = -from(one.rotation * m.local_n1);
                let spots: Vec<Spot> = m
                    .points
                    .iter()
                    .filter(|x| x.dist < far)
                    .map(|x| Spot { at: (from(one.transform_point(x.local_p1)) + from(two.transform_point(x.local_p2))) / 2.0, gap: x.dist, way, id: (i as u64) << 32 | k as u64 })
                    .collect();
                if !spots.is_empty() {
                    each(i, k, &fewer(spots));
                }
            }
        }
    }
}

/// Four of the places where it stands hold as well as all of them, and four of those that nearly touch.
fn fewer(mut s: Vec<Spot>) -> Vec<Spot> {
    // (the same place may have been found twice)
    for k in (1..s.len()).rev() {
        if s[..k].iter().any(|x| x.at.distance_squared(s[k].at) < 0.04) {
            s.swap_remove(k);
        }
    }
    if s.len() <= 4 {
        return s;
    }
    let low = s.iter().map(|x| x.gap).fold(f64::MAX, f64::min) + 0.6;
    let (on, above): (Vec<Spot>, Vec<Spot>) = s.into_iter().partition(|x| x.gap <= low);
    [on, above].into_iter().flat_map(four).collect()
}

/// The deepest of them, and those farthest out.
fn four(mut s: Vec<Spot>) -> Vec<Spot> {
    if s.len() <= 4 {
        return s;
    }
    let mut out = Vec::with_capacity(4);
    let take = |s: &mut Vec<Spot>, worth: &dyn Fn(&Spot) -> f64| {
        let k = (0..s.len()).max_by(|a, b| worth(&s[*a]).total_cmp(&worth(&s[*b]))).unwrap();
        s.swap_remove(k)
    };
    out.push(take(&mut s, &|x| -x.gap));
    let a: Spot = out[0];
    out.push(take(&mut s, &|x| x.at.distance_squared(a.at)));
    let b: Spot = out[1];
    let side = |x: &Spot| (b.at - a.at).cross(x.at - a.at).dot(a.way);
    out.push(take(&mut s, &side));
    out.push(take(&mut s, &|x| -side(x)));
    out
}

/// Two lines across `n`, always the same for the same `n`.
pub fn across(n: DVec3) -> [DVec3; 3] {
    let u = if n.y.abs() > 0.99 { DVec3::X } else { DVec3::Y };
    let u = (u - n * u.dot(n)).normalize();
    [n, u, n.cross(u)]
}

#[derive(Clone)]
pub struct Thing {
    pieces: Arc<Vec<Piece>>,
    /// What of it can touch the floor, or how big a ball it is.
    corners: Arc<Vec<DVec3>>,
    ball: Option<f64>,
    pub grams: f64,
    /// How it resists turning, in its own frame.
    inertia: DMat3,
    /// The middle of its weight, in the frame it is drawn in.
    pub com: DVec3,
    reach: f64,
    /// It stands fast.
    pub fixed: bool,
    /// How it falls apart, if it does, and whether it has: then what is left of it are other things.
    pub breaks: Option<Breaks>,
    pub gone: bool,
    pub at: Place,
    pub v: DVec3,
    pub w: DVec3,
    /// Where it has been for how long.
    since: (Place, f64),
    asleep: bool,
    /// One by its weight and its resistance to turning as it is now: nothing while it stands fast.
    ease: f64,
    turn: DMat3,
    /// How hard it was pushed in the last step, each way (whichever side it came from).
    pub felt: DVec3,
    /// It stands fast, but gives way along this line, with so many grams (a machine drives it).
    glides: Option<(DVec3, f64)>,
    /// It rolls on wheels of its own.
    pub rolls: Option<Rolls>,
}

/// How something rolls that looks along -z in its own frame: how fast its wheels go round (LDU a second), how hard they
/// can pull altogether (grams times LDU a second, a second), how far the front ones are turned (to +x, radians) and how
/// well they grip.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rolls {
    pub goes: f64,
    pub pull: f64,
    pub steer: f64,
    pub grip: f64,
}

/// How something that stands fast falls apart when it is hit hard: into which of its world's `shards`, where the whole
/// that they are pieces of stands, seen from where the thing is drawn from, and how much of a push it holds (grams
/// times LDU a second).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Breaks {
    pub first: usize,
    pub count: usize,
    pub at: DVec3,
    pub yaw: f64,
    pub holds: f64,
}

impl Breaks {
    /// What so many grams of bricks hold: something small comes off its studs easily.
    pub fn held(grams: f64) -> f64 {
        2e4 * grams.powf(0.6)
    }

    /// Nothing breaks when it is hit more slowly than this (LDU a second), whatever hits it.
    pub const GENTLE: f64 = 200.0;
}

/// What something weighs: how much, where and how it resists turning about there.
pub type Lump = (f64, DVec3, DMat3);

/// All of them together.
pub fn heap(lumps: &[Lump]) -> Lump {
    let mass = lumps.iter().map(|l| l.0).sum::<f64>().max(0.05);
    let com = lumps.iter().map(|l| l.1 * l.0).sum::<DVec3>() / mass;
    let mut all = DMat3::from_diagonal(DVec3::splat(mass * 9.0));
    for (m, at, i) in lumps {
        let d = *at - com;
        all += *i + DMat3::from_diagonal(DVec3::splat(m * d.length_squared())) - DMat3::from_cols(d * d.x, d * d.y, d * d.z) * *m;
    }
    (mass, com, all)
}

impl Thing {
    /// Something of these solids, each given by its corners.
    pub fn solid(hulls: &[Vec<DVec3>], grams: f64, fixed: bool) -> Thing {
        let pieces: Vec<Piece> = hulls.iter().filter_map(|h| Piece::around(h)).collect();
        let much: f64 = pieces.iter().map(|p| p.shape.mass_properties(1.0).mass()).sum::<f64>().max(1e-9);
        let lumps: Vec<Lump> = pieces
            .iter()
            .map(|p| {
                let m = p.shape.mass_properties(grams / much);
                let i = m.reconstruct_inertia_matrix();
                (m.mass(), from(m.local_com), DMat3::from_cols(from(i.x_axis), from(i.y_axis), from(i.z_axis)))
            })
            .collect();
        Thing::of(pieces, hulls.concat(), &lumps, fixed)
    }

    pub fn ball(radius: f64, grams: f64) -> Thing {
        let mid = DVec3::Y * -radius;
        let mut t = Thing::of(vec![Piece::ball(mid, radius)], vec![], &[(grams, mid, DMat3::from_diagonal(DVec3::splat(0.4 * grams * radius * radius)))], false);
        t.ball = Some(radius);
        t.reach = radius;
        t
    }

    /// Something of `pieces` with these `points` farthest out, all in the frame that it is drawn in.
    pub fn of(pieces: Vec<Piece>, points: Vec<DVec3>, lumps: &[Lump], fixed: bool) -> Thing {
        let (grams, com, inertia) = heap(lumps);
        let out = outermost(&points.iter().map(|p| p.as_vec3()).collect::<Vec<_>>(), 60);
        let corners: Vec<DVec3> = out.into_iter().map(|p| p.as_dvec3() - com).collect();
        let reach = corners.iter().map(|c| c.length()).fold(0.0, f64::max);
        let pieces: Vec<Piece> = pieces.into_iter().map(|p| p.moved(-com)).collect();
        let mut t = Thing { pieces: Arc::new(pieces), corners: Arc::new(corners), ball: None, grams, inertia, com, reach, fixed, breaks: None, gone: false, at: (com, DQuat::IDENTITY), v: DVec3::ZERO, w: DVec3::ZERO, since: ((com, DQuat::IDENTITY), 0.0), asleep: false, ease: 0.0, turn: DMat3::ZERO, felt: DVec3::ZERO, glides: None, rolls: None };
        t.weigh();
        t
    }

    fn weigh(&mut self) {
        (self.ease, self.turn) = (self.glides.map_or(0.0, |g| 1.0 / g.1), DMat3::ZERO);
        if !self.fixed && !self.asleep {
            let r = DMat3::from_quat(self.at.1);
            (self.ease, self.turn) = (1.0 / self.grams, r * self.inertia.inverse() * r.transpose());
        }
    }

    /// Puts it down at rest: what is drawn at 0 comes to `at`, turned by `yaw`.
    pub fn put(&mut self, at: DVec3, yaw: f64) {
        let q = DQuat::from_rotation_y(yaw);
        self.at = (at + q * self.com, q);
        (self.v, self.w, self.since, self.asleep) = (DVec3::ZERO, DVec3::ZERO, (self.at, 0.0), false);
        self.weigh();
    }

    /// Puts the middle of its weight there, turned like that.
    pub fn lies(&mut self, at: DVec3, turn: DQuat) {
        self.at = (at, turn);
        (self.since, self.asleep) = ((self.at, 0.0), false);
        self.weigh();
    }

    /// How deep its lowest point is under the floor.
    pub fn depth(&self) -> f64 {
        match self.ball {
            Some(r) => self.at.0.y + r,
            None => self.corners.iter().map(|c| self.at.0.y + (self.at.1 * *c).y).fold(f64::MIN, f64::max),
        }
    }

    /// Where it is of what it is drawn from.
    pub fn origin(&self) -> DVec3 {
        self.at.0 - self.at.1 * self.com
    }

    /// The points that stand out farthest, where they are now.
    pub fn points(&self) -> Vec<DVec3> {
        match self.ball {
            Some(r) => DVec3::AXES.iter().flat_map(|e| [self.at.0 + *e * r, self.at.0 - *e * r]).collect(),
            None => self.corners.iter().map(|c| self.at.0 + self.at.1 * *c).collect(),
        }
    }

    /// The box around it as it stands now.
    pub fn bounds(&self) -> (DVec3, DVec3) {
        self.points().into_iter().fold((DVec3::MAX, DVec3::MIN), |(a, b), p| (a.min(p), b.max(p)))
    }

    /// How far it has gone from where it is drawn, seen from `base`.
    pub fn pose(&self, base: DVec3) -> Mat4 {
        (DMat4::from_rotation_translation(self.at.1, self.at.0 - base) * DMat4::from_translation(-self.com)).as_mat4()
    }

    /// How far along a line from `from` that goes `way` (one long) it is hit.
    pub fn hit(&self, from: DVec3, way: DVec3) -> Option<f64> {
        let d = self.at.0 - from;
        if self.gone || (d - way * d.dot(way)).length() > self.reach { None } else { hit(&self.pieces, self.at, from, way) }
    }

    pub fn moves(&self) -> bool {
        !self.fixed && !self.asleep && !self.gone
    }

    pub(super) fn asleep(&self) -> bool {
        !self.fixed && self.asleep && !self.gone
    }

    pub(super) fn reach(&self) -> f64 {
        self.reach
    }

    pub(super) fn gliding(&self) -> bool {
        self.glides.is_some()
    }

    pub(super) fn glides(&mut self, how: Option<(DVec3, f64)>) {
        if self.glides != how {
            self.glides = how;
            self.weigh();
        }
    }

    pub(super) fn wake(&mut self) {
        if self.asleep {
            (self.asleep, self.since.1) = (false, 0.0);
            self.weigh();
        }
    }

    /// Something next to it moves: it is awake, but as calm as it was until that moves it too.
    fn rouse(&mut self) {
        if self.asleep {
            self.asleep = false;
            self.weigh();
        }
    }

    fn speed(&self, r: DVec3) -> DVec3 {
        self.v + self.w.cross(r)
    }

    /// Pushes it at `r` from its middle.
    pub fn push(&mut self, r: DVec3, p: DVec3) {
        if let Some((e, _)) = self.glides {
            self.v += e * (p.dot(e) * self.ease);
            return;
        }
        self.v += p * self.ease;
        self.w += self.turn * r.cross(p);
    }

    /// How easily it gives way to a push at `r` along `e`.
    pub fn gives(&self, r: DVec3, e: DVec3) -> f64 {
        if let Some((line, _)) = self.glides {
            return self.ease * line.dot(e).powi(2);
        }
        let x = r.cross(e);
        self.ease + x.dot(self.turn * x)
    }
}

/// A place where a thing touches the floor or another thing.
struct Touch {
    one: usize,
    two: Option<usize>,
    lines: [DVec3; 3],
    r: [DVec3; 2],
    grip: f64,
    /// How fast the wheel there goes along the first line on the floor, and how hard it can pull in this step.
    tread: f64,
    pull: f64,
    want: f64,
    /// How fast they came closer.
    near: f64,
    gives: [f64; 3],
    push: [f64; 3],
    /// Which two pieces, and where on the first body.
    id: u64,
    seat: DVec3,
}

/// How hard each place pushed in the last step, by the pieces that touched there and where on the first one: what
/// comes to the same place again begins with that.
#[derive(Clone, Default)]
pub struct Pressed(HashMap<u64, Vec<(DVec3, [f64; 3])>>);

impl Pressed {
    pub fn put(&mut self, id: u64, seat: DVec3, push: [f64; 3]) {
        self.0.entry(id).or_default().push((seat, push));
    }

    pub fn at(&self, id: u64, seat: DVec3) -> [f64; 3] {
        let near = self.0.get(&id).and_then(|all| all.iter().map(|x| (x.0.distance_squared(seat), x.1)).min_by(|a, b| a.0.total_cmp(&b.0)));
        near.filter(|x| x.0 < 9.0).map_or([0.0; 3], |x| x.1)
    }
}

/// A place where the car touches a thing: which of its bodies and pieces it is, and where.
pub struct Bump {
    pub body: usize,
    pub piece: usize,
    pub thing: usize,
    pub spot: Spot,
}

/// What the floor is covered with somewhere, one cell for each square of `cell` (see `GRIPS`).
pub struct Turf {
    pub at: DVec3,
    /// From the floor's frame into its own.
    pub turn: DQuat,
    pub cell: f64,
    /// Where its first cell begins (in cells), and how many are in a row.
    pub low: glam::DVec2,
    pub wide: usize,
    pub cells: Arc<Vec<u8>>,
    pub kerbs: Kerbs,
    /// Nothing of it is higher than this (LDU).
    pub top: f64,
}

/// How high the floor is where it isn't level: kerbs, or hills. One cell for each stud.
#[derive(Clone, Default)]
pub struct Kerbs {
    pub low: glam::DVec2,
    pub wide: usize,
    /// In sixteenths of a LDU.
    pub high: Arc<Vec<u16>>,
}

/// No kerb is higher.
pub const KERB_HIGH: f64 = 16.0;

/// The ways that something is pushed by a floor that faces `n`.
pub fn on_floor(n: DVec3) -> [DVec3; 3] {
    let u = (DVec3::X - n * n.x).normalize();
    [n, u, n.cross(u)]
}

/// How well everything grips on nothing, grass, a road, loose ground (sand, gravel, snow), what is wet (mud, water)
/// and ice.
pub const GRIPS: [f64; 6] = [1.0, 0.6, 1.0, 0.75, 0.5, 0.2];

impl Turf {
    /// What is under a point.
    pub fn on(&self, p: DVec3) -> u8 {
        let d = self.turn * (p - self.at) / self.cell;
        let (x, y) = ((d.x - self.low.x).floor(), (d.z - self.low.y).floor());
        if x < 0.0 || y < 0.0 || x >= self.wide as f64 { 0 } else { self.cells.get(y as usize * self.wide + x as usize).copied().unwrap_or(0) }
    }

    /// How high the floor is at a place, and which way it faces; None where it is level.
    pub fn rise(&self, p: DVec3) -> Option<(f64, DVec3)> {
        let k = &self.kerbs;
        let d = self.turn * (p - self.at);
        let q = d.xz() / 20.0 - k.low - 0.5;
        let c = q.floor();
        if c.x < 0.0 || c.y < 0.0 || c.x + 1.0 >= k.wide as f64 {
            return None;
        }
        let i = c.y as usize * k.wide + c.x as usize;
        let [Some(&a), Some(&b), Some(&e), Some(&f)] = [i, i + 1, i + k.wide, i + k.wide + 1].map(|i| k.high.get(i)) else { return None };
        if (a, b, e, f) == (0, 0, 0, 0) {
            return None;
        }
        let ([a, b, e, f], t) = ([a, b, e, f].map(|x| x as f64 / 16.0), q - c);
        let high = (a + (b - a) * t.x) * (1.0 - t.y) + (e + (f - e) * t.x) * t.y;
        let (x, z) = ((b - a) * (1.0 - t.y) + (f - e) * t.y, (e - a) * (1.0 - t.x) + (f - b) * t.x);
        Some((high, self.turn.inverse() * DVec3::new(-x / 20.0, -1.0, -z / 20.0).normalize()))
    }

    pub fn grips(&self, p: DVec3) -> f64 {
        GRIPS.get(self.on(p) as usize).copied().unwrap_or(1.0)
    }

    /// How high it is at a place, level or not.
    pub fn high(&self, p: DVec3) -> f64 {
        self.rise(p).map_or(0.0, |x| x.0)
    }

    /// Whether it has more than kerbs.
    pub fn hilly(&self) -> bool {
        self.top > KERB_HIGH
    }

    /// Where a line from `from` that goes `way` (one long) meets the floor.
    pub fn meets(&self, from: DVec3, way: DVec3) -> Option<DVec3> {
        // (over its top there is nothing to look for)
        let mut far = if from.y < -self.top { if way.y < 1e-6 { return None } else { (-self.top - from.y) / way.y } } else { 0.0 };
        let below = |far: f64| {
            let p = from + way * far;
            -p.y <= self.high(p)
        };
        let end = if way.y > 1e-6 { -from.y / way.y } else { far + 60_000.0 };
        if below(far) {
            return Some(from + way * far);
        }
        while far < end {
            let next = (far + 10.0 + far * 0.002).min(end);
            if below(next) {
                let (mut a, mut b) = (far, next);
                (0..12).for_each(|_| if below((a + b) / 2.0) { b = (a + b) / 2.0 } else { a = (a + b) / 2.0 });
                return Some(from + way * b);
            }
            far = next;
        }
        (way.y > 1e-6).then(|| from + way * end)
    }
}

/// A place where two cars touch: which body and piece of the one, and which of the other.
pub struct Meet {
    pub body: usize,
    pub piece: usize,
    pub other: usize,
    pub part: usize,
    pub spot: Spot,
}

/// The bodies of a car: their solids and how far those reach, where they are, and how they go.
pub type Bodies<'a> = (&'a [(Vec<Piece>, f64)], &'a [Place], &'a [(DVec3, DVec3)]);

/// Where two cars touch each other, or will within a step.
pub fn between(a: Bodies, b: Bodies, h: f64) -> Vec<Meet> {
    let mut out = Vec::new();
    for (i, (pieces, reach)) in a.0.iter().enumerate().filter(|x| !x.1.0.is_empty()) {
        for (k, (own, wide)) in b.0.iter().enumerate().filter(|x| !x.1.0.is_empty()) {
            let far = NEAR + (a.2[i].0 - b.2[k].0).length() * h * 1.5;
            if a.1[i].0.distance(b.1[k].0) > reach + wide + far {
                continue;
            }
            // (no thing has such a number)
            let id = 1 << 63 | (i as u64) << 32 | k as u64;
            meet(pieces, a.1[i], own, b.1[k], far, |piece, part, spots| out.extend(spots.iter().map(|s| Meet { body: i, piece, other: k, part, spot: Spot { id: mixed(s.id, id), ..*s } })));
        }
    }
    out
}

/// Everything on the floor but the car.
#[derive(Clone, Default)]
pub struct World {
    pub things: Vec<Thing>,
    pub turf: Option<Arc<Turf>>,
    pressed: Pressed,
    /// What knocked against what since it was last asked for.
    pub knocks: Vec<Knock>,
    /// The pieces that its things can fall apart into, each as it lies in the whole, and which things did so since that
    /// was last asked for: their pieces are the last things here, in the same order.
    pub shards: Arc<Vec<Thing>>,
    pub broken: Vec<(usize, Range<usize>)>,
    /// What is being pushed, and how hard and long.
    strained: Vec<(usize, f64)>,
    pub machines: Vec<super::machines::Machine>,
}

impl World {
    /// How far a point is above the floor (less than 0: in it), and which way the floor faces there.
    pub fn above(&self, p: DVec3) -> (f64, DVec3) {
        match self.turf.as_ref().filter(|t| p.y > -t.top - 8.0).and_then(|t| t.rise(p)) {
            Some((high, n)) => ((-p.y - high) * -n.y, n),
            None => (-p.y, DVec3::NEG_Y),
        }
    }

    /// How high anything of the floor is at most.
    pub fn top(&self) -> f64 {
        self.turf.as_ref().map_or(0.0, |t| t.top)
    }

    /// How fast something must come apart at a place, `gap` wide, where it comes closer at `speed`.
    pub fn wanted(gap: f64, speed: f64, bounce: f64, h: f64) -> f64 {
        if bounce > 0.0 && speed > SOFT && gap < speed * h {
            return bounce * speed;
        }
        if gap > 0.0 { -gap / h } else { ((-gap - 0.05).max(0.0) * MEND / h).min(OUT) }
    }

    pub fn bounce(&self, thing: usize) -> f64 {
        if self.things[thing].ball.is_some() { BOUNCE } else { 0.0 }
    }

    /// Something pushes against thing `n`.
    pub fn lean(&mut self, n: usize, push: DVec3) {
        self.things[n].felt += push.abs();
        // (what only lies on it doesn't count)
        let push = push.x.hypot(push.z);
        if push > 0.0 && self.things[n].breaks.is_some() {
            match self.strained.iter_mut().find(|s| s.0 == n) {
                Some(s) => s.1 += push,
                None => self.strained.push((n, push)),
            }
        }
    }

    /// What was pushed hard for a while by a car so heavy falls apart too, though nothing ran into it.
    pub fn give_way(&mut self, car: f64, h: f64) {
        let mut all = std::mem::take(&mut self.strained);
        for (n, s) in &mut all {
            *s *= 1.0 - h;
            let holds = self.things[*n].breaks.map_or(f64::MAX, |b| b.holds.min(car * 1800.0));
            if *s > 8.0 * holds {
                self.smash(*n);
            }
        }
        all.retain(|s| !self.things[s.0].gone && s.1 > 1.0);
        self.strained = all;
    }

    /// Thing `n` falls apart where it stands, and what stands on it does too.
    pub fn smash(&mut self, n: usize) {
        let mut all = vec![n];
        while let Some(n) = all.pop() {
            let Some(b) = self.things[n].breaks.filter(|_| !self.things[n].gone) else { continue };
            let t = &mut self.things[n];
            t.gone = true;
            let (low, high) = t.bounds();
            let (at, q) = (t.origin() + t.at.1 * b.at, t.at.1 * DQuat::from_rotation_y(b.yaw));
            let on = |t: &Thing| {
                let (a, b) = t.bounds();
                (b.y - low.y).abs() < 3.0 && a.x < high.x - 1.0 && b.x > low.x + 1.0 && a.z < high.z - 1.0 && b.z > low.z + 1.0
            };
            all.extend((0..self.things.len()).filter(|k| self.things[*k].breaks.is_some() && !self.things[*k].gone && on(&self.things[*k])));
            self.shed(n, b.first..b.first + b.count, (at, q));
            // (what leaned on it)
            let (mid, reach) = (self.things[n].at.0, self.things[n].reach);
            self.things.iter_mut().filter(|t| t.at.0.distance(mid) < t.reach + reach + 4.0).for_each(|t| t.wake());
        }
    }

    /// These of its pieces come off thing `n`, which is there; they fly on as it did.
    fn shed(&mut self, n: usize, which: Range<usize>, (at, q): Place) {
        let (mid, v, w) = (self.things[n].at.0, self.things[n].v, self.things[n].w);
        for s in &self.shards[which.clone()] {
            let mut s = s.clone();
            s.lies(at + q * s.com, q);
            if !self.things[n].fixed {
                (s.v, s.w) = (v + w.cross(s.at.0 - mid), w);
            }
            self.things.push(s);
        }
        self.broken.push((n, which));
    }

    /// Thing `n` loses these of its pieces, and goes on without them.
    pub(super) fn drop(&mut self, n: usize, which: Range<usize>) {
        let t = &self.things[n];
        self.shed(n, which, (t.origin(), t.at.1));
    }

    /// Nothing is asleep.
    pub fn stir(&mut self) {
        self.things.iter_mut().for_each(|t| t.wake());
    }

    /// Everything that can be pushed (what stands fast isn't in the list) lies there, at rest.
    pub fn lie(&mut self, at: &[Place]) {
        for (t, to) in self.things.iter_mut().filter(|t| !t.fixed).zip(at) {
            // (what hasn't moved sleeps on)
            if t.at.0.distance(to.0) > 0.05 || t.at.1.dot(to.1).abs() < 0.999999 {
                t.lies(to.0, to.1);
            }
            (t.v, t.w) = (DVec3::ZERO, DVec3::ZERO);
        }
        self.pressed = Pressed::default();
        self.strained.clear();
    }

    /// Whether anything that can be pushed still moves.
    pub fn moves(&self) -> bool {
        self.things.iter().any(|t| t.moves())
    }

    /// Everything goes on as it does, and falls.
    pub fn fall(&mut self, fall: DVec3, h: f64) {
        for t in self.things.iter_mut().filter(|t| t.moves()) {
            // (a ball rolls out sooner or later)
            let slows = if t.ball.is_some() { 0.6 } else { 0.3 };
            (t.v, t.w) = (t.v * (1.0 - 0.05 * h) + fall * h, t.w * (1.0 - slows * h));
            t.weigh();
        }
    }

    /// Where the car's bodies touch things. Those lie still no longer if it `stirs`.
    pub fn bumps(&mut self, solids: &[(Vec<Piece>, f64)], at: &[Place], v: &[(DVec3, DVec3)], h: f64, stirs: bool) -> Vec<Bump> {
        let mut out = Vec::new();
        for (n, t) in self.things.iter_mut().enumerate().filter(|t| !t.1.gone) {
            for (b, (pieces, reach)) in solids.iter().enumerate() {
                let far = NEAR + (v[b].0 - t.v).length() * h * 1.5;
                if pieces.is_empty() || at[b].0.distance(t.at.0) > reach + t.reach + far {
                    continue;
                }
                let from = out.len();
                meet(pieces, at[b], &t.pieces, t.at, far, |piece, _, spots| {
                    out.extend(spots.iter().map(|s| Bump { body: b, piece, thing: n, spot: Spot { id: mixed(s.id, (b as u64) << 32 | n as u64), ..*s } }));
                });
                if out.len() > from && stirs {
                    t.wake();
                    t.since.1 = 0.0;
                }
            }
        }
        out
    }

    /// Whether anything of the car is in a thing.
    pub fn in_the_way(&self, solids: &[(Vec<Piece>, f64)], at: &[Place]) -> bool {
        self.things.iter().filter(|t| !t.gone).any(|t| solids.iter().zip(at).any(|((pieces, reach), p)| p.0.distance(t.at.0) < reach + t.reach && into(pieces, *p, t)))
    }

    /// Lifts thing `n` until it is in no other.
    pub fn clear(&mut self, n: usize) {
        for _ in 0..400 {
            let t = &self.things[n];
            if !self.things.iter().enumerate().any(|(k, o)| k != n && !o.gone && o.at.0.distance(t.at.0) < o.reach + t.reach && into(&t.pieces, t.at, o)) {
                break;
            }
            self.things[n].at.0.y -= 4.0;
        }
    }

    /// Where the things touch the floor and each other.
    fn touches(&mut self, h: f64) -> Vec<Touch> {
        let mut out: Vec<Touch> = Vec::new();
        // (of two that both lie still nothing has to be known: most stand fast)
        let count = self.things.len();
        let moving = |w: &World| (0..count).filter(|k| w.things[*k].moves()).collect::<Vec<_>>();
        let mut movers = moving(self);
        if movers.is_empty() {
            return out;
        }
        for n in 0..count {
            let all = self.things[n].moves();
            let first = if all { 0 } else { movers.partition_point(|k| *k <= n) };
            for j in 0..if all { count - n - 1 } else { movers.len() - first } {
                let k = if all { n + 1 + j } else { movers[first + j] };
                let (a, b) = (&self.things[n], &self.things[k]);
                if a.gone || b.gone {
                    continue;
                }
                let far = NEAR + (a.v - b.v).length() * h * 1.5;
                if a.at.0.distance(b.at.0) > a.reach + b.reach + far {
                    continue;
                }
                let mut found: Vec<Spot> = Vec::new();
                meet(&a.pieces, a.at, &b.pieces, b.at, far, |_, _, s| found.extend(s.iter().map(|s| Spot { id: mixed(s.id, (n as u64) << 32 | k as u64), ..*s })));
                if found.is_empty() {
                    continue;
                }
                let stirs = |t: &Thing| t.moves() && t.since.1 < SLEEPS;
                let (x, y) = (stirs(a), stirs(b));
                if x { self.things[k].rouse() }
                if y { self.things[n].rouse() }
                let bounce = self.bounce(n).max(self.bounce(k));
                for s in found {
                    self.touch(&mut out, n, Some(k), s, bounce, h);
                }
            }
            if all || self.things[n].moves() {
                // (it may have been woken, or woken others)
                movers = moving(self);
            }
            let t = &self.things[n];
            if !t.moves() || t.at.0.y + t.reach + t.v.y.max(0.0) * h < -NEAR - self.top() {
                continue;
            }
            let floor = |p: DVec3| {
                let (gap, way) = self.above(p);
                Spot { at: p, gap, way, id: mixed(u64::MAX, n as u64) }
            };
            let far = NEAR + t.v.y.max(0.0) * h * 1.5;
            let spots: Vec<Spot> = match t.ball {
                Some(r) => vec![floor(t.at.0 - self.above(t.at.0 + DVec3::Y * r).1 * r)],
                None => t.corners.iter().map(|c| floor(t.at.0 + t.at.1 * *c)).collect(),
            };
            let bounce = self.bounce(n);
            for s in fewer(spots.into_iter().filter(|s| s.gap < far).collect()) {
                self.touch(&mut out, n, None, s, bounce, h);
            }
        }
        out
    }

    fn touch(&self, out: &mut Vec<Touch>, one: usize, two: Option<usize>, s: Spot, bounce: f64, h: f64) {
        let (a, b) = (&self.things[one], two.map(|k| &self.things[k]));
        let r = [s.at - a.at.0, b.map_or(DVec3::ZERO, |b| s.at - b.at.0)];
        let (mut lines, mut grip, mut tread, mut pull) = (across(s.way), GRIP, 0.0, f64::MAX);
        // (it rolls as long as it isn't on its side)
        if let Some(x) = a.rolls.filter(|_| two.is_none() && (a.at.1 * DVec3::NEG_Y).dot(s.way) > 0.6) {
            let front = (a.at.1.inverse() * r[0]).z < 0.0;
            let way = a.at.1 * DQuat::from_rotation_y(if front { -x.steer } else { 0.0 }) * DVec3::NEG_Z;
            let way = (way - s.way * way.dot(s.way)).normalize_or(lines[1]);
            lines = [s.way, way, s.way.cross(way)];
            (grip, tread, pull) = (x.grip * self.turf.as_ref().map_or(1.0, |t| t.grips(s.at)), x.goes, x.pull * h / 4.0);
        }
        let closer = -(a.speed(r[0]) - b.map_or(DVec3::ZERO, |b| b.speed(r[1]))).dot(s.way);
        // (a ball always touches at the same place)
        let seat = if a.ball.is_some() { DVec3::ZERO } else { a.at.1.inverse() * r[0] };
        out.push(Touch { one, two, lines, r, grip, tread, pull, want: World::wanted(s.gap, closer, bounce, h), near: closer, gives: [0.0; 3], push: self.pressed.at(s.id, seat), id: s.id, seat });
    }

    /// How fast a point at `r` from the middle of thing `n` goes along `e`.
    pub fn along(&self, n: usize, r: DVec3, e: DVec3) -> f64 {
        self.things[n].speed(r).dot(e)
    }
}

fn into(pieces: &[Piece], at: Place, t: &Thing) -> bool {
    let mut deep = false;
    meet(pieces, at, &t.pieces, t.at, 0.0, |_, _, s| deep |= s.iter().any(|s| s.gap < -0.5));
    deep
}

/// How far along a line one of the pieces is hit.
pub fn hit(pieces: &[Piece], at: Place, from: DVec3, way: DVec3) -> Option<f64> {
    let ray = parry3d_f64::query::Ray::new(to(from), to(way));
    pieces.iter().filter_map(|p| p.shape.cast_ray(&pose(at.0 + at.1 * p.at.0, at.1 * p.at.1), &ray, 1e6, true)).min_by(f64::total_cmp)
}

/// What the things do to each other in one step, bit by bit.
pub struct Pushes {
    all: Vec<Touch>,
    /// Those of `all` that have to do with each other: up to which one, how often in a row they agreed, and whether a car
    /// pushes there too.
    heaps: Vec<(usize, u8, bool)>,
    /// When less than this changes in a round it is done.
    pub enough: f64,
}

impl Pushes {
    /// Begins with what each place pushed with in the last step. The cars touch these things.
    pub fn new(w: &mut World, h: f64, cars: impl Iterator<Item = usize>) -> Pushes {
        let light = w.things.iter().filter(|t| t.moves()).map(|t| t.grams).fold(1e3, f64::min);
        let mut all = w.touches(h);
        // (only now it is known what is awake: what sleeps stands fast)
        for t in &mut all {
            let (a, b) = (&w.things[t.one], t.two.map(|k| &w.things[k]));
            t.gives = t.lines.map(|e| (a.gives(t.r[0], e) + b.map_or(0.0, |b| b.gives(t.r[1], e))) * 1.0001 + 1e-12);
        }
        let mut of: Vec<usize> = (0..w.things.len()).collect();
        for t in &all {
            if let Some(b) = t.two.filter(|b| w.things[t.one].moves() && w.things[*b].moves()) {
                let (a, b) = (super::root(&mut of, t.one), super::root(&mut of, b));
                of[a] = b;
            }
        }
        let mut driven = vec![false; of.len()];
        for n in cars {
            driven[super::root(&mut of, n)] = true;
        }
        let mut heap = |t: &Touch| super::root(&mut of, t.two.filter(|_| !w.things[t.one].moves()).unwrap_or(t.one));
        all.sort_by_cached_key(&mut heap);
        let mut heaps: Vec<(usize, u8, bool)> = Vec::new();
        let mut last = usize::MAX;
        for (k, t) in all.iter().enumerate() {
            let n = heap(t);
            if n != last {
                heaps.push((0, 0, driven[n]));
                last = n;
            }
            heaps.last_mut().unwrap().0 = k + 1;
        }
        let p = Pushes { all, heaps, enough: 2e-5 * light * FALL * h };
        for t in &p.all {
            for k in 0..3 {
                Self::give(w, t, k, t.push[k]);
            }
        }
        p
    }

    fn give(w: &mut World, t: &Touch, k: usize, by: f64) {
        w.things[t.one].push(t.r[0], t.lines[k] * by);
        if let Some(b) = t.two {
            w.things[b].push(t.r[1], t.lines[k] * -by);
        }
    }

    /// How often to go round: fewer times where there is much to do.
    pub fn rounds(&self) -> usize {
        (6000 / self.all.len().max(1)).clamp(15, 100)
    }

    /// Once round; how much the pushes still changed.
    pub fn round(&mut self, w: &mut World) -> f64 {
        let (mut worst, mut from) = (0.0f64, 0);
        for (to, calm, driven) in &mut self.heaps {
            let heap = &mut self.all[from..*to];
            from = *to;
            // (what lies there and agrees needs no more)
            if *calm > 1 && !*driven {
                continue;
            }
            let most = Self::heap(w, heap);
            *calm = if most < self.enough { *calm + 1 } else { 0 };
            worst = worst.max(most);
        }
        worst
    }

    fn heap(w: &mut World, all: &mut [Touch]) -> f64 {
        let mut most = 0.0f64;
        // (there and back: a push gets through a stack in one go either way)
        all.reverse();
        for t in all {
            let speed = |w: &World, k: usize| w.along(t.one, t.r[0], t.lines[k]) - t.two.map_or(0.0, |b| w.along(b, t.r[1], t.lines[k]));
            let up = (t.push[0] + (t.want - speed(w, 0)) / t.gives[0]).max(0.0);
            let by = up - t.push[0];
            t.push[0] = up;
            Self::give(w, t, 0, by);
            let soft = t.gives[1].max(t.gives[2]);
            let along = (t.push[1] - (speed(w, 1) - t.tread) / soft).clamp(-t.pull, t.pull);
            let side = share([along, t.push[2] - speed(w, 2) / soft], up * t.grip);
            let was = [t.push[1], t.push[2]];
            (t.push[1], t.push[2]) = (side[0], side[1]);
            for k in 0..2 {
                Self::give(w, t, k + 1, side[k] - was[k]);
                most = most.max((side[k] - was[k]).abs());
            }
            most = most.max(by.abs());
        }
        most
    }

    /// Everything moves on.
    pub fn done(self, w: &mut World, h: f64) {
        // (what touches at some corners knocks once)
        let mut last = None;
        for t in &self.all {
            let grams = t.two.map(|b| &w.things[b]).filter(|b| !b.fixed).map_or(f64::MAX, |b| b.grams);
            let a = &w.things[t.one];
            let Some(k) = Knock::new(t.push[0], t.near, if a.fixed { grams } else { grams.min(a.grams) }, false) else { continue };
            match w.knocks.last_mut().filter(|_| last == Some((t.one, t.two))) {
                Some(l) => l.joules += k.joules,
                None => w.knocks.push(k),
            }
            last = Some((t.one, t.two));
        }
        super::heard::loudest(&mut w.knocks);
        // What is hit so hard that it gives way.
        for t in &self.all {
            let Some(b) = t.two else { continue };
            for (n, by) in [(t.one, b), (b, t.one)] {
                if !w.things[by].fixed {
                    w.lean(n, t.lines[0] * t.push[0]);
                }
            }
        }
        let mut breaks: Vec<usize> = Vec::new();
        for t in self.all.iter().filter(|t| t.push[0] > 0.0 && t.near > Breaks::GENTLE) {
            let Some(b) = t.two else { continue };
            for (n, by) in [(t.one, b), (b, t.one)] {
                if w.things[n].breaks.is_some_and(|x| t.near * w.things[by].grams > x.holds) && !w.things[by].fixed && !breaks.contains(&n) {
                    breaks.push(n);
                }
            }
        }
        w.pressed = Pressed::default();
        self.all.iter().for_each(|t| w.pressed.put(t.id, t.seat, t.push));
        for t in w.things.iter_mut().filter(|t| t.moves()) {
            (t.v, t.w) = (t.v.clamp_length_max(2e5), t.w.clamp_length_max(500.0));
            t.at.0 += t.v * h;
            t.at.1 = (DQuat::from_scaled_axis(t.w * h) * t.at.1).normalize();
            let (at, q) = t.since.0;
            let stays = at.distance(t.at.0) + q.angle_between(t.at.1) * t.reach < STILL;
            t.since = if stays { (t.since.0, t.since.1 + h) } else { (t.at, 0.0) };
        }
        // What has lain still for a while falls asleep, unless something that it touches still moves.
        let stirs = |t: &Thing| t.moves() && t.since.1 < SLEEPS;
        let mut near: Vec<bool> = w.things.iter().map(stirs).collect();
        for t in &self.all {
            let Some(b) = t.two else { continue };
            let (x, y) = (stirs(&w.things[t.one]), stirs(&w.things[b]));
            (near[t.one], near[b]) = (near[t.one] || y, near[b] || x);
        }
        for (t, near) in w.things.iter_mut().zip(near) {
            if !near && t.moves() && t.rolls.is_none_or(|r| r.goes == 0.0) {
                (t.asleep, t.v, t.w) = (true, DVec3::ZERO, DVec3::ZERO);
                t.weigh();
            }
        }
        w.carry(h);
        breaks.into_iter().for_each(|n| w.smash(n));
    }
}

/// The corners of a box: half its length and its width, its height, standing on 0.
#[cfg(test)]
pub fn block(half: [f64; 2], high: f64) -> Vec<DVec3> {
    (0..8).map(|k| DVec3::new(if k & 1 > 0 { half[0] } else { -half[0] }, if k & 2 > 0 { -high } else { 0.0 }, if k & 4 > 0 { half[1] } else { -half[1] })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: f64 = 1.0 / 240.0;

    fn run(w: &mut World, seconds: f64) {
        for _ in 0..(seconds / H).round() as usize {
            w.fall(DVec3::Y * FALL, H);
            let mut p = Pushes::new(w, H, std::iter::empty());
            for _ in 0..p.rounds() {
                if p.round(w) < p.enough {
                    break;
                }
            }
            p.done(w, H);
        }
    }

    fn put(w: &mut World, mut t: Thing, at: [f64; 3], yaw: f64) -> usize {
        t.put(DVec3::from_array(at), yaw);
        w.things.push(t);
        w.things.len() - 1
    }

    fn brick() -> Thing {
        Thing::solid(&[block([40.0, 20.0], 24.0)], 2.3, false)
    }

    fn slope(degrees: f64) -> Thing {
        let (l, z) = (400.0, 100.0);
        let up = 2.0 * l * degrees.to_radians().tan();
        Thing::solid(&[vec![DVec3::new(-l, 0.0, -z), DVec3::new(-l, 0.0, z), DVec3::new(l, 0.0, -z), DVec3::new(l, 0.0, z), DVec3::new(l, -up, -z), DVec3::new(l, -up, z)]], 1.0, true)
    }

    #[test]
    fn bricks_fall_and_lie_still_on_each_other() {
        let mut w = World::default();
        for k in 0..6 {
            put(&mut w, brick(), [0.0, -30.0 * k as f64 - 40.0, 0.0], 0.0);
        }
        run(&mut w, 1.5);
        for (k, t) in w.things.iter().enumerate() {
            let want = -24.0 * k as f64 - 12.0;
            assert!((t.at.0.y - want).abs() < 0.5 && t.at.0.x.abs() < 1.0 && (t.at.1 * DVec3::Y).y > 0.9999, "{k}: {:?}", t.at);
            assert!(!t.moves(), "{k} lies still");
        }
        // Whatever takes the lowest away, the others come down.
        w.things[0].put(DVec3::new(500.0, 0.0, 0.0), 0.0);
        w.things[1].wake();
        run(&mut w, 2.0);
        assert!((w.things[5].at.0.y + 24.0 * 4.0 + 12.0).abs() < 0.7, "{}", w.things[5].at.0.y);
    }

    /// What wakes in the middle of a step must not be pushed as though it stood fast.
    #[test]
    fn a_brick_that_is_woken_between_two_others_does_not_shoot_off() {
        for (more, off) in [(0, 0.0), (1, 0.0), (2, 0.0), (3, 0.0), (0, 25.0), (1, 25.0), (2, 25.0), (3, 25.0)] {
            let mut w = World::default();
            // (heavy ones that are awake and lie still, a light one that sleeps, and one that comes flying)
            for k in 0..=more {
                let heavy = put(&mut w, Thing::solid(&[block([60.0, 60.0], 40.0)], 400.0, false), [0.0, 0.0, -120.1 * k as f64], 0.0);
                w.things[heavy].since = (w.things[heavy].at, 1.0);
            }
            let light = put(&mut w, brick(), [off, 0.0, 80.1], 0.0);
            let ram = put(&mut w, Thing::solid(&[block([60.0, 60.0], 40.0)], 400.0, false), [0.0, 0.0, 161.0], 0.0);
            w.things[light].asleep = true;
            w.things[light].weigh();
            w.things[ram].v = DVec3::Z * -1000.0;
            let mut most = 0.0f64;
            for _ in 0..60 {
                run(&mut w, H);
                most = w.things.iter().map(|t| t.v.length()).fold(most, f64::max);
            }
            assert!(most < 1500.0, "{more} {off}: {most}");
        }
    }

    #[test]
    fn what_runs_into_a_heap_throws_nothing_faster_than_it_came() {
        let mut w = World::default();
        for k in 0..48usize {
            let at = [(k % 4) as f64 * 62.0 - 93.0, -30.0 * (k / 8) as f64 - 5.0, (k / 4 % 2) as f64 * 34.0 - 17.0];
            put(&mut w, brick(), at, (k * k % 7) as f64 * 0.21);
        }
        run(&mut w, 3.0);
        assert!(!w.moves(), "they lie there");
        let ram = put(&mut w, Thing::solid(&[block([60.0, 90.0], 60.0)], 240.0, false), [0.0, -2.0, 900.0], 0.0);
        let mut most = 0.0f64;
        for k in 0..12 {
            let side = if k % 2 == 0 { 1.0 } else { -1.0 };
            w.things[ram].put(DVec3::new(k as f64 * 14.0 - 77.0, -2.0, 500.0 * side), 0.0);
            w.things[ram].v = DVec3::Z * -1500.0 * side;
            for _ in 0..90 {
                run(&mut w, H);
                most = w.things.iter().map(|t| t.v.length()).fold(most, f64::max);
            }
        }
        assert!(most < 4000.0, "{most}");
        run(&mut w, 6.0);
        assert!(!w.moves(), "and they come to rest again");
    }

    #[test]
    fn what_stands_on_feet_within_its_width_does_not_walk() {
        // Feet at the corners of a plate that reaches out a little higher up.
        let mut hulls = vec![block([70.0, 110.0], 20.0).into_iter().map(|p| p - DVec3::Y * 2.5).collect::<Vec<_>>()];
        for (x, z) in [(-60.0, -100.0), (-60.0, 95.0), (60.0, -100.0), (60.0, 95.0)] {
            hulls.push(block([3.0, 5.0], 10.0).into_iter().map(|p| p + DVec3::new(x, 0.0, z)).collect());
        }
        let mut w = World::default();
        let mut t = Thing::solid(&hulls, 30.0, false);
        t.put(DVec3::new(0.0, -6.0, 0.0), 0.7);
        w.things.push(t);
        run(&mut w, 0.6);
        let was = w.things[0].at.0;
        run(&mut w, 2.0);
        assert!(w.things[0].at.0.distance(was) < 0.05 && !w.moves(), "{was} {}", w.things[0].at.0);
    }

    #[test]
    fn a_brick_slides_only_where_it_is_steep_and_a_ball_rolls_anywhere() {
        let angle = GRIP.atan().to_degrees();
        for (more, slides) in [(-4.0, false), (4.0, true)] {
            let mut w = World::default();
            let deg = angle + more;
            put(&mut w, slope(deg), [0.0; 3], 0.0);
            let k = put(&mut w, brick(), [200.0, 0.0, 0.0], 0.0);
            let q = DQuat::from_rotation_z(-deg.to_radians());
            let high = (200.0 + 400.0) * deg.to_radians().tan();
            w.things[k].at = (DVec3::new(200.0, -high, 0.0) + q * DVec3::new(0.0, -12.1, 0.0), q);
            let was = w.things[k].at.0;
            run(&mut w, 0.4);
            assert_eq!(w.things[k].at.0.distance(was) > 20.0, slides, "{deg}: {}", w.things[k].at.0.distance(was));
        }
        // A ball that rolls gets five sevenths of what it would sliding.
        let mut w = World::default();
        put(&mut w, slope(10.0), [0.0; 3], 0.0);
        let (sin, r) = (10f64.to_radians().sin(), 30.0);
        let k = put(&mut w, Thing::ball(r, 20.0), [200.0, -600.0 * 10f64.to_radians().tan() - r * (1.0 / 10f64.to_radians().cos() - 1.0), 0.0], 0.0);
        run(&mut w, 0.5);
        let gone = (200.0 - w.things[k].at.0.x) / 10f64.to_radians().cos();
        let want = 0.5 * 5.0 / 7.0 * FALL * sin * 0.25;
        assert!((gone / want - 1.0).abs() < 0.06, "{gone} {want}");
        // Dropped it bounces.
        let mut w = World::default();
        let k = put(&mut w, Thing::ball(r, 20.0), [0.0, -300.0, 0.0], 0.0);
        let mut top = 0.0f64;
        let mut down = false;
        for _ in 0..200 {
            run(&mut w, H);
            down |= w.things[k].v.y < -10.0;
            if down {
                top = top.max(-w.things[k].depth());
            }
        }
        assert!((top / 300.0 - BOUNCE * BOUNCE).abs() < 0.05, "{top}");
    }

    #[test]
    fn nothing_goes_through_a_wall_however_fast() {
        let mut w = World::default();
        put(&mut w, Thing::solid(&[block([4.0, 200.0], 200.0)], 1.0, true), [0.0; 3], 0.0);
        let k = put(&mut w, brick(), [300.0, -80.0, 0.0], 0.3);
        w.things[k].v.x = -9000.0;
        run(&mut w, 0.4);
        assert!(w.things[k].at.0.x > 4.0, "{}", w.things[k].at.0.x);
    }

    /// How long a wall of bricks takes that falls over; for reports only.
    #[test]
    #[ignore]
    fn how_fast() {
        let mut w = World::default();
        for row in 0..8 {
            for k in 0..8 {
                put(&mut w, brick(), [81.0 * k as f64 + if row % 2 == 1 { 40.0 } else { 0.0 }, -24.1 * row as f64, 0.0], 0.0);
            }
        }
        for t in &mut w.things {
            t.v.z = -t.at.0.y * 4.0;
        }
        let at = std::time::Instant::now();
        let mut worst = 0.0f64;
        for _ in 0..240 {
            let one = std::time::Instant::now();
            run(&mut w, H);
            worst = worst.max(one.elapsed().as_secs_f64());
        }
        println!("{} bricks: {:.3} ms a step, at worst {:.3}", w.things.len(), at.elapsed().as_secs_f64() * 1000.0 / 240.0, worst * 1000.0);
    }
}
