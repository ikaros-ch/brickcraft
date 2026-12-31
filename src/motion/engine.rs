//! Petrol engines. How fast one turns is worked out here, beside the model: at 12,000 turns a minute a shaft goes most
//! of the way round in one step of `drive`, too fast for bodies on joints. What drives the model is the shaft behind
//! its clutch and its gears.

use crate::ldraw::{world_conns, Conn, Instance, Library};
use glam::{Mat4, Vec2, Vec3};
use std::f64::consts::TAU;

/// What turns in it, as heavy as a flywheel of 5 cm and 150 grams (kg m2); in a stronger one than such an engine is (newton
/// centimetres) it is as much heavier.
const TURNS: f64 = 6e-5;
const SMALL: f64 = 48.0;
/// How fast the starter turns it (turns a minute), and how long that takes to fire it (seconds).
const CRANKS: f64 = 900.0;
const FIRES: f64 = 0.7;
/// Below this part of its idling speed it dies, and in any case below so many turns a minute: slower than its starter.
const DIES: (f64, f64) = (0.45, 600.0);
/// How much more than the engine gives a clutch holds when it has gripped.
const HOLDS: f64 = 1.6;
/// How finely its own speed is followed (seconds).
const FINE: f64 = 1.0 / 2000.0;

/// `engine <part> = 4000 12000 48 2`: turns a minute when it idles and at most, its best strength (newton centimetres), and
/// how many cylinders it has (2 without that).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Engine {
    pub idle: f64,
    pub top: f64,
    pub ncm: f64,
    pub cylinders: f64,
}

/// `clutch <part> = 5000 7500`: the turns a minute at which its shoes touch, and at which they hold; `42% 62%`: the same as
/// shares of the most that its engine turns, for one whose springs are chosen to suit that.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Clutch {
    pub from: f64,
    pub full: f64,
    share: bool,
}

/// `gears <part> = 12 -12 60`: how many turns of the engine make one forwards and one backwards, and the newton
/// centimetres at which it slips rather than break what is on it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Gears {
    pub ahead: f64,
    pub back: f64,
    pub slips: f64,
}

/// `brake <part> = disc x y z  ax ay az`: a brake disc, its middle and its axle; `brake <part> = caliper 18  x y z  ax ay az`:
/// what grips the disc whose middle is there, and the newton centimetres with which it holds that.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Brake {
    pub holds: Option<f64>,
    pub at: Vec3,
    pub axis: Vec3,
}

impl Brake {
    pub fn read(text: &str) -> Option<Brake> {
        let (what, rest) = text.trim().split_once(char::is_whitespace)?;
        let (holds, v) = match what {
            "disc" => (None, numbers::<6>(rest)?),
            "caliper" => {
                let [n, v @ ..] = numbers::<7>(rest)?;
                (Some(n).filter(|n| *n > 0.0), v)
            }
            _ => return None,
        };
        let v = v.map(|x| x as f32);
        let axis = Vec3::new(v[3], v[4], v[5]).normalize_or_zero();
        ((what == "disc" || holds.is_some()) && axis != Vec3::ZERO).then_some(Brake { holds, at: Vec3::new(v[0], v[1], v[2]), axis })
    }

    fn moved(&self, m: &Mat4) -> Brake {
        Brake { holds: self.holds, at: m.transform_point3(self.at), axis: m.transform_vector3(self.axis).normalize_or_zero() }
    }
}

/// Which part is a caliper on which other's disc: the disc, the caliper, the way of the axle, and how hard it holds.
pub fn brakes(lib: &mut Library, inst: &[Instance]) -> Vec<(usize, usize, Vec3, f64)> {
    let all: Vec<(usize, Brake)> = inst.iter().enumerate().filter_map(|(k, i)| Some((k, lib.extra(&i.name, |x| x.brake.is_some())?.brake?.moved(&i.m)))).collect();
    let grips = |c: &Brake, d: &Brake| d.holds.is_none() && c.at.distance(d.at) < 3.0 && c.axis.dot(d.axis).abs() > 0.99;
    all.iter().filter_map(|(k, c)| Some((c, k, c.holds?))).flat_map(|(c, k, holds)| all.iter().filter(move |d| grips(c, &d.1)).map(move |d| (d.0, *k, d.1.axis, holds))).collect()
}

