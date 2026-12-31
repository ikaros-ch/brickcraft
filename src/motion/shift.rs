//! Gearboxes: a driving ring turns with the joiner it sits on and slides along it. Pushed into a gear that is loose on
//! the same axle it takes that one along. The fork of a lever or a rotary catch, which reach into its groove, push it.

use super::{ARM, How, Joint, Link, Mechanism, breaks, on_line};
use crate::ldraw::{Instance, Library, Places};
use glam::{DVec3, Mat4, Vec3};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    /// It slides on a joiner and turns with it. Its place is the middle of its groove.
    Ring,
    /// What a ring slides on.
    Joiner,
    /// The side of a gear that a ring goes into.
    Socket,
    /// Teeth like those of a ring that always sit in the gear beside them.
    Dogs,
    /// What reaches into a ring's groove and pushes it.
    Fork,
    /// The same, but it pushes as it turns: about an axle beside the ring's.
    Drum,
}

/// How many angles, evenly all round, say how far a drum pushes.
const AROUND: usize = 24;

/// What a part does in a gearbox, in its own frame.
#[derive(Clone, PartialEq, Debug)]
pub struct Shift {
    pub what: What,
    pub at: Vec3,
    /// The way it slides, turns about, opens or pushes.
    pub axis: Vec3,
    /// How far a ring or a joiner reaches to either side, or how far a drum's axle is from the ring's.
    pub size: f32,
    /// A drum: the way its first angle looks, and how far along its axis a ring there is at least, for each angle.
    /// (It goes no further than that of the angle on the other side, the other way.)
    pub zero: Vec3,
    pub low: Vec<f32>,
}

impl Shift {
    /// `ring 0 0 0  0 0 1  20`, `joiner …`, `socket 0 0 10  0 0 1`, `dogs …`, `fork …` or
    /// `drum 0 0 0  0 0 1  1 0 0  40  -3 …` (24 of these).
    pub fn read(text: &str) -> Option<Shift> {
        let mut t = text.split_whitespace();
        let (what, more) = match t.next()? {
            "ring" => (What::Ring, 1),
            "joiner" => (What::Joiner, 1),
            "socket" => (What::Socket, 0),
            "dogs" => (What::Dogs, 0),
            "fork" => (What::Fork, 0),
            "drum" => (What::Drum, 4 + AROUND),
            _ => return None,
        };
        let f: Vec<f32> = t.map(|v| v.parse().ok().filter(|v: &f32| v.is_finite())).collect::<Option<_>>()?;
        if f.len() != 6 + more {
            return None;
        }
        let axis = Vec3::from_slice(&f[3..]).try_normalize()?;
        let (zero, size, low) = match what {
            What::Drum => (Vec3::from_slice(&f[6..]).reject_from_normalized(axis).try_normalize()?, f[9], f[10..].to_vec()),
            _ => (Vec3::ZERO, f.get(6).copied().unwrap_or(0.0), vec![]),
        };
        (size >= 0.0).then(|| Shift { what, at: Vec3::from_slice(&f), axis, size, zero, low })
    }

    fn moved(&self, m: &Mat4) -> Shift {
        let turn = |v: Vec3| m.transform_vector3(v).normalize_or_zero();
        Shift { at: m.transform_point3(self.at), axis: turn(self.axis), zero: turn(self.zero), ..self.clone() }
    }
}

/// How deep a ring's teeth go into a gear, from where on they take it along, and how far a ring slides at most where
/// nothing is beside it.
const DEEP: f32 = 10.0;
const HOLDS: f32 = 4.0;
const FREE: f32 = 20.0;
/// How far a fork may be beside the middle of the groove and from its axis.
const BESIDE: f32 = 3.5;
const REACH: f32 = 24.0;
/// How many ways of being in gear are looked at, and in what steps a servo is turned to find its gears.
const WAYS: usize = 32;
const SWEEP: f64 = 0.035;

/// A ring on its joiner as the model is built, with the numbers of all parts it has to do with.
pub(super) struct Found {
    pub ring: usize,
    pub joiner: usize,
    pub at: Vec3,
    pub axis: Vec3,
    /// How far it can slide.
    range: [f32; 2],
    /// The gears it can go into: on which side, and from where on they turn with it.
    grips: Vec<(usize, f32, f32)>,
    /// What pushes it.
    pushers: Vec<(usize, Shift)>,
}

impl Found {
    pub fn grips(&self) -> impl Iterator<Item = usize> + '_ {
        self.grips.iter().map(|g| g.0)
    }

    /// The gears that it is in as the model is built.
    pub fn held(&self) -> impl Iterator<Item = usize> + '_ {
        self.grips.iter().filter(|g| g.2 <= 0.0).map(|g| g.0)
    }

    /// The parts that move when it does, or that it moves.
    pub fn others(&self) -> impl Iterator<Item = usize> + '_ {
        self.grips.iter().map(|g| g.0).chain(self.pushers.iter().map(|p| p.0))
    }
}

/// What the parts of the model do in gearboxes, in the world.
fn all(lib: &mut Library, inst: &[Instance]) -> Vec<(usize, Shift)> {
    let mut out = Vec::new();
    for (k, i) in inst.iter().enumerate() {
        let (n, at) = lib.moved_to(&i.name);
        if let Some(x) = lib.extra(&n, |x| !x.shifts.is_empty()) {
            let there = i.m * at * Places::Studio.to(lib.places(), &n);
            out.extend(x.shifts.iter().map(|s| (k, s.moved(&there))));
        }
    }
    out
}

