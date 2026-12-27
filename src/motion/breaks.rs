//! What falls off a car in a hard crash. Every connection holds only so much; when the car is stopped, everything on
//! it goes on for a moment and pulls at what holds it with its weight. (That is a rough guess, but the same things
//! give way as on the table: what sticks out far, is heavy or hangs on a stud or two.)

use super::drive::{Car, FALL, lump};
use super::things::Thing;
use super::{links, rings};
use crate::ldraw::{ConnKind, Instance, Library};
use glam::{DMat3, DMat4, DQuat, DVec3};
use std::collections::HashMap;

/// For how long two things push each other in a crash (seconds): plastic gives a little.
pub(super) const HIT: f64 = 0.007;
/// Gentler than this (times its weight) it was no crash.
pub(super) const LEAST: f64 = 5.0;
/// A push of a newton (grams times LDU a second, each second).
const NEWTON: f64 = 2.5e6;
/// How many places come apart at most in one crash.
const MOST: usize = 14;

/// What a connection holds (newtons), by what goes in; an axle in a round hole just slides out.
pub(super) fn holds(male: ConnKind, slides: bool) -> f32 {
    match male {
        ConnKind::Stud => 1.5,
        ConnKind::Pin => 5.0,
        ConnKind::Axle if slides => 0.8,
        ConnKind::Axle => 5.0,
        ConnKind::Bar => 2.0,
        _ => 4.0,
    }
}
/// How much of what tips it pulls it out: the deeper one is in the other the less, and an axle hardly ever.
pub(super) fn tips(male: ConnKind) -> f32 {
    match male {
        ConnKind::Axle => 0.002,
        ConnKind::Pin => 0.08,
        _ => 0.35,
    }
}
pub(super) const TYRE: f32 = 40.0;
pub(super) const FAST: f32 = 1e6;
/// What only lies against the rest holds as well as this.
const LEANS: f64 = 2.0;
/// A cable holds this much (newtons) before its plug comes out, and is hit by what hits the car so near to it (LDU).
const CABLE: f64 = 6.0;
const NEAR: f32 = 16.0;
/// A chain goes all the way round its gears: it only comes off when one of its links does.
const ROUND: f64 = 4.0;

/// A crash: how the car was slowed down (LDU a second, each second, as the model is built), where its bodies were hit
/// and how hard, and how each of them went before.
#[derive(Clone)]
pub struct Crash {
    pub slowed: DVec3,
    pub hits: Vec<(usize, DVec3, f64)>,
    pub before: Vec<(DVec3, DVec3)>,
}

impl Crash {
    /// How many times its weight it was pushed with.
    pub fn hard(&self) -> f64 {
        self.slowed.length() / FALL
    }
}

/// A connection: its parts, where it is and which way it goes in (0: neither way more than another).
struct Tie {
    parts: [usize; 2],
    holds: f64,
    at: DVec3,
    axis: DVec3,
    /// How easily it is tipped out.
    tips: f64,
}

struct Part {
    grams: f64,
    mid: DVec3,
    low: DVec3,
    high: DVec3,
    drives: bool,
}

impl Part {
    fn far(&self, p: DVec3) -> f64 {
        p.distance(p.clamp(self.low, self.high))
    }
}

/// How the parts of a car hold together.
pub struct Web {
    parts: Vec<Part>,
    ties: Vec<Tie>,
    /// The ties of each part.
    of: Vec<Vec<usize>>,
    /// What is plugged in at both ends holds nothing, and goes with what it is plugged into.
    cables: Vec<crate::wiring::Cable>,
}

/// Parts that stay together after a crash, and how much of the crash it took to free them (0 to 1).
pub struct Group {
    pub parts: Vec<usize>,
    pub left: f64,
}

