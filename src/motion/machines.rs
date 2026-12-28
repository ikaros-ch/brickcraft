//! Machines that stand on the floor and move by themselves: a lift that lets go, a cannon that shoots bricks, scales, two
//! walls that press what is between them, and plates that shake it. Each waits until the car is where it works.

use super::drive::FALL;
use super::rivals::{MOST, Mind};
use super::things::{Place, Thing, World};
use glam::{DQuat, DVec2, DVec3};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Goes up with the car on it, waits there, and falls away under it.
    Lift,
    /// Aims at a car before it and shoots bricks.
    Cannon,
    Scales,
    /// Two walls that close as hard as they can.
    Press,
    /// Four plates that shake: all together, side against side, front against rear.
    Shaker,
    /// Cars that ram yours and each other (see `rivals.rs`).
    Rivals,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Lift, Kind::Cannon, Kind::Scales, Kind::Press, Kind::Shaker, Kind::Rivals];

    pub fn word(self) -> &'static str {
        ["lift", "cannon", "scales", "press", "shaker", "rivals"][self as usize]
    }

    pub fn name(self) -> &'static str {
        ["Lift", "Cannon", "Scales", "Press", "Shaker", "Rivals"][self as usize]
    }

    pub fn tip(self) -> &'static str {
        [
            "Stop on it: it takes the car up and falls away under it.",
            "Shoots bricks at a car that it sees, and counts the hits.",
            "Shows how much the things on it weigh.",
            "Stop between its walls: they press as hard as they can, then let go.",
            "Stop on its plates: they shake the car. The number is how much of the shaking gets through; springs make it less.",
            "Cars that ram you and each other as soon as you drive in. Hard hits cost them pieces, until they fall into bricks. Their fronts hold the most.",
        ][self as usize]
    }

    /// What its board shows, in what.
    pub fn unit(self) -> &'static str {
        ["cm", "hits", "g", "N", "%", "left"][self as usize]
    }
}

/// What a machine has to know about the car: the middle of its weight and how fast that goes, how fast its heaviest body
/// goes up or down.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rider {
    pub at: DVec3,
    pub v: DVec3,
    pub bobs: f64,
}

/// How far a machine has got.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct State {
    /// What it does now, and for how many seconds.
    pub stage: u8,
    pub(super) clock: f64,
    /// How far each of its moving parts is from where it was built (LDU; radians for the cannon), and how fast it goes.
    pub now: [f64; 4],
    pub(super) pace: f64,
    /// What its board shows.
    pub reads: f64,
    /// Something goes on: it may not fall asleep.
    pub(super) busy: bool,
    /// Which brick is shot next, and which have hit nothing yet.
    next: usize,
    live: u64,
    sums: [f64; 2],
    /// What the cars of a derby are up to.
    pub minds: [Mind; MOST],
}

#[derive(Clone, Debug)]
pub struct Machine {
    pub kind: Kind,
    /// Which things of the world are its moving parts, and which it shoots.
    pub parts: Vec<usize>,
    pub shots: Range<usize>,
    /// Where it stands and how it is turned.
    pub at: DVec3,
    pub turn: DQuat,
    /// Half as wide and deep as the place where it works is, how high it lifts, how hard it presses (N).
    pub half: DVec2,
    pub high: f64,
    pub force: f64,
    pub state: State,
    /// Which of the world's shards each car of a derby loses first, then, and at last.
    pub groups: Vec<[Range<usize>; 3]>,
    pub(super) home: Vec<Place>,
}

/// It counts as standing when it is slower than this (LDU a second).
const CALM: f64 = 150.0;
/// A newton, in grams times LDU a second, a second.
const NEWTON: f64 = 2.5e6;