/// The rings that sit on a joiner.
pub(super) fn find(lib: &mut Library, inst: &[Instance]) -> Vec<Found> {
    let all = all(lib, inst);
    let of = |what: What| all.iter().filter(move |s| s.1.what == what);
    let mut out = Vec::new();
    for (ring, r) in of(What::Ring) {
        let along = |p: Vec3| (p - r.at).dot(r.axis);
        let on = |s: &Shift| on_line(s.at, s.axis, r.at, r.axis);
        let under = of(What::Joiner).filter(|(_, j)| on(j) && along(j.at).abs() < j.size + r.size).min_by(|a, b| along(a.1.at).abs().total_cmp(&along(b.1.at).abs()));
        let Some((joiner, _)) = under else { continue };
        let mut grips = Vec::new();
        let mut range = [0.0f32; 2];
        for (side, way) in [(0, -1.0f32), (1, 1.0)] {
            let near = of(What::Socket).filter(|(k, s)| k != ring && on(s) && s.axis.dot(r.axis) * way < 0.0).map(|(k, s)| (*k, along(s.at) * way - r.size));
            let near = near.filter(|(_, gap)| (-DEEP - 2.0..FREE).contains(gap)).min_by(|a, b| a.1.total_cmp(&b.1));
            let far = match near {
                Some((gear, gap)) => {
                    grips.push((gear, way, gap + HOLDS));
                    gap + DEEP
                }
                None => wall(lib, inst, r, way, &[*ring, *joiner]),
            };
            range[side] = far.max(0.0) * way;
        }
        let mut pushers: Vec<(usize, Shift)> = of(What::Fork).filter(|(_, f)| f.axis.dot(r.axis).abs() > 0.8 && along(f.at).abs() < BESIDE && (f.at - r.at).reject_from_normalized(r.axis).length() < REACH).cloned().collect();
        pushers.extend(of(What::Drum).filter(|(_, d)| d.axis.dot(r.axis).abs() > 0.99 && along(d.at).abs() < DEEP + BESIDE && ((d.at - r.at).reject_from_normalized(r.axis).length() - d.size).abs() < 3.0).cloned());
        out.push(Found { ring: *ring, joiner: *joiner, at: r.at, axis: r.axis, range, grips, pushers });
    }
    out
}

/// How far a ring can slide one way until it is at another part.
fn wall(lib: &mut Library, inst: &[Instance], r: &Shift, way: f32, own: &[usize]) -> f32 {
    let mut far = FREE;
    for (_, i) in inst.iter().enumerate().filter(|x| !own.contains(&x.0)) {
        let d = lib.description(&i.name);
        // (axles go through it, cables give way)
        if d.trim_start_matches("Technic ").starts_with("Axle") || crate::flex::is_flex(&i.name) {
            continue;
        }
        let g = lib.part(&i.name);
        if g.missing || g.tris.is_empty() {
            continue;
        }
        let b = g.body().transformed(&i.m);
        let near = b.corners().map(|c| (c - r.at).dot(r.axis) * way).into_iter().fold(f32::MAX, f32::min);
        let there = r.at + r.axis * way * (near + 1.0);
        if near > r.size - 2.0 && there.distance(there.clamp(b.min, b.max)) < 12.0 {
            far = far.min(near - r.size);
        }
    }
    far
}

/// Puts the rings among what is connected: each turns with its joiner and slides on it, whatever else is said about the
/// two. An extension turns with the gear that its teeth are in.
pub(super) fn join(lib: &mut Library, inst: &[Instance], links: &mut Vec<Link>) {
    for f in find(lib, inst) {
        // (what is glued has no line)
        links.retain(|l| l.axis == Vec3::ZERO || !l.parts.contains(&f.ring));
        links.push(Link { parts: [f.joiner, f.ring], how: How::Splined, at: f.at, axis: f.axis, loose: false, holds: breaks::holds(crate::ldraw::ConnKind::Axle, false), tips: breaks::tips(crate::ldraw::ConnKind::Axle) });
    }
    let all = all(lib, inst);
    for (a, dogs) in all.iter().filter(|s| s.1.what == What::Dogs) {
        let gear = all.iter().find(|(b, s)| b != a && s.what == What::Socket && s.at.distance(dogs.at) < 3.0 && s.axis.dot(dogs.axis) < -0.99);
        if let Some((b, _)) = gear {
            links.push(Link { parts: [*a, *b], how: How::Fast, at: dogs.at, axis: dogs.axis, loose: false, holds: breaks::holds(crate::ldraw::ConnKind::Axle, true), tips: breaks::tips(crate::ldraw::ConnKind::Axle) });
        }
    }
}

/// A ring that slides on its joiner.
#[derive(Clone)]
pub(super) struct Shifter {
    pub part: usize,
    /// Its joint: what it slides on, and the ring.
    pub joint: usize,
    range: [f64; 2],
    pub grips: Vec<Grip>,
    pub pushers: Vec<Pusher>,
}

/// A gear beside a ring, which turns with it once the ring has gone so far that way.
#[derive(Clone)]
pub(super) struct Grip {
    pub part: usize,
    pub body: usize,
    way: f64,
    from: f64,
}

/// What pushes a ring: a fork's tip, or a drum with how far it pushes for each angle.
#[derive(Clone)]
pub(super) struct Pusher {
    pub part: usize,
    pub body: usize,
    at: DVec3,
    axis: DVec3,
    zero: DVec3,
    low: Vec<f64>,
    /// How far beside it the ring is as the model is built.
    rest: f64,
}

/// How the speed and the turning of two bodies go into something.
pub(super) type Row = [(usize, DVec3, DVec3); 2];

/// How fast that goes at these speeds.
pub(super) fn pace(row: &Row, v: impl Fn(usize) -> (DVec3, DVec3)) -> f64 {
    row.iter().map(|r| { let (x, w) = v(r.0); x.dot(r.1) + w.dot(r.2) }).sum()
}

/// How many teeth a gear has.
pub fn teeth(lib: &mut Library, name: &str) -> Option<u32> {
    super::rings(lib, name).iter().map(|r| r.teeth as u32).find(|t| *t > 0)
}

/// How a ring stands: the numbers of its part, of the gears it can go into and of the one it is in, and what pushes it.
#[derive(Clone, PartialEq, Debug)]
pub struct InGear {
    pub ring: usize,
    pub gears: Vec<usize>,
    pub now: Option<usize>,
    pub by: Vec<usize>,
}

