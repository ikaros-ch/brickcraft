//! Moving models: motors turn what is connected to them. Parts that hold each other fast are one body.
//! Pins, axles in round holes, hinges and balls are joints between bodies, and gears pass a turn on.
//! Every step looks for the motion that keeps all joints together, so cranks, rods and claws follow the
//! way they are built, and a motor whose parts are locked stalls. The model itself is never changed.

use crate::chain::{self, Loop};
use crate::jointed::{jointed, number, Jointed, CROSSES, FORKS};
use crate::obstacles::Obstacles;
use crate::ldraw::{gear_teeth, is_tyre, placed, tyres_on_wheels, Conn, ConnKind, Instance, Library, Places};
use eframe::egui;
use glam::{DMat4, DQuat, DVec3, IVec3, Mat4, Vec3};
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub mod breaks;
pub mod drive;
pub mod engine;
pub mod heard;
mod hulls;
pub mod machines;
pub mod ratios;
pub mod rivals;
pub mod shift;
pub mod slide;
pub mod things;
pub mod tread;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A gear that meets others side by side.
    Spur,
    /// One that meets others side by side and at a right angle (double bevel gears, knob wheels).
    Double,
    /// One that meets any ordinary gear side by side or at a right angle.
    Crown,
    /// One that meets others at a right angle only.
    Bevel,
    Worm,
    Rack,
    /// One for the treads of a track, which meets no gear.
    Sprocket,
    /// Teeth on the inside of a ring.
    Internal,
    Motor,
    /// A motor that turns to and fro instead of round and round.
    Servo,
}

/// What of a part turns, in its own frame: a ring of teeth (its middle, axis and pitch radius), or the line
/// a motor's output turns about.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ring {
    pub kind: Kind,
    pub teeth: f32,
    pub at: Vec3,
    pub axis: Vec3,
    pub radius: f32,
    /// The angles a servo knows (degrees), and at which of them it stands as the model is built.
    pub dial: Option<[f32; 3]>,
}

impl Ring {
    /// `spur 24  0 0 0  0 0 1  30` (teeth, middle, axis, pitch radius), `motor 0 0 0  0 0 1` or
    /// `servo 0 0 0  0 0 1  0 360 180` (its first and last angle, and that of the model as it is built).
    pub fn read(text: &str) -> Option<Ring> {
        let mut t = text.split_whitespace();
        let kind = match t.next()? {
            "spur" => Kind::Spur,
            "double" | "knob" => Kind::Double,
            "crown" => Kind::Crown,
            "bevel" => Kind::Bevel,
            "worm" => Kind::Worm,
            "rack" => Kind::Rack,
            "internal" => Kind::Internal,
            "sprocket" => Kind::Sprocket,
            "motor" => Kind::Motor,
            "servo" => Kind::Servo,
            _ => return None,
        };
        let f: Vec<f32> = t.map(|v| v.parse().ok().filter(|v: &f32| v.is_finite())).collect::<Option<_>>()?;
        let dial = match (kind, &f[..]) {
            (Kind::Servo, [.., from, to]) if f.len() == 8 => Some([*from, *to, (from + to) / 2.0]),
            (Kind::Servo, [.., from, to, built]) if f.len() == 9 => Some([*from, *to, *built]),
            _ => None,
        };
        if dial.is_some_and(|[from, to, built]| from >= to || !(from..=to).contains(&built)) {
            return None;
        }
        let (teeth, at, radius) = match (kind, f.len()) {
            (Kind::Motor | Kind::Servo, 6) => (0.0, 0, 0.0),
            (Kind::Servo, 8 | 9) => (0.0, 0, 0.0),
            (Kind::Motor | Kind::Servo, _) => return None,
            (_, 8) => (f[0], 1, f[7]),
            _ => return None,
        };
        let axis = Vec3::from_slice(&f[at + 3..]).try_normalize()?;
        Some(Ring { kind, teeth, at: Vec3::from_slice(&f[at..]), axis, radius, dial })
    }

    fn drives(&self) -> bool {
        matches!(self.kind, Kind::Motor | Kind::Servo)
    }
}

/// The turns a minute of a motor with nothing to push, and the newton centimetres at which it stops: its own, and those
/// of the motor that a servo stands for when it goes round and round (a red Geekservo has the shape of the grey one).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Strength {
    own: [f32; 2],
    round: [f32; 2],
}

impl Strength {
    /// `160 7`, or for such a servo `71 16  160 7`.
    pub fn read(text: &str) -> Option<Strength> {
        let f: Vec<f32> = text.split_whitespace().map(|v| v.parse().ok().filter(|v: &f32| *v > 0.0 && v.is_finite())).collect::<Option<_>>()?;
        match f[..] {
            [a, b] => Some([a, b].into()),
            [a, b, c, d] => Some(Strength { own: [a, b], round: [c, d] }),
            _ => None,
        }
    }

    pub fn of(&self, servo: bool) -> [f32; 2] {
        if servo { self.own } else { self.round }
    }
}

impl From<[f32; 2]> for Strength {
    fn from(own: [f32; 2]) -> Strength {
        Strength { own, round: own }
    }
}

/// What a motor turns: each of its outputs, with how fast and strong it says that it is.
pub fn outputs(lib: &mut Library, name: &str) -> Vec<(Ring, Option<Strength>)> {
    let own = rings(lib, name);
    let strong = lib.extra(name, |x| !x.motors.is_empty()).map_or(&[][..], |x| &x.motors);
    // (the last one is for all the outputs that are left)
    own.into_iter().filter(Ring::drives).enumerate().map(|(k, r)| (r, strong.get(k).or(strong.last()).copied())).collect()
}

/// What turns in a part: as listed for it, else read from its name.
pub fn rings(lib: &mut Library, name: &str) -> Vec<Ring> {
    let (n, at) = lib.moved_to(name);
    let put = |r: Ring| Ring { at: at.transform_point3(r.at), axis: at.transform_vector3(r.axis).normalize_or(r.axis), ..r };
    rings_now(lib, &n).into_iter().map(put).collect()
}

fn rings_now(lib: &mut Library, n: &str) -> Vec<Ring> {
    let g = lib.part(n);
    if let Some(x) = lib.extra(n, |x| !x.turns.is_empty()) {
        let there = Places::Studio.to(lib.places(), n);
        let put = |r: &Ring| Ring { at: there.transform_point3(r.at), axis: there.transform_vector3(r.axis), ..*r };
        return x.turns.iter().map(put).collect();
    }
    let d = g.desc.to_lowercase();
    let holes: Vec<Conn> = g.conns.iter().filter(|c| matches!(c.kind, ConnKind::AxleHole | ConnKind::PinHole)).copied().collect();
    if let (Some(t), Some(h)) = (gear_teeth(&g.desc), holes.first()) {
        let mid = |c: &Conn| c.pos + c.axis * ((c.lo + c.hi) / 2.0);
        let at = holes.iter().filter(|c| c.axis.dot(h.axis).abs() > 0.99).map(mid).sum::<Vec3>() / holes.iter().filter(|c| c.axis.dot(h.axis).abs() > 0.99).count() as f32;
        return vec![Ring { kind: if d.contains("double bevel") { Kind::Double } else if d.contains("crown") { Kind::Crown } else { Kind::Spur }, teeth: t as f32, at, axis: h.axis, radius: 1.25 * t as f32, dial: None }];
    }
    if !["motor", "servo"].iter().any(|w| d.contains(w)) {
        return vec![];
    }
    // (a continuous servo goes round and round)
    let kind = if d.contains("servo") && !d.contains("continuous") { Kind::Servo } else { Kind::Motor };
    let mut out: Vec<Ring> = Vec::new();
    for c in g.conns.iter().filter(|c| c.kind == ConnKind::AxleHole) {
        if !out.iter().any(|r| on_line(r.at, r.axis, c.pos, c.axis)) {
            out.push(Ring { kind, teeth: 0.0, at: c.pos, axis: c.axis, radius: 0.0, dial: None });
        }
    }
    out
}

/// Whether a part goes up and down with a wheel, and so is no frame: hubs, and the arms that hold them.
fn goes_along(desc: &str) -> bool {
    ["Suspension Arm", "Steering", "Wheel Spindle", "Wheel Hub"].iter().any(|w| desc.contains(w))
}

/// Whether a part turns with an axle (gears, wheels, the axle itself) and doesn't hold one.
fn goes_round(desc: &str) -> bool {
    let d = desc.trim_start_matches(['~', '=', '_', ' ']);
    let d = d.strip_prefix("Technic ").unwrap_or(d);
    d.starts_with("Wedge Belt") || d.starts_with("Tread Sprocket") || d.split_whitespace().next().is_some_and(|w| ["Axle", "Pin", "Bush", "Gear", "Wheel", "Worm", "Sprocket"].contains(&w)) || is_tyre(d)
}

/// Whether a part is a wheel or a tyre, by its description.
pub fn is_wheel(desc: &str) -> bool {
    let d = desc.trim_start_matches(['~', '=', '_', ' ']);
    let d = d.strip_prefix("Technic ").unwrap_or(d);
    // (a spindle and its driver are what a wheel turns on)
    d.starts_with("Wheel") && !d.starts_with("Wheel Spindle") || d.starts_with("Wedge Belt Wheel") || is_tyre(d)
}

/// Whether two lines (a point and a direction each) are the same one.
fn on_line(p: Vec3, d: Vec3, q: Vec3, e: Vec3) -> bool {
    let off = q - p;
    d.dot(e).abs() > 0.99 && (off - d * off.dot(d)).length() < 2.5
}

#[derive(Clone)]
struct Body {
    /// Its place and turn now, and where it stood at the start.
    pos: DVec3,
    rot: DQuat,
    from: DVec3,
}

/// Two bodies that turn about a line (or, for a ball, a point) they share, and may slide along it. `drive`:
/// the motor in body `a` that turns `b`.
#[derive(Clone)]
struct Joint {
    a: usize,
    b: usize,
    /// The point and the line in each body's own frame.
    at: [DVec3; 2],
    axis: [DVec3; 2],
    ball: bool,
    /// A ball that passes the turn on: each part turns as fast about its own line, however they are bent.
    bends: bool,
    slides: bool,
    /// It only slides: a driving ring turns with what it is on.
    splined: bool,
    /// A gear beside a driving ring, which drags nothing along by itself.
    runs: bool,
    drive: Option<usize>,
    /// What it takes to turn it (newtons at `ARM`): a pin with friction holds until it is pushed harder.
    rub: f64,
}

/// Turning counts as moving at this distance (LDU), so that both weigh alike.
const ARM: f64 = 40.0;
/// How fast (1/s) a spring goes back, how hard a newton pushes beside what holds the joints together (1), and how
/// strongly a hand pulls.
const SPRING: f64 = 8.0;
const NEWTON: f64 = 3e-4;
const HAND: f64 = 3e-4;
/// How fast (1/s) a joint that has come apart a little goes together again.
const PULL: f64 = 12.0;
/// The hardest a hand pulls, and what turns a pin with friction and a ball in its socket (newtons, these at `ARM`).
/// Nobody has published measured ones: with these a frame of beams and pins holds up a car, and springs do give way.
const PULLS: f64 = 7.0;
const PIN: f64 = 10.0;
const EASY: f64 = 0.1;

/// What has given way at one moment, beside what would hold it if it could.
#[derive(Clone)]
struct Given {
    /// Springs at the end of their way, and how fast these may still go.
    held: Vec<(usize, f64)>,
    /// Joints that slip, about which of their lines and which way.
    slips: HashMap<(usize, usize), f64>,
    /// How strongly the hand pulls: `HAND`, or less when it would pull harder than it can.
    hand: f64,
    /// A push on one of the springs, to see whether it gives way.
    push: Option<(usize, f64)>,
    /// Parts that have run into each other, and whether they are moving apart again.
    touch: Vec<(Touch, bool)>,
    /// Rings that are as far as they go (which of `limits`), and how fast they must go back there.
    ends: Vec<(usize, f64)>,
}

/// Two bodies that touch: the point in the frame of each, and which way (in the world) the first may go no further.
#[derive(Clone)]
struct Touch {
    parts: (usize, usize),
    body: [usize; 2],
    at: [DVec3; 2],
    way: DVec3,
}

impl Default for Given {
    fn default() -> Given {
        Given { held: vec![], slips: HashMap::new(), hand: HAND, push: None, touch: vec![], ends: vec![] }
    }
}

/// Two rings of teeth that meet, each in its body's own frame.
#[derive(Clone)]
struct Mesh {
    body: [usize; 2],
    ring: [Ring; 2],
}

/// A closed chain, and what it runs on. It lies in the frame that its gears turn in, and goes round there.
#[derive(Clone)]
struct Belt {
    /// As the model is built.
    run: Arc<Loop>,
    frame: usize,
    /// Its links with what is on them: each part, and on which link that is.
    parts: Vec<(usize, usize)>,
    /// The part, if it is a rubber tread in one piece.
    whole: Option<usize>,
    /// The bodies of its gears, and how far it goes for each radian that they turn in the frame about its axis.
    gears: Vec<(usize, f64)>,
    /// How far it has gone.
    gone: f64,
}

impl Belt {
    fn axis(&self) -> DVec3 {
        self.run.axis.as_dvec3()
    }
}

/// A joint inside a part, whose two pieces slide along its line or turn about it, with or without a spring.
#[derive(Clone)]
struct Spring {
    /// Its number in `inside`, and that of its joint.
    inside: usize,
    joint: usize,
    turns: bool,
    /// How far it may go from how it is built (LDU or radians).
    range: Option<[f64; 2]>,
    /// How strongly it wants to be as it is built, and how strongly it wants to stay where it is.
    stiff: f64,
    slow: f64,
}

/// A part that moves inside. Its first group of pieces has the part's own number, the others follow from `next`.
#[derive(Clone)]
struct Inside {
    part: usize,
    what: Arc<Jointed>,
    next: usize,
    coils: Vec<[f32; 2]>,
    /// The motor for each of its joints that has one.
    motors: Vec<Option<usize>>,
}

/// A differential's case and the axles on either side: together these turn twice as fast as the case.
#[derive(Clone)]
struct Differential {
    /// The case and the two axles.
    body: [usize; 3],
    axis: DVec3,
}

/// What the mouse has hold of: a point of a body, and where it is to go.
#[derive(Clone, Copy)]
struct Pull {
    body: usize,
    at: DVec3,
    to: DVec3,
}

/// How a shock absorber stands.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Squeeze {
    pub part: usize,
    /// How far it is squeezed from its full length, and how far it can be (LDU).
    pub now: f64,
    pub most: f64,
}

/// How far a motor can turn from how the model is built until its parts are held or run into others: whole degrees
/// each way, and the part that is in the way there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Free {
    pub from: f64,
    pub to: f64,
    pub stops: [Option<usize>; 2],
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone)]
pub struct Motor {
    /// The number of its part.
    pub part: usize,
    pub servo: bool,
    /// No motor at all: the user turns that part.
    pub by_hand: bool,
    /// It turns a wheel of the same part, on this side.
    pub wheel: Option<Side>,
    /// How fast and strong it is, where the part says so itself.
    pub strong: Option<Strength>,
    /// What it is told: on or off, turns a minute (below 0: the other way round), and from which angle
    /// to which a servo turns (degrees; `built` is how the model is built).
    pub on: bool,
    /// It has no power (`wiring`), whatever it is told.
    /// It turns only when a petrol engine drives it.
    pub petrol: bool,
    pub dead: bool,
    pub speed: f64,
    pub from: f64,
    pub to: f64,
    /// The angle it stands at as the model is built: 0, but a servo with a dial of its own counts from another.
    pub built: f64,
    /// The first and the last angle of a servo's dial.
    pub dial: Option<(f64, f64)>,
    /// How far it can turn, once that is worked out, and the angles at which it changes gear, each with the gears that
    /// are in there (none: out of gear).
    pub free: Option<Free>,
    pub gears: Vec<(f64, Vec<usize>)>,
    /// How far it has turned (radians), and whether its parts hold it.
    pub angle: f64,
    pub stalled: bool,
    /// The part it has run into, and which way it was turning then.
    pub against: Option<usize>,
    pushed: f64,
    /// Whether it keeps to where it is free to go.
    kept: bool,
    /// How far a servo is on its way to and fro (radians, a whole one being a turn).
    swing: f64,
}

#[derive(Clone)]
pub struct Mechanism {
    /// Body 0 is the one that stands still.
    bodies: Vec<Body>,
    /// The body of each part.
    of: Vec<usize>,
    joints: Vec<Joint>,
    meshes: Vec<Mesh>,
    differentials: Vec<Differential>,
    /// All bodies of each differential, also of one whose small gears are parts of their own: they turn in one another
    /// as soon as one side is slower than the other.
    cased: Vec<Vec<usize>>,
    belts: Vec<Belt>,
    shifters: Vec<shift::Shifter>,
    /// Which gears its rings are taken to be in, wherever they stand (to try them out).
    told: Option<Vec<Option<usize>>>,
    inside: Vec<Inside>,
    springs: Vec<Spring>,
    /// Its petrol engines, and the parts whose pieces are seen to turn with them (and how far they have).
    pub(crate) trains: Vec<engine::Train>,
    seen: Vec<(usize, &'static engine::Moves, engine::Turned)>,
    pull: Option<Pull>,
    given: Given,
    /// Nothing that springs, presses or pulls moves it any more.
    still: bool,
    /// The bodies with wheels on them (the middle of those in each), and what presses them up (grams, on all together).
    wheels: Vec<(usize, DVec3)>,
    weight: f64,
    pub motors: Vec<Motor>,
    /// What is in the way of its parts, and whether they stop there or go through.
    walls: Option<Arc<Obstacles>>,
    restrict: bool,
    /// Whether nothing moved in the last step.
    rested: bool,
}

/// How two parts are connected.
struct Link {
    parts: [usize; 2],
    how: How,
    at: Vec3,
    axis: Vec3,
    /// An axle in a round hole, which holds it along its length by nothing but friction.
    loose: bool,
    /// How hard it is to pull apart (newtons), and how easily it is tipped out (`breaks::tips`).
    holds: f32,
    tips: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    Fast,
    Turns,
    Ball,
    /// The first part's motor turns the second one.
    Driven(usize),
    /// The second, a driving ring, slides along the first and turns with it.
    Splined,
    /// The second only slides along the first: the driver of a hub on its axle, a rack between beams.
    Slips,
    /// A ball in a cup, with pegs that pass the turn on.
    Bends,
    /// Two pieces of one part: its number in `inside`, and which of its joints.
    Inside(usize, usize),
}

/// How far a ball may be from the middle of its cup (LDU): arms that are turned by whole degrees seldom meet a hub exactly.
pub const BALL: f32 = 3.0;

/// Which parts are connected and how. `out`: each motor's output lines. Of a part that moves `inside` each group of
/// pieces counts as one of its own.
fn links(lib: &mut Library, inst: &[Instance], inside: &[Inside], out: &[(usize, usize, Ring)]) -> Vec<Link> {
    const CELL: f32 = 20.0;
    let cell = |p: Vec3| (p / CELL).floor().as_ivec3();
    let mut conns: Vec<Vec<Conn>> = inst
        .iter()
        .map(|i| {
            // A cable hangs on what it is plugged into; it holds nothing.
            if crate::flex::is_flex(&i.name) {
                return vec![];
            }
            let g = lib.part(&i.name);
            // (wheels turn a rubber tread: `Belt`)
            if g.tread.is_some() {
                return vec![];
            }
            [placed(&g.conns, &i.m), placed(&g.holes, &i.m)].concat()
        })
        .collect();
    for x in inside {
        let g = lib.part(&inst[x.part].name);
        let own = [&g.conns[..], &g.holes[..]].concat();
        let groups = x.what.owners(lib, &own);
        let world = placed(&own, &inst[x.part].m);
        let of = |k: usize| world.iter().zip(&groups).filter(|c| *c.1 == k).map(|c| *c.0).collect::<Vec<_>>();
        conns[x.part] = of(0);
        conns.extend((1..x.what.groups.len()).map(of));
    }
    // (what holds the pieces of one part together is told by the part itself)
    let whole: Vec<usize> = (0..inst.len()).chain(inside.iter().flat_map(|x| vec![x.part; x.what.groups.len() - 1])).collect();
    let mut near: HashMap<IVec3, Vec<(usize, usize)>> = HashMap::new();
    let along = |c: &Conn| {
        let n = ((c.hi - c.lo) / 10.0).ceil().max(0.0) as i32;
        let mut v: Vec<IVec3> = (0..=n).map(|k| cell(c.pos + c.axis * (c.lo + (c.hi - c.lo) * k as f32 / n.max(1) as f32))).collect();
        v.dedup();
        v
    };
    for (p, cs) in conns.iter().enumerate() {
        for (k, c) in cs.iter().enumerate() {
            for at in along(c) {
                near.entry(at).or_default().push((p, k));
            }
        }
    }
    let mut found: Vec<Link> = Vec::new();
    let mut done: HashSet<(usize, usize, usize, usize)> = HashSet::new();
    for (p, cs) in conns.iter().enumerate() {
        for (k, c) in cs.iter().enumerate() {
            for at in along(c) {
                for d in (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| IVec3::new(x, y, z)))) {
                    for &(q, j) in near.get(&(at + d)).map_or(&[][..], |v| v) {
                        let o = &conns[q][j];
                        if q <= p || whole[p] == whole[q] || !c.kind.mates(o.kind) || !crate::ujoint::in_line(c, o) || !done.insert((p, k, q, j)) {
                            continue;
                        }
                        if !(if c.kind.axial() { c.joins_axially(o) } else { c.pos.distance(o.pos) < if c.kind.ball() || o.kind.ball() { BALL } else { 1.5 } }) {
                            continue;
                        }
                        // The line of the one that goes in: a slot's holes lie beside it.
                        let (male, female) = if o.kind.male() { ((q, o), (p, c)) } else { ((p, c), (q, o)) };
                        let (at, axis) = (male.1.pos, male.1.axis);
                        let kind = male.1.kind;
                        let (holds, tips) = (breaks::holds(kind, false), breaks::tips(kind));
                        let how = match (male.1.kind, female.1.kind) {
                            (ConnKind::Axle, ConnKind::AxleHole) => {
                                let turns = |part: usize| out.iter().find(|m| m.1 == part && on_line(m.2.at, m.2.axis, at, axis)).map(|m| m.0);
                                match (turns(female.0), turns(male.0)) {
                                    (Some(m), _) => {
                                        found.push(Link { parts: [female.0, male.0], how: How::Driven(m), at, axis, loose: false, holds, tips });
                                        continue;
                                    }
                                    (_, Some(m)) => {
                                        found.push(Link { parts: [male.0, female.0], how: How::Driven(m), at, axis, loose: false, holds, tips });
                                        continue;
                                    }
                                    _ => How::Fast,
                                }
                            }
                            // A head is held by its neck.
                            (a, _) if crate::figures::NECK.contains(&a) => How::Fast,
                            (a, _) if a.drives_on() => How::Bends,
                            (a, _) if a.axial() || a.pivot() && (!a.keyed() || a.diff_gear()) => if a.ball() { How::Ball } else { How::Turns },
                            _ => How::Fast,
                        };
                        let loose = kind == ConnKind::Axle && how == How::Turns;
                        // (the gear that closes a differential stays on it, whatever else turns on that line)
                        let axis = if male.1.kind.in_diff() && how == How::Fast { Vec3::ZERO } else { axis };
                        found.push(Link { parts: [p, q], how, at, axis, loose, holds: if how == How::Turns { breaks::holds(kind, loose) } else { holds }, tips });
                    }
                }
            }
        }
    }
    // A driver keeps to its hub when a suspension moves: its axle slides in it.
    for d in found.iter().filter(|l| l.how == How::Bends).flat_map(|l| l.parts).collect::<HashSet<_>>() {
        let own = &conns[d];
        if !own.iter().any(|c| matches!(c.kind, ConnKind::Joint(6, 123 | 285))) {
            continue;
        }
        let mut on: HashSet<usize> = HashSet::new();
        found.retain_mut(|l| {
            if l.how != How::Fast || !l.parts.contains(&d) || l.axis == Vec3::ZERO {
                return true;
            }
            let axle = l.parts[0] + l.parts[1] - d;
            if !conns[axle].iter().any(|c| c.kind == ConnKind::Axle && on_line(c.pos, c.axis, l.at, l.axis)) {
                return true;
            }
            (l.parts, l.how) = ([axle, d], How::Slips);
            on.insert(axle)
        });
    }
    // A tyre goes along with its wheel, and so does what is glued.
    for (n, x) in inside.iter().enumerate() {
        let m = &inst[x.part].m;
        for (k, w) in x.what.within.iter().enumerate() {
            let parts = w.groups.map(|g| x.number(g));
            let how = x.motors[k].map_or(How::Inside(n, k), How::Driven);
            found.push(Link { parts, how, at: m.transform_point3(w.at), axis: m.transform_vector3(w.axis).normalize(), loose: false, holds: breaks::FAST, tips: 0.0 });
        }
    }
    // An output that is open on both sides of a motor is one shaft: what sits in it at either end turns as one.
    let ends: Vec<(usize, usize)> = found.iter().filter_map(|l| if let How::Driven(m) = l.how { Some((m, l.parts[1])) } else { None }).collect();
    let mut shaft: HashMap<usize, usize> = HashMap::new();
    for (m, part) in ends {
        let first = *shaft.entry(m).or_insert(part);
        if first != part {
            found.push(Link { parts: [first, part], how: How::Fast, at: out[m].2.at, axis: out[m].2.axis, loose: false, holds: breaks::FAST, tips: 0.0 });
        }
    }
    // The cross of a universal joint that is put together from its pieces, and the fork on either side.
    let of = |names: &[&str]| -> Vec<usize> { (0..inst.len()).filter(|k| names.contains(&number(&inst[*k].name).as_str())).collect() };
    let forks = of(FORKS);
    for c in of(CROSSES) {
        let at = inst[c].m.w_axis.truncate();
        for &f in forks.iter().filter(|f| crate::ldraw::world_conns(lib, &inst[**f]).iter().any(|k| k.kind == crate::ujoint::FORK && k.pos.distance(at) < 1.0)) {
            // (Stud.io has a connection there of its own)
            found.retain(|l| !(l.parts.contains(&c) && l.parts.contains(&f)));
            found.push(Link { parts: [c, f], how: How::Turns, at, axis: inst[f].m.x_axis.truncate().normalize_or_zero(), loose: false, holds: breaks::holds(ConnKind::Pin, false), tips: breaks::tips(ConnKind::Axle) });
        }
    }
    // A closed chain lies as it was built (`Belt`).
    let mut round: HashMap<usize, usize> = HashMap::new();
    for (n, c) in chain::loops(inst).iter().enumerate() {
        round.extend(c.parts.iter().map(|p| (*p, n)));
    }
    for l in found.iter_mut().filter(|l| round.contains_key(&l.parts[0]) && round.get(&l.parts[0]) == round.get(&l.parts[1])) {
        (l.how, l.holds) = (How::Fast, breaks::FAST);
    }
    // A rack between beams slides along them, unless it is held fast or runs on an axle.
    let mut fast: Vec<usize> = (0..conns.len()).collect();
    for l in found.iter().filter(|l| l.how == How::Fast) {
        let (a, b) = (root(&mut fast, l.parts[0]), root(&mut fast, l.parts[1]));
        fast[a] = b;
    }
    for s in slide::find(lib, inst) {
        let own = root(&mut fast, s.rack);
        let on_axle = found.iter().any(|l| l.loose && l.axis.dot(s.axis).abs() > 0.99 && l.parts.iter().any(|p| root(&mut fast, *p) == own));
        if !on_axle && s.beside.iter().all(|p| root(&mut fast, *p) != own) {
            found.push(Link { parts: [s.guide, s.rack], how: How::Slips, at: s.at, axis: s.axis, loose: false, holds: breaks::holds(ConnKind::Pin, false), tips: breaks::tips(ConnKind::Axle) });
            // The friction of its pins holds what guides it, also when they are all on one line.
            for l in found.iter_mut().filter(|l| l.how == How::Turns && l.parts.contains(&s.guide)) {
                if l.parts.iter().any(|p| lib.description(&inst[*p].name).contains("with Friction")) {
                    l.how = How::Fast;
                }
            }
        }
    }
    let tyres = tyres_on_wheels(lib, inst).into_iter().map(|p| (p, breaks::TYRE));
    let glued = crate::glue::pairs(inst).into_iter().map(|p| (p, breaks::FAST));
    shift::join(lib, inst, &mut found);
    found.extend(tyres.chain(glued).map(|((t, w), holds)| Link { parts: [t, w], how: How::Fast, at: inst[w].m.w_axis.truncate(), axis: Vec3::ZERO, loose: false, holds, tips: 0.0 }));
    found
}