fn numbers<const N: usize>(text: &str) -> Option<[f64; N]> {
    let f: Vec<f64> = text.split_whitespace().map(|v| v.parse().ok().filter(|v: &f64| v.is_finite())).collect::<Option<_>>()?;
    f.try_into().ok()
}

impl Engine {
    pub fn read(text: &str) -> Option<Engine> {
        let ([idle, top, ncm], cylinders) = numbers(text).map(|v| (v, 2.0)).or_else(|| numbers::<4>(text).map(|[a, b, c, n]| ([a, b, c], n)))?;
        (idle > 0.0 && top > idle && ncm > 0.0 && (1.0..=16.0).contains(&cylinders)).then_some(Engine { idle, top, ncm, cylinders })
    }

    /// How hard what turns in it is to turn faster (kg m2).
    fn turns(&self) -> f64 {
        TURNS * (self.ncm / SMALL).max(1.0)
    }

    /// How hard it turns with an open throttle (newton centimetres): hardest at seven tenths of its top speed.
    pub fn pull(&self, rpm: f64) -> f64 {
        let x = rpm / self.top;
        if x >= 1.0 { 0.0 } else { self.ncm * (1.0 - ((x - 0.7) / 0.95).powi(2)).max(0.0) }
    }

    /// What it takes to turn it with a closed throttle.
    fn drag(&self, rpm: f64) -> f64 {
        self.ncm * (0.08 + 0.2 * rpm / self.top)
    }
}

impl Clutch {
    pub fn read(text: &str) -> Option<Clutch> {
        let share = text.contains('%');
        let [from, full] = numbers(&if share { text.split_whitespace().map(|w| w.strip_suffix('%').unwrap_or("-")).collect::<Vec<_>>().join(" ") } else { text.to_string() })?;
        (from > 0.0 && full > from && !(share && full > 100.0)).then_some(Clutch { from, full, share })
    }

    /// The same on this engine, in turns a minute.
    fn on(self, engine: &Engine) -> Clutch {
        let k = if self.share { engine.top / 100.0 } else { 1.0 };
        Clutch { from: self.from * k, full: self.full * k, share: false }
    }

    /// How much of its hold it has.
    pub fn grip(&self, rpm: f64) -> f64 {
        // (its shoes are pressed out by the square of the speed)
        ((rpm * rpm - self.from * self.from) / (self.full * self.full - self.from * self.from)).clamp(0.0, 1.0)
    }
}

impl Gears {
    pub fn read(text: &str) -> Option<Gears> {
        let [ahead, back, slips] = numbers(text)?;
        (ahead > 0.0 && back < 0.0 && slips > 0.0).then_some(Gears { ahead, back, slips })
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Gear {
    #[default]
    Neutral,
    Ahead,
    Back,
}

/// The starter lets go after so many seconds.
const GIVES_UP: f64 = 3.0;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum State {
    #[default]
    Off,
    /// The starter has turned it for so many seconds.
    Cranks(f64),
    Runs,
}

/// An engine with what is behind it, and how it runs.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Runs {
    pub engine: Engine,
    pub clutch: Option<Clutch>,
    pub gears: Option<Gears>,
    /// How strong it is, times its own (the power chosen in Play).
    pub boost: f64,
    /// Whether it gets fuel, and sparks; and whether its starter has power.
    pub fed: bool,
    pub starter: bool,
    pub state: State,
    pub gear: Gear,
    /// 0 to 1.
    pub throttle: f64,
    /// How far the driver holds the clutch open (0 to 1). Let go at high revs, it throws all that turns at the wheels.
    pub pressed: f64,
    /// Turns a minute, and how far it has turned (radians).
    pub rpm: f64,
    pub angle: f64,
    /// How far the shaft behind the clutch has turned (radians).
    pub behind: f64,
    /// The car goes ahead in what the gearbox alone would call its reverse gear.
    pub mirrored: bool,
}

/// What the engine asks of the shaft behind it in one step: to turn this fast (radians a second), with so much weight
/// behind that (kg m2), and at most this hard (newton centimetres).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Asks {
    pub speed: f64,
    pub weight: f64,
    pub most: f64,
}