impl Mechanism {
    /// Finds everything of `found` again among the bodies and joints. `rings`: the joint of each ring's part.
    pub(super) fn set_shifters(&mut self, found: Vec<Found>, rings: &[(usize, usize)]) {
        for f in found {
            let Some(&(part, joint)) = rings.iter().find(|r| r.0 == f.ring) else { continue };
            let own = |body: usize, p: Vec3| p.as_dvec3() - self.bodies[body].from;
            let shaft = self.joints[joint].a;
            let grips: Vec<Grip> = f.grips.iter().map(|&(p, way, from)| Grip { part: p, body: self.of[p], way: way as f64, from: from as f64 }).filter(|g| g.body != self.joints[joint].b).collect();
            let pushers = f.pushers.iter().map(|(p, s)| Pusher { part: *p, body: self.of[*p], at: own(self.of[*p], s.at), axis: s.axis.as_dvec3(), zero: s.zero.as_dvec3(), low: s.low.iter().map(|x| *x as f64).collect(), rest: 0.0 });
            let pushers = pushers.filter(|p| p.body != self.joints[joint].b).collect();
            // Out of gear a gear drags nothing along, however little sits on the axle.
            let line = (f.at, f.axis);
            for j in &mut self.joints {
                let two = [j.a, j.b];
                let (at, axis) = (self.bodies[j.a].from + j.at[0], j.axis[0]);
                j.runs |= j.drive.is_none() && !j.slides && two.contains(&shaft) && grips.iter().any(|g| two.contains(&g.body)) && on_line(at.as_vec3(), axis.as_vec3(), line.0, line.1);
            }
            let mut s = Shifter { part, joint, range: f.range.map(f64::from), grips, pushers };
            let middles: Vec<DVec3> = self.bodies.iter().map(|b| b.pos).collect();
            for k in 0..s.pushers.len() {
                let p = &s.pushers[k];
                let off = match p.low.is_empty() {
                    true => self.pushed(&s, p, &middles).1,
                    // (a drum that is built past what it can do begins there)
                    false => self.drummed(&s, p, &middles).iter().zip([1.0, -1.0]).map(|(x, way)| x.1.min(0.0) * way).sum(),
                };
                s.pushers[k].rest = off;
            }
            self.shifters.push(s);
        }
    }

    /// How far a joint has slid from how it is built.
    pub(super) fn slid(&self, j: &Joint) -> f64 {
        let (a, b) = (&self.bodies[j.a], &self.bodies[j.b]);
        (b.pos + b.rot * j.at[1] - a.pos - a.rot * j.at[0]).dot(a.rot * j.axis[0])
    }

    /// The gear that the ring of shifter `n` is in.
    pub(super) fn gripped(&self, n: usize) -> Option<&Grip> {
        let s = &self.shifters[n];
        if let Some(told) = &self.told {
            return told.get(n).copied().flatten().and_then(|g| s.grips.get(g));
        }
        let x = self.slid(&self.joints[s.joint]);
        s.grips.iter().find(|g| x * g.way >= g.from)
    }

    /// All ways in which its rings can be in gears or out of them, none in any first (one way without rings).
    pub(super) fn ways(&self) -> Vec<Vec<Option<usize>>> {
        let mut out = vec![vec![]];
        for s in &self.shifters {
            let one = || std::iter::once(None).chain((0..s.grips.len()).map(Some));
            out = one().flat_map(|g| out.iter().map(move |w: &Vec<Option<usize>>| w.iter().copied().chain([g]).collect())).take(WAYS).collect();
        }
        out
    }

    /// Turns motor `k` alone to that angle (radians from how it is built), bit by bit, as far as it goes.
    pub(super) fn sweep(&mut self, k: usize, to: f64, mut each: impl FnMut(&Mechanism, f64)) {
        let left = to - self.motors[k].angle;
        let way = if left < 0.0 { -1.0 } else { 1.0 };
        let want: Vec<f64> = (0..self.motors.len()).map(|j| if j == k { way } else { 0.0 }).collect();
        while (to - self.motors[k].angle) * way > 1e-6 {
            let v = self.settle(&want, 0.05).0;
            let speed = self.speed_of(k, &v).unwrap_or(0.0) * way;
            if speed < 0.5 {
                break;
            }
            let h = SWEEP.min((to - self.motors[k].angle).abs()) / speed;
            self.go(&v, h);
            self.motors[k].angle += way * speed * h;
            each(self, self.motors[k].angle);
        }
    }

    /// Where servo `k` has to turn to (radians from how it is built) for each gear that it can put in and to be out of
    /// gear, from one end of its way to the other, and the gears that are in there. Empty when it pushes no ring.
    pub fn stops(&self, k: usize) -> Vec<(f64, Vec<usize>)> {
        use std::f64::consts::PI;
        let motor = &self.motors[k];
        if !motor.servo || self.shifters.iter().all(|s| s.pushers.is_empty()) {
            return vec![];
        }
        let (low, high) = motor.knows();
        let ends = [low, high].map(|a| (a - motor.built).to_radians().clamp(-PI, PI));
        let stands = |m: &Mechanism, angle: f64| {
            let slid: Vec<f64> = m.shifters.iter().map(|s| m.slid(&m.joints[s.joint])).collect();
            (angle, slid, (0..m.shifters.len()).map(|n| m.gripped(n).map(|g| g.part)).collect::<Vec<_>>())
        };
        let mut all = Vec::new();
        for (end, way) in ends.into_iter().zip([-1.0, 1.0]) {
            let mut m = self.clone();
            m.reset();
            m.told = None;
            let mut side = Vec::new();
            m.sweep(k, way * end.abs(), |m, angle| side.push(stands(m, angle)));
            if way < 0.0 {
                side.reverse();
                side.push(stands(&self.at_rest(), 0.0));
            }
            all.extend(side);
        }
        let moved = |n: usize| all.iter().map(|a| a.1[n]).fold(f64::MIN, f64::max) - all.iter().map(|a| a.1[n]).fold(f64::MAX, f64::min);
        let rings: Vec<usize> = (0..self.shifters.len()).filter(|n| moved(*n) > 1.0).collect();
        // The best place of each stretch: the deepest in a gear, and as far from both as can be.
        let good = |a: &(f64, Vec<f64>, Vec<Option<usize>>)| rings.iter().map(|n| {
            let [from, to] = self.shifters[*n].range;
            let off = (a.1[*n] - (from + to) / 2.0).abs();
            if a.2[*n].is_some() { off } else { -off }
        }).sum::<f64>();
        let mut out: Vec<(f64, Vec<usize>)> = Vec::new();
        for run in all.chunk_by(|a, b| a.2 == b.2) {
            let best = run.iter().map(good).fold(f64::MIN, f64::max);
            let near: Vec<f64> = run.iter().filter(|a| good(a) > best - 0.7).map(|a| a.0).collect();
            let gears: Vec<usize> = rings.iter().filter_map(|n| run[0].2[*n]).collect();
            // (a catch leaves the ring in for a while: as soon as it is)
            let at = match gears.is_empty() {
                true => (near[0] + near[near.len() - 1]) / 2.0,
                false => near.iter().copied().min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap(),
            };
            out.push((at, gears));
        }
        if out.iter().all(|s| s.1.is_empty()) { vec![] } else { out }
    }

