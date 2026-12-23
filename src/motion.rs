//! Moving models: motors turn what is connected to them. Parts that hold each other fast are one body.
//! Pins, axles in round holes, hinges and balls are joints between bodies, and gears pass a turn on.
//! Every step looks for the motion that keeps all joints together, so cranks, rods and claws follow the
//! way they are built, and a motor whose parts are locked stalls. The model itself is never changed.

use crate::ldraw::{gear_teeth, norm_name, part_extras, placed, Conn, ConnKind, Instance, Library};
use glam::{DMat4, DQuat, DVec3, IVec3, Mat4, Vec3};
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A gear that meets others side by side.
    Spur,
    /// One that meets others side by side and at a right angle (double bevel, crown and knob wheels).
    Double,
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
#[derive(Clone, Copy, Debug)]
pub struct Ring {
    pub kind: Kind,
    pub teeth: f32,
    pub at: Vec3,
    pub axis: Vec3,
    pub radius: f32,
}

impl Ring {
    /// `spur 24  0 0 0  0 0 1  30` (teeth, middle, axis, pitch radius) or `motor 0 0 0  0 0 1`.
    pub fn read(text: &str) -> Option<Ring> {
        let mut t = text.split_whitespace();
        let kind = match t.next()? {
            "spur" => Kind::Spur,
            "double" | "crown" | "knob" => Kind::Double,
            "bevel" => Kind::Bevel,
            "worm" => Kind::Worm,
            "rack" => Kind::Rack,
            "internal" => Kind::Internal,
            "motor" => Kind::Motor,
            "servo" => Kind::Servo,
            _ => return None,
        };
        let f: Vec<f32> = t.map(|v| v.parse().ok().filter(|v: &f32| v.is_finite())).collect::<Option<_>>()?;
        let (teeth, at, radius) = match (kind, f.len()) {
            (Kind::Motor | Kind::Servo, 6) => (0.0, 0, 0.0),
            (Kind::Motor | Kind::Servo, _) => return None,
            (_, 8) => (f[0], 1, f[7]),
            _ => return None,
        };
        let axis = Vec3::from_slice(&f[at + 3..]).try_normalize()?;
        Some(Ring { kind, teeth, at: Vec3::from_slice(&f[at..]), axis, radius })
    }

    fn drives(&self) -> bool {
        matches!(self.kind, Kind::Motor | Kind::Servo)
    }
}

/// What turns in a part: as listed for it, else read from its name.
pub fn rings(lib: &mut Library, name: &str) -> Vec<Ring> {
    let (n, g) = (norm_name(name), lib.part(name));
    if let Some(x) = [n.trim_end_matches(".dat"), g.desc.trim()].iter().filter_map(|k| part_extras().get(*k)).find(|x| !x.turns.is_empty()) {
        return x.turns.clone();
    }
    let d = g.desc.to_lowercase();
    let holes: Vec<Conn> = g.conns.iter().filter(|c| matches!(c.kind, ConnKind::AxleHole | ConnKind::PinHole)).copied().collect();
    if let (Some(t), Some(h)) = (gear_teeth(&g.desc), holes.first()) {
        let mid = |c: &Conn| c.pos + c.axis * ((c.lo + c.hi) / 2.0);
        let at = holes.iter().filter(|c| c.axis.dot(h.axis).abs() > 0.99).map(mid).sum::<Vec3>() / holes.iter().filter(|c| c.axis.dot(h.axis).abs() > 0.99).count() as f32;
        return vec![Ring { kind: if d.contains("double bevel") { Kind::Double } else { Kind::Spur }, teeth: t as f32, at, axis: h.axis, radius: 1.25 * t as f32 }];
    }
    let kind = if d.contains("servo") { Kind::Servo } else { Kind::Motor };
    if !(d.contains("motor") || kind == Kind::Servo) {
        return vec![];
    }
    let mut out: Vec<Ring> = Vec::new();
    for c in g.conns.iter().filter(|c| c.kind == ConnKind::AxleHole) {
        if !out.iter().any(|r| on_line(r.at, r.axis, c.pos, c.axis)) {
            out.push(Ring { kind, teeth: 0.0, at: c.pos, axis: c.axis, radius: 0.0 });
        }
    }
    out
}

/// Whether two lines (a point and a direction each) are the same one.
fn on_line(p: Vec3, d: Vec3, q: Vec3, e: Vec3) -> bool {
    let off = q - p;
    d.dot(e).abs() > 0.99 && (off - d * off.dot(d)).length() < 2.5
}