impl Runs {
    pub fn new(engine: Engine, clutch: Option<Clutch>, gears: Option<Gears>) -> Runs {
        Runs { engine, clutch: clutch.map(|c| c.on(&engine)), gears, boost: 1.0, fed: true, starter: true, state: State::Off, gear: Gear::Neutral, throttle: 0.0, pressed: 0.0, rpm: 0.0, angle: 0.0, behind: 0.0, mirrored: false }
    }

    /// Turns of the engine for one of the shaft that drives; None out of gear.
    pub fn ratio(&self) -> Option<f64> {
        match (self.gears, self.gear) {
            (None, _) => Some(1.0),
            (Some(g), Gear::Ahead) => Some(g.ahead),
            (Some(g), Gear::Back) => Some(g.back),
            (Some(_), Gear::Neutral) => None,
        }
    }

    /// The gear as the driver of the car sees it.
    pub fn named(&self) -> Gear {
        match self.gear {
            Gear::Ahead if self.mirrored => Gear::Back,
            Gear::Back if self.mirrored => Gear::Ahead,
            g => g,
        }
    }

    pub fn start(&mut self) {
        if self.state == State::Off && self.starter {
            self.state = State::Cranks(0.0);
        }
    }

    pub fn stop(&mut self) {
        self.state = State::Off;
    }

    /// Lets `h` seconds go by with nothing on its shaft, and says what it asks of the one behind it.
    pub fn go(&mut self, h: f64) -> Asks {
        let n = (h / FINE).ceil().max(1.0);
        for _ in 0..n as usize {
            self.turn(h / n);
        }
        let Some(ratio) = self.ratio() else { return Asks::default() };
        let grip = self.clutch.map_or(1.0, |c| c.grip(self.rpm) * (1.0 - self.pressed.clamp(0.0, 1.0)));
        let holds = grip * HOLDS * self.engine.ncm * self.boost.max(1.0) * ratio.abs();
        Asks { speed: self.rpm * TAU / 60.0 / ratio, weight: self.engine.turns() * ratio * ratio, most: holds.min(self.gears.map_or(f64::MAX, |g| g.slips * self.boost.max(1.0))) }
    }

    fn turn(&mut self, h: f64) {
        let e = self.engine;
        let pull = match self.state {
            State::Off => 0.0,
            State::Cranks(t) => {
                self.state = if t + h >= FIRES && self.fed { State::Runs } else if t > GIVES_UP { State::Off } else { State::Cranks(t + h) };
                e.drag(self.rpm) + (CRANKS - self.rpm) * 0.05 * e.ncm / 100.0
            }
            State::Runs if !self.fed || self.rpm < (DIES.0 * e.idle).min(DIES.1) => {
                self.state = State::Off;
                0.0
            }
            State::Runs => {
                // (a little more air when it idles too slowly)
                let idles = (e.drag(self.rpm) / e.pull(self.rpm).max(1e-6) + (e.idle - self.rpm) / e.idle).clamp(0.0, 0.6);
                e.pull(self.rpm) * (self.throttle.clamp(0.0, 1.0) * self.boost).max(idles)
            }
        };
        self.rpm = (self.rpm + (pull - e.drag(self.rpm)) / 100.0 / e.turns() * h * 60.0 / TAU).max(0.0);
        self.angle = (self.angle + self.rpm * TAU / 60.0 * h) % (TAU * 1000.0);
    }

    /// In the Movement tool: the shaft that drives has turned by `by`, and everything with it; `pedal`: how far the throttle
    /// is open.
    pub fn follow(&mut self, by: f64, pedal: f64) {
        self.gear = if by < 0.0 { Gear::Back } else { Gear::Ahead };
        let on = by * self.ratio().unwrap_or(1.0);
        (self.angle, self.behind, self.throttle) = (self.angle + on, self.behind + on, pedal.clamp(0.0, 1.0));
    }