    /// As the model is built.
    fn at_rest(&self) -> Mechanism {
        let mut m = self.clone();
        m.reset();
        m.told = None;
        m
    }

    /// How its rings stand.
    pub fn in_gear(&self) -> Vec<InGear> {
        self.shifters.iter().enumerate().map(|(n, s)| InGear { ring: s.part, gears: s.grips.iter().map(|g| g.part).collect(), now: self.gripped(n).map(|g| g.part), by: s.pushers.iter().map(|p| p.part).collect() }).collect()
    }

    /// How two bodies turn against each other about the line of joint `j`, the first of them its own.
    pub(super) fn alike(&self, j: &Joint, a: usize, b: usize) -> Row {
        let n = self.bodies[j.a].rot * j.axis[0] * ARM;
        [(b, DVec3::ZERO, n), (a, DVec3::ZERO, -n)]
    }

    /// How fast the ring slides. `mid`: the point of each body whose speed counts.
    pub(super) fn slides(&self, s: &Shifter, mid: &[DVec3]) -> Row {
        let j = &self.joints[s.joint];
        let n = self.bodies[j.a].rot * j.axis[0];
        let p = self.bodies[j.b].pos + self.bodies[j.b].rot * j.at[1];
        [(j.b, n, (p - mid[j.b]).cross(n)), (j.a, -n, -(p - mid[j.a]).cross(n))]
    }

    /// How fast the ring goes past a fork, and how far it has.
    pub(super) fn pushed(&self, s: &Shifter, p: &Pusher, mid: &[DVec3]) -> (Row, f64) {
        let j = &self.joints[s.joint];
        let n = self.bodies[j.a].rot * j.axis[0];
        let b = &self.bodies[p.body];
        let tip = b.pos + b.rot * p.at;
        let ring = self.bodies[j.b].pos + self.bodies[j.b].rot * j.at[1];
        ([(j.b, n, (tip - mid[j.b]).cross(n)), (p.body, -n, -(tip - mid[p.body]).cross(n))], (ring - tip).dot(n) - p.rest)
    }

    /// The same for either side of a drum's ridge: how fast the ring goes away from it, and how much room is left.
    fn drummed(&self, s: &Shifter, p: &Pusher, mid: &[DVec3]) -> [(Row, f64); 2] {
        let j = &self.joints[s.joint];
        let b = &self.bodies[p.body];
        let ring = self.bodies[j.b].pos + self.bodies[j.b].rot * j.at[1];
        let (n, zero) = (b.rot * p.axis, b.rot * p.zero);
        let off = ring - b.pos - b.rot * p.at;
        let along = off.dot(n);
        let out = off - n * along;
        let (far, d) = (out.length().max(1.0), out.normalize_or_zero());
        let each = std::f64::consts::TAU / p.low.len() as f64;
        // Where the ridge is at an angle, and how fast it goes on from there.
        let at = |angle: f64| {
            let x = angle.rem_euclid(std::f64::consts::TAU) / each;
            let k = (x as usize).min(p.low.len() - 1);
            let (from, to) = (p.low[k], p.low[(k + 1) % p.low.len()]);
            (from + (to - from) * (x - k as f64), (to - from) / each)
        };
        let angle = d.dot(n.cross(zero)).atan2(d.dot(zero));
        let (low, high) = (at(angle), at(angle + std::f64::consts::PI));
        let side = |way: f64, (edge, slope): (f64, f64)| {
            let e = (n - n.cross(d) * (way * slope / far)) * way;
            ([(j.b, e, (ring - mid[j.b]).cross(e)), (p.body, -e, -(ring - mid[p.body]).cross(e))], (along - p.rest) * way - edge)
        };
        [side(1.0, low), side(-1.0, high)]
    }

    /// Everything that a ring can only do up to a point: how fast it goes away from that, and how far it still is.
    pub(super) fn limits(&self, mid: &[DVec3]) -> Vec<(Row, f64)> {
        let mut out = Vec::new();
        for s in &self.shifters {
            let (row, x) = (self.slides(s, mid), self.slid(&self.joints[s.joint]));
            out.push((row, x - s.range[0]));
            out.push((row.map(|(b, v, w)| (b, -v, -w)), s.range[1] - x));
            for p in s.pushers.iter().filter(|p| !p.low.is_empty()) {
                out.extend(self.drummed(s, p, mid));
            }
        }
        out
    }

    /// The rings and gears that turn alike now.
    pub(super) fn coupled(&self) -> Vec<Row> {
        (0..self.shifters.len()).filter_map(|n| self.gripped(n).map(|g| (&self.joints[self.shifters[n].joint], g))).map(|(j, g)| self.alike(j, j.b, g.body)).collect()
    }

    /// The rings that forks are in, each with how far it is from where the fork has it.
    pub(super) fn forked(&self, mid: &[DVec3]) -> Vec<(Row, f64)> {
        self.shifters.iter().flat_map(|s| s.pushers.iter().filter(|p| p.low.is_empty()).map(|p| self.pushed(s, p, mid))).collect()
    }

    /// The bodies of rings and of what they have to do with.
    pub(super) fn meets(&self) -> impl Iterator<Item = [usize; 2]> + '_ {
        self.shifters.iter().flat_map(|s| s.grips.iter().map(|g| g.body).chain(s.pushers.iter().map(|p| p.body)).map(|b| [self.joints[s.joint].b, b]))
    }
}

#[cfg(test)]
pub mod tests {
    use super::super::tests::{at, lib, solid};
    use super::*;
    use crate::motion::drive::Car;
    use crate::ldraw::{Instance, Library};
    use glam::{Mat4, Vec3};

    /// Where the parts of `gearbox` are in its list.
    pub const MOTOR: usize = 1;
    pub const SERVO: usize = 2;
    const DRIVER: usize = 5;
    const RING: usize = 7;
    const JOINER: usize = 8;
    const LOW: usize = 9;
    const HIGH: usize = 10;
    const LEVER: usize = 11;

    fn turned_y(i: Instance) -> Instance {
        Instance { m: i.m * Mat4::from_rotation_y(std::f32::consts::PI), ..i }
    }

