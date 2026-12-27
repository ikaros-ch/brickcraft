//! Game controllers: Xbox, DualShock, DualSense and others, by cable or Bluetooth. `hid.rs` reads them from Windows;
//! here is what their reports mean.

use super::keys::{Input, Kind, Now, PadIn, Stick, Way};
use super::rumble::{Rumble, Shakes};
use eframe::egui;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How far a stick may be from its middle at rest.
const REST: f32 = 0.15;

/// How far a steering wheel turns from one end to the other (degrees), if this is one. `steers`: it says that it steers.
pub fn whole(vendor: u16, product: u16, name: &str, steers: bool) -> Option<f32> {
    let n = name.to_lowercase();
    Some(match (vendor, product) {
        (0x046d, 0xc294) => 200.0,
        (0x046d, 0xc295 | 0xca03) => 240.0,
        (0x046d, 0xc298..=0xc29b | 0xc24f | 0xc260..=0xc262 | 0xc266 | 0xc267 | 0xc26d | 0xc26e) => 900.0,
        (0x046d, 0xc268 | 0xc272) => 1080.0,
        (0x044f, 0xb65e | 0xb66d | 0xb66e | 0xb677) | (0x0eb7, _) => 1080.0,
        (0x044f, 0xb664 | 0xb669 | 0xb67f | 0xb689 | 0xb692 | 0xb696) | (0x346e, _) => 900.0,
        _ if steers || ["wheel", "driving force", "racing"].iter().any(|w| n.contains(w)) => 900.0,
        _ => return None,
    })
}

/// How far a steering wheel has to be turned to each side until the car steers all the way, as long as nobody has chosen.
const LOCK: f32 = 90.0;
/// How far that can be (degrees).
pub const LOCKS: std::ops::RangeInclusive<f32> = 20.0..=540.0;
pub const WHOLE: std::ops::RangeInclusive<f32> = 90.0..=2520.0;

/// What a controller says of itself: its axes as Windows numbers them (-1 to 1, down and right are more), its little
/// cross (0: up, then clockwise by eighths) and the numbers of the buttons that are down.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Raw {
    pub axes: Vec<f32>,
    pub hat: Option<u8>,
    pub buttons: Vec<u16>,
}

/// Where a known controller has a button or a stick.
#[derive(Clone, Copy, PartialEq, Debug)]
enum From {
    Button(u16),
    /// All of an axis, or only its upper or lower half; and turned round.
    Axis(u16, Option<bool>, bool),
    /// The ways of the cross that count: 1 up, 2 right, 4 down, 8 left.
    Hat(u8),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum To {
    Button(PadIn),
    /// One of the four numbers of the sticks, or only one way of it (true: to the right or down).
    Stick(usize, Option<bool>),
}

/// What the buttons of one kind of controller are called.
#[derive(Clone, PartialEq, Debug)]
pub struct Layout {
    pub name: String,
    has: Vec<(To, From)>,
}

const NAMES: [(&str, PadIn); 17] = [
    ("a", PadIn::South),
    ("b", PadIn::East),
    ("x", PadIn::West),
    ("y", PadIn::North),
    ("leftshoulder", PadIn::L1),
    ("rightshoulder", PadIn::R1),
    ("lefttrigger", PadIn::L2),
    ("righttrigger", PadIn::R2),
    ("leftstick", PadIn::L3),
    ("rightstick", PadIn::R3),
    ("back", PadIn::Select),
    ("start", PadIn::Start),
    ("guide", PadIn::Guide),
    ("dpup", PadIn::Up),
    ("dpdown", PadIn::Down),
    ("dpleft", PadIn::Left),
    ("dpright", PadIn::Right),
];
const STICKS: [&str; 4] = ["leftx", "lefty", "rightx", "righty"];

impl Layout {
    fn parse(line: &str) -> Option<Layout> {
        let (name, all) = line.split_once('|')?;
        let half = |s: &str| match s.as_bytes().first() {
            Some(b'+') => (Some(true), 1),
            Some(b'-') => (Some(false), 1),
            _ => (None, 0),
        };
        let one = |w: &str| {
            let (to, from) = w.split_once(':')?;
            let (way, n) = half(to);
            let to = match STICKS.iter().position(|s| *s == &to[n..]) {
                Some(k) => To::Stick(k, way),
                None => To::Button(NAMES.iter().find(|x| x.0 == to)?.1),
            };
            let (way, n) = half(from);
            let (from, back) = from[n..].strip_suffix('~').map_or((&from[n..], false), |s| (s, true));
            let from = match from.split_at_checked(1)? {
                ("b", n) => From::Button(n.parse().ok()?),
                ("a", n) => From::Axis(n.parse().ok()?, way, back),
                ("h", n) => From::Hat(n.split_once('.')?.1.parse().ok()?),
                _ => return None,
            };
            Some((to, from))
        };
        Some(Layout { name: name.to_string(), has: all.split(',').filter_map(one).collect() })
    }

    /// Of a controller by its maker and its product, if it is known.
    pub fn of(vendor: u16, product: u16) -> Option<&'static Layout> {
        static ALL: OnceLock<HashMap<u32, Layout>> = OnceLock::new();
        let all = ALL.get_or_init(|| {
            let lines = include_str!("../../assets/controllers.txt").lines().filter(|l| !l.starts_with('#'));
            lines.filter_map(|l| Some((u32::from_str_radix(l.get(..8)?, 16).ok()?, Layout::parse(l.get(9..)?)?))).collect()
        });
        all.get(&((vendor as u32) << 16 | product as u32))
    }
}