impl Web {
    pub fn new(lib: &mut Library, inst: &[Instance], weights: &crate::clutch::Weights) -> Web {
        let parts: Vec<Part> = (inst.iter())
            .map(|i| {
                let g = lib.part(&i.name);
                let b = g.body();
                let own = lump(&g, &i.m, crate::clutch::grams(lib, weights, &i.name, b.max - b.min) as f64);
                let b = b.transformed(&i.m);
                let drives = rings(lib, &i.name).iter().any(|r| r.drives()) || !lib.own_wheels(&i.name).0.is_empty();
                Part { grams: own.0, mid: own.1, low: b.min.as_dvec3(), high: b.max.as_dvec3(), drives }
            })
            .collect();
        let mut ties: Vec<Tie> = (links(lib, inst, &[], &[]).into_iter())
            .map(|l| Tie { parts: l.parts, holds: l.holds as f64, at: l.at.as_dvec3(), axis: l.axis.as_dvec3(), tips: l.tips as f64 })
            .collect();
        let mut known: std::collections::HashSet<[usize; 2]> = ties.iter().map(|t| [t.parts[0].min(t.parts[1]), t.parts[0].max(t.parts[1])]).collect();
        for (a, b) in crate::chain::joined(lib, inst) {
            if known.insert([a.min(b), a.max(b)]) {
                ties.push(Tie { parts: [a, b], holds: ROUND, at: (parts[a].mid + parts[b].mid) / 2.0, axis: DVec3::ZERO, tips: 0.35 });
            }
        }
        let cables: Vec<_> = crate::wiring::Wiring::new(lib, inst, &[]).cables.into_iter().filter(|c| c.ends.iter().any(|e| e.is_some())).collect();
        let hangs: Vec<bool> = (0..parts.len()).map(|k| cables.iter().any(|c| c.part == k)).collect();
        // What nothing holds that is known lies against something, and stays there as well as it can.
        loop {
            let of = groups(parts.len(), ties.iter().map(|t| t.parts));
            let big = of.iter().max_by_key(|g| g.len()).map_or(vec![], |g| g.clone());
            let mut is = vec![usize::MAX; parts.len()];
            of.iter().enumerate().for_each(|(n, g)| g.iter().for_each(|k| is[*k] = n));
            let near = |a: &Part, b: &Part| (a.high.min(b.high) - a.low.max(b.low)).min_element();
            let solid: Vec<usize> = (0..parts.len()).filter(|k| !hangs[*k]).collect();
            let rest = solid.iter().copied().filter(|k| !big.contains(k));
            let best = rest.flat_map(|a| solid.iter().map(move |b| (a, *b))).filter(|(a, b)| is[*a] != is[*b]).max_by(|x, y| near(&parts[x.0], &parts[x.1]).total_cmp(&near(&parts[y.0], &parts[y.1])));
            let Some((a, b)) = best else { break };
            let at = (parts[a].high.min(parts[b].high) + parts[a].low.max(parts[b].low)) / 2.0;
            ties.push(Tie { parts: [a, b], holds: LEANS, at, axis: DVec3::ZERO, tips: 0.35 });
        }
        let mut of = vec![vec![]; parts.len()];
        ties.iter().enumerate().for_each(|(n, t)| t.parts.iter().for_each(|p| of[*p].push(n)));
        Web { parts, ties, of, cables }
    }

    /// The cables that these groups keep: each goes with what it is plugged into, and falls off by itself when that
    /// comes apart or a crash tears it.
    fn plug_in(&self, out: &mut Vec<Vec<usize>>, slowed: DVec3, hits: &[(usize, DVec3, f64)]) {
        let is = |k: usize| self.cables.iter().any(|c| c.part == k);
        out.retain(|g| g.len() > 1 || !is(g[0]));
        let all: f64 = self.parts.iter().map(|p| p.grams).sum();
        let much: f64 = hits.iter().map(|h| h.2).sum::<f64>().max(1e-9);
        let torn = |c: &crate::wiring::Cable| {
            let hit = hits.iter().filter(|h| crate::wiring::beside(&c.way, h.1.as_vec3()) < NEAR).map(|h| all * h.2 / much).fold(self.parts[c.part].grams, f64::max);
            slowed.length() * hit / NEWTON > CABLE
        };
        // (one may be plugged into the plug of another, which has its place first)
        let mut left: Vec<&crate::wiring::Cable> = self.cables.iter().collect();
        while !left.is_empty() {
            let now = left.iter().position(|c| !c.ends.iter().flatten().any(|e| left.iter().any(|o| o.part == *e))).unwrap_or(0);
            let c = left.remove(now);
            let home: Vec<Option<usize>> = c.ends.iter().flatten().map(|e| out.iter().position(|g| g.contains(e))).collect();
            match home[..] {
                [Some(a)] if !torn(c) => out[a].push(c.part),
                [Some(a), Some(b)] if a == b && !torn(c) => out[a].push(c.part),
                _ => out.push(vec![c.part]),
            }
        }
        out.iter_mut().for_each(|g| g.sort_unstable());
    }