    /// Gearboxes: the numbers are those of the real parts, their shapes are boxes.
    pub fn kit() -> Library {
        let hole = |x: i32, y: i32| [-60, 60].map(|z| format!("0 !BC_CONN PinHole {x} {y} {} 0 0 1 0 8\n", z - 4)).concat();
        let across = [-30, 22].map(|x| format!("0 !BC_CONN PinHole {x} -40 0 1 0 0 0 8\n")).concat();
        let gear = |r: i32| solid([-r, -r, -10], [r, r, 10]);
        lib(&[
            ("case", &format!("Case\n{}{}{}{}{}{across}0 !BC_CONN AntiStud 40 0 64 0 0 1\n0 !BC_CONN AntiStud 30 -40 0 1 0 0\n0 !BC_CONN AntiStud 0 -40 -90 0 0 1\n", solid([-60, -120, -64], [240, -90, 64]), hole(0, 0), hole(40, 0), hole(0, -40), hole(200, 0))),
            ("motor", &format!("Test Motor\n{}0 !BC_CONN Stud 0 0 10 0 0 -1\n0 !BC_CONN AxleHole 0 0 10 0 0 1 0 20", solid([-10, -20, 12], [10, 8, 30]))),
            ("servo", &format!("Test Servo\n{}0 !BC_CONN Stud 0 0 0 -1 0 0\n0 !BC_CONN AxleHole 0 0 0 1 0 0 0 20", solid([2, -10, -10], [20, 10, 10]))),
            ("motorservo", &format!("Test Servo\n{}0 !BC_CONN Stud 0 0 10 0 0 -1\n0 !BC_CONN AxleHole 0 0 0 0 0 1 0 45", solid([-10, -20, 0], [10, 8, 30]))),
            ("long", "Axle\n0 !BC_CONN Axle 0 0 -120 0 0 1 0 240"),
            ("short", "Axle\n0 !BC_CONN Axle 0 0 -75 0 0 1 0 157"),
            ("across", "Axle\n0 !BC_CONN Axle -32 0 0 1 0 0 0 78"),
            ("g8", &format!("Technic Gear  8 Tooth\n{}0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20", gear(7))),
            ("g16", &format!("Technic Gear 16 Tooth\n{}0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20", gear(14))),
            ("6542b", &format!("Technic Gear 16 Tooth with Clutch Smooth\n{}0 !BC_CONN PinHole 0 0 -10 0 0 1 0 20", gear(14))),
            ("18946", &format!("Technic Gear 16 Tooth with Clutch on Both Sides\n{}0 !BC_CONN PinHole 0 0 -10 0 0 1 0 20", gear(14))),
            ("2471", &format!("Technic Gear 24 Tooth with Clutch on Both Sides\n{}0 !BC_CONN PinHole 0 0 -10 0 0 1 0 20", gear(21))),
            ("6538b", &format!("Technic Axle Joiner Offset\n{}0 !BC_CONN AxleHole 0 0 -20 0 0 1 0 40", solid([-6, -6, -20], [6, 6, 20]))),
            ("26287", &format!("Technic Axle Joiner  3L\n{}0 !BC_CONN AxleHole 0 0 -30 0 0 1 0 60", solid([-6, -6, -30], [6, 6, 30]))),
            ("6539", &format!("Technic Transmission Driving Ring\n{}", solid([-13, -13, -20], [13, 13, 20]))),
            ("18947", &format!("Technic Transmission Driving Ring  3L\n{}", solid([-12, -12, -28], [12, 12, 28]))),
            ("32187", &format!("Technic Transmission Driving Ring Extension\n{}0 !BC_CONN PinHole 0 0 -20 0 0 1 0 28", solid([-12, -12, -18], [12, 12, 9]))),
            ("6641", &format!("Technic Transmission Changeover Catch\n{}{}0 !BC_CONN AxleHole -10 0 -20 1 0 0 0 20", solid([-10, -9, -30], [10, 9, 6]), solid([-10, -4, -46], [10, 4, -30]))),
            // (its middle is where Stud.io has it)
            ("35188", &format!("Technic Changeover Rotary Catch\n{}0 !BC_CONN AxleHole 0 -27.55 -15 0 0 1 0 30", solid([-20, -48, -5], [20, -8, 5]))),
            ("wheel", &format!("Wheel 80 with Tyre\n{}0 !BC_CONN AxleHole 0 0 -8 0 0 1 0 16", (0..24).map(|k| {
                let p = |k: i32| (k as f32 / 24.0 * std::f32::consts::TAU).sin_cos();
                let ((a, b), (c, d)) = (p(k), p(k + 1));
                [-8, 8].map(|z| format!("3 16 0 0 {z} {} {} {z} {} {} {z}\n", 40.0 * a, 40.0 * b, 40.0 * c, 40.0 * d)).concat()
            }).collect::<String>())),
        ])
    }

    /// The lever's fork points down at the ring from 40 above it, on an axle that runs across.
    fn lever() -> Instance {
        Instance { m: Mat4::from_cols(Vec3::X.extend(0.0), Vec3::Z.extend(0.0), Vec3::NEG_Y.extend(0.0), Vec3::new(0.0, -60.0, 0.0).extend(1.0)), ..at("6641", 0.0, 0.0, 0.0, 0.0) }
    }

    /// A car with two gears: its motor turns a shaft with 16 and 8 teeth, these turn 16 and 24 teeth that are loose on
    /// the rear axle, and a servo on a lever pushes the ring between them into either.
    pub fn gearbox() -> (Library, Vec<Instance>) {
        let mut i = vec![
            at("case", 0.0, 0.0, 0.0, 0.0),
            at("motor", 40.0, 0.0, 54.0, 0.0),
            at("servo", 30.0, -40.0, 0.0, 0.0),
            at("long", 0.0, 0.0, 0.0, 0.0),
            at("short", 40.0, 0.0, 0.0, 0.0),
            at("g16", 40.0, 0.0, -30.0, 0.0),
            at("g8", 40.0, 0.0, 30.0, 0.0),
            at("6539", 0.0, 0.0, 0.0, 0.0),
            at("6538b", 0.0, 0.0, 0.0, 0.0),
            at("6542b", 0.0, 0.0, -30.0, 0.0),
            at("2471", 0.0, 0.0, 30.0, 0.0),
            lever(),
            at("across", 0.0, -40.0, 0.0, 0.0),
            at("long", 200.0, 0.0, 0.0, 0.0),
        ];
        i.extend([[0.0, 100.0], [0.0, -100.0], [200.0, 100.0], [200.0, -100.0]].map(|[x, z]| at("wheel", x, 0.0, z, 0.0)));
        (kit(), i.into_iter().enumerate().map(|(line, i)| Instance { line, ..i }).collect())
    }