impl Inside {
    /// The number of its group `g` among all that moves.
    fn number(&self, g: usize) -> usize {
        if g == 0 { self.part } else { self.next + g - 1 }
    }
}

impl Joint {
    /// How far the second body of a joint that `bends` has turned about its line ahead of the first.
    fn lags(&self, a: DQuat, b: DQuat) -> f64 {
        let [n, o] = self.axis;
        let level = DQuat::from_rotation_arc(a * n, b * o) * a * DQuat::from_rotation_arc(n, o).inverse();
        turned_about(level, b, o)
    }
}

/// The line of the axle, or of the hole for one, that goes through `at` in this part.
fn shaft(lib: &mut Library, i: &Instance, at: Vec3) -> Option<Vec3> {
    let g = lib.part(&i.name);
    let all = [placed(&g.conns, &i.m), placed(&g.holes, &i.m)].concat();
    all.iter().find(|c| matches!(c.kind, ConnKind::Axle | ConnKind::AxleHole) && (at - c.pos).cross(c.axis).length() < 2.0).map(|c| c.axis)
}

/// How two bodies stand to each other after they have moved: how far the second has turned about `axis`, the first's.
fn turned_about(a: DQuat, b: DQuat, axis: DVec3) -> f64 {
    let q = a.inverse() * b;
    let t = 2.0 * DVec3::new(q.x, q.y, q.z).dot(axis).atan2(q.w);
    (t + std::f64::consts::PI).rem_euclid(TAU) - std::f64::consts::PI
}

fn root(of: &mut [usize], k: usize) -> usize {
    let mut r = k;
    while of[r] != r {
        r = of[r];
    }
    let mut k = k;
    while of[k] != r {
        (k, of[k]) = (of[k], r);
    }
    r
}

/// A differential among the parts.
struct Case {
    case: usize,
    /// Its line.
    at: Vec3,
    axis: Vec3,
    /// What turns in it on that line: the small gear at either side, or else the axles there.
    sides: Vec<usize>,
    /// The small gears between these.
    between: Vec<usize>,
    /// All its small gears that are parts of their own.
    within: Vec<usize>,
}

/// The differentials among the parts. One whose small gears are parts of their own needs nothing more than these on
/// their pins; one without any turns as if they were there. And the parts that they turn in.
fn differentials(lib: &mut Library, inst: &[Instance], teeth: &[(usize, Ring)], links: &mut Vec<Link>) -> (Vec<Case>, Vec<usize>) {
    let (mut out, mut frames) = (Vec::new(), Vec::new());
    for (p, i) in inst.iter().enumerate() {
        // (by its places for the small gears where its name doesn't say it)
        if !lib.description(&i.name).starts_with("Technic Differential") && !lib.part(&i.name).conns.iter().any(|c| c.kind.diff_seat()) {
            continue;
        }
        // Its large gear is a part of its own on some.
        let closed = links.iter().filter(|l| l.how == How::Fast && l.axis == Vec3::ZERO && l.parts.contains(&p)).map(|l| l.parts[0] + l.parts[1] - p);
        let Some(case) = std::iter::once(p).chain(closed).find_map(|k| teeth.iter().find(|t| t.0 == k)).map(|t| t.1) else { continue };
        let middle = |lib: &mut Library, k: usize| inst[k].m.transform_point3(lib.part(&inst[k].name).body().center());
        let off = middle(lib, p) - case.at;
        let mid = case.at + case.axis * off.dot(case.axis);
        let near: Vec<(usize, Ring)> = teeth.iter().filter(|(q, r)| *q != p && *r != case && r.kind == Kind::Bevel && r.at.distance(mid) < 25.0).copied().collect();
        let within: Vec<usize> = near.iter().map(|x| x.0).collect();
        let small: Vec<(usize, Ring)> = near.iter().filter(|(_, r)| r.axis.dot(case.axis).abs() < 0.05).copied().collect();
        for (q, r) in &small {
            if !links.iter().any(|l| l.parts.contains(&p) && l.parts.contains(q)) {
                links.push(Link { parts: [p, *q], how: How::Turns, at: r.at, axis: r.axis, loose: false, holds: breaks::holds(ConnKind::Pin, false), tips: breaks::tips(ConnKind::Axle) });
            }
        }
        // An axle in one that is a single part with all its gears is in the gear on that side.
        for l in links.iter_mut().filter(|l| l.how == How::Fast && l.parts.contains(&p) && on_line(l.at, l.axis, case.at, case.axis)) {
            l.how = How::Turns;
        }
        let turning = |links: &[Link], k: usize| -> Vec<usize> { links.iter().filter(|l| l.how == How::Turns && l.parts.contains(&k) && on_line(l.at, l.axis, case.at, case.axis)).map(|l| l.parts[0] + l.parts[1] - k).collect() };
        let on = turning(links, p);
        // It turns in the same frame as the axles that hold it.
        let bearing = on.iter().flat_map(|q| turning(links, *q)).find(|q| *q != p && !on.contains(q) && !goes_round(&lib.description(&inst[*q].name)));
        if let Some(q) = bearing {
            links.push(Link { parts: [p, q], how: How::Turns, at: mid, axis: case.axis, loose: false, holds: breaks::holds(ConnKind::Pin, false), tips: breaks::tips(ConnKind::Axle) });
            frames.push(q);
        }
        if !small.is_empty() {
            let sides = near.iter().filter(|(_, r)| on_line(r.at, r.axis, case.at, case.axis)).map(|x| x.0).collect();
            out.push(Case { case: p, at: case.at, axis: case.axis, sides, between: small.iter().map(|x| x.0).collect(), within });
            continue;
        }
        let along: Vec<(usize, f32)> = on.into_iter().map(|q| (q, (middle(lib, q) - mid).dot(case.axis))).collect();
        if let (Some(a), Some(b)) = (along.iter().find(|x| x.1 < -10.0), along.iter().find(|x| x.1 > 10.0)) {
            out.push(Case { case: p, at: case.at, axis: case.axis, sides: vec![a.0, b.0], between: vec![], within });
        }
    }
    (out, frames)
}

/// The point where two bevel gears' axes meet, or None when they pass each other by more than 4.
fn crossing(p: DVec3, d: DVec3, q: DVec3, e: DVec3) -> Option<DVec3> {
    let n = d.cross(e);
    let l = n.length_squared();
    if l < 1e-3 {
        return None;
    }
    let w = q - p;
    let (s, t) = (w.cross(e).dot(n) / l, w.cross(d).dot(n) / l);
    let (a, b) = (p + d * s, q + e * t);
    (a.distance(b) < 4.0).then_some((a + b) / 2.0)
}

/// Whether two rings (in the world) mesh, as far apart as their pitch circles say.
fn meet(a: &Ring, b: &Ring) -> bool {
    let (ca, na, cb, nb) = (a.at.as_dvec3(), a.axis.as_dvec3(), b.at.as_dvec3(), b.axis.as_dvec3());
    let (ra, rb, dot, off) = (a.radius as f64, b.radius as f64, na.dot(nb).abs(), cb - ca);
    use Kind::*;
    match (a.kind, b.kind) {
        (Worm | Rack, Worm | Rack) | (Motor | Servo | Sprocket, _) | (_, Motor | Servo | Sprocket) => false,
        // The worm lies beside the gear's rim, across its axis.
        (Worm, Spur | Double | Crown) => {
            let (across, beside) = (off.dot(nb).abs(), (off - nb * off.dot(nb)).cross(na).length());
            dot < 0.05 && across < 8.0 && (beside - ra - rb).abs() < 3.0 && off.dot(na).abs() < 30.0
        }
        (Spur | Double | Crown, Worm) => meet(b, a),
        // A rack lies along the gear's rim.
        (Rack, Spur | Double | Crown) => {
            let flat = off - nb * off.dot(nb);
            dot < 0.05 && off.dot(nb).abs() < 10.0 && ((flat - na * flat.dot(na)).length() - rb).abs() < 4.0 && flat.dot(na).abs() < 150.0
        }
        (Spur | Double | Crown, Rack) => meet(b, a),
        (Rack | Worm, _) | (_, Rack | Worm) => false,
        _ if dot > 0.99 => {
            let along = off.dot(na);
            let apart = (off - na * along).length();
            let want = if a.kind == Internal || b.kind == Internal { (ra - rb).abs() } else { ra + rb };
            let bevels = a.kind == Bevel || b.kind == Bevel || a.kind == Internal && b.kind == Internal;
            !bevels && apart > 1.0 && along.abs() <= 9.0 && (apart - want).abs() <= 2.0
        }
        (Double | Bevel, Double | Bevel) | (Crown, Spur | Double | Crown) | (Spur | Double, Crown) if dot < 0.05 => crossing(ca, na, cb, nb).is_some_and(|o| ((ca - o).length() - rb).abs() < 7.0 && ((cb - o).length() - ra).abs() < 7.0),
        _ => false,
    }
}

/// What two rings that mesh ask of their bodies: that both rims go alike where they meet. `r`: of each ring its middle
/// as seen from the point of its body whose speed counts (`mid`), its axis and its pitch radius.
fn rims(kinds: [Kind; 2], r: [(DVec3, DVec3, f64); 2], mid: [DVec3; 2]) -> Option<[(DVec3, DVec3); 2]> {
    let c = [0, 1].map(|k| mid[k] + r[k].0);
    // (what is asked of the worm or rack `k`, and of the gear on it)
    let order = |k: usize, gear, own| if k == 0 { [own, gear] } else { [gear, own] };
    if let Some(w) = kinds.iter().position(|k| *k == Kind::Worm) {
        // The thread pushes the gear's rim along the worm: one tooth a turn.
        let g = 1 - w;
        let to = c[w] - c[g];
        let rim = r[g].0 + (to - r[g].1 * to.dot(r[g].1) - r[w].1 * to.dot(r[w].1)).normalize_or_zero() * r[g].2;
        let lead = 1.25;
        return Some(order(w, (r[w].1, rim.cross(r[w].1)), (-r[w].1, r[w].1 * lead - (mid[g] + rim - mid[w]).cross(r[w].1))));
    }
    if let Some(k) = kinds.iter().position(|k| *k == Kind::Rack) {
        let g = 1 - k;
        let to = c[k] - c[g];
        let rim = r[g].0 + (to - r[g].1 * to.dot(r[g].1) - r[k].1 * to.dot(r[k].1)).normalize_or_zero() * r[g].2;
        let at = mid[g] + rim - mid[k];
        return Some(order(k, (r[k].1, rim.cross(r[k].1)), (-r[k].1, -at.cross(r[k].1))));
    }
    // Where the pitch circles touch both rims move alike. Gears that sit a little off their places touch at one point
    // too: as far from either axis as goes with its teeth, and as near as can be to both circles.
    let across = |k: usize| {
        let to = c[1 - k] - c[k];
        (to - r[k].1 * to.dot(r[k].1)).normalize_or_zero()
    };
    let side = [if kinds[1] == Kind::Internal { -1.0 } else { 1.0 }, if kinds[0] == Kind::Internal { -1.0 } else { 1.0 }];
    let t = r[0].1.cross(across(0)).normalize_or_zero();
    let u = [across(0), across(1)];
    let far = [r[0].2 * side[0], r[1].2 * side[1]];
    let mut at = (c[0] + u[0] * far[0] + c[1] + u[1] * far[1]) / 2.0;
    let is = [0, 1].map(|k| (at - c[k]).dot(u[k]));
    let q = u[0].dot(u[1]);
    at += if q.abs() > 0.99 {
        // (side by side)
        u[0] * (far[0] * (is[0] - q * is[1]) / (far[0] - q * far[1]) - is[0])
    } else {
        let more = (is[0] / far[0] + is[1] / far[1]) / 2.0;
        let by = [0, 1].map(|k| more * far[k] - is[k]);
        (u[0] * (by[0] - q * by[1]) + u[1] * (by[1] - q * by[0])) / (1.0 - q * q)
    };
    (t != DVec3::ZERO).then(|| [(t, (at - mid[0]).cross(t)), (-t, -(at - mid[1]).cross(t))])
}

/// The racks that nothing but a gear holds, as a forklift's fork: which of `teeth` they and their gears are.
fn hanging(teeth: &[(usize, Ring)], links: &[Link]) -> Vec<(usize, usize)> {
    let racks: Vec<usize> = (0..teeth.len()).filter(|k| teeth[*k].1.kind == Kind::Rack).collect();
    if racks.is_empty() {
        return vec![];
    }
    let all = links.iter().flat_map(|l| l.parts).chain(teeth.iter().map(|t| t.0)).max().map_or(0, |m| m + 1);
    let mut of: Vec<usize> = (0..all).collect();
    for l in links {
        let (a, b) = (root(&mut of, l.parts[0]), root(&mut of, l.parts[1]));
        of[a] = b;
    }
    let gears = |r: usize| (0..teeth.len()).filter(move |g| meet(&teeth[r].1, &teeth[*g].1)).map(move |g| (r, g));
    racks.into_iter().flat_map(gears).filter(|&(r, g)| root(&mut of, teeth[r].0) != root(&mut of, teeth[g].0)).collect()
}

/// What keeps those racks straight, which the frame about them does: each slides in what its gear turns in.
fn guides(teeth: &[(usize, Ring)], links: &[Link]) -> Vec<Link> {
    let all = links.iter().flat_map(|l| l.parts).chain(teeth.iter().map(|t| t.0)).max().map_or(0, |m| m + 1);
    let mut of: Vec<usize> = (0..all).collect();
    for l in links.iter().filter(|l| l.how == How::Fast) {
        let (a, b) = (root(&mut of, l.parts[0]), root(&mut of, l.parts[1]));
        of[a] = b;
    }
    let body: Vec<usize> = (0..all).map(|k| root(&mut of, k)).collect();
    let mut out = Vec::new();
    for (r, g) in hanging(teeth, links) {
        let ((rack, line), (gear, ring)) = (teeth[r], teeth[g]);
        let turns = links.iter().filter(|l| matches!(l.how, How::Turns | How::Driven(_)) && l.axis.dot(ring.axis).abs() > 0.99);
        let holds = turns.filter_map(|l| match l.parts.map(|p| body[p] == body[gear]) {
            [true, false] => Some(l.parts[1]),
            [false, true] => Some(l.parts[0]),
            _ => None,
        });
        let much = |p: &usize| (body.iter().filter(|b| **b == body[*p]).count(), usize::MAX - p);
        if let Some(frame) = holds.max_by_key(much) {
            // Along two lines, so that it can't turn about one.
            out.extend([-10.0, 10.0].map(|x| Link { parts: [frame, rack], how: How::Turns, at: line.at + ring.axis * x, axis: line.axis, loose: true, holds: breaks::holds(ConnKind::Axle, true), tips: breaks::tips(ConnKind::Axle) }));
        }
    }
    out
}

/// The closed chains, with the gears that each runs on and how far it goes for each radian of theirs.
fn chains(inst: &[Instance], teeth: &[(usize, Ring)]) -> Vec<(Loop, Vec<(usize, f64)>)> {
    let on = |l: &Loop| -> Vec<(usize, f64)> { teeth.iter().filter_map(|(p, r)| Some((*p, l.runs_on(r)? as f64))).collect() };
    chain::loops(inst).into_iter().map(|l| { let on = on(&l); (l, on) }).collect()
}

/// What is on the links of a chain and on nothing else, as rubber feet are: each part, and on which link.
fn riders(run: &Loop, links: &[Link]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = run.parts.iter().enumerate().map(|(n, p)| (*p, n)).collect();
    let own: HashMap<usize, usize> = out.iter().copied().collect();
    let mut next: HashMap<usize, Vec<usize>> = HashMap::new();
    for [a, b] in links.iter().map(|l| l.parts) {
        next.entry(a).or_default().push(b);
        next.entry(b).or_default().push(a);
    }
    for (p, n) in own.iter().map(|x| (*x.0, *x.1)).collect::<std::collections::BTreeMap<_, _>>() {
        for &first in next.get(&p).into_iter().flatten().filter(|q| !own.contains_key(q)) {
            let mut set = vec![first];
            let mut k = 0;
            while k < set.len() && set.len() < 9 {
                let more: Vec<usize> = next[&set[k]].iter().copied().filter(|q| *q != p && !set.contains(q)).collect();
                set.extend(more);
                k += 1;
            }
            if set.len() < 9 && !set.iter().any(|q| own.contains_key(q)) {
                out.extend(set.into_iter().map(|q| (q, n)));
            }
        }
    }
    out.sort();
    out.dedup_by_key(|x| x.0);
    out
}

/// The part of the frame that the gears of a chain turn in: of all that they do the one with the most parts to it.
fn bearing(on: &[(usize, f64)], teeth: &[(usize, Ring)], links: &[Link]) -> Option<usize> {
    let all = links.iter().flat_map(|l| l.parts).chain(teeth.iter().map(|t| t.0)).max().map_or(0, |m| m + 1);
    let mut of: Vec<usize> = (0..all).collect();
    for l in links.iter().filter(|l| l.how == How::Fast) {
        let (a, b) = (root(&mut of, l.parts[0]), root(&mut of, l.parts[1]));
        of[a] = b;
    }
    let body: Vec<usize> = (0..all).map(|k| root(&mut of, k)).collect();
    let holds = |gear: usize| {
        let ring = teeth.iter().find(|t| t.0 == gear).map(|t| t.1);
        let turns = links.iter().filter(move |l| matches!(l.how, How::Turns | How::Driven(_)) && ring.is_some_and(|r| on_line(l.at, l.axis, r.at, r.axis)));
        turns.filter_map(|l| match l.parts.map(|p| body[p] == body[gear]) {
            [true, false] => Some(l.parts[1]),
            [false, true] => Some(l.parts[0]),
            _ => None,
        }).collect::<Vec<_>>()
    };
    on.iter().flat_map(|g| holds(g.0)).max_by_key(|p| (body.iter().filter(|b| **b == body[*p]).count(), usize::MAX - p))
}

impl Mechanism {
    /// How the parts in `inst` can move, or None when nothing turns anything. `hands`: the parts that the user
    /// turns, as if each had a motor.
    pub fn new(lib: &mut Library, inst: &[Instance], hands: &[usize]) -> Option<Mechanism> {
        Self::build(lib, inst, hands, false)
    }

