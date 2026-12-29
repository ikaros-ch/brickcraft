//! The Play workspace: the model as something to drive about on an endless floor (`motion/drive.rs` is how it moves).
//! Its motors get keys by themselves, as a trial run shows what each is good for; the driver can choose others.

pub mod floor;
#[cfg(windows)]
mod hid;
pub mod keys;
pub mod pads;
pub mod rumble;
mod panel;
pub mod photo;
pub mod rewind;
pub mod skids;
pub mod sky;
pub mod sound;
pub mod bricks;
pub mod land;
pub mod machines;
pub mod rivals;
pub mod track;
pub mod two;

use crate::editor::Editor;
use crate::i18n::t;
use crate::look;
use crate::motion::breaks::Web;
use crate::motion::drive::{AHEAD, Car, Job, Order, ROUND, TRIAL};
use crate::motion::heard::Heard;
use crate::render::{self, Camera, Floor, Gpu};
use crate::tools::Icon;
use crate::{App, Mode};
use eframe::egui::{self, Align2, Color32, FontId, Key, Pos2, Rect, Sense, Stroke, Vec2};
use glam::{DMat3, DQuat, DVec3, Vec3};
use std::sync::Arc;
use keys::{Axis, Drive, Input, Kind, LetGo, Mouse, Now, Own, PadIn, Stick};

/// The workspace's name. (The Play of Movement and of the steps is another word in Greek.)
pub fn title() -> &'static str {
    if crate::i18n::greek() { "Παιχνίδι" } else { "Play" }
}

/// How strong the motors can be made (1: as the real ones).
pub const POWER: std::ops::RangeInclusive<f64> = 0.5..=5.0;
/// How fast a motor on each side turns the car, both together (degrees a second): a small one would spin like a top.
const SPIN: f64 = 160.0;
/// The keys of motors that neither drive nor steer, and what they have on a controller: one way and the other.
const SPARE: [[&str; 2]; 5] = [["key:I,pad:up", "key:K,pad:down"], ["key:U,pad:r1", "key:J,pad:l1"], ["key:O,pad:right", "key:L,pad:left"], ["key:Y", "key:H"], ["key:T", "key:G"]];
/// The same for the second of two players: the numbers, as they lie beside the arrows.
const SPARE_TWO: [[&str; 2]; 5] = [["key:8,pad:up", "key:5,pad:down"], ["key:7,pad:r1", "key:4,pad:l1"], ["key:9,pad:right", "key:6,pad:left"], ["key:1", "key:2"], ["key:3", "key:-"]];
/// How fast a servo turns while its key is held (radians a second), and at most when it goes somewhere by itself.
const SERVO: [f64; 2] = [1.5, 6.0];
/// How far ahead of where it is a servo is told to go at most (radians).
const LEAD: f64 = 0.5;

/// Where the camera is while driving.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Eye {
    /// Behind the car, turning with it.
    Behind,
    /// It goes along but doesn't turn.
    Beside,
    Above,
    /// With the eyes of the minifig that drives it.
    Driver,
}

impl Eye {
    pub const ALL: [(Eye, &'static str); 4] = [(Eye::Behind, "Behind the car"), (Eye::Beside, "From one side"), (Eye::Above, "From above"), (Eye::Driver, "As the minifig sees it")];
}

/// How much a minifig sees from top to bottom, and how far the wheel changes that (degrees).
const SIGHT: f32 = 62.0;
const SIGHTS: std::ops::RangeInclusive<f32> = 25.0..=95.0;

/// The minifig that drives, as the model has it: which part its head is, where its eyes are, which way it looks and
/// what is up for it, and what it can't see: the head and what it wears.
#[derive(Clone, Debug)]
pub struct Face {
    head: usize,
    eyes: DVec3,
    looks: DVec3,
    up: DVec3,
    pub worn: Vec<usize>,
}

/// What the driver wants now: each -1 to 1, ahead and to the right, and for the motors with keys of their own.
#[derive(Clone, Default, Debug)]
pub struct Wish {
    pub ahead: f64,
    pub right: f64,
    pub brake: bool,
    /// How far the clutch of a petrol engine is held open (0 to 1).
    pub clutch: f64,
    pub other: Vec<(usize, f64)>,
}

/// One motor and what it does.
#[derive(Clone)]
pub struct Control {
    /// Its part among all of the model.
    pub part: usize,
    pub name: String,
    /// What it is good for.
    pub good: Job,
    pub servo: bool,
    /// What the driver chose for it.
    pub own: Own,
    /// Its own keys, when it has any, and those for the angles that it goes to (of the second player).
    pub by: [Vec<Input>; 2],
    spots: Vec<Vec<Input>>,
    /// Its line in the model, and which wheel of its part it turns.
    line: Option<usize>,
    side: Option<&'static str>,
    /// The middle of its part as it is built.
    place: DVec3,
    /// It lets something down when it turns forwards.
    lowers: bool,
    /// Where a servo with its own keys is told to go (radians from how it is built).
    to: f64,
    /// The angles at which it changes gear (degrees), and the gears that are in there (parts of the model).
    pub stops: Vec<(f64, Vec<usize>)>,
    /// The angle that it was sent to by a key for that (degrees).
    goal: Option<f64>,
    /// Which way it was sent by a key that need not be held, and which keys were down before.
    on: f64,
    was: [bool; 2],
}

impl Control {
    /// What it does.
    pub fn job(&self) -> Job {
        if self.own.own && self.good != Job::Nothing { Job::Other } else { self.good }
    }

    /// Whether the key for one way turns it backwards: it is to lift things, and to go ahead.
    fn back(&self) -> bool {
        match self.good {
            Job::Drives { ahead, .. } => ahead < 0.0,
            Job::Other => self.lowers,
            _ => false,
        }
    }

    /// Which wheel of its part it turns, if it is inside one.
    pub fn side(&self) -> Option<&'static str> {
        self.side
    }

    /// From where to where a servo with its own keys turns (degrees on its dial).
    pub fn reach(&self, m: &crate::motion::Motor) -> [f64; 2] {
        let (low, high) = m.knows();
        let far = if m.dial.is_none() && self.own.let_go != LetGo::Stays { [m.built - 90.0, m.built + 90.0] } else { [low, high] };
        let from = self.own.from.unwrap_or(far[0]).clamp(low, high);
        [from, self.own.to.unwrap_or(far[1]).clamp(from, high)]
    }

    /// The keys that turn it to one of its angles, for the first or the second player.
    fn spot(&self, n: usize, who: usize) -> &[Input] {
        if who == 0 { self.own.spots.get(n).map_or(&[], |s| &s.by) } else { self.spots.get(n).map_or(&[], |s| s) }
    }

    /// Whether its keys change gear: one press for each.
    pub fn shifts(&self) -> bool {
        !self.stops.is_empty() && self.own.let_go == LetGo::Stays
    }

    /// Into the next gear, or out of one. `built`: the angle at which it stands as it is built.
    fn change_gear(&mut self, way: f64, built: f64) {
        let way = way * if self.own.turned != self.back() { -1.0 } else { 1.0 };
        let now = self.goal.unwrap_or(built + self.to.to_degrees());
        let [low, high] = [self.own.from.unwrap_or(f64::MIN), self.own.to.unwrap_or(f64::MAX)];
        let next = self.stops.iter().map(|s| s.0).filter(|a| (a - now) * way > 1.0 && (low..=high).contains(a)).min_by(|a, b| (a - now).abs().total_cmp(&(b - now).abs()));
        next.into_iter().for_each(|a| self.turn_to(a));
    }

    /// Sends it to that angle (degrees), where it stays until it is told something else.
    pub fn turn_to(&mut self, at: f64) {
        (self.goal, self.on) = (Some(at), 0.0);
    }

    /// Which way its keys, pushed that far, tell it to go.
    fn asked(&mut self, far: [f64; 2]) -> f64 {
        let down = far.map(|x| x > 0.5);
        for (k, way) in [1.0, -1.0].into_iter().enumerate() {
            if down[k] && !self.was[k] {
                self.on = if self.on == way { 0.0 } else { way };
            }
        }
        self.was = down;
        if self.own.let_go == LetGo::GoesOn { self.on } else { far[0] - far[1] }
    }
}

/// What can have a key.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Slot {
    /// Ahead, back, left, right, the brake and the clutch, as in `Drive`.
    Car(usize),
    /// One way and the other of a motor.
    Motor(usize, usize),
    /// One of the angles that a motor goes to.
    Spot(usize, usize),
}

/// What the car is called to do besides: with these keys, and these buttons of a controller.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Upright,
    Restart,
    Eye,
    Pause,
    Start,
}

const ACTS: [(Act, Key, PadIn, &str); 5] = [
    (Act::Upright, Key::R, PadIn::North, "on its wheels (held: back)"),
    (Act::Restart, Key::Backspace, PadIn::Select, "to the start"),
    (Act::Eye, Key::C, PadIn::West, "camera"),
    (Act::Pause, Key::P, PadIn::Start, "pause"),
    (Act::Start, Key::E, PadIn::L3, "engine on or off"),
];

/// The key of the first or the second player for that. What is for both has only one.
fn act_key(a: Act, key: Key, who: usize) -> Option<Key> {
    match (who, a) {
        (0, _) => Some(key),
        (_, Act::Upright) => Some(Key::Enter),
        (_, Act::Eye) => Some(Key::Period),
        (_, Act::Start) => Some(Key::Comma),
        _ => None,
    }
}

/// A key is being chosen.
struct Ask {
    slot: Slot,
    /// What has been down since before: that doesn't count.
    held: Now,
}

pub struct Play {
    /// The model that it is made from.
    key: String,
    /// Which player this is (0 or 1), and the other one when two play (`two`): everything that both have in common is
    /// in the one that is not the other's mate.
    who: usize,
    mate: Option<Box<Play>>,
    /// The model of this car, when it is another than the open one.
    pub other: Option<Arc<two::Other>>,
    pub car: Option<Car>,
    pub controls: Vec<Control>,
    pub drive: Drive,
    /// What drives the whole car of this player: that of `drive` that is theirs.
    ways: [Vec<Input>; 6],
    asks: Option<Ask>,
    /// The key just chosen, until it is let go.
    quiet: Option<Input>,
    /// What was pressed a moment ago.
    before: Now,
    /// The motor whose choices are open in the panel, and the one pointed at there.
    open: Option<usize>,
    pointed: Option<usize>,
    /// The teeth of the gears that driving rings go into.
    pub teeth: std::collections::HashMap<usize, u32>,
    /// Why it can't drive, or what is not as it should be.
    pub trouble: Vec<String>,
    /// It only drives with a driving ring in a gear.
    needs_gear: bool,
    /// Whether anything makes it drive.
    pub drives: bool,
    /// The weights are guessed from the size of the parts.
    pub guessed: bool,
    pub power: f64,
    pub flipped: bool,
    pub paused: bool,
    pub eye: Eye,
    pub show_middle: bool,
    /// The middle of its weight and where it looks, at the start.
    first: (DVec3, DVec3),
    /// How far the pedal is down and the wheel turned: keys take a moment.
    pedal: f64,
    wheel: f64,
    /// Whether the driver has found the keys.
    driven: bool,
    /// A servo is on its way to where it was told to go.
    going: bool,
    /// How long nothing has moved.
    rest: f32,
    /// What the mouse has turned the camera by, and how much steeper it looks down because of a hill.
    turn: Vec2,
    /// It is seen from the front, until it drives.
    front: bool,
    lift: f32,
    dist: f32,
    /// Where the camera looks and which way.
    at: DVec3,
    yaw: f32,
    /// Who sits in it, if anybody does, how their head is held a moment later, and how much they see (degrees).
    face: Option<Face>,
    held: DQuat,
    sight: f32,
    /// Counts the cars, so that a new one is sent to the graphics card.
    made: u64,
    /// What else stands on the floor, and the floor as it was last drawn.
    pub ground: floor::Ground,
    shown: Option<Floor>,
    /// How far away the camera was told to be.
    far: Option<f32>,
    /// A place that the next picture shows in the middle instead of the car, and which way it looks there (radians).
    pub glance: Option<(DVec3, f32)>,
    /// The clock, when there is a track.
    pub race: track::Race,
    /// The sky over it all.
    pub sky: sky::Sky,
    /// Whether parts fall off in a hard crash, how those of the car hold together, the whole car once some did, and
    /// which parts of the model they are; and when that was last.
    pub brittle: bool,
    /// In a realistic project: what is plugged into what on the car (for this `made`), and the motors without power
    /// and why.
    wires: Option<crate::wiring::Wiring>,
    wired: Option<(u64, bool)>,
    /// What its petrol engine lacks to run.
    pub starves: Vec<String>,
    /// It is another model than the open one and has nothing that gives its motors power: then they don't need any, also
    /// while the open one is Realistic.
    pub plain: bool,
    pub dead: Vec<(usize, String)>,
    web: Option<Web>,
    whole: Option<(Car, Vec<Control>)>,
    pub lost: Vec<usize>,
    fell: Option<std::time::Instant>,
    /// What was to be heard since somebody last listened.
    pub heard: Option<Heard>,
    /// Where it has been, to go back there.
    pub trail: rewind::Trail,
    /// The marks of its tyres.
    pub skids: skids::Skids,
}

impl Play {
    /// The gears that motor `k` has put in now, by their teeth; None when it changes no gears.
    pub fn gear(&self, k: usize) -> Option<String> {
        let own: Vec<usize> = self.controls[k].stops.iter().flat_map(|s| s.1.iter().copied()).collect();
        let now = self.car.as_ref()?.in_gear();
        let mine: Vec<Option<usize>> = now.into_iter().filter(|g| g.gears.iter().any(|p| own.contains(p))).map(|g| g.now).collect();
        let named = |p: usize| self.teeth.get(&p).map_or("?".to_string(), |n| n.to_string());
        let v: Vec<String> = mine.iter().flatten().map(|p| named(*p)).collect();
        (!mine.is_empty()).then(|| if v.is_empty() { t("out of gear").to_string() } else { format!("{} {}", v.join(" + "), t("teeth")) })
    }

    /// It could drive, but all of its driving rings are out of gear.
    pub fn out_of_gear(&self) -> bool {
        self.drives && self.needs_gear && self.car.as_ref().is_some_and(|c| c.in_gear().iter().all(|g| g.now.is_none()))
    }

    /// What keeps it from driving, and what is good to know.
    pub fn notes(&self) -> Vec<String> {
        self.trouble.iter().cloned().chain(self.out_of_gear().then(|| self.gear_note(None))).collect()
    }

    /// The angles (radians from how it is built) of the servos that change gear, for the gears that it is in now.
    fn shifted(&self) -> Vec<(usize, Option<&'static str>, f64)> {
        let Some(c) = &self.car else { return vec![] };
        let now = c.in_gear();
        let one = |(k, x): (usize, &Control)| {
            let m = &c.motors()[k];
            let own: Vec<usize> = x.stops.iter().flat_map(|s| s.1.iter().copied()).collect();
            let mut mine: Vec<usize> = now.iter().filter_map(|g| g.now).filter(|p| own.contains(p)).collect();
            mine.sort();
            let alike = |s: &&(f64, Vec<usize>)| {
                let mut v = s.1.clone();
                v.sort();
                v == mine
            };
            let to = |s: &(f64, Vec<usize>)| (s.0 - m.built).to_radians();
            let at = x.stops.iter().filter(alike).map(to).min_by(|a, b| (a - m.angle).abs().total_cmp(&(b - m.angle).abs()))?;
            Some((x.part, x.side, at))
        };
        self.controls.iter().enumerate().filter(|c| c.1.shifts()).filter_map(one).collect()
    }

    /// Whether two motors turn it like a tank: one on each side.
    fn tank(&self) -> bool {
        // (which way each turns the car when it brings it ahead)
        let to = |side: f64| self.controls.iter().any(|c| matches!(c.job(), Job::Drives { ahead, right } if right * ahead.signum() * side > ROUND));
        to(1.0) && to(-1.0) && !self.controls.iter().any(|c| matches!(c.job(), Job::Steers { .. }))
    }

    pub fn steers(&self) -> bool {
        self.tank() || self.controls.iter().any(|c| matches!(c.job(), Job::Steers { .. }))
    }

    /// Whether any motor is there to drive the car ahead with.
    pub fn goes(&self) -> bool {
        self.drives && self.controls.iter().any(|c| matches!(c.job(), Job::Drives { .. }))
    }

