//! Driving a model: every body of a mechanism, its frame too, has its real weight, stands on an endless floor and is
//! pushed by motors as strong as the real ones. Each step looks for the speeds that all joints, gears, springs and
//! motors agree on (as Movement does, but with weights that resist), then for what the floor pushes back: wheels and
//! corners press on it, and hold sideways only as hard as their rubber or plastic grips.
//!
//! Lengths in LDU (y down, the floor at y = 0), weights in grams, time in seconds.

use super::heard::Knock;
use super::hulls::solid;
use super::things::{Breaks, Lump, Piece, Pressed, Place, Pushes, Thing, World, across, heap, on_floor, outside};
use super::*;
use crate::ldraw::Aabb;
use glam::DMat3;

/// How fast things fall, a newton and a newton centimetre.
pub const FALL: f64 = 24525.0;
const N: f64 = 2.5e6;
const NCM: f64 = N * 25.0;
const STEP: f64 = 1.0 / 240.0;
/// How firmly joints and gears hold (grams), and pins with friction.
const FIRM: f64 = 1e7;
const HOLD: f64 = 1e5;
/// How much of what has come apart comes together again in one step.
const MEND: f64 = 0.2;
/// How well rubber and plastic grip the floor. (Soft rubber on a dry floor 0.85, hard plastic 0.3.)
const RUBBER: f64 = 0.85;
const PLASTIC: f64 = 0.3;
/// The same for the links of a track, whose ribs dig in.
const CLEATS: f64 = 0.5;
/// The same for a ball that rolls whichever way it is pushed.
const ROLLS: f64 = 0.03;
/// A wheel that rolls creeps a little under what it pushes with: at this share of its speed it pushes as hard as it can.
/// (That lets a car round a bend whose axle turns both wheels alike.)
const CREEP: f64 = 0.15;
/// How far its share of the weight presses a tyre in, and what drags on the floor. Without it four wheels would stand as a
/// stiff table does: on three legs, or on whichever they like.
const SINKS: f64 = 0.05;
/// What it takes to turn an axle in its hole, a pin with friction that something moves, and one that nothing moves.
const AXLE: f64 = 0.08 * NCM;
const ROUGH: f64 = 0.4 * NCM;
const STUCK: f64 = 60.0 * NCM;
/// How hard a driving ring is to push.
const SLIDES: f64 = 0.5 * N;
/// At most so many places where it touches things count.
const BUMPS: usize = 32;

/// Turns a minute with nothing to push, and the newton centimetres at which it stops, by the number of a motor's part.
/// The first four as measured by others (Philo's comparison); the rest about right.
fn strength(name: &str, servo: bool) -> (f64, f64) {
    match number(name).trim_start_matches("bl_").split('c').next().unwrap_or_default() {
        "58120" => (405.0, 11.0),
        "99499" => (390.0, 18.0),
        "58121" => (220.0, 40.0),
        "54675" | "54696" | "54696p01" => (175.0, 40.0),
        "68488" => (185.0, 18.0),
        "21980" => (380.0, 15.0),
        "26913" => (255.0, 15.0),
        "26910" => (200.0, 15.0),
        "bb0959" => (315.0, 30.0),
        "bb0960" => (330.0, 40.0),
        "95658" => (175.0, 43.0),
        "99455" => (260.0, 15.0),
        "53787" => (170.0, 50.0),
        "71427" | "74569" => (360.0, 6.0),
        "47154" => (480.0, 9.0),
        "42908" => (1200.0, 10.0),
        "87577" => (420.0, 5.0),
        "87574" | "2894" => (1500.0, 3.5),
        "99498" => (60.0, 25.0),
        _ if servo => (60.0, 10.0),
        _ => (150.0, 10.0),
    }
}

/// One body: its weight, how it resists turning (in its own frame, about its middle), and how it moves.
#[derive(Clone)]
pub(super) struct Rigid {
    pub(super) mass: f64,
    inertia: DMat3,
    /// The middle of its weight, in the body's frame.
    pub(super) com: DVec3,
    pub(super) v: DVec3,
    pub(super) w: DVec3,
    /// The points on it that could touch the floor, and how far the farthest is from its middle.
    corners: Vec<DVec3>,
    reach: f64,
    /// Places all over its underside, which a hill can touch between those points.
    belly: Vec<DVec3>,
}

impl Rigid {
    /// How it turns on by itself: its swing stays, so what spins fast holds against being tipped. (Worked out with how it
    /// ends, as the solver does: whatever spins, that never makes it faster.)
    fn free(&self, rot: DQuat, h: f64) -> DVec3 {
        let cross = |v: DVec3| DMat3::from_cols(DVec3::new(0.0, v.z, -v.y), DVec3::new(-v.z, 0.0, v.x), DVec3::new(v.y, -v.x, 0.0));
        let w = rot.inverse() * self.w;
        let swing = self.inertia * w;
        let by = (self.inertia + (cross(w) * self.inertia - cross(swing)) * h).inverse() * (w.cross(swing) * h);
        if by.is_finite() { rot * (w - by) } else { self.w }
    }
}

/// A round part that rolls: its middle and axis in the frame of its body.
#[derive(Clone)]
pub(super) struct Wheel {
    pub(super) body: usize,
    pub(super) at: DVec3,
    pub(super) axis: DVec3,
    pub(super) radius: f64,
    half: f64,
    grip: f64,
    /// What it carries (grams) and how fast it slides over the floor.
    pub(super) load: f64,
    pub(super) slides: f64,
}

/// A wheel that touches the ground: where, which way it rolls and its axle lies, half the width and the length of what
/// touches, how fast it slides there (metres a second), its share of the weight, and what is under it (`things::GRIPS`).
#[derive(Clone, Copy, Debug)]
pub struct Skid {
    pub at: DVec3,
    pub way: DVec3,
    pub axis: DVec3,
    pub half: f64,
    pub long: f64,
    pub slides: f64,
    pub share: f64,
    pub on: u8,
}

impl Wheel {
    pub(super) fn tyre(&self) -> bool {
        self.grip > PLASTIC
    }
}

/// A ball that a robot rolls on: its middle in the frame of its body, and what it carries.
#[derive(Clone)]
struct Ball {
    body: usize,
    at: DVec3,
    radius: f64,
    load: f64,
}

/// A chain that it can stand on: its outside where its links hang together as it is built (in the frame of its body),
/// with the way it goes there and the way out; half its width, and what it carries.
#[derive(Clone)]
struct Track {
    belt: usize,
    outside: Arc<Vec<[DVec3; 3]>>,
    half: f64,
    grip: f64,
    load: f64,
}

/// What carries the outside of a chain along: its gear, how fast it goes there for how that turns in the frame.
#[derive(Clone, Copy)]
struct Along {
    track: usize,
    gear: usize,
    way: DVec3,
    turn: DVec3,
}

/// A joint that turns with friction: how hard, how the second body stood to the first when it last held, and how fast it slips.
#[derive(Clone)]
pub(super) struct Rub {
    pub(super) joint: usize,
    most: f64,
    /// Only about this line of the first body (a ball's: it lets the springs work, but holds the steering).
    about: Option<DVec3>,
    pub(super) rest: DQuat,
    pace: f64,
}

#[derive(Clone)]
pub(super) struct Power {
    /// Radians a second, and torque.
    pub(super) free: f64,
    stall: f64,
    /// How fast it turned last, how far off it was, and how many outputs it has.
    pub(super) pace: f64,
    pub(super) off: f64,
    outs: f64,
    /// How much of its strength it needs (0 to 1).
    pub(super) works: f64,
}

/// What of a body touches a thing.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Tread {
    Wheel(usize),
    Track(usize),
    Ball,
    Plain,
}

/// The thing that a place of the car touches: where from its middle, and what tells the place in the next step.
#[derive(Clone, Copy)]
struct Hit {
    thing: usize,
    r: DVec3,
    key: u64,
    seat: DVec3,
}

/// Where something touches the floor or a thing.
#[derive(Clone, Copy)]
struct Contact {
    body: usize,
    wheel: Option<usize>,
    belt: Option<Along>,
    hit: Option<Hit>,
    /// Which way it is pushed, and the two ways across that.
    lines: [DVec3; 3],
    /// The number of the place among all that may touch, to find it again in the next step.
    id: usize,
    r: DVec3,
    gap: f64,
    grip: f64,
    /// How fast it slides for each push (LDU a second for a gram as fast), because it rolls.
    creep: f64,
}

impl Contact {
    /// How fast its place goes along one of its lines, when the bodies go like that.
    fn goes(&self, v: &[(DVec3, DVec3)], line: usize) -> f64 {
        let own = v[self.body].0 + v[self.body].1.cross(self.r);
        (own + self.belt.map_or(DVec3::ZERO, |b| b.way * b.turn.dot(v[b.gear].1 - v[self.body].1))).dot(self.lines[line])
    }
}

#[derive(Clone)]
pub struct Car {
    pub(super) mech: Mechanism,
    /// Its parts, and which of the model's these are.
    pub(super) inst: Arc<Vec<Instance>>,
    pub parts: Arc<Vec<usize>>,
    pub(super) rigid: Vec<Rigid>,
    pub(super) wheels: Vec<Wheel>,
    balls: Vec<Ball>,
    tracks: Vec<Track>,
    pub(super) rubs: Vec<Rub>,
    pub(super) power: Vec<Power>,
    matrix: Blocks,
    /// What pressed on the floor in the last step, and on things.
    pressed: HashMap<usize, [f64; 3]>,
    leaned: Pressed,
    /// The solids of each body from the middle of its weight and how far they reach, and what each is.
    solids: Arc<Vec<(Vec<Piece>, f64)>>,
    treads: Arc<Vec<Vec<Tread>>>,
    /// What else is on the floor.
    pub world: World,
    /// How far it was moved from where the model has it when it was first put down.
    pub shift: DVec3,
    /// How long the last step was.
    pub(super) step: f64,
    /// The way it drives, in the model's frame, and how it stands when it is put down.
    pub ahead: DVec3,
    /// How much stronger and faster than real its motors are.
    pub boost: f64,
    /// How many of its wheels only touch it: they are on nothing that holds them.
    pub loose_wheels: usize,
    /// Which way and how hard things fall.
    fall: DVec3,
    /// Whether a crash is looked out for (`breaks.rs`), and the last one, until it is taken.
    pub brittle: bool,
    pub crash: Option<super::breaks::Crash>,
    /// What pushed it a moment ago: the body, the place and how hard. The worst of that in this crash, and how its
    /// bodies went before.
    pub(super) felt: Vec<(usize, DVec3, DVec3)>,
    pub(super) worst: Option<super::breaks::Crash>,
    pub(super) calm: Vec<(DVec3, DVec3)>,
    /// What it knocked against since that was last asked for, and how hard its plastic drags (see `heard.rs`).
    pub(super) knocks: Vec<Knock>,
    pub(super) drags: f64,
    /// What it broke through in this step.
    kicks: Vec<Kick>,
}

/// Something gave way: which body hit it where, which way and how hard that pushes back, and how hard the car itself
/// is hit by it (grams times LDU a second).
#[derive(Clone, Copy)]
struct Kick {
    body: usize,
    r: DVec3,
    way: DVec3,
    near: f64,
    push: f64,
    hurts: f64,
}

/// Faster than this (LDU a second) even a light car breaks through anything that can break.
const HARDEST: f64 = 900.0;

/// What a motor is told.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Order {
    /// How hard to run (-1 to 1), or for a servo the angle to go to (radians from how it is built).
    pub to: f64,
    /// Whether it holds where it is while it isn't told to run, instead of running out.
    pub hold: bool,
}

/// How far a motor has to bring the car (LDU), or to turn it (degrees), to count as driving it.
pub const AHEAD: f64 = 10.0;
/// How long it gets for that at first (seconds).
pub const TRIAL: f64 = 0.8;
pub const ROUND: f64 = 8.0;

/// What a motor is good for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Job {
    /// Its outputs are held by its own parts, or turn nothing.
    Nothing,
    /// It moves the car: ahead (or back) and round to the right (or left), when it runs forwards.
    Drives { ahead: f64, right: f64 },
    /// It steers: to this angle for full right, and this for full left.
    Steers { right: f64, left: f64 },
    /// It moves something else.
    Other,
}

// ---------------------------------------------------------------- equations

type Block = [f64; 36];
type Six = [f64; 6];

/// The equations between bodies that are joined: a matrix in blocks of six by six, and only those that aren't zero.
/// Which these are stays the same, so what to do is worked out once.
#[derive(Clone)]
struct Blocks {
    /// The row of each body.
    row: Vec<usize>,
    /// For each column the blocks below its diagonal: their row and number.
    below: Vec<Vec<(usize, usize)>>,
    /// For each column what is taken off which block when it is done: the product of two of its blocks.
    then: Vec<Vec<[usize; 3]>>,
    /// The blocks on the diagonal come first.
    data: Vec<Block>,
    y: Vec<Six>,
}

impl Blocks {
    fn new(n: usize, pairs: &[[usize; 2]]) -> Blocks {
        let mut next: Vec<HashSet<usize>> = vec![HashSet::new(); n];
        for &[a, b] in pairs.iter().filter(|p| p[0] != p[1]) {
            next[a].insert(b);
            next[b].insert(a);
        }
        // The one with the fewest neighbours first: then the least fills up.
        let (mut row, mut left): (Vec<usize>, Vec<usize>) = (vec![0; n], (0..n).collect());
        let mut order = Vec::new();
        while let Some(k) = (0..left.len()).min_by_key(|k| (next[left[*k]].len(), left[*k])) {
            let b = left.swap_remove(k);
            row[b] = order.len();
            let near: Vec<usize> = std::mem::take(&mut next[b]).into_iter().collect();
            for a in &near {
                next[*a].remove(&b);
                next[*a].extend(near.iter().filter(|c| *c != a));
            }
            order.push(near);
        }
        let mut data = n;
        let below: Vec<Vec<(usize, usize)>> = order
            .iter()
            .map(|near| {
                let mut rows: Vec<usize> = near.iter().map(|b| row[*b]).collect();
                rows.sort();
                rows.into_iter().map(|r| (r, { data += 1; data - 1 })).collect()
            })
            .collect();
        let slot = |r: usize, c: usize| if r == c { r } else { below[c].iter().find(|x| x.0 == r).unwrap().1 };
        let then = below.iter().map(|rows| rows.iter().enumerate().flat_map(|(k, &(r, a))| rows[..=k].iter().map(move |&(c, b)| (r, c, a, b))).map(|(r, c, a, b)| [a, b, slot(r, c)]).collect()).collect();
        Blocks { row, below, then, data: vec![[0.0; 36]; data], y: vec![[0.0; 6]; n] }
    }

    fn clear(&mut self) {
        self.data.iter_mut().for_each(|b| *b = [0.0; 36]);
        self.y.iter_mut().for_each(|b| *b = [0.0; 6]);
    }

    /// One wish: how it changes with the speed and the turning of some bodies, what it should be and its weight.
    fn wish(&mut self, parts: &[(usize, DVec3, DVec3)], want: f64, weight: f64) {
        for (k, &(a, v, w)) in parts.iter().enumerate() {
            let (ra, x) = (self.row[a], six(v, w / ARM));
            for i in 0..6 {
                self.y[ra][i] += weight * want * x[i];
            }
            for &(b, v, w) in &parts[..=k] {
                let (rb, z) = (self.row[b], six(v, w / ARM));
                let (low, high, slot) = match ra.cmp(&rb) {
                    std::cmp::Ordering::Equal => (&x, &z, ra),
                    std::cmp::Ordering::Greater => (&x, &z, self.below[rb].iter().find(|s| s.0 == ra).unwrap().1),
                    std::cmp::Ordering::Less => (&z, &x, self.below[ra].iter().find(|s| s.0 == rb).unwrap().1),
                };
                let to = &mut self.data[slot];
                for i in 0..6 {
                    for j in 0..6 {
                        to[i * 6 + j] += weight * low[i] * high[j];
                    }
                }
            }
        }
    }

    /// Splits the matrix into a triangle and its mirror image.
    fn split(&mut self) {
        for c in 0..self.below.len() {
            let d = &mut self.data[c];
            for i in 0..6 {
                for j in 0..=i {
                    let mut x = d[i * 6 + j];
                    for k in 0..j {
                        x -= d[i * 6 + k] * d[j * 6 + k];
                    }
                    d[i * 6 + j] = if i == j { x.max(1e-9).sqrt() } else { x / d[j * 6 + j] };
                }
            }
            let d = *d;
            for &(_, s) in &self.below[c] {
                let b = &mut self.data[s];
                for r in 0..6 {
                    for i in 0..6 {
                        let mut x = b[r * 6 + i];
                        for k in 0..i {
                            x -= b[r * 6 + k] * d[i * 6 + k];
                        }
                        b[r * 6 + i] = x / d[i * 6 + i];
                    }
                }
            }
            for &[a, b, to] in &self.then[c] {
                let (a, b) = (self.data[a], self.data[b]);
                let t = &mut self.data[to];
                for i in 0..6 {
                    for j in 0..6 {
                        let mut x = 0.0;
                        for k in 0..6 {
                            x += a[i * 6 + k] * b[j * 6 + k];
                        }
                        t[i * 6 + j] -= x;
                    }
                }
            }
        }
    }