    /// `rolls`: for driving. Then its wheels turn too, motor or not, and all that is joined can move.
    fn build(lib: &mut Library, inst: &[Instance], hands: &[usize], rolls: bool) -> Option<Mechanism> {
        // What turns, in the world.
        let mut teeth: Vec<(usize, Ring)> = Vec::new();
        let mut motors: Vec<Motor> = Vec::new();
        let mut out: Vec<(usize, usize, Ring)> = Vec::new();
        for (p, i) in inst.iter().enumerate() {
            let mut strong = outputs(lib, &i.name).into_iter().map(|o| o.1);
            for r in rings(lib, &i.name) {
                let r = Ring { at: i.m.transform_point3(r.at), axis: i.m.transform_vector3(r.axis).normalize_or_zero(), ..r };
                if r.drives() {
                    out.push((motors.len(), p, r));
                    let servo = r.kind == Kind::Servo;
                    motors.push(Motor { strong: strong.next().flatten(), ..Motor::new(p, servo, r.dial) });
                } else {
                    teeth.push((p, r));
                }
            }
        }
        // Shock absorbers and the like: their other pieces are numbered after all the parts.
        let mut inside: Vec<Inside> = Vec::new();
        let mut all = inst.len();
        for (part, i) in inst.iter().enumerate() {
            if let Some(what) = jointed(lib, &i.name) {
                let coils = what.coil_ends(lib);
                // The wheels of a robot, each with a motor: which one is on which side, looking the way they roll.
                let driven = || what.within.iter().filter(|w| w.motor.is_some());
                let middle = driven().map(|w| w.at).sum::<Vec3>() / driven().count().max(1) as f32;
                let own = what.within.iter().map(|w| {
                    let strong = w.motor?;
                    let at = i.m.transform_point3(w.at);
                    let axis = i.m.transform_vector3(w.axis).normalize_or_zero();
                    out.push((motors.len(), part, Ring { kind: Kind::Motor, teeth: 0.0, at, axis, radius: 0.0, dial: None }));
                    let side = if (w.at - middle).dot(w.axis) < 0.0 { Side::Right } else { Side::Left };
                    motors.push(Motor { wheel: Some(side), strong: Some(strong.into()), ..Motor::new(part, false, None) });
                    Some(motors.len() - 1)
                });
                let own = own.collect();
                inside.push(Inside { part, next: all, coils, motors: own, what: Arc::new(what) });
                all += inside.last().unwrap().what.groups.len() - 1;
            }
        }
        let trains = engine::trains(lib, inst, &motors.iter().map(|m| m.part).collect::<Vec<_>>());
        let mut turning: Vec<_> = trains.iter().flat_map(|t| &t.parts).filter_map(|p| Some((*p, lib.own_moves(&inst[*p].name)?, [0.0; 6]))).collect();
        for (k, m) in motors.iter_mut().enumerate() {
            m.petrol = engine::driven(lib, &inst[m.part].name);
            m.dead = m.petrol && !trains.iter().any(|t| t.motor == Some(k));
        }
        let mut links = links(lib, inst, &inside, &out);
        let (cases, frames) = differentials(lib, inst, &teeth, &mut links);
        // (those whose gears are there turn by their teeth)
        let cased: Vec<Vec<usize>> = cases.iter().map(|c| [&[c.case][..], &c.sides, &c.between, &c.within].concat()).collect();
        let cases: Vec<([usize; 3], Vec3)> = cases.iter().filter(|c| c.between.is_empty()).map(|c| ([c.case, c.sides[0], c.sides[1]], c.axis)).collect();
        links.extend(guides(&teeth, &links));
        let shifts = shift::find(lib, inst);
        // A chain lies in what its gears turn in.
        let mut belts: Vec<(Loop, Vec<(usize, f64)>, Vec<(usize, usize)>, Option<usize>)> = Vec::new();
        for t in chain::treads(lib, inst) {
            let part = t.run.parts[0];
            let on: Vec<(usize, f64)> = t.on.iter().map(|w| (w.0, w.2 as f64)).collect();
            let rims: Vec<(usize, Ring)> = t.on.iter().map(|w| (w.0, w.1)).collect();
            // (round wheels that turn in nothing it goes with them)
            let frame = bearing(&on, &rims, &links);
            if let Some(with) = frame.or(on.first().map(|w| w.0)) {
                links.push(Link { parts: [with, part], how: How::Fast, at: t.run.at[0], axis: t.run.axis, loose: false, holds: breaks::FAST, tips: 0.0 });
            }
            if frame.is_some() {
                turning.push((part, lib.own_moves(&inst[part].name).unwrap(), [0.0; 6]));
                belts.push((t.run, on, vec![], Some(part)));
            }
        }
        for (run, on) in chains(inst, &teeth) {
            let parts = riders(&run, &links);
            if let Some(frame) = bearing(&on, &teeth, &links) {
                links.push(Link { parts: [frame, run.parts[0]], how: How::Fast, at: run.at[0], axis: run.axis, loose: false, holds: breaks::FAST, tips: 0.0 });
                belts.push((run, on, parts, None));
            }
        }
        // (the gears on one chain turn each other)
        let geared_by: Vec<[usize; 2]> = belts.iter().flat_map(|b| b.1.windows(2).map(|w| [w[0].0, w[1].0]).collect::<Vec<_>>()).collect();
        let mut of: Vec<usize> = (0..all).collect();
        for l in links.iter().filter(|l| l.how == How::Fast) {
            let (a, b) = (root(&mut of, l.parts[0]), root(&mut of, l.parts[1]));
            of[a] = b;
        }
        let meshes: Vec<(usize, usize)> = (0..teeth.len()).flat_map(|a| (a + 1..teeth.len()).map(move |b| (a, b))).filter(|&(a, b)| teeth[a].0 != teeth[b].0 && meet(&teeth[a].1, &teeth[b].1)).collect();
        let size = |of: &mut Vec<usize>| {
            let mut n = vec![0usize; of.len()];
            for k in 0..of.len() {
                n[root(of, k)] += 1;
            }
            n
        };
        // A rack slides on the axles that run its way through its round holes.
        let slides = |of: &mut Vec<usize>, l: &Link| {
            let two = l.parts.map(|p| root(of, p));
            l.loose && teeth.iter().any(|(p, r)| r.kind == Kind::Rack && r.axis.dot(l.axis).abs() > 0.99 && two.contains(&root(of, *p)))
        };
        // How big each part is; wheels and the like don't count, as the biggest body is to stand still.
        let mut big: Vec<f32> = inst
            .iter()
            .map(|i| {
                let b = lib.part(&i.name).body();
                let d = lib.description(&i.name);
                if goes_round(&d) || goes_along(&d) { 0.0 } else { (b.max - b.min).max(Vec3::ZERO).element_product() }
            })
            .collect();
        big.resize(all, 0.0);
        for x in inside.iter().filter(|x| !x.what.driven()) {
            // (it holds nothing up by itself)
            (0..x.what.groups.len()).for_each(|g| big[x.number(g)] *= 0.1);
        }
        let rolling: Vec<usize> = (0..inst.len()).filter(|k| rolls && is_wheel(&lib.description(&inst[*k].name))).collect();
        // Joined about two different lines, two bodies hold each other fast; and a body that turns about one
        // line only and neither drives nor is driven (a pin, a loose wheel) moves nothing by turning there.
        loop {
            let mut lines: HashMap<(usize, usize), Vec<(Vec3, Vec3)>> = HashMap::new();
            let mut about: HashMap<usize, (Vec3, Vec3, bool, HashSet<usize>)> = HashMap::new();
            for l in links.iter().filter(|l| l.how != How::Fast) {
                let (a, b) = (root(&mut of, l.parts[0]), root(&mut of, l.parts[1]));
                if a == b {
                    continue;
                }
                let slide = slides(&mut of, l);
                let v = lines.entry((a.min(b), a.max(b))).or_default();
                if !matches!(l.how, How::Ball | How::Bends | How::Slips | How::Splined | How::Inside(..)) && !slide && !v.iter().any(|x| on_line(x.0, x.1, l.at, l.axis)) {
                    v.push((l.at, l.axis));
                }
                for (me, other) in [(a, b), (b, a)] {
                    let x = about.entry(me).or_insert_with(|| (l.at, l.axis, true, HashSet::new()));
                    x.2 &= l.how == How::Turns && !slide && on_line(x.0, x.1, l.at, l.axis);
                    x.3.insert(other);
                }
            }
            let n = size(&mut of);
            let geared: HashSet<usize> = meshes.iter().flat_map(|&(a, b)| [teeth[a].0, teeth[b].0]).chain(belts.iter().flat_map(|b| b.1.iter().map(|g| g.0))).chain(hands.iter().copied()).chain(cases.iter().flat_map(|c| c.0)).chain(rolling.iter().copied()).chain(shifts.iter().flat_map(|s| s.others().chain([s.ring]))).map(|p| root(&mut of, p)).collect();
            let two = lines.iter().filter(|x| x.1.len() > 1).map(|x| *x.0).min();
            // (but not the frame that a wheel turned by hand is on: the biggest that such a wheel is joined to)
            let turned: HashSet<usize> = hands.iter().map(|p| root(&mut of, *p)).collect();
            let mut bulk = vec![0.0f32; of.len()];
            for (k, b) in big.iter().enumerate() {
                bulk[root(&mut of, k)] += b;
            }
            let stands = |k: usize, on: &HashSet<usize>| on.iter().all(|h| turned.contains(h) && about[h].3.iter().all(|o| bulk[*o] <= bulk[k]));
            let holds: HashSet<usize> = frames.iter().map(|p| root(&mut of, *p)).collect();
            let idle = about.iter().filter(|(k, x)| x.2 && !geared.contains(k) && !holds.contains(k) && !stands(**k, &x.3)).map(|(k, x)| (n[*k], *k, *x.3.iter().max_by_key(|o| (n[**o], **o)).unwrap())).min();
            match two.or(idle.map(|x| (x.1, x.2))) {
                Some((a, b)) => of[a] = b,
                None => break,
            }
        }
        // Of all that hangs together the biggest body stands still, wheels and the like not counted (of equal ones
        // that with a motor in it, or more parts).
        let mut weight: HashMap<usize, (f32, usize, usize)> = HashMap::new();
        for (k, b) in big.iter().enumerate() {
            let w = weight.entry(root(&mut of, k)).or_default();
            *w = (w.0 + b, w.1 + motors.iter().filter(|m| m.part == k).count(), w.2 + 1);
        }
        let mut next: HashMap<usize, Vec<usize>> = HashMap::new();
        for [a, b] in links.iter().filter(|l| l.how != How::Fast).map(|l| l.parts).chain(meshes.iter().map(|&(a, b)| [teeth[a].0, teeth[b].0])).chain(geared_by.iter().copied()).chain(shifts.iter().flat_map(|s| s.others().map(|p| [s.ring, p]))) {
            let (a, b) = (root(&mut of, a), root(&mut of, b));
            next.entry(a).or_default().push(b);
            next.entry(b).or_default().push(a);
        }
        // All that can be reached from `from` without passing one of `stop`, nearest first.
        let reach = |from: usize, stop: &HashSet<usize>, seen: &mut Vec<usize>| {
            let mut k = seen.len();
            if !stop.contains(&from) && !seen.contains(&from) {
                seen.push(from);
            }
            while k < seen.len() {
                for n in next.get(&seen[k]).into_iter().flatten() {
                    if !stop.contains(n) && !seen.contains(n) {
                        seen.push(*n);
                    }
                }
                k += 1;
            }
        };
        let mut frames: HashSet<usize> = HashSet::new();
        let mut seen: Vec<usize> = Vec::new();
        for k in 0..all {
            let from = seen.len();
            reach(root(&mut of, k), &HashSet::new(), &mut seen);
            let heavier = |a: &&usize, b: &&usize| {
                let (x, y) = (weight[*a], weight[*b]);
                x.0.total_cmp(&y.0).then((x.1, x.2).cmp(&(y.1, y.2))).then(b.cmp(a))
            };
            frames.extend(seen[from..].iter().max_by(heavier));
        }
        // What the user turns, turns in the biggest body it is joined to.
        let n = size(&mut of);
        for &p in hands {
            let me = root(&mut of, p);
            let held = (0..links.len()).filter(|k| !frames.contains(&me) && links[*k].how == How::Turns).filter_map(|k| {
                let [a, b] = links[k].parts.map(|q| root(&mut of, q));
                let other = if a == me { b } else { a };
                (a != b && (a == me || b == me)).then_some((frames.contains(&other), n[other], k, a == me))
            });
            if let Some((_, _, k, first)) = held.max() {
                let (m, l) = (motors.len(), &mut links[k]);
                if first {
                    l.parts.swap(0, 1);
                }
                l.how = How::Driven(m);
                // The same way round on either half of a pin.
                let axis = if l.axis.max_element() < -l.axis.min_element() { -l.axis } else { l.axis };
                out.push((m, l.parts[0], Ring { kind: Kind::Motor, teeth: 0.0, at: l.at, axis, radius: 0.0, dial: None }));
                motors.push(Motor { by_hand: true, ..Motor::new(p, false, None) });
            }
        }
        // What moves: all that a motor or a spring reaches. (What hangs together stands together: see `solve_in_place`.)
        let mut moving: Vec<usize> = Vec::new();
        for l in links.iter().filter(|l| rolls && l.how != How::Fast || matches!(l.how, How::Driven(_) | How::Splined) || matches!(l.how, How::Inside(n, k) if inside[n].what.within[k].range.is_some())) {
            let [a, b] = l.parts.map(|p| root(&mut of, p));
            if a != b {
                reach(a, &frames, &mut moving);
                reach(b, &frames, &mut moving);
            }
        }
        let sliding: Vec<bool> = links.iter().map(|l| slides(&mut of, l)).collect();
        let nth: HashMap<usize, usize> = moving.iter().enumerate().map(|(n, b)| (*b, n + 1)).collect();
        let of: Vec<usize> = (0..all).map(|k| nth.get(&root(&mut of, k)).copied().unwrap_or(0)).collect();
        let mut bodies: Vec<Body> = (0..=moving.len()).map(|_| Body { pos: DVec3::ZERO, rot: DQuat::IDENTITY, from: DVec3::ZERO }).collect();
        // Where each part, and each piece that moves in one, is.
        let mut places: Vec<Vec3> = inst.iter().map(|i| i.m.w_axis.truncate()).collect();
        for x in &inside {
            let at = |g: usize| match x.what.within.iter().find(|w| w.motor.is_some() && w.groups[1] == g) {
                Some(wheel) => inst[x.part].m.transform_point3(wheel.at),
                None => (inst[x.part].m * x.what.groups[g][0].m).w_axis.truncate(),
            };
            places[x.part] = at(0);
            places.extend((1..x.what.groups.len()).map(at));
        }
        for (k, b) in bodies.iter_mut().enumerate().skip(1) {
            let own: Vec<DVec3> = places.iter().zip(&of).filter(|x| *x.1 == k).map(|x| x.0.as_dvec3()).collect();
            b.pos = own.iter().sum::<DVec3>() / own.len() as f64;
            b.from = b.pos;
        }
        let own = |k: usize, p: Vec3| p.as_dvec3() - bodies[k].pos;
        let mut joints: Vec<Joint> = Vec::new();
        let mut springs: Vec<Spring> = Vec::new();
        let mut on_joiners: Vec<(usize, usize)> = Vec::new();
        for (l, slides) in links.iter().zip(sliding) {
            let (a, b) = (of[l.parts[0]], of[l.parts[1]]);
            let drive = if let How::Driven(m) = l.how { Some(m) } else { None };
            if a == b || l.how == How::Fast {
                // A motor whose own parts hold its output.
                if let Some(m) = drive.filter(|_| a == b) {
                    motors[m].stalled = true;
                }
                continue;
            }
            // A motor's axis leads the way its output turns.
            let axis = drive.map_or(l.axis, |m| out[m].2.axis).as_dvec3();
            let at = [own(a, l.at), own(b, l.at)];
            if let How::Inside(n, k) = l.how {
                let w = &inside[n].what.within[k];
                // As stiff as its push at the end of its way says, for each unit of that way.
                let way = w.range.map_or(1.0, |r| (r[1] - r[0]) as f64) * if w.turns { 40.0 } else { 1.0 };
                let stiff = NEWTON / SPRING * w.push as f64 / way;
                // What only damps gives way as slowly as one with a spring of 6 newtons would.
                let slow = (w.slow as f64 - 1.0) * if w.push > 0.0 { stiff } else { NEWTON / SPRING * 6.0 / way };
                springs.push(Spring { inside: n, joint: joints.len(), turns: w.turns, range: w.range.map(|r| r.map(f64::from)), stiff, slow });
                joints.push(Joint { a, b, at, axis: [axis; 2], ball: false, bends: false, slides: !w.turns, splined: false, runs: false, drive: None, rub: 0.0 });
                continue;
            }
            if l.how == How::Bends {
                let [n, o] = l.parts.map(|p| shaft(lib, &inst[p], l.at).unwrap_or(l.axis).as_dvec3());
                joints.push(Joint { a, b, at, axis: [n, if n.dot(o) < 0.0 { -o } else { o }], ball: true, bends: true, slides: false, splined: false, runs: false, drive: None, rub: 0.0 });
                continue;
            }
            if matches!(l.how, How::Splined | How::Slips) {
                if l.how == How::Splined {
                    on_joiners.push((l.parts[1], joints.len()));
                }
                joints.push(Joint { a, b, at, axis: [axis; 2], ball: false, bends: false, slides: true, splined: true, runs: false, drive: None, rub: 0.0 });
                continue;
            }
            let same = |j: &Joint| !j.splined && !j.bends && (j.a, j.b, j.drive) == (a, b, drive) && j.ball == (l.how == How::Ball) && on_line(j.at[0].as_vec3(), j.axis[0].as_vec3(), at[0].as_vec3(), axis.as_vec3());
            let rough = |p: usize| p < inst.len() && lib.description(&inst[p].name).contains("with Friction");
            let rub = match l.how {
                How::Ball => EASY,
                How::Turns if l.parts.into_iter().any(rough) => PIN,
                _ => 0.0,
            };
            match joints.iter().position(same) {
                Some(k) => joints[k].rub = joints[k].rub.max(rub),
                None => joints.push(Joint { a, b, at, axis: [axis; 2], ball: l.how == How::Ball, bends: false, slides, splined: false, runs: false, drive, rub }),
            }
        }
        // What turns on an axle turns about the line that the frame holds this on, also a gear or a differential that was
        // put a little beside it: bricks would have pulled it straight. (Else the gears in a differential would disagree
        // about how fast they go, and lock it.)
        let beside = |joints: &[Joint], b: usize, at: DVec3, axis: DVec3| -> DVec3 {
            let on = joints.iter().filter(|j| !j.ball && (j.a == b || j.b == b)).filter_map(|j| {
                let k = (j.a != b) as usize;
                let off = (at - j.at[k]).reject_from_normalized(j.axis[k].normalize_or(DVec3::X));
                (j.axis[k].dot(axis).abs() > 0.999 && off.length() < 2.0).then_some((j.a != 0 && j.b != 0, off))
            });
            on.min_by(|x, y| (x.0, x.1.length()).partial_cmp(&(y.0, y.1.length())).unwrap()).map_or(DVec3::ZERO, |x| x.1)
        };
        for k in 0..joints.len() {
            let j = &joints[k];
            if j.ball || j.a == 0 || j.b == 0 {
                continue;
            }
            let off = beside(&joints, j.a, j.at[0], j.axis[0]);
            let off = if off == DVec3::ZERO { beside(&joints, j.b, j.at[1], j.axis[1]) } else { off };
            joints[k].at = joints[k].at.map(|p| p - off);
        }
        let centred = |b: usize, at: DVec3, axis: DVec3| at - beside(&joints, b, at, axis);
        let meshes: Vec<Mesh> = meshes
            .iter()
            .map(|&(a, b)| (teeth[a], teeth[b]))
            .map(|(x, y)| ([of[x.0], of[y.0]], [x.1, y.1]))
            .filter(|(body, _)| body[0] != body[1])
            .map(|(body, ring)| Mesh { body, ring: [0, 1].map(|k| Ring { at: centred(body[k], own(body[k], ring[k].at), ring[k].axis.as_dvec3()).as_vec3(), ..ring[k] }) })
            .collect();
        let cased = cased.iter().map(|c| c.iter().map(|p| of[*p]).collect()).collect();
        let differentials = cases
            .iter()
            .map(|(parts, axis)| Differential { body: parts.map(|p| of[p]), axis: axis.as_dvec3() })
            .filter(|d| d.body[0] != d.body[1] && d.body[0] != d.body[2])
            .collect();
        let belts: Vec<Belt> = belts
            .into_iter()
            .map(|(run, on, parts, whole)| Belt { frame: of[run.parts[0]], parts, whole, gears: on.iter().map(|g| (of[g.0], g.1)).collect(), run: Arc::new(run), gone: 0.0 })
            .collect();
        // What stands on the floor: the wheels of each body that moves.
        let mut on_wheels: HashMap<usize, (DVec3, f64)> = HashMap::new();
        for (i, b) in inst.iter().zip(&of).filter(|x| *x.1 > 0) {
            let d = lib.description(&i.name);
            if d.starts_with("Wheel ") || is_tyre(&d) {
                let e = on_wheels.entry(*b).or_default();
                *e = (e.0 + own(*b, i.m.transform_point3(lib.part(&i.name).body().center())), e.1 + 1.0);
            }
        }
        let mut stand: Vec<(usize, DVec3)> = on_wheels.into_iter().map(|(b, (p, n))| (b, p / n)).collect();
        stand.sort_by_key(|x| x.0);
        // A servo whose axle or gears lead to a wheel is one that goes round and round.
        let mut wheel = |i: &Instance| {
            let d = lib.description(&i.name).to_lowercase();
            d.contains("wheel") || d.contains("tyre")
        };
        let wheels: HashSet<usize> = inst.iter().zip(&of).filter(|x| *x.1 > 0 && wheel(x.0)).map(|x| *x.1).collect();
        for (k, m) in motors.iter_mut().enumerate().filter(|x| x.1.servo) {
            let mut train: Vec<usize> = joints.iter().filter(|j| j.drive == Some(k)).map(|j| j.b).collect();
            let mut n = 0;
            while n < train.len() {
                let b = train[n];
                let rings = shifts.iter().flat_map(|s| s.grips().map(|p| [of[s.ring], of[p]]).chain([[of[s.ring], of[s.joiner]]])).filter(|x| x.contains(&b)).map(|x| x[0] + x[1] - b);
                let shafts = joints.iter().enumerate().filter(|(k, j)| (j.bends || j.splined || springs.iter().any(|s| s.joint == *k && s.turns && s.range.is_none())) && (j.a == b || j.b == b)).map(|(_, j)| j.a + j.b - b);
                let chained = belts.iter().filter(|x| x.gears.iter().any(|g| g.0 == b)).flat_map(|x| x.gears.iter().map(|g| g.0));
                for other in meshes.iter().filter(|x| x.body.contains(&b)).map(|x| x.body[0] + x.body[1] - b).chain(chained).chain(rings).chain(shafts) {
                    if other > 0 && !train.contains(&other) {
                        train.push(other);
                    }
                }
                n += 1;
            }
            if train.iter().any(|b| wheels.contains(b)) {
                (m.servo, m.speed) = (false, 30.0);
            }
        }
        // Motors with nothing on them are of no use here.
        for (k, m) in motors.iter_mut().enumerate() {
            m.on = m.stalled || joints.iter().any(|j| j.drive == Some(k));
        }
        let sprung = springs.iter().any(|s| s.range.is_some());
        (rolls || sprung || !trains.is_empty() || !on_joiners.is_empty() || motors.iter().any(|m| m.on)).then(|| {
            let pieces: Vec<(usize, usize, String, Mat4)> =
                inside.iter().flat_map(|x| x.what.groups.iter().enumerate().flat_map(|(g, ps)| ps.iter().map(|p| (x.part, of[x.number(g)], p.name.clone(), p.m)).collect::<Vec<_>>())).collect();
            let walls = (!rolls).then(|| {
                let mut o = Obstacles::new(lib, inst, &pieces, &of, &bodies.iter().map(|b| b.from).collect::<Vec<_>>());
                // (a ring goes into its gears, and what pushes it is in its groove)
                o.let_in(shifts.iter().flat_map(|s| s.others().map(|p| (s.ring, p))));
                o.let_in(slide::find(lib, inst).into_iter().flat_map(|s| s.near.into_iter().chain(s.beside).map(move |p| (s.rack, p))));
                Arc::new(o)
            });
            let mut m = Mechanism { bodies, of, joints, meshes, differentials, cased, belts, shifters: vec![], told: None, inside, springs, trains, seen: turning, pull: None, given: Given::default(), still: true, wheels: stand, weight: 0.0, motors, walls, restrict: false, rested: false };
            m.set_shifters(shifts, &on_joiners);
            m.loosen();
            m
        })
    }

    /// Whether its parts stop at others, or go through them. Then it starts anew: they may be in others, or past them.
    pub fn set_restrict(&mut self, on: bool) {
        if on && !self.restrict {
            self.reset();
        }
        self.restrict = on;
        for m in &mut self.motors {
            (m.against, m.kept) = (None, on);
        }
    }

    /// How far each body has moved from how the model is built, if it goes on at the speeds `v` for `h` seconds.
    fn moved(&self, v: &[(DVec3, DVec3)], h: f64) -> Vec<Mat4> {
        let at = |(k, b): (usize, &Body)| {
            let (x, w) = v.get(k).copied().unwrap_or_default();
            (DMat4::from_rotation_translation((DQuat::from_scaled_axis(w * h) * b.rot).normalize(), b.pos + x * h) * DMat4::from_translation(-b.from)).as_mat4()
        };
        self.bodies.iter().enumerate().map(at).collect()
    }

    /// Lets the bodies go on at the speeds `v` for `h` seconds.
    fn go(&mut self, v: &[(DVec3, DVec3)], h: f64) {
        for (b, (x, w)) in self.bodies.iter_mut().zip(v).skip(1) {
            b.pos += *x * h;
            b.rot = (DQuat::from_scaled_axis(*w * h) * b.rot).normalize();
        }
        self.chains_go();
    }

    /// Lets each chain go as far as the first of its gears has turned.
    fn chains_go(&mut self) {
        for b in &mut self.belts {
            let Some(&(gear, per)) = b.gears.first() else { continue };
            let to = turned_about(self.bodies[b.frame].rot, self.bodies[gear].rot, b.run.axis.as_dvec3()) * per;
            // (a gear that has gone round once is where it was, but not its chain)
            let round = TAU * per.abs();
            b.gone += (to - b.gone + round / 2.0).rem_euclid(round) - round / 2.0;
            if let Some(s) = b.whole.and_then(|p| self.seen.iter_mut().find(|s| s.0 == p)) {
                s.2[engine::By::Out as usize] = b.gone;
            }
        }
    }

    /// The chain that part `k` goes round with, and on which link it is.
    fn on_chain(&self, k: usize) -> Option<(usize, usize)> {
        self.belts.iter().enumerate().find_map(|(n, b)| b.parts.binary_search_by_key(&k, |x| x.0).ok().map(|x| (n, b.parts[x].1)))
    }

    /// Where a chain has taken part `k` in its frame.
    fn chained(&self, k: usize, m: &Mat4) -> Mat4 {
        match self.on_chain(k).filter(|x| self.belts[x.0].gone != 0.0) {
            Some((n, link)) => self.belts[n].run.moved(link, self.belts[n].gone as f32) * *m,
            None => *m,
        }
    }

    /// The longest step (seconds, up to `most`) at the speeds `v`: no more than about 6° at a time, and where
    /// something may be in the way less than a plate is thick.
    fn stride(&self, v: &[(DVec3, DVec3)], most: f64, look: bool) -> f64 {
        const LOOK: f64 = 4.0;
        let turning = v.iter().map(|b| b.1.length()).fold(0.0, f64::max);
        let h = most.min(0.1 / turning.max(1e-9));
        match self.walls.as_ref().filter(|_| look) {
            Some(w) => h.min(LOOK / v.iter().enumerate().skip(1).map(|(k, b)| w.fastest(k, b.0, b.1)).fold(1e-9, f64::max)),
            None => h,
        }
    }

    /// How much of a step of `h` seconds at the speeds `v` there is room for, if at its end a part is in another.
    fn room(&self, w: &Obstacles, v: &[(DVec3, DVec3)], h: f64) -> f64 {
        let (mut near, mut far) = (0.0, h);
        for _ in 0..4 {
            let half = (near + far) / 2.0;
            if w.hit(&self.moved(v, half)).is_some() { far = half } else { near = half }
        }
        near
    }

    /// How far motor `k` can turn while the others hold still (None: `stop` said not to go on).
    pub fn free(&self, k: usize, stop: &dyn Fn() -> bool) -> Option<Free> {
        let w = self.walls.clone()?;
        let mut m = self.clone();
        let mut out = Free { from: 0.0, to: 0.0, stops: [None; 2] };
        for x in &mut m.motors {
            (x.on, x.dead) = (true, false);
        }
        (m.pull, m.weight) = (None, 0.0);
        for (side, way) in [-1.0, 1.0].into_iter().enumerate() {
            m.reset();
            let want: Vec<f64> = (0..m.motors.len()).map(|j| if j == k { way } else { 0.0 }).collect();
            let mut angle = 0.0f64;
            while angle < TAU - 1e-6 {
                if stop() {
                    return None;
                }
                let v = m.settle(&want, 0.05).0;
                let speed = m.speed_of(k, &v).unwrap_or(0.0) * way;
                if speed < 0.5 {
                    break;
                }
                let h = m.stride(&v, (TAU - angle) / speed, true);
                if let Some((a, b)) = w.hit(&m.moved(&v, h)) {
                    angle += speed * m.room(&w, &v, h);
                    out.stops[side] = Some(if m.of[b] == 0 || m.of[a] > 0 { b } else { a });
                    break;
                }
                m.go(&v, h);
                angle += speed * h;
            }
            let whole = (angle.to_degrees() + 1e-3).floor() * way;
            if side == 0 { out.from = whole } else { out.to = whole }
        }
        Some(out)
    }

    /// Whether motor `m` turns anything.
    pub fn turns(&self, m: usize) -> bool {
        self.joints.iter().any(|j| j.drive == Some(m))
    }

    /// Whether parts `a` and `b` move as one.
    pub fn together(&self, a: usize, b: usize) -> bool {
        self.of.get(a).is_some() && self.of.get(a) == self.of.get(b)
    }

    /// Whether part `k` is in a body that can move.
    pub fn moves(&self, k: usize) -> bool {
        self.numbers(k).any(|n| self.of.get(n).is_some_and(|b| *b > 0)) || self.on_chain(k).is_some() || self.turns_inside(k)
    }

    /// Whether part `k` is drawn in pieces.
    pub fn in_pieces(&self, k: usize) -> bool {
        self.turns_inside(k) || self.inside.iter().any(|x| x.part == k)
    }

    /// Whether pieces of part `k` are seen to turn with an engine, or go round its wheels.
    pub fn turns_inside(&self, k: usize) -> bool {
        self.seen.iter().any(|s| s.0 == k)
    }

    /// Shows them as far round as the engines have turned.
    pub(crate) fn show_turned(&mut self) {
        for t in &self.trains {
            let turned = t.turned(t.motor.map_or(0.0, |m| self.motors[m].angle));
            self.seen.iter_mut().filter(|s| t.parts.contains(&s.0)).for_each(|s| s.2 = turned);
        }
    }