    /// Every motor with keys of its own has some: the first pairs that nothing else uses.
    pub fn assign(&mut self) {
        let (who, two) = (self.who, self.mate.is_some());
        self.ways = self.drive.of(who).clone();
        if two && who == 0 {
            // (the arrows are for the second player, unless they were chosen)
            let plain = Drive::default();
            for (w, k) in self.ways.iter_mut().zip(0..6).filter(|x| *x.0 == plain.by[x.1]) {
                w.retain(|i| !plain.second[k].contains(i) || i.pad());
            }
        }
        let chosen = |c: &Control, who: usize| -> Vec<Input> {
            let spots = c.own.spots.iter().flat_map(|s| if who == 0 { &s.by } else { &s.second });
            c.own.of(who).iter().flatten().flatten().chain(spots).copied().collect()
        };
        let own = || self.controls.iter().filter(|c| c.job() == Job::Other);
        let mut used: Vec<Input> = self.ways.iter().flatten().copied().collect();
        used.extend(own().flat_map(|c| chosen(c, who)));
        if let Some(m) = &self.mate {
            // (nobody gets a key that the other one has)
            let o = if self.unlike() { m } else { &*self };
            let theirs = o.controls.iter().filter(|c| c.job() == Job::Other).flat_map(|c| chosen(c, 1 - who));
            used.extend(o.drive.of(1 - who).iter().flatten().copied().chain(theirs).filter(|i| !i.pad()));
        }
        let spare = if who == 0 { SPARE } else { SPARE_TWO };
        let mut spare = spare.map(|p| p.map(keys::list)).into_iter().filter(|p| !p.iter().flatten().any(|i| !i.pad() && used.contains(i))).collect::<Vec<_>>().into_iter();
        self.controls.iter_mut().for_each(|c| (c.by, c.spots) = Default::default());
        // Those that always have keys of their own come first: theirs don't change when another gets some.
        let mut own: Vec<&mut Control> = self.controls.iter_mut().filter(|c| c.job() == Job::Other).collect();
        own.sort_by_key(|c| c.good != Job::Other);
        for c in own {
            let first = if c.own.of(who).iter().any(Option::is_none) { spare.next() } else { None };
            // (what was taken for something else on a controller isn't offered again)
            let first = first.unwrap_or_default().map(|v| v.into_iter().filter(|i| !used.contains(i)).collect::<Vec<_>>());
            // The second player has the same on a controller as the first, unless something else was chosen.
            let pads = |v: &[Input]| v.iter().filter(|i| i.pad() && !self.ways.iter().flatten().any(|w| w == *i)).copied().collect::<Vec<_>>();
            c.by = std::array::from_fn(|k| match (&c.own.of(who)[k], &c.own.by[k]) {
                (Some(v), _) => v.clone(),
                (None, Some(v)) => first[k].iter().filter(|i| !i.pad()).copied().chain(pads(v)).collect(),
                _ => first[k].clone(),
            });
            if who == 1 {
                c.spots = c.own.spots.iter().map(|s| if s.second.is_empty() { pads(&s.by) } else { s.second.clone() }).collect();
            }
        }
    }

    pub fn by(&self, s: Slot) -> &[Input] {
        match s {
            Slot::Car(k) => &self.ways[k],
            Slot::Motor(k, way) => &self.controls[k].by[way],
            Slot::Spot(k, n) => self.controls[k].spot(n, self.who),
        }
    }

    fn set_by(&mut self, s: Slot, v: Vec<Input>) {
        let who = self.who;
        match s {
            Slot::Car(k) => self.drive.of_mut(who)[k] = v,
            Slot::Motor(k, way) => {
                // (its other key stays what it is)
                let c = &mut self.controls[k];
                *c.own.of_mut(who) = std::array::from_fn(|w| Some(if w == way { v.clone() } else { c.by[w].clone() }));
            }
            Slot::Spot(k, n) => self.controls[k].own.spots.get_mut(n).into_iter().for_each(|s| if who == 0 { s.by = v.clone() } else { s.second = v.clone() }),
        }
        self.assign();
    }

    /// Everything that listens to a key now.
    pub fn slots(&self) -> Vec<Slot> {
        let car = (0..6).filter(|k| match k {
            2 | 3 => self.steers(),
            5 => self.goes() && self.car.as_ref().is_some_and(|c| c.has_clutch()),
            _ => self.goes(),
        }).map(Slot::Car);
        let own = self.controls.iter().enumerate().filter(|c| c.1.job() == Job::Other).flat_map(|(k, c)| [Slot::Motor(k, 0), Slot::Motor(k, 1)].into_iter().chain((0..c.own.spots.len()).map(move |n| Slot::Spot(k, n))));
        car.chain(own).collect()
    }

    pub fn uses(&self, i: Input) -> bool {
        self.slots().iter().any(|s| self.by(*s).contains(&i))
    }

    /// Gives it this key instead of the one it had on the same thing: the keyboard and the mouse, or a controller of
    /// this kind. A stick comes with its other way for the other way round.
    pub fn give(&mut self, s: Slot, i: Input, kind: Kind) {
        let other = match s {
            Slot::Car(k @ 0..4) => Some(Slot::Car(k ^ 1)),
            Slot::Car(_) | Slot::Spot(..) => None,
            Slot::Motor(k, way) => Some(Slot::Motor(k, 1 - way)),
        };
        self.take(s, i.pad().then_some(kind));
        self.set_by(s, [vec![i], self.by(s).to_vec()].concat());
        if i.by_degrees() {
            self.follow(s);
        }
        if let (Some(o), Some(back)) = (other, i.opposite()) {
            self.take(o, i.pad().then_some(kind));
            self.set_by(o, [vec![back], self.by(o).to_vec()].concat());
        }
    }

    /// A servo stands where its stick does, as long as nothing else was chosen.
    fn follow(&mut self, s: Slot) {
        if let Slot::Motor(k, _) = s {
            let c = &mut self.controls[k];
            if c.servo && c.own.let_go == LetGo::Stays {
                c.own.let_go = LetGo::Back;
            }
        }
    }

    /// What pushes these two by degrees: a stick, triggers or the mouse.
    pub fn axis(&self, pair: [Slot; 2], kind: Kind) -> Option<Axis> {
        let of = |s: Slot| self.by(s).iter().copied().filter(|i| i.by_degrees() && (!i.pad() || i.on(kind))).collect::<Vec<_>>();
        let (one, other) = (*of(pair[0]).first()?, of(pair[1]));
        Some((one, other.iter().find(|o| one.opposite() == Some(**o)).or(other.first()).copied()))
    }

    /// Lets this stick, or these triggers, push them, or none. Their keys and buttons stay.
    pub fn set_axis(&mut self, pair: [Slot; 2], to: Option<Axis>, kind: Kind) {
        for (s, new) in pair.into_iter().zip([to.map(|a| a.0), to.and_then(|a| a.1)]) {
            let left = self.by(s).iter().copied().filter(|i| !i.by_degrees() || i.pad() && !i.on(kind));
            self.set_by(s, new.into_iter().chain(left).collect());
        }
        if to.is_some() {
            self.follow(pair[0]);
        }
    }

    /// Takes away its keys, or what it has on a controller of this kind.
    pub fn take(&mut self, s: Slot, kind: Option<Kind>) {
        let left = self.by(s).iter().filter(|i| kind.map_or(i.pad(), |k| !i.on(k))).copied().collect();
        self.set_by(s, left);
    }

    /// What the driver asks for with what is pressed now.
    pub fn wish(&mut self, now: &Now) -> Wish {
        let [ahead, back, left, right, brake, clutch] = self.ways.each_ref().map(|b| now.of(b));
        let built: Vec<f64> = self.car.iter().flat_map(|c| c.motors()).map(|m| m.built).collect();
        let (who, own) = (self.who, self.controls.iter_mut().enumerate().filter(|c| c.1.job() == Job::Other));
        let one = |(k, c): (usize, &mut Control)| {
            let (far, was) = ([now.of(&c.by[0]), now.of(&c.by[1])], c.was);
            let mut x = c.asked(far);
            if c.shifts() {
                x = 0.0;
                for (n, way) in [1.0, -1.0].into_iter().enumerate() {
                    if c.was[n] && !was[n] {
                        c.change_gear(way, built.get(k).copied().unwrap_or(0.0));
                    }
                }
            }
            match (0..c.own.spots.len()).find(|n| now.of(c.spot(*n, who)) > 0.5).map(|n| c.own.spots[n].at) {
                Some(at) => {
                    c.turn_to(at);
                    (k, 0.0)
                }
                None => (k, x),
            }
        };
        let other = own.map(one).collect();
        Wish { ahead: ahead - back, right: right - left, brake: brake > 0.5, clutch, other }
    }

    fn act(&mut self, a: Act) {
        match a {
            Act::Upright => self.upright(),
            Act::Restart => {
                self.restart();
                self.each(Play::settle);
            }
            Act::Eye => {
                let at = Eye::ALL.iter().position(|e| e.0 == self.eye).unwrap_or(0);
                let next = (1..=4).map(|k| Eye::ALL[(at + k) % 4].0).find(|e| *e != Eye::Driver || self.face().is_some());
                self.eye = next.unwrap_or(Eye::Behind);
                self.settle();
            }
            Act::Pause => self.paused = !self.paused,
            Act::Start => self.car.iter_mut().for_each(|c| c.turn_key()),
        }
    }

    /// What each motor is told.
    fn orders(&mut self, w: &Wish, dt: f64) -> Vec<Order> {
        let tank = self.tank();
        // How much of the motors goes into turning it.
        let fast = self.controls.iter().filter_map(|c| match c.job() {
            Job::Drives { right, .. } => Some(right.abs() / TRIAL),
            _ => None,
        });
        let much = (SPIN / fast.sum::<f64>().max(1.0)).clamp(0.2, 1.0);
        let Some(car) = &self.car else { return vec![] };
        let motors = car.motors();
        let mut out = Vec::new();
        self.going = false;
        for (k, c) in self.controls.iter_mut().enumerate() {
            let m = &motors[k];
            let much_of = c.own.speed;
            out.push(match c.job() {
                Job::Drives { ahead, right } => {
                    // (one that only turns the car round has no part in going ahead)
                    let go = if ahead.abs() > AHEAD { self.pedal * ahead.signum() } else { 0.0 };
                    let turn = if tank { much * self.wheel * right.signum() } else { 0.0 };
                    Order { to: much_of * (go + turn).clamp(-1.0, 1.0), hold: w.brake || tank && self.wheel != 0.0 }
                }
                Job::Steers { right, left } => {
                    let to = much_of * if self.wheel > 0.0 { right * self.wheel } else { left * -self.wheel };
                    // A motor that isn't a servo goes there and stops.
                    let run = ((to - m.angle) * 6.0).clamp(-1.0, 1.0);
                    if m.servo { Order { to, hold: true } } else { Order { to: if run.abs() < 0.05 { 0.0 } else { run }, hold: true } }
                }
                Job::Other => {
                    let x = w.other.iter().find(|o| o.0 == k).map_or(0.0, |o| o.1) * if c.own.turned != c.back() { -1.0 } else { 1.0 };
                    if x.abs() > 0.02 {
                        c.goal = None;
                    }
                    let goal = c.goal.map(|g| (g.clamp(m.knows().0, m.knows().1) - m.built).to_radians());
                    if let Some(goal) = goal {
                        let was = c.to;
                        c.to += (goal - c.to).clamp(-SERVO[1] * much_of * dt, SERVO[1] * much_of * dt);
                        self.going |= c.to != was;
                        // (a motor that isn't a servo runs until it is there)
                        let run = ((goal - m.angle) * 6.0).clamp(-1.0, 1.0) * much_of;
                        let still = run.abs() < 0.05;
                        self.going |= !m.servo && !still;
                        Order { to: if m.servo { c.to } else if still { 0.0 } else { run }, hold: true }
                    } else if m.servo {
                        let [low, high] = c.reach(m).map(|x| (x - m.built).to_radians());
                        let was = c.to;
                        c.to = if c.own.let_go == LetGo::Stays {
                            // (it is not told to go far beyond where something holds it)
                            let near = c.to.clamp(m.angle - LEAD, m.angle + LEAD);
                            if x == 0.0 { c.to } else { near + x * SERVO[0] * much_of * dt }
                        } else {
                            let rest = 0f64.clamp(low, high);
                            let goal = rest + x.abs() * (if x > 0.0 { high } else { low } - rest);
                            c.to + (goal - c.to).clamp(-SERVO[1] * much_of * dt, SERVO[1] * much_of * dt)
                        };
                        c.to = c.to.clamp(low, high);
                        self.going |= c.to != was;
                        Order { to: c.to, hold: true }
                    } else {
                        Order { to: x * much_of, hold: true }
                    }
                }
                Job::Nothing => Order::default(),
            });
        }
        out
    }

    /// What the motors are told when this is asked for, and whether anything is.
    fn told(&mut self, dt: f64, w: &Wish) -> (Vec<Order>, bool) {
        // Keys are all or nothing: the pedal and the wheel follow them in a moment.
        let near = |now: f64, to: f64, by: f64| now + (to - now).clamp(-by, by);
        // (with its clutch open, an engine can rev while the brake holds the wheels)
        let open = w.clutch > 0.5 && self.car.as_ref().is_some_and(|c| c.has_clutch());
        self.car.iter_mut().for_each(|c| {
            c.press_clutch(w.clutch);
            c.press_brakes(w.brake);
        });
        self.pedal = near(self.pedal, if w.brake && !open { 0.0 } else { w.ahead.clamp(-1.0, 1.0) }, dt * 5.0);
        self.wheel = near(self.wheel, w.right.clamp(-1.0, 1.0), dt * 5.0);
        let asked = self.car.as_ref().is_some_and(|c| c.hums()) || self.pedal != 0.0 || self.wheel != 0.0 || w.other.iter().any(|o| o.1 != 0.0);
        self.driven |= asked;
        let orders = self.orders(w, dt);
        (orders, asked || self.going)
    }

    /// Lets `dt` seconds pass. Whether anything still moves.
    pub fn run(&mut self, dt: f64, w: &Wish) -> bool {
        self.run_both(dt, [w, &Wish::default()])
    }

    /// The same when two play: this one and the other ask for that. One that goes back in time isn't there meanwhile.
    pub fn run_both(&mut self, dt: f64, w: [&Wish; 2]) -> bool {
        let (orders, mut asked) = self.told(dt, w[0]);
        let (second, too) = self.mate.as_mut().map_or((vec![], false), |m| m.told(dt, w[1]));
        asked |= too;
        let (power, brittle) = (self.power, self.brittle);
        let Some(car) = &mut self.car else { return false };
        (car.boost, car.brittle) = (power, brittle);
        for (k, c) in self.controls.iter().enumerate() {
            if let Job::Drives { ahead, .. } = c.job() {
                car.mirror(k, ahead < 0.0);
            }
        }
        if !asked && self.rest > 0.5 && self.mate.as_ref().is_none_or(|m| m.rest > 0.5) {
            // (the clock goes on all the same)
            self.race.waits(dt);
            self.mate.iter_mut().for_each(|m| m.race.waits(dt));
            return self.race.since.is_some() || self.mate.as_ref().is_some_and(|m| m.race.since.is_some());
        }
        let mut world = std::mem::take(&mut car.world);
        let mut all: Vec<(&mut Car, &[Order])> = Vec::with_capacity(2);
        if self.mate.is_none() || !self.trail.holds() {
            all.push((car, &orders));
        }
        if let Some(m) = self.mate.as_mut().filter(|m| !m.trail.holds()) {
            if let Some(c) = &mut m.car {
                (c.boost, c.brittle) = (power, brittle);
                all.push((c, &second));
            }
        }
        if !all.is_empty() {
            crate::motion::drive::run(&mut world, &mut all, dt);
        }
        let moves = asked || all.iter().any(|c| c.0.moves()) || world.moves() || world.busy();
        self.car.as_mut().unwrap().world = world;
        self.each(|p| {
            if p.mate.is_none() || !p.trail.holds() {
                p.ran(dt, moves);
            }
        });
        true
    }