    /// The first half of solving for `y`, from row `from` on (nothing is above it); `on`: the rows that aren't zero.
    fn down(&self, y: &mut [Six], from: usize, on: &mut Vec<usize>) {
        for c in from..y.len() {
            if y[c] == [0.0; 6] {
                continue;
            }
            on.push(c);
            let d = &self.data[c];
            for i in 0..6 {
                let mut x = y[c][i];
                for k in 0..i {
                    x -= d[i * 6 + k] * y[c][k];
                }
                y[c][i] = x / d[i * 6 + i];
            }
            let x = y[c];
            for &(r, s) in &self.below[c] {
                let b = &self.data[s];
                for i in 0..6 {
                    for k in 0..6 {
                        y[r][i] -= b[i * 6 + k] * x[k];
                    }
                }
            }
        }
    }

    /// The other half.
    fn up(&self, y: &mut [Six]) {
        for c in (0..y.len()).rev() {
            let mut x = y[c];
            for &(r, s) in &self.below[c] {
                let b = &self.data[s];
                for k in 0..6 {
                    for i in 0..6 {
                        x[i] -= b[k * 6 + i] * y[r][k];
                    }
                }
            }
            let d = &self.data[c];
            for i in (0..6).rev() {
                for k in i + 1..6 {
                    x[i] -= d[k * 6 + i] * x[k];
                }
                x[i] /= d[i * 6 + i];
            }
            y[c] = x;
        }
    }
}

/// A push sideways, but no harder than `can`.
pub fn share(side: [f64; 2], can: f64) -> [f64; 2] {
    let len = side[0].hypot(side[1]);
    if len > can { side.map(|x| x * can / len) } else { side }
}

fn six(v: DVec3, w: DVec3) -> Six {
    [v.x, v.y, v.z, w.x, w.y, w.z]
}

// ---------------------------------------------------------------- how a car is made

/// A part that is round about one of its axes: its middle, that axis, how far it reaches and half as wide as it treads.
fn round(g: &crate::ldraw::PartGeom) -> Option<(Vec3, Vec3, f32, f32)> {
    let b = g.body();
    let (mid, size) = (b.center(), b.max - b.min);
    [2, 0, 1].into_iter().find_map(|k| {
        let (u, v) = ((k + 1) % 3, (k + 2) % 3);
        if (size[u] - size[v]).abs() > 0.03 * size[u].max(size[v]) || size[u] < 8.0 {
            return None;
        }
        let all = || g.tris.iter().flat_map(|t| t.0).map(|p| p - mid).map(|p| (p[u].hypot(p[v]), p[v].atan2(p[u]), p[k].abs()));
        let far = all().map(|p| p.0).fold(0.0, f32::max);
        let mut seen = [false; 12];
        let mut half = 0.0f32;
        for (r, way, along) in all().filter(|p| p.0 > 0.96 * far) {
            seen[((way / std::f32::consts::TAU).rem_euclid(1.0) * 12.0) as usize % 12] = true;
            if r > 0.985 * far {
                half = half.max(along);
            }
        }
        (seen.iter().filter(|s| **s).count() >= 11).then_some((mid, Vec3::AXES[k], far, half))
    })
}

/// Whether a wheel treads on rubber: a tyre, or a wheel that has one on.
fn rubber(desc: &str) -> bool {
    desc.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "tyre" | "tire" | "tyres" | "tires"))
}

/// The parts of the car among all in `inst`: what hangs together with a motor (or else the most parts), and what
/// lies against that; and how many wheels only do the latter. Other things that stand about are not part of it.
pub(super) fn own(lib: &mut Library, inst: &[Instance]) -> (Vec<usize>, usize) {
    let mut of: Vec<usize> = (0..inst.len()).collect();
    let links = links(lib, inst, &[], &[]);
    let mut teeth: Vec<(usize, Ring)> = Vec::new();
    for (p, i) in inst.iter().enumerate() {
        let on = |r: Ring| Ring { at: i.m.transform_point3(r.at), axis: i.m.transform_vector3(r.axis).normalize_or_zero(), ..r };
        teeth.extend(rings(lib, &i.name).into_iter().filter(|r| !r.drives()).map(|r| (p, on(r))));
    }
    let racks = hanging(&teeth, &links).into_iter().map(|(r, g)| [teeth[r].0, teeth[g].0]);
    let chains = chains(inst, &teeth).into_iter().flat_map(|(run, on)| on.into_iter().map(move |g| [run.parts[0], g.0]));
    for [a, b] in links.iter().map(|l| l.parts).chain(racks).chain(chains) {
        let (a, b) = (root(&mut of, a), root(&mut of, b));
        of[a] = b;
    }
    let of: Vec<usize> = (0..inst.len()).map(|k| root(&mut of, k)).collect();
    let mut much: HashMap<usize, (usize, usize)> = HashMap::new();
    for (k, i) in inst.iter().enumerate() {
        let e = much.entry(of[k]).or_default();
        *e = (e.0 + rings(lib, &i.name).iter().filter(|r| r.drives()).count() + lib.own_wheels(&i.name).0.len(), e.1 + 1);
    }
    let Some(first) = (0..inst.len()).map(|k| of[k]).max_by_key(|r| (much[r].0.min(1), much[r].1, usize::MAX - r)) else { return (vec![], 0) };
    let boxes: Vec<Aabb> = inst.iter().map(|i| lib.part(&i.name).body().transformed(&i.m)).collect();
    let meet = |a: &Aabb, b: &Aabb| a.min.cmple(b.max + Vec3::ONE).all() && b.min.cmple(a.max + Vec3::ONE).all();
    // What it stands on is not part of it.
    let floor = (0..inst.len()).filter(|k| of[*k] == first && is_wheel(&lib.description(&inst[*k].name))).map(|k| boxes[k].max.y).fold(f32::MIN, f32::max);
    let mut above: HashSet<usize> = (0..inst.len()).filter(|k| floor == f32::MIN || boxes[*k].min.y < floor - 3.0).map(|k| of[k]).collect();
    above.insert(first);
    let mut on: HashSet<usize> = HashSet::from([first]);
    // (a cable goes with what it is plugged into, wherever it hangs)
    let cables = if inst.iter().any(|i| crate::flex::cable_kind(&i.name).is_some()) { crate::wiring::Wiring::new(lib, inst, &[]).cables } else { vec![] };
    loop {
        cables.iter().filter(|c| c.ends.iter().flatten().any(|e| on.contains(&of[*e]))).map(|c| of[c.part]).collect::<Vec<_>>().into_iter().for_each(|c| drop(on.insert(c)));
        let more: Vec<usize> = (0..inst.len()).filter(|k| !on.contains(&of[*k]) && above.contains(&of[*k]) && (0..inst.len()).any(|o| on.contains(&of[o]) && meet(&boxes[*k], &boxes[o]))).map(|k| of[k]).collect();
        if more.is_empty() {
            let parts: Vec<usize> = (0..inst.len()).filter(|k| on.contains(&of[*k])).collect();
            let loose = parts.iter().filter(|k| of[**k] != first && is_wheel(&lib.description(&inst[**k].name))).count();
            return (parts, loose);
        }
        on.extend(more);
    }
}