struct Body {
    /// Its place and turn now, and where it stood at the start.
    pos: DVec3,
    rot: DQuat,
    from: DVec3,
}

/// Two bodies that turn about a line (or, for a ball, a point) they share, and may slide along it. `drive`:
/// the motor in body `a` that turns `b`.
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
struct Mesh {
    body: [usize; 2],
    ring: [Ring; 2],
}

pub struct Motor {
    /// The motor's part: its line in the model and its number among the parts.
    pub line: usize,
    pub part: usize,
    pub servo: bool,
    /// What it is told: on or off, turns a minute (below 0: the other way round), and how far a servo
    /// turns to either side (degrees).
    pub on: bool,
    pub speed: f64,
    pub reach: f64,
    /// How far it has turned (radians), and whether its parts hold it.
    pub angle: f64,
    pub stalled: bool,
    /// How far a servo is on its way to and fro (radians, a whole one being a turn).
    swing: f64,
}

pub struct Mechanism {
    /// Body 0 is the one that stands still.
    bodies: Vec<Body>,
    /// The body of each part.
    of: Vec<usize>,
    joints: Vec<Joint>,
    meshes: Vec<Mesh>,
    pub motors: Vec<Motor>,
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
                            (a, _) if a.axial() || a.pivot() && !a.keyed() => if a.ball() { How::Ball } else { How::Turns },
                            _ => How::Fast,
                        };
                        found.push(Link { parts: [p, q], how, at, axis, loose: male.1.kind == ConnKind::Axle && how == How::Turns });
                    }
                }
            }
        }
    }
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
        (Worm, Spur | Double) => {
            let (across, beside) = (off.dot(nb).abs(), (off - nb * off.dot(nb)).cross(na).length());
            dot < 0.05 && across < 8.0 && (beside - ra - rb).abs() < 3.0 && off.dot(na).abs() < 30.0
        }
        (Spur | Double, Worm) => meet(b, a),
        // A rack lies along the gear's rim.
        (Rack, Spur | Double) => {
            let flat = off - nb * off.dot(nb);
            dot < 0.05 && off.dot(nb).abs() < 10.0 && ((flat - na * flat.dot(na)).length() - rb).abs() < 4.0 && flat.dot(na).abs() < 150.0
        }
        (Spur | Double, Rack) => meet(b, a),
        (Rack | Worm, _) | (_, Rack | Worm) => false,
        _ if dot > 0.99 => {
            let along = off.dot(na);
            let apart = (off - na * along).length();
            let want = if a.kind == Internal || b.kind == Internal { (ra - rb).abs() } else { ra + rb };
            let bevels = a.kind == Bevel || b.kind == Bevel || a.kind == Internal && b.kind == Internal;
            !bevels && apart > 1.0 && along.abs() <= 9.0 && (apart - want).abs() <= 2.0
        }
        (Double | Bevel, Double | Bevel) if dot < 0.05 => crossing(ca, na, cb, nb).is_some_and(|o| ((ca - o).length() - rb).abs() < 7.0 && ((cb - o).length() - ra).abs() < 7.0),
        _ => false,
    }
}