    /// What the shaft took from it (newton centimetres times seconds, on that shaft), and how fast that turns now.
    pub fn took(&mut self, push: f64, speed: f64, h: f64) {
        if let Some(ratio) = self.ratio() {
            self.rpm = (self.rpm - push / 100.0 / ratio / self.engine.turns() * 60.0 / TAU).max(0.0);
            self.behind = (self.behind + speed * ratio * h) % (TAU * 1000.0);
        }
    }
}

/// What a piece that is only seen to turn goes by.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum By {
    /// The engine itself, what is behind its clutch, or the shaft that drives.
    Crank,
    Behind,
    Out,
    /// The engine too, but only while the starter turns it.
    Starter,
    /// The throttle: so many degrees when it is open.
    Throttle,
    /// The lever of the gears: so many degrees forwards, and as many the other way backwards.
    Lever,
}

impl By {
    fn read(text: &str) -> Option<By> {
        Some(match text {
            "crank" => By::Crank,
            "behind" => By::Behind,
            "out" => By::Out,
            "starter" => By::Starter,
            "throttle" => By::Throttle,
            "lever" => By::Lever,
            _ => return None,
        })
    }
}

/// How far each of those has turned (radians; the throttle: how far it is open, the lever: 1 forwards, -1 backwards).
pub type Turned = [f64; 6];

/// `spin <part> = crank 1  0 0 -30  0 0 1  64 70`: what of the part's faces lies within a radius and a width about a line
/// turns so many times as fast as the engine.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spin {
    pub by: By,
    pub ratio: f32,
    pub at: Vec3,
    pub axis: Vec3,
    pub radius: f32,
    pub width: f32,
}

impl Spin {
    pub fn read(text: &str) -> Option<Spin> {
        let (by, rest) = text.split_once(' ')?;
        let [ratio, x, y, z, a, b, c, radius, width] = numbers(rest)?.map(|v| v as f32);
        let axis = Vec3::new(a, b, c).try_normalize()?;
        (radius > 0.0 && width > 0.0).then_some(Spin { by: By::read(by)?, ratio, at: Vec3::new(x, y, z), axis, radius, width })
    }

    fn holds(&self, points: &[Vec3]) -> bool {
        points.iter().map(|p| *p - self.at).all(|d| {
            let along = d.dot(self.axis);
            along.abs() <= self.width / 2.0 && (d - self.axis * along).length() <= self.radius
        })
    }

    fn now(&self, t: &Turned) -> Mat4 {
        let a = match self.by {
            By::Throttle | By::Lever => (t[self.by as usize] * self.ratio as f64).to_radians(),
            by => t[by as usize] * self.ratio as f64,
        };
        Mat4::from_translation(self.at) * Mat4::from_axis_angle(self.axis, (a % TAU) as f32) * Mat4::from_translation(-self.at)
    }
}

/// `belt <part> = crank 15  48 3 156 181  0 0 16.8  31 -131 27.2`: a belt round pulleys that turn about the part's z. The
/// radius of the pulley that drives it, how many alike pieces it has, how thick it is and from where to where along z it
/// goes; then the middle and the radius of each pulley, with the belt on it.
#[derive(Clone, PartialEq, Debug)]
pub struct Loop {
    pub by: By,
    pub radius: f32,
    pub thick: f32,
    pub z: [f32; 2],
    /// Its outer side, closed, and how far each point is along it.
    line: Vec<Vec2>,
    along: Vec<f32>,
    pieces: usize,
    /// How far along it the first of them begins.
    first: f32,
    /// Of a rubber tread: the edge and the width of the rims that go in it (`tyres`), and where: a middle and a radius
    /// each, as far out as its ridges are evenly apart.
    pub rims: Option<[f32; 2]>,
    pub wheels: Vec<Vec3>,
}