/// One controller and what is pressed on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Pad {
    pub id: usize,
    pub name: String,
    pub kind: Kind,
    buttons: HashMap<PadIn, f32>,
    /// Both sticks, to the right and up.
    sticks: [f32; 4],
    /// The axes of one that isn't known: where each was first seen, and is now.
    axes: HashMap<u16, [f32; 2]>,
    /// When it was last used: a higher number is later.
    used: u64,
    /// Of a steering wheel: how far it turns from one end to the other, and at which share of that it steers all the way.
    pub wheel: Option<f32>,
    full: f32,
    /// How it can be made to shake.
    pub shakes: Option<Shakes>,
}

impl Pad {
    pub fn new(id: usize, name: &str, kind: Kind) -> Pad {
        Pad { id, name: name.to_string(), kind, buttons: HashMap::new(), sticks: [0.0; 4], axes: HashMap::new(), used: 0, wheel: None, full: 1.0, shakes: None }
    }

    /// Whose names its buttons have. `known`: its layout is known.
    pub fn kind(vendor: u16, product: u16, name: &str, known: bool) -> Kind {
        let n = name.to_lowercase();
        match (vendor, product) {
            (0x054c, 0x0ce6 | 0x0df2) => Kind::DualSense,
            _ if !known => Kind::Unknown,
            (0x054c, _) => Kind::DualShock,
            (0x057e, _) => Kind::Nintendo,
            _ if n.contains("ps5") || n.contains("dualsense") => Kind::DualSense,
            _ if ["ps3", "ps4", "playstation", "dualshock"].iter().any(|w| n.contains(w)) => Kind::DualShock,
            _ if n.contains("xbox") => Kind::Xbox,
            _ => Kind::Other,
        }
    }

    fn cross(&mut self, up: bool, right: bool, down: bool, left: bool) {
        for (p, on) in [(PadIn::Up, up), (PadIn::Right, right), (PadIn::Down, down), (PadIn::Left, left)] {
            self.buttons.insert(p, on as u8 as f32);
        }
    }

    fn hat(&mut self, at: Option<u8>) {
        let on = ways(at);
        self.cross(on & 1 != 0, on & 2 != 0, on & 4 != 0, on & 8 != 0);
    }

    /// Takes in what it says, with the names of its layout or with numbers.
    pub fn read(&mut self, raw: &Raw, layout: Option<&Layout>) {
        let Some(l) = layout else {
            self.buttons.clear();
            raw.buttons.iter().for_each(|b| drop(self.buttons.insert(PadIn::Button(*b), 1.0)));
            self.hat(raw.hat);
            for (n, x) in raw.axes.iter().enumerate() {
                match n {
                    // Nearly every one has its left stick first.
                    0 => self.sticks[0] = *x,
                    // (both pedals of a wheel rest in the middle of one axis, or each at the end of its own)
                    1 if self.wheel.is_some() => {
                        let a = self.axes.entry(1).or_insert([*x; 2]);
                        a[1] = *x;
                        self.sticks[1] = if a[0].abs() > 0.7 { 0.0 } else { -x };
                    }
                    1 => self.sticks[1] = -x,
                    _ => self.axes.entry(n as u16).or_insert([*x; 2])[1] = *x,
                }
            }
            return;
        };
        let hat = ways(raw.hat);
        // From -1 to 1 for a whole axis, else from 0.
        let far = |f: From| match f {
            From::Button(b) => raw.buttons.contains(&b) as u8 as f32,
            From::Hat(way) => (hat & way != 0) as u8 as f32,
            From::Axis(n, half, back) => {
                let Some(x) = raw.axes.get(n as usize).map(|x| if back { -x } else { *x }) else { return 0.0 };
                match half {
                    None => x,
                    Some(up) => (if up { x } else { -x }).max(0.0),
                }
            }
        };
        self.sticks = [0.0; 4];
        for (to, from) in &l.has {
            let x = far(*from);
            match to {
                To::Button(p) => {
                    let whole = matches!(from, From::Axis(_, None, _)) && raw.axes.len() > 0;
                    self.buttons.insert(*p, if whole { x * 0.5 + 0.5 } else { x });
                }
                To::Stick(k, way) => self.sticks[*k] += if *way == Some(false) { -x } else { x } * if k % 2 == 1 { -1.0 } else { 1.0 },
            }
        }
    }

    /// Takes in a report of Sony's own: those of Bluetooth have more than Windows knows to read. Whether it was one.
    pub fn sony(&mut self, r: &[u8]) -> bool {
        // (where the sticks begin; the later way has the triggers right behind them)
        let new = self.kind == Kind::DualSense;
        let (at, triggers_first) = match (r.first(), r.len()) {
            (Some(0x01), 64) if new => (1, true),
            (Some(0x31), 12..) if new => (2, true),
            (Some(0x01), 10..) => (1, false),
            (Some(0x11), 12..) if !new => (3, false),
            _ => return false,
        };
        let r = &r[at..];
        let (l2, r2, b) = if triggers_first { (r[4], r[5], &r[7..10]) } else { (r[7], r[8], &r[4..7]) };
        let mid = |x: u8| ((x as f32 - 128.0) / 127.0).max(-1.0);
        self.sticks = [mid(r[0]), -mid(r[1]), mid(r[2]), -mid(r[3])];
        self.hat(Some(b[0] & 15).filter(|h| *h < 8));
        use PadIn::*;
        let has = [(0, 0x10, West), (0, 0x20, South), (0, 0x40, East), (0, 0x80, North), (1, 1, L1), (1, 2, R1), (1, 0x10, Select), (1, 0x20, Start), (1, 0x40, L3), (1, 0x80, R3), (2, 1, Guide)];
        for (k, bit, p) in has {
            self.buttons.insert(p, (b[k] & bit != 0) as u8 as f32);
        }
        self.buttons.insert(L2, l2 as f32 / 255.0);
        self.buttons.insert(R2, r2 as f32 / 255.0);
        true
    }