    /// The numbers of part `k` among all that moves: its own, and those of its other pieces.
    fn numbers(&self, k: usize) -> impl Iterator<Item = usize> + '_ {
        let more = self.inside.iter().filter(move |x| x.part == k).flat_map(|x| (1..x.what.groups.len()).map(|g| x.number(g)));
        std::iter::once(k).chain(more)
    }

    /// How many bodies move.
    pub fn moving(&self) -> usize {
        self.bodies.len() - 1
    }

    /// Where part `k` is now that stands at `m` in the model.
    pub fn placed(&self, k: usize, m: &Mat4) -> Mat4 {
        let m = &self.chained(k, m);
        match self.of.get(k).copied().unwrap_or(0) {
            0 if self.bodies[0].rot == DQuat::IDENTITY && self.bodies[0].pos == DVec3::ZERO => *m,
            b => {
                let b = &self.bodies[b];
                (DMat4::from_rotation_translation(b.rot, b.pos) * DMat4::from_translation(-b.from) * m.as_dmat4()).as_mat4()
            }
        }
    }

    /// What to draw for part `k` where it is now: itself, or the pieces it moves in.
    pub fn drawn(&self, k: usize, i: &Instance) -> Vec<Instance> {
        if let Some((_, moves, turned)) = self.seen.iter().find(|s| s.0 == k) {
            let m = self.placed(k, &i.m);
            return moves.now(turned).into_iter().enumerate().map(|(n, own)| Instance { m: m * own, name: format!("{}{n}/{}", crate::ldraw::OWN_PIECE, i.name), ..i.clone() }).collect();
        }
        let Some(n) = self.inside.iter().position(|x| x.part == k) else {
            return vec![Instance { m: self.placed(k, &i.m), ..i.clone() }];
        };
        let x = &self.inside[n];
        let by: Vec<Mat4> = (0..x.what.groups.len()).map(|g| self.placed(x.number(g), &Mat4::IDENTITY)).collect();
        let slid = self.springs.iter().find(|s| s.inside == n && !s.turns).map_or(0.0, |s| self.gone(s));
        x.what.drawn(i, &by, slid as f32, &x.coils)
    }

    /// The same, but of a robot that stands still only its wheels, or (`turning` is false) all but these.
    fn drawn_if(&self, k: usize, i: &Instance, turning: bool) -> Vec<Instance> {
        let robot = self.of[k] == 0 && (self.turns_inside(k) || self.inside.iter().any(|x| x.part == k && x.what.driven()));
        let mut own = self.drawn(k, i);
        match (robot, turning) {
            (true, true) => own.drain(1..).collect(),
            (true, false) => own.drain(..1).collect(),
            (false, true) => own,
            (false, false) => vec![],
        }
    }

    /// How far a joint inside a part has gone from how it is built (LDU or radians).
    fn gone(&self, s: &Spring) -> f64 {
        let j = &self.joints[s.joint];
        match s.turns {
            true => turned_about(self.bodies[j.a].rot, self.bodies[j.b].rot, j.axis[0]),
            false => self.slid(j),
        }
    }

    /// Its shock absorbers that can move.
    pub fn squeezes(&self) -> Vec<Squeeze> {
        let sliders = self.springs.iter().filter(|s| !s.turns);
        sliders.filter_map(|s| s.range.map(|[low, high]| Squeeze { part: self.inside[s.inside].part, now: high - self.gone(s), most: high - low })).collect()
    }

    /// How its shock absorbers stand once so many grams have pressed on its wheels for a while. Then it is as built again.
    pub fn squeezed_under(&mut self, grams: f64) -> Vec<Squeeze> {
        self.reset();
        self.press(grams);
        for _ in 0..240 {
            if !self.stirs() {
                break;
            }
            self.give(1.0 / 60.0);
        }
        let out = self.squeezes();
        self.reset();
        out
    }

    /// Presses its wheels up with so many grams, on all together.
    pub fn press(&mut self, grams: f64) {
        self.still &= self.weight == grams;
        self.weight = grams;
    }

    /// Whether anything in it springs back.
    pub fn sprung(&self) -> bool {
        self.springs.iter().any(|s| s.range.is_some())
    }

    /// Whether weight on its wheels has any effect.
    pub fn on_wheels(&self) -> bool {
        self.sprung() && !self.wheels.is_empty()
    }

    /// Takes hold of part `k`, or of its piece `g`, at `p` (in the world). False: it stands still.
    pub fn grab(&mut self, k: usize, g: usize, p: Vec3) -> bool {
        let n = self.inside.iter().find(|x| x.part == k).map_or(k, |x| x.number(g.min(x.what.groups.len() - 1)));
        let body = self.of.get(n).copied().unwrap_or(0);
        let b = &self.bodies[body];
        let p = p.as_dvec3();
        self.pull = (body > 0).then(|| Pull { body, at: b.rot.inverse() * (p - b.pos), to: p });
        self.still = false;
        self.pull.is_some()
    }

    /// Pulls what it has hold of to `p`.
    pub fn pull(&mut self, p: Vec3) {
        if let Some(x) = &mut self.pull {
            x.to = p.as_dvec3();
            self.still = false;
        }
    }

    pub fn let_go(&mut self) {
        self.pull = None;
        self.still = false;
    }

    /// Whether it goes on moving with its motors at rest: something pulls or presses, or a spring is not yet back.
    pub fn stirs(&self) -> bool {
        self.sprung() && !self.still || self.pull.is_some()
    }

    /// The bodies that move and what joins them, in words (for tests and reports).
    #[cfg(test)]
    pub fn about(&self, lib: &mut Library, inst: &[Instance]) -> String {
        let mut out = String::new();
        for b in 0..self.bodies.len() {
            let mut names: Vec<String> = inst.iter().enumerate().filter(|(k, _)| self.of[*k] == b).map(|(_, i)| lib.description(&i.name).chars().take(28).collect()).collect();
            names.sort();
            let n = names.len();
            names.dedup();
            out += &format!("\nSEE body {b}: {n} parts: {}", names.join(", ").chars().take(230).collect::<String>());
        }
        for j in &self.joints {
            out += &format!("\nSEE joint {}-{}{}{}{}", j.a, j.b, if j.ball { " ball" } else { "" }, if j.slides { " slides" } else { "" }, j.drive.map_or(String::new(), |m| format!(" driven by motor {m}")));
        }
        for m in &self.meshes {
            out += &format!("\nSEE gears {}-{}: {:?} {} and {:?} {}", m.body[0], m.body[1], m.ring[0].kind, m.ring[0].teeth, m.ring[1].kind, m.ring[1].teeth);
        }
        for b in &self.belts {
            out += &format!("\nSEE chain of {} links in body {} on {:.1?}, gone {:.1}", b.run.at.len(), b.frame, b.gears, b.gone);
        }
        out
    }

    /// How far the worst joint is apart (LDU).
    #[cfg(test)]
    pub fn apart(&self) -> f64 {
        let at = |b: usize, p: DVec3| self.bodies[b].pos + self.bodies[b].rot * p;
        self.joints.iter().filter(|j| !j.slides).map(|j| at(j.a, j.at[0]).distance(at(j.b, j.at[1]))).fold(0.0, f64::max)
    }

    /// Back to how the model is built.
    pub fn reset(&mut self) {
        for b in &mut self.bodies {
            (b.pos, b.rot) = (b.from, DQuat::IDENTITY);
        }
        for m in &mut self.motors {
            (m.angle, m.swing, m.against) = (0.0, 0.0, None);
        }
        self.belts.iter_mut().for_each(|b| b.gone = 0.0);
        self.seen.iter_mut().for_each(|s| s.2 = [0.0; 6]);
        self.trains.iter_mut().for_each(|t| (t.runs.angle, t.runs.behind, t.runs.throttle, t.runs.gear) = (0.0, 0.0, 0.0, engine::Gear::Neutral));
        (self.pull, self.weight, self.given, self.still) = (None, 0.0, Given::default(), true);
    }

    /// Lets the motors run for `dt` seconds.
    pub fn step(&mut self, dt: f64) {
        self.go_on(dt, true);
    }

    /// Lets it give way to what pulls and presses for `dt` seconds, with the motors at rest.
    pub fn give(&mut self, dt: f64) {
        self.go_on(dt, false);
    }

    /// The motion that comes nearest to what the motors, springs and hands want, with no spring going further than it
    /// can in the next `h` seconds, and no pin or hand holding on harder than it can; and what gives way then.
    fn settle(&self, want: &[f64], h: f64) -> (Vec<(DVec3, DVec3)>, Given) {
        let mut g = Given { held: vec![], ends: vec![], ..self.given.clone() };
        let limits = self.limits(&self.bodies.iter().map(|b| b.pos).collect::<Vec<_>>());
        // (each round lets go of what is pushed too hard, and takes hold again of what no longer slips that way)
        for _ in 0..12 {
            let v = self.solve(want, &g);
            let mut done = true;
            for (k, s) in self.springs.iter().enumerate() {
                let Some([low, high]) = s.range.filter(|_| !g.held.iter().any(|x| x.0 == k)) else { continue };
                let gone = self.gone(s);
                let then = gone + self.pace_in(s, &v) * h;
                if then < low - 1e-4 || then > high + 1e-4 {
                    g.held.push((k, (then.clamp(low, high) - gone) / h));
                    done = false;
                }
            }
            for (k, (row, room)) in limits.iter().enumerate() {
                if !g.ends.iter().any(|x| x.0 == k) && room + shift::pace(row, |b| v[b]) * h < -1e-4 {
                    g.ends.push((k, if *room > 0.0 { -room / h } else { -room * PULL }));
                    done = false;
                }
            }
            for (k, j) in self.rubbing() {
                let w = v[j.b].1 - v[j.a].1;
                for (n, e) in self.lines(j).into_iter().enumerate() {
                    let turns = w.dot(e) * ARM;
                    match g.slips.get(&(k, n)) {
                        None if turns.abs() > NEWTON * j.rub * 1.001 => g.slips.insert((k, n), turns.signum()),
                        Some(way) if turns * way <= 0.0 => g.slips.remove(&(k, n)),
                        _ => continue,
                    };
                    done = false;
                }
            }
            for n in 0..g.touch.len() {
                let into = self.into(&g.touch[n].0, &v);
                if if g.touch[n].1 { into > 1e-3 } else { into < -1e-3 } {
                    g.touch[n].1 = !g.touch[n].1;
                    done = false;
                }
            }
            if let Some((p, to)) = self.pull.as_ref().map(|p| (p, self.pulled(p))) {
                let r = self.bodies[p.body].rot * p.at;
                let now = v[p.body].0 + v[p.body].1.cross(r);
                let hand = HAND.min(NEWTON * PULLS / (to - now).length().max(1e-9));
                done &= (hand - g.hand).abs() < 0.02 * g.hand;
                g.hand = hand;
            }
            if done {
                return (v, g);
            }
        }
        (self.solve(want, &g), g)
    }

    /// Pins with friction hold a frame together, but not what a spring is there to move: its own ends turn easily, and
    /// when that is not enough to let it give way, so does what the parts at its ends turn on.
    /// The pins that a motor turns do so easily too: it is far stronger than they are.
    fn loosen(&mut self) {
        let turned: Vec<usize> = {
            let rubs: Vec<f64> = self.joints.iter_mut().map(|j| std::mem::take(&mut j.rub)).collect();
            let mut turned = vec![];
            for k in 0..self.motors.len() {
                let want: Vec<f64> = (0..self.motors.len()).map(|m| if m == k { 1.0 } else { 0.0 }).collect();
                let v = self.settle(&want, 0.01).0;
                turned.extend((0..rubs.len()).filter(|&n| {
                    let j = &self.joints[n];
                    let w = v[j.b].1 - v[j.a].1;
                    rubs[n] > 0.0 && j.drive.is_none() && self.lines(j).into_iter().any(|e| w.dot(e).abs() > 0.02)
                }));
            }
            self.joints.iter_mut().zip(rubs).for_each(|(j, r)| j.rub = r);
            turned
        };
        turned.into_iter().for_each(|k| self.joints[k].rub = 0.0);
        let ends: Vec<[usize; 2]> = self.springs.iter().filter(|s| s.range.is_some()).map(|s| [self.joints[s.joint].a, self.joints[s.joint].b]).collect();
        let at = |m: &Mechanism, on: &[usize]| -> Vec<usize> { m.rubbing().filter(|(_, j)| on.contains(&j.a) || on.contains(&j.b)).map(|x| x.0).collect() };
        for e in &ends {
            at(self, e).into_iter().for_each(|k| self.joints[k].rub = EASY);
        }
        for (n, e) in ends.iter().enumerate() {
            if self.gives(n) {
                continue;
            }
            let on: Vec<usize> = self.joints.iter().filter(|j| !j.slides && (e.contains(&j.a) || e.contains(&j.b))).flat_map(|j| [j.a, j.b]).filter(|b| *b > 0 && !e.contains(b)).collect();
            let pins: Vec<(usize, f64)> = at(self, &on).into_iter().map(|k| (k, self.joints[k].rub)).collect();
            let one = pins.iter().find(|(k, rub)| {
                self.joints[*k].rub = EASY;
                let gives = self.gives(n);
                self.joints[*k].rub = if gives { EASY } else { *rub };
                gives
            });
            if one.is_none() {
                pins.iter().for_each(|x| self.joints[x.0].rub = EASY);
                if !self.gives(n) {
                    pins.iter().for_each(|x| self.joints[x.0].rub = x.1);
                }
            }
        }
    }

    /// Whether the `n`th spring can move at all when it is pushed and only what turns easily turns.
    fn gives(&self, n: usize) -> bool {
        let Some((k, s)) = self.springs.iter().enumerate().filter(|x| x.1.range.is_some()).nth(n) else { return false };
        let easy = self.rubbing().filter(|(_, j)| j.rub <= EASY).flat_map(|(k, _)| (0..3).map(move |e| ((k, e), 0.0))).collect();
        let v = self.solve(&vec![0.0; self.motors.len()], &Given { slips: easy, push: Some((k, NEWTON * 10.0)), ..Given::default() });
        self.pace_in(s, &v).abs() * if s.turns { ARM } else { 1.0 } > 1.0
    }

    /// How fast two bodies that touch go into each other.
    fn into(&self, t: &Touch, v: &[(DVec3, DVec3)]) -> f64 {
        let at = |k: usize| v[t.body[k]].0 + v[t.body[k]].1.cross(self.bodies[t.body[k]].rot * t.at[k]);
        (at(0) - at(1)).dot(t.way)
    }

    /// The motion for the next `h` seconds with nothing going into another part: what touches stops there, and the
    /// rest goes on.
    fn touching(&mut self, w: &Obstacles, want: &[f64], h: f64) -> (Vec<(DVec3, DVec3)>, f64) {
        self.given.touch.retain(|t| !t.1);
        for _ in 0..8 {
            let (v, given) = self.settle(want, h);
            self.given = given;
            let step = self.stride(&v, h, true);
            let Some(m) = w.meeting(&self.moved(&v, step)) else { return (v, step) };
            let own = |b: usize| self.bodies[b].rot.inverse() * (m.at.as_dvec3() - self.bodies[b].pos);
            let mut t = Touch { parts: m.parts, body: m.body, at: m.body.map(own), way: DVec3::ZERO };
            let speed = |k: usize| v[t.body[k]].0 + v[t.body[k]].1.cross(self.bodies[t.body[k]].rot * t.at[k]);
            t.way = (speed(0) - speed(1)).normalize_or_zero();
            if t.way == DVec3::ZERO {
                break;
            }
            // (two that touch in one more place, or slide round a corner)
            if self.given.touch.iter().filter(|x| x.0.parts == t.parts).count() > 2 {
                let first = self.given.touch.iter().position(|x| x.0.parts == t.parts).unwrap();
                self.given.touch.remove(first);
            }
            self.given.touch.push((t, false));
        }
        let (v, given) = self.settle(want, h);
        self.given = given;
        let step = self.stride(&v, h, true);
        let step = if w.hit(&self.moved(&v, step)).is_some() { self.room(w, &v, step) } else { step };
        (v, step)
    }

    /// The joints with friction. (It only counts in a model with springs: in others nothing pushes.)
    fn rubbing(&self) -> impl Iterator<Item = (usize, &Joint)> {
        self.joints.iter().enumerate().filter(|(_, j)| j.rub > 0.0 && j.drive.is_none() && self.sprung())
    }

    /// The lines a joint turns about.
    fn lines(&self, j: &Joint) -> Vec<DVec3> {
        if j.ball { DVec3::AXES.to_vec() } else { vec![self.bodies[j.a].rot * j.axis[0]] }
    }

    /// Where a hand pulls: as fast as the mouse, but not in a jump.
    fn pulled(&self, p: &Pull) -> DVec3 {
        let b = &self.bodies[p.body];
        ((p.to - b.pos - b.rot * p.at) * 20.0).clamp_length_max(1000.0)
    }

    /// How fast a joint inside a part goes at these speeds of the bodies.
    fn pace_in(&self, s: &Spring, v: &[(DVec3, DVec3)]) -> f64 {
        let j = &self.joints[s.joint];
        let (a, b) = (&self.bodies[j.a], &self.bodies[j.b]);
        let n = a.rot * j.axis[0];
        if s.turns {
            return (v[j.b].1 - v[j.a].1).dot(n);
        }
        let at = b.pos + b.rot * j.at[1];
        (v[j.b].0 + v[j.b].1.cross(at - b.pos) - v[j.a].0 - v[j.a].1.cross(at - a.pos)).dot(n)
    }

    fn go_on(&mut self, dt: f64, run: bool) {
        let mut left = dt.clamp(0.0, 0.25);
        let walls = self.walls.clone().filter(|_| self.restrict);
        // What a motor has run into may be gone when something else has moved.
        if !self.rested {
            self.motors.iter_mut().for_each(|m| m.against = None);
        }
        (self.rested, self.still) = (true, true);
        for _ in 0..200 {
            if left <= 1e-6 {
                return;
            }
            let mut want: Vec<f64> = self.motors.iter().map(|m| if run { m.wanted() } else { 0.0 }).collect();
            // A servo doesn't go past its last angle.
            for (m, w) in self.motors.iter().zip(&mut want).filter(|x| x.0.servo) {
                let (low, high) = m.allowed();
                let room = |end: f64| ((end - m.built).to_radians() - m.angle) / left;
                *w = w.clamp(room(low).min(0.0), room(high).max(0.0));
            }
            for (m, w) in self.motors.iter_mut().zip(&mut want).filter(|x| x.0.against.is_some()) {
                if *w * m.pushed > 0.0 { *w = 0.0 } else { m.against = None }
            }
            let (mut v, mut given) = self.settle(&want, left);
            // A motor that its parts hold doesn't go on pushing at them.
            let now: Vec<Option<f64>> = (0..self.motors.len()).map(|k| self.speed_of(k, &v)).collect();
            for (k, m) in self.motors.iter_mut().enumerate() {
                if let Some(now) = now[k].filter(|_| want[k].abs() > 1e-3) {
                    m.stalled = now.abs() < 0.5 * want[k].abs();
                }
            }
            if self.motors.iter().zip(&mut want).filter(|(m, w)| run && m.stalled && **w != 0.0).map(|(_, w)| *w = 0.0).count() > 0 {
                (v, given) = self.settle(&want, left);
            }
            self.given = given;
            let mut h = self.stride(&v, left, walls.is_some());
            if let Some(w) = walls.as_ref().filter(|_| self.sprung()) {
                // (a motor that runs into something is told so, below)
                let rest = vec![0.0; want.len()];
                let alone = want.iter().all(|x| x.abs() < 1e-3) || w.hit(&self.moved(&v, h)).is_some() && w.hit(&self.moved(&self.settle(&rest, left).0, h)).is_some();
                if alone || !self.given.touch.is_empty() {
                    (v, h) = self.touching(w, &want, left);
                    if h < 1e-5 {
                        return;
                    }
                }
            }
            if let Some(w) = &walls
                && let Some((_, other)) = w.hit(&self.moved(&v, h))
            {
                // The one motor without which there is room stops, or all when it takes more than one.
                let running: Vec<usize> = (0..want.len()).filter(|k| want[*k].abs() > 1e-3).collect();
                let frees = |k: &&usize| {
                    let without: Vec<f64> = want.iter().enumerate().map(|(j, x)| if j == **k { 0.0 } else { *x }).collect();
                    w.hit(&self.moved(&self.settle(&without, left).0, h)).is_none()
                };
                let one = running.iter().find(frees).filter(|_| running.len() > 1).copied();
                h = if running.is_empty() { h } else { self.room(w, &v, h) };
                for k in one.map_or(running, |k| vec![k]) {
                    (self.motors[k].against, self.motors[k].pushed) = (Some(other), want[k]);
                }
            }
            self.go(&v, h);
            self.rested &= v.iter().all(|b| (b.0.length() + b.1.length()) * h < 1e-6);
            self.still &= v.iter().all(|b| b.0.length() + b.1.length() * ARM < 0.05);
            for k in 0..self.motors.len() {
                let now = self.speed_of(k, &v).unwrap_or(0.0);
                let m = &mut self.motors[k];
                m.angle += now * h;
                if run && !m.stalled {
                    m.swing += m.pace() * h;
                }
            }
            left -= h;
            if run {
                self.run_trains(h, &v);
            }
        }
    }

    /// The engines go as fast as what they drive; one that drives nothing turns slowly, to be looked at.
    fn run_trains(&mut self, h: f64, v: &[(DVec3, DVec3)]) {
        for k in 0..self.trains.len() {
            let on = self.trains[k].motor;
            let by = on.map_or(TAU * h, |m| self.speed_of(m, v).unwrap_or(0.0) * h);
            let r = &mut self.trains[k].runs;
            let pedal = on.map_or(0.5 - 0.5 * (r.angle / 6.0).cos(), |m| self.motors[m].speed.abs() / 100.0);
            r.follow(by, pedal);
            self.rested &= by.abs() < 1e-9;
            self.still &= by.abs() < 1e-9;
        }
        self.show_turned();
    }

    /// How fast motor `k` turns what is on it, at these speeds of the bodies (None: nothing is).
    fn speed_of(&self, k: usize, v: &[(DVec3, DVec3)]) -> Option<f64> {
        let on: Vec<f64> = self.joints.iter().filter(|j| j.drive == Some(k)).map(|j| (v[j.b].1 - v[j.a].1).dot(self.bodies[j.a].rot * j.axis[0])).collect();
        (!on.is_empty()).then(|| on.iter().sum::<f64>() / on.len() as f64)
    }

    /// How each body turns in `h` seconds that goes at such speeds: with the one it is joined to, and then in their joint.
    /// (Both at once would tip an axle that spins in a car that turns.)
    fn turned_by(&self, v: &[(DVec3, DVec3)], h: f64) -> Vec<DQuat> {
        let mut out: Vec<Option<DQuat>> = vec![None; self.bodies.len()];
        let mut next = Vec::new();
        for first in 0..out.len() {
            if out[first].is_none() {
                out[first] = Some(DQuat::from_scaled_axis(v[first].1 * h));
                next.push(first);
            }
            while let Some(b) = next.pop() {
                for j in &self.joints {
                    let other = if j.a == b { j.b } else if j.b == b { j.a } else { continue };
                    if out[other].is_none() {
                        out[other] = Some(out[b].unwrap() * DQuat::from_scaled_axis((v[other].1 - v[b].1) * h));
                        next.push(other);
                    }
                }
            }
        }
        out.into_iter().flatten().collect()
    }

    /// Where the middles of the bodies' weights go in a step with those speeds, turned like that (see `turned_by`). What
    /// sits on something that turns goes round with it: straight on it would leave its hole a little in every step.
    fn gone_round(&self, v: &[(DVec3, DVec3)], turns: &[DQuat], mid: &[DVec3], h: f64) -> Vec<DVec3> {
        let mut out: Vec<Option<DVec3>> = vec![None; self.bodies.len()];
        let mut next = Vec::new();
        for first in 0..out.len() {
            if out[first].is_none() {
                out[first] = Some(mid[first] + v[first].0 * h);
                next.push(first);
            }
            while let Some(b) = next.pop() {
                for j in &self.joints {
                    let (other, at) = if j.a == b { (j.b, j.at[1]) } else if j.b == b { (j.a, j.at[0]) } else { continue };
                    if out[other].is_some() {
                        continue;
                    }
                    // Where they are joined: it goes along with the one, and past it as fast as the two differ there.
                    let p = self.bodies[other].pos + self.bodies[other].rot * at;
                    let [x, y] = [b, other].map(|k| p - mid[k]);
                    let past = v[other].0 + v[other].1.cross(y) - v[b].0 - v[b].1.cross(x);
                    out[other] = Some(out[b].unwrap() + turns[b] * x + past * h - turns[other] * y);
                    next.push(other);
                }
            }
        }
        out.into_iter().flatten().collect()
    }

    /// What a chain asks of the bodies of its gears: that all turn as fast as it goes, as seen from its frame.
    fn pulls_on(&self, b: &Belt) -> Vec<[(usize, DVec3, DVec3); 3]> {
        let n = self.bodies[b.frame].rot * b.axis();
        let Some(&(first, per)) = b.gears.first() else { return vec![] };
        let other = b.gears[1..].iter().filter(|g| **g != (first, per));
        other.map(|&(g, by)| [(first, DVec3::ZERO, n * per), (g, DVec3::ZERO, -n * by), (b.frame, DVec3::ZERO, -n * (per - by))]).collect()
    }

    /// What two rings that mesh ask of their bodies (`rims`). `mid`: the point of each body whose speed counts.
    fn teeth(&self, m: &Mesh, mid: &[DVec3]) -> Option<[(usize, DVec3, DVec3); 2]> {
        let r = [0, 1].map(|k| {
            let b = m.body[k];
            let turn = |p: Vec3| self.bodies[b].rot * p.as_dvec3();
            (self.bodies[b].pos + turn(m.ring[k].at) - mid[b], turn(m.ring[k].axis), m.ring[k].radius as f64)
        });
        rims([m.ring[0].kind, m.ring[1].kind], r, m.body.map(|b| mid[b])).map(|[a, b]| [(m.body[0], a.0, a.1), (m.body[1], b.0, b.1)])
    }

    /// The motion (each body's speed and turning) that comes nearest to what the motors want while every
    /// joint stays together: weighted least squares, the joints far heavier than the motors.
    /// `given`: what doesn't hold.
    fn solve(&self, want: &[f64], given: &Given) -> Vec<(DVec3, DVec3)> {
        /// What only pushes, however fast it goes, weighs next to nothing as a wish.
        const LIGHT: f64 = 1e-9;
        let n = self.moving() * 6;
        let (mut a, mut y) = (vec![0.0f64; n * n], vec![0.0f64; n]);
        // One wish: how it changes with the speed and the turning of each of two bodies, what it should be
        // and how much it weighs.
        let mut add = |parts: &[(usize, DVec3, DVec3)], want: f64, weight: f64| {
            let mut row = [(0usize, 0.0f64); 18];
            let mut len = 0;
            for &(b, v, w) in parts {
                if b > 0 {
                    for (k, x) in v.to_array().into_iter().chain((w / ARM).to_array()).enumerate() {
                        row[len] = ((b - 1) * 6 + k, x);
                        len += 1;
                    }
                }
            }
            for &(i, x) in &row[..len] {
                y[i] += weight * x * want;
                for &(j, z) in &row[..len] {
                    a[i * n + j] += weight * x * z;
                }
            }
        };
        let place = |b: usize, p: DVec3| self.bodies[b].rot * p;
        for j in &self.joints {
            let (ra, rb) = (place(j.a, j.at[0]), place(j.b, j.at[1]));
            let gap = self.bodies[j.a].pos + ra - self.bodies[j.b].pos - rb;
            let (na, nb) = (place(j.a, j.axis[0]), place(j.b, j.axis[1]));
            let (u, v) = na.any_orthonormal_pair();
            // (what slides keeps to the line only)
            let to = gap - na * gap.dot(na);
            for e in if j.slides { vec![u, v] } else { vec![u, v, na] } {
                add(&[(j.a, e, (ra - gap + to).cross(e)), (j.b, -e, -rb.cross(e))], -PULL * gap.dot(e), 1.0);
            }
            if j.bends {
                let half = (na + nb).normalize_or(na) * ARM;
                let off = j.lags(self.bodies[j.a].rot, self.bodies[j.b].rot);
                add(&[(j.b, DVec3::ZERO, half), (j.a, DVec3::ZERO, -half)], -PULL * ARM * off, 1.0);
            }
            if j.ball {
                continue;
            }
            for e in [u, v] {
                add(&[(j.a, DVec3::ZERO, e * ARM), (j.b, DVec3::ZERO, -e * ARM)], PULL * ARM * na.cross(nb).dot(e), 1.0);
            }
            if j.splined {
                let off = turned_about(self.bodies[j.a].rot, self.bodies[j.b].rot, j.axis[0]);
                add(&[(j.b, DVec3::ZERO, na * ARM), (j.a, DVec3::ZERO, -na * ARM)], -PULL * ARM * off, 1.0);
                continue;
            }
            // What nothing turns sticks a little, as real pins do: a motor hung on one doesn't swing about it.
            // A motor that is off gives way like one, and a hand is stronger than any motor.
            let (speed, weight) = j.drive.filter(|m| self.motors[*m].runs()).map_or((0.0, if j.runs { 1e-13 } else { 1e-9 }), |m| {
                // Against springs a slow motor is as strong as a fast one, and one at rest holds what is on it.
                let slow = (std::f64::consts::PI / want[m].abs()).clamp(1.0, 100.0);
                (want[m] * ARM, if self.motors[m].by_hand { 1e-2 } else if self.sprung() { 1e-3 * slow } else { 1e-4 })
            });
            add(&[(j.b, DVec3::ZERO, na * ARM), (j.a, DVec3::ZERO, -na * ARM)], speed, weight);
        }
        for (k, j) in self.rubbing() {
            for (n, e) in self.lines(j).into_iter().enumerate() {
                let row = [(j.b, DVec3::ZERO, e * ARM), (j.a, DVec3::ZERO, -e * ARM)];
                match given.slips.get(&(k, n)) {
                    Some(way) => add(&row, -way * NEWTON * j.rub / LIGHT, LIGHT),
                    None => add(&row, 0.0, 1.0),
                }
            }
        }
        for (k, s) in self.springs.iter().enumerate() {
            let j = &self.joints[s.joint];
            let (n, rb) = (place(j.a, j.axis[0]), place(j.b, j.at[1]));
            let ra = self.bodies[j.b].pos + rb - self.bodies[j.a].pos;
            let (row, arm) = match s.turns {
                true => ([(j.b, DVec3::ZERO, n * ARM), (j.a, DVec3::ZERO, -n * ARM)], ARM),
                false => ([(j.b, n, rb.cross(n)), (j.a, -n, -ra.cross(n))], 1.0),
            };
            if let Some(x) = given.held.iter().find(|x| x.0 == k) {
                add(&row, x.1 * arm, 1.0);
            }
            if let Some((_, push)) = given.push.filter(|x| x.0 == k) {
                add(&row, push / LIGHT, LIGHT);
            }
            if s.stiff > 0.0 {
                add(&row, -SPRING * self.gone(s) * arm, s.stiff);
            }
            if s.slow > 0.0 {
                add(&row, 0.0, s.slow);
            }
        }
        for (t, _) in given.touch.iter().filter(|t| !t.1) {
            let r = [0, 1].map(|k| place(t.body[k], t.at[k]).cross(t.way));
            add(&[(t.body[0], t.way, r[0]), (t.body[1], -t.way, -r[1])], 0.0, 1.0);
        }
        for d in &self.differentials {
            let n = place(d.body[0], d.axis) * ARM;
            add(&[(d.body[1], DVec3::ZERO, n), (d.body[2], DVec3::ZERO, n), (d.body[0], DVec3::ZERO, -n * 2.0)], 0.0, 1.0);
        }
        self.belts.iter().flat_map(|b| self.pulls_on(b)).for_each(|row| add(&row, 0.0, 1.0));
        if let Some(p) = &self.pull {
            let r = place(p.body, p.at);
            let to = self.pulled(p);
            for e in DVec3::AXES {
                add(&[(p.body, e, r.cross(e))], to.dot(e), given.hand);
            }
        }
        let middles: Vec<DVec3> = self.bodies.iter().map(|b| b.pos).collect();
        for m in &self.meshes {
            if let Some(rows) = self.teeth(m, &middles) {
                add(&rows, 0.0, 1.0);
            }
        }
        // A ring stays where it is until something pushes it, and goes no further than it can.
        self.shifters.iter().for_each(|s| add(&self.slides(s, &middles), 0.0, 1e-8));
        self.coupled().iter().for_each(|row| add(row, 0.0, 1.0));
        self.forked(&middles).iter().for_each(|(row, off)| add(row, -PULL * off, 1.0));
        if !given.ends.is_empty() {
            let limits = self.limits(&middles);
            given.ends.iter().for_each(|(k, rate)| add(&limits[*k].0, *rate, 1.0));
        }
        // The floor presses on the wheels, on all alike.
        for (b, p) in &self.wheels {
            let force = DVec3::NEG_Y * (NEWTON * self.weight / 102.0 / self.wheels.len() as f64);
            let turn = place(*b, *p).cross(force) / ARM;
            for (k, x) in force.to_array().into_iter().chain(turn.to_array()).enumerate() {
                y[(b - 1) * 6 + k] += x;
            }
        }
        // What nothing holds stays where it is.
        for k in 0..n {
            // (with springs about, what they push gives way slowly)
            a[k * n + k] += if k % 6 < 3 && self.sprung() { 1e-6 } else { 1e-10 };
        }
        solve_in_place(&mut a, &mut y, n);
        let at = |k: usize| DVec3::from_slice(&y[k..]);
        std::iter::once((DVec3::ZERO, DVec3::ZERO)).chain((0..self.moving()).map(|b| (at(b * 6), at(b * 6 + 3) / ARM))).collect()
    }
}