impl Loop {
    pub fn read(text: &str) -> Option<Loop> {
        let (by, rest) = text.split_once(' ')?;
        let f: Vec<f32> = rest.split_whitespace().map(|v| v.parse().ok().filter(|v: &f32| v.is_finite())).collect::<Option<_>>()?;
        if f.len() < 11 || (f.len() - 5) % 3 != 0 || !(3.0..=400.0).contains(&f[1]) || f[0] <= 0.0 || f[2] <= 0.0 || f[3] >= f[4] {
            return None;
        }
        // Tightly round them all: the farthest point of any of them, for each way.
        let mut line: Vec<Vec2> = (0..360).map(|k| {
            let d = Vec2::from_angle((k as f32).to_radians());
            f[5..].chunks(3).map(|c| Vec2::new(c[0], c[1]) + d * c[2]).max_by(|a, b| a.dot(d).total_cmp(&b.dot(d))).unwrap()
        }).collect();
        line.push(line[0]);
        let mut along = vec![0.0];
        line.windows(2).for_each(|w| along.push(along.last().unwrap() + w[0].distance(w[1])));
        let wheels = f[5..].chunks(3).map(|c| Vec3::new(c[0], c[1], c[2])).collect();
        Some(Loop { by: By::read(by)?, radius: f[0], thick: f[2], z: [f[3], f[4]], line, along, pieces: f[1] as usize, first: 0.0, rims: None, wheels })
    }

    /// `tread <part> = 38 50  36 0 9 -25 25  -120 0 38.2  120 0 38.2`: a rubber tread in one piece, round wheels that turn
    /// about the part's z. The edge and the width of their rims; how many ridges it has, how far along it the first one
    /// begins, how thick it is and from where to where along z it goes; then the middle of each wheel, and how far out from
    /// there the ridges are evenly apart. What turns it is told in LDU (`Out`).
    pub fn read_tread(text: &str) -> Option<Loop> {
        let f: Vec<&str> = text.split_whitespace().collect();
        let [edge, wide, ridges, first] = numbers(&f.get(..4)?.join(" "))?.map(|v| v as f32);
        let round = Loop::read(&format!("out 1 {ridges} {}", f[4..].join(" ")))?;
        (edge > 0.0 && wide > 0.0).then_some(Loop { first, rims: Some([edge, wide]), ..round })
    }

    /// Where its pieces begin, one after the other, in the middle of its width.
    pub fn places(&self) -> Vec<Vec3> {
        let one = self.long() / self.pieces as f32;
        (0..self.pieces).map(|k| self.at(self.first + k as f32 * one).w_axis.truncate() + Vec3::Z * (self.z[0] + self.z[1]) / 2.0).collect()
    }

    fn long(&self) -> f32 {
        *self.along.last().unwrap()
    }

    /// Which of its pieces that is.
    fn piece(&self, points: &[Vec3]) -> Option<usize> {
        if points.iter().any(|p| p.z < self.z[0] - 0.1 || p.z > self.z[1] + 0.1) {
            return None;
        }
        let near = |p: Vec2| {
            let one = |k: usize| {
                let (a, b) = (self.line[k], self.line[k + 1]);
                let t = ((p - a).dot(b - a) / (b - a).length_squared().max(1e-9)).clamp(0.0, 1.0);
                (p.distance(a.lerp(b, t)), self.along[k] + (self.along[k + 1] - self.along[k]) * t)
            };
            (0..self.line.len() - 1).map(one).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap()
        };
        if points.iter().any(|p| near(p.truncate()).0 > self.thick) {
            return None;
        }
        let mid = points.iter().map(|p| p.truncate()).sum::<Vec2>() / points.len() as f32;
        Some(((near(mid).1 - self.first).rem_euclid(self.long()) / self.long() * self.pieces as f32) as usize % self.pieces)
    }