    /// How far part `k` has turned about z (degrees), and slid along it.
    fn gone(m: &Mechanism, i: &[Instance], k: usize) -> (f32, f32) {
        let d = m.placed(k, &i[k].m) * i[k].m.inverse();
        (d.x_axis.y.atan2(d.x_axis.x).to_degrees(), m.placed(k, &i[k].m).w_axis.z - i[k].m.w_axis.z)
    }

    fn run(m: &mut Mechanism, seconds: f64) {
        (0..(seconds * 60.0).round() as i32).for_each(|_| m.step(1.0 / 60.0));
    }

    /// Tells the servo to go to an angle and the motor to rest meanwhile, then lets the motor turn 90 degrees. Returns
    /// how far the ring slid, and how far the motor's shaft and the wheels' axle turned.
    fn in_gear(m: &mut Mechanism, i: &[Instance], angle: f64) -> (f32, f32, f32) {
        let of = |m: &Mechanism, p: usize| m.motors.iter().position(|x| x.part == p).unwrap();
        let (motor, servo) = (of(m, MOTOR), of(m, SERVO));
        (m.motors[servo].from, m.motors[servo].to, m.motors[servo].speed) = (angle, angle, 60.0);
        m.motors[motor].speed = 0.0;
        run(m, 1.5);
        let was = [DRIVER, JOINER].map(|k| gone(m, i, k).0);
        m.motors[motor].speed = 60.0;
        run(m, 0.25);
        let by = [(DRIVER, was[0]), (JOINER, was[1])].map(|(k, was)| (gone(m, i, k).0 - was + 540.0).rem_euclid(360.0) - 180.0);
        (gone(m, i, RING).1, by[0], by[1])
    }

    /// Out of gear the wheels stand still while everything the motor turns goes round; pushed into a gear the ring takes
    /// it along, and the axle turns as fast as that one does.
    #[test]
    fn a_servo_changes_gear() {
        let (mut l, i) = gearbox();
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        let about = m.about(&mut l, &i);
        assert!(m.motors.iter().any(|x| x.part == SERVO && x.servo), "{about}");
        let (slid, motor, wheels) = in_gear(&mut m, &i, 0.0);
        assert!(slid.abs() < 0.1 && (motor.abs() - 90.0).abs() < 1.0 && wheels.abs() < 1.0, "neutral: {slid} {motor} {wheels} {about}");
        let one = in_gear(&mut m, &i, 27.0);
        let two = in_gear(&mut m, &i, -27.0);
        let (low, high) = if one.0 < 0.0 { (one, two) } else { (two, one) };
        assert!((low.0 + 10.0).abs() < 0.3 && (low.2 + low.1).abs() < 1.5, "16 on 16 teeth: {low:?} {about}");
        assert!((high.0 - 10.0).abs() < 0.3 && (high.2 + high.1 / 3.0).abs() < 1.5, "8 on 24 teeth: {high:?} {about}");
        // And out again.
        let (slid, _, wheels) = in_gear(&mut m, &i, 0.0);
        assert!(slid.abs() < 0.5 && wheels.abs() < 1.0, "{slid} {wheels}");
        // The ring keeps to its joiner and the gears stay in place.
        assert!([LOW, HIGH].iter().all(|k| gone(&m, &i, *k).1.abs() < 0.1) && m.apart() < 0.5, "{}", m.apart());
    }

    /// A gear is as far as the ring goes: then the lever is held, and the servo is told so.
    #[test]
    fn a_ring_stops_in_its_gear() {
        let (mut l, i) = gearbox();
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        for restrict in [false, true] {
            m.set_restrict(restrict);
            let (slid, _, _) = in_gear(&mut m, &i, 80.0);
            let servo = m.motors.iter().position(|x| x.part == SERVO).unwrap();
            assert!((slid.abs() - 10.0).abs() < 0.3 && (m.motors[servo].angle.to_degrees() - 27.0).abs() < 2.0 && m.motors[servo].stalled, "{slid} {}", m.motors[servo].angle.to_degrees());
            m.reset();
            let free = m.free(servo, &|| false).unwrap();
            assert!((free.from + 27.0).abs() < 2.5 && (free.to - 27.0).abs() < 2.5, "{free:?}");
            m.reset();
        }
    }

    /// Without a servo the lever is pushed with the mouse, and stays where it was let go.
    #[test]
    fn a_lever_is_pushed_by_hand() {
        let (mut l, mut i) = gearbox();
        i[SERVO] = at("wheel", 900.0, 0.0, 0.0, 0.0);
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        let top = Vec3::new(0.0, -66.0, 0.0);
        assert!(m.grab(LEVER, 0, top), "{}", m.about(&mut l, &i));
        m.pull(top + Vec3::Z * 40.0);
        (0..60).for_each(|_| m.give(1.0 / 60.0));
        assert!((gone(&m, &i, RING).1 + 10.0).abs() < 0.5, "{}", gone(&m, &i, RING).1);
        m.let_go();
        m.motors.iter_mut().for_each(|x| x.speed = 60.0);
        run(&mut m, 0.25);
        assert!((gone(&m, &i, RING).1 + 10.0).abs() < 0.5 && (gone(&m, &i, JOINER).0.abs() - 90.0).abs() < 1.5, "{:?}", gone(&m, &i, JOINER));
    }

    /// A ring that a rotary catch pushes, whose narrow side is on it as it is built.
    fn rotary() -> Vec<Instance> {
        vec![
            at("case", 0.0, 0.0, 0.0, 0.0),
            at("long", 0.0, 0.0, 0.0, 0.0),
            at("18947", 0.0, 0.0, 0.0, 0.0),
            at("26287", 0.0, 0.0, 0.0, 0.0),
            at("18946", 0.0, 0.0, -40.0, 0.0),
            at("18946", 0.0, 0.0, 40.0, 0.0),
            at("35188", -27.55, -40.0, 0.0, 90f32.to_radians()),
            at("short", 0.0, -40.0, 0.0, 0.0),
            at("short", 40.0, 0.0, 0.0, 0.0),
            at("g16", 40.0, 0.0, -40.0, 0.0),
            at("g16", 40.0, 0.0, 40.0, 0.0),
        ]
    }