impl Motor {
    fn new(part: usize, servo: bool, dial: Option<[f32; 3]>) -> Motor {
        let built = dial.map_or(0.0, |d| d[2] as f64);
        let dial = dial.map(|d| (d[0] as f64, d[1] as f64));
        Motor { part, servo, by_hand: false, wheel: None, strong: None, petrol: false, on: true, dead: false, speed: if servo { 20.0 } else { 30.0 }, from: built - 45.0, to: built + 45.0, built, dial, free: None, gears: vec![], angle: 0.0, stalled: false, against: None, pushed: 0.0, kept: false, swing: 0.0 }
    }

    /// What tells it from others of its part, in words.
    pub fn which(&self) -> Option<&'static str> {
        use crate::i18n::t;
        match self.wheel {
            Some(Side::Left) => Some(t("left wheel")),
            Some(Side::Right) => Some(t("right wheel")),
            None => self.by_hand.then(|| t("by hand")),
        }
    }

    /// The angles a servo knows.
    pub fn knows(&self) -> (f64, f64) {
        self.dial.unwrap_or((-360.0, 360.0))
    }

    /// The angles between which nothing is in its way, once that is worked out.
    pub fn clear(&self) -> Option<(f64, f64)> {
        let (from, to) = self.knows();
        self.free.map(|f| (from.max(self.built + f.from), to.min(self.built + f.to)))
    }

    /// The angles a servo goes to: where it stops at other parts only as far as nothing is in its way.
    fn allowed(&self) -> (f64, f64) {
        self.clear().filter(|_| self.kept).unwrap_or(self.knows())
    }

    pub fn runs(&self) -> bool {
        self.on && !self.dead
    }

    /// How fast a servo goes through its to and fro (radians a second), so that it is at its speed in the middle.
    fn pace(&self) -> f64 {
        if self.runs() { self.speed * TAU / 60.0 / self.between().1.max(0.02) } else { 0.0 }
    }

    /// The middle of a servo's way and how far it goes to either side of it (radians).
    fn between(&self) -> (f64, f64) {
        let (low, high) = self.allowed();
        let [from, to] = [self.from, self.to].map(|a| a.max(low).min(high) - self.built);
        ((from + to).to_radians() / 2.0, (to - from).to_radians().abs() / 2.0)
    }

    /// How fast it would turn now (radians a second).
    fn wanted(&self) -> f64 {
        match (self.runs(), self.servo) {
            (false, _) => 0.0,
            (true, false) => self.speed * TAU / 60.0,
            // Where it should be, and what it is behind.
            (true, true) => {
                let (middle, side) = self.between();
                // It starts as the model is built, or at the end nearest to that.
                let at = self.swing + (-middle / side.max(1e-6)).clamp(-1.0, 1.0).asin();
                let along = if side > 0.02 { self.speed * TAU / 60.0 * at.cos() } else { 0.0 };
                along + 8.0 * (middle + side * at.sin() - self.angle)
            }
        }
    }
}

/// What the Realistic switch does, in Movement and in Play.
pub const REALISTIC: &str = "Motors only run with a cable to a hub, a battery box or a board that has power, and a board only with its micro:bit or CLUE. Cables tear when they are pulled too far or hit hard. It is saved with your model.";

/// The Movement tool: how the model as it is now moves (`mech` None: nothing turns anything).
pub struct Motion {
    key: String,
    /// The parts the user turns.
    hands: Vec<usize>,
    pub mech: Option<Mechanism>,
    pub playing: bool,
    /// Whether the moving parts are drawn where they are now.
    drawn: bool,
    search: Option<Search>,
    /// Where the mouse took hold of a part.
    held: Option<Vec3>,
    /// In a realistic project: what is plugged into what, the cables that tore, and why each motor has no power.
    wires: Option<crate::wiring::Wiring>,
    torn: Vec<usize>,
    pub dead: Vec<Option<String>>,
}

impl Motion {
    /// Whether anything moves now.
    pub fn stirs(&self) -> bool {
        self.mech.as_ref().is_some_and(|m| self.playing || m.stirs())
    }
}

type Found = (usize, Free, Vec<(f64, Vec<usize>)>);

/// How far each motor can turn is worked out beside the program: with many parts it takes a while.
struct Search {
    /// The motor, how far it can turn, and where it changes gear.
    found: Arc<Mutex<Vec<Found>>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Search {
    fn start(mech: &Mechanism) -> Search {
        let (found, stop) = (Arc::<Mutex<Vec<Found>>>::default(), Arc::<AtomicBool>::default());
        let (mech, out, halt) = (mech.clone(), found.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            for k in (0..mech.motors.len()).filter(|k| mech.turns(*k)) {
                match mech.free(k, &|| halt.load(Ordering::Relaxed)) {
                    Some(f) => {
                        let gears = mech.stops(k).into_iter().map(|(a, g)| (mech.motors[k].built + a.to_degrees(), g)).collect();
                        out.lock().unwrap().push((k, f, gears));
                    }
                    None => return,
                }
            }
        });
        Search { found, stop, thread: Some(thread) }
    }