    /// Takes in what Windows says of an Xbox one: its buttons, its triggers and its sticks.
    pub fn xbox(&mut self, b: u16, triggers: [u8; 2], sticks: [i16; 4]) {
        use PadIn::*;
        self.cross(b & 1 != 0, b & 8 != 0, b & 2 != 0, b & 4 != 0);
        let has = [(0x10, Start), (0x20, Select), (0x40, L3), (0x80, R3), (0x100, L1), (0x200, R1), (0x400, Guide), (0x1000, South), (0x2000, East), (0x4000, West), (0x8000, North)];
        for (bit, p) in has {
            self.buttons.insert(p, (b & bit != 0) as u8 as f32);
        }
        self.buttons.insert(L2, triggers[0] as f32 / 255.0);
        self.buttons.insert(R2, triggers[1] as f32 / 255.0);
        self.sticks = sticks.map(|x| (x as f32 / 32767.0).max(-1.0));
    }

    /// Everything on it that is pressed, and how far.
    pub fn now(&self, out: &mut Now) {
        for (p, far) in self.buttons.iter().filter(|b| *b.1 > 0.02) {
            out.add(Input::Pad(*p), *far as f64);
        }
        for (s, [x, y]) in [([Stick::LeftX, Stick::LeftY], [self.sticks[0], self.sticks[1]]), ([Stick::RightX, Stick::RightY], [self.sticks[2], self.sticks[3]])] {
            if let (Some(_), Stick::LeftX) = (self.wheel, s[0]) {
                // It stands where it is turned to, and has no slack in the middle.
                let turned = x / self.full.max(0.01);
                if turned.abs() > 0.01 {
                    out.add(Input::Pad(PadIn::Stick(s[0], x > 0.0)), turned.abs() as f64);
                }
                if y.abs() > 0.04 {
                    out.add(Input::Pad(PadIn::Stick(s[1], y > 0.0)), ((y.abs() - 0.04) / 0.96) as f64);
                }
                continue;
            }
            let r = x.hypot(y);
            if r < REST {
                continue;
            }
            let k = (r.min(1.0) - REST) / (1.0 - REST) / r;
            let (x, y) = (x * k, y * k);
            for (s, own, side) in [(s[0], x, y), (s[1], y, x)] {
                // Pushed one way it is always a little off to the side too.
                let lean = 0.3 * side.abs();
                if own.abs() > lean {
                    out.add(Input::Pad(PadIn::Stick(s, own > 0.0)), ((own.abs() - lean) / (1.0 - lean)) as f64);
                }
            }
        }
        for (n, [first, now]) in self.axes.iter().filter(|a| !self.pedals(a)) {
            // (a trigger rests at its lower end, some pedals at their upper one)
            if first.abs() > 0.7 {
                let far = 0.5 - 0.5 * now * first.signum();
                if far > 0.02 {
                    out.add(Input::Pad(PadIn::Axis(*n, Way::Whole)), far as f64);
                }
            } else if now.abs() > REST {
                out.add(Input::Pad(PadIn::Axis(*n, if *now > 0.0 { Way::Plus } else { Way::Minus })), ((now.abs() - REST) / (1.0 - REST)) as f64);
            }
        }
    }

    /// Whether both pedals of a wheel are on this axis: then it counts as a stick.
    /// Whether both have the same pressed, of what every controller has.
    fn like(&self, o: &Pad) -> bool {
        use PadIn::{Down, East, L1, L2, Left, North, R1, R2, Right, South, Up, West};
        let [mut a, mut b] = [Now::default(), Now::default()];
        self.now(&mut a);
        o.now(&mut b);
        let sticks = [Stick::LeftX, Stick::LeftY, Stick::RightX, Stick::RightY].into_iter().flat_map(|s| [PadIn::Stick(s, true), PadIn::Stick(s, false)]);
        let all = [South, East, West, North, L1, R1, L2, R2, Up, Down, Left, Right].into_iter().chain(sticks);
        all.map(|i| [a.of(&[Input::Pad(i)]), b.of(&[Input::Pad(i)])]).all(|[x, y]| x.max(y) < 0.7 || x.min(y) > 0.3)
    }

    fn pedals(&self, (n, [first, _]): &(&u16, &[f32; 2])) -> bool {
        self.wheel.is_some() && **n == 1 && first.abs() <= 0.7
    }

    /// The sticks and triggers that only have numbers, each with its other way.
    pub fn numbered(&self) -> Vec<(PadIn, Option<PadIn>)> {
        let mut all: Vec<_> = self.axes.iter().filter(|a| !self.pedals(a)).map(|(n, [first, _])| if first.abs() > 0.7 { (PadIn::Axis(*n, Way::Whole), None) } else { (PadIn::Axis(*n, Way::Plus), Some(PadIn::Axis(*n, Way::Minus))) }).collect();
        all.sort_by_key(|a| if let PadIn::Axis(n, _) = a.0 { n } else { 0 });
        all
    }
}

/// The ways of the cross that are pressed: 1 up, 2 right, 4 down, 8 left.
fn ways(hat: Option<u8>) -> u8 {
    hat.and_then(|h| [1, 3, 2, 6, 4, 12, 8, 9].get(h as usize).copied()).unwrap_or(0)
}

/// The controllers that are connected, as the threads that read them share them with the window.
#[derive(Clone, Default)]
pub struct Shared {
    all: Arc<Mutex<Vec<Pad>>>,
    count: Arc<AtomicU64>,
    /// One is there, but another program keeps it from everyone else.
    pub kept: Arc<AtomicBool>,
    pub stop: Arc<AtomicBool>,
    ctx: egui::Context,
}