impl Mechanism {
    /// How the parts in `inst` can move, or None when no motor turns anything.
    pub fn new(lib: &mut Library, inst: &[Instance]) -> Option<Mechanism> {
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
                    motors.push(Motor { line: i.line, part: p, servo, on: true, speed: if servo { 20.0 } else { 30.0 }, reach: 45.0, angle: 0.0, stalled: false, swing: 0.0 });
                } else {
                    teeth.push((p, r));
                }
            }
        }
        let links = links(lib, inst, &out);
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
            let geared: HashSet<usize> = meshes.iter().flat_map(|&(a, b)| [teeth[a].0, teeth[b].0]).map(|p| root(&mut of, p)).collect();
            let two = lines.iter().filter(|x| x.1.len() > 1).map(|x| *x.0).min();
            let idle = about.iter().filter(|(k, x)| x.2 && !geared.contains(k)).map(|(k, x)| (n[*k], *k, *x.3.iter().max_by_key(|o| (n[**o], **o)).unwrap())).min();
            match two.or(idle.map(|x| (x.1, x.2))) {
                Some((a, b)) => of[a] = b,
                None => break,
            }
        }
        // The biggest body stands still (of equal ones that with a motor in it, or more parts), and so does all
        // that no motor reaches.
        let mut weight: HashMap<usize, (f32, usize, usize)> = HashMap::new();
        for (k, i) in inst.iter().enumerate() {
            let b = lib.part(&i.name).body();
            let w = weight.entry(root(&mut of, k)).or_default();
            *w = (w.0 + (b.max - b.min).max(Vec3::ZERO).element_product(), w.1 + motors.iter().filter(|m| m.part == k).count(), w.2 + 1);
        }
        let frame = *weight.iter().max_by(|a, b| a.1.0.total_cmp(&b.1.0).then((a.1.1, a.1.2).cmp(&(b.1.1, b.1.2))).then(b.0.cmp(a.0)))?.0;
        let mut next: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut todo: Vec<usize> = Vec::new();
        for l in links.iter().filter(|l| l.how != How::Fast) {
            let (a, b) = (root(&mut of, l.parts[0]), root(&mut of, l.parts[1]));
            next.entry(a).or_default().push(b);
            next.entry(b).or_default().push(a);
            if matches!(l.how, How::Driven(_)) && a != b {
                todo.extend([a, b]);
            }
        }
        for &(a, b) in &meshes {
            let (a, b) = (root(&mut of, teeth[a].0), root(&mut of, teeth[b].0));
            next.entry(a).or_default().push(b);
            next.entry(b).or_default().push(a);
        }
        let mut moving: Vec<usize> = Vec::new();
        while let Some(k) = todo.pop() {
            if k != frame && !moving.contains(&k) {
                moving.push(k);
                todo.extend(next.get(&k).into_iter().flatten());
            }
        }
        moving.sort_unstable();
        let sliding: Vec<bool> = links.iter().map(|l| slides(&mut of, l)).collect();
        let of: Vec<usize> = (0..inst.len()).map(|k| moving.binary_search(&root(&mut of, k)).map_or(0, |n| n + 1)).collect();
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
        let meshes = meshes
            .iter()
            .map(|&(a, b)| (teeth[a], teeth[b]))
            .map(|(x, y)| ([of[x.0], of[y.0]], [x.1, y.1]))
            .filter(|(body, _)| body[0] != body[1])
            .map(|(body, ring)| Mesh { body, ring: [0, 1].map(|k| Ring { at: own(body[k], ring[k].at).as_vec3(), ..ring[k] }) })
            .collect();
        // Motors with nothing on them are of no use here.
        for (k, m) in motors.iter_mut().enumerate() {
            m.on = m.stalled || joints.iter().any(|j| j.drive == Some(k));
        }
        motors.iter().any(|m| m.on).then_some(Mechanism { bodies, of, joints, meshes, motors })
    }

    /// Whether motor `m` turns anything.
    pub fn turns(&self, m: usize) -> bool {
        self.joints.iter().any(|j| j.drive == Some(m))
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

    /// Back to how the model is built.
    pub fn reset(&mut self) {
        for b in &mut self.bodies {
            (b.pos, b.rot) = (b.from, DQuat::IDENTITY);
        }
        for m in &mut self.motors {
            (m.angle, m.swing) = (0.0, 0.0);
        }
    }

    /// Lets the motors run for `dt` seconds.
    pub fn step(&mut self, dt: f64) {
        let mut left = dt.clamp(0.0, 0.25);
        // Never more than about 6° at a time, whatever the gears make of it.
        for _ in 0..200 {
            if left <= 1e-6 {
                return;
            }
            let mut want: Vec<f64> = self.motors.iter().map(|m| m.wanted()).collect();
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
            let fastest = v.iter().map(|b| b.1.length()).fold(0.0, f64::max);
            let h = left.min(0.1 / fastest.max(1e-9));
            for (b, (x, w)) in self.bodies.iter_mut().zip(&v).skip(1) {
                b.pos += *x * h;
                b.rot = (DQuat::from_scaled_axis(*w * h) * b.rot).normalize();
            }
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
            if let Some(m) = j.drive {
                add([(j.b, DVec3::ZERO, na * ARM), (j.a, DVec3::ZERO, -na * ARM)], want[m] * ARM, 1e-4);
            }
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
            a[k * n + k] += 1e-8;
        }
        solve_in_place(&mut a, &mut y, n);
        let at = |k: usize| DVec3::from_slice(&y[k..]);
        std::iter::once((DVec3::ZERO, DVec3::ZERO)).chain((0..self.moving()).map(|b| (at(b * 6), at(b * 6 + 3) / ARM))).collect()
    }
}