/// The parts that are not among the car's `own`, by what hangs together or lies in each other.
pub fn apart(lib: &mut Library, inst: &[Instance], own: &[usize]) -> Vec<Vec<usize>> {
    let own: HashSet<usize> = own.iter().copied().collect();
    let rest: Vec<usize> = (0..inst.len()).filter(|k| !own.contains(k)).collect();
    let parts: Vec<Instance> = rest.iter().map(|k| inst[*k].clone()).collect();
    let mut of: Vec<usize> = (0..parts.len()).collect();
    let boxes: Vec<Aabb> = parts.iter().map(|i| lib.part(&i.name).body().transformed(&i.m)).collect();
    let deep = |a: usize, b: usize| (boxes[a].max.min(boxes[b].max) - boxes[a].min.max(boxes[b].min)).cmpgt(Vec3::splat(1.5)).all();
    let inside = (0..parts.len()).flat_map(|a| (a + 1..parts.len()).map(move |b| [a, b])).filter(|p| deep(p[0], p[1]));
    for [a, b] in links(lib, &parts, &[], &[]).iter().map(|l| l.parts).chain(inside).collect::<Vec<[usize; 2]>>() {
        let (a, b) = (root(&mut of, a), root(&mut of, b));
        of[a] = b;
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for (k, i) in rest.iter().enumerate() {
        groups.entry(root(&mut of, k)).or_default().push(*i);
    }
    groups.into_values().collect()
}

/// Ways to look, evenly all round.
fn ways(n: usize) -> impl Iterator<Item = Vec3> {
    (0..n).map(move |k| {
        let y = 1.0 - 2.0 * (k as f32 + 0.5) / n as f32;
        let (r, a) = ((1.0 - y * y).sqrt(), k as f32 * 2.399_963);
        Vec3::new(r * a.cos(), y, r * a.sin())
    })
}

/// Of these points those that stand out farthest one way or another.
pub fn outermost(points: &[Vec3], n: usize) -> Vec<Vec3> {
    let mut out: Vec<Vec3> = Vec::new();
    for w in ways(n) {
        if let Some(p) = points.iter().max_by(|a, b| a.dot(w).total_cmp(&b.dot(w))) {
            if !out.iter().any(|q| q.distance(*p) < 0.5) {
                out.push(*p);
            }
        }
    }
    out
}

/// Where lines from below meet a body, about one a stud.
fn belly(solids: &[Piece], r: &Rigid) -> Vec<DVec3> {
    let (low, high) = r.corners.iter().map(|c| *c - r.com).fold((DVec3::MAX, DVec3::MIN), |(a, b), p| (a.min(p), b.max(p)));
    let wide = high - low;
    if solids.is_empty() || wide.x < 30.0 && wide.z < 30.0 {
        return vec![];
    }
    let count = |x: f64| ((x / 20.0).ceil() as usize).clamp(1, 12);
    let (n, m) = (count(wide.x), count(wide.z));
    let spots = (0..n * m).map(|k| [(k % n) as f64 + 0.5, (k / n) as f64 + 0.5]).map(|[x, z]| DVec3::new(low.x + x * wide.x / n as f64, high.y + 10.0, low.z + z * wide.z / m as f64));
    spots.filter_map(|p| super::things::hit(solids, (DVec3::ZERO, DQuat::IDENTITY), p, DVec3::NEG_Y).map(|far| p - DVec3::Y * far + r.com)).collect()
}

/// What a part weighs, where its middle is and how it resists turning about that: as a box of its size does.
pub fn lump(g: &crate::ldraw::PartGeom, m: &Mat4, grams: f64) -> Lump {
    let b = g.body();
    let sq = (b.max - b.min).max(Vec3::splat(2.0)).as_dvec3().powf(2.0);
    let own = DMat3::from_diagonal(DVec3::new(sq.y + sq.z, sq.x + sq.z, sq.x + sq.y) * (grams / 12.0));
    let turn = DMat3::from_mat4(m.as_dmat4());
    (grams, m.transform_point3(b.center()).as_dvec3(), turn * own * turn.transpose())
}

/// The same, as solid as these boxes: so many parts would be too much to look at each.
pub fn thing_in(lib: &mut Library, inst: &[Instance], weights: &crate::clutch::Weights, boxes: &[Vec<DVec3>]) -> Thing {
    let of = |i: &Instance| {
        let g = lib.part(&i.name);
        let b = g.body();
        lump(&g, &i.m, crate::clutch::grams(lib, weights, &i.name, b.max - b.min) as f64)
    };
    let lumps: Vec<Lump> = inst.iter().map(of).collect();
    Thing::of(boxes.iter().filter_map(|b| Piece::around(b)).collect(), boxes.concat(), &lumps, false)
}

/// Parts that hang together as one thing on the floor, seen from where the model has them.
pub fn thing(lib: &mut Library, inst: &[Instance], weights: &crate::clutch::Weights, fixed: bool) -> Thing {
    let (mut pieces, mut points, mut lumps) = (Vec::new(), Vec::new(), Vec::new());
    let only_cables = inst.iter().all(|i| crate::flex::is_flex(&i.name));
    for i in inst {
        let g = lib.part(&i.name);
        let b = g.body();
        lumps.push(lump(&g, &i.m, crate::clutch::grams(lib, weights, &i.name, b.max - b.min) as f64));
        // (a cable that lies about by itself is something; on anything else it gives way)
        if crate::flex::is_flex(&i.name) && !only_cables {
            continue;
        }
        for h in &solid(&g).lots {
            let p: Vec<DVec3> = h.iter().map(|p| i.m.transform_point3(*p).as_dvec3()).collect();
            pieces.extend(Piece::around(&p).map(|x| (x, ())));
            points.extend(p);
        }
    }
    Thing::of(outside(pieces).into_iter().map(|p| p.0).collect(), points, &lumps, fixed)
}

impl Track {
    /// Chain `n` of a mechanism, whose body is seen from `from`.
    fn new(lib: &mut Library, inst: &[Instance], n: usize, b: &Belt, from: DVec3) -> Track {
        let axis = b.axis();
        let count = b.run.at.len();
        let at: Vec<DVec3> = b.run.at.iter().map(|p| p.as_dvec3()).collect();
        let mid = at.iter().sum::<DVec3>() / count as f64;
        // How far each link reaches out, with what is on it.
        let mut deep = vec![0.0f64; count];
        let (mut half, mut soft) = (0.0f64, false);
        for &(p, link) in &b.parts {
            let g = lib.part(&inst[p].name);
            soft |= rubber(&lib.description(&inst[p].name)) || lib.description(&inst[p].name).to_lowercase().contains("rubber");
            let out = (at[(link + 1) % count] - at[link]).normalize_or_zero().cross(axis);
            for q in g.tris.iter().flat_map(|t| t.0).map(|q| inst[p].m.transform_point3(q).as_dvec3()) {
                deep[link] = deep[link].max((q - at[link]).dot(out));
                half = half.max((q - mid).dot(axis).abs());
            }
        }
        let place = |k: usize| {
            let way = (at[(k + 1) % count] - at[(k + count - 1) % count]).normalize_or_zero();
            let out = way.cross(axis);
            [at[k] + out * deep[k].max(deep[(k + count - 1) % count]) - from, way, out]
        };
        Track { belt: n, outside: Arc::new((0..count).map(place).collect()), half, grip: if soft { RUBBER } else { CLEATS }, load: 0.0 }
    }
}

impl Car {
    /// The model as something to drive; None when it is empty. `weights`: what each part weighs.
    pub fn new(lib: &mut Library, inst: &[Instance], weights: &crate::clutch::Weights) -> Option<Car> {
        let (parts, loose_wheels) = own(lib, inst);
        Car::of(lib, inst, parts, loose_wheels, weights)
    }

    /// One of these `parts` only.
    pub(super) fn of(lib: &mut Library, inst: &[Instance], parts: Vec<usize>, loose_wheels: usize, weights: &crate::clutch::Weights) -> Option<Car> {
        let inst: &[Instance] = &parts.iter().map(|k| inst[*k].clone()).collect::<Vec<_>>();
        if inst.is_empty() {
            return None;
        }
        let mech = Mechanism::build(lib, inst, &[], true)?;
        let n = mech.bodies.len();
        // What each body is made of: a part, or one of the pieces that move in it.
        let mut made: Vec<(usize, String, Mat4, f64)> = Vec::new();
        for (k, i) in inst.iter().enumerate() {
            let b = lib.part(&i.name).body();
            let grams = crate::clutch::grams(lib, weights, &i.name, b.max - b.min) as f64;
            match mech.inside.iter().find(|x| x.part == k) {
                Some(x) if x.what.driven() => {
                    // Each piece of a robot weighs as much as its size says.
                    let much = |b: Aabb| (b.max - b.min).max(Vec3::ONE).as_dvec3().element_product();
                    let sizes: Vec<f64> = x.what.groups.iter().map(|g| much(lib.part(&g[0].name).body())).collect();
                    let all: f64 = sizes.iter().sum();
                    made.extend(x.what.groups.iter().enumerate().map(|(g, p)| (mech.of[x.number(g)], p[0].name.clone(), i.m, grams * sizes[g] / all)));
                }
                Some(x) => {
                    let all = x.what.groups.iter().map(|g| g.len()).sum::<usize>().max(1) as f64;
                    for (g, pieces) in x.what.groups.iter().enumerate() {
                        made.extend(pieces.iter().map(|p| (mech.of[x.number(g)], p.name.clone(), i.m * p.m, grams / all)));
                    }
                }
                None => made.push((mech.of[k], i.name.clone(), i.m, grams)),
            }
        }
        let mut rigid = vec![Rigid { mass: 0.0, inertia: DMat3::ZERO, com: DVec3::ZERO, v: DVec3::ZERO, w: DVec3::ZERO, corners: vec![], reach: 0.0, belly: vec![] }; n];
        let mut lumps: Vec<(usize, f64, DVec3, DMat3)> = Vec::new();
        let mut points: Vec<Vec<Vec3>> = vec![vec![]; n];
        let mut wheels: Vec<Wheel> = Vec::new();
        // (chains stand on their outside, wherever their links are)
        let on_belt: Vec<(&str, Mat4)> = mech.belts.iter().flat_map(|b| b.parts.iter().map(|p| (inst[p.0].name.as_str(), inst[p.0].m))).collect();
        // The solids of each body, seen from `from`.
        let mut skin: Vec<Vec<(Piece, Tread)>> = vec![vec![]; n];
        for (body, name, m, grams) in &made {
            let g = lib.part(name);
            let from = mech.bodies[*body].from;
            let (grams, at, own) = lump(&g, m, *grams);
            lumps.push((*body, grams, at - from, own));
            if on_belt.iter().any(|p| p.0 == name && p.1 == *m) {
                continue;
            }
            let desc = lib.description(name);
            if let Some((mid, axis, radius, half)) = Some(&desc).filter(|d| is_wheel(d)).and_then(|_| round(&g)) {
                let at = m.transform_point3(mid).as_dvec3() - mech.bodies[*body].from;
                let axis = m.transform_vector3(axis).as_dvec3().normalize_or_zero();
                wheels.push(Wheel { body: *body, at, axis, radius: radius as f64, half: half as f64, grip: if rubber(&desc) { RUBBER } else { PLASTIC }, load: 0.0, slides: 0.0 });
                continue;
            }
            let own = solid(&g);
            points[*body].extend(own.outer.iter().map(|p| m.transform_point3(*p)));
            if g.missing || crate::flex::is_flex(name) {
                continue;
            }
            // (a ball that it rolls on is a solid of its own)
            let k = inst.iter().position(|i| i.name == *name && i.m == *m).unwrap_or(0);
            let rolls: Vec<(Vec3, f32)> = lib.own_wheels(&inst[k].name).1.into_iter().map(|(at, r)| (inst[k].m.transform_point3(at), r)).collect();
            for h in &own.lots {
                let p: Vec<DVec3> = h.iter().map(|p| m.transform_point3(*p)).filter(|p| !rolls.iter().any(|b| p.distance(b.0) < b.1 * 1.2)).map(|p| p.as_dvec3() - from).collect();
                skin[*body].extend(Piece::around(&p).map(|p| (p, Tread::Plain)));
            }
        }
        let mut balls: Vec<Ball> = Vec::new();
        for (k, i) in inst.iter().enumerate() {
            let body = mech.of[k];
            for (at, radius) in lib.own_wheels(&i.name).1 {
                let at = i.m.transform_point3(at);
                points[body].retain(|p| p.distance(at) > radius * 1.2);
                let at = at.as_dvec3() - mech.bodies[body].from;
                skin[body].push((Piece::ball(at, radius as f64), Tread::Ball));
                balls.push(Ball { body, at, radius: radius as f64, load: 0.0 });
            }
        }
        // A rim inside its tyre never touches anything.
        let inner = |w: &Wheel| wheels.iter().any(|o| o.body == w.body && o.radius > w.radius && o.axis.dot(w.axis).abs() > 0.99 && (o.at - w.at).cross(w.axis).length() < 2.0 && (o.at - w.at).length() < o.half + 10.0);
        let wheels: Vec<Wheel> = wheels.iter().filter(|w| !inner(w)).cloned().collect();
        for (n, w) in wheels.iter().enumerate() {
            skin[w.body].push((Piece::wheel(w.at, w.axis, w.radius, w.half.max(1.0)), Tread::Wheel(n)));
        }
        let tracks: Vec<Track> = mech.belts.iter().enumerate().map(|(n, b)| Track::new(lib, inst, n, b, mech.bodies[b.frame].from)).collect();
        for (n, t) in tracks.iter().enumerate() {
            let axis = mech.belts[t.belt].axis();
            let edges: Vec<Vec3> = t.outside.iter().flat_map(|p| [p[0] + axis * t.half, p[0] - axis * t.half]).map(|p| p.as_vec3()).collect();
            let hull: Vec<DVec3> = outermost(&edges, 60).into_iter().map(|p| p.as_dvec3()).collect();
            skin[mech.belts[t.belt].frame].extend(Piece::around(&hull).map(|p| (p, Tread::Track(n))));
        }
        for (b, r) in rigid.iter_mut().enumerate() {
            (r.mass, r.com, r.inertia) = heap(&lumps.iter().filter(|l| l.0 == b).map(|l| (l.1, l.2, l.3)).collect::<Vec<Lump>>());
            r.corners = outermost(&points[b], if b == 0 { 120 } else { 40 }).into_iter().map(|p| p.as_dvec3() - mech.bodies[b].from).collect();
            r.reach = r.corners.iter().map(|p| p.distance(r.com)).fold(0.0, f64::max);
        }
        let (mut solids, mut treads) = (Vec::new(), Vec::new());
        for (all, r) in skin.into_iter().zip(&rigid) {
            let (p, t): (Vec<Piece>, Vec<Tread>) = outside(all).into_iter().map(|(p, t)| (p.moved(-r.com), t)).unzip();
            let reach = p.iter().map(|p| p.far()).fold(0.0, f64::max);
            solids.push((p, reach));
            treads.push(t);
        }
        for ((r, (p, _)), t) in rigid.iter_mut().zip(&solids).zip(&treads) {
            let plain: Vec<Piece> = p.iter().zip(t).filter(|x| matches!(x.1, Tread::Plain)).map(|x| x.0.clone()).collect();
            r.belly = belly(&plain, r);
        }
        let mut pairs: Vec<[usize; 2]> = mech.joints.iter().map(|j| [j.a, j.b]).chain(mech.meshes.iter().map(|m| m.body)).collect();
        pairs.extend(mech.meets());
        pairs.extend(mech.differentials.iter().flat_map(|d| [[d.body[0], d.body[1]], [d.body[0], d.body[2]], [d.body[1], d.body[2]]]));
        // (what touches one end of a chain pulls at its frame and its first gear)
        pairs.extend(mech.belts.iter().flat_map(|b| b.gears.iter().flat_map(|g| [[b.gears[0].0, g.0], [b.frame, g.0]])));
        let power = mech
            .motors
            .iter()
            .enumerate()
            .map(|(k, m)| {
                let (rpm, ncm) = m.strong.map_or_else(|| strength(&inst[m.part].name, m.servo), |[rpm, ncm]| (rpm as f64, ncm as f64));
                Power { free: rpm * TAU / 60.0, stall: ncm * NCM, pace: 0.0, off: 0.0, works: 0.0, outs: mech.joints.iter().filter(|j| j.drive == Some(k)).count().max(1) as f64 }
            })
            .collect();
        let matrix = Blocks::new(n, &pairs);
        let mut car = Car { mech, inst: Arc::new(inst.to_vec()), parts: Arc::new(parts), rigid, wheels, balls, tracks, rubs: vec![], power, matrix, pressed: HashMap::new(), leaned: Pressed::default(), solids: Arc::new(solids), treads: Arc::new(treads), world: World::default(), shift: DVec3::ZERO, step: STEP, ahead: DVec3::NEG_Z, boost: 1.0, loose_wheels, fall: DVec3::Y * FALL, brittle: false, crash: None, felt: vec![], worst: None, calm: vec![], knocks: vec![], drags: 0.0, kicks: vec![] };
        car.rubs = car.friction();
        car.ahead = car.front();
        car.put(DVec3::ZERO, 0.0);
        car.shift = car.mech.bodies[0].pos - car.mech.bodies[0].from;
        Some(car)
    }

    /// How hard each joint is to turn. What a motor or a spring moves turns easily, and so do wheels; the rest stays
    /// as it is built, as it does on the table (a steering that nothing drives would flap about).
    fn friction(&self) -> Vec<Rub> {
        let mut m = self.mech.clone();
        let slips = |most: f64| self.mech.joints.iter().enumerate().filter(|(_, j)| j.rub <= most).flat_map(|(k, _)| (0..3).map(move |e| ((k, e), 0.0))).collect::<HashMap<_, _>>();
        let mut moves = vec![false; m.joints.len()];
        let mark = |moves: &mut Vec<bool>, v: &[(DVec3, DVec3)], least: f64, most: f64| {
            for (k, j) in self.mech.joints.iter().enumerate() {
                moves[k] |= j.rub <= most && (v[j.b].1 - v[j.a].1).length() > least;
            }
        };
        // (in every gear that it has)
        for told in self.mech.ways() {
            m.told = Some(told);
            for k in (0..m.motors.len()).filter(|k| m.motors[*k].on && !m.motors[*k].stalled) {
                let want: Vec<f64> = (0..m.motors.len()).map(|n| if n == k { 1.0 } else { 0.0 }).collect();
                // (pins with friction only turn when it can't run without)
                for most in [EASY, PIN] {
                    let v = m.solve(&want, &Given { slips: slips(most), ..Given::default() });
                    if most == PIN || m.speed_of(k, &v).unwrap_or(0.0) > 0.5 {
                        mark(&mut moves, &v, 0.01, PIN);
                        break;
                    }
                }
            }
        }
        m.told = None;
        let driven = moves.clone();
        for (k, s) in m.springs.iter().enumerate().filter(|s| s.1.range.is_some()) {
            let v = m.solve(&vec![0.0; m.motors.len()], &Given { slips: slips(EASY), push: Some((k, NEWTON * 10.0)), ..Given::default() });
            let pace = m.pace_in(s, &v).abs() * if s.turns { 1.0 } else { 1.0 / ARM };
            mark(&mut moves, &v, (pace * 0.05).max(1e-4), EASY);
        }
        let on = |w: &Wheel, j: &Joint| (j.a == w.body || j.b == w.body) && {
            let k = usize::from(j.b == w.body);
            !j.ball && j.axis[k].dot(w.axis).abs() > 0.99 && (j.at[k] - w.at).cross(w.axis).length() < 3.0
        };
        // A castor: what a wheel is on that turns about one line only.
        let castor = |j: &Joint| {
            [j.a, j.b].into_iter().filter(|b| *b > 0).any(|b| {
                let carries = m.joints.iter().any(|o| (o.a == b || o.b == b) && self.wheels.iter().any(|w| w.body != b && on(w, o)));
                carries && m.joints.iter().filter(|o| (o.a == b || o.b == b) && !self.wheels.iter().any(|w| on(w, o))).count() == 1
            })
        };
        let inner: HashSet<usize> = m.springs.iter().map(|s| s.joint).collect();
        let rub = |(k, j): (usize, &Joint)| {
            let most = if j.runs {
                AXLE * 0.1
            } else if self.wheels.iter().any(|w| on(w, j)) {
                AXLE
            } else if moves[k] {
                if j.rub >= PIN { ROUGH } else { AXLE }
            } else if j.rub < PIN && castor(j) {
                AXLE
            } else {
                STUCK
            };
            Rub { joint: k, most, about: None, rest: DQuat::IDENTITY, pace: 0.0 }
        };
        let mut out: Vec<Rub> = m.joints.iter().enumerate().filter(|(k, j)| j.drive.is_none() && !j.splined && !inner.contains(k)).map(rub).collect();
        // A wheel on balls that no motor steers.
        let hub = |b: usize| b > 0 && self.wheels.iter().any(|w| w.body == b || m.joints.iter().any(|o| (o.a == b || o.b == b) && on(w, o)));
        out.extend(m.joints.iter().enumerate().filter(|(k, j)| j.ball && !driven[*k] && (hub(j.a) || hub(j.b))).map(|(k, _)| Rub { joint: k, most: STUCK, about: Some(DVec3::Y), rest: DQuat::IDENTITY, pace: 0.0 }));
        out
    }

    /// The way it drives, as well as that can be told from its wheels: across their axles, with those that steer in
    /// front, or else the ones that a motor turns.
    fn front(&self) -> DVec3 {
        let flat = |v: DVec3| DVec3::new(v.x, 0.0, v.z).normalize_or_zero();
        // A robot says itself which way its own wheels roll.
        let own = |j: &&Joint| j.drive.is_some_and(|m| self.mech.motors[m].wheel.is_some());
        let way = flat(self.mech.joints.iter().filter(own).map(|j| DVec3::Y.cross(j.axis[0])).sum());
        if way != DVec3::ZERO {
            return way;
        }
        let mut axle = DVec3::ZERO;
        for w in &self.wheels {
            let a = flat(w.axis);
            axle += if a.dot(axle) < 0.0 { -a } else { a } * w.radius;
        }
        for b in self.mech.belts.iter().filter(|_| self.wheels.is_empty()) {
            let a = flat(b.axis());
            axle += if a.dot(axle) < 0.0 { -a } else { a };
        }
        if axle.length() < 1e-3 {
            return DVec3::NEG_Z;
        }
        let way = DVec3::NEG_Y.cross(axle.normalize());
        let along = |b: &Wheel| (self.mech.bodies[b.body].from + b.at).dot(way);
        let mean = |on: &dyn Fn(&Wheel) -> bool| {
            let v: Vec<f64> = self.wheels.iter().filter(|w| on(w)).map(along).collect();
            (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
        };
        // One that steers isn't on an axle that turns in the frame.
        let steers = |w: &Wheel| self.mech.joints.iter().any(|j| {
            let other = if j.a == w.body { j.b } else if j.b == w.body { j.a } else { return false };
            other != 0 && !self.mech.joints.iter().any(|o| (o.a == 0 && o.b == w.body) || (o.b == 0 && o.a == w.body))
        });
        let middle = self.mech.bodies[0].from.dot(way) + self.rigid[0].com.dot(way);
        let at = match (mean(&steers), mean(&|w| !steers(w))) {
            (Some(a), Some(b)) if (a - b).abs() > 5.0 => a - b,
            _ => mean(&|w| w.grip > PLASTIC).map_or(1.0, |a| a - middle),
        };
        if at < 0.0 { -way } else { way }
    }

    // ------------------------------------------------------------ where it is

    pub(super) fn com(&self, b: usize) -> DVec3 {
        self.mech.bodies[b].pos + self.mech.bodies[b].rot * self.rigid[b].com
    }

    /// Everything it weighs, and the middle of that.
    pub fn weight(&self) -> (f64, DVec3) {
        let all: f64 = self.rigid.iter().map(|r| r.mass).sum();
        (all, (0..self.rigid.len()).map(|b| self.com(b) * self.rigid[b].mass).sum::<DVec3>() / all)
    }

    /// Puts it down at rest as it is built, on its wheels, with the middle of its weight over `at`, turned by `yaw`.
    pub fn put(&mut self, at: DVec3, yaw: f64) {
        self.put_with(at, yaw, &[]);
    }

    /// The same, with some of its motors turned to an angle (radians from how it is built), and all that hangs on them.
    pub fn put_with(&mut self, at: DVec3, yaw: f64, turned: &[(usize, f64)]) {
        self.mech.reset();
        turned.iter().for_each(|(k, to)| self.mech.sweep(*k, *to, |_, _| {}));
        let turn = DQuat::from_rotation_y(yaw);
        for (b, r) in self.mech.bodies.iter_mut().zip(&mut self.rigid) {
            (b.pos, b.rot) = (turn * b.pos, turn * b.rot);
            (r.v, r.w) = (DVec3::ZERO, DVec3::ZERO);
        }
        let mid = self.weight().1;
        let mut shift = |s: DVec3| self.mech.bodies.iter_mut().for_each(|b| b.pos += s);
        shift(DVec3::new(at.x - mid.x, 0.0, at.z - mid.z));
        // (on a hill a point comes out of it sideways too: a few times until nothing is in it)
        for _ in 0..if self.world.top() > 0.0 { 8 } else { 1 } {
            let low = self.places().iter().map(|c| -c.gap).fold(f64::MIN, f64::max);
            self.mech.bodies.iter_mut().for_each(|b| b.pos.y -= low + 0.2);
        }
        for r in &mut self.rubs {
            (r.rest, r.pace) = (DQuat::IDENTITY, 0.0);
        }
        self.power.iter_mut().for_each(|p| (p.pace, p.off) = (0.0, 0.0));
        self.wheels.iter_mut().for_each(|w| (w.load, w.slides) = (0.0, 0.0));
        self.balls.iter_mut().for_each(|b| b.load = 0.0);
        self.tracks.iter_mut().for_each(|t| t.load = 0.0);
        self.felt.clear();
        self.kicks.clear();
        (self.worst, self.crash) = (None, None);
        self.pressed.clear();
        self.leaned = Pressed::default();
    }

    /// Where each of its bodies is.
    pub fn stand(&self) -> Vec<Place> {
        self.mech.bodies.iter().map(|b| (b.pos, b.rot)).collect()
    }

    /// Where the first body of `whole` is, which this was before parts fell off it.
    pub fn stands_for(&self, whole: &Car) -> Place {
        let first = |p: &usize| whole.parts.iter().position(|w| w == p).is_some_and(|n| whole.mech.of[n] == 0);
        let b = &self.mech.bodies[self.parts.iter().position(first).map_or(0, |k| self.mech.of[k])];
        (b.pos + b.rot * (whole.mech.bodies[0].from - b.from), b.rot)
    }

    /// Stands like that, at rest. With the place of its first body alone, all of it is as it is built.
    pub fn stand_as(&mut self, at: &[Place]) {
        let ((pos, rot), first, each) = (at[0], self.mech.bodies[0].from, at.len() == self.mech.bodies.len());
        for (n, (b, r)) in self.mech.bodies.iter_mut().zip(&mut self.rigid).enumerate() {
            (b.pos, b.rot) = if each { at[n] } else { (pos + rot * (b.from - first), rot) };
            (r.v, r.w) = (DVec3::ZERO, DVec3::ZERO);
        }
        self.mech.chains_go();
    }

    /// Lifts it until it is in nothing that stands there.
    pub fn clear(&mut self) {
        for _ in 0..500 {
            if !self.in_the_way() {
                break;
            }
            self.mech.bodies.iter_mut().for_each(|b| b.pos.y -= 4.0);
        }
    }

    /// Puts it back on its wheels where it is, with some of its motors turned to an angle (radians from how it is built).
    pub fn upright(&mut self, turned: &[(usize, f64)]) {
        let (at, way) = (self.weight().1, self.heading());
        // (on what it stood on, if that stands fast: a ramp, a block, a lift)
        let under = self.world.things.iter().filter(|t| t.fixed && !t.gone).filter_map(|t| t.hit(at, DVec3::Y)).fold(f64::MAX, f64::min);
        let up = -at.y - under - self.world.turf.as_ref().map_or(0.0, |t| t.high(at));
        self.put_with(at, way.x.atan2(way.z) - self.ahead.x.atan2(self.ahead.z), turned);
        if up > 2.0 {
            self.mech.bodies.iter_mut().for_each(|b| b.pos.y -= up);
        }
    }

    /// The way it looks, level with the floor.
    pub fn heading(&self) -> DVec3 {
        let rot = self.mech.bodies[0].rot;
        let v = rot * self.ahead;
        // (on its nose or its tail its floor or roof tells)
        let v = if v.y.abs() > 0.95 { rot * DVec3::Y * v.y.signum() } else { v };
        DVec3::new(v.x, 0.0, v.z).normalize_or(DVec3::NEG_Z)
    }

    /// How far it leans, any way (degrees).
    pub fn tilt(&self) -> f64 {
        (self.mech.bodies[0].rot * DVec3::Y).y.clamp(-1.0, 1.0).acos().to_degrees()
    }

    /// Whether it stands on its wheels, more or less.
    pub fn stands(&self) -> bool {
        (self.mech.bodies[0].rot * DVec3::Y).y > 0.5
    }

    /// How fast it goes the way it looks (metres a second).
    pub fn speed(&self) -> f64 {
        let all: f64 = self.rigid.iter().map(|r| r.mass).sum();
        self.rigid.iter().map(|r| r.v * r.mass).sum::<DVec3>().dot(self.heading()) / all / 2500.0
    }

    /// What its wheels in front and at the back carry (grams), and what lies on the floor beside them.
    pub fn balance(&self) -> [f64; 3] {
        let way = self.heading();
        let round = || self.wheels.iter().map(|w| (w.body, w.at, w.load)).chain(self.balls.iter().map(|b| (b.body, b.at, b.load)));
        let along: Vec<f64> = round().map(|(b, at, _)| (self.mech.bodies[b].pos + self.mech.bodies[b].rot * at).dot(way)).collect();
        let (low, high) = along.iter().fold((f64::MAX, f64::MIN), |r, a| (r.0.min(*a), r.1.max(*a)));
        let mut out = [0.0; 3];
        for ((_, _, load), a) in round().zip(along) {
            out[usize::from(a < (low + high) / 2.0 - 0.1)] += load;
        }
        let first = self.wheels.len() * 4 + self.balls.len();
        let grams = |p: &[f64; 3]| p[0] / self.step / FALL;
        let mut id = first;
        for t in &self.tracks {
            let b = &self.mech.bodies[self.mech.belts[t.belt].frame];
            let at = |k: usize| (b.pos + b.rot * t.outside[k][0]).dot(way);
            let (low, high) = (0..t.outside.len()).map(at).fold((f64::MAX, f64::MIN), |r, a| (r.0.min(a), r.1.max(a)));
            for k in 0..t.outside.len() * 2 {
                out[usize::from(at(k / 2) < (low + high) / 2.0 - 0.1)] += self.pressed.get(&(id + k)).map_or(0.0, grams);
            }
            id += t.outside.len() * 2;
        }
        out[2] = self.pressed.iter().filter(|x| *x.0 >= id).map(|x| grams(x.1)).sum();
        out
    }

    /// What it is drawn from: pieces that never change, as the model has them. `poses` tells where each is.
    /// `apart`: these of the model's parts get pieces of their own, the last ones, one for each of `with`.
    pub fn pieces(&self, apart: &[usize]) -> Vec<Vec<Instance>> {
        let mut built = self.mech.clone();
        built.reset();
        let mut out: Vec<Vec<Instance>> = vec![vec![]; self.rigid.len()];
        let (mut own, mut links) = (Vec::new(), Vec::new());
        let with = self.with(apart);
        let mut alone: Vec<Vec<Instance>> = vec![vec![]; with.len()];
        for (k, i) in self.inst.iter().enumerate() {
            let at = with.iter().position(|b| *b == built.of[k]).filter(|_| apart.contains(&self.parts[k]));
            match built.inside.iter().any(|x| x.part == k) {
                true => own.extend(built.drawn(k, i).into_iter().map(|i| vec![i])),
                false if built.on_chain(k).is_some() => links.push(vec![i.clone()]),
                false => at.map_or(&mut out[built.of[k]], |n| &mut alone[n]).push(i.clone()),
            }
        }
        out.extend(own);
        out.extend(links);
        out.extend(alone);
        out
    }

    /// The pieces that these of the model's parts go with.
    pub fn with(&self, apart: &[usize]) -> Vec<usize> {
        let of = (0..self.parts.len()).filter(|k| apart.contains(&self.parts[*k])).map(|k| self.mech.of[k]);
        of.collect::<std::collections::BTreeSet<_>>().into_iter().collect()
    }

    /// How far each of the `pieces` has gone from where the model has it, seen from `base`.
    pub fn poses(&self, base: DVec3) -> Vec<Mat4> {
        let mut built = self.mech.clone();
        built.reset();
        let to = DMat4::from_translation(-base);
        let mut out: Vec<Mat4> = self.mech.bodies.iter().map(|b| (to * DMat4::from_rotation_translation(b.rot, b.pos) * DMat4::from_translation(-b.from)).as_mat4()).collect();
        for k in self.mech.inside.iter().map(|x| x.part).collect::<std::collections::BTreeSet<_>>() {
            let i = &self.inst[k];
            out.extend(self.mech.drawn(k, i).iter().zip(built.drawn(k, i)).map(|(now, was)| (to * now.m.as_dmat4() * was.m.as_dmat4().inverse()).as_mat4()));
        }
        // (each link of a chain goes its own way)
        let links = (0..self.inst.len()).filter(|k| self.mech.on_chain(*k).is_some() && !built.inside.iter().any(|x| x.part == *k));
        let gone: Vec<Mat4> = links.map(|k| out[self.mech.of[k]] * self.mech.chained(k, &self.inst[k].m) * self.inst[k].m.inverse()).collect();
        out.extend(gone);
        out
    }

    /// Its wheels as seen from above: how far ahead of the middle of its weight each is and how far to the right,
    /// its radius, half its width and what it carries.
    pub fn feet(&self) -> Vec<[f64; 5]> {
        let (way, mid) = (self.heading(), self.weight().1);
        let right = way.cross(DVec3::NEG_Y);
        let foot = |body: usize, at: DVec3, radius: f64, half: f64, load: f64| {
            let d = self.mech.bodies[body].pos + self.mech.bodies[body].rot * at - mid;
            [d.dot(way), d.dot(right), radius, half, load]
        };
        let balls = self.balls.iter().map(|b| foot(b.body, b.at, b.radius, b.radius, b.load));
        let track = |t: &Track| {
            let frame = self.mech.belts[t.belt].frame;
            let (low, high) = t.outside.iter().fold((DVec3::MAX, DVec3::MIN), |r, p| (r.0.min(p[0]), r.1.max(p[0])));
            foot(frame, (low + high) / 2.0, (high - low).dot(self.ahead.abs()) / 2.0, t.half, t.load)
        };
        self.wheels.iter().map(|w| foot(w.body, w.at, w.radius, w.half.max(4.0), w.load)).chain(balls).chain(self.tracks.iter().map(track)).collect()
    }

    /// Its wheels where they touch the ground, as they slide over it (None: it doesn't touch it, or leaves nothing).
    pub fn skids(&self) -> Vec<Option<Skid>> {
        let all = self.weight().0.max(1.0);
        let one = |(n, w): (usize, &Wheel)| {
            let b = &self.mech.bodies[w.body];
            let axis = b.rot * w.axis;
            let down = DVec3::Y - axis * axis.y;
            let touches = (0..2).any(|k| self.pressed.get(&(n * 4 + k)).is_some_and(|p| p[0] > 0.0));
            if !touches || down.length() < 0.5 {
                return None;
            }
            let mut at = b.pos + b.rot * w.at + down.normalize() * w.radius;
            let (on, up) = (self.world.turf.as_ref().map_or(0, |t| t.on(at)), self.world.above(at).0);
            at.y += up;
            let flat = DVec3::new(axis.x, 0.0, axis.z).normalize_or(DVec3::X);
            // (a hard wheel only digs into what is loose)
            (w.tyre() || matches!(on, 1 | 3 | 4)).then(|| Skid {
                at,
                way: flat.cross(DVec3::Y),
                axis: flat,
                half: (w.half * 0.8).max(3.0),
                long: (w.radius * 0.5).max(6.0),
                slides: w.slides * super::heard::METRE,
                share: (w.load / all).clamp(0.0, 1.0),
                on,
            })
        };
        // A track digs in at both of its ends.
        let v: Vec<(DVec3, DVec3)> = self.rigid.iter().map(|r| (r.v, r.w)).collect();
        let on = self.on_tracks();
        let track = |n: usize| {
            let t = &self.tracks[n];
            let way = self.heading();
            let own: Vec<&Contact> = on.iter().filter(|c| c.belt.unwrap().track == n && c.gap < 1.0 && self.pressed.get(&c.id).is_some_and(|p| p[0] > 0.0)).collect();
            let far = |c: &&&Contact| (self.com(c.body) + c.r).dot(way);
            let ends = [own.iter().max_by(|a, b| far(a).total_cmp(&far(b))), own.iter().min_by(|a, b| far(a).total_cmp(&far(b)))];
            ends.map(|c| c.map(|c| {
                let b = &self.mech.bodies[c.body];
                let axis = b.rot * self.mech.belts[t.belt].axis();
                let mut at = self.com(c.body) + c.r;
                at -= axis * (at - b.pos - b.rot * t.outside[0][0]).dot(axis);
                let on = self.world.turf.as_ref().map_or(0, |x| x.on(at));
                let flat = DVec3::new(axis.x, 0.0, axis.z).normalize_or(DVec3::X);
                at.y += self.world.above(at).0;
                Skid { at, way: flat.cross(DVec3::Y), axis: flat, half: t.half * 0.8, long: 14.0, slides: c.goes(&v, 1).hypot(c.goes(&v, 2)) * super::heard::METRE, share: (t.load / all).clamp(0.0, 1.0), on }
            }))
        };
        self.wheels.iter().enumerate().map(one).chain((0..self.tracks.len()).flat_map(track)).collect()
    }

    /// Where a point of a part (as the model is built) is now.
    pub fn now_at(&self, part: usize, at: DVec3) -> DVec3 {
        let own = self.parts.iter().position(|p| *p == part).map_or(0, |k| self.mech.of[k]);
        let b = &self.mech.bodies[own];
        b.pos + b.rot * (at - b.from)
    }

    /// The same for part `k` of its own.
    pub fn shifted(&self, k: usize, at: Vec3) -> Vec3 {
        let b = &self.mech.bodies[self.mech.of[k]];
        (b.pos + b.rot * (at.as_dvec3() - b.from)).as_vec3()
    }

    /// Tells which of its motors have no power.
    pub fn unplug(&mut self, dead: impl Iterator<Item = bool>) {
        self.mech.motors.iter_mut().zip(dead).for_each(|(m, d)| m.dead = d);
    }

    /// Its parts, as the model has them.
    pub fn built(&self) -> &[Instance] {
        &self.inst
    }

    pub fn motors(&self) -> &[Motor] {
        &self.mech.motors
    }

    pub fn bodies(&self) -> usize {
        self.rigid.len()
    }

    /// How far it reaches from the middle of its weight.
    pub fn size(&self) -> f64 {
        let mid = self.weight().1;
        let far = (0..self.rigid.len()).map(|b| self.com(b).distance(mid) + self.rigid[b].reach);
        self.wheels.iter().map(|w| (self.mech.bodies[w.body].pos + self.mech.bodies[w.body].rot * w.at).distance(mid) + w.radius).chain(far).fold(0.0, f64::max)
    }

    pub fn wheels(&self) -> usize {
        self.wheels.len()
    }

    /// The chains that it can stand on.
    pub fn tracks(&self) -> usize {
        self.tracks.len()
    }

    pub fn squeezes(&self) -> Vec<Squeeze> {
        self.mech.squeezes()
    }

    /// Whether anything in it still moves.
    /// How fast its heaviest body falls, and how fast any goes (for tests).
    #[cfg(test)]
    pub fn speed_down(&self) -> f64 {
        self.rigid.iter().max_by(|a, b| a.mass.total_cmp(&b.mass)).map_or(0.0, |r| r.v.y)
    }

    #[cfg(test)]
    pub fn fastest(&self) -> f64 {
        self.rigid.iter().map(|r| r.v.length()).fold(0.0, f64::max)
    }

    pub fn moves(&self) -> bool {
        self.rigid.iter().any(|r| r.v.length() > 1.0 || r.w.length() * ARM > 2.0)
    }

    /// Its bodies, what each weighs and what touches the floor, in words (for tests and reports).
    #[cfg(test)]
    pub fn about(&self, lib: &mut Library) -> String {
        let mut out = self.mech.about(lib, &self.inst);
        for w in &self.wheels {
            out += &format!("\nSEE wheel on body {}: radius {:.1} half {:.1} middle {:.1} grip {} load {:.0}", w.body, w.radius, w.half, self.mech.bodies[w.body].pos + self.mech.bodies[w.body].rot * w.at, w.grip, w.load);
        }
        for t in &self.tracks {
            out += &format!("\nSEE track of {} links half {:.1} grip {} load {:.0}", t.outside.len(), t.half, t.grip, t.load);
        }
        for r in &self.rubs {
            let j = &self.mech.joints[r.joint];
            out += &format!("\nSEE joint {}-{} takes {:.2} N cm", j.a, j.b, r.most / NCM);
        }
        for c in self.places().iter().filter(|c| c.gap < 3.0) {
            out += &format!("\nSEE touches: body {} wheel {:?} at {:.0} gap {:.2} presses {:.0} g", c.body, c.wheel, self.com(c.body) + c.r, c.gap, self.pressed.get(&c.id).map_or(0.0, |p| p[0] / self.step / FALL));
        }
        for (k, m) in self.mech.motors.iter().enumerate() {
            out += &format!("\nSEE motor {k}: on {} stalled {} servo {} angle {:.2} pace {:.2} differentials {:?}", m.on, m.stalled, m.servo, m.angle, self.power[k].pace, self.mech.differentials.iter().map(|d| d.body).collect::<Vec<_>>());
        }
        out
    }

    // ------------------------------------------------------------ how it goes on

    /// Lets `dt` seconds pass with the motors told `orders`.
    pub fn run(&mut self, dt: f64, orders: &[Order]) {
        let n = (dt / STEP - 1e-6).ceil().clamp(1.0, 60.0);
        for _ in 0..n as usize {
            self.tick(dt.min(n * STEP) / n, orders);
        }
    }

    /// Where a wheel comes nearest to the floor, how near that is and which way it pushes: `d` goes from its middle down
    /// to its tread, `a` along its axle. On a kerb that may be ahead of its middle or behind.
    fn rolls_on(&self, mid: DVec3, d: DVec3, a: DVec3) -> (DVec3, (f64, DVec3)) {
        let level = (mid + d, (-(mid + d).y, DVec3::NEG_Y));
        let Some(t) = self.world.turf.as_ref().filter(|t| level.1.0 < t.top + 8.0) else { return level };
        const MOST: usize = 19;
        const TURN: f64 = 0.105;
        // (on a hill it may touch farther round)
        let n = if t.hilly() { MOST } else { 9 };
        let f = a.cross(d);
        let at = |k: f64| {
            let (s, c) = ((k - (n / 2) as f64) * TURN).sin_cos();
            d * c + f * s
        };
        let gap = |k: f64| {
            let p = mid + at(k);
            let high = t.rise(p).map(|x| x.0);
            (-p.y - high.unwrap_or(0.0), high.is_some())
        };
        let gaps: [(f64, bool); MOST] = std::array::from_fn(|k| if k < n { gap(k as f64) } else { (f64::MAX, false) });
        if !gaps.iter().any(|g| g.1) {
            return level;
        }
        let k = (0..n).min_by(|x, y| gaps[*x].0.total_cmp(&gaps[*y].0)).unwrap();
        // (between those looked at, as they curve)
        let off = if k == 0 || k == n - 1 { 0.0 } else {
            let [x, y, z] = [k - 1, k, k + 1].map(|k| gaps[k].0);
            (0.5 * (x - z) / (x - 2.0 * y + z).max(1e-9)).clamp(-0.5, 0.5)
        };
        let r = at(k as f64 + off);
        let n = -r.normalize();
        (mid + r, (gap(k as f64 + off).0 * -n.y, n))
    }

    /// Where its chains are near the floor: some places of each side of each, those at the ends of what lies on it too.
    fn on_tracks(&self) -> Vec<Contact> {
        const MOST: usize = 4;
        let mut out = Vec::new();
        let mut id = self.wheels.len() * 4 + self.balls.len();
        for (n, t) in self.tracks.iter().enumerate() {
            let belt = &self.mech.belts[t.belt];
            let b = &self.mech.bodies[belt.frame];
            let (axis, com) = (b.rot * belt.axis(), self.com(belt.frame));
            for side in 0..2 {
                let edge = axis * t.half * if side == 0 { 1.0 } else { -1.0 };
                let under: Vec<(usize, DVec3)> = t.outside.iter().enumerate().filter(|p| (b.rot * p.1[2]).y > 0.1).map(|(k, p)| (k, b.pos + b.rot * p[0] + edge)).collect();
                let lowest = under.iter().map(|p| p.1.y).fold(f64::MIN, f64::max);
                let mut near: Vec<(usize, DVec3, f64, DVec3)> = (under.into_iter())
                    .filter(|p| p.1.y > lowest - 8.0 - self.world.top())
                    .map(|(k, at)| { let (gap, up) = self.world.above(at); (k, at, gap, up) })
                    .collect();
                // (at rest too it needs both ends of what lies on the floor)
                let low = near.iter().map(|x| x.2).fold(f64::MAX, f64::min);
                near.retain(|x| x.2 < low + 6.0);
                let deepest = near.iter().position(|x| x.2 == low);
                let far = near.len().max(1) - 1;
                let take: std::collections::BTreeSet<usize> = (0..MOST).map(|k| (k * far + (MOST - 1) / 2) / (MOST - 1)).chain(deepest).filter(|k| *k < near.len()).collect();
                for (k, at, gap, up) in take.into_iter().map(|k| near[k]) {
                    let grip = t.grip * self.world.turf.as_ref().map_or(1.0, |x| x.grips(at));
                    out.push(Contact { body: belt.frame, wheel: None, belt: self.along(n, k), hit: None, lines: on_floor(up), id: id + k * 2 + side, r: at - com, gap, grip, creep: 0.0 });
                }
            }
            id += t.outside.len() * 2;
        }
        out
    }

    /// How its tracks roll (see `heard.rs`): `all`: what it weighs.
    pub(super) fn rolling_tracks(&self, all: f64) -> impl Iterator<Item = super::heard::Rolls> + '_ {
        self.tracks.iter().enumerate().filter(move |t| t.1.load > 0.01 * all).filter_map(move |(n, t)| {
            let (belt, b) = (&self.mech.belts[t.belt], self.along(n, 0)?);
            let speed = b.turn.dot(self.rigid[b.gear].w - self.rigid[belt.frame].w).abs();
            let at = self.mech.bodies[belt.frame].pos + self.mech.bodies[belt.frame].rot * t.outside[0][0];
            let slides = (speed - self.rigid[belt.frame].v.length()).abs();
            Some(super::heard::Rolls { speed: speed * super::heard::METRE, slides: slides * super::heard::METRE, share: (t.load / all).min(1.0), on: self.world.turf.as_ref().map_or(0, |x| x.on(at)), tyre: t.grip >= RUBBER })
        })
    }

    /// How track `n` goes along where its `k`th link was built.
    fn along(&self, n: usize, k: usize) -> Option<Along> {
        let belt = &self.mech.belts[self.tracks[n].belt];
        let rot = self.mech.bodies[belt.frame].rot;
        let &(gear, per) = belt.gears.first()?;
        Some(Along { track: n, gear, way: rot * self.tracks[n].outside[k][1], turn: rot * belt.axis() * per })
    }

    /// Every place that is near the floor or in it.
    fn places(&self) -> Vec<Contact> {
        let mut out = Vec::new();
        let h = STEP * 1.5;
        for (n, w) in self.wheels.iter().enumerate() {
            let b = &self.mech.bodies[w.body];
            let (c, a) = (b.pos + b.rot * w.at, b.rot * w.axis);
            let com = self.com(w.body);
            let turns = self.rigid[w.body].w.dot(a).abs() * w.radius;
            let creep = CREEP * turns / (w.grip * w.load.max(2.0) * FALL * self.step);
            // Each edge of its tread gives way by what it carries.
            let edge = |k: usize| self.pressed.get(&(n * 4 + k)).map_or(0.0, |p| p[0]);
            let all = (0..4).map(edge).sum::<f64>();
            let creep = |k: usize| if all > 0.0 { creep / (edge(k) / all).max(0.1) } else { creep * 2.0 };
            let down = DVec3::Y - a * a.y;
            let mut touch = |k: usize, p: DVec3, (gap, n_): (f64, DVec3)| {
                let grip = w.grip * if w.slides > 40.0 { 0.85 } else { 1.0 } * self.world.turf.as_ref().map_or(1.0, |t| t.grips(p));
                out.push(Contact { body: w.body, wheel: Some(n), belt: None, hit: None, lines: on_floor(n_), id: n * 4 + k, r: p - com, gap, grip, creep: creep(k) });
            };
            if down.length() > 0.3 {
                let d = down.normalize() * w.radius;
                for (k, side) in [(0, 1.0), (1, -1.0)] {
                    let mid = c + a * w.half * side;
                    let (p, on) = self.rolls_on(mid, d, a);
                    touch(k, p, on);
                }
            } else {
                // Lying on its side.
                let (u, v) = a.any_orthonormal_pair();
                let side = a * w.half * a.y.signum();
                [u, v, -u, -v].into_iter().enumerate().for_each(|(k, e)| touch(k, c + side + e * w.radius, self.world.above(c + side + e * w.radius)));
            }
        }
        for (k, b) in self.balls.iter().enumerate() {
            let c = self.mech.bodies[b.body].pos + self.mech.bodies[b.body].rot * b.at;
            let p = c - self.world.above(c + DVec3::Y * b.radius).1 * b.radius;
            let (gap, n) = self.world.above(p);
            out.push(Contact { body: b.body, wheel: None, belt: None, hit: None, lines: on_floor(n), id: self.wheels.len() * 4 + k, r: p - self.com(b.body), gap, grip: ROLLS, creep: 0.0 });
        }
        out.extend(self.on_tracks());
        let mut id = self.wheels.len() * 4 + self.balls.len() + self.tracks.iter().map(|t| t.outside.len() * 2).sum::<usize>();
        for (b, r) in self.rigid.iter().enumerate() {
            let com = self.com(b);
            if com.y + r.reach + r.v.y.max(0.0) * h > -3.0 - self.world.top() {
                for (k, p) in r.corners.iter().enumerate() {
                    let at = self.mech.bodies[b].rot * (*p - r.com);
                    let (gap, n) = self.world.above(com + at);
                    out.push(Contact { body: b, wheel: None, belt: None, hit: None, lines: on_floor(n), id: id + k, r: at, gap, grip: PLASTIC, creep: 0.0 });
                }
            }
            id += r.corners.len();
            if let Some(t) = self.world.turf.as_ref().filter(|t| t.hilly() && com.y + r.reach > -3.0 - t.top) {
                for (k, p) in r.belly.iter().enumerate() {
                    let at = self.mech.bodies[b].rot * (*p - r.com);
                    let (gap, n) = self.world.above(com + at);
                    if gap < 12.0 {
                        out.push(Contact { body: b, wheel: None, belt: None, hit: None, lines: on_floor(n), id: id + k, r: at, gap, grip: PLASTIC * t.grips(com + at), creep: 0.0 });
                    }
                }
            }
            id += r.belly.len();
        }
        out
    }

    fn tick(&mut self, h: f64, orders: &[Order]) {
        // What only leans on it as it stands there may go to sleep.
        let pushes = |(k, p): (usize, &Power)| if self.mech.motors[k].dead { false } else if self.mech.motors[k].servo { p.off > 0.3 } else { orders.get(k).is_some_and(|o| o.to != 0.0) };
        let stirs = self.moves() || self.power.iter().enumerate().any(pushes);
        let mut a = std::mem::replace(&mut self.matrix, Blocks { row: vec![], below: vec![], then: vec![], data: vec![], y: vec![] });
        a.clear();
        let bodies = &self.mech.bodies;
        // Everything goes on as it does, and falls.
        for (b, r) in self.rigid.iter().enumerate() {
            let k = a.row[b];
            let rot = DMat3::from_quat(bodies[b].rot);
            let turn = rot * r.inertia * rot.transpose() * (1.0 / (ARM * ARM));
            let (v, w) = (r.v * (1.0 - 0.05 * h) + self.fall * h, r.free(bodies[b].rot, h) * (1.0 - 0.3 * h) * ARM);
            let spin = turn * w;
            for i in 0..3 {
                a.data[k][i * 7] += r.mass;
                a.y[k][i] += r.mass * v[i];
                a.y[k][3 + i] += spin[i];
                for j in 0..3 {
                    a.data[k][(3 + i) * 6 + 3 + j] += turn.col(j)[i];
                }
            }
        }
        let com: Vec<DVec3> = (0..bodies.len()).map(|b| self.com(b)).collect();
        let place = |b: usize, p: DVec3| bodies[b].rot * p;
        let lever = |b: usize, p: DVec3| bodies[b].pos + bodies[b].rot * p - com[b];
        let mend = MEND / h;
        for j in &self.mech.joints {
            let (ra, rb) = (lever(j.a, j.at[0]), lever(j.b, j.at[1]));
            let gap = com[j.a] + ra - com[j.b] - rb;
            let (na, nb) = (place(j.a, j.axis[0]), place(j.b, j.axis[1]));
            let (u, v) = na.any_orthonormal_pair();
            let to = gap - na * gap.dot(na);
            for e in [u, v, na].into_iter().take(if j.slides { 2 } else { 3 }) {
                a.wish(&[(j.a, e, (ra - gap + to).cross(e)), (j.b, -e, -rb.cross(e))], (-mend * gap.dot(e)).clamp(-400.0, 400.0), FIRM);
            }
            if !j.ball {
                for e in [u, v] {
                    a.wish(&[(j.a, DVec3::ZERO, e * ARM), (j.b, DVec3::ZERO, -e * ARM)], mend * ARM * na.cross(nb).dot(e), FIRM);
                }
            }
            if j.splined {
                let off = turned_about(bodies[j.a].rot, bodies[j.b].rot, j.axis[0]);
                a.wish(&[(j.b, DVec3::ZERO, na * ARM), (j.a, DVec3::ZERO, -na * ARM)], -mend * ARM * off, FIRM);
            }
            let Some(k) = j.drive else { continue };
            // A motor pulls the less the faster it turns, and its own insides take a moment to get going.
            let (m, p) = (&self.mech.motors[k], &self.power[k]);
            let (free, stall) = (p.free * self.boost, p.stall * self.boost / p.outs);
            let row = [(j.b, DVec3::ZERO, na * ARM), (j.a, DVec3::ZERO, -na * ARM)];
            let most = stall * h / ARM;
            let Order { to: order, hold } = orders.get(k).copied().filter(|_| !m.dead).unwrap_or_default();
            a.wish(&row, p.pace * ARM, stall * 0.04 / (free * ARM * ARM));
            if m.servo && !m.dead {
                let want = ((order - m.angle) * 25.0).clamp(-p.free, p.free);
                a.wish(&row, want * ARM, HOLD.min(most / (p.off * ARM).max(1e-9)));
            } else if order == 0.0 && hold {
                // Its gears hold it where it is, up to its strength.
                a.wish(&row, 0.0, HOLD.min(most / (p.pace.abs() * ARM).max(1e-9)));
            } else {
                let hard = if order != 0.0 { 1.0 } else { 0.12 };
                a.wish(&row, order.clamp(-1.0, 1.0) * free * ARM, hard * most / (free * ARM));
            }
        }
        // Rings stay where they are pushed to. What they go into is not turned as fast at once, but in a moment.
        let was = |row: &super::shift::Row| super::shift::pace(row, |b| (self.rigid[b].v, self.rigid[b].w));
        for s in &self.mech.shifters {
            let row = self.mech.slides(s, &com);
            a.wish(&row, 0.0, HOLD.min(SLIDES * h / was(&row).abs().max(1e-9)));
        }
        for row in self.mech.coupled() {
            a.wish(&row, was(&row) * 0.85, FIRM);
        }
        for (row, off) in self.mech.forked(&com) {
            a.wish(&row, (-mend * off).clamp(-400.0, 400.0), FIRM);
        }
        for (row, room) in self.mech.limits(&com) {
            if room + was(&row) * h < 0.0 {
                a.wish(&row, if room > 0.0 { -room } else { -0.2 * room } / h, 1e6);
            }
        }
        for r in &self.rubs {
            let j = &self.mech.joints[r.joint];
            let (row, weight) = (|e: DVec3| [(j.b, DVec3::ZERO, e * ARM), (j.a, DVec3::ZERO, -e * ARM)], HOLD.min(r.most * h / ARM / (r.pace * ARM).max(1e-9)));
            // What holds goes back to where it held.
            let q = bodies[j.a].rot.inverse() * bodies[j.b].rot * r.rest.inverse();
            let off = place(j.a, DVec3::new(q.x, q.y, q.z) * 2.0 * q.w.signum()) * if weight < HOLD { 0.0 } else { 1.0 };
            let lines = match r.about {
                Some(e) => vec![place(j.a, e)],
                None if j.ball => DVec3::AXES.to_vec(),
                None => vec![place(j.a, j.axis[0])],
            };
            for e in lines {
                a.wish(&row(e), -0.1 / h * off.dot(e) * ARM, weight);
            }
        }
        let all: f64 = self.rigid.iter().map(|r| r.mass).sum();
        for s in &self.mech.springs {
            let j = &self.mech.joints[s.joint];
            let (n, rb) = (place(j.a, j.axis[0]), lever(j.b, j.at[1]));
            let ra = com[j.b] + rb - com[j.a];
            let (row, arm) = match s.turns {
                true => ([(j.b, DVec3::ZERO, n * ARM), (j.a, DVec3::ZERO, -n * ARM)], ARM),
                false => ([(j.b, n, rb.cross(n)), (j.a, -n, -ra.cross(n))], 1.0),
            };
            let gone = self.mech.gone(s) * arm;
            let force = |x: f64| x * SPRING / NEWTON * N;
            let (stiff, slow) = (force(s.stiff), force(s.slow));
            a.wish(&row, -gone / h, stiff * h * h);
            // It swings back once or twice; a damper hardly.
            let soft = if stiff > 0.0 { stiff } else { slow };
            a.wish(&row, 0.0, 0.5 * (soft * all / 4.0).sqrt() * (1.0 + (slow / soft.max(1.0)).min(6.0)) * h);
            if let Some([low, high]) = s.range.map(|r| r.map(|x| x * arm)) {
                let past = gone - gone.clamp(low, high);
                if past != 0.0 {
                    a.wish(&row, -0.2 * past / h, 2e4);
                }
            }
        }
        for d in &self.mech.differentials {
            let n = place(d.body[0], d.axis) * ARM;
            a.wish(&[(d.body[1], DVec3::ZERO, n), (d.body[2], DVec3::ZERO, n), (d.body[0], DVec3::ZERO, -n * 2.0)], 0.0, FIRM);
        }
        for row in self.mech.belts.iter().flat_map(|b| self.mech.pulls_on(b)) {
            a.wish(&row, 0.0, FIRM);
        }
        for m in &self.mech.meshes {
            if let Some(rows) = self.mech.teeth(m, &com) {
                a.wish(&rows, 0.0, FIRM);
            }
        }
        a.split();
        // Without the floor.
        let mut y = a.y.clone();
        a.down(&mut y, 0, &mut Vec::new());
        let mut free = y.clone();
        a.up(&mut free);
        // What touches it, and how each push there acts on every other.
        let mut touch: Vec<Contact> = self.places().into_iter().filter(|c| c.gap < 2.0 + (self.rigid[c.body].v + self.rigid[c.body].w.cross(c.r)).dot(-c.lines[0]).max(0.0) * h * 1.5).collect();
        let rolls = |c: &Contact| c.wheel.is_some() || c.belt.is_some();
        touch.sort_by(|x, y| (!rolls(x), x.gap).partial_cmp(&(!rolls(y), y.gap)).unwrap());
        let on_wheels = touch.iter().filter(|c| rolls(c)).count();
        touch.truncate(on_wheels.max(4) + 12);
        let mut bounce = vec![0.0f64; touch.len()];
        let mut pushes = None;
        if !self.world.things.is_empty() {
            let heavy = self.rigid.iter().max_by(|a, b| a.mass.total_cmp(&b.mass)).map_or(DVec3::ZERO, |r| r.v);
            let mid = self.weight().1;
            let v = self.rigid.iter().map(|r| r.v * r.mass).sum::<DVec3>() / all;
            self.world.work(h, &super::machines::Rider { at: mid, v, bobs: heavy.y });
            self.world.fall(self.fall, h);
            let found = self.bumps(&com, h, stirs);
            for c in self.smash(found, h) {
                bounce.push(self.world.bounce(c.hit.unwrap().thing));
                touch.push(c);
            }
            pushes = Some(Pushes::new(&mut self.world, h));
        }
        // How fast each place comes closer.
        let near: Vec<f64> = (touch.iter())
            .map(|c| {
                let r = &self.rigid[c.body];
                c.hit.map_or(0.0, |t| self.world.along(t.thing, t.r, c.lines[0])) - (r.v + self.fall * h + r.w.cross(c.r)).dot(c.lines[0])
            })
            .collect();
        let k = touch.len() * 3;
        let mut push = vec![0.0f64; k];
        if k > 0 || pushes.is_some() {
            // (what a chain lies on pushes its frame and turns its gear)
            let row = |c: &Contact, e: DVec3| {
                let along = c.belt.map_or(DVec3::ZERO, |b| b.turn * b.way.dot(e));
                let own = (a.row[c.body], six(e, (c.r.cross(e) - along) / ARM));
                [Some(own), c.belt.map(|b| (a.row[b.gear], six(DVec3::ZERO, along / ARM)))]
            };
            let rows: Vec<[Option<(usize, Six)>; 2]> = touch.iter().flat_map(|c| c.lines.map(|e| row(c, e))).collect();
            let half: Vec<(Vec<Six>, Vec<usize>)> = rows
                .iter()
                .map(|row| {
                    let mut z = vec![[0.0; 6]; a.y.len()];
                    let mut first = usize::MAX;
                    for (r, x) in row.iter().flatten() {
                        (0..6).for_each(|c| z[*r][c] += x[c]);
                        first = first.min(*r);
                    }
                    let mut on = Vec::new();
                    a.down(&mut z, first, &mut on);
                    (z, on)
                })
                .collect();
            let mut w = vec![0.0f64; k * k];
            for i in 0..k {
                for j in 0..=i {
                    let x: f64 = half[i].1.iter().map(|r| (0..6).map(|c| half[i].0[*r][c] * half[j].0[*r][c]).sum::<f64>()).sum();
                    (w[i * k + j], w[j * k + i]) = (x, x);
                }
            }
            let now: Vec<f64> = rows.iter().map(|row| row.iter().flatten().map(|(r, x)| (0..6).map(|c| x[c] * free[*r][c]).sum::<f64>()).sum()).collect();
            // How fast the thing at a place goes along each line, and how easily it gives way.
            let theirs = |world: &World, n: usize, e: usize| touch[n].hit.map_or(0.0, |x| world.along(x.thing, x.r, touch[n].lines[e]));
            let soft: Vec<[f64; 3]> = touch.iter().map(|c| c.hit.map_or([0.0; 3], |x| c.lines.map(|e| self.world.things[x.thing].gives(x.r, e)))).collect();
            let give = |world: &mut World, n: usize, e: usize, by: f64| {
                if let Some(x) = touch[n].hit {
                    world.things[x.thing].push(x.r, touch[n].lines[e] * -by);
                }
            };
            let spring = 2.0 * (self.wheels.len() + self.tracks.len() * 2).max(1) as f64 * SINKS / (self.rigid.iter().map(|r| r.mass).sum::<f64>() * FALL * h * h);
            let sinks: Vec<f64> = touch.iter().map(|c| if c.hit.is_none() { spring } else { 0.0 }).collect();
            let want: Vec<f64> = (touch.iter().enumerate())
                .map(|(n, c)| match c.hit {
                    Some(_) => World::wanted(c.gap, theirs(&self.world, n, 0) - now[n * 3], bounce[n], h),
                    // (what is pressed in deep comes up again no faster than so)
                    None => (-c.gap / h).min(300.0 + sinks[n] * self.pressed.get(&c.id).map_or(0.0, |p| p[0])),
                })
                .collect();
            for (n, (c, p)) in touch.iter().zip(push.chunks_mut(3)).enumerate() {
                p.copy_from_slice(&match c.hit {
                    Some(x) => self.leaned.at(x.key, x.seat),
                    None => self.pressed.get(&c.id).copied().unwrap_or_default(),
                });
                (0..3).for_each(|e| give(&mut self.world, n, e, p[e]));
            }
            // Round and round until they agree: up as hard as it takes, sideways no harder than it grips.
            for turn in 0..pushes.as_ref().map_or(60, |p| p.rounds().max(60)) {
                let mut most = 0.0f64;
                let calm = pushes.as_mut().is_none_or(|p| p.round(&mut self.world) < p.enough);
                if k > 0 && turn >= 60 && calm {
                    break;
                }
                for n in 0..touch.len() {
                    let speed = |push: &[f64], i: usize| now[i] + (0..k).map(|j| w[i * k + j] * push[j]).sum::<f64>();
                    let i = n * 3;
                    let up = (push[i] + (want[n] - sinks[n] * push[i] - speed(&push, i) + theirs(&self.world, n, 0)) / ((w[i * k + i] + soft[n][0] + sinks[n]) * 1.0001)).max(0.0);
                    let by = up - push[i];
                    most = most.max(by.abs());
                    push[i] = up;
                    give(&mut self.world, n, 0, by);
                    let creep = touch[n].creep;
                    let gives = (w[(i + 1) * k + i + 1] + soft[n][1]).max(w[(i + 2) * k + i + 2] + soft[n][2]) * 1.0001 + creep;
                    let side = [1, 2].map(|e| push[i + e] - (speed(&push, i + e) - theirs(&self.world, n, e) + creep * push[i + e]) / gives);
                    let side = share(side, up * touch[n].grip);
                    for e in 0..2 {
                        let by = side[e] - push[i + 1 + e];
                        most = most.max(by.abs());
                        push[i + 1 + e] = side[e];
                        give(&mut self.world, n, 1 + e, by);
                    }
                }
                if most < 1e-4 * all * FALL * h && calm {
                    break;
                }
            }
            for (p, (z, on)) in push.iter().zip(&half) {
                for r in on {
                    for c in 0..6 {
                        y[*r][c] += p * z[*r][c];
                    }
                }
            }
        }
        a.up(&mut y);
        if self.brittle {
            let pushes: Vec<(usize, DVec3, DVec3)> = touch.iter().zip(push.chunks(3)).map(|(c, p)| (c.body, c.r, (0..3).map(|e| c.lines[e] * p[e]).sum())).collect();
            let smashed: Vec<_> = self.kicks.iter().map(|k| (k.body, k.r, k.way * k.hurts)).collect();
            self.feel(pushes.into_iter().chain(smashed), h);
        }
        // On with it.
        let v: Vec<(DVec3, DVec3)> = a.row.iter().map(|r| (DVec3::from_slice(&y[*r][..3]).clamp_length_max(2e5), (DVec3::from_slice(&y[*r][3..]) / ARM).clamp_length_max(2e3))).collect();
        self.step = h;
        let mut drags = 0.0;
        let mut knocks: Vec<(usize, Knock)> = Vec::new();
        for ((c, p), near) in touch.iter().zip(push.chunks(3)).zip(near) {
            let slides = (0..3).skip(1).map(|e| c.goes(&v, e) - c.hit.map_or(0.0, |t| self.world.along(t.thing, t.r, c.lines[e]))).fold(0.0, f64::hypot);
            if c.wheel.is_none() && c.grip == PLASTIC {
                drags += p[1].hypot(p[2]) / h * slides;
            }
            let other = c.hit.map(|t| &self.world.things[t.thing]).filter(|t| !t.fixed).map_or(f64::MAX, |t| t.grams);
            let soft = c.wheel.is_some_and(|w| self.wheels[w].tyre());
            let Some(k) = Knock::new(p[0], near, self.rigid[c.body].mass.min(other), soft) else { continue };
            match knocks.iter_mut().find(|x| x.0 == c.body && x.1.soft == soft) {
                Some((_, x)) => x.joules += k.joules,
                None => knocks.push((c.body, k)),
            }
        }
        self.drags += (drags - self.drags) * (h * 20.0).min(1.0);
        self.knocks.extend(knocks.into_iter().map(|k| k.1));
        super::heard::loudest(&mut self.knocks);
        (self.pressed, self.leaned) = (HashMap::new(), Pressed::default());
        for (c, p) in touch.iter().zip(push.chunks(3)) {
            let p = [p[0], p[1], p[2]];
            match c.hit {
                Some(x) => {
                    self.leaned.put(x.key, x.seat, p);
                    self.world.lean(x.thing, c.lines[0] * p[0]);
                    if p[0] > 0.0 {
                        self.world.struck(x.thing);
                    }
                }
                None => drop(self.pressed.insert(c.id, p)),
            }
        }
        for (n, w) in self.wheels.iter_mut().enumerate() {
            let own = || touch.iter().zip(push.chunks(3)).filter(|x| x.0.wheel == Some(n));
            let load = own().map(|x| x.1[0]).sum::<f64>() / h / FALL;
            w.load += (load - w.load) * (h * 8.0).min(1.0);
            w.slides = own().filter(|x| x.1[0] > 0.0).map(|x| [1, 2].map(|e| (v[w.body].0 + v[w.body].1.cross(x.0.r)).dot(x.0.lines[e]) - x.0.hit.map_or(0.0, |t| self.world.along(t.thing, t.r, x.0.lines[e])))).map(|x| x[0].hypot(x[1])).fold(0.0, f64::max);
        }
        for (n, b) in self.balls.iter_mut().enumerate() {
            let load = self.pressed.get(&(self.wheels.len() * 4 + n)).map_or(0.0, |p| p[0]) / h / FALL;
            b.load += (load - b.load) * (h * 8.0).min(1.0);
        }
        for (n, t) in self.tracks.iter_mut().enumerate() {
            let own = touch.iter().zip(push.chunks(3)).filter(|x| x.0.belt.is_some_and(|b| b.track == n));
            t.load += (own.map(|x| x.1[0]).sum::<f64>() / h / FALL - t.load) * (h * 8.0).min(1.0);
        }
        for (k, p) in self.power.iter_mut().enumerate() {
            p.pace = self.mech.speed_of(k, &v).unwrap_or(0.0);
            let m = &mut self.mech.motors[k];
            // (one without power is where it should be wherever it is)
            let order = if m.dead { if m.servo { m.angle } else { 0.0 } } else { orders.get(k).copied().unwrap_or_default().to };
            p.off = (((order - m.angle) * 25.0).clamp(-p.free, p.free) - p.pace).abs();
            let free = p.free * self.boost;
            p.works = if m.servo { (p.off / p.free).min(1.0) } else if order == 0.0 { 0.0 } else { (order - p.pace / free).abs().min(1.0) };
            m.angle += p.pace * h;
        }
        for r in &mut self.rubs {
            let j = &self.mech.joints[r.joint];
            let w = v[j.b].1 - v[j.a].1;
            r.pace = match r.about {
                None if j.ball => w.length(),
                e => w.dot(self.mech.bodies[j.a].rot * e.unwrap_or(j.axis[0])).abs(),
            };
        }
        let turns = self.mech.turned_by(&v, h);
        for (b, (body, r)) in self.mech.bodies.iter_mut().zip(&mut self.rigid).enumerate() {
            (r.v, r.w) = v[b];
            body.rot = (turns[b] * body.rot).normalize();
            body.pos = com[b] + r.v * h - body.rot * r.com;
        }
        self.mech.chains_go();
        self.kicked();
        for r in &mut self.rubs {
            if HOLD > r.most * h / ARM / (r.pace * ARM).max(1e-9) {
                let j = &self.mech.joints[r.joint];
                r.rest = self.mech.bodies[j.a].rot.inverse() * self.mech.bodies[j.b].rot;
            }
        }
        self.matrix = a;
        if let Some(p) = pushes {
            p.done(&mut self.world, h);
        }
        self.world.give_way(all, h);
    }

    /// What it runs into so hard that this gives way falls apart, and slows it down a little. The other places are left.
    fn smash(&mut self, mut found: Vec<Contact>, h: f64) -> Vec<Contact> {
        let all: f64 = self.rigid.iter().map(|r| r.mass).sum();
        let mut hits: Vec<(usize, Kick)> = Vec::new();
        for c in &found {
            let n = c.hit.unwrap().thing;
            let Some(b) = self.world.things[n].breaks else { continue };
            let r = &self.rigid[c.body];
            let near = -(r.v + r.w.cross(c.r)).dot(c.lines[0]);
            // (a light car has to break through too, and a heavy one is stopped a little by a fence)
            let least = (b.holds / all).clamp(Breaks::GENTLE, HARDEST);
            if near < least || c.gap > near * h {
                continue;
            }
            let k = Kick { body: c.body, r: c.r, way: c.lines[0], near, push: all * least * 0.5, hurts: all * near * 0.6 };
            match hits.iter_mut().find(|x| x.0 == n) {
                Some(x) if x.1.near >= near => {}
                Some(x) => x.1 = k,
                None => hits.push((n, k)),
            }
        }
        for (n, k) in hits {
            let grams = self.world.things[n].grams;
            self.world.smash(n);
            self.knocks.extend(Knock::new(k.push, k.near, grams, false));
            self.kicks.push(k);
        }
        found.retain(|c| !self.world.things[c.hit.unwrap().thing].gone);
        found
    }

    /// Slows it down, all of it at once, by what it broke through.
    fn kicked(&mut self) {
        for k in std::mem::take(&mut self.kicks) {
            let (all, mid) = self.weight();
            let mut heavy = DMat3::from_diagonal(DVec3::splat(all * 25.0));
            for (b, r) in self.rigid.iter().enumerate() {
                let d = self.com(b) - mid;
                heavy += (DMat3::IDENTITY * (d.length_squared() + 100.0) - DMat3::from_cols(d * d.x, d * d.y, d * d.z)) * r.mass;
            }
            let push = k.way * k.push;
            let (v, w) = (push / all, (heavy.inverse() * (self.com(k.body) + k.r - mid).cross(push)).clamp_length_max(6.0));
            for b in 0..self.rigid.len() {
                let d = self.com(b) - mid;
                self.rigid[b].v += v + w.cross(d);
                self.rigid[b].w += w;
            }
        }
    }

    /// Where it touches things: the deepest places.
    fn bumps(&mut self, com: &[DVec3], h: f64, stirs: bool) -> Vec<Contact> {
        let at: Vec<Place> = com.iter().zip(&self.mech.bodies).map(|(c, b)| (*c, b.rot)).collect();
        let v: Vec<(DVec3, DVec3)> = self.rigid.iter().map(|r| (r.v, r.w)).collect();
        let mut found = self.world.bumps(&self.solids, &at, &v, h, stirs);
        found.sort_by(|a, b| a.spot.gap.total_cmp(&b.spot.gap));
        found.truncate(BUMPS);
        (found.into_iter())
            .map(|b| {
                let (s, r) = (b.spot, b.spot.at - com[b.body]);
                let hit = Some(Hit { thing: b.thing, r: s.at - self.world.things[b.thing].at.0, key: s.id, seat: at[b.body].1.inverse() * r });
                let mut belt = None;
                let (wheel, grip, creep) = match self.treads[b.body][b.piece] {
                    Tread::Track(n) => {
                        let (t, own) = (&self.tracks[n], &self.mech.bodies[b.body]);
                        let p = own.rot.inverse() * (s.at - own.pos);
                        let near = (0..t.outside.len()).min_by(|x, y| t.outside[*x][0].distance_squared(p).total_cmp(&t.outside[*y][0].distance_squared(p)));
                        belt = near.and_then(|k| self.along(n, k));
                        (None, t.grip, 0.0)
                    }
                    Tread::Wheel(n) => {
                        let w = &self.wheels[n];
                        let turns = v[b.body].1.dot(at[b.body].1 * w.axis).abs() * w.radius;
                        (Some(n), w.grip * if w.slides > 40.0 { 0.85 } else { 1.0 }, CREEP * turns / (w.grip * w.load.max(2.0) * FALL * self.step))
                    }
                    Tread::Ball => (None, ROLLS, 0.0),
                    Tread::Plain => (None, PLASTIC, 0.0),
                };
                Contact { body: b.body, wheel, belt, hit, lines: across(s.way), id: usize::MAX, r, gap: s.gap, grip, creep }
            })
            .collect()
    }

    /// How far along a line from `from` that goes `way` it is hit.
    pub fn hit(&self, from: DVec3, way: DVec3) -> Option<f64> {
        let hits = self.solids.iter().enumerate().filter_map(|(b, s)| super::things::hit(&s.0, (self.com(b), self.mech.bodies[b].rot), from, way));
        hits.min_by(f64::total_cmp)
    }

    /// Whether any of it is in something on the floor.
    pub fn in_the_way(&self) -> bool {
        let at: Vec<Place> = (0..self.rigid.len()).map(|b| (self.com(b), self.mech.bodies[b].rot)).collect();
        self.world.in_the_way(&self.solids, &at)
    }

    // ------------------------------------------------------------ what its motors are for

    /// How a wheel is turned about the upright: the way it rolls.
    fn rolls_to(&self, w: &Wheel) -> DVec3 {
        let a = self.mech.bodies[w.body].rot * w.axis;
        let way = DVec3::NEG_Y.cross(a);
        let way = DVec3::new(way.x, 0.0, way.z).normalize_or_zero();
        if way.dot(self.heading()) < 0.0 { -way } else { way }
    }

    /// Lets it sink onto its wheels, its motors held.
    pub fn settle(&mut self) {
        let held: Vec<Order> = self.mech.motors.iter().map(|m| Order { to: if m.servo { m.angle } else { 0.0 }, hold: true }).collect();
        self.run(0.6, &held);
        // (what the wheels carry is shown a little late: here as it is)
        for (k, w) in self.wheels.iter_mut().enumerate() {
            w.load = self.pressed.iter().filter(|x| *x.0 / 4 == k).map(|x| x.1[0]).sum::<f64>() / self.step / FALL;
        }
        for (k, b) in self.balls.iter_mut().enumerate() {
            b.load = self.pressed.get(&(self.wheels.len() * 4 + k)).map_or(0.0, |p| p[0]) / self.step / FALL;
        }
        let mut id = self.wheels.len() * 4 + self.balls.len();
        for t in &mut self.tracks {
            let own = id..id + t.outside.len() * 2;
            id = own.end;
            t.load = self.pressed.iter().filter(|x| own.contains(x.0)).map(|x| x.1[0]).sum::<f64>() / self.step / FALL;
        }
    }

    /// Whether a motor turned forwards lets something down, as a fork.
    pub fn lowers(&self, k: usize) -> bool {
        let told = |x: f64| (0..self.power.len()).map(|n| Order { to: if n == k { x } else { 0.0 }, hold: true }).collect::<Vec<_>>();
        let mut rest = self.clone();
        rest.boost = 1.0;
        rest.run(0.25, &told(0.0));
        let was = rest.weight().1;
        rest.run(0.4, &told(if self.mech.motors[k].servo { 20f64.to_radians() } else { 0.5 }));
        // (down is +y)
        rest.weight().1.y - was.y > 0.02
    }

    /// How its driving rings stand, with the numbers of the parts in the model.
    pub fn in_gear(&self) -> Vec<super::shift::InGear> {
        let of = |v: Vec<usize>| v.into_iter().map(|p| self.parts[p]).collect();
        self.mech.in_gear().into_iter().map(|g| super::shift::InGear { ring: self.parts[g.ring], gears: of(g.gears), now: g.now.map(|p| self.parts[p]), by: of(g.by) }).collect()
    }

    /// Where a servo turns to change gear (degrees on its dial) and which gears are in there; empty for one that doesn't.
    pub fn stops(&self, k: usize) -> Vec<(f64, Vec<usize>)> {
        let built = self.mech.motors[k].built;
        self.mech.stops(k).into_iter().map(|(a, g)| (built + a.to_degrees(), g.into_iter().map(|p| self.parts[p]).collect())).collect()
    }

    /// The gears in which motor `k` turns the wheels, the fastest first.
    fn gears_for(&self, k: usize) -> Vec<Vec<Option<usize>>> {
        let ways = self.mech.ways().into_iter().skip(1);
        let mut out: Vec<(f64, Vec<Option<usize>>)> = ways.filter_map(|w| Some((self.turns_wheels(k, &w)?, w))).collect();
        out.sort_by(|a, b| b.0.total_cmp(&a.0));
        out.into_iter().map(|x| x.1).collect()
    }

    /// How fast motor `k` turns a wheel with its rings in those gears, if it does.
    fn turns_wheels(&self, k: usize, gears: &[Option<usize>]) -> Option<f64> {
        let mut m = self.mech.clone();
        m.told = Some(gears.to_vec());
        let want: Vec<f64> = (0..m.motors.len()).map(|n| if n == k { 1.0 } else { 0.0 }).collect();
        let slips = (0..m.joints.len()).flat_map(|k| (0..3).map(move |e| ((k, e), 0.0))).collect();
        let v = m.solve(&want, &Given { slips, ..Given::default() });
        let fast = self.wheels.iter().map(|w| (v[w.body].1 - v[0].1).length()).fold(0.0, f64::max);
        (m.speed_of(k, &v).unwrap_or(0.0) > 0.5 && fast > 0.01).then_some(fast)
    }

    /// Whether none of those motors turns a wheel as long as all of its driving rings are out of gear.
    pub fn needs_gear(&self, motors: &[usize]) -> bool {
        let none = &self.mech.ways()[0];
        !none.is_empty() && !motors.is_empty() && motors.iter().all(|k| self.turns_wheels(*k, none).is_none())
    }

    /// Tries each motor on the floor to see what it does. One that is out of gear is tried in its gears.
    pub fn jobs(&self) -> Vec<Job> {
        let (rest, idle) = self.settled();
        let mut out: Vec<Job> = (0..self.power.len()).map(|k| rest.job(k, &idle)).collect();
        for k in 0..out.len() {
            if out[k] != Job::Other || self.mech.motors[k].servo {
                continue;
            }
            for told in self.gears_for(k).into_iter().take(3) {
                let mut c = rest.clone();
                c.mech.told = Some(told);
                let job = c.job(k, &idle);
                if matches!(job, Job::Drives { .. } | Job::Steers { .. }) {
                    out[k] = job;
                    break;
                }
            }
        }
        out
    }

    /// It stands still on its wheels, with motors as strong as they are.
    fn settled(&self) -> (Car, Vec<Order>) {
        let mut rest = self.clone();
        rest.boost = 1.0;
        let idle = vec![Order { to: 0.0, hold: true }; self.power.len()];
        rest.run(0.25, &idle);
        (rest, idle)
    }

    /// What motor `k` does to a car that stands like that.
    fn job(&self, k: usize, idle: &[Order]) -> Job {
        let rest = self;
        let right = |way: DVec3| way.cross(DVec3::NEG_Y);
        let angle = |from: DVec3, to: DVec3| to.dot(right(from)).atan2(to.dot(from)).to_degrees();
        let m = &self.mech.motors[k];
        if m.stalled || !self.mech.joints.iter().any(|j| j.drive == Some(k)) {
            return Job::Nothing;
        }
        let told = |x: f64| idle.iter().enumerate().map(|(n, o)| Order { to: if n == k { x } else { 0.0 }, ..*o }).collect::<Vec<_>>();
        // Whether a little of it turns the wheels to a side.
        let mut try_it = rest.clone();
        let small = 20f64.to_radians();
        if m.servo { try_it.run(0.6, &told(small)) } else { try_it.run(0.12, &told(0.3)) }
        let gone = try_it.mech.motors[k].angle;
        let middle = rest.wheels.iter().map(|w| rest.com(w.body).dot(rest.heading())).sum::<f64>() / rest.wheels.len().max(1) as f64;
        let turned = |c: &Car| -> f64 {
            let v: Vec<f64> = c.wheels.iter().zip(&rest.wheels).map(|(w, was)| {
                let side = (rest.com(was.body).dot(rest.heading()) - middle).signum();
                (angle(c.heading(), c.rolls_to(w)) - angle(rest.heading(), rest.rolls_to(was))) * side
            }).collect();
            v.into_iter().max_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.0)
        };
        let side = turned(&try_it);
        if side.abs() > 3.0 && gone.abs() > 0.02 {
            let (low, high) = m.allowed();
            let ends = [low, high].map(|a| (a - m.built).to_radians());
            // As far as turns the wheels by 30 degrees, and no farther than the servo goes.
            let far = (30.0 / (side / gone).abs()).clamp(0.05, 1.2);
            let way = (side / gone).signum();
            let end = |x: f64| if m.servo { x.clamp(ends[0], ends[1]) } else { x };
            return Job::Steers { right: end(way * far), left: end(-way * far) };
        }
        // One way and the other: a car may slip more easily one way. A slow motor gets longer.
        let gone = |seconds: f64| {
            let [a, b] = [1.0, -1.0].map(|x| {
                let mut c = rest.clone();
                // (bit by bit: a small one turns more than half round)
                let (mut round, mut far) = (0.0, 0.0);
                for _ in 0..(seconds / 0.05) as i32 {
                    let (was, from) = (c.heading(), c.weight().1);
                    c.run(0.05, &told(x * if m.servo { small } else { 1.0 }));
                    round += angle(was, c.heading());
                    far += (c.weight().1 - from).dot(was);
                }
                (far, round)
            });
            ((a.0 - b.0) / 2.0, (a.1 - b.1) / 2.0)
        };
        [TRIAL, 2.0].map(gone).into_iter().find(|(ahead, round)| ahead.abs() > AHEAD || round.abs() > ROUND).map_or(Job::Other, |(ahead, right)| Job::Drives { ahead, right })
    }
}