    /// How much more pulls at these ties than they hold, when `push` acts on what is beyond them, with `turn` about 0:
    /// the parts `beyond`, with their middle at `mid`.
    fn strain(&self, ties: &[usize], push: DVec3, turn: DVec3, mid: DVec3, beyond: &[usize]) -> f64 {
        let own = || ties.iter().map(|t| &self.ties[*t]);
        let all: f64 = own().map(|t| t.holds).sum();
        let at = own().map(|t| t.at * t.holds).sum::<DVec3>() / all;
        let wide = (own().map(|t| t.at.distance_squared(at) * t.holds).sum::<f64>() / all).sqrt() + 8.0;
        let turn = turn - at.cross(push);
        let axis = own().map(|t| t.axis).find(|a| *a != DVec3::ZERO).unwrap_or(DVec3::ZERO);
        let one = own().all(|t| t.axis.dot(axis).abs() > 0.95);
        let tips = own().map(|t| t.tips).fold(1.0, f64::min);
        let (pull, pry) = if !one {
            // What goes in more ways than one holds on to it well.
            if own().all(|t| t.axis == DVec3::ZERO) { (push.length() * 0.5, turn.length() * 0.25) } else { (push.length() * 0.2, turn.length() * 0.1) }
        } else {
            let (along, out) = (push.dot(axis), (mid - at).dot(axis));
            // (what is pressed on doesn't come off, nor what has something on it on either side, as an axle with wheels)
            let side = |s: f64| beyond.iter().any(|k| !own().any(|t| t.parts.contains(k)) && (self.parts[*k].mid - at).dot(axis) * s > 8.0);
            let pull = if side(1.0) && side(-1.0) { 0.0 } else if tips < 0.3 || out.abs() < 2.0 { along.abs() } else { (along * out.signum()).max(0.0) };
            (pull + push.length() * tips.min(0.05), turn.reject_from_normalized(axis.normalize()).length() * tips)
        };
        (pull + pry / wide) / (all * NEWTON)
    }