    /// The car has driven on for `dt` seconds.
    fn ran(&mut self, dt: f64, moves: bool) {
        let Some(car) = &mut self.car else { return };
        let (heard, broken) = (car.hear(), std::mem::take(&mut car.world.broken));
        self.heard.get_or_insert_default().add(heard);
        if !broken.is_empty() {
            self.fell_apart(broken);
        }
        self.rest = if moves { 0.0 } else { self.rest + dt as f32 };
        self.count_up();
        let wheels = self.car.as_ref().map_or(vec![], |c| c.skids());
        self.mark(&wheels, dt);
        self.remember(dt);
        let Some(car) = &self.car else { return };
        if let Some(c) = &self.ground.course {
            if let Some((seconds, power)) = self.race.go(c, car.weight().1, dt, self.power) {
                // (the model keeps the best of its own car)
                let best = !self.race.again && self.other.is_none() && self.ground.items.iter_mut().find(|i| i.kind.ground()).is_some_and(|i| i.beaten(power, seconds));
                self.race.tell(seconds, best);
            }
        }
    }

    /// Whether motors need power and cables can tear; then other parts can break off too, until that is switched off.
    pub fn make_real(&mut self, real: bool) {
        self.brittle |= real && !self.drive.real;
        self.drive.real = real;
        self.mate.iter_mut().for_each(|m| m.drive.real = real);
    }

    /// Whether no motor that drives it has power.
    pub fn powerless(&self) -> bool {
        let mut own = self.controls.iter().enumerate().filter(|c| matches!(c.1.good, Job::Drives { .. })).peekable();
        own.peek().is_some() && own.all(|c| self.dead.iter().any(|d| d.0 == c.0))
    }

    /// The marks that its wheels leave now.
    pub(crate) fn mark(&mut self, wheels: &[Option<crate::motion::drive::Skid>], dt: f64) {
        let steps = self.ground.steps();
        self.skids.slide(wheels, dt, self.trail.now(), steps.as_ref());
    }

    /// Its front is the other end.
    pub fn flip(&mut self) {
        if self.unlike() {
            // (what is the front of one is not that of the other)
            self.flipped = !self.flipped;
            return self.turn_round();
        }
        self.each(|p| {
            p.flipped = !p.flipped;
            p.turn_round();
        });
    }

    fn turn_round(&mut self) {
        let Some(car) = &mut self.car else { return };
        car.ahead = -car.ahead;
        self.first.1 = -self.first.1;
        let whole = self.whole.iter_mut().flat_map(|w| {
            w.0.ahead = -w.0.ahead;
            w.1.iter_mut()
        });
        for c in self.controls.iter_mut().chain(whole) {
            match &mut c.good {
                Job::Drives { ahead, .. } => *ahead = -*ahead,
                Job::Steers { right, left } => std::mem::swap(right, left),
                _ => {}
            }
        }
    }

    /// What fell off is on it again, and it stands where it was.
    fn mend(&mut self) {
        let Some((mut car, mut controls)) = self.whole.take() else { return };
        let who = self.who;
        // (what came off other things stays)
        self.sweep(|f| f.of.is_none() && f.who == who);
        if let Some(mut now) = self.car.take() {
            car.world = std::mem::take(&mut now.world);
            let way = now.heading();
            car.put(now.weight().1, way.x.atan2(way.z) - car.ahead.x.atan2(car.ahead.z));
        }
        // (keys may have been chosen since)
        rewind::keep_keys(&self.controls, &mut controls);
        (self.car, self.controls, self.web, self.fell) = (Some(car), controls, None, None);
        (self.open, self.pointed, self.asks) = (None, None, None);
        self.lost.clear();
        self.trail.shape = 0;
        self.made += 1;
    }

    /// Back on its wheels where it is, and whole.
    pub fn upright(&mut self) {
        // (it stays in its gear, also when the car has all its parts again)
        let gears = self.shifted();
        self.mend();
        let turned: Vec<(usize, f64)> = gears.iter().filter_map(|g| Some((self.controls.iter().position(|c| (c.part, c.side) == (g.0, g.1))?, g.2))).collect();
        self.again(|c| c.upright(&turned));
        self.make_room(&turned);
        for (k, to) in turned {
            self.controls[k].to = to;
        }
    }

    /// Back to where it began, and everything else too (also the other player).
    pub fn restart(&mut self) {
        self.lay();
        self.each(Play::line_up);
    }

    fn line_up(&mut self) {
        self.race.stop();
        // On a track it stands behind the line and looks along it.
        let start = self.ground.begin;
        self.again(|c| match start {
            Some((at, way)) => c.put(at, way.x.atan2(way.z) - c.ahead.x.atan2(c.ahead.z)),
            None => c.put(DVec3::ZERO, 0.0),
        });
        if self.who == 1 {
            self.beside();
        }
        self.first = self.car.as_ref().map_or(self.first, |c| (c.weight().1, c.heading()));
        self.trail.forget();
        self.skids.stay();
    }

    /// Puts the car before one of the machines, where it only has to drive on.
    pub fn visit(&mut self, k: usize) -> Option<()> {
        use crate::motion::machines::Kind;
        self.mend();
        let c = self.car.as_ref()?;
        let m = c.world.machines.get(k)?;
        // (the cannon looks at it, from as far as its bricks fly well)
        let (off, way) = match m.kind {
            Kind::Cannon => (DVec3::NEG_Z * 1100.0, DVec3::Z),
            // (in the arena, before all of them)
            Kind::Rivals => (DVec3::Z * m.half.y * 0.75, DVec3::NEG_Z),
            _ => (DVec3::Z * (m.half.y + c.size() + 60.0), DVec3::NEG_Z),
        };
        let (at, way) = (m.at + m.turn * off, m.turn * way);
        self.race.stop();
        self.again(|c| c.put(at, way.x.atan2(way.z) - c.ahead.x.atan2(c.ahead.z)));
        self.trail.forget();
        self.skids.stay();
        Some(())
    }

    fn again(&mut self, how: impl FnOnce(&mut Car)) {
        self.car.iter_mut().for_each(|c| c.boost = self.power);
        if let Some(c) = &mut self.car {
            how(c);
            c.clear();
            c.settle();
        }
        self.controls.iter_mut().for_each(|c| (c.to, c.on, c.goal) = (0.0, 0.0, None));
        (self.pedal, self.wheel, self.rest) = (0.0, 0.0, 0.0);
    }

    /// How far it is from where it began: ahead and to the right (LDU), and how far it has turned (degrees).
    pub fn gone(&self) -> [f64; 3] {
        let Some(c) = &self.car else { return [0.0; 3] };
        let (way, now, d) = (self.first.1, c.heading(), c.weight().1 - self.first.0);
        let right = way.cross(DVec3::NEG_Y);
        [d.dot(way), d.dot(right), now.dot(right).atan2(now.dot(way)).to_degrees()]
    }

    /// Looks from there, from so far away (LDU).
    pub fn see(&mut self, from: &str, far: Option<f32>) -> Option<()> {
        self.eye = match from {
            "behind" => Eye::Behind,
            "beside" => Eye::Beside,
            "above" => Eye::Above,
            "minifig" if self.face().is_some() => Eye::Driver,
            _ => return None,
        };
        self.far = far.map(|f| f.clamp(50.0, 90_000.0));
        Some(())
    }

    /// The camera as it is, to be given back after a picture from another one.
    pub fn seen_from(&self) -> (Eye, Option<f32>) {
        (self.eye, self.far)
    }

    pub fn look_again(&mut self, (eye, far): (Eye, Option<f32>)) {
        (self.eye, self.far) = (eye, far);
    }

    /// The minifig in the car, unless there is none or its head fell off.
    pub fn face(&self) -> Option<&Face> {
        let c = self.car.as_ref()?;
        self.face.as_ref().filter(|f| c.parts.contains(&f.head))
    }

    /// How its head is held: its own -z, -y and -x are turned ahead, up and to the right.
    fn nods(&self) -> Option<DQuat> {
        let (f, c) = (self.face()?, self.car.as_ref()?);
        let to = |way: DVec3| (c.now_at(f.head, f.eyes + way) - c.now_at(f.head, f.eyes)).normalize_or_zero();
        let (ahead, up) = (to(f.looks), to(f.up));
        Some(DQuat::from_mat3(&DMat3::from_cols(up.cross(ahead), -up, -ahead)).normalize())
    }

    /// Whether the picture is what the minifig sees.
    fn drives_itself(&self) -> bool {
        self.eye == Eye::Driver && self.face().is_some()
    }

    /// Its eyes, which way it looks and what is up for it, with what the mouse or the stick turned it by.
    fn sees(&self) -> Option<[DVec3; 3]> {
        let (f, c) = (self.face().filter(|_| self.eye == Eye::Driver)?, self.car.as_ref()?);
        let ((side, ahead), (down, level)) = ((self.turn.x as f64).sin_cos(), (self.turn.y as f64).sin_cos());
        let way = DVec3::new(-side, 0.0, -ahead);
        Some([c.now_at(f.head, f.eyes), self.held * (way * level + DVec3::Y * down), self.held * (DVec3::NEG_Y * level + way * down)])
    }

    fn wheel_or_pedal(&self) -> bool {
        self.pedal != 0.0 || self.car.as_ref().is_some_and(|c| c.speed().abs() > 0.05)
    }