    /// A rotary catch pushes the ring one way and the other as it turns: in gear, out, in the other one and out again.
    #[test]
    fn a_rotary_catch_pushes_the_ring_to_and_fro() {
        let (mut l, _) = gearbox();
        let i = rotary();
        let mut m = Mechanism::new(&mut l, &i, &[6, 9]).unwrap();
        let of = |m: &Mechanism, p: usize| m.motors.iter().position(|x| x.part == p).unwrap();
        let (catch, motor) = (of(&m, 6), of(&m, 9));
        let mut ways = vec![];
        for quarter in 0..4 {
            (m.motors[catch].speed, m.motors[motor].speed) = (0.0, 60.0);
            let was = gone(&m, &i, 3).0;
            run(&mut m, 0.1);
            let by = (gone(&m, &i, 3).0 - was).abs();
            let slid = gone(&m, &i, 2).1;
            assert!(if quarter % 2 == 0 { slid.abs() <= 3.5 && by < 1.0 } else { (slid.abs() - 10.0).abs() < 1.0 && (by - 36.0).abs() < 1.5 }, "after {quarter} quarters: {slid}, turned {by} {}", m.about(&mut l, &i));
            ways.push(slid);
            (m.motors[catch].speed, m.motors[motor].speed) = (60.0, 0.0);
            run(&mut m, 0.25);
            assert!(!m.motors[catch].stalled);
        }
        assert!(ways[1] * ways[3] < 0.0, "{ways:?}");
    }

    /// The gearbox car on the floor.
    fn car() -> Car {
        let (mut l, i) = gearbox();
        Car::new(&mut l, &i, &Default::default()).unwrap()
    }

    /// Lets the servo go to an angle (degrees) and then the motor run. Returns how fast the car goes in the end.
    fn drives(c: &mut Car, angle: f64, seconds: f64) -> f64 {
        let of = |c: &Car, p: usize| c.motors().iter().position(|m| m.part == p).unwrap();
        let told = |c: &Car, run: f64| (0..c.motors().len()).map(|k| crate::motion::drive::Order { to: if k == of(c, SERVO) { angle.to_radians() } else { run }, hold: false }).collect::<Vec<_>>();
        let o = told(c, 0.0);
        c.run(0.8, &o);
        let o = told(c, 1.0);
        c.run(seconds, &o);
        let was = c.weight().1;
        c.run(0.5, &o);
        (c.weight().1 - was).length() * 2.0
    }

    /// In Play the same car stands still out of gear, and is about three times as fast in one as in the other.
    #[test]
    fn a_car_changes_gear_while_it_drives() {
        let mut c = car();
        let neutral = drives(&mut c, 0.0, 1.0);
        assert!(neutral < 2.0, "{neutral}");
        assert_eq!(c.in_gear()[0].now, None);
        let way = if c.stops(c.motors().iter().position(|m| m.part == SERVO).unwrap()).iter().any(|s| s.0 > 0.0 && s.1 == [LOW]) { 1.0 } else { -1.0 };
        let fast = drives(&mut c, 26.0 * way, 2.0);
        assert_eq!(c.in_gear()[0].now, Some(LOW));
        // (without stopping in between)
        let slow = drives(&mut c, -26.0 * way, 2.0);
        assert_eq!(c.in_gear()[0].now, Some(HIGH));
        assert!(slow > 10.0 && fast / slow > 2.0 && fast / slow < 3.6, "{fast} {slow}");
        assert!(c.mech.apart() < 1.0, "{}", c.mech.apart());
    }

    /// The motor drives the car even if it was built out of gear, and the servo knows its gears.
    #[test]
    fn it_knows_what_its_motors_do_in_gear() {
        use crate::motion::drive::Job;
        let c = car();
        let of = |p: usize| c.motors().iter().position(|m| m.part == p).unwrap();
        let jobs = c.jobs();
        assert!(matches!(jobs[of(MOTOR)], Job::Drives { .. }) && jobs[of(SERVO)] == Job::Other, "{jobs:?}");
        let stops = c.stops(of(SERVO));
        let gears: Vec<Vec<usize>> = stops.iter().map(|s| s.1.clone()).collect();
        assert!(gears == [vec![LOW], vec![], vec![HIGH]] || gears == [vec![HIGH], vec![], vec![LOW]], "{stops:?}");
        assert!((stops[0].0 + 26.0).abs() < 2.0 && stops[1].0.abs() < 2.0 && (stops[2].0 - 26.0).abs() < 2.0, "{stops:?}");
        assert!(c.stops(of(MOTOR)).is_empty());
    }

    /// One press of a key puts the next gear in, and the panel says which.
    #[test]
    fn a_key_changes_gear() {
        let (l, i) = gearbox();
        let mut ed = crate::play::tests::playing((l, i, Default::default()));
        let p = ed.play();
        let (servo, motor) = (p.controls.iter().position(|c| c.servo).unwrap(), p.controls.iter().position(|c| !c.servo).unwrap());
        assert!(p.drives && matches!(p.controls[motor].job(), crate::motion::drive::Job::Drives { .. }), "{:?}", p.trouble);
        assert!(p.controls[servo].shifts() && p.gear(motor).is_none());
        let press = |p: &mut crate::play::Play, way: usize| {
            let key = p.controls[servo].by[way][0];
            for (down, seconds) in [(true, 0.2), (false, 1.0)] {
                let mut now = crate::play::keys::Now::default();
                now.add(key, if down { 1.0 } else { 0.0 });
                for _ in 0..(seconds * 60.0) as i32 {
                    let w = p.wish(&now);
                    p.run(1.0 / 60.0, &w);
                }
            }
            p.gear(servo).unwrap()
        };
        let seen = [0, 0, 1, 1, 1].map(|way| press(p, way));
        let (one, two) = if seen[0].starts_with("16") { ("16 teeth", "24 teeth") } else { ("24 teeth", "16 teeth") };
        assert_eq!(seen, [one, one, "out of gear", two, two]);
    }