    /// Hands over what is found; whether there is more to come.
    fn tell(&mut self, motors: &mut [Motor]) -> bool {
        let done = self.thread.as_ref().is_none_or(|t| t.is_finished());
        for (k, f, gears) in self.found.lock().unwrap().drain(..) {
            (motors[k].free, motors[k].gears) = (Some(f), gears);
        }
        !done
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl crate::editor::Editor {
    /// How the model moves, worked out again after an edit.
    pub fn motion(&mut self) -> &mut Motion {
        let key = self.model_key();
        if self.tools.motion.as_ref().is_none_or(|m| m.key != key) {
            self.tools.motion = Some(Motion { key, hands: vec![], mech: None, playing: false, drawn: false, search: None, held: None, wires: None, torn: vec![], dead: vec![] });
            self.find_motion();
        }
        self.tools.motion.as_mut().unwrap()
    }

    /// Works out how the model moves, from the start; the motors keep what they were told.
    fn find_motion(&mut self) {
        let Some(m) = &mut self.tools.motion else { return };
        let before = m.mech.take();
        m.mech = Mechanism::new(&mut self.lib, &self.instances, &m.hands);
        m.mech.iter_mut().for_each(|x| x.set_restrict(self.tools.stop_at_parts));
        for x in m.mech.iter_mut().flat_map(|m| &mut m.motors) {
            if let Some(o) = before.iter().flat_map(|b| &b.motors).find(|o| (o.part, o.by_hand, o.wheel) == (x.part, x.by_hand, x.wheel)) {
                (x.on, x.servo, x.speed, x.from, x.to) = (o.on, o.servo, o.speed, o.from, o.to);
            }
        }
        m.search = m.mech.as_ref().map(Search::start);
        m.drawn = false;
        self.mesh_dirty = true;
        self.wire_motion();
    }

    /// Whether the model needs power to move, as a real one does.
    pub fn realistic(&self) -> bool {
        self.doc.drive(&self.sm()).real
    }

    /// Sets that, and writes it into the model.
    pub fn set_realistic(&mut self, real: bool) {
        let (sm, key, count) = (self.sm(), self.model_key(), self.doc.lines.len());
        let d = crate::play::keys::Drive { real, ..self.doc.drive(&sm) };
        if self.doc.drive(&sm) == d {
            return;
        }
        self.push_undo();
        self.doc.set_drive(&sm, &d);
        self.dirty = true;
        self.edits += 1;
        if self.doc.lines.len() != count {
            self.selection.clear();
            self.refresh();
        }
        let now = self.model_key();
        if let Some(m) = self.tools.motion.as_mut().filter(|m| m.key == key) {
            m.key = now;
            self.wire_motion();
        }
    }

    /// Finds out which motors have power.
    fn wire_motion(&mut self) {
        let real = self.realistic();
        let Some(m) = &mut self.tools.motion else { return };
        m.wires = (real && m.mech.is_some()).then(|| crate::wiring::Wiring::new(&mut self.lib, &self.instances, &m.torn));
        let mut called = |k: usize| crate::ldraw::shown_name(&self.instances[k].name, &self.lib.description(&self.instances[k].name));
        m.dead.clear();
        let driven: Vec<usize> = m.mech.iter().flat_map(|m| m.trains.iter().filter_map(|t| t.motor)).collect();
        for (k, x) in m.mech.iter_mut().flat_map(|m| &mut m.motors).enumerate() {
            let why = if x.petrol { (!driven.contains(&k)).then(|| crate::i18n::t(engine::ALONE).to_string()) } else { m.wires.as_ref().filter(|_| !x.by_hand).and_then(|w| w.why(x.part, &mut called)) };
            x.dead = why.is_some();
            m.dead.push(why);
        }
    }

    /// Everything back to how it is built, whole.
    pub fn reset_motion(&mut self) {
        let Some(m) = &mut self.tools.motion else { return };
        m.mech.iter_mut().for_each(|x| x.reset());
        (m.playing, m.drawn) = (false, false);
        if !std::mem::take(&mut m.torn).is_empty() {
            self.wire_motion();
        }
    }

    /// What part `k` is drawn as where nothing moves: itself, or what of it stands still in the Movement tool.
    pub fn drawn_still(&self, k: usize, i: &Instance) -> Vec<Instance> {
        let mech = self.tools.motion.as_ref().and_then(|m| m.mech.as_ref()).filter(|m| self.tools.tool == crate::tools::Tool::Motion && m.moves(k));
        mech.map_or_else(|| vec![i.clone()], |m| m.drawn_if(k, i, false))
    }

    /// Lets the model move on by `dt` seconds if it is playing. Returns its moving parts where they are now
    /// when they have to be drawn again.
    pub fn run_motion(&mut self, dt: f32) -> Option<Vec<Instance>> {
        let dirty = self.mesh_dirty;
        let restrict = self.tools.stop_at_parts;
        let m = self.motion();
        let stirs = m.stirs();
        if let Some(mech) = &mut m.mech {
            if mech.restrict != restrict {
                mech.set_restrict(restrict);
                m.drawn = false;
            }
            if m.search.as_mut().is_some_and(|s| !s.tell(&mut mech.motors)) {
                m.search = None;
            }
        }
        if let Some(mech) = m.mech.as_mut().filter(|_| stirs) {
            if m.playing { mech.step(dt as f64) } else { mech.give(dt as f64) }
            m.drawn = false;
            let off = m.wires.as_ref().map_or(vec![], |w| w.torn(|k, p| mech.placed(k, &Mat4::from_translation(p)).w_axis.truncate()));
            if !off.is_empty() {
                m.torn.extend(off);
                self.wire_motion();
                self.status = crate::i18n::t("A cable tore: it is too short for how far this moves. Back to start mends it.").to_string();
            }
        }
        let m = self.tools.motion.as_mut()?;
        if std::mem::replace(&mut m.drawn, true) && !dirty {
            return None;
        }
        let mech = self.tools.motion.as_ref()?.mech.as_ref();
        let at = |(k, i): (usize, &Instance)| mech.filter(|m| m.moves(k) && self.visible(i)).map(|m| m.drawn_if(k, i, true));
        Some(self.instances.iter().enumerate().filter_map(at).flatten().collect())
    }

    /// The part under the mouse where it has moved to, which of its pieces, and where on it.
    fn motion_pick(&mut self, p: egui::Pos2) -> Option<(usize, usize, Vec3)> {
        let (o, d) = self.ray_at(p);
        self.motion();
        let mech = self.tools.motion.as_ref().and_then(|m| m.mech.as_ref());
        let mut now: Vec<Instance> = Vec::new();
        let mut from: Vec<(usize, usize)> = Vec::new();
        for (k, i) in self.instances.iter().enumerate() {
            let own = mech.map_or(vec![i.clone()], |m| m.drawn(k, i));
            // (a coil goes along with what slides)
            let groups = mech.and_then(|m| m.inside.iter().find(|x| x.part == k)).map(|x| x.what.groups.iter().enumerate().flat_map(|(g, p)| vec![g; p.len()]).collect::<Vec<_>>());
            from.extend((0..own.len()).map(|n| (k, groups.as_ref().map_or(0, |g| g.get(n).copied().unwrap_or(1)))));
            now.extend(own);
        }
        let still = std::mem::replace(&mut self.instances, now);
        let hit = self.pick_instance(o, d);
        self.instances = still;
        hit.map(|(n, t)| (from[n].0, from[n].1, o + d * t))
    }

    /// Takes hold of what moves under the mouse.
    pub fn motion_grab(&mut self, p: egui::Pos2) {
        let hit = self.motion_pick(p);
        if let (Some((k, g, at)), Some(m)) = (hit, self.tools.motion.as_mut().and_then(|m| m.mech.as_mut())) {
            if m.grab(k, g, at) {
                self.tools.motion.as_mut().unwrap().held = Some(at);
            }
        }
    }

    /// Pulls it along with the mouse, in the plane it was taken hold of that faces the view.
    pub fn motion_pull(&mut self, p: egui::Pos2) {
        let (o, d) = self.ray_at(p);
        let n = self.ray_at(self.view_rect.center()).1;
        if let Some(m) = &mut self.tools.motion
            && let (Some(at), Some(mech)) = (m.held, m.mech.as_mut())
        {
            mech.pull(o + d * ((at - o).dot(n) / d.dot(n)));
        }
    }

    pub fn motion_let_go(&mut self) {
        if let Some(m) = &mut self.tools.motion {
            m.held = None;
            m.mech.iter_mut().for_each(|x| x.let_go());
        }
    }

    /// A click with the Movement tool: turns that part as if by hand, or lets go of it.
    pub fn motion_click(&mut self, p: egui::Pos2) {
        if let Some((k, _, _)) = self.motion_pick(p) {
            self.turn_by_hand(k);
        }
    }

    /// Turns part `k` as if by hand, or lets go of it.
    pub fn turn_by_hand(&mut self, k: usize) {
        let m = self.motion();
        let had = m.hands.len();
        let mech = m.mech.take();
        m.hands.retain(|h| *h != k && !mech.as_ref().is_some_and(|x| x.moves(k) && x.together(*h, k)));
        let let_go = m.hands.len() < had;
        if !let_go {
            m.hands.push(k);
        }
        m.mech = mech;
        self.find_motion();
        let m = self.tools.motion.as_mut().unwrap();
        if let_go || m.mech.iter().flat_map(|x| &x.motors).any(|x| x.by_hand && x.part == k) {
            m.playing |= !let_go;
            return;
        }
        m.hands.pop();
        self.find_motion();
        self.status = crate::i18n::t("That part is held fast: click one that can turn, such as a gear, a wheel or an axle.").into();
    }

    /// Whether it is still being worked out how far the motors can turn.
    pub fn motion_searching(&self) -> bool {
        self.tools.motion.as_ref().is_some_and(|m| m.search.is_some())
    }

    /// Waits until it is known how far each motor can turn (for what runs without a window).
    pub fn motion_found(&mut self) -> &mut Motion {
        let m = self.motion();
        if let (Some(mut s), Some(mech)) = (m.search.take(), &mut m.mech) {
            let _ = s.thread.take().map(|t| t.join());
            s.tell(&mut mech.motors);
        }
        m
    }

    /// The Movement tool's bar: play, back to the start, whether parts stop at others, and every motor's switch
    /// and speed.
    pub fn motion_controls(&mut self, ui: &mut egui::Ui) {
        use crate::i18n::t;
        self.motion();
        type Ways = [Option<usize>; 3];
        let ways = |m: &Motor| -> Ways { [m.free.and_then(|f| f.stops[0]), m.free.and_then(|f| f.stops[1]), m.against] };
        let motors: Vec<(usize, Option<&str>, Ways)> = self.tools.motion.iter().flat_map(|m| &m.mech).flat_map(|m| &m.motors).map(|m| (m.part, m.which(), ways(m))).collect();
        let mut called = |p: usize| crate::ldraw::shown_name(&self.instances[p].name, &self.lib.description(&self.instances[p].name));
        // What is in its way at either end, and what it has run into.
        let in_way: Vec<[Option<String>; 3]> = motors.iter().map(|m| m.2.map(|p| p.map(&mut called))).collect();
        let gears: Vec<Vec<(f64, String)>> = (self.tools.motion.iter().flat_map(|m| &m.mech).flat_map(|m| &m.motors))
            .map(|m| m.gears.iter().filter(|g| !g.1.is_empty()).map(|(at, g)| (*at, g.iter().map(|p| called(*p)).collect::<Vec<_>>().join(", "))).collect())
            .collect();
        let names: Vec<String> = motors
            .into_iter()
            .map(|(p, which, _)| {
                let name = called(p);
                which.map_or(name.clone(), |w| format!("{name} ({w})"))
            })
            .collect();
        let mut stop = self.tools.stop_at_parts;
        let (mut real, mut back) = (self.realistic(), false);
        let m = self.tools.motion.as_mut().unwrap();
        ui.horizontal_wrapped(|ui| {
            let Some(mech) = &mut m.mech else {
                ui.label(t("Click a gear, a wheel or an axle to turn it. A motor turns by itself what sits on its axle."));
                return;
            };
            // (with springs alone there is nothing to play)
            if !names.is_empty() && ui.button(if m.playing { t("Pause") } else { t("Play") }).clicked() {
                m.playing = !m.playing;
            }
            back = ui.button(t("Back to start")).clicked();
            ui.checkbox(&mut stop, t("Stop at other parts")).on_hover_text(t("On: what moves stops where another part is in its way. Off: moving parts go through others."));
            ui.checkbox(&mut real, t("Realistic")).on_hover_text(t(REALISTIC));
            if mech.on_wheels() {
                ui.separator();
                let mut grams = mech.weight;
                let slider = egui::Slider::new(&mut grams, 0.0..=1000.0).suffix(t(" g")).max_decimals(0).step_by(10.0).text(t("Weight on the wheels"));
                if ui.add(slider).on_hover_text(t("Presses the model down on its wheels, so that its springs give way.")).changed() {
                    mech.press(grams);
                }
            }
            let (busy, idle): (Vec<usize>, Vec<usize>) = (0..names.len()).partition(|k| mech.turns(*k) || mech.motors[*k].stalled || mech.motors[*k].against.is_some());
            if !idle.is_empty() {
                let mut who: Vec<(&str, usize)> = Vec::new();
                for k in &idle {
                    match who.iter_mut().find(|w| w.0 == names[*k]) {
                        Some(w) => w.1 += 1,
                        None => who.push((&names[*k], 1)),
                    }
                }
                let who: Vec<String> = who.into_iter().map(|(name, n)| if n > 1 { format!("{n} × {name}") } else { name.to_string() }).collect();
                ui.separator();
                let text = format!("{} {}", t("Motors with nothing on their shaft:"), who.join(", "));
                ui.label(egui::RichText::new(text).color(egui::Color32::from_rgb(240, 160, 60))).on_hover_text(t("Put an axle or a gear in it: then it can turn something, and is listed here with its switch."));
            }
            for k in busy {
                // Of several alike each gets its number.
                let alike = names.iter().filter(|n| **n == names[k]).count();
                let nth = names[..=k].iter().filter(|n| **n == names[k]).count();
                let x = &mut mech.motors[k];
                ui.separator();
                ui.checkbox(&mut x.on, if alike > 1 { format!("{} {nth}", names[k]) } else { names[k].clone() });
                ui.add_enabled_ui(x.on, |ui| {
                    ui.add(egui::DragValue::new(&mut x.speed).suffix(t(" turns/min")).range(-400.0..=400.0).speed(1.0).max_decimals(0)).on_hover_text(t("Below zero it turns the other way round"));
                    ui.toggle_value(&mut x.servo, t("To and fro")).on_hover_text(t("Turn to and fro instead of round and round"));
                    if x.servo {
                        let ((low, high), built) = (x.knows(), x.built);
                        for (angle, word) in [(&mut x.from, "from "), (&mut x.to, "to ")] {
                            ui.add(egui::DragValue::new(angle).prefix(t(word)).suffix("°").range(low..=high).speed(1.0).max_decimals(0))
                                .on_hover_text(format!("{} {built:.0}° {}", t("The angle it turns to:"), t("is how the model is built. Both the same: it stays there.")));
                        }
                        if let Some((least, most)) = x.clear() {
                            let round = (least, most) == (low, high) && x.free.is_some_and(|f| f.stops == [None; 2]);
                            let text = if round { t("free all the way round").to_string() } else { format!("{} {least:.0}° {} {most:.0}°", t("free from"), t("to")) };
                            // In orange when it is told to go further than that.
                            let beyond = x.from.min(x.to) < least || x.from.max(x.to) > most;
                            let text = if beyond { egui::RichText::new(text).color(egui::Color32::from_rgb(240, 160, 60)) } else { egui::RichText::new(text).weak() };
                            let mut hint = t("How far it can turn before another part is in its way, while the other motors stand still.").to_string();
                            for (end, part) in [least, most].iter().zip(&in_way[k]) {
                                if let Some(part) = part {
                                    hint += &format!("\n{end:.0}°: {part}");
                                }
                            }
                            ui.add(egui::Label::new(text).selectable(false)).on_hover_text(hint);
                        }
                        if !gears[k].is_empty() {
                            let at: Vec<String> = gears[k].iter().map(|g| format!("{:.0}°", g.0)).collect();
                            let mut hint = t("There a driving ring goes into a gear. In between it is out of gear.").to_string();
                            gears[k].iter().for_each(|(at, part)| hint += &format!("\n{at:.0}°: {part}"));
                            ui.add(egui::Label::new(egui::RichText::new(format!("{} {}", t("gears at"), at.join(", "))).weak()).selectable(false)).on_hover_text(hint);
                        }
                    }
                });
                if let Some(Some(why)) = m.dead.get(k) {
                    let why = if crate::wiring::wants_cable(why) { format!("{why}\n{}", t(crate::wiring::LAY)) } else { why.clone() };
                    ui.colored_label(egui::Color32::from_rgb(240, 160, 60), t("no power")).on_hover_text(why);
                }
                if x.stalled || x.against.is_some() {
                    let why = in_way[k][2].as_ref().map_or(t("The parts on it hold it fast").to_string(), |p| format!("{} {p}", t("In its way:")));
                    ui.colored_label(egui::Color32::from_rgb(240, 90, 70), t("blocked")).on_hover_text(why);
                }
            }
            ui.separator();
            ui.weak(match mech.sprung() {
                true => t("Click a gear or a wheel to turn it by hand. Drag a wheel to squeeze its spring."),
                false => t("Click a gear, a wheel or an axle to turn it by hand."),
            });
        });
        if back {
            self.reset_motion();
        }
        if real != self.realistic() {
            self.set_realistic(real);
        }
        if stop != self.tools.stop_at_parts {
            self.tools.stop_at_parts = stop;
            let mut s = crate::load_settings();
            s["stop_at_parts"] = serde_json::json!(stop);
            crate::save_settings(&s);
        }
    }
}

/// Solves `a` x = `y` for a symmetric positive `a` (n x n, row by row) by Cholesky's method; x replaces `y`.
fn solve_in_place(a: &mut [f64], y: &mut [f64], n: usize) {
    // Where each row begins. Nothing fills up before that, and in a big model most rows are short.
    let first: Vec<usize> = (0..n).map(|i| a[i * n..i * n + i].iter().position(|x| *x != 0.0).unwrap_or(i)).collect();
    let dot = |x: &[f64], z: &[f64]| x.iter().zip(z).map(|(x, z)| x * z).sum::<f64>();
    for i in 0..n {
        let (head, row) = a.split_at_mut(i * n);
        for j in first[i]..i {
            let (k, above) = (first[i].max(first[j]).min(j), &head[j * n..=j * n + j]);
            row[j] = (row[j] - dot(&row[k..j], &above[k..j])) / above[j];
        }
        row[i] = (row[i] - dot(&row[first[i]..i], &row[first[i]..i])).max(1e-12).sqrt();
        y[i] = (y[i] - dot(&row[first[i]..i], &y[first[i]..i])) / row[i];
    }
    for i in (0..n).rev() {
        let row = &a[i * n..=i * n + i];
        y[i] /= row[i];
        for k in first[i]..i {
            y[k] -= row[k] * y[i];
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn lib(parts: &[(&str, &str)]) -> Library {
        let mut l = Library::new(None);
        for (n, t) in parts {
            l.put_virtual(&format!("{n}.dat"), format!("0 {t}\n3 16 0 0 0 1 0 0 0 1 0\n").into_bytes());
        }
        l
    }

    /// Parts used below: an axle 80 long, plates and beams along x with round holes, and a motor with a stud
    /// that holds it to the frame.
    pub fn kit() -> Library {
        let hole = |x: i32| format!("0 !BC_CONN PinHole {x} 0 -10 0 0 1 0 20\n");
        let frame = format!("Frame\n3 16 0 0 -10 100 0 -10 0 40 10\n0 !BC_CONN AntiStud 0 0 10 0 0 1\n{}", [0, 20, 40, 80, 100].map(hole).concat());
        let rod = |l: i32| format!("Rod\n{}{}", hole(0), hole(l));
        let crank = format!("Crank\n0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20\n{}", hole(20));
        lib(&[
            ("frame", &frame),
            ("motor", "Test Motor\n0 !BC_CONN Stud 0 0 10 0 0 -1\n0 !BC_CONN AxleHole 0 0 10 0 0 1 0 20"),
            ("axle", "Axle\n0 !BC_CONN Axle 0 0 -40 0 0 1 0 80"),
            ("pin", "Pin\n0 !BC_CONN Pin 0 0 0 0 0 1 0 20\n0 !BC_CONN Pin 0 0 0 0 0 -1 0 20"),
            ("g8", "Technic Gear  8 Tooth\n0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20"),
            ("g24", "Technic Gear 24 Tooth\n0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20"),
            ("b12", "Technic Gear 12 Tooth Double Bevel\n0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20"),
            ("crank", &crank),
            ("rod80", &rod(80)),
            ("rod40", &rod(40)),
        ])
    }

    pub fn at(name: &str, x: f32, y: f32, z: f32, turn: f32) -> Instance {
        Instance { line: 0, step: 0, m: Mat4::from_translation(Vec3::new(x, y, z)) * Mat4::from_rotation_z(turn), color: 0, name: format!("{name}.dat"), glow: None, glue: None }
    }

    /// A motor turns a small gear, and a chain round it a big one, whose axle turns in the same frame.
    pub fn chained() -> (Library, Vec<Instance>) {
        let mut l = kit();
        let teeth = crate::chain::tests::parts();
        for (n, t) in teeth.custom {
            l.put_virtual(&n, t);
        }
        let mut i = vec![at("frame", 0.0, 0.0, 0.0, 0.0), at("motor", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, -10.0, 0.0), at("gear8", 0.0, 0.0, -20.0, 0.0), at("axle", 100.0, 0.0, -10.0, 0.0), at("gear24", 100.0, 0.0, -20.0, 0.0)];
        let (name, places) = chain::laid(&mut l, &[i[3].clone(), i[5].clone()], None).unwrap();
        let like = i[0].clone();
        i.extend(places.into_iter().map(|m| Instance { m, name: name.clone(), ..like.clone() }));
        (l, i)
    }

    #[test]
    fn each_hole_of_a_motor_has_its_own_numbers() {
        // The buggy motor turns the hole nearer to its middle faster. (Its lines are in part-extras.txt.)
        let hole = |x: i32| format!("0 !BC_CONN AxleHole {x} 0 10 0 0 1 0 20");
        let mut l = kit();
        l.put_virtual("42908.dat", format!("0 Test Motor\n3 16 0 0 0 1 0 0 0 1 0\n0 !BC_CONN Stud 20 0 10 0 0 -1\n{}\n{}\n", hole(0), hole(-40)).into_bytes());
        let axles = |of: &str| [at("frame", 0.0, 0.0, 0.0, 0.0), at(of, 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, 60.0, 0.0), at("axle", -40.0, 0.0, 60.0, 0.0)];
        let m = Mechanism::new(&mut l, &axles("42908"), &[]).unwrap();
        assert_eq!(m.motors.iter().map(|m| m.strong).collect::<Vec<_>>(), [Some([1730.0, 6.0].into()), Some([1250.0, 13.0].into())]);
        let m = Mechanism::new(&mut l, &axles("motor"), &[]).unwrap();
        assert_eq!(m.motors.iter().map(|m| m.strong).collect::<Vec<_>>(), [None], "one that says nothing of itself");
        // Stud.io's one Geekservo is the grey servo, and the red motor when it drives wheels.
        l.put_virtual("geekservo2.dat", b"0 Electric Servo Motor  5 x  3 x  3\n3 16 0 0 0 1 0 0 0 1 0\n0 !BC_CONN AxleHole 0 -30 0 0 -1 0 0 20\n".to_vec());
        l.put_virtual("rim.dat", b"0 Wheel Rim 20 x 30\n3 16 0 0 0 1 0 0 0 1 0\n0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20\n".to_vec());
        let up = Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let on = |n: &str, y: f32| Instance { m: Mat4::from_translation(Vec3::new(0.0, y, 0.0)) * up, ..at(n, 0.0, 0.0, 0.0, 0.0) };
        for (more, servo, own) in [(vec![], true, [71.0, 16.0]), (vec![on("rim", -100.0)], false, [160.0, 7.0])] {
            let i: Vec<Instance> = [at("geekservo2", 0.0, 0.0, 0.0, 0.0), on("axle", -70.0)].into_iter().chain(more).collect();
            let m = Mechanism::new(&mut l, &i, &[]).unwrap();
            assert_eq!(m.motors.iter().map(|m| (m.servo, m.strong.unwrap().of(m.servo))).collect::<Vec<_>>(), [(servo, own)]);
        }
    }

    #[test]
    fn a_chain_turns_the_other_gear_and_goes_round() {
        let (mut l, i) = chained();
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        assert_eq!((m.moving(), m.belts.len()), (2, 1), "only the two axles: {}", m.about(&mut l, &i));
        m.motors[0].speed = 60.0;
        run(&mut m, 0.5);
        assert!((m.motors[0].angle - 0.5 * TAU).abs() < 0.01 && !m.motors[0].stalled, "{}", m.motors[0].angle);
        assert!((turned(&m, &i, 5) - 60f32.to_radians()).abs() < 0.01, "a third as far, the same way: {}", turned(&m, &i, 5));
        // Half a turn of 8 teeth is two links on: each is where another one was, and all of them moved.
        let places: Vec<Vec3> = i[6..].iter().map(|x| x.m.w_axis.truncate()).collect();
        for k in 6..i.len() {
            let now = m.placed(k, &i[k].m).w_axis.truncate();
            let near = places.iter().map(|p| p.distance(now)).fold(f32::MAX, f32::min);
            assert!(near < 0.5 && now.distance(places[k - 6]) > 20.0, "link {k} is {near} from a place of a link");
        }
        // Back the same way: everything is as it was built.
        m.motors[0].speed = -60.0;
        run(&mut m, 0.5);
        assert!((6..i.len()).all(|k| m.placed(k, &i[k].m).w_axis.truncate().distance(places[k - 6]) < 0.2));
        // After many turns it is still on its gears.
        run(&mut m, 7.0);
        let gone = m.belts[0].gone.abs();
        assert!((gone - 7.0 * 64.0).abs() < 1.0, "{gone}");
        m.reset();
        assert!((6..i.len()).all(|k| m.placed(k, &i[k].m) == i[k].m));
    }

    #[test]
    fn an_open_chain_turns_nothing() {
        let (mut l, mut i) = chained();
        i.remove(12);
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        m.motors[0].speed = 60.0;
        run(&mut m, 0.25);
        assert!(m.belts.is_empty() && turned(&m, &i, 5).abs() < 1e-3);
    }

    /// How far part `k` has turned about z (radians), and where its point `p` is.
    fn turned(m: &Mechanism, i: &[Instance], k: usize) -> f32 {
        let d = m.placed(k, &i[k].m) * i[k].m.inverse();
        d.x_axis.y.atan2(d.x_axis.x)
    }

    pub fn run(m: &mut Mechanism, seconds: f64) {
        for _ in 0..(seconds * 60.0).round() as i32 {
            m.step(1.0 / 60.0);
        }
    }

    #[test]
    fn gears_pass_the_turn_on_by_their_teeth() {
        let mut l = kit();
        let i = [at("frame", 0.0, 0.0, 0.0, 0.0), at("motor", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, -10.0, 0.0), at("g8", 0.0, 0.0, -20.0, 0.0), at("axle", 40.0, 0.0, -10.0, 0.0), at("g24", 40.0, 0.0, -20.0, 0.0)];
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        assert_eq!((m.moving(), m.motors.len(), m.turns(0)), (2, 1, true));
        m.motors[0].speed = 60.0;
        run(&mut m, 0.75);
        assert!((m.motors[0].angle - 0.75 * TAU).abs() < 0.01 && !m.motors[0].stalled, "{}", m.motors[0].angle);
        assert!((turned(&m, &i, 5) + 90f32.to_radians()).abs() < 0.01, "the big gear turns a third as far the other way: {}", turned(&m, &i, 5));
        // Its axle goes along, the frame and the motor stay.
        assert!((turned(&m, &i, 4) - turned(&m, &i, 5)).abs() < 1e-4);
        assert!([0, 1].iter().all(|k| m.placed(*k, &i[*k].m) == i[*k].m));
        // Both stay on their places.
        assert!(m.placed(5, &i[5].m).w_axis.truncate().distance(Vec3::new(40.0, 0.0, -20.0)) < 0.01);
        m.reset();
        assert!(m.placed(5, &i[5].m).abs_diff_eq(i[5].m, 1e-5));
    }

    /// A frame with an arm that turns on it at 0, a wheel at its end 100 away, and a shock absorber (`shock`) from the
    /// arm 60 away up to the frame.
    fn sprung(shock: &str) -> (Library, Vec<Instance>) {
        let mut l = kit();
        let hole = |x: i32, y: i32| format!("0 !BC_CONN PinHole {x} {y} -10 0 0 1 0 20\n");
        let mut put = |n: &str, t: String| l.put_virtual(&format!("{n}.dat"), format!("0 {t}").into_bytes());
        put("tower", format!("Tower\n3 16 0 -200 -10 100 0 -10 0 20 10\n{}{}", hole(0, 0), hole(60, -110)));
        put("arm", format!("Arm\n3 16 0 -2 0 100 0 0 0 2 0\n{}{}{}", hole(0, 0), hole(60, 0), hole(100, 0)));
        put("wheel", format!("Wheel 11 x 8\n3 16 -20 -20 0 20 0 0 0 20 0\n{}", hole(0, 0)));
        put("lpin", "Pin Long\n0 !BC_CONN Pin 0 0 -40 0 0 1 0 80\n".into());
        put("4255", "~Cylinder\n3 16 0 -10 0 10 0 0 0 58 0\n".into());
        put("4254", "~Rod\n3 16 0 10 0 10 0 0 0 -80 0\n".into());
        put("70038", "~Spring\n3 16 0 0 0 8 22 0 0 44 0\n".into());
        put("22977", "~Spring\n3 16 0 0 0 8 22 0 0 44 0\n".into());
        // (the library has it that the rod is stuck in the cylinder)
        let rod = "0 !BC_CONN Axle 0 40 0 0 1 0 0 20\n0 !BC_CONN AxleHole 0 30 0 0 1 0 0 28\n";
        for (n, coil) in [("73129", "70038"), ("76537", "22977")] {
            put(n, format!("Technic Shock Absorber\n1 16 0 110 0 1 0 0 0 1 0 0 0 1 4254.dat\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 4255.dat\n1 8 0 56 0 1 0 0 0 1 0 0 0 1 {coil}.dat\n{}{}{rod}", hole(0, 0), hole(0, 110)));
        }
        let i = vec![
            at("tower", 0.0, 0.0, 0.0, 0.0),
            at("arm", 0.0, 0.0, -20.0, 0.0),
            at(shock, 60.0, -110.0, 20.0, 0.0),
            at("lpin", 0.0, 0.0, 0.0, 0.0),
            at("lpin", 60.0, 0.0, 0.0, 0.0),
            at("lpin", 60.0, -110.0, 0.0, 0.0),
            at("wheel", 100.0, 0.0, 0.0, 0.0),
            at("lpin", 100.0, 0.0, 0.0, 0.0),
        ];
        (l, i)
    }

    #[test]
    fn a_shock_absorber_squeezes_and_springs_back() {
        let (mut l, i) = sprung("73129");
        let mut m = Mechanism::new(&mut l, &i, &[]).expect("a spring moves without any motor");
        assert_eq!(m.moving(), 3, "the arm with its wheel, and the two halves of the shock absorber: {}", m.about(&mut l, &i));
        let end = |m: &Mechanism| m.placed(1, &i[1].m).transform_point3(Vec3::X * 100.0);
        assert!(m.sprung() && !m.stirs() && end(&m).distance(Vec3::new(100.0, 0.0, -20.0)) < 1e-3, "at first it stands as built");
        // Pulled up a little.
        assert!(m.grab(1, 0, end(&m)) && m.stirs());
        m.pull(Vec3::new(100.0, -20.0, -20.0));
        (0..60).for_each(|_| m.give(1.0 / 60.0));
        let (up, s) = (-end(&m).y, m.squeezes()[0]);
        assert!(up > 12.0 && up < 20.0 && s.part == 2 && (s.now - up as f64 * 0.6).abs() < 1.0 && (s.most - 20.0).abs() < 0.01, "{up} {s:?}");
        assert!(m.apart() < 0.05, "its joints stay together: {}", m.apart());
        // As far as it goes.
        m.pull(Vec3::new(100.0, -90.0, -20.0));
        (0..60).for_each(|_| m.give(1.0 / 60.0));
        assert!((m.squeezes()[0].now - 20.0).abs() < 0.05, "{:?}", m.squeezes());
        // Down it doesn't go: it is as long as it gets.
        m.pull(Vec3::new(100.0, 60.0, -20.0));
        (0..90).for_each(|_| m.give(1.0 / 60.0));
        assert!(m.squeezes()[0].now.abs() < 0.05, "{:?}", m.squeezes());
        m.pull(Vec3::new(100.0, -30.0, -20.0));
        (0..60).for_each(|_| m.give(1.0 / 60.0));
        m.let_go();
        (0..120).for_each(|_| m.give(1.0 / 60.0));
        assert!(end(&m).distance(Vec3::new(100.0, 0.0, -20.0)) < 0.1 && !m.stirs(), "let go it springs back and rests: {}", end(&m));
        // What stands still can't be pulled.
        assert!(!m.grab(0, 0, Vec3::ZERO));
    }

    #[test]
    fn a_part_under_an_old_number_stays_where_it_is() {
        let mut l = kit();
        l.put_virtual("2909.dat", b"0 Cylinder\n3 16 0 0 0 8 0 0 0 60 0\n".to_vec());
        l.put_virtual("2910.dat", b"0 Piston Rod\n3 16 0 0 0 4 0 0 0 -60 0\n".to_vec());
        l.put_virtual("new.dat", b"0 Shock Absorber\n1 16 0 50 0 1 0 0 0 1 0 0 0 1 2909.dat\n1 16 0 170 0 1 0 0 0 1 0 0 0 1 2910.dat\n".to_vec());
        l.put_virtual("between.dat", b"0 ~Moved to new\n1 16 0 0 7 1 0 0 0 1 0 0 0 1 new.dat\n".to_vec());
        l.put_virtual("old.dat", b"0 ~Moved to between\n1 16 -20 -50 0 1 0 0 0 1 0 0 0 1 between.dat\n".to_vec());
        let (old, new) = (jointed(&mut l, "old.dat").unwrap(), jointed(&mut l, "new.dat").unwrap());
        let by = Vec3::new(-20.0, -50.0, 7.0);
        let i = at("old", 0.0, 0.0, 0.0, 0.0);
        let drawn = |j: &Jointed| j.drawn(&i, &[Mat4::IDENTITY; 2], 0.0, &[]).iter().map(|p| p.m.w_axis.truncate()).collect::<Vec<_>>();
        for (a, b) in drawn(&old).iter().zip(drawn(&new)) {
            assert!(a.distance(b + by) < 1e-3, "{a} {b}");
        }
        assert!(old.within[0].at.distance(new.within[0].at + by) < 1e-3);
        // A gear that lies another way under its old number turns about its own line.
        l.put_virtual("oldgear.dat", b"0 ~Moved to g24\n1 16 0 5 0 0 0 1 0 1 0 -1 0 0 g24.dat\n".to_vec());
        let r = rings(&mut l, "oldgear.dat")[0];
        assert!(r.axis.dot(Vec3::X).abs() > 0.99 && r.at.distance(Vec3::Y * 5.0) < 1e-3, "{} {}", r.at, r.axis);
    }

    #[test]
    fn a_wheel_hub_on_arms_goes_up_and_down_beside_its_frame() {
        let (mut l, mut i) = sprung("73129");
        let hole = |x: i32, y: i32| format!("0 !BC_CONN PinHole {x} {y} -10 0 0 1 0 20\n");
        let mut put = |n: &str, t: String| l.put_virtual(&format!("{n}.dat"), format!("0 {t}").into_bytes());
        put("tower", format!("Tower\n3 16 0 -200 -10 100 0 -10 0 80 10\n{}{}{}", hole(0, 0), hole(60, -110), hole(0, 60)));
        put("arm", format!("Technic Suspension Arm  2 x  6\n3 16 0 -2 0 100 0 0 0 2 0\n{}{}{}", hole(0, 0), hole(60, 0), hole(100, 0)));
        // (bigger than the tower)
        put("hub", format!("Technic Steering Wheel Hub\n3 16 0 -50 -50 100 50 50 0 50 -50\n{}{}", hole(0, 0), hole(0, 60)));
        i.truncate(6);
        i.extend([at("arm", 0.0, 60.0, -20.0, 0.0), at("lpin", 0.0, 60.0, 0.0, 0.0), at("hub", 100.0, 0.0, 0.0, 0.0), at("lpin", 100.0, 0.0, 0.0, 0.0), at("lpin", 100.0, 60.0, 0.0, 0.0)]);
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        assert!(m.of[0] == 0 && m.of[8] > 0, "the tower stands still: {}", m.about(&mut l, &i));
        assert!(m.grab(8, 0, Vec3::X * 100.0));
        m.pull(Vec3::new(100.0, -20.0, 0.0));
        run(&mut m, 2.0);
        let up = -m.placed(8, &i[8].m).w_axis.y;
        assert!(up > 5.0 && m.squeezes()[0].now > 2.0 && m.of[1] != m.of[8] && m.of[6] != m.of[8] && m.apart() < 0.1, "{up} {}", m.about(&mut l, &i));
    }

    #[test]
    fn a_ball_a_little_beside_its_cup_is_in_it() {
        let mut l = lib(&[]);
        for (n, piece) in [("ball", "joint8ball"), ("cup", "joint8socket1")] {
            let g = crate::shapes::tests::part(n, &format!("1 16 0 0 0 1 0 0 0 1 0 0 0 1 {piece}.dat\n"), &[piece]);
            l.put_made(&format!("{n}.dat"), b"0 Part\n".to_vec(), g);
        }
        let mut joined = |off: f32| links(&mut l, &[at("cup", 0.0, 0.0, 0.0, 0.0), at("ball", 0.0, off, 0.0, 0.0)], &[], &[]).iter().any(|k| k.how == How::Ball);
        assert!(joined(0.0) && joined(1.8) && !joined(6.0));
    }

    #[test]
    fn a_shock_absorber_is_drawn_as_it_stands() {
        let (mut l, i) = sprung("73129");
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        m.grab(1, 0, Vec3::new(100.0, 0.0, -20.0));
        m.pull(Vec3::new(100.0, -60.0, -20.0));
        (0..90).for_each(|_| m.give(1.0 / 60.0));
        assert!(m.moves(2));
        let d = m.drawn(2, &i[2]);
        let at = |n: &str, p: Vec3| d.iter().find(|x| x.name.contains(n)).unwrap().m.transform_point3(p);
        // Its upper eye stays on its pin, the lower one goes with the arm, and the coil fills what is between.
        assert!(at("4255", Vec3::ZERO).distance(i[2].m.w_axis.truncate()) < 0.05);
        let eye = m.placed(1, &i[1].m).transform_point3(Vec3::new(60.0, 0.0, 40.0));
        assert!(at("4254", Vec3::ZERO).distance(eye) < 0.05, "{} {eye}", at("4254", Vec3::ZERO));
        let coil = at("70038", Vec3::ZERO).distance(at("70038", Vec3::Y * 44.0));
        assert!((coil - 24.0).abs() < 0.1, "44 long, squeezed by 20: {coil}");
        assert_eq!(d.iter().map(|x| x.color).collect::<Vec<_>>(), [0, 0, 8], "each piece keeps its colour");
        assert_eq!(m.drawn(1, &i[1]).len(), 1);
    }

    #[test]
    fn weight_squeezes_a_soft_spring_more_than_a_hard_one() {
        let under = |shock: &str, grams: f64| {
            let (mut l, i) = sprung(shock);
            let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
            assert!(m.on_wheels());
            m.press(grams);
            (0..180).for_each(|_| m.give(1.0 / 60.0));
            assert!(!m.stirs(), "it comes to rest");
            let now = m.squeezes()[0].now;
            m.press(0.0);
            assert!(m.stirs());
            (0..180).for_each(|_| m.give(1.0 / 60.0));
            assert!(m.squeezes()[0].now.abs() < 0.1, "without weight it stands as built again");
            now
        };
        let (soft, hard) = (under("73129", 150.0), under("76537", 150.0));
        // 5 newtons squeeze the one all the way (20), 12 the other. The arm makes 100/60 of what presses on the wheel.
        let want = 150.0 / 102.0 * 100.0 / 60.0;
        assert!((soft - want / 5.0 * 20.0).abs() < 0.7 && (hard - want / 12.0 * 20.0).abs() < 0.5, "{soft} {hard}");
        assert!((under("73129", 2000.0) - 20.0).abs() < 0.05, "no further than it goes");
    }

    #[test]
    fn a_motor_squeezes_a_spring() {
        let (mut l, mut i) = sprung("73129");
        l.put_virtual("crankarm.dat", b"0 Arm\n3 16 0 -2 0 100 0 0 0 2 0\n0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20\n0 !BC_CONN PinHole 60 0 -10 0 0 1 0 20\n".to_vec());
        l.put_virtual("tower.dat", b"0 Tower\n3 16 0 -200 -10 100 0 -10 0 20 10\n0 !BC_CONN AntiStud 0 0 10 0 0 1\n0 !BC_CONN PinHole 0 0 -10 0 0 1 0 20\n0 !BC_CONN PinHole 60 -110 -10 0 0 1 0 20\n".to_vec());
        i[1] = at("crankarm", 0.0, 0.0, -20.0, 0.0);
        i[3] = at("axle", 0.0, 0.0, -10.0, 0.0);
        i[6] = at("motor", 0.0, 0.0, 0.0, 0.0);
        i.pop();
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        assert!(m.turns(0), "{}", m.about(&mut l, &i));
        m.motors[0].speed = -10.0;
        run(&mut m, 0.2);
        assert!(m.squeezes()[0].now > 5.0 && !m.motors[0].stalled, "{:?} {}", m.squeezes(), m.about(&mut l, &i));
        run(&mut m, 2.0);
        assert!((m.squeezes()[0].now - 20.0).abs() < 0.1 && m.motors[0].stalled, "at the end of its way it holds the motor: {:?}", m.squeezes());
    }

    /// A motor's axle, a universal joint, and an axle on from it at `bend` in a bearing of the frame.
    fn bent(bend: f32) -> (Library, Vec<Instance>) {
        let mut l = kit();
        let mut put = |n: &str, t: &str| l.put_virtual(&format!("{n}.dat"), format!("0 {t}").into_bytes());
        put("62520", "Technic Universal Joint 3L End\n3 16 9 0 0 5 5 10 5 -5 30\n");
        put("62519", "Technic Universal Joint 3L Centre\n3 16 1 0 0 0 1 0 0 0 1\n");
        put("61903", "Technic Universal Joint 3L (Complete)\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 62520.dat\n1 16 0 0 0 0 -1 0 -1 0 0 0 0 -1 62520.dat\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 62519.dat\n0 !BC_CONN AxleHole 0 0 10 0 0 1 0 20\n0 !BC_CONN AxleHole 0 0 -10 0 0 -1 0 20\n");
        put("block", "Block\n3 16 -90 -90 -10 90 90 -10 0 0 10\n0 !BC_CONN AntiStud 0 0 10 0 0 1\n0 !BC_CONN PinHole 0 0 -10 0 0 1 0 20\n");
        put("bearing", "Bearing\n3 16 -9 -9 -10 9 9 -10 0 0 10\n0 !BC_CONN PinHole 0 0 -10 0 0 1 0 20\n");
        let glue = Some(Arc::new(vec![7u64]));
        let on = Mat4::from_translation(Vec3::new(0.0, 0.0, -60.0)) * Mat4::from_rotation_x(bend);
        let far = |z: f32| on * Mat4::from_translation(Vec3::new(0.0, 0.0, z));
        let i = vec![
            Instance { glue: glue.clone(), ..at("block", 0.0, 0.0, 0.0, 0.0) },
            at("motor", 0.0, 0.0, 0.0, 0.0),
            at("axle", 0.0, 0.0, -10.0, 0.0),
            at("61903", 0.0, 0.0, -60.0, 0.0),
            Instance { m: far(-50.0), ..at("axle", 0.0, 0.0, 0.0, 0.0) },
            Instance { m: far(-60.0), glue, ..at("bearing", 0.0, 0.0, 0.0, 0.0) },
        ];
        (l, i)
    }

    #[test]
    fn a_universal_joint_turns_round_a_corner() {
        // Built bent, from its pieces.
        let (mut l, mut i) = bent(30f32.to_radians());
        let end = |b: Mat4| b * Mat4::from_cols_array(&[0.0, -1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        let on = i[4].m * Mat4::from_translation(Vec3::new(0.0, 0.0, 50.0));
        l.put_virtual("62520.dat", b"0 Technic Universal Joint 3L End\n3 16 9 0 0 5 5 10 5 -5 30\n0 !BC_CONN AxleHole 0 0 10 0 0 1 0 20\n".to_vec());
        i[3] = at("62520", 0.0, 0.0, -60.0, 0.0);
        i.push(Instance { m: end(on), ..at("62520", 0.0, 0.0, 0.0, 0.0) });
        i.push(Instance { m: on, ..at("62519", 0.0, 0.0, 0.0, 0.0) });
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        assert_eq!(m.moving(), 3, "{}", m.about(&mut l, &i));
        m.motors[0].speed = 30.0;
        let angle = |m: &Mechanism, k: usize| (m.placed(k, &i[k].m) * i[k].m.inverse()).to_scale_rotation_translation().1.to_axis_angle().1.to_degrees();
        run(&mut m, 0.25);
        // At an eighth of a turn it runs ahead or behind by what the bend says, at a quarter it is level again.
        let (a, b) = (angle(&m, 2), angle(&m, 4));
        assert!((a - 45.0).abs() < 0.5 && ((b.to_radians().tan() / 30f32.to_radians().cos()).atan().to_degrees() - a).abs().min(((b.to_radians().tan() * 30f32.to_radians().cos()).atan().to_degrees() - a).abs()) < 0.7 && (a - b).abs() > 3.0, "{a} {b}");
        run(&mut m, 0.25);
        assert!((angle(&m, 2) - 90.0).abs() < 0.5 && (angle(&m, 4) - 90.0).abs() < 0.7, "{} {}", angle(&m, 2), angle(&m, 4));
        // As one part, straight.
        let (mut l, i) = bent(0.0);
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        assert_eq!(m.moving(), 3, "{}", m.about(&mut l, &i));
        m.motors[0].speed = 30.0;
        run(&mut m, 0.5);
        let angle = |m: &Mechanism, k: usize| (m.placed(k, &i[k].m) * i[k].m.inverse()).to_scale_rotation_translation().1.to_axis_angle().1.to_degrees();
        assert!((angle(&m, 2) - 90.0).abs() < 0.5 && (angle(&m, 4) - 90.0).abs() < 0.5, "{} {}", angle(&m, 2), angle(&m, 4));
        assert!(m.apart() < 0.05);
        assert_eq!(m.drawn(3, &i[3]).len(), 3);
    }

    /// A wheel's hub, its bearing and its driver, with the joints that they have without Stud.io.
    pub fn hub_parts(l: &mut Library) {
        let mut put = |n: &str, t: &str| {
            let (name, text) = (format!("{n}.dat"), format!("0 {t}").into_bytes());
            l.put_virtual(&name, text.clone());
            let mut g = (*l.part(&name)).clone();
            for c in crate::shapes::of_part(&name, Mat4::IDENTITY) {
                if !g.conns.iter().any(|k| k.kind == c.kind) {
                    g.conns.push(c);
                }
            }
            l.put_made(&name, text, Arc::new(g));
        };
        put("32494", "Technic Wheel Spindle Axle Driver\n3 16 -9 -9 0 9 9 0 0 0 50\n0 !BC_CONN AxleHole 0 0 20 0 0 1 0 30\n");
        put("92909", "Technic Steering Wheel Hub for Portal Axle\n3 16 -28 -28 0 28 28 0 0 0 36\n0 !BC_CONN AxleHole 0 0 5 0 0 1 0 10\n");
        put("11949", "Technic Steering Wheel Bearing\n3 16 -28 -28 -30 28 28 -30 0 0 2\n");
    }

    /// A motor's axle in the driver of a wheel's hub, which turns in a bearing of the frame at `bend`.
    pub fn portal(bend: f32) -> (Library, Vec<Instance>) {
        let mut l = kit();
        hub_parts(&mut l);
        let mut put = |n: &str, t: &str| l.put_virtual(&format!("{n}.dat"), format!("0 {t}").into_bytes());
        put("block", "Block\n3 16 -90 -90 -10 90 90 -10 0 0 10\n0 !BC_CONN AntiStud 0 0 10 0 0 1\n0 !BC_CONN PinHole 0 0 -10 0 0 1 0 20\n");
        let glue = Some(Arc::new(vec![7u64]));
        let on = Mat4::from_translation(Vec3::new(0.0, 0.0, -60.0)) * Mat4::from_rotation_x(bend);
        let i = vec![
            Instance { glue: glue.clone(), ..at("block", 0.0, 0.0, 0.0, 0.0) },
            at("motor", 0.0, 0.0, 0.0, 0.0),
            at("axle", 0.0, 0.0, -10.0, 0.0),
            at("32494", 0.0, 0.0, -60.0, 0.0),
            Instance { m: on * Mat4::from_translation(Vec3::new(0.0, 0.0, -30.0)), ..at("92909", 0.0, 0.0, 0.0, 0.0) },
            Instance { m: on, glue, ..at("11949", 0.0, 0.0, 0.0, 0.0) },
        ];
        (l, i)
    }

    #[test]
    fn a_wheel_hub_is_driven_round_a_corner() {
        for bend in [0.0f32, 16.0, 30.0] {
            let (mut l, i) = portal(bend.to_radians());
            let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
            assert!(m.of[5] == 0 && m.moving() == 3, "bent by {bend}: the axle, the driver and the hub move: {}", m.about(&mut l, &i));
            m.motors[0].speed = 30.0;
            let angle = |m: &Mechanism, k: usize| (m.placed(k, &i[k].m) * i[k].m.inverse()).to_scale_rotation_translation().1.to_axis_angle();
            for n in 1..=3 {
                run(&mut m, 0.25);
                let ((_, a), (way, b)) = (angle(&m, 2), angle(&m, 4));
                // As fast as the axle all the way round, about its own line.
                assert!((a.to_degrees() - 45.0 * n as f32).abs() < 0.5 && (b - a).abs().to_degrees() < 0.5, "bent by {bend}: {} {}", a.to_degrees(), b.to_degrees());
                assert!(way.dot(i[4].m.z_axis.truncate()).abs() > 0.999 && m.apart() < 0.05, "{way} {}", m.apart());
            }
        }
    }

    /// A differential's case between two axles with a wheel each, and a small gear that turns the case.
    pub fn halves() -> (Library, Vec<Instance>) {
        let mut l = kit();
        let mut put = |n: &str, t: &str| l.put_virtual(&format!("{n}.dat"), format!("0 {t}").into_bytes());
        put("case", "Technic Differential with One Gear 24 Tooth\n3 16 -30 -30 -30 30 30 -30 0 0 30\n0 !BC_CONN PinHole 0 0 -30 0 0 1 0 10\n0 !BC_CONN PinHole 0 0 20 0 0 1 0 10\n");
        put("chassis", "Chassis\n3 16 -90 -90 -70 90 90 -70 0 0 70\n0 !BC_CONN PinHole 0 0 -60 0 0 1 0 10\n0 !BC_CONN PinHole 0 0 50 0 0 1 0 10\n0 !BC_CONN PinHole 40 0 -60 0 0 1 0 110\n");
        put("half", "Technic Axle\n3 16 -4 0 0 4 0 0 0 0 60\n0 !BC_CONN Axle 0 0 0 0 0 1 0 60\n");
        put("hub", "Wheel 11 x 8\n3 16 -20 0 0 20 0 0 0 20 4\n0 !BC_CONN AxleHole 0 0 0 0 0 1 0 8\n");
        let i = vec![
            at("chassis", 0.0, 0.0, 0.0, 0.0),
            at("case", 0.0, 0.0, 0.0, 0.0),
            at("half", 0.0, 0.0, 15.0, 0.0),
            at("half", 0.0, 0.0, -75.0, 0.0),
            at("hub", 0.0, 0.0, 65.0, 0.0),
            at("hub", 0.0, 0.0, -73.0, 0.0),
            at("axle", 40.0, 0.0, 0.0, 0.0),
            at("g8", 40.0, 0.0, 0.0, 0.0),
        ];
        (l, i)
    }

    #[test]
    fn a_differential_shares_the_turn_between_its_wheels() {
        let (mut l, i) = halves();
        let mut m = Mechanism::new(&mut l, &i, &[7]).unwrap();
        assert_eq!(m.moving(), 4, "the case, its two axles and the small gear: {}", m.about(&mut l, &i));
        m.motors[0].speed = 30.0;
        run(&mut m, 0.5);
        let t = |m: &Mechanism, k: usize| turned(m, &i, k).to_degrees();
        let case = t(&m, 1);
        assert!((case.abs() - 30.0).abs() < 0.5 && (t(&m, 4) - case).abs() < 0.5 && (t(&m, 5) - case).abs() < 0.5, "both wheels as fast as the case: {case} {} {}", t(&m, 4), t(&m, 5));
        // With one wheel held, the other turns twice as fast.
        let mut m = Mechanism::new(&mut l, &i, &[7, 4]).unwrap();
        for x in &mut m.motors {
            x.speed = if x.part == 7 { 30.0 } else { 0.0 };
        }
        run(&mut m, 0.5);
        assert!(t(&m, 4).abs() < 0.5 && (t(&m, 5) - 2.0 * t(&m, 1)).abs() < 1.0 && (t(&m, 1).abs() - 30.0).abs() < 1.0, "{} {} {}", t(&m, 1), t(&m, 4), t(&m, 5));
    }

    /// The differential that is closed with a gear of its own, with its five small ones, in a frame, and a gear across it.
    pub fn open_case() -> (Library, Vec<Instance>) {
        let mut l = kit();
        let mut put = |n: &str, t: &str| l.put_virtual(&format!("{n}.dat"), format!("0 {t}").into_bytes());
        put("65414", "Technic Differential Casing for 5 Internal Gears\n3 16 -20 -20 0 20 20 0 0 0 40\n0 !BC_CONN PinHole 0 0 0 0 0 1 0 3\n");
        put("69761", "Technic Gear 22 Tooth Bevel with Peghole\n3 16 -38 -38 0 38 38 0 0 0 10\n0 !BC_CONN PinHole 0 0 0 0 0 1 0 10\n");
        put("69762", "Technic Gear 14 Tooth Bevel\n3 16 -24 -24 0 24 24 0 0 0 10\n0 !BC_CONN AxleHole 0 0 0 0 0 1 0 10\n");
        put("6589", "Technic Gear 12 Tooth Bevel\n3 16 -15 -15 0 15 15 0 0 0 7\n0 !BC_CONN AxleHole 0 0 0 0 0 1 0 7\n");
        put("long", "Technic Axle 12\n3 16 -4 0 0 4 0 0 0 0 120\n0 !BC_CONN Axle 0 0 0 0 0 1 0 120\n");
        put("chassis", "Chassis\n3 16 -120 -120 -70 120 120 -70 0 0 90\n0 !BC_CONN PinHole 0 0 -60 0 0 1 0 10\n0 !BC_CONN PinHole 0 0 60 0 0 1 0 10\n0 !BC_CONN PinHole 70 0 20 1 0 0 0 10\n");
        let turned = |n: &str, m: Mat4| Instance { m, ..at(n, 0.0, 0.0, 0.0, 0.0) };
        let side = |x: f32| Mat4::from_translation(Vec3::new(x, 0.0, 20.0)) * Mat4::from_rotation_y(-std::f32::consts::FRAC_PI_2);
        let mut i = vec![at("65414", 0.0, 0.0, 0.0, 0.0), turned("69762", side(40.0)), at("69761", 0.0, 0.0, 40.0, 0.0)];
        let s = 3f32.sqrt() / 2.0;
        for way in [Vec3::Z, Vec3::NEG_Z, Vec3::NEG_Y, Vec3::new(s, 0.5, 0.0), Vec3::new(-s, 0.5, 0.0)] {
            i.push(turned("6589", Mat4::from_translation(Vec3::Z * 20.0 + way * 17.0) * Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z, -way))));
        }
        i.extend([at("long", 0.0, 0.0, 25.0, 0.0), at("long", 0.0, 0.0, -105.0, 0.0), turned("long", side(155.0)), at("chassis", 0.0, 0.0, 0.0, 0.0)]);
        (l, i)
    }

    /// It shares the turn as one that is a single part does, by its own small gears; and Gear Ratios says the same.
    #[test]
    fn a_differential_closed_with_a_gear_shares_the_turn() {
        let (mut l, i) = open_case();
        let mut m = Mechanism::new(&mut l, &i, &[10]).unwrap();
        m.motors[0].speed = 30.0;
        run(&mut m, 0.5);
        let t = |m: &Mechanism, k: usize| turned(m, &i, k).to_degrees();
        let case = t(&m, 0);
        assert!((case.abs() - 90.0 * 14.0 / 22.0).abs() < 0.5, "the case turns as its teeth say: {case}; {}", m.about(&mut l, &i));
        assert!((t(&m, 2) - case).abs() < 0.1 && (t(&m, 8) - case).abs() < 0.5 && (t(&m, 9) - case).abs() < 0.5, "both axles as fast as the case: {case} {} {}", t(&m, 8), t(&m, 9));
        let told = ratios::gear_report(&mut l, &i).gears.iter().find(|g| g.teeth == 22).unwrap().speed * 90.0;
        assert!((case - told).abs() < 0.5, "Gear Ratios says the same, also which way: {case} {told}");
        // With one axle held, the other turns twice as fast.
        let mut m = Mechanism::new(&mut l, &i, &[10, 8]).unwrap();
        for x in &mut m.motors {
            x.speed = if x.part == 10 { 30.0 } else { 0.0 };
        }
        run(&mut m, 0.5);
        assert!(t(&m, 8).abs() < 0.5 && (t(&m, 9) - 2.0 * t(&m, 0)).abs() < 1.0 && t(&m, 0).abs() > 15.0, "{} {} {}", t(&m, 0), t(&m, 8), t(&m, 9));
    }

    #[test]
    fn a_frame_on_pins_with_friction_holds_while_its_spring_gives_way() {
        let (mut l, mut i) = sprung("73129");
        // The tower hangs on a base by two struts, which would fold without friction.
        let holes = |at: &[(i32, i32)]| at.iter().map(|(x, y)| format!("0 !BC_CONN PinHole {x} {y} -10 0 0 1 0 20\n")).collect::<String>();
        l.put_virtual("tower.dat", format!("0 Tower\n3 16 0 -20 -10 20 0 -10 0 20 10\n{}", holes(&[(0, 0), (60, -110), (-100, 0), (-100, 40)])).into_bytes());
        l.put_virtual("base.dat", format!("0 Base\n3 16 -500 0 -60 -180 0 -60 -300 200 60\n{}", holes(&[(-180, 0), (-180, 40)])).into_bytes());
        l.put_virtual("strut.dat", format!("0 Strut\n3 16 0 -2 0 80 0 0 0 2 0\n{}", holes(&[(0, 0), (80, 0)])).into_bytes());
        l.put_virtual("rough.dat", b"0 Technic Pin Long with Friction\n3 16 -5 0 -30 5 0 -30 0 5 10\n0 !BC_CONN Pin 0 0 -30 0 0 1 0 40\n".to_vec());
        i.push(at("base", 0.0, 0.0, 0.0, 0.0));
        for y in [0.0, 40.0] {
            i.push(at("strut", -180.0, y, -20.0, 0.0));
            i.extend([-180.0, -100.0].map(|x| at("rough", x, y, 0.0, 0.0)));
        }
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        let sunk = |m: &Mechanism| m.placed(0, &i[0].m).w_axis.truncate().distance(i[0].m.w_axis.truncate());
        assert!(m.of[0] > 0, "the tower could move: {}", m.about(&mut l, &i));
        m.press(100.0);
        (0..240).for_each(|_| m.give(1.0 / 60.0));
        assert!(sunk(&m) < 0.1 && m.squeezes()[0].now > 4.0 && !m.stirs(), "{} {:?} {}", sunk(&m), m.squeezes(), m.about(&mut l, &i));
        // Too much for the pins.
        m.press(8000.0);
        (0..60).for_each(|_| m.give(1.0 / 60.0));
        assert!(sunk(&m) > 2.0, "{}", sunk(&m));
    }

    #[test]
    fn a_gear_under_an_old_number_is_still_that_gear() {
        let mut l = kit();
        l.put_virtual("32198a.dat", b"0 Technic Gear 20 Tooth Bevel\n3 16 0 0 0 1 0 0 0 1 0\n0 !BC_CONN AxleHole 0 0 -4 0 0 1 0 8\n".to_vec());
        l.put_virtual("32198.dat", b"0 ~Moved to 32198a\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 32198a.dat\n".to_vec());
        assert_eq!(rings(&mut l, "32198.dat"), rings(&mut l, "32198a.dat"));
        assert_eq!(rings(&mut l, "32198.dat").iter().map(|r| (r.kind, r.teeth)).collect::<Vec<_>>(), [(Kind::Bevel, 20.0)]);
    }

    /// Crank 20, rod 80 and rocker 40 on a frame 80 long: the crank goes right round, the rocker to and fro.
    fn four_bar() -> [Instance; 9] {
        let (c, s) = (90.0f32, 1500f32.sqrt());
        let (rod, rocker) = (s.atan2(c - 20.0), s.atan2(c - 80.0));
        [
            at("frame", 0.0, 0.0, 0.0, 0.0),
            at("motor", 0.0, 0.0, 0.0, 0.0),
            at("axle", 0.0, 0.0, -10.0, 0.0),
            at("crank", 0.0, 0.0, -20.0, 0.0),
            at("pin", 20.0, 0.0, -30.0, 0.0),
            at("rod80", 20.0, 0.0, -40.0, rod),
            at("pin", c, s, -30.0, 0.0),
            at("rod40", 80.0, 0.0, -20.0, rocker),
            at("pin", 80.0, 0.0, -10.0, 0.0),
        ]
    }

    #[test]
    fn a_crank_drives_its_rod_and_rocker() {
        let mut l = kit();
        let i = four_bar();
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        assert_eq!(m.moving(), 3, "crank, rod and rocker");
        m.motors[0].speed = 30.0;
        let end = |m: &Mechanism| m.placed(5, &i[5].m).transform_point3(Vec3::X * 80.0);
        run(&mut m, 1.0);
        // Half a turn: worked out by hand from the four lengths.
        assert!(end(&m).distance(Vec3::new(54.0, 924f32.sqrt(), -40.0)) < 0.3, "{}", end(&m));
        let rocker = m.placed(7, &i[7].m).transform_point3(Vec3::X * 40.0);
        assert!(rocker.distance(end(&m) + Vec3::Z * 20.0) < 0.05, "rod and rocker stay together: {rocker} {}", end(&m));
        run(&mut m, 1.0);
        assert!(end(&m).distance(Vec3::new(90.0, 1500f32.sqrt(), -40.0)) < 0.3, "after a whole turn it is back: {}", end(&m));
        assert!(!m.motors[0].stalled);
    }

    #[test]
    fn a_motor_whose_parts_are_locked_stalls() {
        let mut l = kit();
        l.put_virtual("post.dat", b"0 Post\n3 16 0 0 0 1 0 0 0 1 0\n0 !BC_CONN Stud 0 0 10 0 0 -1\n0 !BC_CONN PinHole 68 64 -10 0 0 1 0 20\n".to_vec());
        let start = [at("frame", 0.0, 0.0, 0.0, 0.0), at("motor", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, -10.0, 0.0), at("crank", 0.0, 0.0, -20.0, 0.0)];
        for (what, more) in [
            // Crank, rod and frame make a triangle.
            ("a triangle", vec![at("pin", 20.0, 0.0, -30.0, 0.0), at("rod80", 20.0, 0.0, -40.0, 64f32.atan2(48.0)), at("axle", 68.0, 64.0, -10.0, 0.0), at("post", 0.0, 0.0, 0.0, 0.0)]),
            ("a crank pinned to the frame", vec![at("pin", 20.0, 0.0, -10.0, 0.0)]),
        ] {
            let i: Vec<Instance> = start.iter().cloned().chain(more).collect();
            let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
            run(&mut m, 1.0);
            assert!(m.motors[0].stalled, "{what}: turned {}", m.motors[0].angle);
            assert!((0..i.len()).all(|k| m.placed(k, &i[k].m).w_axis.distance(i[k].m.w_axis) < 0.5), "{what}: nothing comes apart");
        }
    }

    /// LEGO's own worm and rack, by their numbers.
    #[test]
    fn a_worm_turns_a_gear_by_one_tooth_and_a_gear_moves_a_rack() {
        let mut l = kit();
        for (n, t) in [
            ("4716", "Technic Worm Gear\n0 !BC_CONN AxleHole 0 0 -20 0 0 1 0 40"),
            ("3743", "Technic Gear Rack  1 x  4\n0 !BC_CONN PinHole -10 6 0 1 0 0 0 20"),
            ("block", "Block\n0 !BC_CONN Stud 0 0 10 0 0 -1\n0 !BC_CONN PinHole 40 -40 -30 0 1 0 0 20"),
            ("rail", "Rail\n0 !BC_CONN Stud 0 0 10 0 0 -1\n0 !BC_CONN Axle -100 40 -20 1 0 0 0 200"),
        ] {
            l.put_virtual(&format!("{n}.dat"), format!("0 {t}\n3 16 0 0 0 1 0 0 0 1 0\n").into_bytes());
        }
        let up = |name: &str| Instance { m: Mat4::from_translation(Vec3::new(40.0, 0.0, -30.0)) * Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2), ..at(name, 0.0, 0.0, 0.0, 0.0) };
        let start = [at("frame", 0.0, 0.0, 0.0, 0.0), at("motor", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, -10.0, 0.0)];
        let i: Vec<Instance> = start.iter().cloned().chain([at("4716", 0.0, 0.0, -30.0, 0.0), at("block", 0.0, 0.0, 0.0, 0.0), up("axle"), up("g24")]).collect();
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        assert_eq!(m.moving(), 2);
        // (the slope of the thread is left out)
        pushes_alike(&m, 1.25);
        m.motors[0].speed = 60.0;
        run(&mut m, 2.0);
        let d = m.placed(6, &i[6].m) * i[6].m.inverse();
        assert!((d.x_axis.x.acos().to_degrees() - 30.0).abs() < 0.3, "two turns move two teeth of 24: {} degrees", d.x_axis.x.acos().to_degrees());
        // The thread is a right-hand one: turning that way it draws the rim against its axis.
        assert!(d.transform_vector3(Vec3::NEG_X).z < 0.0, "{d}");

        let i: Vec<Instance> = start.iter().cloned().chain([at("g24", 0.0, 0.0, -20.0, 0.0), at("rail", 0.0, 0.0, 0.0, 0.0), at("3743", 0.0, 34.0, -20.0, 0.0)]).collect();
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        m.motors[0].speed = 60.0;
        run(&mut m, 0.25);
        let by = m.placed(5, &i[5].m).w_axis.truncate() - Vec3::new(0.0, 34.0, -20.0);
        assert!((by - Vec3::X * -30.0 * std::f32::consts::FRAC_PI_2).length() < 0.2, "a quarter turn of 24 teeth: {by}");

        // With nothing but the gear to hold it, a rack goes straight on all the same: a forklift's fork.
        let i: Vec<Instance> = start.iter().cloned().chain([at("g24", 0.0, 0.0, -20.0, 0.0), at("3743", 0.0, 34.0, -20.0, 0.0), at("3743", 0.0, 134.0, -20.0, 0.0)]).collect();
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        m.motors[0].speed = 60.0;
        run(&mut m, 0.25);
        let moved = |m: &Mechanism, k: usize| m.placed(k, &i[k].m) * i[k].m.inverse();
        let by = moved(&m, 4).w_axis.truncate();
        assert!((by - Vec3::X * -30.0 * std::f32::consts::FRAC_PI_2).length() < 0.2 && moved(&m, 4).x_axis.x > 0.9999, "without a rail: {}", moved(&m, 4));
        assert_eq!(moved(&m, 5), Mat4::IDENTITY, "another one, by no gear, stays");
        assert_eq!(drive::own(&mut l, &i).0, [0, 1, 2, 3, 4], "it is part of the car, unlike the other");
    }

    /// Two gears push each other at one and the same place, or the two would turn what they are in out of nothing.
    fn pushes_alike(m: &Mechanism, but: f64) {
        let mid: Vec<DVec3> = m.bodies.iter().map(|b| b.pos + DVec3::new(3.0, -5.0, 8.0)).collect();
        assert!(!m.meshes.is_empty());
        // (nor when one sits a little off its place on its axle)
        for (mesh, off) in m.meshes.iter().flat_map(|x| [(x, 0.0), (x, 3.0), (x, -3.0)]) {
            let mut mesh = mesh.clone();
            let along = mesh.ring[0].axis;
            mesh.ring[0].at += along * off;
            let r = m.teeth(&mesh, &mid).unwrap();
            let turn: DVec3 = r.iter().map(|(b, v, w)| mid[*b].cross(*v) + *w).sum();
            assert!((r[0].1 + r[1].1).length() < 1e-9 && turn.length() < but + 1e-6, "{turn}");
            // And their speeds go by their teeth all the same.
            let speed = [0, 1].map(|k| r[k].2 - (m.bodies[r[k].0].pos + m.bodies[r[k].0].rot * mesh.ring[k].at.as_dvec3() - mid[r[k].0]).cross(r[k].1));
            let speed = [0, 1].map(|k| speed[k].dot(m.bodies[r[k].0].rot * mesh.ring[k].axis.as_dvec3()).abs());
            let teeth = [0, 1].map(|k| mesh.ring[k].radius as f64);
            assert!(but > 0.0 || (speed[0] * teeth[1] - speed[1] * teeth[0]).abs() < 1e-3 * speed[0], "{speed:?} {teeth:?}");
        }
    }

    #[test]
    fn bevel_gears_turn_the_corner_and_a_servo_goes_to_and_fro() {
        let mut l = kit();
        l.put_virtual("servo.dat", b"0 Test Servo\n3 16 0 0 0 1 0 0 0 1 0\n0 !BC_CONN Stud 0 0 10 0 0 -1\n0 !BC_CONN AxleHole 0 0 10 0 0 1 0 20\n".to_vec());
        // A second axle along x in a block on the frame.
        l.put_virtual("block.dat", b"0 Block\n3 16 0 0 0 1 0 0 0 1 0\n0 !BC_CONN PinHole 40 0 -45 1 0 0 0 20\n0 !BC_CONN Stud 0 0 10 0 0 -1\n".to_vec());
        let side = |name: &str, x: f32| Instance { m: Mat4::from_translation(Vec3::new(x, 0.0, -45.0)) * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2), ..at(name, 0.0, 0.0, 0.0, 0.0) };
        let i = [at("frame", 0.0, 0.0, 0.0, 0.0), at("servo", 0.0, 0.0, 0.0, 0.0), at("block", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, 10.0, 0.0), at("b12", 0.0, 0.0, -30.0, 0.0), side("axle", 45.0), side("b12", 15.0)];
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        pushes_alike(&m, 0.0);
        (m.motors[0].speed, m.motors[0].from, m.motors[0].to) = (60.0, -40.0, 40.0);
        let (mut most, mut least) = (0f32, 0f32);
        for _ in 0..240 {
            m.step(1.0 / 60.0);
            let own = turned(&m, &i, 4);
            let d = m.placed(6, &i[6].m) * i[6].m.inverse();
            let other = d.y_axis.z.atan2(d.y_axis.y);
            assert!((own.abs() - other.abs()).abs() < 0.01, "alike: {own} {other}");
            (most, least) = (most.max(own), least.min(own));
        }
        assert!(most.to_degrees() > 36.0 && most.to_degrees() < 43.0 && least.to_degrees() < -36.0 && least.to_degrees() > -43.0, "{most} {least}");
        // From how it is built to one side only, and to an angle to stay at.
        for (from, to) in [(0.0, 90.0), (-90.0, 0.0), (30.0, 80.0), (60.0, 60.0)] {
            m.reset();
            (m.motors[0].from, m.motors[0].to) = (from, to);
            let (mut most, mut least) = (0f32, 0f32);
            for k in 0..600 {
                m.step(1.0 / 60.0);
                let own = turned(&m, &i, 4).to_degrees() * m.motors[0].angle.signum() as f32 * turned(&m, &i, 4).signum();
                if k > 120 {
                    (most, least) = if k == 121 { (own, own) } else { (most.max(own), least.min(own)) };
                }
            }
            assert!((most - to as f32).abs() < 4.0 && (least - from as f32).abs() < 4.0, "{from} to {to}: {least} to {most}");
        }
    }

    /// The faces of a box from `a` to `b`, as LDraw lines.
    pub fn solid(a: [i32; 3], b: [i32; 3]) -> String {
        let p = |k: usize| (0..3).map(|i| if k >> i & 1 == 1 { b[i] } else { a[i] }.to_string()).collect::<Vec<_>>().join(" ");
        [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]].map(|f| format!("4 16 {}\n", f.map(p).join(" "))).concat()
    }

    /// A servo with an arm 80 long and 20 wide on its axle, and a post in the arm's way on either side of it: the
    /// arm's corner (80, 10) is 2 units in a post, which is as far as parts may be, after 31.2° and 56.1°.
    pub fn arm_between_posts() -> (Library, Vec<Instance>) {
        let mut l = kit();
        l.put_virtual("servo.dat", format!("0 Test Servo\n{}0 !BC_CONN Stud 0 0 10 0 0 -1\n0 !BC_CONN AxleHole 0 0 10 0 0 1 0 20\n", solid([-20, -20, 10], [20, 20, 40])).into_bytes());
        l.put_virtual("arm.dat", format!("0 Arm\n{}0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20\n", solid([-10, -10, -10], [80, 10, 10])).into_bytes());
        l.put_virtual("post.dat", format!("0 Post\n{}0 !BC_CONN Stud 0 0 10 0 0 -1\n", solid([-20, 0, -10], [20, 20, 10])).into_bytes());
        // One post's side is at y = 48, the other's at y = -70: sin(a + 7.125°) = 50 / 80.62 and 72 / 80.62.
        let i = vec![at("servo", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, 10.0, 0.0), at("arm", 0.0, 0.0, -20.0, 0.0), at("post", 60.0, 48.0, -20.0, 0.0), at("post", 40.0, -90.0, -20.0, 0.0)];
        (l, i.into_iter().enumerate().map(|(line, i)| Instance { line, ..i }).collect())
    }

    #[test]
    fn moving_parts_stop_at_others_or_go_through() {
        let (mut l, i) = arm_between_posts();
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        (m.motors[0].from, m.motors[0].to, m.motors[0].speed) = (-90.0, 90.0, 30.0);
        let swing = |m: &mut Mechanism| {
            let (mut most, mut least) = (0f32, 0f32);
            for _ in 0..600 {
                m.step(1.0 / 60.0);
                let a = turned(m, &i, 2).to_degrees();
                (most, least) = (most.max(a), least.min(a));
            }
            (least, most)
        };
        let (least, most) = swing(&mut m);
        assert!(least < -85.0 && most > 85.0, "through them: {least} to {most}");
        // It starts anew, as it may be past a post just then, and turns back at each post.
        m.set_restrict(true);
        let (least, most) = swing(&mut m);
        assert!((most - 31.2).abs() < 1.5 && (least + 56.1).abs() < 1.5, "between them: {least} to {most}");
        // Once it is known how far it can go it goes just that far, and nothing blocks it.
        let free = m.free(0, &|| false).unwrap();
        assert!((free.to.max(-free.from) - 56.1).abs() < 1.5 && (free.to - free.from - 87.3).abs() < 2.0, "{free:?}");
        assert!(free.stops.iter().all(|p| matches!(p, Some(3 | 4))) && free.stops[0] != free.stops[1], "{free:?}");
        m.motors[0].free = Some(free);
        m.reset();
        for _ in 0..600 {
            m.step(1.0 / 60.0);
            assert!(m.motors[0].against.is_none());
        }
        // A motor that goes round and round stays at the first post, until it is told to turn back.
        m.reset();
        (m.motors[0].servo, m.motors[0].speed) = (false, 30.0);
        run(&mut m, 5.0);
        let there = turned(&m, &i, 2).to_degrees();
        assert!(m.motors[0].against.is_some() && ((there - 31.2).abs() < 1.5 || (there + 56.1).abs() < 1.5), "{there}");
        run(&mut m, 1.0);
        assert!(m.motors[0].against.is_some() && (turned(&m, &i, 2).to_degrees() - there).abs() < 0.5);
        m.motors[0].speed = -30.0;
        run(&mut m, 0.2);
        assert!(m.motors[0].against.is_none() && (turned(&m, &i, 2).to_degrees() - there).abs() > 20.0);
        m.set_restrict(false);
        run(&mut m, 5.0);
        assert!(m.motors[0].against.is_none());
    }

    /// One motor that has run into something leaves the others alone.
    #[test]
    fn only_the_motor_in_whose_way_something_is_stops() {
        let (mut l, mut i) = arm_between_posts();
        let n = i.len();
        let more: Vec<Instance> = i[..3].iter().enumerate().map(|(k, x)| Instance { line: n + k, m: Mat4::from_translation(Vec3::X * 400.0) * x.m, ..x.clone() }).collect();
        i.extend(more);
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        assert_eq!(m.motors.len(), 2);
        m.set_restrict(true);
        for x in &mut m.motors {
            (x.servo, x.speed) = (false, 30.0);
        }
        run(&mut m, 5.0);
        assert!(m.motors[0].against.is_some() && m.motors[1].against.is_none());
        assert!((m.motors[1].angle.abs() - 5.0 * std::f64::consts::PI).abs() < 0.1, "{}", m.motors[1].angle);
        let free = m.free(1, &|| false).unwrap();
        assert_eq!((free.from, free.to, free.stops), (-360.0, 360.0, [None; 2]), "nothing near it");
    }

    /// A servo with a dial counts from its own 0, and never goes past its ends.
    #[test]
    fn a_servo_with_a_dial_keeps_to_it() {
        let ring = Ring::read("servo 1 2 3  0 0 1  0 360").unwrap();
        assert_eq!((ring.kind, ring.dial), (Kind::Servo, Some([0.0, 360.0, 180.0])));
        assert_eq!(Ring::read("servo 1 2 3  0 0 1  -90 90 10").unwrap().dial, Some([-90.0, 90.0, 10.0]));
        for bad in ["servo 1 2 3 0 0 1 5", "servo 1 2 3 0 0 1 90 0", "servo 1 2 3 0 0 1 0 90 100", "motor 1 2 3 0 0 1 0 360"] {
            assert!(Ring::read(bad).is_none(), "{bad}");
        }
        let x = Motor::new(0, true, ring.dial);
        assert_eq!((x.from, x.to, x.built, x.knows()), (135.0, 225.0, 180.0, (0.0, 360.0)));
        let (mut l, i) = arm_between_posts();
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        m.motors[0] = Motor { from: 170.0, to: 500.0, speed: 60.0, ..x };
        let (mut most, mut least) = (0f64, 0f64);
        for _ in 0..1200 {
            m.step(1.0 / 60.0);
            (most, least) = (most.max(m.motors[0].angle.to_degrees()), least.min(m.motors[0].angle.to_degrees()));
        }
        assert!((least + 10.0).abs() < 4.0 && (most - 180.0).abs() < 4.0, "170 to 360 on its dial: {least} to {most}");
        m.motors[0].free = m.free(0, &|| false);
        let (from, to) = m.motors[0].clear().unwrap();
        assert!((to - from - 87.3).abs() < 2.0 && from > 120.0 && to < 240.0, "{from} to {to}");
    }

    /// The way the crown gear is used: its teeth stand up against those of an ordinary gear.
    #[test]
    fn a_crown_gear_turns_an_ordinary_one_at_a_right_angle() {
        let mut l = kit();
        l.put_virtual("3650c.dat", b"0 Technic Gear 24 Tooth Crown\n3 16 0 0 0 1 0 0 0 1 0\n0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20\n".to_vec());
        l.put_virtual("block.dat", b"0 Block\n3 16 0 0 0 1 0 0 0 1 0\n0 !BC_CONN PinHole 45 0 -31 1 0 0 0 20\n0 !BC_CONN Stud 0 0 10 0 0 -1\n".to_vec());
        let side = |name: &str, x: f32| Instance { m: Mat4::from_translation(Vec3::new(x, 0.0, -31.0)) * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2), ..at(name, 0.0, 0.0, 0.0, 0.0) };
        let i = [at("frame", 0.0, 0.0, 0.0, 0.0), at("motor", 0.0, 0.0, 0.0, 0.0), at("block", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, 10.0, 0.0), at("3650c", 0.0, 0.0, -20.0, 0.0), side("axle", 60.0), side("g8", 30.0)];
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        run(&mut m, 0.25);
        let d = m.placed(6, &i[6].m) * i[6].m.inverse();
        let small = d.y_axis.z.atan2(d.y_axis.y).to_degrees();
        assert!((turned(&m, &i, 4).to_degrees() - 45.0).abs() < 0.5 && (small.abs() - 135.0).abs() < 1.0, "8 teeth turn three times as far as 24: {small}");
    }