    /// Where it is so far along, looking the way it goes.
    fn at(&self, s: f32) -> Mat4 {
        let s = s.rem_euclid(self.long());
        let k = self.along.partition_point(|a| *a <= s).clamp(1, self.line.len() - 1);
        let (a, b) = (self.line[k - 1], self.line[k]);
        let p = a.lerp(b, (s - self.along[k - 1]) / (self.along[k] - self.along[k - 1]).max(1e-9));
        let step = self.long() / self.pieces as f32 / 2.0;
        let of = |s: f32| {
            let s = s.rem_euclid(self.long());
            let k = self.along.partition_point(|a| *a <= s).clamp(1, self.line.len() - 1);
            self.line[k - 1].lerp(self.line[k], (s - self.along[k - 1]) / (self.along[k] - self.along[k - 1]).max(1e-9))
        };
        let way = of(s + step) - of(s - step);
        Mat4::from_translation(p.extend(0.0)) * Mat4::from_rotation_z(way.to_angle())
    }

    /// Where piece `k` has gone: on to where the next one was, and so on, as they are all alike.
    fn now(&self, k: usize, t: &Turned) -> Mat4 {
        let one = self.long() / self.pieces as f32;
        let gone = (t[self.by as usize] * self.radius as f64).rem_euclid(one as f64) as f32;
        let s = self.first + (k as f32 + 0.5) * one;
        self.at(s + gone) * self.at(s).inverse()
    }
}

/// What of a part is seen to turn. Its faces are told apart by `piece`: 0 is what stands still.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Moves {
    pub spins: Vec<Spin>,
    pub loops: Vec<Loop>,
}

impl Moves {
    pub fn is_empty(&self) -> bool {
        self.spins.is_empty() && self.loops.is_empty()
    }

    pub fn len(&self) -> usize {
        1 + self.spins.len() + self.loops.iter().map(|l| l.pieces).sum::<usize>()
    }

    pub fn piece(&self, points: &[Vec3]) -> usize {
        if let Some(k) = self.spins.iter().position(|s| s.holds(points)) {
            return k + 1;
        }
        let mut first = self.spins.len() + 1;
        for l in &self.loops {
            if let Some(k) = l.piece(points) {
                return first + k;
            }
            first += l.pieces;
        }
        0
    }

    /// Where each piece has gone, in the part's frame.
    pub fn now(&self, t: &Turned) -> Vec<Mat4> {
        let loops = self.loops.iter().flat_map(|l| (0..l.pieces).map(move |k| l.now(k, t)));
        std::iter::once(Mat4::IDENTITY).chain(self.spins.iter().map(|s| s.now(t))).chain(loops).collect()
    }
}

/// An engine in a model, the parts on its shaft one after the other, and the motor (of `Mechanism::motors`) that they are.
#[derive(Clone, Debug)]
pub struct Train {
    pub parts: Vec<usize>,
    pub motor: Option<usize>,
    pub runs: Runs,
}

impl Train {
    /// How far everything has turned.
    pub fn turned(&self, out: f64) -> Turned {
        let r = &self.runs;
        let cranks = if matches!(r.state, State::Cranks(_)) { r.angle } else { 0.0 };
        let lever = match r.named() {
            Gear::Neutral => 0.0,
            Gear::Ahead => 1.0,
            Gear::Back => -1.0,
        };
        [r.angle, r.behind, out, cranks, r.throttle, lever]
    }
}

/// Whether that is a mark for the end of a shaft.
fn shaft(c: &Conn) -> bool {
    c.kind.mark().is_some_and(|m| m.ends_with("Shaft"))
}

/// The engines of a model. `motors`: the part of each motor.
pub fn trains(lib: &mut Library, inst: &[Instance], motors: &[usize]) -> Vec<Train> {
    let engines: Vec<(usize, Engine)> = inst.iter().enumerate().filter_map(|(k, i)| Some((k, lib.extra(&i.name, |x| x.engine.is_some())?.engine?))).collect();
    if engines.is_empty() {
        return vec![];
    }
    let ends: Vec<Vec<Conn>> = inst.iter().map(|i| world_conns(lib, i).into_iter().filter(shaft).collect()).collect();
    let joined = |a: usize, b: usize| ends[a].iter().any(|x| ends[b].iter().any(|y| x.kind.mates(y.kind) && x.pos.distance(y.pos) < 2.0 && x.axis.dot(y.axis).abs() > 0.99));
    engines.into_iter().map(|(first, engine)| {
        let mut parts = vec![first];
        while let Some(next) = (0..inst.len()).find(|k| !parts.contains(k) && joined(*parts.last().unwrap(), *k)) {
            parts.push(next);
        }
        let mut of = |k: &usize| lib.extra(&inst[*k].name, |x| x.clutch.is_some() || x.gears.is_some());
        let own: Vec<_> = parts.iter().filter_map(&mut of).collect();
        let runs = Runs::new(engine, own.iter().find_map(|x| x.clutch), own.iter().find_map(|x| x.gears));
        Train { motor: motors.iter().position(|m| parts.contains(m)), parts, runs }
    }).collect()
}