#[cfg(test)]
pub mod tests {
    use super::super::tests::{at, lib, solid};
    use super::*;

    pub type Model = (Library, Vec<Instance>, crate::clutch::Weights);

    /// Parts of cars: a box `high` with holes for axles, a motor for either side, axles and a wheel with a tyre.
    fn kit(high: i32) -> (Library, crate::clutch::Weights) {
        let ring: String = (0..24)
            .map(|k| {
                let p = |k: i32| (k as f32 / 24.0 * std::f32::consts::TAU).sin_cos();
                let ((a, b), (c, d)) = (p(k), p(k + 1));
                format!("3 16 0 0 -8 {} {} -8 {} {} -8\n3 16 0 0 8 {} {} 8 {} {} 8\n", 40.0 * a, 40.0 * b, 40.0 * c, 40.0 * d, 40.0 * a, 40.0 * b, 40.0 * c, 40.0 * d)
            })
            .collect();
        let hole = |x: i32| format!("0 !BC_CONN PinHole {x} 0 -30 0 0 1 0 60\n");
        let studs = "0 !BC_CONN AntiStud 80 0 10 0 0 1\n0 !BC_CONN AntiStud 80 0 -10 0 0 -1\n";
        let lib = lib(&[
            ("box", &format!("Frame\n{}{}{}{studs}0 !BC_CONN Stud 0 -{high} 0 0 -1 0\n", solid([-100, -high, -30], [100, 0, 30]), hole(-80), hole(80))),
            // It stands on the box, held by one stud.
            ("mast", &format!("Mast\n{}0 !BC_CONN AntiStud 0 0 0 0 1 0\n", solid([-8, -90, -8], [8, 0, 8]))),
            ("motor", "Test Motor\n0 !BC_CONN Stud 0 0 10 0 0 -1\n0 !BC_CONN AxleHole 0 0 10 0 0 1 0 20"),
            ("motorb", "Test Motor\n0 !BC_CONN Stud 0 0 -10 0 0 1\n0 !BC_CONN AxleHole 0 0 -10 0 0 -1 0 20"),
            ("axle", &format!("Axle\n{}0 !BC_CONN Axle 0 0 -60 0 0 1 0 120", solid([-6, -6, -60], [6, 6, 60]))),
            ("half", "Axle\n0 !BC_CONN Axle 0 0 12 0 0 1 0 48"),
            ("halfb", "Axle\n0 !BC_CONN Axle 0 0 -12 0 0 -1 0 48"),
            ("wheel", &format!("Wheel 80 with Tyre\n{ring}0 !BC_CONN AxleHole 0 0 -8 0 0 1 0 16")),
            ("skid", &format!("Skid\n{}", solid([-10, -20, -10], [10, 40, 10]))),
        ]);
        let grams = [("box", 200.0), ("motor", 40.0), ("motorb", 40.0), ("axle", 1.0), ("half", 1.0), ("halfb", 1.0), ("wheel", 10.0), ("skid", 2.0), ("mast", 8.0)];
        (lib, crate::clutch::Weights { by_part: grams.iter().map(|(n, g)| (crate::splittable::norm(&format!("{n}.dat")), *g)).collect(), source: None })
    }