    /// What turns with an axle isn't the frame, however big it is: a car doesn't turn about its wheels.
    #[test]
    fn a_big_wheel_is_not_the_frame() {
        let mut l = kit();
        assert!(!goes_round("Technic Gearbox 2 x 4 x  3.333") && !goes_round("Wedge  2 x  4") && goes_round("Technic Wedge Belt Wheel"));
        for (n, t) in [("wheel", "Wheel Rim 56 x 34"), ("gear", "Technic Gear 40 Tooth")] {
            l.put_virtual(&format!("{n}.dat"), format!("0 {t}\n3 16 -70 -70 -10 70 70 -10 70 -70 10\n0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20\n").into_bytes());
            let i = [at("frame", 0.0, 0.0, 0.0, 0.0), at("motor", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, -10.0, 0.0), at(n, 0.0, 0.0, -20.0, 0.0)];
            let m = Mechanism::new(&mut l, &i, &[]).unwrap();
            assert_eq!([0, 1, 2, 3].map(|k| m.moves(k)), [false, false, true, true], "{t}");
        }
    }

    /// A tyre has no connection points: it goes along with the wheel it is on, whoever turns that.
    #[test]
    fn a_tyre_turns_with_its_wheel() {
        // A round part along z, `across` wide and `long` thick.
        let round = |across: i32, long: i32| format!("3 16 -{0} -{0} -{1} {0} {0} -{1} {0} -{0} {1}\n", across / 2, long / 2);
        let mut l = kit();
        for (n, t) in [
            ("wheel", format!("Wheel Rim 20 x 30\n{}0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20", round(50, 20))),
            ("loose", format!("Wheel Rim 20 x 30 with Pin Hole\n{}0 !BC_CONN PinHole 0 0 -10 0 0 1 0 20", round(50, 20))),
            ("tyre", format!("Tyre 24/ 43 x 20\n{}", round(80, 24))),
            ("ready", format!("Wheel Rim 20 x 30 with Tyre 24/ 43 x 20\n{}0 !BC_CONN PinHole 0 0 -10 0 0 1 0 20", round(80, 24))),
        ] {
            l.put_virtual(&format!("{n}.dat"), format!("0 {t}\n").into_bytes());
        }
        // Set on turned a little, and close enough to the frame to lie round one of its holes too. One more
        // lies beside the wheel, on nothing.
        let i = [at("frame", 0.0, 0.0, 0.0, 0.0), at("motor", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, -10.0, 0.0), at("wheel", 0.0, 0.0, -20.0, 0.0), at("tyre", 0.0, 0.0, -20.0, 0.6), at("tyre", 90.0, 0.0, -20.0, 0.0)];
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        assert_eq!([0, 1, 2, 3, 4, 5].map(|k| m.moves(k)), [false, false, true, true, true, false]);
        m.motors[0].speed = 60.0;
        run(&mut m, 0.25);
        assert!((turned(&m, &i, 4) - turned(&m, &i, 3)).abs() < 1e-4 && (turned(&m, &i, 4).abs().to_degrees() - 90.0).abs() < 0.5, "{}", turned(&m, &i, 4).to_degrees());
        // A wheel that runs free on a pin turns by hand, by its tyre too.
        let i = [at("frame", 0.0, 0.0, 0.0, 0.0), at("pin", 0.0, 0.0, -10.0, 0.0), at("loose", 0.0, 0.0, -20.0, 0.0), at("tyre", 0.0, 0.0, -20.0, 0.0), at("axle", 40.0, 0.0, -10.0, 0.0)];
        for hand in [2, 3] {
            let m = Mechanism::new(&mut l, &i, &[hand]).expect("a wheel turns by hand");
            assert_eq!([0, 2, 3].map(|k| m.moves(k)), [false, true, true], "by {hand}");
        }
        // A wheel that has its tyre on already is a wheel, not a tyre on what it lies round.
        let i = [at("frame", 0.0, 0.0, 0.0, 0.0), at("wheel", 0.0, 0.0, -20.0, 0.0), at("ready", 0.0, 0.0, -20.0, 0.0)];
        assert!(tyres_on_wheels(&mut l, &i).is_empty());
    }