impl Motor {
    /// How fast a servo goes through its to and fro (radians a second), so that it is at its speed in the middle.
    fn pace(&self) -> f64 {
        if self.on { self.speed * TAU / 60.0 / self.reach.to_radians().max(0.02) } else { 0.0 }
    }

    /// How fast it would turn now (radians a second).
    fn wanted(&self) -> f64 {
        match (self.on, self.servo) {
            (false, _) => 0.0,
            (true, false) => self.speed * TAU / 60.0,
            // Where it should be, and what it is behind.
            (true, true) => self.speed * TAU / 60.0 * self.swing.cos() + 8.0 * (self.reach.to_radians() * self.swing.sin() - self.angle),
        }
    }
}

/// Solves `a` x = `y` for a symmetric positive `a` (n x n, row by row) by Cholesky's method; x replaces `y`.
fn solve_in_place(a: &mut [f64], y: &mut [f64], n: usize) {
    for j in 0..n {
        let d = (a[j * n + j] - (0..j).map(|k| a[j * n + k] * a[j * n + k]).sum::<f64>()).max(1e-12).sqrt();
        a[j * n + j] = d;
        for i in j + 1..n {
            let (head, tail) = a.split_at_mut(i * n);
            let (rj, ri) = (&head[j * n..j * n + j], &mut tail[..=j]);
            ri[j] = (ri[j] - rj.iter().zip(ri.iter()).map(|(x, z)| x * z).sum::<f64>()) / d;
        }
    }
    for i in 0..n {
        y[i] = (y[i] - (0..i).map(|k| a[i * n + k] * y[k]).sum::<f64>()) / a[i * n + i];
    }
    for i in (0..n).rev() {
        y[i] = (y[i] - (i + 1..n).map(|k| a[k * n + i] * y[k]).sum::<f64>()) / a[i * n + i];
    }
}

#[cfg(test)]
mod tests {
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
        let frame = format!("Frame\n0 !BC_CONN AntiStud 0 0 10 0 0 1\n{}", [0, 20, 40, 80, 100].map(hole).concat());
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
        Instance { line: 0, step: 0, m: Mat4::from_translation(Vec3::new(x, y, z)) * Mat4::from_rotation_z(turn), color: 0, name: format!("{name}.dat"), glow: None }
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
        let mut m = Mechanism::new(&mut l, &i).unwrap();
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
        let mut m = Mechanism::new(&mut l, &i).unwrap();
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
            let mut m = Mechanism::new(&mut l, &i).unwrap();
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
        let mut m = Mechanism::new(&mut l, &i).unwrap();
        assert_eq!(m.moving(), 2);
        m.motors[0].speed = 60.0;
        run(&mut m, 2.0);
        let d = m.placed(6, &i[6].m) * i[6].m.inverse();
        assert!((d.x_axis.x.acos().to_degrees() - 30.0).abs() < 0.3, "two turns move two teeth of 24: {} degrees", d.x_axis.x.acos().to_degrees());
        // The thread is a right-hand one: turning that way it draws the rim against its axis.
        assert!(d.transform_vector3(Vec3::NEG_X).z < 0.0, "{d}");

        let i: Vec<Instance> = start.iter().cloned().chain([at("g24", 0.0, 0.0, -20.0, 0.0), at("rail", 0.0, 0.0, 0.0, 0.0), at("3743", 0.0, 34.0, -20.0, 0.0)]).collect();
        let mut m = Mechanism::new(&mut l, &i).unwrap();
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
        let mut m = Mechanism::new(&mut l, &i).unwrap();
        (m.motors[0].speed, m.motors[0].reach) = (60.0, 40.0);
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
    }

    #[test]
    fn lines_about_what_turns_are_read() {
        let g = Ring::read("spur 24  0 0 1  0 0 2  30").unwrap();
        assert_eq!((g.kind, g.teeth, g.at, g.axis, g.radius), (Kind::Spur, 24.0, Vec3::Z, Vec3::Z, 30.0));
        assert_eq!(Ring::read("servo 1 2 3  1 0 0").map(|r| (r.kind, r.at)), Some((Kind::Servo, Vec3::new(1.0, 2.0, 3.0))));
        for bad in ["", "spur", "spur 24 0 0 0 0 0 1", "motor 0 0 0 0 0 0", "wheel 1 2 3 4 5 6", "spur 24 0 0 0 0 0 nan 30"] {
            assert!(Ring::read(bad).is_none(), "{bad}");
        }
    }
}