    /// A box on four wheels with rubber tyres, 160 between the axles and 100 between the wheels; the motor turns
    /// the axle at +x.
    pub fn model(high: i32) -> Model {
        let (lib, weights) = kit(high);
        let mut parts = vec![at("box", 0.0, 0.0, 0.0, 0.0), at("motor", 80.0, 0.0, 0.0, 0.0)];
        for x in [-80.0, 80.0] {
            parts.push(at("axle", x, 0.0, 0.0, 0.0));
            parts.extend([-50.0, 50.0].map(|z| at("wheel", x, 0.0, z, 0.0)));
        }
        (lib, parts, weights)
    }

    /// The same with a motor for each of two wheels, and a skid instead of the others.
    pub fn robot() -> Model {
        let (lib, weights) = kit(40);
        let mut parts = vec![at("box", 0.0, 0.0, 0.0, 0.0), at("skid", -80.0, 0.0, 0.0, 0.0)];
        for (motor, half, z) in [("motor", "half", 50.0), ("motorb", "halfb", -50.0)] {
            parts.extend([at(motor, 80.0, 0.0, 0.0, 0.0), at(half, 80.0, 0.0, 0.0, 0.0), at("wheel", 80.0, 0.0, z, 0.0)]);
        }
        (lib, parts, weights)
    }