    /// What is still together after a crash: what the motors are on first.
    pub fn after(&self, slowed: DVec3, hits: &[(usize, DVec3, f64)]) -> Vec<Group> {
        let n = self.parts.len();
        let mut cut = vec![false; self.ties.len()];
        let mut left = vec![0.0f64; n];
        let still = |cut: &[bool]| groups(n, self.ties.iter().zip(cut).filter(|t| !t.1).map(|t| t.0.parts));
        for _ in 0..MOST {
            // By how much it is too much, the ties that give way, and all that hung together there.
            let mut worst: (f64, Vec<usize>, Vec<usize>) = (1.0, vec![], vec![]);
            // What flies off is not held up by anything any more.
            for g in still(&cut).into_iter().filter(|g| g.len() > 1 && hits.iter().any(|h| g.contains(&h.0))) {
                let grams: f64 = g.iter().map(|k| self.parts[*k].grams).sum();
                let own: Vec<_> = hits.iter().filter(|h| g.contains(&h.0)).collect();
                let much: f64 = own.iter().map(|h| h.2).sum::<f64>().max(1e-9);
                // Hit beside its middle it begins to turn as well.
                let mid = g.iter().map(|k| self.parts[*k].mid * self.parts[*k].grams).sum::<DVec3>() / grams;
                let hit = |h: &(usize, DVec3, f64)| slowed * grams * h.2 / much;
                let round: DVec3 = own.iter().map(|h| (h.1 - mid).cross(hit(h))).sum();
                let heavy = g.iter().fold(DMat3::IDENTITY * grams * 400.0, |a, k| {
                    let r = self.parts[*k].mid - mid;
                    a + (DMat3::IDENTITY * r.length_squared() - DMat3::from_cols(r * r.x, r * r.y, r * r.z)) * self.parts[*k].grams
                });
                let turns = heavy.inverse() * round;
                // How each part is pushed: it goes on as before, and where the car was hit that holds it all up.
                let mut push: HashMap<usize, (DVec3, DVec3)> = HashMap::new();
                for &k in &g {
                    let p = &self.parts[k];
                    let f = -(slowed + turns.cross(p.mid - mid)) * p.grams;
                    push.insert(k, (f, p.mid.cross(f) - turns * p.grams * 400.0));
                }
                for h in own {
                    let f = hit(h);
                    let e = push.get_mut(&h.0).unwrap();
                    *e = (e.0 + f, e.1 + h.1.cross(f));
                }
                let mut of = vec![usize::MAX; n];
                for &p in &g {
                    // Without this part: everything that then is by itself, and the part alone.
                    g.iter().for_each(|k| of[*k] = usize::MAX);
                    of[p] = usize::MAX - 1;
                    let mut sets: Vec<Vec<usize>> = vec![vec![p]];
                    for &first in &g {
                        if of[first] != usize::MAX {
                            continue;
                        }
                        let (mut set, mut k) = (vec![first], 0);
                        of[first] = sets.len();
                        while k < set.len() {
                            for t in self.of[set[k]].iter().filter(|t| !cut[**t]) {
                                let [a, b] = self.ties[*t].parts;
                                let other = if a == set[k] { b } else { a };
                                if of[other] == usize::MAX {
                                    of[other] = sets.len();
                                    set.push(other);
                                }
                            }
                            k += 1;
                        }
                        sets.push(set);
                    }
                    for (s, set) in sets.iter().enumerate() {
                        let ties: Vec<usize> = (self.of[p].iter()).filter(|t| !cut[**t]).filter(|t| s == 0 || self.ties[**t].parts.iter().any(|k| of[*k] == s)).copied().collect();
                        let (f, m) = set.iter().map(|k| push[k]).fold((DVec3::ZERO, DVec3::ZERO), |a, b| (a.0 + b.0, a.1 + b.1));
                        let much: f64 = set.iter().map(|k| self.parts[*k].grams).sum();
                        let mid = set.iter().map(|k| self.parts[*k].mid * self.parts[*k].grams).sum::<DVec3>() / much.max(1e-9);
                        let x = self.strain(&ties, f, m, mid, set);
                        if x > worst.0 {
                            worst = (x, ties, g.clone());
                        }
                    }
                }
            }
            let (x, ties, all) = worst;
            if ties.is_empty() {
                break;
            }
            ties.iter().for_each(|t| cut[*t] = true);
            // (at least a little, so that it doesn't stay where it was)
            all.iter().for_each(|k| left[*k] = left[*k].max(1.0 - 1.0 / x).max(0.25));
        }
        let mut out = still(&cut);
        self.plug_in(&mut out, slowed, hits);
        self.cables.iter().for_each(|c| left[c.part] = 0.5);
        let first = |g: &Vec<usize>| (g.iter().any(|k| self.parts[*k].drives), g.iter().map(|k| self.parts[*k].grams).sum::<f64>());
        out.sort_by(|a, b| first(b).partial_cmp(&first(a)).unwrap());
        out.into_iter().map(|parts| Group { left: parts.iter().map(|k| left[*k]).fold(0.0, f64::max), parts }).collect()
    }

    /// The part among `parts` that is nearest to a place.
    fn at(&self, parts: impl Iterator<Item = usize>, p: DVec3) -> Option<usize> {
        let solid = parts.filter(|k| !self.cables.iter().any(|c| c.part == *k));
        solid.map(|k| (k, self.parts[k].far(p), self.parts[k].mid.distance(p))).min_by(|a, b| (a.1, a.2).partial_cmp(&(b.1, b.2)).unwrap()).map(|x| x.0)
    }
}

/// What hangs together of `n` parts, by these pairs.
fn groups(n: usize, pairs: impl Iterator<Item = [usize; 2]>) -> Vec<Vec<usize>> {
    let mut of: Vec<usize> = (0..n).collect();
    for [a, b] in pairs {
        let (a, b) = (super::root(&mut of, a), super::root(&mut of, b));
        of[a] = b;
    }
    let mut out: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    (0..n).for_each(|k| out.entry(super::root(&mut of, k)).or_default().push(k));
    out.into_values().collect()
}