    /// The camera, a moment later.
    fn look(&mut self, dt: f32) -> Camera {
        let mut cam = Camera { fov: 40f32.to_radians(), dist: self.dist, ..Camera::default() };
        if let Some(car) = &self.car {
            let (mid, way) = (car.weight().1, car.heading());
            let to = DVec3::new(mid.x, mid.y.max(-400.0 - self.ground.high(mid)), mid.z);
            // (straight along with it, up and down more gently)
            self.at = DVec3::new(to.x, self.at.y + (to.y - self.at.y) * (dt as f64 * 6.0).min(1.0), to.z);
            if let Some(q) = self.nods() {
                // (nobody's head shakes as hard as the car)
                self.held = self.held.slerp(q, (dt as f64 * 14.0).min(1.0));
            }
            if self.eye != Eye::Beside {
                let want = (-way.x).atan2(-way.z) as f32;
                let d = (want - self.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                self.yaw += d * (dt * 3.5).min(1.0);
            }
            if self.front && self.wheel_or_pedal() {
                self.turn.x -= self.turn.x * (dt * 3.0).min(1.0);
                self.front = self.turn.x.abs() > 0.01;
            }
        }
        let (yaw, pitch) = match self.eye {
            // (under a sky it looks far enough ahead to see it)
            Eye::Behind | Eye::Beside | Eye::Driver => (0.0, if self.sky == sky::Sky::Plain { 0.42 } else { 0.24 }),
            Eye::Above => (0.0, 1.5),
        };
        cam.yaw = self.yaw + yaw + self.turn.x;
        cam.pitch = (pitch + self.turn.y).clamp(0.03, 1.55);
        let more = self.clear(&cam) - cam.pitch;
        self.lift += (more - self.lift) * (dt * if more > self.lift { 6.0 } else { 1.5 }).min(1.0);
        cam.pitch += self.lift;
        cam
    }

    /// How steeply it has to look down at least, so that no hill is between it and the car.
    fn clear(&self, cam: &Camera) -> f32 {
        let Some(t) = self.ground.turf.as_ref().filter(|t| t.hilly()) else { return cam.pitch };
        let way = DVec3::new((cam.yaw as f64).sin(), 0.0, (cam.yaw as f64).cos());
        let near = self.car.as_ref().map_or(100.0, |c| c.size() * 0.7);
        let steep = (1..=48).map(|k| cam.dist as f64 * k as f64 / 48.0).filter(|s| *s > near).map(|s| ((t.high(self.at + way * s) + 40.0 + self.at.y) / s).atan() as f32);
        steep.fold(cam.pitch, f32::max).min(1.5)
    }

    /// The camera at once where it belongs.
    fn settle(&mut self) {
        (self.turn, self.sight) = (Vec2::ZERO, SIGHT);
        self.held = self.nods().unwrap_or(DQuat::IDENTITY);
        if let Some(car) = &self.car {
            let way = car.heading();
            self.yaw = (-way.x).atan2(-way.z) as f32 + if self.eye == Eye::Beside { 0.9 } else { 0.0 };
            self.at = car.weight().1;
            // (what a hall shows is seen from the front, with the hall behind it)
            self.front = false;
            if let Some(i) = self.ground.under().filter(|_| self.eye == Eye::Behind && self.ground.land.is_some() && self.ground.course.is_none()) {
                let d = (i.turn.to_radians() as f32 - self.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                if d.abs() > 2.0 {
                    (self.front, self.turn.x) = (true, d.clamp(-2.6, 2.6));
                }
            }
            self.lift = 0.0;
            self.dist = self.far.unwrap_or((car.size() as f32 * 4.6).clamp(150.0, 6000.0));
        }
    }

    /// The point that everything is drawn from: near the car, where the floor's pattern begins anew.
    pub fn base(&self) -> DVec3 {
        DVec3::new((self.at.x / 640.0).round() * 640.0, 0.0, (self.at.z / 640.0).round() * 640.0)
    }

    fn worn(&self) -> &[usize] {
        self.face().map_or(&[], |f| &f.worn)
    }

    /// Where each piece is, and the floor as `cam` sees it (`cam` looks at the car).
    fn scene(&self, cam: &mut Camera, aspect: f32, dark: bool) -> (Vec<(usize, glam::Mat4)>, Floor) {
        let base = self.base();
        cam.target = (self.at - base).as_vec3() + Vec3::Y * -8.0;
        let (colour, back, air) = self.sky.look(dark);
        // (a track is seen from farther away)
        let far = (cam.dist * 14.0 + 4000.0).max(if self.ground.turf.is_some() { 160_000.0 } else { 24_000.0 });
        cam.sees = far;
        let mut floor = Floor { view: cam.view_proj(aspect), eye: cam.eye(), colour, back, far, mid: cam.target, wide: self.car.as_ref().map_or(200.0, |c| c.size() as f32 * 2.0).clamp(200.0, 1500.0), air };
        if let Some([eye, way, up]) = self.sees() {
            let (eye, way, up) = ((eye - base).as_vec3(), way.as_vec3(), up.as_vec3());
            let wide = glam::camera::rh::proj::directx::perspective(self.sight.to_radians(), aspect.max(0.01), 1.5, far);
            (floor.view, floor.eye) = (wide * glam::camera::rh::view::look_at_mat4(eye, eye + way, up), eye);
        }
        let eye = floor.eye.as_dvec3() + base;
        (self.poses(base, self.drives_itself(), Some(eye).filter(|_| self.sees().is_none())), floor)
    }

    /// Where each piece is. `headless`: without the head of the minifig that drives; `eye`: without what hides the car
    /// from there.
    fn poses(&self, base: DVec3, headless: bool, eye: Option<DVec3>) -> Vec<(usize, glam::Mat4)> {
        let Some(world) = self.car.as_ref().map(|c| &c.world) else { return vec![] };
        let (mut at, mut n) = (Vec::new(), 0);
        for p in self.players() {
            let Some(c) = &p.car else { continue };
            let (own, worn) = (c.poses(base), c.with(p.worn()));
            at.extend(own.iter().enumerate().map(|(k, m)| (n + k, *m)));
            n += own.len();
            // The minifig's own head is the last piece, one for each it goes with. It doesn't see that itself.
            if !headless || p.who != self.who {
                at.extend(worn.iter().enumerate().map(|(k, b)| (n + k, own[*b])));
            }
            n += worn.len();
        }
        at.extend(self.ground.poses(&world.things, base, eye.map(|e| (e, self.at))).into_iter().map(|(k, m)| (n + k, m)));
        at
    }

    /// The parts of each of those pieces but the things: of one car after the other.
    fn pieces(&self) -> Vec<Vec<crate::ldraw::Instance>> {
        self.players().iter().flat_map(|p| p.car.as_ref().map_or(vec![], |c| c.pieces(p.worn()))).collect()
    }
}

/// The minifig that drives: of those that look ahead the foremost.
fn driver(lib: &mut crate::ldraw::Library, inst: &[crate::ldraw::Instance], car: &Car, turned: bool) -> Option<Face> {
    let ahead = if turned { -car.ahead } else { car.ahead };
    let of = |lib: &mut crate::ldraw::Library, k: usize| (lib.description(&inst[k].name), inst[k].m.as_dmat4(), lib.part(&inst[k].name).body());
    let mut best: Option<(f64, Face, DVec3)> = None;
    for k in car.parts.iter().copied() {
        let (desc, m, b) = of(lib, k);
        if !crate::figures::is_head(&desc) {
            continue;
        }
        // (the eyes are a little above the middle of a head, at the front of it)
        let mid = m.transform_point3(b.center().as_dvec3());
        let eyes = m.transform_point3(DVec3::new(b.center().x as f64, (b.min.y + (b.max.y - b.min.y) * 0.45) as f64, b.min.z as f64 - 0.5));
        let looks = m.transform_vector3(DVec3::NEG_Z).normalize_or_zero();
        let good = (looks.dot(ahead) * 2.0).round() * 1e4 + eyes.dot(ahead);
        if looks != DVec3::ZERO && best.as_ref().is_none_or(|x| good > x.0) {
            best = Some((good, Face { head: k, eyes, looks, up: m.transform_vector3(DVec3::NEG_Y).normalize_or_zero(), worn: vec![k] }, mid));
        }
    }
    let (_, mut face, mid) = best?;
    for k in car.parts.iter().copied().filter(|k| *k != face.head) {
        let (desc, m, b) = of(lib, k);
        if crate::figures::is_figure(&desc) && m.transform_point3(b.center().as_dvec3()).distance(mid) < 20.0 {
            face.worn.push(k);
        }
    }
    Some(face)
}

/// These parts of `doc` as something to drive: the car that they are, what each motor does on it, its keys as the model
/// has them, and why it can't drive.
fn fitted(lib: &mut crate::ldraw::Library, weights: &crate::clutch::Weights, inst: &[crate::ldraw::Instance], doc: &crate::ldraw::Document, sm: &crate::ldraw::SubModel) -> Play {
    let car = Car::new(lib, inst, weights);
    let mut jobs = car.as_ref().map_or(vec![], |c| c.jobs());
    let drives = jobs.iter().any(|j| matches!(j, Job::Drives { .. })) && car.as_ref().is_some_and(|c| c.wheels() > c.loose_wheels || c.wheels() == 0);
    if !drives {
        // (what moves it a little without a wheel on an axle turns something else)
        jobs.iter_mut().filter(|j| matches!(j, Job::Drives { .. })).for_each(|j| *j = Job::Other);
    }
    // (a model that is not in a file has no lines)
    let lines = Some(crate::ldraw::own_lines(doc, sm)).filter(|l| l.len() == inst.len());
    let drive = doc.drive(sm);
    let mut called = |k: usize| crate::ldraw::shown_name(&inst[k].name, &lib.description(&inst[k].name));
    let parts: Vec<usize> = car.iter().flat_map(|c| c.motors().iter().map(|m| c.parts[m.part])).collect();
    let sides: Vec<Option<&'static str>> = car.iter().flat_map(|c| c.motors().iter().map(|m| m.wheel.map(|w| if w == crate::motion::Side::Left { "left" } else { "right" }))).collect();
    let servos: Vec<bool> = car.iter().flat_map(|c| c.motors().iter().map(|m| m.servo)).collect();
    let which: Vec<Option<&str>> = car.iter().flat_map(|c| c.motors().iter().map(|m| m.which())).collect();
    let names: Vec<String> = parts.iter().zip(which).map(|(k, w)| (called(*k), w)).map(|(n, w)| w.map_or(n.clone(), |w| format!("{n} ({w})"))).collect();
    let controls: Vec<Control> = jobs
        .iter()
        .enumerate()
        .map(|(k, job)| {
            let alike = names.iter().filter(|n| **n == names[k]).count();
            let nth = names[..=k].iter().filter(|n| **n == names[k]).count();
            let name = if alike > 1 { format!("{} ({nth})", names[k]) } else { names[k].clone() };
            let i = &inst[parts[k]];
            let lowers = *job == Job::Other && car.as_ref().is_some_and(|c| c.lowers(k));
            let b = lib.part(&i.name).bbox();
            let line = lines.as_ref().map(|l| l[parts[k]]);
            let own = Own::read(line.and_then(|l| doc.part(l)).and_then(|p| p.play.as_deref()), sides[k]);
            Control { part: parts[k], name, good: *job, servo: servos[k], own, by: Default::default(), line, side: sides[k], spots: vec![], stops: car.as_ref().map_or(vec![], |c| c.stops(k)), place: i.m.transform_point3((b.min + b.max) / 2.0).as_dvec3(), lowers, to: 0.0, goal: None, on: 0.0, was: [false; 2] }
        })
        .collect();
    let geared: std::collections::BTreeSet<usize> = car.iter().flat_map(|c| c.in_gear()).flat_map(|g| g.gears).collect();
    let teeth = geared.into_iter().filter_map(|p| crate::motion::shift::teeth(lib, &inst[p].name).map(|n| (p, n))).collect();
    let mut trouble = Vec::new();
    if let Some(c) = &car {
        let loose = c.loose_wheels;
        if jobs.is_empty() && c.engines().is_empty() {
            trouble.push(t("It has no motor. In Build, search for \"Power Functions motor\", add one and put the axle of a wheel in it.").to_string());
        }
        if c.engines().iter().any(|e| !e.1) {
            trouble.push(t("The shaft of its engine turns nothing. Put a clutch and a gearbox on it, or a shaft adapter.").to_string());
        }
        if c.wheels() == 0 && c.tracks() == 0 {
            trouble.push(t("It has no wheels.").to_string());
        }
        if loose > 0 {
            trouble.push(format!("{} {loose}. {}", t("Wheels that are not on an axle:"), t("In Build, use Connect to push each onto its axle.")));
        }
        for (k, c) in controls.iter().enumerate().filter(|c| c.1.good == Job::Nothing) {
            let held = car.as_ref().is_some_and(|x| x.motors()[k].stalled);
            trouble.push(format!("{}: {}", c.name, if held { t("the parts on it hold it fast.") } else { t("nothing is in it that it could turn.") }));
        }
        if !drives && loose == 0 && c.wheels() + c.tracks() > 0 && jobs.iter().any(|j| *j != Job::Nothing) {
            trouble.push(t("No motor turns a wheel that stands on the floor.").to_string());
        }
    } else {
        trouble.push(t("There is nothing to drive yet. Build a car or open one.").to_string());
    }
    let ahead: Vec<usize> = controls.iter().enumerate().filter(|c| matches!(c.1.good, Job::Drives { .. })).map(|c| c.0).collect();
    let needs_gear = car.as_ref().is_some_and(|c| c.needs_gear(&ahead));
    let flipped = drive.turned;
    let face = car.as_ref().and_then(|c| driver(lib, inst, c, flipped));
    let mut p = Play { car, teeth, controls, drive, trouble, needs_gear, drives, guessed: weights.source.is_none(), flipped, face, ..Play::empty() };
    if flipped {
        p.turn_round();
    }
    p
}

impl Editor {
    /// The model to play with, made anew after an edit.
    pub fn play(&mut self) -> &mut Play {
        let key = self.model_key();
        if self.play.as_ref().is_none_or(|p| p.key != key) {
            self.make_play(key);
        }
        self.wire_up();
        self.play.as_mut().unwrap()
    }

    /// Finds out which motors have power, whenever the car has other parts than before.
    fn wire_up(&mut self) {
        let Some(p) = &self.play else { return };
        let stale = |p: &Play| p.wired != Some((p.made, p.drive.real));
        let (one, other) = (stale(p), p.mate.as_ref().is_some_and(|m| stale(m)));
        if one {
            self.wire_one();
        }
        if other {
            self.change_seats();
            self.wire_one();
            self.change_seats();
        }
    }

    fn wire_one(&mut self) {
        let Some(p) = &mut self.play else { return };
        let real = p.drive.real;
        p.wired = Some((p.made, real));
        let Some(car) = &mut p.car else { return };
        let inst = car.built().to_vec();
        let guest = p.other.is_some();
        let wires = (real || guest).then(|| crate::wiring::Wiring::new(&mut self.lib, &inst, &[]));
        let mut called = |k: usize| crate::ldraw::shown_name(&inst[k].name, &self.lib.description(&inst[k].name));
        let mut why: Vec<Option<String>> = car.motors().iter().map(|m| wires.as_ref()?.why(m.part, &mut called)).collect();
        // (once it lost something it is as it was before)
        if p.whole.is_none() {
            p.plain = guest && why.iter().all(|w| w.is_some());
        }
        p.wires = wires.filter(|_| real && !p.plain);
        if p.wires.is_none() {
            why.iter_mut().for_each(|w| *w = None);
        }
        // (a gearbox has no cable: the engine before it needs some)
        let driven = car.motors().iter().map(|m| m.petrol && m.dead).collect::<Vec<_>>();
        for (k, w) in why.iter_mut().enumerate().filter(|x| car.motors()[x.0].petrol) {
            *w = driven[k].then(|| t(crate::motion::engine::ALONE).to_string());
        }
        let lacks: Vec<Vec<(String, bool)>> = car.engines().iter().map(|e| p.wires.as_ref().map_or(vec![], |w| w.starves(&mut self.lib, &inst, e.0))).collect();
        car.feed(&lacks.iter().map(|l| [l.is_empty(), !l.iter().any(|x| x.1)]).collect::<Vec<_>>());
        p.starves = lacks.concat().into_iter().map(|x| x.0).collect();
        car.unplug(why.iter().map(|w| w.is_some()));
        p.dead = why.into_iter().enumerate().filter_map(|(k, w)| Some((k, w?))).collect();
    }

    /// Lets `dt` seconds pass; what a crash breaks off falls off. Whether anything still moves.
    pub fn drive_on(&mut self, dt: f64, w: &Wish) -> bool {
        self.drive_both(dt, [w, &Wish::default()])
    }

    /// The same when two play.
    pub fn drive_both(&mut self, dt: f64, w: [&Wish; 2]) -> bool {
        let moves = self.play().run_both(dt, w);
        self.come_off();
        if self.play().mate.is_some() {
            self.change_seats();
            self.come_off();
            self.change_seats();
        }
        moves
    }

    /// What a crash broke off the car falls off, and cables that it pulled too far tear.
    fn come_off(&mut self) {
        let p = self.play();
        let crash = p.car.as_mut().and_then(|c| c.crash.take());
        let (brittle, real) = (p.brittle, p.drive.real);
        if !brittle && !real {
            return;
        }
        if p.web.is_none() {
            let weights = self.part_weights();
            let p = self.play.as_mut().unwrap();
            p.web = p.car.as_ref().map(|c| Web::new(&mut self.lib, c.built(), &weights));
        }
        if let Some(c) = crash.filter(|_| brittle) {
            self.break_off(|car, lib, weights, web| car.shed(lib, weights, web, &c));
        }
        // Cables that something pulls too far tear.
        let p = self.play();
        let off = p.wires.as_ref().zip(p.car.as_ref()).map_or(vec![], |(w, c)| w.torn(|k, at| c.shifted(k, at)));
        if !off.is_empty() && p.web.is_some() {
            self.break_off(|car, lib, weights, web| car.without(lib, weights, web, &off));
        }
    }

    /// Takes off what comes off in this way. The model stays as it is.
    fn break_off(&mut self, how: impl FnOnce(&Car, &mut crate::ldraw::Library, &crate::clutch::Weights, &Web) -> Option<(Car, Vec<crate::motion::breaks::Loose>)>) {
        let weights = self.part_weights();
        let Some(p) = &mut self.play else { return };
        let (Some(car), Some(web)) = (&p.car, &p.web) else { return };
        let Some((rest, loose)) = how(car, &mut self.lib, &weights, web) else { return };
        let side = |m: &crate::motion::Motor| m.wheel.map(|w| if w == crate::motion::Side::Left { "left" } else { "right" });
        let before = std::mem::take(&mut p.controls);
        p.controls = rest.motors().iter().filter_map(|m| before.iter().find(|c| (c.part, c.side) == (rest.parts[m.part], side(m))).cloned()).collect();
        let mut was = p.car.replace(rest).unwrap();
        p.car.as_mut().unwrap().runs_on(&was);
        was.stop_engines();
        p.whole.get_or_insert((was, before));
        p.heard.get_or_insert_default().snaps += loose.iter().map(|l| l.of.len()).sum::<usize>();
        p.car.as_mut().unwrap().world.stir();
        for l in loose {
            p.lost.extend(l.of);
            let look = Arc::new(floor::seen(&mut self.lib, &l.parts));
            p.fell_off(None, floor::Look::Own(look), l.parts.into(), l.thing);
        }
        p.reshaped();
        (p.web, p.fell) = (None, Some(std::time::Instant::now()));
        (p.open, p.pointed, p.asks) = (None, None, None);
        p.made += 1;
    }

    fn make_play(&mut self, key: String) {
        self.keep_guest();
        let mut before = self.play.take();
        let weights = self.part_weights();
        let sm = self.sm();
        let mut p = fitted(&mut self.lib, &weights, &self.instances, &self.doc, &sm);
        before.iter_mut().filter(|b| b.who == 1).for_each(|b| b.change_seats());
        let two = before.as_ref().is_some_and(|b| b.mate.is_some());
        p.key = key;
        p.sky = before.as_ref().map_or_else(|| sky::Sky::kept(&crate::load_settings()), |b| b.sky);
        p.brittle = p.drive.real;
        if let Some(b) = before {
            (p.made, p.power, p.eye, p.show_middle) = (b.made + 1, b.power, b.eye, b.show_middle);
            p.open = b.open.filter(|k| *k < p.controls.len());
            p.brittle = b.brittle || p.drive.real && !b.drive.real;
        }
        p.assign();
        p.restart();
        self.play = Some(p);
        self.furnish();
        let p = self.play.as_mut().unwrap();
        p.restart();
        p.settle();
        if two {
            self.two_players(true);
        }
    }

    /// Writes into the model what its motors are driven by, once that was changed. It is the same car still.
    pub fn keep_controls(&mut self) {
        let key = self.model_key();
        let Some(p) = self.play.as_ref().filter(|p| p.key == key && p.other.is_none()) else { return };
        let sm = self.sm();
        let said = |c: &Control| c.line.and_then(|l| self.doc.part(l)).map(|q| Own::read(q.play.as_deref(), c.side));
        let new: Vec<(usize, Option<String>)> = (p.controls.iter())
            .filter(|c| said(c).is_some_and(|was| was != c.own))
            .map(|c| (c.line.unwrap(), Own::write(&p.controls.iter().filter(|x| x.part == c.part).map(|x| (x.side, &x.own)).collect::<Vec<_>>())))
            .collect();
        let drive = Drive { turned: p.flipped, ..p.drive.clone() };
        // (what is only in memory has nowhere to be written)
        let same = new.is_empty() && (self.doc.drive(&sm) == drive || p.controls.iter().all(|c| c.line.is_none()));
        let count = self.doc.lines.len();
        if !same {
            self.push_undo();
            for (l, note) in new {
                if let crate::ldraw::Line::Part(q) = &mut self.doc.lines[l] {
                    q.play = note;
                }
            }
            self.doc.set_drive(&sm, &drive);
        }
        if !self.keep_floor() && same {
            return;
        }
        self.dirty = true;
        self.edits += 1;
        if self.doc.lines.len() != count {
            self.selection.clear();
            self.refresh();
        }
        let (key, sm) = (self.model_key(), self.sm());
        let lines = crate::ldraw::own_lines(&self.doc, &sm);
        let Some(p) = &mut self.play else { return };
        p.key = key;
        // As it is written, and the same for every copy of a submodel.
        for c in &mut p.controls {
            c.line = lines.get(c.part).copied();
            c.own = Own::read(c.line.and_then(|l| self.doc.part(l)).and_then(|q| q.play.as_deref()), c.side);
        }
        p.assign();
        p.tell_mate();
    }

    /// A picture of the car as it is now, from the camera that follows it; of two players both, beside each other.
    pub fn play_picture(&mut self, size: [u32; 2]) -> Result<image::RgbaImage, String> {
        let meshes = self.play_meshes();
        if self.play().mate.is_none() || self.play().glance.is_some() {
            return self.one_picture(&meshes, size);
        }
        let half = [(size[0].saturating_sub(4) / 2).max(1), size[1]];
        let one = self.one_picture(&meshes, half)?;
        self.change_seats();
        let other = self.one_picture(&meshes, half);
        self.change_seats();
        let mut all = image::RgbaImage::from_pixel(size[0], size[1], image::Rgba([0, 0, 0, 255]));
        image::imageops::replace(&mut all, &one, 0, 0);
        image::imageops::replace(&mut all, &other?, (size[0] - half[0]) as i64, 0);
        Ok(all)
    }

    fn one_picture(&mut self, meshes: &[Arc<render::Mesh>], size: [u32; 2]) -> Result<image::RgbaImage, String> {
        let p = self.play();
        p.settle();
        let mut cam = p.look(0.0);
        cam.yaw += 0.6;
        let eye = p.eye;
        if let Some((at, yaw)) = p.glance.take() {
            (p.at, cam.yaw, p.eye) = (at, yaw, Eye::Behind);
        }
        cam.pitch = p.clear(&cam);
        let (at, floor) = p.scene(&mut cam, size[0] as f32 / size[1] as f32, true);
        p.eye = eye;
        match self.offscreen.get_or_insert_with(render::Headless::new) {
            Ok(h) => {
                let p = self.play.as_ref().unwrap();
                h.mark(p.lots(), p.base().as_vec3());
                h.driven(meshes, &at, &floor, size)
            }
            Err(e) => Err(e.clone()),
        }
    }

    fn play_meshes(&mut self) -> Vec<Arc<render::Mesh>> {
        self.dress_track();
        let pieces = self.play().pieces();
        let cars: Vec<Arc<render::Mesh>> = pieces.iter().map(|p| Arc::new(floor::seen(&mut self.lib, p))).collect();
        cars.into_iter().chain(self.play().ground.meshes().cloned()).collect()
    }
}

// ---------------------------------------------------------------- the window

const BUTTONS: [(egui::PointerButton, Mouse); 5] = [
    (egui::PointerButton::Primary, Mouse::Left),
    (egui::PointerButton::Secondary, Mouse::Right),
    (egui::PointerButton::Middle, Mouse::Middle),
    (egui::PointerButton::Extra1, Mouse::Back),
    (egui::PointerButton::Extra2, Mouse::Forward),
];

/// Play's picture on the graphics card, and which car is in it.
#[derive(Default)]
pub struct Stage {
    gpu: Option<Gpu>,
    made: u64,
    /// The volume is being changed.
    louder: bool,
    /// Whose controls the panel shows, and whose view the mouse is in, when two play.
    pub(super) shows: usize,
    hand: usize,
    /// Since when it fills the screen.
    full: Option<std::time::Instant>,
    /// What the part under the mouse told, when and where.
    tells: Option<(std::time::Instant, Pos2, Option<crate::point::Card>)>,
}

/// The colours of the two players.
const PLAYERS: [Color32; 2] = [Color32::from_rgb(18, 122, 214), Color32::from_rgb(208, 42, 34)];

/// The views of one or two players: side by side, or one above the other in a narrow window.
fn views(all: Rect, two: bool) -> Vec<Rect> {
    if !two {
        return vec![all];
    }
    let (mid, half) = (all.center(), 1.0);
    if all.width() > all.height() * 1.25 {
        vec![Rect::from_min_max(all.min, Pos2::new(mid.x - half, all.bottom())), Rect::from_min_max(Pos2::new(mid.x + half, all.top()), all.max)]
    } else {
        vec![Rect::from_min_max(all.min, Pos2::new(all.right(), mid.y - half)), Rect::from_min_max(Pos2::new(all.left(), mid.y + half), all.max)]
    }
}

impl App {
    /// All that is pressed now: on the keyboard, with the mouse over the picture and on the controllers.
    fn play_pressed(&mut self, ctx: &egui::Context, who: usize, view: Rect, over: bool) -> Now {
        let two = self.play().two();
        let pads = self.pads.get_or_insert_with(|| pads::Pads::watch(ctx.clone()));
        // (alone one can drive with any of them)
        let pads = if two { pads.hands()[who].take().into_iter().collect() } else { pads.all() };
        let mut now = Now::default();
        let typing = ctx.text_edit_focused();
        ctx.input(|i| {
            // (a window that others lie before hears nothing of its keys being let go)
            if !i.focused {
                return;
            }
            pads.iter().for_each(|p| p.now(&mut now));
            if !typing && !i.modifiers.command && !i.modifiers.alt {
                i.keys_down.iter().for_each(|k| now.add(Input::Key(*k), 1.0));
            }
            if i.pointer.press_origin().is_some_and(|p| view.contains(p)) {
                for (b, m) in BUTTONS {
                    now.add(Input::Mouse(m), i.pointer.button_down(b) as i32 as f64);
                }
            }
            if let Some(at) = i.pointer.hover_pos().filter(|_| over) {
                let y = i.smooth_scroll_delta.y;
                now.add(Input::Mouse(if y > 0.0 { Mouse::WheelUp } else { Mouse::WheelDown }), (y.abs() > 0.5) as i32 as f64);
                // From the middle, where a little doesn't count, to near the edge.
                let d = (at - view.center()) / (view.size() * 0.4);
                for (d, less, more) in [(d.x, Mouse::ToLeft, Mouse::ToRight), (d.y, Mouse::ToTop, Mouse::ToBottom)] {
                    now.add(Input::Mouse(if d < 0.0 { less } else { more }), ((d.abs() - 0.12) / 0.88) as f64);
                }
            }
        });
        now
    }

    /// The controller that this player drives with.
    pub(super) fn pad_of(&mut self, who: usize) -> Option<pads::Pad> {
        let two = self.play().two();
        let pads = self.pads.as_mut()?;
        if two { pads.hands()[who].take() } else { pads.all().into_iter().next() }
    }

    /// The kind of controller whose names are shown, if there is one.
    fn pad_kind(&mut self, who: usize) -> Option<Kind> {
        self.pad_of(who).map(|p| p.kind)
    }

    /// While a key is being chosen: takes what is pressed next.
    fn play_asks(&mut self, ctx: &egui::Context, now: &Now, kind: Kind) {
        let view = self.view_rect;
        let p = self.play();
        let Some(ask) = &mut p.asks else { return };
        let mut got = now.new_since(&ask.held).filter(Input::pad);
        // (what was held and is let go counts the next time)
        ask.held.0.iter_mut().for_each(|(i, x)| *x = x.min(now.of(&[*i])));
        let slot = ask.slot;
        let (mut none, mut leave) = (None, false);
        ctx.input_mut(|i| {
            for e in &i.raw.events {
                match e {
                    egui::Event::Key { key: Key::Escape, pressed: true, .. } => leave = true,
                    egui::Event::Key { key: Key::Delete, pressed: true, .. } => none = Some(()),
                    egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } if !modifiers.command && !modifiers.alt => got = Some(Input::Key(*key)),
                    egui::Event::PointerButton { pos, button, pressed: true, .. } => match BUTTONS.iter().find(|b| b.0 == *button && view.contains(*pos)) {
                        Some(b) => got = Some(Input::Mouse(b.1)),
                        None => leave = true,
                    },
                    egui::Event::MouseWheel { delta, .. } if i.pointer.hover_pos().is_some_and(|p| view.contains(p)) && delta.y != 0.0 => {
                        got = Some(Input::Mouse(if delta.y > 0.0 { Mouse::WheelUp } else { Mouse::WheelDown }))
                    }
                    _ => {}
                }
            }
        });
        if leave {
            p.asks = None;
        } else if none.is_some() {
            p.take(slot, None);
            p.take(slot, Some(kind));
            p.asks = None;
            p.tell_mate();
        } else if let Some(i) = got {
            p.give(slot, i, kind);
            (p.asks, p.quiet) = (None, Some(i));
            p.tell_mate();
        }
    }

    /// The keys that do something once.
    pub(crate) fn play_keys(&mut self, ctx: &egui::Context) {
        if ctx.text_edit_focused() || self.play().players().iter().any(|p| p.asks.is_some()) {
            return;
        }
        let ctrl = |k: Key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, k));
        if ctrl(Key::S) {
            self.keep_controls();
            self.save(false);
        }
        if ctrl(Key::O) {
            self.open_dialog();
        }
        if self.play_poses() {
            return;
        }
        let p = self.play();
        // (a motor may have been given one of them)
        let hit = |p: &Play, k: Key| ctx.input(|i| i.key_pressed(k) && !i.modifiers.command && !i.modifiers.alt) && !p.taken(Input::Key(k));
        // (whether R is held is seen where the car drives)
        p.each(|p| {
            for (a, key, ..) in ACTS.into_iter().filter(|a| a.0 != Act::Upright) {
                if act_key(a, key, p.who).is_some_and(|k| hit(p, k)) {
                    p.act(a);
                }
            }
        });
        if hit(p, Key::F) {
            p.each(Play::settle);
        }
        if hit(p, Key::F11) {
            self.fill_screen(ctx, !self.view.fullscreen);
        }
        let p = self.play();
        if hit(p, Key::M) {
            self.sound.on ^= true;
            self.sound.save();
        }
        let p = self.play();
        if p.ground.picked.is_some() {
            if hit(p, Key::Escape) {
                p.ground.picked = None;
                return;
            }
            if hit(p, Key::Delete) {
                self.do_floor(floor::Do::Remove);
                return;
            }
        }
        let p = self.play();
        if hit(p, Key::Escape) {
            if self.view.fullscreen {
                return self.fill_screen(ctx, false);
            }
            self.mode = Mode::Build;
            self.mesh_dirty = true;
        }
    }

    /// Only the game on the whole screen, or in the window again with all that is round it.
    fn fill_screen(&mut self, ctx: &egui::Context, on: bool) {
        self.view.fullscreen = on;
        self.stage.full = on.then(std::time::Instant::now);
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
    }

    pub(crate) fn play_ribbon(&mut self, ui: &mut egui::Ui, tk: &look::Tokens) {
        use crate::ribbon::{big_button, small_button, small_menu_button, text_width};
        let shows = self.stage.shows;
        App::group_box(ui, "Drive", tk, |ui| {
            let p = self.play();
            let (icon, label) = if p.paused { (Icon::Motion, "Go on") } else { (Icon::Pause, "Pause") };
            if big_button(ui, icon, &t(label), p.paused, true, &t("Stop the time, or let it go on (P)")).clicked() {
                p.paused = !p.paused;
            }
            if big_button(ui, Icon::Upright, &t("On its wheels"), false, true, &t("Put the car back on its wheels where it is, with all its parts (R). Hold R and it goes back the way it came.")).clicked() {
                // (of two the one that has to be, or both)
                let fine = |p: &Play| p.lost.is_empty() && p.car.as_ref().is_none_or(|c| c.stands());
                let all = p.players().iter().all(|p| fine(p));
                p.each(|p| {
                    if all || !fine(p) {
                        p.upright();
                    }
                });
            }
            if big_button(ui, Icon::Home, &t("To the start"), false, true, &t("Put the car back where it began (Backspace)")).clicked() {
                p.act(Act::Restart);
            }
            // (of two different cars the one that the panel shows)
            let of = if p.unlike() { shows } else { 0 };
            self.take_seat(of);
            let p = self.play();
            if big_button(ui, Icon::Flip, &t("Turn round"), p.flipped, true, &t("When the other end of the car is its front: turns the controls round")).clicked() {
                p.flip();
            }
            self.take_seat(0);
        });
        App::group_rule(ui, tk);
        let was = (self.sound.on, self.sound.volume);
        App::group_box(ui, "Motors and sound", tk, |ui| {
            ui.vertical(|ui| {
                ui.set_width(200.0);
                (ui.spacing_mut().item_spacing.y, ui.spacing_mut().interact_size.y) = (3.0, 20.0);
                ui.spacing_mut().slider_width = 84.0;
                // (both sliders begin at the same place)
                let small = |s: &str| egui::RichText::new(t(s)).size(12.0);
                let wide = text_width(ui, &t("Sound"), 12.0) + ui.spacing().icon_width + ui.spacing().icon_spacing;
                let wide = wide.max(text_width(ui, &t("Power"), 12.0)) + 4.0;
                let row = |ui: &mut egui::Ui, first: &mut dyn FnMut(&mut egui::Ui), then: &mut dyn FnMut(&mut egui::Ui)| {
                    ui.horizontal(|ui| {
                        let from = ui.cursor().left();
                        first(ui);
                        ui.add_space((from + wide - ui.cursor().left()).max(0.0));
                        then(ui);
                    });
                };
                let p = self.play();
                row(ui, &mut |ui| drop(ui.label(small("Power").color(tk.text))), &mut |ui| {
                    ui.add(egui::Slider::new(&mut p.power, POWER).step_by(0.1).fixed_decimals(1).suffix("x"))
                        .on_hover_text(t("1x: as fast and strong as the real motors. More makes them stronger and faster."));
                });
                let s = &mut self.sound;
                let (mut on, mut volume) = (s.on, s.volume);
                row(ui, &mut |ui| drop(ui.checkbox(&mut on, small("Sound")).on_hover_text(t("Motors, tyres, bricks that crash and the clock of a track (M)"))), &mut |ui| {
                    ui.add_enabled(was.0, egui::Slider::new(&mut volume, 0.0..=100.0).step_by(5.0).show_value(false)).on_hover_text(t("Volume"));
                });
                (s.on, s.volume) = (on, volume);
                let p = self.play();
                let mut real = p.drive.real;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.checkbox(&mut p.brittle, small("Parts can break off"))
                        .on_hover_text(t("In a hard crash, parts that are not held well fall off. R puts the car together again. Your model stays as it is."));
                    ui.checkbox(&mut real, small("Realistic")).on_hover_text(t(crate::motion::REALISTIC));
                });
                p.make_real(real);
            });
        });
        self.stage.louder |= was != (self.sound.on, self.sound.volume);
        // (once the mouse lets go of the slider)
        if self.stage.louder && !ui.input(|i| i.pointer.any_down()) {
            self.stage.louder = false;
            self.sound.save();
        }
        App::group_rule(ui, tk);
        self.floor_ribbon(ui, tk);
        App::group_rule(ui, tk);
        let (mut render, mut two, mut full) = (false, None, false);
        let open = self.path.clone();
        let shows = self.photo.ui.open;
        App::group_box(ui, "Camera", tk, |ui| {
            render = big_button(ui, Icon::Render, &t("Render"), shows, true, &t("A photo-real picture of the car as it stands now, with all that is around it")).clicked();
            let p = self.play();
            let ring = |ui: &egui::Ui, r: &egui::Response| ui.painter().rect_stroke(r.rect.shrink(1.0), 5.0, Stroke::new(1.0, tk.accent), egui::StrokeKind::Inside);
            for three in Eye::ALL.chunks(3) {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let last = three.len() < 3;
                    let more: &[&str] = if last { &["Two players", "Full screen"] } else { &[] };
                    let w = three.iter().map(|e| e.1).chain(more.iter().copied()).map(|e| text_width(ui, &t(e), 12.0)).fold(80.0, f32::max) + if last { 32.0 } else { 18.0 };
                    for &(eye, name) in three {
                        let can = eye != Eye::Driver || p.face().is_some();
                        let tip = if can { "C: the next one. Right-drag turns it, the wheel zooms." } else { "Put a minifig on the car, and you can drive with its eyes." };
                        let r = small_button(ui, &t(name), w, can, &t(tip));
                        if p.eye == eye {
                            ring(ui, &r);
                        }
                        if r.clicked() {
                            p.each(|p| {
                                p.eye = eye;
                                p.settle();
                            });
                        }
                    }
                    if last {
                        let tip = t("Two people play: each has a car, half of the screen and keys or a controller of their own. The cars can be different ones.");
                        if p.car.is_none() {
                            small_button(ui, &t("Two players"), w, false, &tip);
                        } else {
                            let r = small_menu_button(ui, &t("Two players"), w, &tip);
                            if p.two() {
                                ring(ui, &r);
                            }
                            egui::Popup::menu(&r).show(|ui| two = two::choices(ui, tk, p, open.as_deref()));
                        }
                        full = small_button(ui, &t("Full screen"), w, true, &t("Only the game, on the whole screen (F11)")).clicked();
                    }
                });
            }
        });
        if let Some(c) = two {
            self.choose_second(c);
        }
        if full {
            self.fill_screen(&ui.ctx().clone(), true);
        }
        if render {
            self.open_render_window();
        }
    }

    pub(crate) fn play_bar(&mut self, ui: &mut egui::Ui) {
        let tk = look::current(ui.ctx());
        let kind = self.pad_kind(0);
        let p = self.play();
        let (grams, lost) = (p.car.as_ref().map(|c| c.weight().0), p.lost.len());
        let two = p.two();
        let named = |i: Input| (!p.taken(i)).then(|| i.name(kind.unwrap_or(Kind::Xbox)));
        let foot = |k: usize, what: &'static str| {
            let own = p.players().into_iter().filter(|p| p.slots().contains(&Slot::Car(k)));
            let keys = own.filter_map(|p| p.by(Slot::Car(k)).iter().find(|i| !i.pad()).map(|i| i.name(Kind::Xbox))).collect::<Vec<_>>().join(" / ");
            (!keys.is_empty()).then_some((keys, what))
        };
        let feet: Vec<(String, &str)> = [foot(4, "brake"), foot(5, "clutch")].into_iter().flatten().collect();
        // On a controller too, when there is one.
        let petrol = p.car.as_ref().is_some_and(|c| c.engine().is_some());
        let keys = |with_pad: bool| -> Vec<(String, &str)> {
            let acts = ACTS.iter().filter(|a| a.0 != Act::Start || petrol).filter_map(|(a, key, pad, what)| {
                if two {
                    // (those of both players)
                    let both = (0..2).filter_map(|w| act_key(*a, *key, w)).filter_map(|k| named(Input::Key(k)));
                    return Some((both.collect::<Vec<_>>().join(" / "), *what)).filter(|a| !a.0.is_empty());
                }
                let on = kind.filter(|k| with_pad && Input::Pad(*pad).on(*k)).and_then(|_| named(Input::Pad(*pad)));
                Some(([named(Input::Key(*key)), on].into_iter().flatten().collect::<Vec<_>>().join(" / "), *what)).filter(|a| !a.0.is_empty())
            });
            feet.clone().into_iter().chain(acts).chain([("Esc".to_string(), "back to Build")]).collect()
        };
        // Those of the controller only where there is room for them.
        let wide = |ui: &egui::Ui, k: &[(String, &str)]| -> f32 { k.iter().map(|(k, what)| crate::ribbon::text_width(ui, k, 14.0) + crate::ribbon::text_width(ui, &t(what), 14.0) + 26.0).sum() };
        let keys = [keys(true), keys(false)].into_iter().find(|k| wide(ui, k) < ui.available_width() - 20.0).unwrap_or(keys(false));
        egui::Panel::bottom("play-bar")
            .frame(egui::Frame::NONE.fill(tk.toolbar).stroke(Stroke::new(1.0, tk.border)).inner_margin(egui::Margin::symmetric(10, 6)))
            .show_separator_line(false)
            .show(ui, |ui| {
                self.hud.status_bar = true;
                ui.horizontal(|ui| {
                    for (k, what) in keys {
                        ui.label(egui::RichText::new(&k).strong().color(tk.text));
                        ui.label(egui::RichText::new(t(what)).color(tk.text_dim));
                        ui.add_space(6.0);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut text = {
                            let n = self.instances.len().saturating_sub(lost);
                            format!("{n} {}", t(if n == 1 { "part" } else { "parts" }))
                        };
                        if let Some(g) = grams {
                            text += &format!(", {g:.0}{}", t(" g"));
                        }
                        if crate::ribbon::text_width(ui, &text, 14.0) + 12.0 < ui.available_width() {
                            ui.label(egui::RichText::new(text).color(tk.text_dim));
                        }
                    });
                });
            });
    }

    /// The cars on the endless floor, each player's view of them.
    pub(crate) fn play_view(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        let all = ui.available_rect_before_wrap();
        self.view_rect = all;
        self.hud.viewport = true;
        self.take_seat(0);
        let ctx = ui.ctx().clone();
        let two = self.play().two();
        let halves = views(all, two);
        let resps: Vec<egui::Response> = halves.iter().map(|r| ui.allocate_rect(*r, Sense::click_and_drag())).collect();
        // (while a picture is made of this moment, nothing is pressed and nothing moves)
        let poses = self.play_poses();
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        if resps.iter().any(|r| r.clicked() || r.drag_started()) {
            // (a number typed above no longer takes the keys)
            ctx.memory_mut(|m| m.focused().into_iter().for_each(|f| m.surrender_focus(f)));
        }
        // Whose view the mouse is in: as long as it holds something, the one where it took that.
        let place = ctx.input(|i| if i.pointer.any_down() { i.pointer.press_origin() } else { i.pointer.latest_pos() });
        if let Some(k) = place.and_then(|m| halves.iter().position(|h| h.contains(m))) {
            self.stage.hand = k;
        }
        self.stage.hand = self.stage.hand.min(halves.len() - 1);
        let kinds: Vec<Option<Kind>> = (0..halves.len()).map(|k| self.pad_kind(k)).collect();
        let mut wishes = [Wish::default(), Wish::default()];
        let (mut back, mut turns) = (vec![], vec![]);
        for (k, r) in resps.iter().enumerate() {
            self.take_seat(k);
            let (wish, b, t) = self.play_input(&ctx, r, poses, dt, kinds[k]);
            wishes[k] = wish;
            back.push(b);
            turns.push(t);
        }
        self.take_seat(0);
        let still = back.iter().all(|b| *b);
        let goes = !self.play().paused && !poses && !still && self.drive_both(dt as f64, [&wishes[0], &wishes[1]]);
        let goes = goes || back.contains(&true);
        // What was to be heard of both, and felt by each.
        let still = still || poses || self.play().paused;
        let (mut heard, mut ring): (Option<crate::motion::heard::Heard>, _) = (None, None);
        for k in 0..halves.len() {
            self.take_seat(k);
            let p = self.play();
            if ring.is_none() {
                ring = p.race.ring.take();
            }
            let Some(h) = p.heard.take() else { continue };
            if !still {
                self.pads.iter_mut().for_each(|p| p.shake(two.then_some(k), rumble::felt(h.blow)));
            }
            match &mut heard {
                Some(all) => all.beside(h),
                None => heard = Some(h),
            }
        }
        self.take_seat(0);
        match heard {
            _ if still => self.sound.hush(),
            Some(h) => self.sound.play(&h, ring),
            None => {}
        }
        let made = self.play().made_all();
        if let Some(rs) = frame.wgpu_render_state().filter(|_| self.stage.made != made) {
            let meshes = self.play_meshes();
            self.stage.gpu.get_or_insert_with(|| Gpu::new(rs)).set_pieces(&meshes);
            self.stage.made = made;
        }
        for (k, r) in halves.iter().enumerate() {
            self.take_seat(k);
            self.play_half(ui, frame, *r, kinds[k], goes || turns[k], dt);
        }
        self.take_seat(0);
        if let Some(rs) = frame.wgpu_render_state().filter(|_| !two) {
            self.stage.gpu.iter_mut().for_each(|g| g.only_one(rs));
        }
        if self.view.fullscreen {
            // How to get out of it, for a while, and no mouse in the way.
            let since = self.stage.full.get_or_insert_with(std::time::Instant::now).elapsed().as_secs_f32();
            if since < 6.0 {
                note(&ui.painter_at(all), &look::current(&ctx), t("Esc or F11: leave the full screen."), Pos2::new(all.center().x, if two { all.top() + 34.0 } else { all.bottom() - 34.0 }), all.width() - 60.0);
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
            if ctx.input(|i| i.pointer.time_since_last_movement() > 2.5 && !i.pointer.any_down()) && resps.iter().any(|r| r.hovered()) {
                ctx.set_cursor_icon(egui::CursorIcon::None);
            }
        }
        // (not while something is still being dragged)
        if !ctx.input(|i| i.pointer.any_down()) {
            self.keep_controls();
        }
    }

    /// What this player presses, turns and holds. What they want of the car, whether it goes back in time, and whether
    /// the camera is turned by a stick.
    fn play_input(&mut self, ctx: &egui::Context, resp: &egui::Response, poses: bool, dt: f32, kind: Option<Kind>) -> (Wish, bool, bool) {
        let (rect, over, who) = (resp.rect, resp.contains_pointer(), self.play().who);
        let mut now = if poses { Now::default() } else { self.play_pressed(ctx, who, rect, over) };
        self.play_asks(ctx, &now, kind.unwrap_or(Kind::Xbox));
        let scroll = if resp.hovered() { ctx.input(|i| i.smooth_scroll_delta.y) } else { 0.0 };
        let p = self.play();
        if p.players().iter().any(|p| p.asks.is_some()) {
            now = Now::default();
        }
        // The key just chosen drives only once it is pressed again.
        if let Some(q) = p.quiet {
            if now.of(&[q]) > 0.1 { drop(now.0.remove(&q)) } else { p.quiet = None }
        }
        let holds = self.stage.hand == who && self.hold_things(ctx, rect, over, &mut now);
        let scroll = if holds { 0.0 } else { scroll };
        let p = self.play();
        let free = |p: &Play, m: Mouse| !p.uses(Input::Mouse(m));
        let turns = resp.dragged_by(egui::PointerButton::Secondary) && free(p, Mouse::Right) || resp.dragged_by(egui::PointerButton::Middle) && free(p, Mouse::Middle);
        if turns {
            p.turn += resp.drag_delta() * crate::ORBIT_RAD_PER_PX;
            p.front = false;
        }
        // A controller's other stick turns the camera too, and some of its buttons are for the car.
        let look = |p: &Play, s: Stick| [true, false].map(|way| Input::Pad(PadIn::Stick(s, way))).map(|i| if p.uses(i) { 0.0 } else { now.of(&[i]) as f32 });
        let ([right, left], [up, down]) = (look(p, Stick::RightX), look(p, Stick::RightY));
        let stick = Vec2::new(right - left, down - up) * dt * 2.5;
        p.turn += stick;
        p.front &= stick == Vec2::ZERO;
        p.turn.y = p.turn.y.clamp(-1.5, 1.5);
        let held = ACTS.iter().filter(|a| a.0 == Act::Upright).flat_map(|a| [act_key(a.0, a.1, who).map(Input::Key), Some(Input::Pad(a.2))]).flatten().any(|i| now.of(&[i]) > 0.6 && !p.taken(i));
        for (a, _, pad, _) in ACTS.into_iter().filter(|a| a.0 != Act::Upright) {
            let i = [Input::Pad(pad)];
            if now.of(&i) > 0.6 && p.before.of(&i) <= 0.6 && !p.uses(i[0]) {
                p.act(a);
            }
        }
        let wheel = free(p, Mouse::WheelUp) && free(p, Mouse::WheelDown);
        let nearer = 1.0 - if wheel { scroll } else { 0.0 } * crate::ZOOM_PER_SCROLL;
        if p.drives_itself() {
            // (it turns its head only so far)
            p.sight = (p.sight * nearer).clamp(*SIGHTS.start(), *SIGHTS.end());
            p.turn = p.turn.clamp(Vec2::new(-2.6, -1.3), Vec2::new(2.6, 1.3));
        } else {
            p.dist = (p.dist * nearer).clamp(60.0, if p.ground.turf.is_some() { 60_000.0 } else { 12_000.0 });
        }
        let wish = p.wish(&now);
        p.before = now;
        let back = p.hold_back(held, dt as f64);
        (wish, back, stick != Vec2::ZERO)
    }

    /// One player's view, with all that is written on it.
    fn play_half(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame, rect: Rect, kind: Option<Kind>, goes: bool, dt: f32) {
        let ctx = ui.ctx().clone();
        let (tk, dark, poses) = (look::current(&ctx), self.dark, self.play_poses());
        let p = self.play();
        let (yaw, high) = (p.yaw, p.at.y);
        let mut cam = p.look(dt);
        if goes || (p.yaw - yaw).abs() > 1e-4 || (p.at.y - high).abs() > 0.01 {
            ctx.request_repaint();
        }
        if p.ground.says.is_some() || p.fell.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        let aspect = rect.width() / rect.height().max(1.0);
        let p = self.play();
        let (at, floor) = p.scene(&mut cam, aspect, dark);
        p.shown = Some(floor);
        if let Some(rs) = frame.wgpu_render_state() {
            let ppp = ctx.pixels_per_point();
            let size = [(rect.width() * ppp).round() as u32, (rect.height() * ppp).round() as u32];
            let mut gpu = self.stage.gpu.take().unwrap_or_else(|| Gpu::new(rs));
            let p = self.play();
            gpu.mark(&rs.device, &rs.queue, p.lots(), p.base().as_vec3());
            let second = p.who == 1;
            if second {
                gpu.other_view();
            }
            let id = gpu.render_driven(rs, size, &at, &floor);
            if second {
                gpu.other_view();
            }
            self.stage.gpu = Some(gpu);
            ui.painter().image(id, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        let painter = ui.painter_at(rect);
        let p = self.play();
        let Some(car) = &p.car else {
            painter.text(rect.center(), Align2::CENTER_CENTER, t("There is nothing to drive yet. Build a car or open one."), FontId::proportional(18.0), tk.text);
            return;
        };
        let seen = |at: DVec3| {
            let q = floor.view.project_point3((at - p.base()).as_vec3());
            Pos2::new(rect.left() + (q.x + 1.0) / 2.0 * rect.width(), rect.top() + (1.0 - q.y) / 2.0 * rect.height())
        };
        // (what is behind the eye can't be drawn)
        let before = |at: DVec3| (floor.view * (at - p.base()).as_vec3().extend(1.0)).w > 1.0;
        let drives = car.speed().abs() > 0.03;
        if let Some(o) = p.ground.picked.filter(|_| !drives || p.ground.held.is_some()) {
            let ends = p.outline(o);
            // (along the ground, up and down)
            let side = |k: usize| (0..12).map(move |j| (k, j as f64 / 12.0));
            let round: Vec<DVec3> = (0..ends.len()).flat_map(side).map(|(k, t)| ends[k].lerp(ends[(k + 1) % ends.len()], t)).map(|at| at - DVec3::Y * p.ground.high(at)).collect();
            if round.iter().all(|at| before(*at)) {
                let round: Vec<Pos2> = round.into_iter().map(seen).collect();
                painter.add(egui::Shape::closed_line(round.clone(), Stroke::new(5.0, Color32::from_black_alpha(110))));
                painter.add(egui::Shape::closed_line(round, Stroke::new(2.5, tk.accent)));
            }
        }
        if p.show_middle && !p.drives_itself() {
            draw_middle(&painter, seen(car.weight().1), 9.0);
        }
        if let Some(c) = &p.ground.course {
            if p.race.missed {
                let [a, b] = c.gate(p.race.next);
                let line: Vec<DVec3> = (0..=40).map(|k| a.lerp(b, k as f64 / 40.0)).map(|at| at - DVec3::Y * p.ground.high(at)).collect();
                for part in line.windows(2).filter(|w| w.iter().all(|g| before(*g))) {
                    let part = [seen(part[0]), seen(part[1])];
                    painter.line_segment(part, Stroke::new(7.0, Color32::from_black_alpha(110)));
                    painter.line_segment(part, Stroke::new(4.0, tk.accent));
                }
            }
            let best = p.ground.under().and_then(|i| i.best(p.power));
            let two = p.two();
            let dot = |p: &Play| p.car.as_ref().map(|c| (c.weight().1, if two { PLAYERS[p.who] } else { Color32::from_rgb(255, 196, 0) }));
            // (the own one on top)
            let cars: Vec<_> = p.mate.as_deref().into_iter().chain([&*p]).filter_map(dot).collect();
            track::draw(&painter, rect, &tk, c, &p.race, best, p.power, &cars);
        }
        // Which motor it is that the panel speaks of.
        if let Some(c) = p.pointed.and_then(|k| p.controls.get(k)).filter(|c| before(car.now_at(c.part, c.place))) {
            let at = seen(car.now_at(c.part, c.place));
            painter.circle_stroke(at, 17.0, Stroke::new(5.0, Color32::from_black_alpha(150)));
            painter.circle_stroke(at, 17.0, Stroke::new(2.5, tk.accent));
            let g = painter.layout_no_wrap(c.name.clone(), FontId::proportional(13.0), tk.text);
            let r = Rect::from_min_size(at + Vec2::new(24.0, -g.size().y / 2.0), g.size());
            painter.rect_filled(r.expand2(Vec2::new(8.0, 4.0)), 6.0, tk.panel.gamma_multiply(0.94));
            painter.galley(r.min, g, tk.text);
        }
        // (and how it runs)
        if let Some((c, k)) = p.pointed.and_then(|k| Some((p.controls.get(k)?, k))).filter(|c| before(car.now_at(c.0.part, c.0.place))) {
            let text = crate::point::running(&car.works(k)).map(|x| x.1).join("   ");
            let g = painter.layout_no_wrap(text, FontId::proportional(12.5), tk.text);
            let r = Rect::from_min_size(seen(car.now_at(c.part, c.place)) + Vec2::new(24.0, 17.0), g.size());
            painter.rect_filled(r.expand2(Vec2::new(8.0, 4.0)), 6.0, tk.panel.gamma_multiply(0.94));
            painter.galley(r.min, g, tk.text);
        }
        // How fast it goes.
        let v = car.speed().abs();
        let big = painter.layout_no_wrap(format!("{v:.2}"), FontId::proportional(36.0), tk.text);
        let small = painter.layout_no_wrap(format!("{}\n{:.1} {}", t("m/s"), v * 3.6, t("km/h")), FontId::proportional(13.0), tk.text);
        // (as wide for any speed)
        let aside = if p.two() { 50.0 } else { 0.0 };
        let r = Rect::from_min_size(rect.left_bottom() + Vec2::new(14.0 + aside, -66.0), Vec2::new(112.0 + small.size().x, 52.0));
        painter.rect_filled(r, 10.0, tk.panel.gamma_multiply(0.94));
        painter.galley(Pos2::new(r.left() + 92.0 - big.size().x, r.center().y - big.size().y / 2.0), big, tk.text);
        painter.galley(Pos2::new(r.left() + 100.0, r.center().y - small.size().y / 2.0), small, tk.text);
        // And its engine.
        if let Some(e) = car.engine() {
            use crate::motion::engine::{Gear, State};
            let gear = match e.named() {
                Gear::Ahead => "F",
                Gear::Back => "R",
                Gear::Neutral => "N",
            };
            let does = match e.state {
                State::Off => t("engine off").to_string(),
                State::Cranks(_) => t("starting").to_string(),
                State::Runs if e.pressed > 0.5 => t("clutch").to_string(),
                State::Runs => e.gears.map_or(String::new(), |_| format!("{} {gear}", t("gear"))),
            };
            let big = painter.layout_no_wrap(format!("{:.0}", (e.rpm / 100.0).round() * 100.0), FontId::proportional(28.0), tk.text);
            let small = painter.layout_no_wrap(format!("{}\n{does}", t("rpm")), FontId::proportional(13.0), tk.text);
            let r = Rect::from_min_size(Pos2::new(r.right() + 8.0, r.top()), Vec2::new(98.0 + small.size().x, 52.0));
            painter.rect_filled(r, 10.0, tk.panel.gamma_multiply(0.94));
            painter.galley(Pos2::new(r.left() + 80.0 - big.size().x, r.center().y - big.size().y / 2.0), big, tk.text);
            painter.galley(Pos2::new(r.left() + 88.0, r.center().y - small.size().y / 2.0), small, tk.text);
        }
        if p.two() {
            sign(&painter, Pos2::new(rect.left() + 38.0, r.center().y), p.who, 20.0);
            // Whose car the other one is.
            if let Some(c) = p.mate.as_ref().and_then(|m| m.car.as_ref()) {
                let at = c.weight().1 - DVec3::Y * (c.size() + 24.0);
                if before(at) {
                    sign(&painter, seen(at), 1 - p.who, 12.0);
                }
            }
        }
        let say = if p.asks.is_some() {
            Some(t("Press a key, click here with a mouse button, or press something on the controller. Esc: leave it as it is. Delete: none.").to_string())
        } else if poses {
            Some(t("The time stands still while the Render window is open.").to_string())
        } else if let Some(left) = p.trail.left() {
            Some(match left {
                0.0 => t("There is no way farther back. Let go to drive on from here.").to_string(),
                _ => format!("{} {:.0} {}", t("Back in time:"), left.ceil(), t("s left. Let go to drive on from there.")),
            })
        } else if p.paused {
            Some(t("Paused. Press P to go on.").to_string())
        } else if let Some((s, _)) = p.ground.says.as_ref().filter(|s| s.1.elapsed().as_secs_f32() < 6.0) {
            Some(s.clone())
        } else if p.ground.held.is_some() {
            Some(t("Drag it where you want it. The wheel turns it.").to_string())
        } else if p.fell.is_some_and(|f| f.elapsed().as_secs_f32() < 6.0) {
            Some(format!("{} {}. {}", t("Parts that fell off:"), p.lost.len(), t("Press R to put the car together again, or hold it to go back.")))
        } else if !car.stands() {
            Some(t("Press R to put it back on its wheels, or hold it to go back.").to_string())
        } else if let Some(s) = p.race.says() {
            Some(match s {
                track::Say::Lap(x, best) => format!("{} {}{}", t("Lap:"), track::clock(x), if best { format!(". {}", t("Your best time!")) } else { String::new() }),
                track::Say::Again(x) => format!("{} {}. {}", t("Lap:"), track::clock(x), t("You went back in time, so it can't be your best.")),
                track::Say::Missed => t("That lap doesn't count: a checkpoint was missed. A new lap begins.").to_string(),
                track::Say::Wrong => t("This is the wrong way round.").to_string(),
            })
        } else if p.race.missed {
            Some(t("You missed a checkpoint. Go back through the blue line.").to_string())
        } else if !p.drives {
            Some(t("It can't drive yet: see on the right what is missing.").to_string())
        } else if p.powerless() {
            Some(t("Its motors have no power: see on the right why.").to_string())
        } else if p.out_of_gear() && (!p.driven || p.pedal != 0.0 && car.speed().abs() < 0.05) {
            Some(p.gear_note(kind))
        } else if !p.driven {
            Some(p.how_to_drive(kind))
        } else {
            None
        };
        if let Some(s) = say {
            note(&painter, &tk, &s, Pos2::new(rect.center().x, rect.top() + 34.0), rect.width() - 60.0);
        }
        self.play_tells(ui, rect);
    }

    /// What the tyre or the motor under the mouse does right now, in a card beside it.
    fn play_tells(&mut self, ui: &egui::Ui, view: Rect) {
        let ctx = ui.ctx();
        let (at, since, down) = ctx.input(|i| (i.pointer.hover_pos(), i.pointer.time_since_last_movement(), i.pointer.any_down()));
        let Some(at) = at.filter(|_| !down && ui.rect_contains_pointer(view)) else { return };
        let hidden = self.view.fullscreen && since > 2.5;
        let p = self.play();
        // (nor while the mouse steers)
        let steers = [Mouse::ToLeft, Mouse::ToRight, Mouse::ToTop, Mouse::ToBottom].iter().any(|m| p.uses(Input::Mouse(*m)));
        let Some(shown) = p.shown.filter(|_| !hidden && !steers && p.asks.is_none() && p.ground.held.is_none()) else { return };
        // Ten times a second is enough for the numbers to be read.
        let fresh = |t: &(std::time::Instant, Pos2, Option<crate::point::Card>)| t.0.elapsed().as_secs_f32() < 0.1 && t.1.distance(at) < 1.0;
        if !self.stage.tells.as_ref().is_some_and(fresh) {
            let base = self.play().base();
            let ndc = Vec3::new((at.x - view.left()) / view.width() * 2.0 - 1.0, 1.0 - (at.y - view.top()) / view.height() * 2.0, 0.5);
            let far = shown.view.inverse().project_point3(ndc);
            let card = self.told_in_play(shown.eye.as_dvec3() + base, (far - shown.eye).normalize().as_dvec3());
            self.stage.tells = Some((std::time::Instant::now(), at, card));
        }
        if let Some((_, _, Some(card))) = &self.stage.tells {
            card.beside_mouse(ctx, ui.layer_id());
        }
    }
}

/// A few words on a panel of their own, in the middle of `at`.
fn note(p: &egui::Painter, tk: &look::Tokens, s: &str, at: Pos2, wide: f32) {
    let g = p.layout(s.to_string(), FontId::proportional(15.0), tk.text, wide);
    let r = Rect::from_center_size(at, g.size() + Vec2::new(28.0, 14.0));
    p.rect_filled(r, 10.0, tk.panel.gamma_multiply(0.94));
    p.galley(r.center() - g.size() / 2.0, g, tk.text);
}

/// The number of a player in their colour.
fn sign(p: &egui::Painter, at: Pos2, who: usize, r: f32) {
    p.circle_filled(at, r + 2.0, Color32::from_black_alpha(150));
    p.circle_filled(at, r, PLAYERS[who]);
    p.text(at, Align2::CENTER_CENTER, format!("{}", who + 1), FontId::proportional(r * 1.3), Color32::WHITE);
}

/// The sign for the middle of the weight: a disc in four quarters.
fn draw_middle(p: &egui::Painter, c: Pos2, r: f32) {
    p.circle_filled(c, r + 1.5, Color32::BLACK);
    p.circle_filled(c, r, Color32::WHITE);
    for from in [0.0f32, std::f32::consts::PI] {
        let mut pts = vec![c];
        pts.extend((0..=8).map(|k| from + std::f32::consts::FRAC_PI_2 * k as f32 / 8.0).map(|a| c + Vec2::new(a.cos(), a.sin()) * r));
        p.add(egui::Shape::convex_polygon(pts, Color32::BLACK, Stroke::NONE));
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    use crate::motion::drive::tests::{model, robot};

    pub fn playing((lib, parts, weights): (crate::ldraw::Library, Vec<crate::ldraw::Instance>, crate::clutch::Weights)) -> Editor {
        let mut ed = Editor::headless();
        (ed.lib, ed.instances) = (lib, parts);
        ed.clutch_weights = Some(std::sync::Arc::new(weights));
        ed
    }

    /// Drives for that long; how far it went the way it looked, how far to the right and how far it turned (degrees).
    fn drive(p: &mut Play, w: &Wish, seconds: f64) -> [f64; 3] {
        let c = p.car.as_ref().unwrap();
        let (from, way) = (c.weight().1, c.heading());
        for _ in 0..(seconds * 60.0) as i32 {
            p.run(1.0 / 60.0, w);
        }
        let c = p.car.as_ref().unwrap();
        let (gone, now, right) = (c.weight().1 - from, c.heading(), way.cross(DVec3::NEG_Y));
        [gone.dot(way), gone.dot(right), now.dot(right).atan2(now.dot(way)).to_degrees()]
    }

    #[test]
    fn a_car_goes_where_the_keys_say() {
        let mut ed = playing(model(40));
        let p = ed.play();
        assert!(p.drives && !p.steers() && p.trouble.is_empty(), "{:?}", p.trouble);
        let go = Wish { ahead: 1.0, ..Wish::default() };
        let [ahead, side, _] = drive(p, &go, 2.0);
        assert!(ahead > 800.0 && side.abs() < 20.0, "{ahead} {side}");
        // Its other end as the front: the same key goes the other way.
        let was = p.car.as_ref().unwrap().heading();
        p.restart();
        p.flip();
        assert!(drive(p, &go, 2.0)[0] > 800.0);
        assert!(p.car.as_ref().unwrap().heading().dot(was) < -0.9);
        // Brakes stop it, and once it rests nothing is worked out any more.
        drive(p, &Wish { brake: true, ..Wish::default() }, 1.5);
        assert!(p.car.as_ref().unwrap().speed().abs() < 0.001 && !p.run(0.02, &Wish::default()));
        // More power, more speed.
        p.restart();
        p.power = 2.0;
        assert!(drive(p, &go, 2.0)[0] > 1500.0);
    }

    #[test]
    fn a_motor_on_each_side_steers_like_a_tank() {
        let mut ed = playing(robot());
        let p = ed.play();
        assert!(p.drives && p.steers(), "{:?}", p.controls.iter().map(|c| c.good).collect::<Vec<_>>());
        let [ahead, _, turned] = drive(p, &Wish { ahead: 1.0, ..Wish::default() }, 1.5);
        assert!(ahead > 400.0 && turned.abs() < 5.0, "{ahead} {turned}");
        // The way it is told, on the spot, ahead and back alike, and not like a top.
        for (right, ahead) in [(1.0, 0.0), (-1.0, 0.0), (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0)] {
            p.restart();
            let [_, _, turned] = drive(p, &Wish { right, ahead, ..Wish::default() }, 0.6);
            assert!((12.0..110.0).contains(&(turned * right)), "{right} {ahead}: {turned}");
        }
        // It stands on the floor at once, with all of its weight.
        p.restart();
        let c = p.car.as_ref().unwrap();
        assert!((c.balance().iter().sum::<f64>() - c.weight().0).abs() < 0.05 * c.weight().0, "{:?} of {}", c.balance(), c.weight().0);
    }

    fn now(what: &str) -> Now {
        let mut n = Now::default();
        for w in what.split_whitespace() {
            let (w, far) = w.split_once('=').map_or((w, 1.0), |(w, x)| (w, x.parse().unwrap()));
            n.add(Input::parse(w).unwrap(), far);
        }
        n
    }

    /// In a hall one sees the model from the front with the hall behind it, until it drives; elsewhere from behind.
    #[test]
    fn a_hall_shows_the_front() {
        let mut ed = opened();
        ed.lay_playground(&serde_json::from_str(include_str!("../assets/showroom.json")).unwrap()).unwrap();
        let p = ed.play();
        let sees = |cam: &Camera| -DVec3::new((cam.yaw as f64).sin(), 0.0, (cam.yaw as f64).cos());
        let cam = p.look(0.0);
        assert!(p.front && sees(&cam).dot(p.car.as_ref().unwrap().heading()) < -0.7 && sees(&cam).dot(DVec3::NEG_Z) > 0.9, "{}", sees(&cam));
        p.pedal = 1.0;
        (0..180).for_each(|_| _ = p.look(1.0 / 60.0));
        let cam = p.look(0.0);
        assert!(!p.front && sees(&cam).dot(p.car.as_ref().unwrap().heading()) > 0.95, "{}", sees(&cam));
        ed.lay_playground(&serde_json::from_str(include_str!("../assets/off-road.json")).unwrap()).unwrap();
        assert!(!ed.play().front && ed.play().turn == Vec2::ZERO);
    }

    /// The robot in a file, as it is opened.
    pub fn opened() -> Editor {
        let (lib, parts, weights) = robot();
        let mut ed = Editor::headless();
        ed.lib = lib;
        ed.clutch_weights = Some(std::sync::Arc::new(weights));
        parts.iter().for_each(|i| drop(ed.add_part(&i.name, i.m, 4)));
        ed
    }

    #[test]
    fn keys_and_controllers_drive_it_and_others_can_be_chosen() {
        let mut ed = opened();
        let p = ed.play();
        let go = |p: &mut Play, what: &str| {
            let w = p.wish(&now(what));
            (w.ahead, w.right, w.brake)
        };
        assert_eq!((go(p, "key:W"), go(p, "pad:l2 key:A"), go(p, "pad:lx+ key:ArrowUp"), go(p, "pad:south")), ((1.0, 0.0, false), (-1.0, -1.0, false), (1.0, 1.0, false), (0.0, 0.0, true)));
        // Another key: the old one does nothing any more, the controller stays as it was.
        p.give(Slot::Car(0), Input::Key(Key::T), Kind::Xbox);
        assert_eq!((go(p, "key:W").0, go(p, "key:T").0, go(p, "pad:r2").0, go(p, "key:S").0), (0.0, 1.0, 1.0, -1.0));
        // A stick brings its other way along.
        p.give(Slot::Car(3), Input::parse("pad:rx+").unwrap(), Kind::DualSense);
        assert_eq!((go(p, "pad:rx-").1, go(p, "pad:rx+").1, go(p, "pad:lx-").1, go(p, "key:D").1), (-1.0, 1.0, 0.0, 1.0));
        // On a controller that isn't known, what the others have stays.
        p.give(Slot::Car(0), Input::parse("pad:b5").unwrap(), Kind::Unknown);
        assert_eq!((go(p, "pad:b5").0, go(p, "pad:r2").0), (1.0, 1.0));
        p.take(Slot::Car(4), None);
        assert_eq!((go(p, "key:Space").2, go(p, "pad:south").2), (false, true));
    }

    #[test]
    fn a_stick_or_a_trigger_drives_by_degrees() {
        let mut ed = playing(robot());
        let p = ed.play();
        let kind = Kind::DualSense;
        let [go, turn] = [[Slot::Car(0), Slot::Car(1)], [Slot::Car(3), Slot::Car(2)]];
        let named = |p: &Play, pair| p.axis(pair, kind).map(|a| keys::axis_name(a, kind));
        assert_eq!((named(p, go).as_deref(), named(p, turn).as_deref()), (Some("R2, L2"), Some("Left stick → ←")));
        // Another stick for going: its keys stay, and no trigger or stick of before does it any more.
        let all = keys::axes(kind, &[]);
        p.set_axis(go, Some(all[2]), kind);
        assert_eq!((p.by(go[0]), p.by(go[1])), (&keys::list("pad:ry+,key:W,key:ArrowUp")[..], &keys::list("pad:ry-,key:S,key:ArrowDown")[..]));
        assert_eq!((p.wish(&now("pad:r2=1")).ahead, p.wish(&now("pad:ry-=0.4")).ahead, p.wish(&now("key:W=1")).ahead), (0.0, -0.4, 1.0));
        // Half as far is about half as fast.
        let far = |p: &mut Play, s: &str| {
            p.restart();
            let w = p.wish(&now(s));
            drive(p, &w, 3.0)[0]
        };
        let (half, full) = (far(p, "pad:ry+=0.5"), far(p, "pad:ry+=1"));
        assert!((0.3..0.7).contains(&(half / full)), "{half} of {full}");
        p.set_axis(go, None, kind);
        assert_eq!((named(p, go), p.by(go[0]).len()), (None, 2));
        // One trigger alone only goes ahead, and the mouse steers.
        p.set_axis(go, Some(all[5]), kind);
        p.set_axis(turn, all.last().copied(), kind);
        assert_eq!((p.wish(&now("pad:r2=0.3")).ahead, p.wish(&now("pad:l2=1")).ahead, p.wish(&now("mouse:x-=0.7")).right), (0.3, 0.0, -0.7));
    }

    #[test]
    fn a_motor_can_have_keys_of_its_own_and_the_model_keeps_them() {
        let mut ed = opened();
        let plain = ed.doc.serialize();
        ed.keep_controls();
        ed.play();
        ed.keep_controls();
        assert!(ed.doc.serialize() == plain && ed.undo.len() == ed.instances.len(), "nothing was chosen, nothing is written");
        let p = ed.play();
        let made = p.made;
        p.controls[0].own = Own { own: true, speed: 0.5, turned: true, ..Own::default() };
        p.assign();
        assert!(!p.steers() && p.goes() && p.by(Slot::Motor(0, 0)) == keys::list("key:I,pad:up"));
        p.give(Slot::Motor(0, 1), Input::Key(Key::Z), Kind::Xbox);
        p.give(Slot::Car(4), Input::Key(Key::B), Kind::Xbox);
        p.flip();
        ed.keep_controls();
        let text = String::from_utf8(ed.doc.serialize()).unwrap();
        assert!(text.contains("0 !BRICKCRAFT PLAY own one=key:I,pad:up other=key:Z,pad:down speed=0.50 turned"), "{text}");
        assert!(text.contains("0 !BRICKCRAFT DRIVE brake=key:B,pad:south turned"), "{text}");
        assert_eq!(ed.play().made, made, "the car isn't made anew for that");
        let steps = ed.undo.len();
        ed.keep_controls();
        assert_eq!(ed.undo.len(), steps, "written once");
        // Opened again, and taken back.
        let part = ed.doc.clone();
        ed.undo();
        assert!(ed.doc.serialize() == plain && !ed.play().controls[0].own.own && !ed.play().flipped);
        ed.set_doc(part, None, None, "Again".into());
        let p = ed.play();
        assert!(p.controls[0].own.own && p.flipped && p.by(Slot::Motor(0, 1)) == keys::list("key:Z,pad:down") && p.by(Slot::Car(4))[0] == Input::Key(Key::B));
        // It turns with its own key only, half as fast and the other way round.
        let w = p.wish(&now("key:W key:I"));
        let o = p.orders(&w, 0.02);
        let back = p.controls[0].back();
        assert!(w.other == [(0, 1.0)] && o[0].to == if back { 0.5 } else { -0.5 }, "{w:?} {}", o[0].to);
        // One way is ahead, also once the car was turned round.
        p.flip();
        assert!(p.controls[0].back() != back);
        // A copy of the motor has the same keys.
        let line = p.controls[0].line.unwrap();
        assert_eq!(ed.doc.part(line).unwrap().clone().play.as_deref(), Some("own one=key:I,pad:up other=key:Z,pad:down speed=0.50 turned"));
    }

    #[test]
    fn keys_stay_the_same_when_another_motor_gets_some() {
        let mut ed = opened();
        let p = ed.play();
        p.controls[1].good = Job::Other;
        p.assign();
        assert_eq!(p.by(Slot::Motor(1, 0)), keys::list("key:I,pad:up"));
        p.controls[0].own.own = true;
        p.assign();
        assert!(p.by(Slot::Motor(1, 0)) == keys::list("key:I,pad:up") && p.by(Slot::Motor(0, 0)) == keys::list("key:U,pad:r1"));
        // A key chosen for something else isn't given to a motor by itself.
        p.give(Slot::Car(4), Input::Key(Key::I), Kind::Xbox);
        assert!(!p.by(Slot::Motor(1, 0)).contains(&Input::Key(Key::I)));
    }

    #[test]
    fn a_motor_runs_on_until_its_key_is_pressed_again() {
        let mut ed = opened();
        let p = ed.play();
        p.controls[0].own = Own { own: true, let_go: LetGo::GoesOn, ..Own::default() };
        p.assign();
        let mut press = |what: &str| p.wish(&now(what)).other[0].1;
        let all = ["key:I", "key:I", "", "", "key:K", "", "key:K", "", "key:I"].map(&mut press);
        assert_eq!(all, [1.0, 1.0, 1.0, 1.0, -1.0, -1.0, 0.0, 0.0, 1.0]);
        p.restart();
        assert_eq!(p.wish(&now("key:I")).other[0].1, 0.0, "back at the start it rests, though the key is still down");
    }

    #[test]
    fn a_servo_stays_goes_back_or_goes_on_to_its_end() {
        let (lib, parts) = crate::motion::tests::arm_between_posts();
        let mut ed = Editor::headless();
        (ed.lib, ed.instances) = (lib, parts);
        let p = ed.play();
        assert!(p.controls.len() == 1 && p.controls[0].servo && p.controls[0].job() == Job::Other, "{:?}", p.controls[0].good);
        let mut hold = |p: &mut Play, what: &str, seconds: f64| {
            for _ in 0..(seconds * 60.0) as i32 {
                let w = p.wish(&now(what));
                p.run(1.0 / 60.0, &w);
            }
            p.controls[0].to.to_degrees() * if p.controls[0].back() { -1.0 } else { 1.0 }
        };
        // One way lifts the arm, whichever way that turns the servo.
        let arm = p.car.as_ref().unwrap().weight().1.y;
        hold(p, "key:I", 0.3);
        assert!(p.car.as_ref().unwrap().weight().1.y < arm - 0.5, "up is -y");
        p.restart();
        // It turns while its key is held and stays there.
        let at = hold(p, "key:I", 0.2);
        assert!((at - 17.2).abs() < 2.0 && hold(p, "", 0.5) == at, "{at}");
        // It goes to its end while the key is held, and back.
        p.restart();
        let m = p.car.as_ref().unwrap().motors()[0].clone();
        p.controls[0].own = Own { let_go: LetGo::Back, from: Some(m.built - 20.0), to: Some(m.built + 30.0), turned: p.controls[0].back(), ..Own::default() };
        let mut hold = |p: &mut Play, what: &str, seconds: f64| hold(p, what, seconds) * if p.controls[0].back() { -1.0 } else { 1.0 };
        assert!((hold(p, "key:I", 0.5) - 30.0).abs() < 0.01 && hold(p, "", 0.5).abs() < 0.01 && (hold(p, "key:K", 0.5) + 20.0).abs() < 0.01);
        // Half a trigger, half the way.
        let mut half = Now::default();
        half.add(Input::parse("pad:up").unwrap(), 0.5);
        for _ in 0..60 {
            let w = p.wish(&half);
            p.run(1.0 / 60.0, &w);
        }
        assert!((p.controls[0].to.to_degrees() - 15.0).abs() < 0.01);
        // On a stick it stands where that does, without being told to.
        p.restart();
        p.controls[0].own.let_go = LetGo::Stays;
        p.set_axis([Slot::Motor(0, 0), Slot::Motor(0, 1)], Some(keys::axes(Kind::Xbox, &[])[2]), Kind::Xbox);
        assert_eq!(p.controls[0].own.let_go, LetGo::Back);
        assert!((hold(p, "pad:ry+=0.5", 0.6) - 15.0).abs() < 0.01 && (hold(p, "pad:ry-=0.25", 0.6) + 5.0).abs() < 0.01 && (hold(p, "key:I", 0.6) - 30.0).abs() < 0.01 && hold(p, "", 0.6).abs() < 0.01);
        // A key for an angle: one press, and it goes there and stays, until another key tells it something else.
        p.restart();
        p.controls[0].own.let_go = LetGo::Back;
        let turned = if p.controls[0].back() { -1.0 } else { 1.0 };
        p.controls[0].own.spots = vec![keys::Spot { at: m.built + 25.0, by: keys::list("key:1"), second: vec![] }, keys::Spot { at: m.built - 12.0, by: vec![], second: vec![] }];
        p.give(Slot::Spot(0, 1), Input::Key(Key::Num2), Kind::Xbox);
        assert_eq!(p.slots(), [Slot::Motor(0, 0), Slot::Motor(0, 1), Slot::Spot(0, 0), Slot::Spot(0, 1)]);
        assert!((hold(p, "key:1", 0.1), hold(p, "", 0.6)).1 * turned - 25.0 < 0.01 && (p.controls[0].to.to_degrees() - 25.0).abs() < 0.01);
        assert!((p.car.as_ref().unwrap().motors()[0].angle.to_degrees() - 25.0).abs() < 1.5, "the servo is there");
        hold(p, "key:2", 0.1);
        hold(p, "", 0.6);
        assert!((p.controls[0].to.to_degrees() + 12.0).abs() < 0.01);
        assert!(hold(p, "key:I", 0.6).abs() > 29.0 && hold(p, "", 0.6).abs() < 0.01, "its other keys do what they did");
        p.controls[0].own.spots.clear();
        // With one press it goes all the way, with the next one back.
        p.restart();
        p.controls[0].own.let_go = LetGo::GoesOn;
        assert!((hold(p, "key:I", 0.1), hold(p, "", 0.6)).1 > 29.9 && (hold(p, "key:I", 0.1), hold(p, "", 0.6)).1.abs() < 0.01);
    }

    #[test]
    fn it_says_what_is_missing() {
        let mut m = model(40);
        // Without its motor.
        m.1.remove(1);
        let mut ed = playing(m);
        assert!(!ed.play().drives && ed.play().trouble[0].contains("no motor"), "{:?}", ed.play().trouble);
        // A wheel beside its axle, and a part that stands somewhere else.
        let mut m = model(40);
        m.1[3].m.w_axis.y += 6.0;
        let mut far = m.1[0].clone();
        far.m.w_axis.x += 900.0;
        m.1.push(far);
        let mut ed = playing(m);
        let p = ed.play();
        assert!(p.trouble.iter().any(|s| s.contains("not on an axle: 1.")) && p.ground.apart.len() == 1, "{:?}", p.trouble);
        // None on an axle: whatever the motor does, it doesn't drive.
        let mut m = model(40);
        m.1.iter_mut().filter(|i| i.name.starts_with("wheel")).for_each(|i| i.m.w_axis.y += 6.0);
        let mut ed = playing(m);
        assert!(!ed.play().drives && ed.play().trouble.iter().any(|s| s.contains("axle: 4")), "{:?}", ed.play().trouble);
        // Nothing at all.
        ed.instances.clear();
        ed.edits += 1;
        assert!(ed.play().car.is_none() && ed.play().trouble.len() == 1);
    }

    #[test]
    fn one_can_drive_with_the_eyes_of_a_minifig() {
        let mut ed = opened();
        assert!(ed.play().face().is_none() && ed.play().see("minifig", None).is_none());
        ed.play().act(Act::Eye);
        ed.play().act(Act::Eye);
        ed.play().act(Act::Eye);
        assert_eq!(ed.play().eye, Eye::Behind, "nobody is there to see with");
        // A head and its hat on the box, held by its stud; it looks along its -z, the car goes along x.
        let block = |a: [i32; 3], b: [i32; 3]| {
            let p = |k: usize| format!("{} {} {}", [a[0], b[0]][k & 1], [a[1], b[1]][k >> 1 & 1], [a[2], b[2]][k >> 2]);
            [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]].map(|f| format!("4 16 {}\n", f.map(p).join(" "))).concat()
        };
        let head = format!("0 Minifig Head Test\n{}0 !BC_CONN AntiStud 0 21 0 0 1 0\n0 !BC_CONN Stud 0 0 0 0 -1 0\n", block([-10, 0, -10], [10, 21, 10]));
        let hat = format!("0 Minifig Hat Test\n{}0 !BC_CONN AntiStud 0 0 0 0 1 0\n", block([-12, -10, -12], [12, 4, 12]));
        ed.lib.custom.insert("head.dat".into(), head.into_bytes());
        ed.lib.custom.insert("hat.dat".into(), hat.into_bytes());
        let ahead = ed.play().car.as_ref().unwrap().ahead;
        let m = |y: f32| glam::Mat4::from_translation(Vec3::new(0.0, y, 0.0)) * glam::Mat4::from_rotation_y((-ahead.x).atan2(-ahead.z) as f32);
        ed.add_part("head.dat", m(-61.0), 14);
        ed.add_part("hat.dat", m(-61.0), 0);
        let n = ed.instances.len();
        let p = ed.play();
        let f = p.face().expect("it sits in the car").clone();
        assert!(f.head == n - 2 && f.worn == [n - 2, n - 1] && f.looks.dot(ahead) > 0.99, "{f:?}");
        assert!(p.see("minifig", None).is_some());
        p.settle();
        let mut cam = p.look(0.0);
        let (own, floor) = p.scene(&mut cam, 1.5, true);
        let c = p.car.as_ref().unwrap();
        let eye = c.now_at(f.head, f.eyes);
        assert!((floor.eye.as_dvec3() + p.base()).distance(eye) < 0.1);
        let sees = |floor: &Floor, at: DVec3| floor.view * (at - p.base()).as_vec3().extend(1.0);
        let far = sees(&floor, eye + c.heading() * 500.0);
        assert!(far.w > 400.0 && far.x.abs() < 5.0 && far.y.abs() < 5.0, "straight ahead of it is the middle: {far}");
        // What is higher is higher in the picture, and what is to the right is on the right.
        let right = c.heading().cross(DVec3::NEG_Y);
        let q = sees(&floor, eye + c.heading() * 500.0 + right * 100.0 - DVec3::Y * 100.0);
        assert!(q.x > 50.0 && q.y > 50.0, "{q}");
        // Its own head and hat aren't in its picture, but in every other.
        let count = c.pieces(&f.worn).len();
        let has = |own: &[(usize, glam::Mat4)]| own.iter().any(|x| x.0 == count - 1);
        assert!(!has(&own));
        p.eye = Eye::Behind;
        assert!(has(&p.scene(&mut cam, 1.5, true).0) && c.pieces(&f.worn).last().unwrap().len() == 2);
        // The stick to the right and down: it looks to the right and down.
        p.eye = Eye::Driver;
        p.turn = Vec2::new(0.3, 0.2);
        let [_, way, up] = p.sees().unwrap();
        assert!(way.dot(right) > 0.2 && way.y > 0.15 && up.dot(way).abs() < 1e-6 && up.y < -0.9, "{way} {up}");
    }

    #[test]
    fn the_camera_follows_behind() {
        let mut ed = playing(model(40));
        let p = ed.play();
        drive(p, &Wish { ahead: 1.0, ..Wish::default() }, 2.0);
        for _ in 0..200 {
            p.look(0.02);
        }
        let mut cam = p.look(0.02);
        let (_, floor) = p.scene(&mut cam, 1.5, true);
        let c = p.car.as_ref().unwrap();
        // It looks the way the car goes, and has it in the middle of the picture.
        assert!(-cam.dir().dot(c.heading().as_vec3()) > 0.8);
        let q = floor.view.project_point3((c.weight().1 - p.base()).as_vec3());
        assert!(q.x.abs() < 0.05 && q.y.abs() < 0.2, "{q}");
    }
}