    /// A box on two chains, 160 between the gears that each runs round and 100 between the two, with a motor for each.
    pub fn tank() -> Model {
        let (mut lib, weights) = kit(40);
        for (n, t) in crate::chain::tests::parts().custom {
            lib.put_virtual(&n, t);
        }
        let mut parts = vec![at("box", 0.0, 0.0, 0.0, 0.0), at("motor", 80.0, 0.0, 0.0, 0.0), at("motorb", 80.0, 0.0, 0.0, 0.0)];
        for (half, z) in [("half", 50.0), ("halfb", -50.0)] {
            let gears = [-80.0, 80.0].map(|x| at("gear40", x, 0.0, z, 0.0));
            parts.extend([-80.0, 80.0].map(|x| at(half, x, 0.0, 0.0, 0.0)));
            parts.extend(gears.clone());
            let (name, places) = crate::chain::laid(&mut lib, &gears, None).unwrap();
            parts.extend(places.into_iter().map(|m| Instance { m, name: name.clone(), ..gears[0].clone() }));
        }
        (lib, parts, weights)
    }

    /// It stands on its tracks, goes the way they roll, as fast as they do, and turns on the spot.
    #[test]
    fn a_tank_drives_on_its_tracks() {
        let (mut l, i, w) = tank();
        let mut c = Car::new(&mut l, &i, &w).unwrap();
        assert_eq!((c.bodies(), c.wheels(), c.tracks(), c.parts.len()), (5, 0, 2, i.len()), "{}", c.about(&mut l));
        c.settle();
        let all = c.weight().0;
        let [front, rear, drags] = c.balance();
        assert!((front + rear - all).abs() < 0.05 * all && drags < 0.02 * all, "{front} {rear} {drags} of {all}");
        assert!(c.tilt() < 1.0 && c.feet().len() == 2 && c.feet().iter().all(|f| (f[4] - all / 2.0).abs() < 0.1 * all && f[2] > 120.0), "{:?}", c.feet());
        let jobs = c.jobs();
        assert!(jobs.len() == 2 && jobs.iter().all(|j| matches!(j, Job::Drives { .. })), "{jobs:?}");
        let ways: Vec<(f64, f64)> = jobs.iter().map(|j| if let Job::Drives { ahead, right } = j { (ahead.signum(), right.signum()) } else { (0.0, 0.0) }).collect();
        let go = |c: &mut Car, seconds: f64, o: [Order; 2]| (0..(seconds * 10.0) as i32).for_each(|_| c.run(0.1, &o));
        let told = |a: f64, b: f64| [Order { to: a, hold: false }, Order { to: b, hold: false }];
        go(&mut c, 2.0, told(ways[0].0, ways[1].0));
        // (as far for each turn as 20 links of 16)
        let rolls = c.power[0].pace.abs() * 320.0 / TAU / 2500.0;
        assert!(c.speed() > 0.9 * rolls && c.speed() < 1.02 * rolls && c.tilt() < 2.0, "{} m/s, its tracks {rolls}", c.speed());
        assert!(c.mech.belts.iter().all(|b| b.gone.abs() > 300.0), "{}", c.about(&mut l));
        let was = c.heading();
        go(&mut c, 0.3, [Order { to: 0.0, hold: true }; 2]);
        go(&mut c, 1.0, told(ways[0].1, ways[1].1));
        assert!(was.dot(c.heading()) < 0.9 && c.tilt() < 3.0, "it turns on the spot: {was} {}", c.heading());
        // At rest it stays where it is, also on a slope that plastic would slide down.
        c.put(DVec3::ZERO, 0.0);
        c.settle();
        let from = c.weight().1;
        go(&mut c, 1.0, [Order { to: 0.0, hold: true }; 2]);
        assert!(c.weight().1.distance(from) < 1.0, "{}", c.weight().1.distance(from));
        // Each link is drawn where the chain has taken it.
        let (own, poses) = (c.pieces(&[]), c.poses(DVec3::ZERO));
        assert_eq!((own.len(), poses.len()), (own.len(), own.len()));
        assert_eq!(own.iter().map(|p| p.len()).sum::<usize>(), i.len());
        go(&mut c, 0.7, told(ways[0].0, ways[1].0));
        let poses = c.poses(DVec3::ZERO);
        let links: Vec<Vec3> = own.iter().zip(&poses).filter(|x| x.0.len() == 1 && x.0[0].name.contains("3711")).map(|x| x.1.transform_point3(x.0[0].m.w_axis.truncate())).collect();
        assert!(links.len() == i.len() - 11);
        let low = links.iter().map(|p| p.y).fold(f32::MIN, f32::max);
        assert!((-8.0..-4.0).contains(&low), "the lowest links lie on the floor: {low}");
        let near = |k: usize, d: usize| links[k].distance(links[(k + d) % (links.len() / 2)]);
        assert!((0..links.len() / 2).all(|k| near(k, 1) < 17.5), "they hang together");
    }

