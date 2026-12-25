//! Moving models: motors turn what is connected to them. Parts that hold each other fast are one body.
//! Pins, axles in round holes, hinges and balls are joints between bodies, and gears pass a turn on.
//! Every step looks for the motion that keeps all joints together, so cranks, rods and claws follow the
//! way they are built, and a motor whose parts are locked stalls. The model itself is never changed.

use crate::obstacles::Obstacles;
use crate::ldraw::{gear_teeth, is_tyre, norm_name, part_extras, placed, tyres_on_wheels, Conn, ConnKind, Instance, Library};
use eframe::egui;
use glam::{DMat4, DQuat, DVec3, IVec3, Mat4, Vec3};
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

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

/// What turns in a part: as listed for it, else read from its name.
pub fn rings(lib: &mut Library, name: &str) -> Vec<Ring> {
    let (n, g) = (norm_name(name), lib.part(name));
    // By its file name or its own description, which follows in brackets when it was given an English name.
    let own = g.desc.trim();
    let first = own.strip_suffix(')').and_then(|d| Some(d.split_once(" (")?.1)).unwrap_or(own);
    if let Some(x) = [n.trim_end_matches(".dat"), own, first].iter().filter_map(|k| part_extras().get(*k)).find(|x| !x.turns.is_empty()) {
        return x.turns.clone();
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

/// Whether a part turns with an axle (gears, wheels, the axle itself) and doesn't hold one.
fn goes_round(desc: &str) -> bool {
    let d = desc.trim_start_matches(['~', '=', '_', ' ']);
    let d = d.strip_prefix("Technic ").unwrap_or(d);
    d.starts_with("Wedge Belt") || d.split_whitespace().next().is_some_and(|w| ["Axle", "Pin", "Bush", "Gear", "Wheel", "Worm"].contains(&w)) || is_tyre(d)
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
    slides: bool,
    drive: Option<usize>,
}

/// Two rings of teeth that meet, each in its body's own frame.
#[derive(Clone)]
struct Mesh {
    body: [usize; 2],
    ring: [Ring; 2],
}

/// How far a motor can turn from how the model is built until its parts are held or run into others: whole degrees
/// each way, and the part that is in the way there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Free {
    pub from: f64,
    pub to: f64,
    pub stops: [Option<usize>; 2],
}

#[derive(Clone)]
pub struct Motor {
    /// The number of its part.
    pub part: usize,
    pub servo: bool,
    /// No motor at all: the user turns that part.
    pub by_hand: bool,
    /// What it is told: on or off, turns a minute (below 0: the other way round), and from which angle
    /// to which a servo turns (degrees; `built` is how the model is built).
    pub on: bool,
    pub speed: f64,
    pub from: f64,
    pub to: f64,
    /// The angle it stands at as the model is built: 0, but a servo with a dial of its own counts from another.
    pub built: f64,
    /// The first and the last angle of a servo's dial.
    pub dial: Option<(f64, f64)>,
    /// How far it can turn, once that is worked out.
    pub free: Option<Free>,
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
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    Fast,
    Turns,
    Ball,
    /// The first part's motor turns the second one.
    Driven(usize),
}

/// Which parts are connected and how. `out`: each motor's output lines.
fn links(lib: &mut Library, inst: &[Instance], out: &[(usize, usize, Ring)]) -> Vec<Link> {
    const CELL: f32 = 20.0;
    let cell = |p: Vec3| (p / CELL).floor().as_ivec3();
    let conns: Vec<Vec<Conn>> = inst
        .iter()
        .map(|i| {
            // A cable hangs on what it is plugged into; it holds nothing.
            if crate::flex::is_flex(&i.name) {
                return vec![];
            }
            let g = lib.part(&i.name);
            [placed(&g.conns, &i.m), placed(&g.holes, &i.m)].concat()
        })
        .collect();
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
                        if q <= p || !c.kind.mates(o.kind) || !done.insert((p, k, q, j)) {
                            continue;
                        }
                        if !(if c.kind.axial() { c.joins_axially(o) } else { c.pos.distance(o.pos) < 1.5 }) {
                            continue;
                        }
                        // The line of the one that goes in: a slot's holes lie beside it.
                        let (male, female) = if o.kind.male() { ((q, o), (p, c)) } else { ((p, c), (q, o)) };
                        let (at, axis) = (male.1.pos, male.1.axis);
                        let how = match (male.1.kind, female.1.kind) {
                            (ConnKind::Axle, ConnKind::AxleHole) => {
                                let turns = |part: usize| out.iter().find(|m| m.1 == part && on_line(m.2.at, m.2.axis, at, axis)).map(|m| m.0);
                                match (turns(female.0), turns(male.0)) {
                                    (Some(m), _) => {
                                        found.push(Link { parts: [female.0, male.0], how: How::Driven(m), at, axis, loose: false });
                                        continue;
                                    }
                                    (_, Some(m)) => {
                                        found.push(Link { parts: [male.0, female.0], how: How::Driven(m), at, axis, loose: false });
                                        continue;
                                    }
                                    _ => How::Fast,
                                }
                            }
                            // A head is held by its neck.
                            (a, _) if crate::figures::NECK.contains(&a) => How::Fast,
                            (a, _) if a.axial() || a.pivot() && !a.keyed() => if a.ball() { How::Ball } else { How::Turns },
                            _ => How::Fast,
                        };
                        found.push(Link { parts: [p, q], how, at, axis, loose: male.1.kind == ConnKind::Axle && how == How::Turns });
                    }
                }
            }
        }
    }
    // A tyre goes along with its wheel, and so does what is glued.
    found.extend(tyres_on_wheels(lib, inst).into_iter().chain(crate::glue::pairs(inst)).map(|(t, w)| Link { parts: [t, w], how: How::Fast, at: inst[w].m.w_axis.truncate(), axis: Vec3::ZERO, loose: false }));
    found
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
        (Worm | Rack, Worm | Rack) | (Motor | Servo, _) | (_, Motor | Servo) => false,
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

