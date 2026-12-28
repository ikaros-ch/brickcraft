//! Cars of a derby that nobody drives: each goes for the car that is nearest, for yours a bit sooner than for the others,
//! backs off when it doesn't get on, and loses pieces as it is hit, until it falls into its bricks.

use super::drive::FALL;
use super::machines::{Machine, Rider};
use super::things::{Rolls, World};
use glam::{DQuat, DVec3};

/// No more of them than this.
pub const MOST: usize = 8;
/// How fast yours has to be for them to go as fast as they can, and how slowly they go at least (LDU a second).
const PACE: [f64; 2] = [1500.0, 5500.0];
/// So many hits as hard as they are fast, together, are the end of one.
const HOLDS: f64 = 4.5;
/// After so much of that it loses its bumpers, and what is on it.
pub const LOSES: [f64; 2] = [0.33, 0.66];
/// How well their tyres grip.
const TYRES: f64 = 0.85;
/// Seconds until all begin again when none is left.
const AGAIN: f64 = 8.0;

/// One of them.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Mind {
    /// How much it has been hit: at 1 it is out.
    pub hurt: f64,
    /// How many of its three groups of pieces are gone.
    pub lost: u8,
    /// It backs off for so long yet.
    back: f64,
    /// For how long it hasn't got on, and has lain on its side.
    stuck: f64,
    over: f64,
    /// Whom it goes for (the cars that are driven first), for how long yet, and how often it has chosen.
    aim: u8,
    picks: u32,
    keeps: f64,
    pub steer: f64,
    /// How far its wheels have rolled (LDU).
    pub rolled: f64,
    pub(super) was: DVec3,
}