/// What fell off: how it goes on, and what it is drawn from.
pub struct Loose {
    pub thing: Thing,
    pub parts: Vec<Instance>,
    /// Which of the model's parts these are.
    pub of: Vec<usize>,
}

impl Car {
    /// What is left of the car after a crash and what fell off, if anything did.
    pub fn shed(&self, lib: &mut Library, weights: &crate::clutch::Weights, web: &Web, crash: &Crash) -> Option<(Car, Vec<Loose>)> {
        let hits: Vec<(usize, DVec3, f64)> = crash.hits.iter().filter_map(|h| Some((web.at((0..self.inst.len()).filter(|k| self.mech.of[*k] == h.0), h.1)?, h.1, h.2))).collect();
        self.split(lib, weights, web, web.after(crash.slowed, &hits), &crash.before)
    }

    /// The same when only these parts (numbers of its own) come off, each by itself.
    pub fn without(&self, lib: &mut Library, weights: &crate::clutch::Weights, web: &Web, off: &[usize]) -> Option<(Car, Vec<Loose>)> {
        let stay = Group { parts: (0..self.inst.len()).filter(|k| !off.contains(k)).collect(), left: 0.0 };
        self.split(lib, weights, web, std::iter::once(stay).chain(off.iter().map(|k| Group { parts: vec![*k], left: 0.0 })).collect(), &[])
    }

    fn split(&self, lib: &mut Library, weights: &crate::clutch::Weights, web: &Web, groups: Vec<Group>, before: &[(DVec3, DVec3)]) -> Option<(Car, Vec<Loose>)> {
        let mut groups = groups.into_iter();
        let stays = groups.next()?.parts;
        if stays.len() == self.inst.len() {
            return None;
        }
        let mut car = Car::of(lib, &self.inst, stays.clone(), 0, weights)?;
        car.goes_on_as(self, &stays);
        let mut out = Vec::new();
        for g in groups {
            // As its parts stand to each other now, seen from the heaviest.
            let main = *g.parts.iter().max_by(|a, b| web.parts[**a].grams.total_cmp(&web.parts[**b].grams)).unwrap();
            let place = |k: usize| {
                let b = &self.mech.bodies[self.mech.of[k]];
                DMat4::from_rotation_translation(b.rot, b.pos) * DMat4::from_translation(-b.from)
            };
            let own = place(main).inverse();
            let parts: Vec<Instance> = g.parts.iter().map(|k| Instance { m: (own * place(*k)).as_mat4() * self.inst[*k].m, ..self.inst[*k].clone() }).collect();
            let mut thing = super::drive::thing(lib, &parts, weights, false);
            let b = self.mech.of[main];
            let at = place(main).transform_point3(thing.com);
            // It keeps some of the way it had before: its joints took the rest.
            let r = at - self.com(b);
            let now = (self.rigid[b].v + self.rigid[b].w.cross(r), self.rigid[b].w);
            let was = before.get(b).map_or(now, |w| (w.0 + w.1.cross(r), w.1));
            thing.lies(at, self.mech.bodies[b].rot);
            (thing.v, thing.w) = (now.0.lerp(was.0, g.left), now.1.lerp(was.1, g.left));
            out.push(Loose { thing, parts, of: g.parts.iter().map(|k| self.parts[*k]).collect() });
        }
        Some((car, out))
    }