impl Shared {
    /// A controller has something new to say. The window is only woken when that makes a difference.
    pub fn put(&self, mut p: Pad) {
        let mut all = self.all.lock().unwrap();
        let old = all.iter().position(|o| o.id == p.id);
        let (mut was, mut now) = (Now::default(), Now::default());
        old.iter().for_each(|k| all[*k].now(&mut was));
        p.now(&mut now);
        let differs = was.0.len() != now.0.len() || now.0.iter().any(|(i, x)| was.0.get(i).is_none_or(|w| (w - x).abs() > if p.wheel.is_some() { 5e-4 } else { 0.004 }));
        p.used = old.map_or(0, |k| all[k].used);
        if now.0.values().any(|x| *x > 0.5) && differs {
            p.used = self.count.fetch_add(1, Ordering::Relaxed) + 1;
        }
        match old {
            // (what is too little to show adds up until it isn't)
            Some(k) if differs || all[k].axes.len() != p.axes.len() => all[k] = p,
            Some(_) => return,
            None => all.push(p),
        }
        drop(all);
        self.ctx.request_repaint();
    }

    pub fn gone(&self, id: usize) {
        self.all.lock().unwrap().retain(|p| p.id != id);
        self.ctx.request_repaint();
    }
}

/// What the person has chosen.
#[derive(Clone, PartialEq, Debug)]
pub struct Set {
    /// How far a steering wheel is turned to each side until the car steers all the way (degrees), and how far it turns
    /// from one end to the other, if that isn't as it was made.
    pub lock: f32,
    pub whole: Option<f32>,
    pub rumble: bool,
}

impl Set {
    pub fn of(s: &serde_json::Value) -> Set {
        let num = |k: &str| s.get(k).and_then(|v| v.as_f64()).map(|x| x as f32);
        let held = |x: f32, r: &std::ops::RangeInclusive<f32>| x.clamp(*r.start(), *r.end());
        Set {
            lock: held(num("play_wheel_lock").unwrap_or(LOCK), &LOCKS),
            whole: num("play_wheel_whole").map(|x| held(x, &WHOLE)),
            rumble: s.get("play_rumble").and_then(|v| v.as_bool()).unwrap_or(true),
        }
    }

    pub fn put(&self, s: &mut serde_json::Value) {
        s["play_wheel_lock"] = serde_json::json!(self.lock.round());
        s["play_wheel_whole"] = serde_json::json!(self.whole.map(|x| x.round()));
        s["play_rumble"] = serde_json::json!(self.rumble);
    }
}

/// The controllers, watched in the background while Play is open.
pub struct Pads {
    s: Shared,
    pub set: Set,
    /// (none in tests and pictures: nothing shakes there)
    shaker: Option<Rumble>,
    /// Which controller each of two players has.
    held: [Option<usize>; 2],
    pairs: Vec<Pair>,
}

/// Two controllers that may be only one: programs such as DS4Windows add an Xbox controller that does what a DualSense
/// does. As soon as one does something that the other doesn't, they are two.
struct Pair {
    ids: [usize; 2],
    differ: Option<Instant>,
    two: bool,
}

/// For how long they have to differ: a copy is a little behind.
const BEHIND: Duration = Duration::from_millis(120);

impl Drop for Pads {
    fn drop(&mut self) {
        self.s.stop.store(true, Ordering::Relaxed);
    }
}

impl Pads {
    pub fn watch(ctx: egui::Context) -> Pads {
        let s = Shared { ctx, ..Default::default() };
        #[cfg(windows)]
        super::hid::watch(s.clone());
        let quiet = cfg!(test) || std::env::var_os("BRICKCRAFT_SILENT").is_some();
        Pads { s, set: Set::of(&crate::load_settings()), shaker: (!quiet).then(Rumble::new), held: [None; 2], pairs: vec![] }
    }

    pub fn save(&self) {
        let mut s = crate::load_settings();
        self.set.put(&mut s);
        crate::save_settings(&s);
    }

    /// The car was hit so hard (0 to 1): whoever drives it feels that, of two players this one.
    pub fn shake(&mut self, who: Option<usize>, hard: f32) {
        if !self.set.rumble || hard <= 0.0 || self.shaker.is_none() {
            return;
        }
        let pad = match who {
            Some(w) => self.hands()[w].take(),
            None => self.all().into_iter().next(),
        };
        if let Some((r, p)) = self.shaker.as_ref().zip(pad.and_then(|p| p.shakes)) {
            r.shake(&p, hard);
        }
    }

    /// The controllers of two players: each keeps theirs, whichever was used last. The first is for the first player, and
    /// one that is pressed takes the place of one that never was.
    pub fn hands(&mut self) -> [Option<Pad>; 2] {
        self.hands_at(Instant::now())
    }

    /// Whether there is one more that may only be a copy of the other.
    pub fn unsure(&self) -> bool {
        self.pairs.iter().any(|p| !p.two)
    }

    /// All but those that are only another one once more, as far as is known.
    fn single(&mut self, now: Instant) -> Vec<Pad> {
        let mut all = self.all();
        self.pairs.retain(|p| p.ids.iter().all(|id| all.iter().any(|a| a.id == *id)));
        for real in all.iter().filter(|p| p.kind != Kind::Xbox) {
            for copy in all.iter().filter(|p| p.kind == Kind::Xbox) {
                let ids = [real.id, copy.id];
                let k = self.pairs.iter().position(|p| p.ids == ids).unwrap_or_else(|| {
                    self.pairs.push(Pair { ids, differ: None, two: false });
                    self.pairs.len() - 1
                });
                let since = if real.like(copy) { None } else { Some(self.pairs[k].differ.unwrap_or(now)) };
                self.pairs[k].differ = since;
                self.pairs[k].two |= since.is_some_and(|s| now - s >= BEHIND);
            }
        }
        all.retain(|p| !self.pairs.iter().any(|x| !x.two && x.ids[1] == p.id));
        all
    }