/// Something between 0 and 1 that is always the same for the same two.
fn chance(a: usize, b: u32) -> f64 {
    let h = (a as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (b as u64 + 3).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    ((h ^ h >> 31).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 40) as f64 / (1u64 << 24) as f64
}

impl Machine {
    /// How many of them still drive.
    pub fn left(&self) -> usize {
        self.state.minds[..self.parts.len().min(MOST)].iter().filter(|m| m.lost < 3).count()
    }

    /// Before each step: whom each goes for, and how its wheels go.
    pub(super) fn drive(&mut self, w: &mut World, h: f64, cars: &[Rider]) {
        let mut s = self.state;
        let n = self.parts.len().min(MOST);
        let radius = self.half.x;
        let inside = |p: DVec3| (p - self.at).with_y(0.0).length() < radius;
        s.clock += h;
        // They wait until a car drives in, and stop when none is left there.
        let there = cars.iter().any(|c| inside(c.at));
        s.stage = match s.stage {
            0 if cars.iter().any(|c| inside(c.at) && c.v.length() > 250.0) => {
                (s.clock, s.pace) = (0.0, PACE[0]);
                1
            }
            1 if self.left() == 0 => {
                s.clock = 0.0;
                2
            }
            1 if s.clock > 4.0 => 0,
            1 if there => {
                s.clock = 0.0;
                1
            }
            2 if s.clock > AGAIN => {
                // (all stand where they began, and nobody is in their way)
                let free = |p: DVec3| cars.iter().all(|c| c.at.distance(p) > 500.0);
                if self.home[..n].iter().all(|p| free(p.0)) {
                    s.minds = Default::default();
                    for (k, i) in self.parts[..n].iter().enumerate() {
                        let t = &mut w.things[*i];
                        (t.gone, t.v, t.w) = (false, DVec3::ZERO, DVec3::ZERO);
                        t.at = self.home[k];
                        t.wake();
                    }
                    0
                } else {
                    2
                }
            }
            x => x,
        };
        s.busy = s.stage > 0;
        let fastest = cars.iter().filter(|c| inside(c.at)).map(|c| c.v.length()).fold(0.0, f64::max);
        s.pace = s.pace.max(fastest * 0.95).clamp(PACE[0], PACE[1]);
        // Where all are now.
        let spots: Vec<Option<(DVec3, DVec3)>> = (cars.iter().map(|c| inside(c.at).then_some((c.at, c.v))))
            .chain((0..n).map(|k| Some(&w.things[self.parts[k]]).filter(|_| s.minds[k].lost < 3).map(|t| (t.at.0, t.v))))
            .collect();
        for k in 0..n {
            let (i, m) = (self.parts[k], &mut s.minds[k]);
            if m.lost > 2 {
                continue;
            }
            let t = &w.things[i];
            let q = t.at.1;
            let own = |v: DVec3| q.inverse() * v;
            // What hit it in the last step: more than its tyres and the ground could do.
            let by = (t.v - m.was).with_y(0.0);
            let hit = by.length();
            if s.stage > 0 && hit > (0.05 * s.pace).max(2.0 * TYRES * FALL * h) {
                // (its front holds more)
                let front = own(by).z > 0.7 * hit;
                m.hurt += hit / s.pace / HOLDS * if front { 0.5 } else { 1.0 };
                if front && m.back <= 0.0 && hit > 0.15 * s.pace {
                    m.back = 0.5 + 0.6 * chance(k, m.picks);
                    m.keeps = 0.0;
                }
            }
            let up = (q * DVec3::NEG_Y).dot(DVec3::NEG_Y);
            m.over = if up < 0.4 { m.over + h } else { 0.0 };
            if m.over > 2.5 {
                m.hurt = 1.0;
            }
            let (ahead, at) = (own(t.v).dot(DVec3::NEG_Z), t.at.0);
            m.rolled += ahead * h;
            let mut goes = 0.0;
            if s.stage == 1 {
                // Whom it goes for.
                m.keeps -= h;
                let far = |j: usize| spots[j].map(|p| p.0.distance(at) * if j < cars.len() { 0.6 } else { 1.0 });
                if m.keeps <= 0.0 || spots.get(m.aim as usize).is_none_or(|p| p.is_none()) {
                    m.picks += 1;
                    m.keeps = 2.0 + 3.0 * chance(k + 9, m.picks);
                    let near = (0..spots.len()).filter(|j| *j != cars.len() + k).filter_map(|j| Some((j, far(j)? * (0.7 + 0.6 * chance(k * 8 + j, m.picks)))));
                    m.aim = near.min_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |x| x.0 as u8);
                }
                let (mut to, v) = spots[m.aim as usize].unwrap_or((self.at, DVec3::ZERO));
                to += v * (to.distance(at) / s.pace * 0.5).min(0.6);
                // (not out of the arena)
                let off = (at + t.v * 0.3 - self.at).with_y(0.0);
                if off.length() > radius * 0.8 {
                    // (along the wall it may do both)
                    let out = off.normalize().dot(q * DVec3::NEG_Z);
                    if out > -0.5 || off.length() > radius {
                        to = self.at;
                    } else {
                        // (nor backwards)
                        m.back = m.back.min(0.0);
                    }
                }
                let d = own(to - at);
                let side = d.x.atan2(-d.z);
                let top = s.pace * (1.0 - 0.25 * m.hurt);
                m.stuck = if ahead.abs() < 0.12 * top { m.stuck + h } else { 0.0 };
                if m.stuck > 0.6 {
                    // (or on again, when it can't go back either)
                    m.back = if m.back > 0.0 { 0.0 } else { 0.7 + 0.8 * chance(k, m.picks + 7) };
                    (m.stuck, m.keeps) = (0.0, 0.0);
                }
                m.back -= h;
                let turn = if m.back > 0.0 { -side.signum() * 0.45 } else { (side * 1.3).clamp(-0.55, 0.55) };
                m.steer += (turn - m.steer).clamp(-5.0 * h, 5.0 * h);
                goes = if m.back > 0.0 { -0.6 * top } else if side.abs() > 0.7 { 0.55 * top } else { top };
            }
            let t = &mut w.things[i];
            t.rolls = Some(Rolls { goes, pull: t.grams * (s.pace * 2.5).max(0.35 * FALL), steer: m.steer, grip: TYRES });
            if s.stage > 0 {
                t.wake();
            }
            m.was = t.v;
            // What comes off it now.
            let lost = LOSES.iter().filter(|x| m.hurt > **x).count() as u8 + u8::from(m.hurt >= 1.0);
            while m.lost < lost {
                let own = self.groups.get(k).map(|g| g[m.lost as usize].clone()).unwrap_or(0..0);
                w.drop(i, own);
                m.lost += 1;
            }
            if m.lost > 2 {
                w.things[i].gone = true;
            }
        }
        self.state = s;
        self.state.reads = self.left() as f64;
    }

    /// How its wheels stand, in its own frame: how far the front ones are turned, and how far all have rolled round.
    pub fn wheels(&self, k: usize, radius: f64) -> [DQuat; 2] {
        let m = &self.state.minds[k];
        let round = DQuat::from_rotation_x(-(m.rolled / radius).rem_euclid(std::f64::consts::TAU));
        [DQuat::from_rotation_y(-m.steer) * round, round]
    }
}