/// The lift: how fast it goes up at most, and how fast it gets there and stops; how long it waits.
const UP: [f64; 2] = [900.0, 1500.0];
const WAITS: f64 = 2.5;
/// How fast it comes down again without a car, and how heavy it is then.
const DOWN: f64 = 800.0;
const SOFT: f64 = 200.0;
/// The walls: how fast they close and open, and what each weighs.
const CLOSES: f64 = 220.0;
const OPENS: f64 = 500.0;
const WALL: f64 = 3000.0;
/// The cannon: how fast its bricks are (LDU a second: 10 m/s), one every so many seconds, how far it sees, and where its
/// barrel ends: how far before its middle and how high.
pub const SHOT: f64 = 25_000.0;
const EVERY: f64 = 0.09;
pub const SEES: f64 = 2000.0;
/// The plates: how far up and down they go, and each round: how long, and from how many times a second to how many.
pub const SHAKES: f64 = 10.0;
const ROUNDS: [(f64, f64, f64); 3] = [(6.0, 1.0, 6.0), (4.0, 1.0, 5.0), (4.0, 1.0, 5.0)];

impl Machine {
    pub fn new(kind: Kind, half: DVec2, high: f64, force: f64) -> Machine {
        Machine { kind, parts: vec![], shots: 0..0, at: DVec3::ZERO, turn: DQuat::IDENTITY, half, high, force, state: State::default(), groups: vec![], home: vec![] }
    }