    fn hands_at(&mut self, now: Instant) -> [Option<Pad>; 2] {
        let all = self.single(now);
        let used = |id: usize| all.iter().find(|p| p.id == id).map(|p| p.used);
        for h in &mut self.held {
            *h = h.filter(|id| used(*id).is_some());
        }
        for p in &all {
            if self.held.contains(&Some(p.id)) {
                continue;
            }
            let free = self.held.iter().position(|h| h.is_none());
            let idle = self.held.iter().position(|h| p.used > 0 && h.and_then(&used) == Some(0));
            if let Some(k) = free.or(idle) {
                self.held[k] = Some(p.id);
            }
        }
        self.held.map(|h| h.and_then(|id| all.iter().find(|p| p.id == id).cloned()))
    }

    /// Each player gets the controller of the other one.
    pub fn swap(&mut self) {
        self.held.swap(0, 1);
    }

    /// Some that aren't there, for pictures and tests: `dualsense r2=1 lx-=0.5 + xbox r2=1`.
    pub fn pretend(&self, spec: &str) {
        let all = spec.split(" + ").enumerate().map(|(k, s)| Pads::made_up(k, s)).collect();
        // (the real ones don't matter then)
        *self.s.all.lock().unwrap() = all;
    }

    fn made_up(n: usize, spec: &str) -> Pad {
        let mut words = spec.split_whitespace();
        let (name, kind) = match words.next() {
            Some("xbox") => ("Xbox Controller", Kind::Xbox),
            Some("dualshock") => ("PS4 Controller", Kind::DualShock),
            Some("dualsense") => ("PS5 Controller", Kind::DualSense),
            Some("wheel") => ("G27 Racing Wheel", Kind::Wheel),
            _ => ("USB Gamepad", Kind::Unknown),
        };
        let mut p = Pad::new(usize::MAX - n, name, kind);
        p.wheel = (kind == Kind::Wheel).then_some(900.0);
        p.shakes = (kind != Kind::Unknown).then_some(Shakes::Xbox(u32::MAX));
        for (what, far) in words.filter_map(|w| w.rsplit_once('=')) {
            let far = far.parse().unwrap_or(1.0);
            match Input::parse(&format!("pad:{what}")) {
                Some(Input::Pad(PadIn::Stick(s, up))) => p.sticks[s as usize] = if up { far } else { -far },
                Some(Input::Pad(PadIn::Axis(n, Way::Whole))) => drop(p.axes.insert(n, [-1.0, far * 2.0 - 1.0])),
                Some(Input::Pad(PadIn::Axis(n, w))) => drop(p.axes.insert(n, [0.0, if w == Way::Plus { far } else { -far }])),
                Some(Input::Pad(b)) => drop(p.buttons.insert(b, far)),
                _ => {}
            }
        }
        p.used = u64::MAX - n as u64;
        p
    }

    /// All of them, the one that was used last first.
    pub fn all(&self) -> Vec<Pad> {
        let mut all = self.s.all.lock().map(|a| a.clone()).unwrap_or_default();
        for p in &mut all {
            p.full = p.wheel.map_or(1.0, |w| 2.0 * self.set.lock / self.set.whole.unwrap_or(w)).min(1.0);
        }
        all.sort_by_key(|p| std::cmp::Reverse(p.used));
        all
    }