/// Said of a gearbox or an adapter without an engine, after its name.
pub const ALONE: &str = "no engine is joined to it.";

/// Whether part `name` turns only when an engine drives it.
pub fn driven(lib: &mut Library, name: &str) -> bool {
    lib.part(name).conns.iter().any(shaft)
}

/// Parts for the tests: an engine, a clutch and a gearbox.
#[cfg(test)]
pub const TESTED: &str = "
plug TestCrankShaft = TestCrankHoleShaft
plug TestDrumShaft = TestDrumHoleShaft
plug TestBlock = TestCradle
conn Test Block Engine = TestBlock 0 37 0  0 1 0
conn Test Cradle Mount = TestCradle 0 7 0  0 -1 0  2
engine Test Engine = 4000 12000 48
needs Test Wired Engine = PowerFunctionsWire power Its wire needs a battery.
needs Test Wired Engine = PowerFunctionsWire fuel Its wire needs a tank.
gives Test Tank = fuel
power Test Tank = no
spin Test Engine = crank 1  0 0 0  0 0 1  10 12
spin Test Engine = throttle 60  0 0 40  0 0 1  5 12
belt Test Engine = crank 9  20 2 -40 -30  0 0 12  0 -60 22
tread Test Tread = 38 50  28 0 9 -25 25  -80 0 38.2  80 0 38.2
clutch Test Clutch = 5000 7500
gears Test Gearbox = 12 -12 60
turn Test Gearbox = motor 0 0 10  0 0 1
motor Test Gearbox = 1000 60
turn Test Adapter = motor 0 0 -10  0 0 -1
motor Test Adapter = 2480 48
brake Test Disc = disc 0 0 0  0 0 1
brake Test Caliper = caliper 3  0 0 36  0 0 -1
";

#[cfg(test)]
mod tests {
    use super::*;

    const H: f64 = 1.0 / 240.0;

    fn whole() -> Runs {
        Runs::new(Engine::read("4000 12000 48").unwrap(), Clutch::read("5000 7500"), Gears::read("12 -12 60"))
    }

    /// A shaft with so much on it (kg m2) that also takes `load` newton centimetres to turn; how fast it turns.
    fn on(r: &mut Runs, speed: &mut f64, heavy: f64, load: f64, seconds: f64) {
        for _ in 0..(seconds / H) as usize {
            let a = r.go(H);
            let free = *speed - speed.signum() * (load / 100.0 / heavy * H).min(speed.abs());
            let both = a.weight * heavy / (a.weight + heavy).max(1e-12);
            let push = (both * (a.speed - free) * 100.0).clamp(-a.most * H, a.most * H);
            *speed = free + push / 100.0 / heavy;
            r.took(push, *speed, H);
        }
    }

    #[test]
    fn lines_are_read_and_odd_ones_are_not() {
        assert_eq!(Engine::read("4000 12000 48"), Some(Engine { idle: 4000.0, top: 12000.0, ncm: 48.0, cylinders: 2.0 }));
        let suits = Runs::new(Engine::read("2000 8000 300 8").unwrap(), Clutch::read("40% 60%"), None).clutch.unwrap();
        assert_eq!((suits.from, suits.full), (3200.0, 4800.0));
        assert!(["40% 120%", "40 60%", "% 60%", "60% 40%"].iter().all(|l| Clutch::read(l).is_none()));
        assert_eq!(Engine::read("2000 8000 300 8").map(|e| e.cylinders), Some(8.0));
        assert!(Engine::read("2000 8000 300 0").is_none());
        assert!(["", "4000 12000", "4000 3000 48", "0 12000 48", "4000 12000 -1", "4000 12000 inf", "4000 12000 48 1 2"].iter().all(|l| Engine::read(l).is_none()));
        assert!(Clutch::read("5000 7500").is_some() && Clutch::read("7500 5000").is_none());
        assert!(Gears::read("12 -12 60").is_some() && Gears::read("12 12 60").is_none());
    }