    /// Goes on from where `was` is, of which it has only the parts `stays`.
    fn goes_on_as(&mut self, was: &Car, stays: &[usize]) {
        // The number of each piece in the old car.
        let mut old: Vec<usize> = stays.to_vec();
        old.resize(self.mech.of.len(), usize::MAX);
        for x in &self.mech.inside {
            if let Some(o) = was.mech.inside.iter().find(|o| o.part == stays[x.part]) {
                (1..x.what.groups.len()).for_each(|g| old[x.number(g)] = o.number(g));
            }
        }
        for b in 0..self.mech.bodies.len() {
            let Some(k) = (0..old.len()).find(|k| self.mech.of[*k] == b && old[*k] != usize::MAX) else { continue };
            let o = was.mech.of[old[k]];
            let from = self.mech.bodies[b].from;
            let (body, rigid) = (&was.mech.bodies[o], &was.rigid[o]);
            (self.mech.bodies[b].pos, self.mech.bodies[b].rot) = (body.pos + body.rot * (from - body.from), body.rot);
            let r = self.com(b) - was.com(o);
            (self.rigid[b].v, self.rigid[b].w) = (rigid.v + rigid.w.cross(r), rigid.w);
        }
        for (m, p) in self.mech.motors.iter_mut().zip(&mut self.power) {
            if let Some(o) = was.mech.motors.iter().position(|o| o.part == stays[m.part] && o.wheel == m.wheel) {
                m.angle = was.mech.motors[o].angle;
                (p.pace, p.off) = (was.power[o].pace, was.power[o].off);
            }
        }
        for r in &mut self.rubs {
            let j = &self.mech.joints[r.joint];
            r.rest = self.mech.bodies[j.a].rot.inverse() * self.mech.bodies[j.b].rot;
        }
        self.parts = std::sync::Arc::new(stays.iter().map(|k| was.parts[*k]).collect());
        (self.ahead, self.shift, self.boost, self.brittle, self.step) = (was.ahead, was.shift, was.boost, was.brittle, was.step);
        self.world = was.world.clone();
    }