    /// What it does now, in a word or two.
    pub fn does(&self) -> &'static str {
        match (self.kind, self.state.stage) {
            (Kind::Lift, 1) => "goes up",
            (Kind::Lift, 2) => "is at the top",
            (Kind::Lift, 3) => "falls away",
            (Kind::Lift, 5) => "goes down",
            (Kind::Cannon, 1) => "shoots",
            (Kind::Cannon, 2) => "loads",
            (Kind::Press, 1) => "closes",
            (Kind::Press, 2) => "opens",
            (Kind::Shaker, 1) => "shakes all of it",
            (Kind::Shaker, 2) => "shakes left against right",
            (Kind::Shaker, 3) => "shakes front against rear",
            (Kind::Scales, _) => "weighs",
            (Kind::Rivals, 1) => "fight",
            (Kind::Rivals, 2) => "are all out; the next round begins soon",
            (_, 0) => "waits for a car",
            _ => "waits until the car leaves",
        }
    }

    /// Where the barrel of the cannon ends: how far ahead and how high.
    fn muzzle(&self) -> DVec2 {
        DVec2::new(self.high * 3.0, self.high)
    }

    /// Where a moving part is when it has gone so far.
    fn place(&self, k: usize, far: f64) -> Place {
        let (at, q) = self.home[k];
        match self.kind {
            Kind::Press => (at + self.line(k) * far, q),
            Kind::Cannon => {
                let r = DQuat::from_rotation_y(far);
                (self.at + r * (at - self.at), r * q)
            }
            _ => (at - DVec3::Y * far, q),
        }
    }

    /// Which way a part goes: up, or as a wall closes.
    fn line(&self, k: usize) -> DVec3 {
        match self.kind {
            Kind::Press => self.turn * DVec3::X * if k == 0 { 1.0 } else { -1.0 },
            _ => DVec3::NEG_Y,
        }
    }

    /// Before each step: what it does next, and how fast its parts go.
    fn work(&mut self, w: &mut World, h: f64, r: &Rider) {
        let p = self.turn.inverse() * (r.at - self.at);
        let on = p.x.abs() < self.half.x && p.z.abs() < self.half.y;
        let calm = on && r.v.length() < CALM;
        let mut s = self.state;
        s.clock += h;
        let mut to = s.now;
        // (on to another stage)
        let next = |s: &mut State, n: u8| (s.stage, s.clock, s.pace) = (n, 0.0, 0.0);
        let mut drawn = [None; 4];
        match self.kind {
            Kind::Lift => {
                let far = self.high - s.now[0];
                s.busy = !matches!(s.stage, 0 | 4);
                match s.stage {
                    0 => {
                        s.busy = calm;
                        s.clock = if calm { s.clock } else { 0.0 };
                        s.reads = 0.0;
                        if s.clock > 0.8 {
                            next(&mut s, 1);
                        }
                    }
                    1 => {
                        s.pace = (s.pace + UP[1] * h).min(UP[0]).min((2.0 * UP[1] * far).max(0.0).sqrt() + 4.0);
                        to[0] = (s.now[0] + s.pace * h).min(self.high);
                        s.reads = to[0] * 0.04;
                        if !on {
                            next(&mut s, 5);
                        } else if far < 0.1 {
                            next(&mut s, 2);
                        }
                    }
                    2 if !on => next(&mut s, 5),
                    2 if s.clock > WAITS => next(&mut s, 3),
                    3 => {
                        // Three times as fast as what falls for two thirds of the way, and then it brakes.
                        let (a, b) = (3.0 * FALL, 6.0 * FALL);
                        let first = (4.0 * self.high / 3.0 / a).sqrt();
                        let t = s.clock;
                        to[0] = if t < first { self.high - a * t * t / 2.0 } else { b * (first * 1.5 - t).max(0.0).powi(2) / 2.0 };
                        if t >= first * 1.5 {
                            next(&mut s, 4);
                        }
                    }
                    4 => {
                        s.clock = if on { 0.0 } else { s.clock };
                        if s.clock > 0.5 {
                            next(&mut s, 0);
                        }
                    }
                    5 => {
                        // (softly: a car may lie under it)
                        let v = w.things[self.parts[0]].v.y;
                        drawn[0] = Some(-(v + 2.0 * NEWTON / SOFT * h).clamp(0.0, DOWN));
                        s.reads = s.now[0] * 0.04;
                        if s.now[0] <= 0.0 {
                            next(&mut s, 0);
                            (drawn[0], to[0]) = (None, 0.0);
                        }
                    }
                    _ => {}
                }
            }
            Kind::Cannon => {
                let far = p.x.hypot(p.z);
                let seen = p.z < 0.0 && far > 260.0 && far < SEES && (-p.x).atan2(-p.z).abs() < 1.0;
                s.busy = seen;
                match s.stage {
                    0 if seen && s.clock > 1.0 => {
                        next(&mut s, 1);
                        (s.reads, s.live) = (0.0, 0);
                    }
                    0 if !seen => s.clock = 0.0,
                    1 | 2 if !seen => next(&mut s, 0),
                    2 if s.clock > 3.0 => next(&mut s, 1),
                    _ => {}
                }
                // It turns to where the car will be.
                let there = p + self.turn.inverse() * r.v * (far / SHOT);
                let wants = if seen { (-there.x).atan2(-there.z) } else { 0.0 };
                to[0] = s.now[0] + (wants - s.now[0]).clamp(-2.5 * h, 2.5 * h);
                if s.stage == 1 && !self.shots.is_empty() && s.pace + EVERY <= s.clock && (wants - s.now[0]).abs() < 0.08 {
                    s.pace = s.clock;
                    let (n, m) = (self.shots.len(), self.muzzle());
                    // (from the top of its heap)
                    let one = self.shots.end - 1 - s.next % n;
                    let from = self.at + self.turn * DQuat::from_rotation_y(s.now[0]) * DVec3::new(0.0, -m.y, -m.x);
                    let goal = r.at + r.v * (far / SHOT);
                    let t = from.distance(goal) / SHOT;
                    let odd = |k: usize| ((s.next * 7919 + k * 104_729) % 1000) as f64 / 500.0 - 1.0;
                    let v = (goal - from) / t - DVec3::Y * FALL * t / 2.0 + self.turn * DVec3::new(odd(1), odd(2) * 0.6, 0.0) * SHOT * 0.012;
                    let b = &mut w.things[one];
                    b.lies(from, self.turn * DQuat::from_rotation_y(s.now[0] + std::f64::consts::FRAC_PI_2));
                    (b.v, b.w) = (v, DVec3::new(odd(3), odd(4), odd(5)) * 12.0);
                    s.live |= 1 << (one - self.shots.start).min(63);
                    s.next += 1;
                    if s.next % n == 0 {
                        next(&mut s, 2);
                    }
                }
            }
            Kind::Scales => {
                // (what lies there asleep weighs too)
                let lies = |t: &Thing| {
                    let q = self.turn.inverse() * (t.at.0 - self.at);
                    if t.asleep() && q.x.abs() < self.half.x && q.z.abs() < self.half.y { t.grams } else { 0.0 }
                };
                let now = w.things[self.parts[0]].felt.y / h / FALL + w.things.iter().map(lies).sum::<f64>();
                s.sums[0] += (now - s.sums[0]) * (h * 12.0).min(1.0);
                let by = (s.sums[0] - s.reads) * (h * 4.0).min(1.0);
                s.reads += by;
                if s.reads < 0.05 && now == 0.0 {
                    (s.reads, s.sums[0]) = (0.0, 0.0);
                }
                s.busy = by.abs() > 0.004;
            }
            Kind::Press => {
                let most = self.half.x - 40.0;
                s.busy = matches!(s.stage, 1 | 2);
                match s.stage {
                    0 => {
                        s.busy = calm;
                        s.clock = if calm { s.clock } else { 0.0 };
                        if s.clock > 1.0 {
                            next(&mut s, 1);
                            (s.reads, s.sums) = (0.0, [0.0; 2]);
                        }
                    }
                    1 => {
                        let felt = [0, 1].map(|k| w.things[self.parts[k]].felt.dot(self.line(k).abs()) / h / NEWTON);
                        // (both press on the same: the weaker push is what is between them)
                        s.sums[0] += (felt[0].min(felt[1]) - s.sums[0]) * (h * 15.0).min(1.0);
                        s.reads = s.reads.max(s.sums[0]);
                        let mut still = true;
                        for k in 0..2 {
                            let t = &w.things[self.parts[k]];
                            let v = t.v.dot(self.line(k));
                            still &= v < 12.0;
                            let more = (CLOSES - v).clamp(0.0, self.force * NEWTON / WALL * h);
                            drawn[k] = Some(if s.now[k] >= most { 0.0 } else { v + more });
                        }
                        s.pace = if still { s.pace + h } else { 0.0 };
                        if s.pace > 1.5 || s.clock > 20.0 {
                            next(&mut s, 2);
                            drawn = [None; 4];
                        }
                    }
                    2 => {
                        (0..2).for_each(|k| to[k] = (s.now[k] - OPENS * h).max(0.0));
                        if to[0].max(to[1]) == 0.0 {
                            next(&mut s, 3);
                        }
                    }
                    _ => {
                        s.clock = if on { 0.0 } else { s.clock };
                        if s.clock > 0.5 {
                            next(&mut s, 0);
                        }
                    }
                }
            }
            Kind::Rivals => {}
            Kind::Shaker => {
                s.busy = (1..=3).contains(&s.stage);
                match s.stage {
                    0 => {
                        s.busy = calm;
                        s.clock = if calm { s.clock } else { 0.0 };
                        if s.clock > 1.0 {
                            next(&mut s, 1);
                            (s.reads, s.sums) = (0.0, [0.0; 2]);
                        }
                    }
                    4 => {
                        s.clock = if on { 0.0 } else { s.clock };
                        if s.clock > 0.5 {
                            next(&mut s, 0);
                        }
                    }
                    n => {
                        let (long, from, up_to) = ROUNDS[n as usize - 1];
                        let t = s.clock.min(long);
                        let soft = (t * 2.0).min((long - t) * 2.0).clamp(0.0, 1.0);
                        let x = SHAKES * soft * (std::f64::consts::TAU * (from * t + (up_to - from) * t * t / (2.0 * long))).sin();
                        // (front left, front right, rear left, rear right)
                        let ways = [[1.0; 4], [1.0, -1.0, 1.0, -1.0], [1.0, 1.0, -1.0, -1.0]][n as usize - 1];
                        (0..4).for_each(|k| to[k] = x * ways[k]);
                        if n == 1 && t > 0.7 {
                            // How much of it gets through to the car.
                            let v = (to[0] - s.now[0]) / h;
                            s.sums = [s.sums[0] + v * v, s.sums[1] + r.bobs * r.bobs];
                            s.reads = 100.0 * (s.sums[1] / s.sums[0].max(1e-9)).sqrt();
                        }
                        if s.clock >= long || !on {
                            next(&mut s, if on { n + 1 } else { 4 });
                            to = [0.0; 4];
                        }
                    }
                }
            }
        }
        for (k, n) in self.parts.iter().enumerate() {
            let place = self.place(k, to[k]);
            let t = &mut w.things[*n];
            t.felt = DVec3::ZERO;
            t.glides(drawn[k].map(|_| (self.line(k), if self.kind == Kind::Press { WALL } else { SOFT })));
            (t.v, t.w) = match drawn[k] {
                Some(v) => (self.line(k) * v, DVec3::ZERO),
                None => ((place.0 - t.at.0) / h, if self.kind == Kind::Cannon { DVec3::Y * (to[k] - s.now[k]) / h } else { DVec3::ZERO }),
            };
            if t.v.length_squared() + t.w.length_squared() > 1e-6 {
                let (at, reach) = (t.at.0, t.reach());
                w.things.iter_mut().filter(|o| o.asleep() && o.at.0.distance(at) < o.reach() + reach + 4.0).for_each(|o| o.wake());
            }
        }
        // (a wall goes as far as it gets)
        (0..4).filter(|k| drawn[*k].is_none()).for_each(|k| s.now[k] = to[k]);
        self.state = s;
    }

    /// After each step its parts are where they went.
    fn carry(&mut self, w: &mut World, h: f64) {
        for (k, n) in self.parts.iter().enumerate() {
            let t = &mut w.things[*n];
            if t.gliding() {
                let v = t.v.dot(self.line(k)).clamp(-DOWN, CLOSES);
                t.v = self.line(k) * v;
                self.state.now[k] = (self.state.now[k] + v * h).max(0.0);
            }
            t.at = self.place(k, self.state.now[k]);
        }
    }
}