    /// A robot that is one part, as the bundle has it: the lines for TPBot, on a box with two rings and a ball.
    pub fn robot_part() -> Library {
        let ring = |z: f32| -> String {
            (0..24)
                .map(|k| {
                    let p = |k: i32| (k as f32 / 24.0 * std::f32::consts::TAU).sin_cos();
                    let ((a, b), (c, d)) = (p(k), p(k + 1));
                    let at = |s: f32, c: f32, z: f32| format!("{} {} {z}", -58.7 + 77.0 * s, -77.0 + 77.0 * c);
                    [-15.0, 15.0].map(|e| format!("3 0 -58.7 -77 {} {} {}\n", z + e, at(a, b, z + e), at(c, d, z + e))).concat()
                })
                .collect()
        };
        let body = solid([-140, -220, -105], [140, -28, 105]) + &solid([60, -30, -5], [70, 0, 5]);
        lib(&[("bot", &format!("TPBOT\n{body}{}{}", ring(-135.1), ring(135.1))), ("brick", &format!("Brick\n{}", solid([-20, 0, -20], [20, 24, 20])))])
    }

    /// Its two wheels turn by a motor each: it goes the way it looks, turns on the spot, and weighs what the bundle says.
    #[test]
    fn a_robot_that_is_one_part_drives() {
        let mut l = robot_part();
        let i = [at("bot", 0.0, 0.0, 0.0, 0.0), at("brick", 0.0, -244.0, 0.0, 0.0)];
        let mut c = Car::new(&mut l, &i, &Default::default()).unwrap();
        let sides: Vec<_> = c.motors().iter().map(|m| m.wheel).collect();
        assert_eq!((c.bodies(), c.wheels(), &sides[..]), (3, 2, &[Some(Side::Left), Some(Side::Right)][..]), "{}", c.about(&mut l));
        assert!(c.ahead.x > 0.99, "{}", c.ahead);
        assert!((c.weight().0 - 380.0 - c.weight().0.min(2.0)).abs() < 3.0, "{}", c.weight().0);
        let jobs = c.jobs();
        let [Job::Drives { ahead: a, right: r }, Job::Drives { ahead: b, right: s }] = jobs[..] else { panic!("{jobs:?}") };
        assert!(a > AHEAD && b > AHEAD && r > ROUND && s < -ROUND, "{jobs:?}");
        c.settle();
        let [front, rear, drags] = c.balance();
        assert!(front > 60.0 && rear > 200.0 && drags < 1.0, "{front} {rear} {drags}");
        let full = Order { to: 1.0, hold: false };
        (0..30).for_each(|_| c.run(0.1, &[full; 2]));
        let from = c.weight().1;
        assert!((0.45..0.55).contains(&c.speed()) && from.x > 3000.0 && from.z.abs() < 200.0, "{} m/s, {from}", c.speed());
        c.put(DVec3::ZERO, 0.0);
        c.run(0.4, &[Order { to: 0.5, hold: false }, Order { to: -0.5, hold: false }]);
        assert!(c.heading().z < -0.3 || c.heading().z > 0.3, "it turns on the spot: {}", c.heading());
        assert!(c.heading().dot(c.ahead.cross(DVec3::NEG_Y)) > 0.3, "to the right with the left wheel ahead: {}", c.heading());
        // Drawn in pieces: all but the wheels, and each of these where it has turned to.
        let (own, poses) = (c.pieces(&[]), c.poses(DVec3::ZERO));
        assert_eq!(own.len(), poses.len());
        let faces: Vec<usize> = own.iter().flatten().map(|i| l.part(&i.name).tris.len()).collect();
        assert_eq!(faces.iter().sum::<usize>(), l.part("bot.dat").tris.len() + l.part("brick.dat").tris.len(), "{faces:?}");
        assert!(faces.iter().filter(|n| **n == 48).count() == 2, "{faces:?}");
    }