    /// What is glued to a part that turns goes along, although nothing joins them.
    #[test]
    fn a_glued_part_turns_with_its_part() {
        let mut l = kit();
        l.put_virtual("sign.dat", b"0 Sign\n3 16 0 0 0 1 0 0 0 1 0\n".to_vec());
        let mut i = [at("frame", 0.0, 0.0, 0.0, 0.0), at("motor", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, -10.0, 0.0), at("sign", 60.0, 0.0, -40.0, 0.3), at("sign", 60.0, 90.0, -40.0, 0.0)];
        assert!(!Mechanism::new(&mut l, &i, &[]).unwrap().moves(3));
        [2, 3].iter().for_each(|k| i[*k].glue = Some(std::sync::Arc::new(vec![7])));
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        assert_eq!([0, 1, 2, 3, 4].map(|k| m.moves(k)), [false, false, true, true, false]);
        m.motors[0].speed = 30.0;
        run(&mut m, 0.5);
        assert!((turned(&m, &i, 3) - turned(&m, &i, 2)).abs() < 1e-4 && (turned(&m, &i, 3).to_degrees().abs() - 90.0).abs() < 0.5);
        let sign = m.placed(3, &i[3].m).w_axis;
        assert!(sign.x.abs() < 0.5 && (sign.y.abs() - 60.0).abs() < 0.5, "round the axle: {sign}");
    }

    /// A servo that drives wheels, on its own axle or through gears, is one that goes round and round.
    #[test]
    fn a_servo_with_wheels_goes_round_and_round() {
        let mut l = kit();
        for (n, t) in [("servo", "Test Servo\n0 !BC_CONN Stud 0 0 10 0 0 -1\n0 !BC_CONN AxleHole 0 0 10 0 0 1 0 20"), ("wheel", "Wheel Rim 20 x 30\n0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20")] {
            l.put_virtual(&format!("{n}.dat"), format!("0 {t}\n3 16 0 0 0 1 0 0 0 1 0\n").into_bytes());
        }
        let geared = [at("g8", 0.0, 0.0, -20.0, 0.0), at("axle", 40.0, 0.0, -10.0, 0.0), at("g24", 40.0, 0.0, -20.0, 0.0)];
        for (more, servo) in [(vec![at("wheel", 0.0, 0.0, -20.0, 0.0)], false), (geared.to_vec(), true), ([&geared[..], &[at("wheel", 40.0, 0.0, -40.0, 0.0)]].concat(), false)] {
            let i: Vec<Instance> = [at("frame", 0.0, 0.0, 0.0, 0.0), at("servo", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, -10.0, 0.0)].into_iter().chain(more).collect();
            let m = Mechanism::new(&mut l, &i, &[]).unwrap();
            assert_eq!(m.motors[0].servo, servo, "{:?}", i.iter().map(|i| &i.name).collect::<Vec<_>>());
        }
    }

    /// A motor or servo with its output on either side: an axle through the frame with a gear on it is in the one, an
    /// axle with another gear in the other, beyond the motor.
    fn both_sides(what: &str) -> (Library, Vec<Instance>) {
        let mut l = kit();
        l.put_virtual("both.dat", format!("0 {what}\n3 16 0 0 10 1 0 10 0 1 70\n0 !BC_CONN Stud 0 0 10 0 0 -1\n0 !BC_CONN AxleHole 0 0 10 0 0 1 0 20\n0 !BC_CONN AxleHole 0 0 70 0 0 -1 0 20\n").into_bytes());
        (l, vec![at("frame", 0.0, 0.0, 0.0, 0.0), at("both", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, -10.0, 0.0), at("g8", 0.0, 0.0, -20.0, 0.0), at("axle", 0.0, 0.0, 90.0, 0.0), at("g24", 0.0, 0.0, 100.0, 0.0)])
    }

    /// The outputs on both sides of a motor are the ends of one shaft: whichever is turned, the other goes along.
    #[test]
    fn both_sides_of_a_motor_turn_as_one() {
        for what in ["Test Motor", "Test Servo", "Test Continuous Servo"] {
            let (mut l, i) = both_sides(what);
            let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
            assert_eq!(m.motors.len(), 1, "{what}");
            m.motors[0].speed = 60.0;
            let mut most = 0f32;
            for _ in 0..60 {
                m.step(1.0 / 60.0);
                assert!((turned(&m, &i, 3) - turned(&m, &i, 5)).abs() < 1e-4, "{what}: {} {}", turned(&m, &i, 3), turned(&m, &i, 5));
                most = most.max(turned(&m, &i, 3).abs());
            }
            assert!(most > 0.5, "{what} turns: {most}");
            // By hand, with the motor off and running, and dragged with the mouse, at either side.
            for (near, far) in [(3, 5), (5, 3)] {
                for on in [false, true] {
                    let mut m = Mechanism::new(&mut l, &i, &[near]).unwrap();
                    m.motors[0].on = on;
                    run(&mut m, 0.5);
                    let turn = [near, far].map(|k| turned(&m, &i, k).abs().to_degrees());
                    assert!(turn.iter().all(|t| (t - 90.0).abs() < 2.0), "{what}, part {near} by hand: {turn:?}");
                }
                let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
                m.motors[0].on = false;
                let z = i[near].m.w_axis.z;
                assert!(m.grab(near, 0, Vec3::new(30.0, 0.0, z)));
                m.pull(Vec3::new(0.0, 30.0, z));
                (0..90).for_each(|_| m.give(1.0 / 60.0));
                let turn = [near, far].map(|k| turned(&m, &i, k).to_degrees());
                assert!(turn.iter().all(|t| (t - 90.0).abs() < 5.0), "{what}, part {near} dragged: {turn:?}");
            }
        }
    }

    /// The red, grey and green Geekservos under the names of the bundle, and Stud.io's own, each with its output where
    /// its data says and an axle in either side: the far one goes along with what is done to the near one.
    #[test]
    fn a_geekservo_has_one_shaft() {
        let mut l = kit();
        l.put_virtual("nezha-servo.dat", b"0 Nezha Servo\n3 16 0 0 0 1 0 0 0 1 0\n".to_vec());
        let shared = rings(&mut l, "nezha-servo.dat")[0];
        for (n, desc) in [("nezha-dc-motor", "Nezha DC Motor"), ("nezha-servo", "Nezha Servo"), ("geekservo-continuous-green", "Geekservo Continuous Servo, Green"), ("geekservo2", "Electric Servo Motor  5 x  3 x  3")] {
            let part = |holes: &str| format!("0 {desc}\n4 16 -50 -50 0 50 -50 0 50 50 0 -50 50 0\n{holes}").into_bytes();
            l.put_virtual(&format!("{n}.dat"), part(""));
            let r = rings(&mut l, &format!("{n}.dat")).first().copied().unwrap_or(shared);
            let mid = r.at - r.axis * r.at.dot(r.axis);
            let hole = |d: Vec3| {
                let p = mid + d * 30.0;
                format!("0 !BC_CONN AxleHole {} {} {} {} {} {} 0 20\n", p.x, p.y, p.z, -d.x, -d.y, -d.z)
            };
            l.put_virtual(&format!("{n}.dat"), part(&(hole(r.axis) + &hole(-r.axis))));
            let axle = |d: Vec3| Instance { m: Mat4::from_translation(mid + d * 50.0) * Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z, r.axis)), ..at("axle", 0.0, 0.0, 0.0, 0.0) };
            let i = [at(n, 0.0, 0.0, 0.0, 0.0), axle(r.axis), axle(-r.axis)];
            let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
            assert_eq!(m.motors.len(), 1, "{n}");
            m.motors[0].on = false;
            let side = r.axis.any_orthonormal_vector() * 30.0;
            let end = i[1].m.w_axis.truncate();
            assert!(m.grab(1, 0, end + side), "{n}");
            m.pull(end + r.axis.cross(side));
            (0..90).for_each(|_| m.give(1.0 / 60.0));
            let turn = [1, 2].map(|k| glam::Quat::from_mat4(&(m.placed(k, &i[k].m) * i[k].m.inverse())));
            assert!(turn[0].angle_between(glam::Quat::IDENTITY) > 1.0 && turn[0].angle_between(turn[1]) < 0.01, "{n}: {turn:?}");
        }
    }

    /// What holds one side of a motor holds the other too, but not another output of the same part.
    #[test]
    fn a_motor_held_on_one_side_stands_still_on_the_other() {
        let (mut l, mut i) = both_sides("Test Motor");
        l.put_virtual("holds.dat", b"0 Block\n3 16 0 0 0 1 0 0 0 1 0\n0 !BC_CONN AxleHole 0 0 -50 0 0 1 0 20\n0 !BC_CONN Stud 0 0 10 0 0 -1\n".to_vec());
        i.push(at("holds", 0.0, 0.0, 0.0, 0.0));
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        run(&mut m, 0.5);
        assert!(m.motors[0].stalled && turned(&m, &i, 5).abs() < 1e-3, "{}", turned(&m, &i, 5));
        l.put_virtual("twin.dat", b"0 Test Motor\n3 16 0 0 0 1 0 0 0 1 0\n0 !BC_CONN Stud 0 0 10 0 0 -1\n0 !BC_CONN AxleHole 0 0 10 0 0 1 0 20\n0 !BC_CONN AxleHole 40 0 10 0 0 1 0 20\n".to_vec());
        let i = [at("frame", 0.0, 0.0, 0.0, 0.0), at("twin", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, -10.0, 0.0), at("axle", 40.0, 0.0, -10.0, 0.0)];
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        m.motors[1].on = false;
        run(&mut m, 0.5);
        let turn = [2, 3].map(|k| turned(&m, &i, k).to_degrees());
        assert!((turn[0] - 90.0).abs() < 0.5 && turn[1].abs() < 0.5, "{turn:?}");
    }

    /// Two machines and a baseplate that nothing is on: each machine stands on its own frame.
    #[test]
    fn every_machine_has_its_own_frame() {
        let mut l = kit();
        l.put_virtual("base.dat", b"0 Baseplate 48 x 48\n3 16 -480 0 -480 480 0 480 480 4 -480\n".to_vec());
        let machine = |x: f32| [at("frame", x, 0.0, 0.0, 0.0), at("motor", x, 0.0, 0.0, 0.0), at("axle", x, 0.0, -10.0, 0.0), at("g8", x, 0.0, -20.0, 0.0)];
        let i: Vec<Instance> = [at("base", 0.0, 200.0, 0.0, 0.0)].into_iter().chain(machine(0.0)).chain(machine(500.0)).collect();
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        assert_eq!((0..9).map(|k| m.moves(k)).collect::<Vec<_>>(), [false, false, false, true, true, false, false, true, true]);
        run(&mut m, 0.5);
        assert!([4, 8].iter().all(|k| (turned(&m, &i, *k).to_degrees() - 90.0).abs() < 0.5));
    }

    /// A car without a motor: its frame is what stands still, even where the wheel turned by hand is all that
    /// it is joined to. What only hangs on that wheel goes along with it.
    #[test]
    fn a_wheel_turns_by_hand_on_a_car_without_a_motor() {
        let mut l = kit();
        l.put_virtual("wheel.dat", b"0 Wheel Rim 20 x 30\n3 16 -25 -25 -10 25 25 -10 25 -25 10\n0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20\n".to_vec());
        for xs in [&[0.0f32][..], &[0.0, 80.0], &[0.0, 40.0, 80.0]] {
            let i: Vec<Instance> = [at("frame", 0.0, 0.0, 0.0, 0.0)].into_iter().chain(xs.iter().flat_map(|x| [at("axle", *x, 0.0, -10.0, 0.0), at("wheel", *x, 0.0, -20.0, 0.0)])).collect();
            for hand in 1..i.len() {
                let mut m = Mechanism::new(&mut l, &i, &[hand]).unwrap_or_else(|| panic!("{} axles, part {hand} is held fast", xs.len()));
                run(&mut m, 0.5);
                let turn: Vec<bool> = (0..i.len()).map(|k| (turned(&m, &i, k).abs().to_degrees() - 90.0).abs() < 0.5).collect();
                assert!((0..i.len()).all(|k| turn[k] == (k > 0 && (k - 1) / 2 == (hand - 1) / 2) && turn[k] == m.moves(k)), "{} axles, part {hand}: {turn:?}", xs.len());
            }
            assert!(Mechanism::new(&mut l, &i, &[0]).is_none(), "the frame can't be turned");
        }
        let i = [at("frame", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, -10.0, 0.0), at("crank", 0.0, 0.0, -20.0, 0.0), at("pin", 20.0, 0.0, -30.0, 0.0), at("rod40", 20.0, 0.0, -40.0, 0.0)];
        let m = Mechanism::new(&mut l, &i, &[2]).unwrap();
        assert_eq!([0, 1, 2, 3, 4].map(|k| m.moves(k)), [false, true, true, true, true]);
        assert!(m.together(2, 4), "{}", m.about(&mut l, &i));
    }

    #[test]
    fn a_gear_turns_by_hand_without_a_motor() {
        let mut l = kit();
        l.put_virtual("idler.dat", b"0 Technic Gear 24 Tooth\n3 16 0 0 0 1 0 0 0 1 0\n0 !BC_CONN PinHole 0 0 -10 0 0 1 0 20\n".to_vec());
        let i = [at("frame", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, -10.0, 0.0), at("g8", 0.0, 0.0, -20.0, 0.0), at("pin", 40.0, 0.0, -10.0, 0.0), at("idler", 40.0, 0.0, -20.0, 0.0)];
        assert!(Mechanism::new(&mut l, &i, &[]).is_none(), "nothing turns by itself");
        for (hand, other, far) in [(2, 4, -30.0), (4, 2, -270.0 + 360.0)] {
            let mut m = Mechanism::new(&mut l, &i, &[hand]).expect("a gear turns by hand");
            assert_eq!((m.motors.len(), m.motors[0].by_hand, m.motors[0].part), (1, true, hand));
            run(&mut m, 0.5);
            let (a, b) = (turned(&m, &i, hand).to_degrees(), turned(&m, &i, other).to_degrees());
            assert!((a - 90.0).abs() < 0.5 && (b - far).abs() < 1.5, "{hand}: {a} {b}");
            let (pin, idler) = (turned(&m, &i, 3), turned(&m, &i, 4));
            assert!(pin.abs() < 0.01 || (pin - idler).abs() < 0.01, "the pin stays in its hole or goes along with the gear: {pin} {idler}");
        }
        assert!(Mechanism::new(&mut l, &i, &[0]).is_none(), "the frame can't be turned");
    }

    #[test]
    fn lines_about_what_turns_are_read() {
        // Without a line the name tells: a continuous servo goes round and round.
        let hole = "0 !BC_CONN AxleHole 0 0 0 0 0 1 0 20";
        let mut l = lib(&[("a", &format!("Some Continuous Servo\n{hole}")), ("b", &format!("Some Servo\n{hole}"))]);
        assert_eq!([rings(&mut l, "a.dat")[0].kind, rings(&mut l, "b.dat")[0].kind], [Kind::Motor, Kind::Servo]);
        // The Geekservos count from 0 to 360 and are built at 180, by file name or by the description they came with.
        l.put_virtual("nezha-servo.dat", b"0 Nezha Servo\n3 16 0 0 0 1 0 0 0 1 0\n".to_vec());
        l.put_virtual("other-file.dat", "0 单个舵机模型\n3 16 0 0 0 1 0 0 0 1 0\n".as_bytes().to_vec());
        l.put_virtual("geekservo2.dat", b"0 Electric Servo Motor  5 x  3 x  3\n3 16 0 0 0 1 0 0 0 1 0\n".to_vec());
        for n in ["nezha-servo", "other-file", "geekservo2"] {
            assert_eq!(rings(&mut l, &format!("{n}.dat")).iter().map(|r| (r.kind, r.dial)).collect::<Vec<_>>(), [(Kind::Servo, Some([0.0, 360.0, 180.0]))], "{n}");
        }
        let g = Ring::read("spur 24  0 0 1  0 0 2  30").unwrap();
        assert_eq!((g.kind, g.teeth, g.at, g.axis, g.radius), (Kind::Spur, 24.0, Vec3::Z, Vec3::Z, 30.0));
        assert_eq!(Ring::read("servo 1 2 3  1 0 0").map(|r| (r.kind, r.at)), Some((Kind::Servo, Vec3::new(1.0, 2.0, 3.0))));
        for bad in ["", "spur", "spur 24 0 0 0 0 0 1", "motor 0 0 0 0 0 0", "wheel 1 2 3 4 5 6", "spur 24 0 0 0 0 0 nan 30"] {
            assert!(Ring::read(bad).is_none(), "{bad}");
        }
    }
}