impl World {
    /// These machines are there from now on; their parts are where they are built.
    pub fn install(&mut self, mut all: Vec<Machine>) {
        for m in &mut all {
            m.home = m.parts.iter().map(|n| self.things[*n].at).collect();
            if m.kind == Kind::Rivals {
                m.state.reads = m.left() as f64;
            }
        }
        self.machines = all;
    }

    /// Every machine has got as far as that.
    pub fn machines_as(&mut self, all: &[State]) {
        for (m, s) in self.machines.iter_mut().zip(all) {
            m.state = *s;
            if m.kind == Kind::Rivals {
                // (they are things like all others, and at rest now)
                m.state.minds.iter_mut().for_each(|x| x.was = DVec3::ZERO);
                continue;
            }
            for (k, n) in m.parts.iter().enumerate() {
                let t = &mut self.things[*n];
                t.glides(None);
                (t.at, t.v, t.w) = (m.place(k, s.now[k]), DVec3::ZERO, DVec3::ZERO);
            }
        }
    }

    /// Whether one of them has something to do.
    pub fn busy(&self) -> bool {
        self.machines.iter().any(|m| m.state.busy)
    }

    /// Each looks after the car that is nearest to it.
    pub(super) fn work(&mut self, h: f64, cars: &[Rider]) {
        let mut all = std::mem::take(&mut self.machines);
        for m in &mut all {
            if m.kind == Kind::Rivals {
                m.drive(self, h, cars);
                continue;
            }
            let near = |r: &&Rider| r.at.distance_squared(m.at);
            if let Some(r) = cars.iter().min_by(|a, b| near(a).total_cmp(&near(b))) {
                m.work(self, h, r);
            }
        }
        self.machines = all;
    }

    pub(super) fn carry(&mut self, h: f64) {
        let mut all = std::mem::take(&mut self.machines);
        all.iter_mut().filter(|m| m.kind != Kind::Rivals).for_each(|m| m.carry(self, h));
        self.machines = all;
    }

    /// The car was touched by thing `n`: was it shot at?
    pub(super) fn struck(&mut self, n: usize) {
        for m in self.machines.iter_mut().filter(|m| m.shots.contains(&n)) {
            let bit = 1u64 << (n - m.shots.start).min(63);
            if m.state.live & bit != 0 {
                m.state.live &= !bit;
                m.state.reads += 1.0;
            }
        }
    }
}