    /// In the Movement tool its wheels turn too, and what is in its way is still in its way.
    #[test]
    fn the_wheels_of_a_robot_turn_in_movement() {
        let mut l = robot_part();
        let i = [at("bot", 0.0, 0.0, 0.0, 0.0)];
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        assert_eq!((m.moving(), m.motors.len()), (2, 2));
        m.motors[0].speed = 60.0;
        m.motors[1].on = false;
        m.step(0.25);
        let d = m.drawn(0, &i[0]);
        let to = |k: usize| d[k].m.transform_vector3(Vec3::Y);
        assert_eq!((d.len(), to(0), to(2)), (3, Vec3::Y, Vec3::Y));
        assert_eq!((m.drawn_if(0, &i[0], true).len(), m.drawn_if(0, &i[0], false)[0].m), (2, i[0].m), "only its wheels are drawn anew");
        assert!(to(1).distance(Vec3::NEG_X) < 0.01, "a quarter turn about its axle, clockwise: {}", to(1));
        let middle = Vec3::new(-58.9, -77.0, 135.1);
        assert!(d[1].m.transform_point3(middle).distance(middle) < 0.1);
    }

    fn car(high: i32) -> Car {
        let (mut lib, parts, weights) = model(high);
        Car::new(&mut lib, &parts, &weights).unwrap()
    }

    /// Lets it go on for a while; the floor is as if tilted: things fall this many degrees off, that way.
    fn on_a_slope(c: &mut Car, degrees: f64, way: DVec3, order: Order, seconds: f64) {
        let a = degrees.to_radians();
        c.fall = (DVec3::Y * a.cos() + way * a.sin()) * FALL;
        for _ in 0..(seconds * 60.0) as i32 {
            c.run(1.0 / 60.0, &[order]);
        }
    }

    const STILL: Order = Order { to: 0.0, hold: true };

    #[test]
    fn a_car_at_rest_stays_there_and_its_wheels_carry_all_of_it() {
        let mut c = car(40);
        assert_eq!((c.bodies(), c.wheels(), c.loose_wheels), (3, 4, 0));
        c.run(0.2, &[STILL]);
        let was = c.weight().1;
        on_a_slope(&mut c, 0.0, DVec3::ZERO, STILL, 2.0);
        assert!(c.weight().1.distance(was) < 0.05 && !c.moves(), "{was} {}", c.weight().1);
        // 282 g with the middle of the weight 40 * 80 / 282 behind the middle: that much more is on the axle there.
        let mut loads: Vec<(f64, f64)> = c.feet().iter().map(|f| (f[0], f[4])).collect();
        loads.sort_by(|a, b| a.0.total_cmp(&b.0));
        let all: f64 = loads.iter().map(|l| l.1).sum();
        let ends = [loads[0].1 + loads[1].1, loads[2].1 + loads[3].1];
        assert!((all - 282.0).abs() < 1.0, "{loads:?}");
        assert!((ends[0].max(ends[1]) - (141.0 + 20.0)).abs() < 1.5, "{loads:?}");
    }

    #[test]
    fn rubber_holds_on_a_slope_until_it_is_too_steep() {
        // Across, so that the wheels can't roll: rubber holds up to 40 degrees (its grip is 0.85).
        for (degrees, slides) in [(37.0, false), (43.0, true)] {
            let mut c = car(20);
            let was = c.weight().1;
            on_a_slope(&mut c, degrees, DVec3::Z, STILL, 1.0);
            let gone = c.weight().1.distance(was);
            assert!(c.stands() && (gone > 100.0) == slides && (slides || gone < 3.0), "at {degrees} it slid {gone}");
        }
    }

    #[test]
    fn a_tall_car_tips_over_where_its_weight_leaves_its_wheels() {
        let c = car(200);
        let high = -c.weight().1.y;
        // (the wheels stand 58 to either side of the middle)
        let tips = (58.0 / high).atan().to_degrees();
        for (degrees, over) in [(tips - 2.0, false), (tips + 2.0, true)] {
            let mut c = c.clone();
            on_a_slope(&mut c, degrees, DVec3::Z, STILL, 2.5);
            assert_eq!(!c.stands(), over, "at {degrees:.0} of {tips:.0} degrees");
            if over {
                c.fall = DVec3::Y * FALL;
                c.upright(&[]);
                on_a_slope(&mut c, 0.0, DVec3::ZERO, STILL, 0.5);
                assert!(c.stands() && !c.moves());
            }
        }
    }

    #[test]
    fn a_motor_drives_as_fast_as_it_turns_and_gives_up_on_a_climb() {
        let c = car(40);
        let jobs = c.jobs();
        let Job::Drives { ahead, right } = jobs[0] else { panic!("{jobs:?}") };
        assert!(right.abs() < 3.0, "{jobs:?}");
        let go = Order { to: ahead.signum(), hold: true };
        let mut flat = c.clone();
        on_a_slope(&mut flat, 0.0, DVec3::ZERO, go, 2.0);
        // 150 turns a minute on wheels of 40 LDU: 0.25 metres a second.
        assert!((flat.speed() - 0.25).abs() < 0.02, "{}", flat.speed());
        // All its joints have stayed together.
        for j in &flat.mech.joints {
            let p = [(j.a, j.at[0]), (j.b, j.at[1])].map(|(b, p)| flat.mech.bodies[b].pos + flat.mech.bodies[b].rot * p);
            assert!(j.slides || p[0].distance(p[1]) < 0.3, "{p:?}");
        }
        // With a fifth of its strength (2 N cm on wheels of 1.6 cm) it climbs up to 27 degrees.
        let back = -c.heading();
        for (degrees, climbs) in [(17.0, true), (34.0, false)] {
            let mut c = c.clone();
            c.boost = 0.2;
            on_a_slope(&mut c, degrees, back, go, 2.0);
            assert_eq!(c.speed() > 0.005, climbs, "{degrees} degrees: {} m/s", c.speed());
        }
        // So it does with an axle in the other side of the motor, which has the same shaft.
        let (mut lib, mut parts, weights) = model(40);
        lib.put_virtual("motor.dat", b"0 Test Motor\n0 !BC_CONN Stud 0 0 10 0 0 -1\n0 !BC_CONN AxleHole 0 0 10 0 0 1 0 20\n0 !BC_CONN AxleHole 0 0 100 0 0 -1 0 20\n".to_vec());
        parts.push(at("half", 80.0, 0.0, 70.0, 0.0));
        let mut c = Car::new(&mut lib, &parts, &weights).unwrap();
        c.boost = 0.2;
        on_a_slope(&mut c, 17.0, back, go, 2.0);
        let turn = [5, 8].map(|k| c.mech.bodies[c.mech.of[k]].rot);
        assert!(c.speed() > 0.005 && turn[0].angle_between(turn[1]) < 1e-3, "{} m/s, {turn:?}", c.speed());
        // Its brake holds it there, and lets it go where that is too steep for the motor.
        for (degrees, holds) in [(12.0, true), (27.0, true)] {
            let mut c = c.clone();
            on_a_slope(&mut c, degrees, back, STILL, 1.0);
            let was = c.weight().1;
            on_a_slope(&mut c, degrees, back, STILL, 1.0);
            assert_eq!(c.weight().1.distance(was) < 0.5, holds, "{degrees} degrees: {}", c.weight().1.distance(was));
        }
        // Twice as strong is faster.
        let mut fast = c.clone();
        fast.boost = 2.0;
        on_a_slope(&mut fast, 0.0, DVec3::ZERO, go, 2.0);
        assert!((fast.speed() - 0.5).abs() < 0.04, "{}", fast.speed());
    }

    #[test]
    fn a_car_alike_on_both_sides_goes_straight() {
        for ahead in [1.0, -1.0] {
            let mut c = car(20);
            c.settle();
            let (way, shares) = (c.heading(), |c: &Car| c.wheels.iter().map(|w| (w.at.z > 0.0, w.load)).fold([0.0; 2], |mut s, (k, x)| (s[k as usize] += x, s).1));
            let stands = shares(&c);
            c.run(0.25, &[Order { to: ahead, hold: true }]);
            for _ in 0..12 {
                c.run(0.25, &[Order { to: ahead, hold: true }]);
            }
            let rolls = shares(&c);
            assert!((stands[0] - stands[1]).abs() < 0.03 * stands[0] && (rolls[0] - rolls[1]).abs() < 0.05 * rolls[0], "{stands:?} {rolls:?}");
            let turned = way.cross(c.heading()).y.asin().to_degrees();
            assert!(turned.abs() < 0.3, "{turned} degrees");
        }
    }

    #[test]
    fn its_axles_stay_in_line_when_it_turns() {
        // A motor at 600 turns a minute in a car that turns by 4 radians a second: its axle lies as the frame does.
        let mut c = car(20);
        c.fall = DVec3::ZERO;
        c.mech.bodies.iter_mut().for_each(|b| b.pos.y -= 2000.0);
        let middle = c.weight().1;
        for b in 0..c.rigid.len() {
            let w = DVec3::Y * 4.0;
            (c.rigid[b].v, c.rigid[b].w) = (w.cross(c.com(b) - middle), w);
        }
        c.boost = 4.0;
        for _ in 0..60 {
            c.run(1.0 / 60.0, &[Order { to: 1.0, hold: true }]);
            let up = c.mech.bodies[0].rot * DVec3::Y;
            for w in &c.wheels {
                let off = (c.mech.bodies[w.body].rot * w.axis).dot(up).asin().to_degrees();
                assert!(off.abs() < 0.02, "{off} degrees");
            }
        }
    }

    #[test]
    fn it_spins_on_in_the_air_as_it_was_thrown() {
        // Turning about the upright while its motor runs: nothing outside tips it, so its whole swing stays upright (and
        // the air takes a quarter of it in a second).
        let mut c = car(20);
        c.fall = DVec3::ZERO;
        let middle = c.weight().1;
        for b in 0..c.rigid.len() {
            let w = DVec3::Y * 4.0;
            (c.rigid[b].v, c.rigid[b].w) = (w.cross(c.com(b) - middle), w);
        }
        c.mech.bodies.iter_mut().for_each(|b| b.pos.y -= 2000.0);
        let swing = |c: &Car| {
            let (m, at) = (c.rigid.iter().map(|r| r.mass).sum::<f64>(), c.weight().1);
            let v = c.rigid.iter().map(|r| r.v * r.mass).sum::<DVec3>() / m;
            (0..c.rigid.len())
                .map(|b| {
                    let (r, rot) = (&c.rigid[b], DMat3::from_quat(c.mech.bodies[b].rot));
                    rot * r.inertia * rot.transpose() * r.w + (c.com(b) - at).cross(r.v - v) * r.mass
                })
                .sum::<DVec3>()
        };
        let was = swing(&c);
        (0..60).for_each(|_| c.run(1.0 / 60.0, &[Order { to: 1.0, hold: true }]));
        let now = swing(&c) / was.y;
        assert!((0.70..0.80).contains(&now.y) && now.x.hypot(now.z) < 0.03, "{now}");
    }

    #[test]
    fn a_tyre_that_rolls_gives_way_a_little() {
        // On a slope of 10 degrees across it slips down a little while it rolls (at 0.15 * tan 10 / 0.85 of its
        // speed of 625), and not at all while it stands.
        for (order, least, most) in [(STILL, -0.5, 0.5), (Order { to: 1.0, hold: true }, 12.0, 28.0)] {
            let mut c = car(20);
            on_a_slope(&mut c, 10.0, DVec3::Z, order, 1.5);
            let (v, way) = (c.rigid[0].v, c.heading());
            let slips = (v - way * v.dot(way)).z;
            assert!((least..most).contains(&slips), "slips down at {slips} of {v}");
        }
    }

    #[test]
    fn it_is_drawn_as_it_stands() {
        let mut c = car(40);
        on_a_slope(&mut c, 0.0, DVec3::ZERO, Order { to: 1.0, hold: true }, 1.0);
        let (pieces, poses) = (c.pieces(&[]), c.poses(DVec3::ZERO));
        assert_eq!(pieces.len(), poses.len());
        assert_eq!(pieces.iter().map(|p| p.len()).sum::<usize>(), 8);
        for (k, i) in c.inst.iter().enumerate() {
            let now = c.mech.drawn(k, i)[0].m;
            let n = pieces.iter().position(|p| p.iter().any(|x| x.m == i.m && x.name == i.name)).unwrap();
            assert!((poses[n] * i.m).abs_diff_eq(now, 0.01), "{}", i.name);
        }
    }
}