    /// Notes how hard it is pushed: `pushes` has the body, the place from the middle of its weight and the push of
    /// each place that is touched, in a step of `h` seconds.
    pub(super) fn feel(&mut self, pushes: impl Iterator<Item = (usize, DVec3, DVec3)>, h: f64) {
        let fade = (-h / HIT).exp();
        self.felt.retain_mut(|f| {
            f.2 *= fade;
            f.2.length() > 1e3
        });
        for (body, r, push) in pushes {
            let b = &self.mech.bodies[body];
            let at = b.rot.inverse() * r + self.rigid[body].com + b.from;
            match self.felt.iter_mut().find(|f| f.0 == body && f.1.distance_squared(at) < 100.0) {
                Some(f) => f.2 += push / HIT,
                None => self.felt.push((body, at, push / HIT)),
            }
        }
        let all: f64 = self.rigid.iter().map(|r| r.mass).sum();
        let slowed = self.felt.iter().map(|f| f.2).sum::<DVec3>() / all;
        let hard = slowed.length() / FALL;
        if hard < 2.5 {
            self.calm = self.rigid.iter().map(|r| (r.v, r.w)).collect();
        }
        match &self.worst {
            Some(w) if hard < w.hard() * 0.5 => self.crash = self.worst.take(),
            Some(w) if hard <= w.hard() => {}
            _ if hard > LEAST => {
                let turn: DQuat = self.mech.bodies[0].rot.inverse();
                self.worst = Some(Crash { slowed: turn * slowed, hits: self.felt.iter().map(|f| (f.0, f.1, f.2.length())).collect(), before: self.calm.clone() });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::drive::tests::model;
    use crate::motion::tests::at;
    use crate::play::floor::{Do, Kind};
    use crate::play::{tests::playing, Wish};

    /// A car with a mast on its roof that one stud holds, and a wall before it; how fast it is at the wall, and which
    /// parts of the model came off.
    fn crash(power: f64, brittle: bool) -> (crate::editor::Editor, Vec<usize>) {
        let (lib, mut parts, weights) = model(40);
        parts.push(at("mast", 0.0, -40.0, 0.0, 0.0));
        let mut ed = playing((lib, parts, weights));
        ed.floor(Do::Add(Kind::Wall)).unwrap();
        let p = ed.play();
        let o = p.ground.picked.unwrap();
        p.move_to(o, p.spot(700.0, 0.0, 0.0).0);
        (p.power, p.brittle) = (power, brittle);
        for _ in 0..200 {
            ed.drive_on(1.0 / 60.0, &Wish { ahead: 1.0, ..Wish::default() });
        }
        let lost = ed.play().lost.clone();
        (ed, lost)
    }

    #[test]
    fn in_a_hard_crash_what_is_held_weakly_falls_off() {
        // Not when it only bumps into it, and not when it is told not to.
        assert!(crash(1.0, true).1.is_empty());
        assert!(crash(5.0, false).1.is_empty());
        let (mut ed, lost) = crash(5.0, true);
        let (mast, before) = (ed.instances.len() - 1, ed.instances.len());
        assert_eq!(lost, [mast], "only the mast");
        let p = ed.play();
        let car = p.car.as_ref().unwrap();
        assert!(car.built().len() == before - 1 && p.drives && p.controls.len() == 1);
        let fell = car.world.things.last().unwrap();
        assert!(fell.at.0.distance(car.weight().1) > 120.0 && fell.at.0.y > -80.0, "it flew off: {}", fell.at.0);
        // What is left still drives.
        ed.floor(Do::Clear).unwrap();
        // It is whole again on its wheels, where it stood, and the model never changed.
        let p = ed.play();
        p.upright();
        let car = p.car.as_ref().unwrap();
        assert!(car.built().len() == before && p.lost.is_empty() && car.stands() && p.controls.len() == 1);
        assert_eq!(ed.instances.len(), before);
        let from = ed.play().car.as_ref().unwrap().weight().1;
        for _ in 0..60 {
            ed.drive_on(1.0 / 60.0, &Wish { ahead: -1.0, ..Wish::default() });
        }
        assert!(ed.play().car.as_ref().unwrap().weight().1.distance(from) > 300.0);
    }

    /// Its tracks stay on in a bump, though nothing but the way they lie holds them. Without one link a track is none.
    #[test]
    fn a_track_stays_on_until_a_link_breaks() {
        let (mut lib, parts, weights) = super::super::drive::tests::tank();
        let web = Web::new(&mut lib, &parts, &weights);
        let hit = |hard: f64| web.after(DVec3::X * hard * FALL, &[(0, DVec3::new(-100.0, -10.0, 0.0), 1.0)]);
        assert_eq!(hit(3.0).len(), 1, "all of it stays together");
        let link = crate::chain::loops(&parts)[0].parts[3];
        let less: Vec<Instance> = parts.iter().enumerate().filter(|p| p.0 != link).map(|p| p.1.clone()).collect();
        let mut car = Car::new(&mut lib, &less, &weights).unwrap();
        assert_eq!((car.tracks(), car.parts.len()), (1, less.len()));
        car.settle();
        car.run(0.1, &[]);
        assert!(car.weight().1.is_finite());
    }

    #[test]
    fn what_goes_on_without_a_part_goes_on_as_it_did() {
        let (mut lib, mut parts, weights) = model(40);
        parts.push(at("mast", 0.0, -40.0, 0.0, 0.0));
        let mut car = Car::new(&mut lib, &parts, &weights).unwrap();
        car.put(DVec3::new(300.0, 0.0, -200.0), 0.7);
        car.settle();
        for _ in 0..60 {
            car.run(1.0 / 60.0, &[super::super::drive::Order { to: 1.0, hold: false }]);
        }
        let web = Web::new(&mut lib, &parts, &weights);
        // Stopped as by a wall in front of its frame.
        let crash = |hard: f64| Crash { slowed: DVec3::X * hard * FALL, hits: vec![(car.mech.of[0], DVec3::new(-100.0, -20.0, 0.0), 1.0)], before: vec![] };
        assert!(car.shed(&mut lib, &weights, &web, &crash(2.0)).is_none());
        let (rest, off) = car.shed(&mut lib, &weights, &web, &crash(14.0)).unwrap();
        assert_eq!(off.iter().flat_map(|l| l.of.clone()).collect::<Vec<_>>(), [parts.len() - 1]);
        assert!((rest.speed() - car.speed()).abs() < 0.01 && rest.heading().dot(car.heading()) > 0.9999, "{} {}", rest.speed(), car.speed());
        let place = |c: &Car, k: usize| c.now_at(k, DVec3::ZERO);
        assert!((0..parts.len() - 1).all(|k| place(&rest, k).distance(place(&car, k)) < 0.01));
        assert!(off[0].thing.at.0.distance(car.weight().1) < 120.0);
    }
}