    /// Put back on its wheels it stays in the gear that it is in, and gone back in time it is in the one that it had.
    #[test]
    fn it_keeps_its_gear_when_it_is_put_back() {
        let (l, i) = gearbox();
        let mut ed = crate::play::tests::playing((l, i, Default::default()));
        let servo = ed.play().controls.iter().position(|c| c.servo).unwrap();
        // It was built out of gear, and that is said.
        assert!(ed.play().notes().iter().any(|t| t.contains("out of gear") && t.contains("I, K")), "{:?}", ed.play().notes());
        let go = |ed: &mut crate::editor::Editor, way: Option<usize>, seconds: f64| {
            for n in 0..(seconds * 60.0) as i32 {
                let p = ed.play();
                let mut now = crate::play::keys::Now::default();
                way.into_iter().filter(|_| n < 10).for_each(|w| now.add(p.controls[servo].by[w][0], 1.0));
                let w = p.wish(&now);
                ed.drive_on(1.0 / 60.0, &w);
            }
            ed.play().gear(servo).unwrap()
        };
        let first = go(&mut ed, Some(0), 2.0);
        assert!(first.ends_with("teeth"), "{first}");
        assert!(ed.play().notes().is_empty(), "{:?}", ed.play().notes());
        ed.play().upright();
        assert_eq!(go(&mut ed, None, 1.0), first);
        assert_eq!(go(&mut ed, Some(1), 1.0), "out of gear");
        let other = go(&mut ed, Some(1), 1.0);
        assert!(other.ends_with("teeth") && other != first, "{other}");
        ed.play().rewind(2.2);
        assert_eq!(go(&mut ed, None, 1.0), first);
        assert_eq!(go(&mut ed, Some(1), 1.0), "out of gear");
    }

    /// Turned slowly by hand or by a servo, a rotary catch has its gears a quarter turn apart.
    #[test]
    fn a_rotary_catch_has_its_gears_a_quarter_turn_apart() {
        let (mut l, _) = gearbox();
        let mut i = rotary();
        i.push(at("motorservo", 0.0, -40.0, -100.0, 0.0));
        let m = Mechanism::new(&mut l, &i, &[]).unwrap();
        let k = m.motors.iter().position(|x| x.servo).unwrap();
        let stops = m.stops(k);
        let about = m.about(&mut l, &i);
        let gears: Vec<usize> = stops.iter().map(|s| s.1.len()).collect();
        assert_eq!(gears, [0, 1, 0, 1, 0], "{stops:?} {about}");
        assert!((stops[1].0.to_degrees() + 90.0).abs() < 8.0 && stops[2].0.abs() < 0.15 && (stops[3].0.to_degrees() - 90.0).abs() < 8.0 && stops[1].1 != stops[3].1, "{stops:?}");
    }

    /// An extension is always in its gear, and the ring goes into the extension.
    #[test]
    fn an_extension_passes_it_on() {
        let (mut l, mut i) = gearbox();
        i[HIGH] = at("2471", 0.0, 0.0, 50.0, 0.0);
        i[DRIVER + 1] = at("g8", 40.0, 0.0, 50.0, 0.0);
        i.push(turned_y(at("32187", 0.0, 0.0, 30.0, 0.0)));
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        let (a, b) = (in_gear(&mut m, &i, 27.0), in_gear(&mut m, &i, -27.0));
        let high = if a.0 > 0.0 { a } else { b };
        assert!((high.0 - 10.0).abs() < 0.3 && (high.2 + high.1 / 3.0).abs() < 1.5, "{high:?} {}", m.about(&mut l, &i));
    }

    /// Built with the ring in a gear already, the axle turns from the start, and the other gear is twice as far away.
    #[test]
    fn a_ring_can_be_built_in_gear() {
        let (mut l, mut i) = gearbox();
        i[RING] = at("6539", 0.0, 0.0, 10.0, 0.0);
        i[LEVER] = at("wheel", 900.0, 0.0, 0.0, 0.0);
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        assert_eq!(m.in_gear(), [InGear { ring: RING, gears: vec![LOW, HIGH], now: Some(HIGH), by: vec![] }]);
        assert_eq!(m.shifters[0].range, [-20.0, 0.0]);
        m.motors.iter_mut().for_each(|x| x.speed = 60.0);
        run(&mut m, 0.25);
        let turned = [DRIVER, JOINER].map(|k| gone(&m, &i, k).0);
        assert!((turned[0].abs() - 90.0).abs() < 1.0 && (turned[0] + 3.0 * turned[1]).abs() < 1.5, "{turned:?}");
    }

    /// A ring without a joiner stays what it was: just a part.
    #[test]
    fn a_ring_without_a_joiner_does_nothing() {
        let (mut l, mut i) = gearbox();
        i[JOINER] = at("wheel", 900.0, 0.0, 0.0, 0.0);
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        run(&mut m, 0.2);
        assert_eq!(gone(&m, &i, RING), (0.0, 0.0));
    }

    /// What the parts are is told by lines like those for gears.
    #[test]
    fn lines_about_gearboxes_are_in_the_middle_of_their_parts() {
        // The library draws what turns round its zero point; the lines are in Stud.io's places, which are others for some.
        let all: Vec<_> = include_str!("../../assets/part-extras.txt").lines().filter_map(|l| l.strip_prefix("shift ")?.split_once(" = ")).collect();
        assert!(all.len() > 20);
        for (part, line) in all {
            let s = Shift::read(line).unwrap();
            let mid = Places::Studio.to(Places::LDraw, part).transform_point3(s.at);
            assert!(s.what == What::Fork || mid.reject_from_normalized(s.axis).length() < 0.5, "{part}: {mid}");
        }
    }

    #[test]
    fn lines_about_gearboxes_are_read() {
        assert_eq!(Shift::read("ring 1 2 3  0 0 2  20").map(|s| (s.what, s.at, s.axis, s.size)), Some((What::Ring, Vec3::new(1.0, 2.0, 3.0), Vec3::Z, 20.0)));
        assert_eq!(Shift::read("socket 0 0 10  0 0 1").map(|s| s.what), Some(What::Socket));
        for bad in ["ring 0 0 0  0 0 1", "ring 0 0 0  0 0 0  20", "socket 0 0 10", "belt 0 0 0  0 0 1  20", "drum 0 0 0  0 0 1  1 0 0  40  1 2 3", "fork 0 0 x  0 1 0"] {
            assert!(Shift::read(bad).is_none(), "{bad}");
        }
        assert_eq!(crate::ldraw::read_extras("shift x = ring 0 0 0  0 0 1  20\nshift y = nothing 1 2", None).len(), 1);
    }
}