impl Mechanism {
    /// How the parts in `inst` can move, or None when nothing turns anything. `hands`: the parts that the user
    /// turns, as if each had a motor.
    pub fn new(lib: &mut Library, inst: &[Instance], hands: &[usize]) -> Option<Mechanism> {
        // What turns, in the world.
        let mut teeth: Vec<(usize, Ring)> = Vec::new();
        let mut motors: Vec<Motor> = Vec::new();
        let mut out: Vec<(usize, usize, Ring)> = Vec::new();
        for (p, i) in inst.iter().enumerate() {
            for r in rings(lib, &i.name) {
                let r = Ring { at: i.m.transform_point3(r.at), axis: i.m.transform_vector3(r.axis).normalize_or_zero(), ..r };
                if r.drives() {
                    out.push((motors.len(), p, r));
                    let servo = r.kind == Kind::Servo;
                    motors.push(Motor::new(p, servo, r.dial));
                } else {
                    teeth.push((p, r));
                }
            }
        }
        let mut links = links(lib, inst, &out);
        let mut of: Vec<usize> = (0..inst.len()).collect();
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
        let big: Vec<f32> = inst
            .iter()
            .map(|i| {
                let b = lib.part(&i.name).body();
                if goes_round(&lib.description(&i.name)) { 0.0 } else { (b.max - b.min).max(Vec3::ZERO).element_product() }
            })
            .collect();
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
                if l.how != How::Ball && !slide && !v.iter().any(|x| on_line(x.0, x.1, l.at, l.axis)) {
                    v.push((l.at, l.axis));
                }
                for (me, other) in [(a, b), (b, a)] {
                    let x = about.entry(me).or_insert_with(|| (l.at, l.axis, true, HashSet::new()));
                    x.2 &= l.how == How::Turns && !slide && on_line(x.0, x.1, l.at, l.axis);
                    x.3.insert(other);
                }
            }
            let n = size(&mut of);
            let geared: HashSet<usize> = meshes.iter().flat_map(|&(a, b)| [teeth[a].0, teeth[b].0]).chain(hands.iter().copied()).map(|p| root(&mut of, p)).collect();
            let two = lines.iter().filter(|x| x.1.len() > 1).map(|x| *x.0).min();
            // (but not the frame that a wheel turned by hand is on: the biggest that such a wheel is joined to)
            let turned: HashSet<usize> = hands.iter().map(|p| root(&mut of, *p)).collect();
            let mut bulk = vec![0.0f32; of.len()];
            for (k, b) in big.iter().enumerate() {
                bulk[root(&mut of, k)] += b;
            }
            let stands = |k: usize, on: &HashSet<usize>| on.iter().all(|h| turned.contains(h) && about[h].3.iter().all(|o| bulk[*o] <= bulk[k]));
            let idle = about.iter().filter(|(k, x)| x.2 && !geared.contains(k) && !stands(**k, &x.3)).map(|(k, x)| (n[*k], *k, *x.3.iter().max_by_key(|o| (n[**o], **o)).unwrap())).min();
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
        for [a, b] in links.iter().filter(|l| l.how != How::Fast).map(|l| l.parts).chain(meshes.iter().map(|&(a, b)| [teeth[a].0, teeth[b].0])) {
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
        for k in 0..inst.len() {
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
        // What moves: all that a motor reaches. (What hangs together stands together: see `solve_in_place`.)
        let mut moving: Vec<usize> = Vec::new();
        for l in links.iter().filter(|l| matches!(l.how, How::Driven(_))) {
            let [a, b] = l.parts.map(|p| root(&mut of, p));
            if a != b {
                reach(a, &frames, &mut moving);
                reach(b, &frames, &mut moving);
            }
        }
        let sliding: Vec<bool> = links.iter().map(|l| slides(&mut of, l)).collect();
        let nth: HashMap<usize, usize> = moving.iter().enumerate().map(|(n, b)| (*b, n + 1)).collect();
        let of: Vec<usize> = (0..inst.len()).map(|k| nth.get(&root(&mut of, k)).copied().unwrap_or(0)).collect();
        let mut bodies: Vec<Body> = (0..=moving.len()).map(|_| Body { pos: DVec3::ZERO, rot: DQuat::IDENTITY, from: DVec3::ZERO }).collect();
        for (k, b) in bodies.iter_mut().enumerate().skip(1) {
            let own: Vec<DVec3> = inst.iter().zip(&of).filter(|x| *x.1 == k).map(|x| x.0.m.w_axis.truncate().as_dvec3()).collect();
            b.pos = own.iter().sum::<DVec3>() / own.len() as f64;
            b.from = b.pos;
        }
        let own = |k: usize, p: Vec3| p.as_dvec3() - bodies[k].pos;
        let mut joints: Vec<Joint> = Vec::new();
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
            let same = |j: &Joint| (j.a, j.b, j.drive) == (a, b, drive) && j.ball == (l.how == How::Ball) && on_line(j.at[0].as_vec3(), j.axis[0].as_vec3(), at[0].as_vec3(), axis.as_vec3());
            if !joints.iter().any(same) {
                joints.push(Joint { a, b, at, axis: [axis; 2], ball: l.how == How::Ball, slides, drive });
            }
        }
        let meshes: Vec<Mesh> = meshes
            .iter()
            .map(|&(a, b)| (teeth[a], teeth[b]))
            .map(|(x, y)| ([of[x.0], of[y.0]], [x.1, y.1]))
            .filter(|(body, _)| body[0] != body[1])
            .map(|(body, ring)| Mesh { body, ring: [0, 1].map(|k| Ring { at: own(body[k], ring[k].at).as_vec3(), ..ring[k] }) })
            .collect();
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
                for other in meshes.iter().filter(|x| x.body.contains(&b)).map(|x| x.body[0] + x.body[1] - b) {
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
        motors.iter().any(|m| m.on).then(|| {
            let walls = Obstacles::new(lib, inst, &of, &bodies.iter().map(|b| b.from).collect::<Vec<_>>());
            Mechanism { bodies, of, joints, meshes, motors, walls: Some(Arc::new(walls)), restrict: false, rested: false }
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
            x.on = true;
        }
        for (side, way) in [-1.0, 1.0].into_iter().enumerate() {
            m.reset();
            let want: Vec<f64> = (0..m.motors.len()).map(|j| if j == k { way } else { 0.0 }).collect();
            let mut angle = 0.0f64;
            while angle < TAU - 1e-6 {
                if stop() {
                    return None;
                }
                let v = m.solve(&want);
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
        self.of.get(k).is_some_and(|b| *b > 0)
    }

    /// How many bodies move.
    pub fn moving(&self) -> usize {
        self.bodies.len() - 1
    }

    /// Where part `k` is now that stands at `m` in the model.
    pub fn placed(&self, k: usize, m: &Mat4) -> Mat4 {
        match self.of.get(k).copied().unwrap_or(0) {
            0 => *m,
            b => {
                let b = &self.bodies[b];
                (DMat4::from_rotation_translation(b.rot, b.pos) * DMat4::from_translation(-b.from) * m.as_dmat4()).as_mat4()
            }
        }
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
    }

    /// Lets the motors run for `dt` seconds.
    pub fn step(&mut self, dt: f64) {
        let mut left = dt.clamp(0.0, 0.25);
        let walls = self.walls.clone().filter(|_| self.restrict);
        // What a motor has run into may be gone when something else has moved.
        if !self.rested {
            self.motors.iter_mut().for_each(|m| m.against = None);
        }
        self.rested = true;
        for _ in 0..200 {
            if left <= 1e-6 {
                return;
            }
            let mut want: Vec<f64> = self.motors.iter().map(|m| m.wanted()).collect();
            // A servo doesn't go past its last angle.
            for (m, w) in self.motors.iter().zip(&mut want).filter(|x| x.0.servo) {
                let (low, high) = m.allowed();
                let room = |end: f64| ((end - m.built).to_radians() - m.angle) / left;
                *w = w.clamp(room(low).min(0.0), room(high).max(0.0));
            }
            for (m, w) in self.motors.iter_mut().zip(&mut want).filter(|x| x.0.against.is_some()) {
                if *w * m.pushed > 0.0 { *w = 0.0 } else { m.against = None }
            }
            let mut v = self.solve(&want);
            // A motor that its parts hold doesn't go on pushing at them.
            let now: Vec<Option<f64>> = (0..self.motors.len()).map(|k| self.speed_of(k, &v)).collect();
            for (k, m) in self.motors.iter_mut().enumerate() {
                if let Some(now) = now[k].filter(|_| want[k].abs() > 1e-3) {
                    m.stalled = now.abs() < 0.5 * want[k].abs();
                }
            }
            if self.motors.iter().zip(&mut want).filter(|(m, _)| m.stalled).map(|(_, w)| *w = 0.0).count() > 0 {
                v = self.solve(&want);
            }
            let mut h = self.stride(&v, left, walls.is_some());
            if let Some(w) = &walls
                && let Some((_, other)) = w.hit(&self.moved(&v, h))
            {
                // The one motor without which there is room stops, or all when it takes more than one.
                let running: Vec<usize> = (0..want.len()).filter(|k| want[*k].abs() > 1e-3).collect();
                let frees = |k: &&usize| {
                    let without: Vec<f64> = want.iter().enumerate().map(|(j, x)| if j == **k { 0.0 } else { *x }).collect();
                    w.hit(&self.moved(&self.solve(&without), h)).is_none()
                };
                let one = running.iter().find(frees).filter(|_| running.len() > 1).copied();
                h = if running.is_empty() { h } else { self.room(w, &v, h) };
                for k in one.map_or(running, |k| vec![k]) {
                    (self.motors[k].against, self.motors[k].pushed) = (Some(other), want[k]);
                }
            }
            self.go(&v, h);
            self.rested &= v.iter().all(|b| (b.0.length() + b.1.length()) * h < 1e-6);
            for k in 0..self.motors.len() {
                let now = self.speed_of(k, &v).unwrap_or(0.0);
                let m = &mut self.motors[k];
                m.angle += now * h;
                if !m.stalled {
                    m.swing += m.pace() * h;
                }
            }
            left -= h;
        }
    }

    /// How fast motor `k` turns what is on it, at these speeds of the bodies (None: nothing is).
    fn speed_of(&self, k: usize, v: &[(DVec3, DVec3)]) -> Option<f64> {
        let on: Vec<f64> = self.joints.iter().filter(|j| j.drive == Some(k)).map(|j| (v[j.b].1 - v[j.a].1).dot(self.bodies[j.a].rot * j.axis[0])).collect();
        (!on.is_empty()).then(|| on.iter().sum::<f64>() / on.len() as f64)
    }

    /// The motion (each body's speed and turning) that comes nearest to what the motors want while every
    /// joint stays together: weighted least squares, the joints far heavier than the motors.
    fn solve(&self, want: &[f64]) -> Vec<(DVec3, DVec3)> {
        /// Turning counts as moving at this distance (LDU), so that both weigh alike.
        const ARM: f64 = 40.0;
        /// How fast (1/s) a joint that has come apart a little goes together again.
        const PULL: f64 = 12.0;
        let n = self.moving() * 6;
        let (mut a, mut y) = (vec![0.0f64; n * n], vec![0.0f64; n]);
        // One wish: how it changes with the speed and the turning of each of two bodies, what it should be
        // and how much it weighs.
        let mut add = |parts: [(usize, DVec3, DVec3); 2], want: f64, weight: f64| {
            let mut row = [(0usize, 0.0f64); 12];
            let mut len = 0;
            for (b, v, w) in parts {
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
                add([(j.a, e, (ra - gap + to).cross(e)), (j.b, -e, -rb.cross(e))], -PULL * gap.dot(e), 1.0);
            }
            if j.ball {
                continue;
            }
            for e in [u, v] {
                add([(j.a, DVec3::ZERO, e * ARM), (j.b, DVec3::ZERO, -e * ARM)], PULL * ARM * na.cross(nb).dot(e), 1.0);
            }
            // What nothing turns sticks a little, as real pins do: a motor hung on one doesn't swing about it.
            // A motor that is off gives way like one, and a hand is stronger than any motor.
            let (speed, weight) = j.drive.filter(|m| self.motors[*m].on).map_or((0.0, 1e-9), |m| (want[m] * ARM, if self.motors[m].by_hand { 1e-2 } else { 1e-4 }));
            add([(j.b, DVec3::ZERO, na * ARM), (j.a, DVec3::ZERO, -na * ARM)], speed, weight);
        }
        for m in &self.meshes {
            let r = [0, 1].map(|k| {
                let b = m.body[k];
                (place(b, m.ring[k].at.as_dvec3()), place(b, m.ring[k].axis.as_dvec3()), m.ring[k].radius as f64)
            });
            let c = [0, 1].map(|k| self.bodies[m.body[k]].pos + r[k].0);
            let kinds = [m.ring[0].kind, m.ring[1].kind];
            if let Some(w) = kinds.iter().position(|k| *k == Kind::Worm) {
                // The thread pushes the gear's rim along the worm: one tooth a turn.
                let g = 1 - w;
                let to = c[w] - c[g];
                let rim = r[g].0 + (to - r[g].1 * to.dot(r[g].1) - r[w].1 * to.dot(r[w].1)).normalize_or_zero() * r[g].2;
                let lead = 1.25;
                add([(m.body[g], r[w].1, rim.cross(r[w].1)), (m.body[w], -r[w].1, r[w].1 * lead - r[w].0.cross(r[w].1))], 0.0, 1.0);
                continue;
            }
            if let Some(k) = kinds.iter().position(|k| *k == Kind::Rack) {
                let g = 1 - k;
                let to = c[k] - c[g];
                let rim = r[g].0 + (to - r[g].1 * to.dot(r[g].1) - r[k].1 * to.dot(r[k].1)).normalize_or_zero() * r[g].2;
                let at = self.bodies[m.body[g]].pos + rim - self.bodies[m.body[k]].pos;
                add([(m.body[g], r[k].1, rim.cross(r[k].1)), (m.body[k], -r[k].1, -at.cross(r[k].1))], 0.0, 1.0);
                continue;
            }
            // Where the pitch circles touch both rims move alike.
            let across = |k: usize| {
                let to = c[1 - k] - c[k];
                (to - r[k].1 * to.dot(r[k].1)).normalize_or_zero()
            };
            let side = [if kinds[1] == Kind::Internal { -1.0 } else { 1.0 }, if kinds[0] == Kind::Internal { -1.0 } else { 1.0 }];
            let t = r[0].1.cross(across(0)).normalize_or_zero();
            let rim = [0, 1].map(|k| r[k].0 + across(k) * r[k].2 * side[k]);
            add([(m.body[0], t, rim[0].cross(t)), (m.body[1], -t, -rim[1].cross(t))], 0.0, 1.0);
        }
        // What nothing holds stays where it is.
        for k in 0..n {
            a[k * n + k] += 1e-10;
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
        Motor { part, servo, by_hand: false, on: true, speed: if servo { 20.0 } else { 30.0 }, from: built - 45.0, to: built + 45.0, built, dial, free: None, angle: 0.0, stalled: false, against: None, pushed: 0.0, kept: false, swing: 0.0 }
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

    /// How fast a servo goes through its to and fro (radians a second), so that it is at its speed in the middle.
    fn pace(&self) -> f64 {
        if self.on { self.speed * TAU / 60.0 / self.between().1.max(0.02) } else { 0.0 }
    }

    /// The middle of a servo's way and how far it goes to either side of it (radians).
    fn between(&self) -> (f64, f64) {
        let (low, high) = self.allowed();
        let [from, to] = [self.from, self.to].map(|a| a.max(low).min(high) - self.built);
        ((from + to).to_radians() / 2.0, (to - from).to_radians().abs() / 2.0)
    }

    /// How fast it would turn now (radians a second).
    fn wanted(&self) -> f64 {
        match (self.on, self.servo) {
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
}

/// How far each motor can turn is worked out beside the program: with many parts it takes a while.
struct Search {
    found: Arc<Mutex<Vec<(usize, Free)>>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Search {
    fn start(mech: &Mechanism) -> Search {
        let (found, stop) = (Arc::<Mutex<Vec<(usize, Free)>>>::default(), Arc::<AtomicBool>::default());
        let (mech, out, halt) = (mech.clone(), found.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            for k in (0..mech.motors.len()).filter(|k| mech.turns(*k)) {
                match mech.free(k, &|| halt.load(Ordering::Relaxed)) {
                    Some(f) => out.lock().unwrap().push((k, f)),
                    None => return,
                }
            }
        });
        Search { found, stop, thread: Some(thread) }
    }

    /// Hands over what is found; whether there is more to come.
    fn tell(&mut self, motors: &mut [Motor]) -> bool {
        let done = self.thread.as_ref().is_none_or(|t| t.is_finished());
        for (k, f) in self.found.lock().unwrap().drain(..) {
            motors[k].free = Some(f);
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
            self.tools.motion = Some(Motion { key, hands: vec![], mech: None, playing: false, drawn: false, search: None });
            self.find_motion();
        }
        self.tools.motion.as_mut().unwrap()
    }

    /// Works out how the model moves, from the start; the motors keep what they were told.
    fn find_motion(&mut self) {
        let Some(m) = &mut self.tools.motion else { return };
        let before = m.mech.take();
        m.mech = Mechanism::new(&mut self.lib, &self.instances, &m.hands);
        for x in m.mech.iter_mut().flat_map(|m| &mut m.motors) {
            if let Some(o) = before.iter().flat_map(|b| &b.motors).find(|o| (o.part, o.by_hand) == (x.part, x.by_hand)) {
                (x.on, x.servo, x.speed, x.from, x.to) = (o.on, o.servo, o.speed, o.from, o.to);
            }
        }
        m.search = m.mech.as_ref().map(Search::start);
        m.drawn = false;
        self.mesh_dirty = true;
    }

    /// Whether part `k` moves in the Movement tool.
    pub fn in_motion(&self, k: usize) -> bool {
        self.tools.tool == crate::tools::Tool::Motion && self.tools.motion.as_ref().and_then(|m| m.mech.as_ref()).is_some_and(|m| m.moves(k))
    }

    /// Lets the model move on by `dt` seconds if it is playing. Returns its moving parts where they are now
    /// when they have to be drawn again.
    pub fn run_motion(&mut self, dt: f32) -> Option<Vec<Instance>> {
        let dirty = self.mesh_dirty;
        let restrict = self.tools.stop_at_parts;
        let m = self.motion();
        if let Some(mech) = &mut m.mech {
            if mech.restrict != restrict {
                mech.set_restrict(restrict);
                m.drawn = false;
            }
            if m.search.as_mut().is_some_and(|s| !s.tell(&mut mech.motors)) {
                m.search = None;
            }
        }
        if m.playing && let Some(mech) = &mut m.mech {
            mech.step(dt as f64);
            m.drawn = false;
        }
        if std::mem::replace(&mut m.drawn, true) && !dirty {
            return None;
        }
        let mech = self.tools.motion.as_ref()?.mech.as_ref();
        let at = |(k, i): (usize, &Instance)| mech.filter(|m| m.moves(k) && self.visible(i)).map(|m| Instance { m: m.placed(k, &i.m), ..i.clone() });
        Some(self.instances.iter().enumerate().filter_map(at).collect())
    }

    /// A click with the Movement tool: turns that part as if by hand, or lets go of it.
    pub fn motion_click(&mut self, p: egui::Pos2) {
        let (o, d) = self.ray_at(p);
        self.motion();
        // The parts are where they have moved to.
        let still = self.instances.clone();
        if let Some(m) = self.tools.motion.as_ref().and_then(|m| m.mech.as_ref()) {
            for (k, i) in self.instances.iter_mut().enumerate() {
                i.m = m.placed(k, &i.m);
            }
        }
        let hit = self.pick_instance(o, d);
        self.instances = still;
        if let Some((k, _)) = hit {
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
        let motors: Vec<(usize, bool, Ways)> = self.tools.motion.iter().flat_map(|m| &m.mech).flat_map(|m| &m.motors).map(|m| (m.part, m.by_hand, ways(m))).collect();
        let mut called = |p: usize| crate::ldraw::shown_name(&self.instances[p].name, &self.lib.description(&self.instances[p].name));
        // What is in its way at either end, and what it has run into.
        let in_way: Vec<[Option<String>; 3]> = motors.iter().map(|m| m.2.map(|p| p.map(&mut called))).collect();
        let names: Vec<String> = motors
            .into_iter()
            .map(|(p, by_hand, _)| {
                let name = called(p);
                if by_hand { format!("{name} ({})", t("by hand")) } else { name }
            })
            .collect();
        let mut stop = self.tools.stop_at_parts;
        let m = self.tools.motion.as_mut().unwrap();
        ui.horizontal_wrapped(|ui| {
            let Some(mech) = &mut m.mech else {
                ui.label(t("Click a gear, a wheel or an axle to turn it. A motor turns by itself what sits on its axle."));
                return;
            };
            if ui.button(if m.playing { t("Pause") } else { t("Play") }).clicked() {
                m.playing = !m.playing;
            }
            if ui.button(t("Back to start")).clicked() {
                mech.reset();
                (m.playing, m.drawn) = (false, false);
            }
            ui.checkbox(&mut stop, t("Stop at other parts")).on_hover_text(t("On: what moves stops where another part is in its way. Off: moving parts go through others."));
            for k in (0..names.len()).filter(|k| mech.turns(*k) || mech.motors[*k].stalled || mech.motors[*k].against.is_some()).collect::<Vec<_>>() {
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
                    }
                });
                if x.stalled || x.against.is_some() {
                    let why = in_way[k][2].as_ref().map_or(t("The parts on it hold it fast").to_string(), |p| format!("{} {p}", t("In its way:")));
                    ui.colored_label(egui::Color32::from_rgb(240, 90, 70), t("blocked")).on_hover_text(why);
                }
            }
            ui.separator();
            ui.weak(t("Click a gear, a wheel or an axle to turn it by hand."));
        });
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

    fn lib(parts: &[(&str, &str)]) -> Library {
        let mut l = Library::new(None);
        for (n, t) in parts {
            l.put_virtual(&format!("{n}.dat"), format!("0 {t}\n3 16 0 0 0 1 0 0 0 1 0\n").into_bytes());
        }
        l
    }

    /// Parts used below: an axle 80 long, plates and beams along x with round holes, and a motor with a stud
    /// that holds it to the frame.
    fn kit() -> Library {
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

    fn at(name: &str, x: f32, y: f32, z: f32, turn: f32) -> Instance {
        Instance { line: 0, step: 0, m: Mat4::from_translation(Vec3::new(x, y, z)) * Mat4::from_rotation_z(turn), color: 0, name: format!("{name}.dat"), glow: None, glue: None }
    }

    /// How far part `k` has turned about z (radians), and where its point `p` is.
    fn turned(m: &Mechanism, i: &[Instance], k: usize) -> f32 {
        let d = m.placed(k, &i[k].m) * i[k].m.inverse();
        d.x_axis.y.atan2(d.x_axis.x)
    }

    fn run(m: &mut Mechanism, seconds: f64) {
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
    fn solid(a: [i32; 3], b: [i32; 3]) -> String {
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