    #[test]
    fn it_starts_idles_and_revs() {
        let mut r = whole();
        let mut still = 0.0;
        on(&mut r, &mut still, 1e-3, 0.0, 1.0);
        assert_eq!((r.rpm, r.state), (0.0, State::Off), "it does nothing before it is started");
        r.start();
        on(&mut r, &mut still, 1e-3, 0.0, 0.5);
        assert!(matches!(r.state, State::Cranks(_)) && (r.rpm - CRANKS).abs() < 150.0, "{r:?}");
        on(&mut r, &mut still, 1e-3, 0.0, 2.0);
        assert!(r.state == State::Runs && (r.rpm - 4000.0).abs() < 200.0, "it idles: {r:?}");
        r.throttle = 1.0;
        on(&mut r, &mut still, 1e-3, 0.0, 1.0);
        assert!(r.rpm > 11000.0 && r.rpm < 12500.0, "{r:?}");
        r.throttle = 0.0;
        on(&mut r, &mut still, 1e-3, 0.0, 2.0);
        assert!((r.rpm - 4000.0).abs() < 200.0 && still == 0.0, "out of gear nothing turns: {r:?}");
    }

    #[test]
    fn without_fuel_or_a_spark_it_never_fires_and_dies() {
        let mut r = whole();
        r.fed = false;
        r.start();
        on(&mut r, &mut 0.0, 1e-3, 0.0, 3.0);
        assert!(matches!(r.state, State::Cranks(_)) && r.rpm < 1100.0, "{r:?}");
        r.fed = true;
        on(&mut r, &mut 0.0, 1e-3, 0.0, 2.0);
        assert_eq!(r.state, State::Runs);
        r.fed = false;
        on(&mut r, &mut 0.0, 1e-3, 0.0, 3.0);
        assert!(r.state == State::Off && r.rpm < 1.0, "{r:?}");
    }

    #[test]
    fn the_clutch_lets_it_idle_in_gear_and_grips_when_it_revs() {
        let mut r = whole();
        let mut speed = 0.0;
        r.start();
        on(&mut r, &mut speed, 0.02, 2.0, 2.0);
        r.gear = Gear::Ahead;
        on(&mut r, &mut speed, 0.02, 2.0, 2.0);
        assert!(speed == 0.0 && r.state == State::Runs, "it idles and stands: {speed} {r:?}");
        r.throttle = 1.0;
        on(&mut r, &mut speed, 0.02, 2.0, 6.0);
        let slip = r.rpm * TAU / 60.0 / 12.0 / speed;
        assert!(speed > 80.0 && (slip - 1.0).abs() < 0.03, "{speed} rad/s, {slip}, {r:?}");
        r.gear = Gear::Neutral;
        r.throttle = 0.0;
        on(&mut r, &mut speed, 0.02, 60.0, 4.0);
        r.gear = Gear::Back;
        r.throttle = 1.0;
        on(&mut r, &mut speed, 0.02, 2.0, 4.0);
        assert!(speed < -50.0, "{speed}");
    }

    #[test]
    fn held_fast_it_stalls_without_a_clutch_and_slips_with_one() {
        for (clutch, runs) in [(None, false), (Clutch::read("5000 7500"), true)] {
            let mut r = Runs { clutch, gears: None, ..whole() };
            r.start();
            on(&mut r, &mut 0.0, 1e-3, 0.0, 2.0);
            r.throttle = 1.0;
            on(&mut r, &mut 0.0, 1e3, 1e6, 2.0);
            assert_eq!(r.state == State::Runs, runs, "{r:?}");
        }
    }
}