    /// Whether one is there that another program keeps for itself.
    pub fn kept(&self) -> bool {
        self.s.kept.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now(p: &Pad) -> Now {
        let mut n = Now::default();
        p.now(&mut n);
        n
    }

    fn far(p: &Pad, what: &str) -> f64 {
        now(p).of(&[Input::parse(what).unwrap()])
    }

    #[test]
    fn each_controller_is_told_by_who_made_it() {
        let k = |v: u16, p: u16, name: &str| Pad::kind(v, p, name, Layout::of(v, p).is_some());
        assert_eq!(k(0x054c, 0x09cc, "Wireless Controller"), Kind::DualShock);
        assert_eq!(k(0x054c, 0x05c4, "Wireless Controller"), Kind::DualShock);
        assert_eq!(k(0x054c, 0x0ce6, "DualSense Wireless Controller"), Kind::DualSense);
        assert_eq!(k(0x054c, 0x0df2, "DualSense Edge Wireless Controller"), Kind::DualSense);
        assert_eq!(k(0x057e, 0x2009, "Pro Controller"), Kind::Nintendo);
        assert_eq!(k(0x0f0d, 0x0066, &Layout::of(0x0f0d, 0x0066).unwrap().name), Kind::DualShock);
        assert_eq!(k(0x046d, 0xc216, "Logitech Dual Action"), Kind::Other);
        assert_eq!(k(0xfeed, 0x0006, "USB Gamepad"), Kind::Unknown);
    }

    #[test]
    fn two_players_keep_their_controllers() {
        let mut p = Pads { s: Shared::default(), set: Set::of(&serde_json::json!({})), shaker: None, held: [None; 2], pairs: vec![] };
        let pad = |id: usize| Pad::new(id, "Pad", Kind::Xbox);
        let press = |p: &Pads, id: usize, far: f32| {
            let mut one = pad(id);
            one.buttons.insert(PadIn::R2, far);
            p.s.put(one);
        };
        let ids = |p: &mut Pads| p.hands().map(|h| h.map(|p| p.id));
        assert_eq!(ids(&mut p), [None, None]);
        p.s.put(pad(5));
        assert_eq!(ids(&mut p), [Some(5), None]);
        // The only one can go to the second player.
        p.swap();
        assert_eq!(ids(&mut p), [None, Some(5)]);
        p.s.put(pad(7));
        assert_eq!(ids(&mut p), [Some(7), Some(5)]);
        // Whoever presses last changes nothing, once both have pressed.
        for id in [5, 7, 5] {
            press(&p, id, 1.0);
            press(&p, id, 0.0);
            assert_eq!(ids(&mut p), [Some(7), Some(5)]);
        }
        // A third one is nobody's, until one is gone.
        press(&p, 9, 1.0);
        assert_eq!(ids(&mut p), [Some(7), Some(5)]);
        p.s.gone(7);
        assert_eq!(ids(&mut p), [Some(9), Some(5)]);
    }

    /// DS4Windows shows a DualSense and an Xbox controller that does the same: that is one controller.
    #[test]
    fn a_copy_is_no_second_controller() {
        let mut p = Pads { s: Shared::default(), set: Set::of(&serde_json::json!({})), shaker: None, held: [None; 2], pairs: vec![] };
        let from = Instant::now();
        let press = |p: &Pads, id: usize, what: PadIn, far: f32| {
            let mut one = Pad::new(id, "Pad", if id == 1 { Kind::Xbox } else { Kind::DualSense });
            one.buttons.insert(what, far);
            p.s.put(one);
        };
        let ids = |p: &mut Pads, ms: u64| p.hands_at(from + Duration::from_millis(ms)).map(|h| h.map(|p| p.id));
        press(&p, 1, PadIn::R2, 0.0);
        press(&p, 2, PadIn::R2, 0.0);
        assert_eq!(ids(&mut p, 0), [Some(2), None]);
        assert!(p.unsure());
        // The copy is a moment behind, and not quite as far.
        for k in 0..6 {
            let far = if k % 2 == 0 { 1.0 } else { 0.0 };
            press(&p, 2, PadIn::R2, far);
            assert_eq!(ids(&mut p, 1000 * k + 1000), [Some(2), None]);
            press(&p, 1, PadIn::R2, far * 0.8);
            assert_eq!(ids(&mut p, 1000 * k + 1030), [Some(2), None]);
        }
        // Someone else presses theirs: it is a second one after all, and stays that.
        press(&p, 1, PadIn::South, 1.0);
        ids(&mut p, 9000);
        assert_eq!(ids(&mut p, 9200), [Some(2), Some(1)]);
        press(&p, 1, PadIn::South, 0.0);
        assert_eq!(ids(&mut p, 9300), [Some(2), Some(1)]);
        assert!(!p.unsure());
    }

    #[test]
    fn sticks_rest_in_the_middle_and_go_all_the_way() {
        let mut p = Pad::new(0, "PS5 Controller", Kind::DualSense);
        // Worn sticks are never quite in the middle.
        p.sticks = [0.08, -0.06, 0.0, 0.0];
        assert!(now(&p).0.is_empty());
        p.sticks[0] = -1.0;
        assert!((far(&p, "pad:lx-") - 1.0).abs() < 0.03 && far(&p, "pad:lx+") == 0.0 && far(&p, "pad:ly+") == 0.0);
        // Half way is half as much, and a little to the side is nothing.
        p.sticks = [-0.55, 0.1, 0.0, 0.0];
        assert!((0.35..0.6).contains(&far(&p, "pad:lx-")) && far(&p, "pad:ly+") == 0.0, "{:?}", now(&p));
        // Both ways at once.
        p.sticks = [0.7, 0.7, 0.0, 0.0];
        assert!(far(&p, "pad:lx+") > 0.5 && far(&p, "pad:ly+") > 0.5);
    }

    /// What a DualSense sends by cable and by Bluetooth, before and after another program asked it for more.
    #[test]
    fn a_dualsense_is_read_in_each_of_its_ways() {
        let mut p = Pad::new(0, "DualSense", Kind::DualSense);
        // (as one really lay there)
        let mut r = vec![0u8; 64];
        r[..12].copy_from_slice(&[0x01, 0x80, 0x7e, 0x7e, 0x80, 0, 0, 0x4a, 0x08, 0, 0, 0]);
        assert!(p.sony(&r) && now(&p).0.is_empty(), "{:?}", now(&p));
        (r[1], r[2], r[6], r[8], r[9]) = (0, 0x80, 0x80, 0x20 | 2, 0x02 | 0x10);
        assert!(p.sony(&r));
        assert!(far(&p, "pad:lx-") > 0.99 && (far(&p, "pad:r2") - 0.5).abs() < 0.01, "{:?}", now(&p));
        for on in ["pad:south", "pad:right", "pad:r1", "pad:select"] {
            assert_eq!(far(&p, on), 1.0, "{on}");
        }
        assert_eq!(now(&p).0.len(), 6);
        let by_cable = now(&p).0;
        let mut long = vec![0u8; 78];
        long[0] = 0x31;
        long[2..60].copy_from_slice(&r[1..59]);
        assert!(p.sony(&[0x31; 78]) && p.sony(&long) && now(&p).0 == by_cable);
        let mut short = vec![0u8; 78];
        short[..10].copy_from_slice(&[0x01, 0, 0x80, 0x7e, 0x80, 0x20 | 2, 0x02 | 0x10, 0, 0, 0x80]);
        assert!(p.sony(&[0x31; 78]) && p.sony(&short) && now(&p).0 == by_cable);
        assert!(!p.sony(&[0x05; 64]) && !p.sony(&[0x31]) && !p.sony(&[]));
    }

    #[test]
    fn a_dualshock_is_read_in_each_of_its_ways() {
        let mut p = Pad::new(0, "DualShock", Kind::DualShock);
        let mut r = vec![0u8; 64];
        // The right stick up, the cross to the upper left, Triangle, Options and half of L2.
        r[..10].copy_from_slice(&[0x01, 0x80, 0x80, 0x80, 0, 0x80 | 7, 0x20, 0, 0x80, 0]);
        assert!(p.sony(&r));
        for on in ["pad:ry+", "pad:up", "pad:left", "pad:north", "pad:start"] {
            assert!(far(&p, on) > 0.99, "{on} {:?}", now(&p));
        }
        assert!((far(&p, "pad:l2") - 0.5).abs() < 0.01 && now(&p).0.len() == 6);
        let by_cable = now(&p).0;
        let mut long = vec![0u8; 547];
        long[0] = 0x11;
        long[3..60].copy_from_slice(&r[1..58]);
        assert!(p.sony(&[0x11; 78]) && p.sony(&long) && now(&p).0 == by_cable);
    }

    #[test]
    fn an_xbox_one_is_read() {
        let mut p = Pad::new(0, "Xbox controller", Kind::Xbox);
        p.xbox(0x1000 | 1 | 0x200, [0, 255], [-32768, 32767, 900, 0]);
        for on in ["pad:south", "pad:up", "pad:r1", "pad:r2"] {
            assert_eq!(far(&p, on), 1.0, "{on}");
        }
        assert!(far(&p, "pad:lx-") > 0.5 && far(&p, "pad:ly+") > 0.5 && now(&p).0.len() == 6, "{:?}", now(&p));
        p.xbox(0, [0; 2], [0; 4]);
        assert!(now(&p).0.is_empty());
    }

    /// The list says of Sony's what their own reports say.
    #[test]
    fn known_ones_have_their_buttons_by_name() {
        let all = include_str!("../../assets/controllers.txt").lines().filter(|l| !l.starts_with('#')).collect::<Vec<_>>();
        assert!(all.len() > 800);
        for l in &all {
            let (v, p) = (u16::from_str_radix(&l[..4], 16).unwrap(), u16::from_str_radix(&l[4..8], 16).unwrap());
            let own = Layout::of(v, p).unwrap();
            assert_eq!(own.has.len(), l.split(',').count(), "{l}");
        }
        let l = Layout::of(0x054c, 0x0ce6);
        let mut p = Pad::new(0, "PS5 Controller", Kind::DualSense);
        p.read(&Raw { axes: vec![0.0, 0.0, 0.0, -1.0, 0.0, -1.0], hat: Some(3), buttons: vec![1, 9] }, l);
        for on in ["pad:south", "pad:start", "pad:right", "pad:down", "pad:ry+"] {
            assert!(far(&p, on) > 0.99, "{on} {:?}", now(&p));
        }
        assert!((far(&p, "pad:r2") - 0.5).abs() < 0.01 && far(&p, "pad:l2") == 0.0 && now(&p).0.len() == 6);
        // Its cross comes as a stick, and its triggers are turned round.
        let l = Layout::parse("Old|dpup:-a1,dpdown:+a1,lefttrigger:a2~,righttrigger:-a3,+rightx:b1,-rightx:b2,-righty:b3").unwrap();
        p = Pad::new(0, "Old", Kind::Other);
        p.read(&Raw { axes: vec![0.0, -1.0, 1.0, -0.5], hat: None, buttons: vec![2] }, Some(&l));
        assert!(far(&p, "pad:up") == 1.0 && far(&p, "pad:down") == 0.0 && far(&p, "pad:l2") == 0.0 && (far(&p, "pad:r2") - 0.5).abs() < 0.01 && far(&p, "pad:rx-") > 0.9);
        p.read(&Raw { axes: vec![0.0; 4], hat: None, buttons: vec![3] }, Some(&l));
        assert!(far(&p, "pad:ry+") > 0.9 && far(&p, "pad:rx-") == 0.0, "{:?}", now(&p));
    }

    #[test]
    fn one_that_is_not_known_has_numbers_and_its_first_stick() {
        let mut p = Pad::new(0, "USB Gamepad", Kind::Unknown);
        // A stick, another one, a trigger that rests at its lower end and a pedal that rests at its upper one.
        let mut raw = Raw { axes: vec![0.0, 0.0, 0.02, -1.0, 1.0], hat: None, buttons: vec![] };
        p.read(&raw, None);
        assert!(now(&p).0.is_empty(), "{:?}", now(&p));
        raw.buttons = vec![1];
        p.read(&raw, None);
        assert!(far(&p, "pad:b1") == 1.0 && far(&p, "pad:south") == 0.0 && now(&p).new_since(&Now::default()) == Some(Input::Pad(PadIn::Button(1))));
        let before = now(&p);
        (raw.axes[3], raw.axes[4]) = (0.8, 0.0);
        p.read(&raw, None);
        assert!((far(&p, "pad:a3*") - 0.9).abs() < 0.01 && (far(&p, "pad:a4*") - 0.5).abs() < 0.01 && now(&p).new_since(&before) == Input::parse("pad:a3*"));
        // The left stick drives without being asked for, up is up.
        (raw.axes[1], raw.axes[2], raw.hat) = (-1.0, -1.0, Some(2));
        p.read(&raw, None);
        assert!(far(&p, "pad:a2-") > 0.9 && far(&p, "pad:a2+") == 0.0 && far(&p, "pad:ly+") > 0.9);
        assert!(far(&p, "pad:right") == 1.0 && far(&p, "pad:left") == 0.0);
        assert_eq!(p.numbered(), vec![(PadIn::Axis(2, Way::Plus), Some(PadIn::Axis(2, Way::Minus))), (PadIn::Axis(3, Way::Whole), None), (PadIn::Axis(4, Way::Whole), None)]);
    }

    #[test]
    fn a_steering_wheel_steers_all_the_way_where_it_was_asked_to() {
        assert_eq!([whole(0x046d, 0xc29b, "G27 Racing Wheel", false), whole(0x046d, 0xc294, "", false), whole(0xfeed, 1, "Some Wheel", false), whole(0xfeed, 1, "USB Gamepad", false)], [Some(900.0), Some(200.0), Some(900.0), None]);
        let s = Shared::default();
        let mut p = Pad::new(1, "G27 Racing Wheel", Kind::Wheel);
        p.wheel = Some(900.0);
        // Turned by so many degrees, with both pedals on one axis.
        let turned = |p: &mut Pad, by: f32, pedals: f32| p.read(&Raw { axes: vec![by / 450.0, pedals, 0.0, 0.0], hat: None, buttons: vec![] }, None);
        turned(&mut p, 0.0, 0.0);
        let mut pads = Pads { s: s.clone(), set: Set::of(&serde_json::Value::Null), shaker: None, held: [None; 2], pairs: vec![] };
        let steers = |pads: &Pads, p: &Pad, what: &str| {
            s.put(p.clone());
            far(&pads.all()[0], what)
        };
        assert!(steers(&pads, &p, "pad:lx+") == 0.0 && now(&p).0.is_empty());
        // A quarter turn is all the way, and half of that is half: nothing is lost in the middle.
        for (by, is) in [(90.0, 1.0), (45.0, 0.5), (9.0, 0.1), (200.0, 1.0)] {
            turned(&mut p, by, 0.0);
            assert!((steers(&pads, &p, "pad:lx+") - is).abs() < 0.01, "{by}");
            turned(&mut p, -by, 0.0);
            assert!((steers(&pads, &p, "pad:lx-") - is).abs() < 0.01, "{by}");
        }
        // Another choice, and a wheel whose own program lets it turn less.
        pads.set.lock = 180.0;
        turned(&mut p, 90.0, -1.0);
        assert!((steers(&pads, &p, "pad:lx+") - 0.5).abs() < 0.01 && steers(&pads, &p, "pad:ly+") > 0.99);
        (pads.set.lock, pads.set.whole) = (90.0, Some(360.0));
        turned(&mut p, 225.0, 0.0);
        assert!((steers(&pads, &p, "pad:lx+") - 1.0).abs() < 0.01);
        turned(&mut p, 112.5, 0.0);
        assert!((steers(&pads, &p, "pad:lx+") - 0.5).abs() < 0.01);
        // It is kept.
        let mut v = serde_json::json!({ "other": 1 });
        pads.set.put(&mut v);
        assert!(Set::of(&v) == pads.set && v["other"] == 1);
        // Pedals that each have an axis of their own rest at its end: they don't drive it until they are chosen.
        let mut q = Pad::new(2, "G29", Kind::Wheel);
        q.wheel = Some(900.0);
        q.read(&Raw { axes: vec![0.0, 1.0, 1.0, 1.0], hat: None, buttons: vec![] }, None);
        assert!(now(&q).0.is_empty(), "{:?}", now(&q));
        q.read(&Raw { axes: vec![0.0, 0.0, 1.0, -1.0], hat: None, buttons: vec![] }, None);
        assert!((far(&q, "pad:a1*") - 0.5).abs() < 0.01 && far(&q, "pad:a3*") > 0.99 && far(&q, "pad:ly-") == 0.0);
        assert_eq!((q.numbered().len(), p.numbered().len()), (3, 2));
    }

    /// The names shown are those of the one in the hands, and one that lies there doesn't keep the window awake.
    #[test]
    fn the_one_used_last_comes_first() {
        let s = Shared::default();
        let [mut a, mut b] = [Pad::new(1, "a", Kind::Xbox), Pad::new(2, "b", Kind::DualSense)];
        (s.put(a.clone()), s.put(b.clone()));
        let pads = Pads { s: s.clone(), set: Set::of(&serde_json::Value::Null), shaker: None, held: [None; 2], pairs: vec![] };
        let first = || pads.all()[0].id;
        a.xbox(0x1000, [0; 2], [0; 4]);
        s.put(a.clone());
        assert_eq!(first(), 1);
        b.xbox(0x1000, [0; 2], [0; 4]);
        s.put(b.clone());
        assert_eq!(first(), 2);
        // Held as it was, or a little off the middle, isn't used.
        s.put(a.clone());
        a.xbox(0, [0; 2], [900, 0, 0, 0]);
        s.put(a);
        assert_eq!((first(), pads.all().len()), (2, 2));
        s.gone(2);
        assert_eq!((first(), pads.all().len()), (1, 1));
    }

    /// Without any controller too, it neither fails nor holds anything up.
    #[test]
    fn watching_starts_and_stops() {
        let p = Pads::watch(egui::Context::default());
        std::thread::sleep(std::time::Duration::from_millis(400));
        drop(p.all());
        p.pretend("dualsense r2=1 lx-=0.5");
        let all = p.all();
        assert!(all[0].kind == Kind::DualSense && far(&all[0], "pad:r2") == 1.0 && far(&all[0], "pad:lx-") > 0.3);
    }

    /// Says what is connected to this computer and what is pressed on it, for a few seconds.
    #[test]
    #[ignore = "needs somebody to look"]
    fn what_is_connected_here() {
        let p = Pads::watch(egui::Context::default());
        let mut said = String::new();
        for _ in 0..300 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let s: Vec<String> = p.all().iter().map(|q| format!("{} {:?} {:?} rests {:.2?}", q.name, q.kind, now(q).0, q.sticks)).collect();
            let s = format!("kept: {}; {}", p.kept(), s.join(" | "));
            if s != said {
                println!("{s}");
                said = s;
            }
        }
    }
}
