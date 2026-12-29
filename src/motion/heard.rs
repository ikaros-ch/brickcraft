//! What can be heard of a car and of what lies about it: how its motors run, how its wheels roll and slide, and what
//! knocked against what. `play/sound.rs` makes sounds of it.

use super::drive::Car;
use super::engine::State;

/// From grams times (LDU a second) twice over to joules, and from LDU to metres.
const JOULE: f64 = 1.6e-10;
pub(super) const METRE: f64 = 4e-4;
/// What comes together slower than this (LDU a second) only leans: what lies still falls that fast within a step.
pub(super) const QUIET: f64 = 250.0;
/// No more knocks are kept than this.
const MOST: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knock {
    pub joules: f64,
    /// What the lighter of the two weighs.
    pub grams: f64,
    /// A tyre, not plastic.
    pub soft: bool,
}

impl Knock {
    /// Two that come closer at `near` (LDU a second) and stop each other with a push of `push`.
    pub(super) fn new(push: f64, near: f64, grams: f64, soft: bool) -> Option<Knock> {
        (near > QUIET && push > 0.0).then(|| Knock { joules: 0.5 * push * near * JOULE, grams, soft }).filter(|k| k.joules > 1e-6)
    }
}

/// A motor: how fast it turns (1: as fast as the real one with nothing to turn) and how hard it has to pull (0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Runs {
    pub pace: f64,
    pub load: f64,
    pub servo: bool,
}

/// A wheel on the floor: how fast it rolls and slides (metres a second), its share of the weight, what is under it (see
/// `things::GRIPS`) and whether it has a tyre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rolls {
    pub speed: f64,
    pub slides: f64,
    pub share: f64,
    pub on: u8,
    pub tyre: bool,
}

/// A petrol engine: its turns a minute, how far its throttle is open, and whether the starter turns it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fires {
    /// How often it fires in one turn.
    pub beats: f64,
    pub rpm: f64,
    pub throttle: f64,
    pub cranks: bool,
    /// Whether there is fire in it: one that is off only runs out.
    pub fire: bool,
}

#[derive(Clone, Default, Debug)]
pub struct Heard {
    pub motors: Vec<Runs>,
    pub engines: Vec<Fires>,
    pub wheels: Vec<Rolls>,
    /// How hard plastic drags over something (watts).
    pub drags: f64,
    pub knocks: Vec<Knock>,
    /// How many parts came off.
    pub snaps: usize,
    /// How hard the car was hit: by how much that changed how fast it goes (metres a second).
    pub blow: f64,
}

impl Heard {
    /// What came after it.
    pub fn add(&mut self, later: Heard) {
        (self.motors, self.engines, self.wheels, self.drags) = (later.motors, later.engines, later.wheels, later.drags);
        self.knocks.extend(later.knocks);
        loudest(&mut self.knocks);
        self.snaps += later.snaps;
        self.blow = self.blow.max(later.blow);
    }

    /// Another car beside it.
    pub fn beside(&mut self, other: Heard) {
        self.motors.extend(other.motors);
        self.engines.extend(other.engines);
        self.wheels.extend(other.wheels);
        self.drags += other.drags;
        self.knocks.extend(other.knocks);
        loudest(&mut self.knocks);
        self.snaps += other.snaps;
        self.blow = self.blow.max(other.blow);
    }
}

/// Only the hardest ones, if there are many.
pub(super) fn loudest(all: &mut Vec<Knock>) {
    if all.len() > MOST {
        all.sort_by(|a, b| b.joules.total_cmp(&a.joules));
        all.truncate(MOST);
    }
}

impl Car {
    /// What was to be heard since this was last asked.
    pub fn hear(&mut self) -> Heard {
        let motors = self.power.iter().zip(self.motors()).filter(|x| !x.1.petrol).map(|(p, m)| Runs { pace: p.pace.abs() / p.free.max(1e-6), load: p.works, servo: m.servo }).collect();
        let engines = self.mech.trains.iter().map(|t| &t.runs).map(|r| Fires { rpm: r.rpm, beats: r.engine.cylinders / 2.0, throttle: r.throttle, cranks: matches!(r.state, State::Cranks(_)), fire: r.state == State::Runs }).collect();
        let all = self.weight().0.max(1.0);
        let wheels = (self.wheels.iter())
            .filter(|w| w.load > 0.01 * all)
            .map(|w| {
                let b = &self.mech.bodies[w.body];
                let on = self.world.turf.as_ref().map_or(0, |t| t.on(b.pos + b.rot * w.at));
                let speed = self.rigid[w.body].w.dot(b.rot * w.axis).abs() * w.radius;
                Rolls { speed: speed * METRE, slides: w.slides * METRE, share: (w.load / all).min(1.0), on, tyre: w.tyre() }
            })
            .chain(self.rolling_tracks(all))
            .collect();
        let mut knocks = std::mem::take(&mut self.knocks);
        let blow = (2000.0 * knocks.iter().map(|k| k.joules).sum::<f64>().max(0.0) / all).sqrt();
        knocks.append(&mut self.world.knocks);
        loudest(&mut knocks);
        Heard { motors, engines, wheels, drags: self.drags * JOULE, knocks, snaps: 0, blow }
    }
}
