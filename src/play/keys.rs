//! What drives the motors: keys, the mouse and controllers, and how the model remembers it.
//!
//! In the model's file a motor has its own note right before its line, so that it goes along when the part is
//! moved, copied or removed: `0 !BRICKCRAFT PLAY own one=key:I,pad:up other=key:K,pad:down speed=0.8 let-go=back`
//! (a part with a motor on each side: `left: ... | right: ...`). `at=45@key:1;90@key:2` are angles it goes to. What drives the whole car is one line of the model:
//! `0 !BRICKCRAFT DRIVE ahead=key:T turned`. Only what differs from the start is written.

use crate::i18n::t;
use crate::ldraw::{Document, Line, SubModel, is_step};
use eframe::egui::Key;
use std::collections::HashMap;

pub const MOTOR: &str = "0 !BRICKCRAFT PLAY ";
const DRIVE: &str = "0 !BRICKCRAFT DRIVE ";

/// One thing to press, push or turn. A stick or the mouse has one for each way.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Input {
    Key(Key),
    Mouse(Mouse),
    Pad(PadIn),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Mouse {
    Left,
    Right,
    Middle,
    Back,
    Forward,
    WheelUp,
    WheelDown,
    /// How far the mouse is from the middle of the picture, that way.
    ToLeft,
    ToRight,
    ToTop,
    ToBottom,
}

/// Part of a controller, named by its place: the letters or signs on it differ.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PadIn {
    South,
    East,
    West,
    North,
    L1,
    R1,
    L2,
    R2,
    L3,
    R3,
    Select,
    Start,
    Guide,
    Up,
    Down,
    Left,
    Right,
    Stick(Stick, bool),
    /// Of a controller that isn't known: the number of a button, or of an axis and which way.
    Button(u16),
    Axis(u16, Way),
}

/// A stick to the right or up (`true`), or to the left or down.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Stick {
    LeftX,
    LeftY,
    RightX,
    RightY,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Way {
    Plus,
    Minus,
    /// From one end to the other, as a trigger that rests at its lower end.
    Whole,
}

/// Whose names a controller's buttons have.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Xbox,
    DualShock,
    DualSense,
    Nintendo,
    /// Another one whose buttons are known.
    Other,
    /// Only numbers are known of it.
    Unknown,
    /// The same, but it is a steering wheel.
    Wheel,
}

impl Kind {
    pub fn numbers(self) -> bool {
        matches!(self, Kind::Unknown | Kind::Wheel)
    }
}

use Mouse::*;
use PadIn as P;

const MOUSE: [(Mouse, &str, &str); 11] = [
    (Left, "left", "Left button"),
    (Right, "right", "Right button"),
    (Middle, "middle", "Middle button"),
    (Back, "back", "Back button"),
    (Forward, "forward", "Forward button"),
    (WheelUp, "wheel-up", "Wheel ↑"),
    (WheelDown, "wheel-down", "Wheel ↓"),
    (ToLeft, "x-", "Mouse ←"),
    (ToRight, "x+", "Mouse →"),
    (ToTop, "y+", "Mouse ↑"),
    (ToBottom, "y-", "Mouse ↓"),
];

/// In the file, on an Xbox one, on a PlayStation one, on Nintendo's and on others.
const PAD: [(PadIn, &str, [&str; 4]); 25] = [
    (P::South, "south", ["A", "Cross", "B", "A"]),
    (P::East, "east", ["B", "Circle", "A", "B"]),
    (P::West, "west", ["X", "Square", "Y", "X"]),
    (P::North, "north", ["Y", "Triangle", "X", "Y"]),
    (P::L1, "l1", ["LB", "L1", "L", "L1"]),
    (P::R1, "r1", ["RB", "R1", "R", "R1"]),
    (P::L2, "l2", ["LT", "L2", "ZL", "L2"]),
    (P::R2, "r2", ["RT", "R2", "ZR", "R2"]),
    (P::L3, "l3", ["Left stick in", "L3", "Left stick in", "L3"]),
    (P::R3, "r3", ["Right stick in", "R3", "Right stick in", "R3"]),
    (P::Select, "select", ["View", "Share", "-", "Select"]),
    (P::Start, "start", ["Menu", "Options", "+", "Start"]),
    (P::Guide, "guide", ["Xbox", "PS", "Home", "Home"]),
    (P::Up, "up", ["D-pad ↑"; 4]),
    (P::Down, "down", ["D-pad ↓"; 4]),
    (P::Left, "left", ["D-pad ←"; 4]),
    (P::Right, "right", ["D-pad →"; 4]),
    (P::Stick(Stick::LeftX, false), "lx-", ["Left stick ←"; 4]),
    (P::Stick(Stick::LeftX, true), "lx+", ["Left stick →"; 4]),
    (P::Stick(Stick::LeftY, true), "ly+", ["Left stick ↑"; 4]),
    (P::Stick(Stick::LeftY, false), "ly-", ["Left stick ↓"; 4]),
    (P::Stick(Stick::RightX, false), "rx-", ["Right stick ←"; 4]),
    (P::Stick(Stick::RightX, true), "rx+", ["Right stick →"; 4]),
    (P::Stick(Stick::RightY, true), "ry+", ["Right stick ↑"; 4]),
    (P::Stick(Stick::RightY, false), "ry-", ["Right stick ↓"; 4]),
];

impl Input {
    /// As it is written in the model: `key:W`, `mouse:left`, `pad:r2`.
    pub fn text(&self) -> String {
        let way = |w: Way| match w {
            Way::Plus => "+",
            Way::Minus => "-",
            Way::Whole => "*",
        };
        match self {
            Input::Key(k) => format!("key:{}", k.name()),
            Input::Mouse(m) => format!("mouse:{}", MOUSE.iter().find(|x| x.0 == *m).unwrap().1),
            Input::Pad(P::Button(n)) => format!("pad:b{n}"),
            Input::Pad(P::Axis(n, w)) => format!("pad:a{n}{}", way(*w)),
            Input::Pad(p) => format!("pad:{}", PAD.iter().find(|x| x.0 == *p).unwrap().1),
        }
    }

    pub fn parse(s: &str) -> Option<Input> {
        let (kind, name) = s.split_once(':')?;
        match kind {
            "key" => Key::from_name(name).map(Input::Key),
            "mouse" => MOUSE.iter().find(|x| x.1 == name).map(|x| Input::Mouse(x.0)),
            "pad" => {
                if let Some(x) = PAD.iter().find(|x| x.1 == name) {
                    return Some(Input::Pad(x.0));
                }
                if let Some(n) = name.strip_prefix('b') {
                    return n.parse().ok().map(|n| Input::Pad(P::Button(n)));
                }
                let (n, w) = name.split_at_checked(name.len().checked_sub(1)?)?;
                let w = match w {
                    "+" => Way::Plus,
                    "-" => Way::Minus,
                    "*" => Way::Whole,
                    _ => return None,
                };
                n.strip_prefix('a').and_then(|n| n.parse().ok()).map(|n| Input::Pad(P::Axis(n, w)))
            }
            _ => None,
        }
    }

    /// As it is called on the person's own keyboard, mouse or controller.
    pub fn name(&self, kind: Kind) -> String {
        match self {
            // (the signs egui has for these are in no font here)
            Input::Key(Key::ArrowLeft) => "←".into(),
            Input::Key(Key::ArrowRight) => "→".into(),
            Input::Key(Key::ArrowUp) => "↑".into(),
            Input::Key(Key::ArrowDown) => "↓".into(),
            Input::Key(k) => t(k.symbol_or_name()).to_string(),
            Input::Mouse(m) => t(MOUSE.iter().find(|x| x.0 == *m).unwrap().2).to_string(),
            Input::Pad(P::Button(n)) => format!("{} {}", t("Button"), n + 1),
            Input::Pad(P::Axis(n, w)) => {
                let way = match w {
                    Way::Plus => " +",
                    Way::Minus => " -",
                    Way::Whole => "",
                };
                format!("{} {}{way}", t("Axis"), n + 1)
            }
            Input::Pad(P::Select) if kind == Kind::DualSense => t("Create").to_string(),
            Input::Pad(P::Stick(s @ (Stick::LeftX | Stick::LeftY), up)) if kind == Kind::Wheel => {
                t(match (s, up) {
                    (Stick::LeftX, false) => "Wheel ←",
                    (Stick::LeftX, true) => "Wheel →",
                    (_, true) => "Accelerator",
                    _ => "Brake pedal",
                })
                .to_string()
            }
            Input::Pad(p) => {
                let of = match kind {
                    Kind::Xbox => 0,
                    Kind::DualShock | Kind::DualSense => 1,
                    Kind::Nintendo => 2,
                    Kind::Other | Kind::Unknown | Kind::Wheel => 3,
                };
                t(PAD.iter().find(|x| x.0 == *p).unwrap().2[of]).to_string()
            }
        }
    }

    pub fn pad(&self) -> bool {
        matches!(self, Input::Pad(_))
    }

    /// Whether it can be pushed by degrees: a stick, a trigger, an axis or the place of the mouse.
    pub fn by_degrees(&self) -> bool {
        matches!(self, Input::Mouse(ToLeft | ToRight | ToTop | ToBottom) | Input::Pad(P::Stick(..) | P::Axis(..) | P::L2 | P::R2))
    }

    /// Whether a controller of this kind has it.
    pub fn on(&self, kind: Kind) -> bool {
        match self {
            Input::Pad(P::Button(_) | P::Axis(..)) => kind.numbers(),
            // (of one that isn't known only its first stick and its cross are)
            Input::Pad(P::Stick(Stick::LeftX | Stick::LeftY, _) | P::Up | P::Down | P::Left | P::Right) => true,
            Input::Pad(_) => !kind.numbers(),
            _ => false,
        }
    }

    /// The other way of the same stick, or of the mouse.
    pub fn opposite(&self) -> Option<Input> {
        let back = |w: Way| match w {
            Way::Plus => Some(Way::Minus),
            Way::Minus => Some(Way::Plus),
            Way::Whole => None,
        };
        Some(match *self {
            Input::Mouse(ToLeft) => Input::Mouse(ToRight),
            Input::Mouse(ToRight) => Input::Mouse(ToLeft),
            Input::Mouse(ToTop) => Input::Mouse(ToBottom),
            Input::Mouse(ToBottom) => Input::Mouse(ToTop),
            Input::Mouse(WheelUp) => Input::Mouse(WheelDown),
            Input::Mouse(WheelDown) => Input::Mouse(WheelUp),
            Input::Pad(P::Stick(s, up)) => Input::Pad(P::Stick(s, !up)),
            Input::Pad(P::Axis(n, w)) => Input::Pad(P::Axis(n, back(w)?)),
            Input::Pad(P::Up) => Input::Pad(P::Down),
            Input::Pad(P::Down) => Input::Pad(P::Up),
            Input::Pad(P::Left) => Input::Pad(P::Right),
            Input::Pad(P::Right) => Input::Pad(P::Left),
            _ => return None,
        })
    }
}

/// A stick, a trigger or the like: what pushes one way, and what the other if there is such a thing.
pub type Axis = (Input, Option<Input>);

/// All that can be pushed by degrees: on a controller of this kind and its numbered ones, and with the mouse.
pub fn axes(kind: Kind, numbered: &[(PadIn, Option<PadIn>)]) -> Vec<Axis> {
    let stick = |s| (P::Stick(s, true), Some(P::Stick(s, false)));
    let mut all = vec![stick(Stick::LeftY), stick(Stick::LeftX), stick(Stick::RightY), stick(Stick::RightX), (P::R2, Some(P::L2)), (P::R2, None), (P::L2, None)];
    all.extend(numbered);
    let pads = all.into_iter().map(|(a, b)| (Input::Pad(a), b.map(Input::Pad))).filter(|a| a.0.on(kind));
    pads.chain([(Input::Mouse(ToTop), Some(Input::Mouse(ToBottom))), (Input::Mouse(ToRight), Some(Input::Mouse(ToLeft)))]).collect()
}

/// Its name with both of its ways: `Left stick ↑ ↓`, `R2, L2`.
pub fn axis_name(a: Axis, kind: Kind) -> String {
    if matches!((kind, a.0), (Kind::Wheel, Input::Pad(P::Stick(Stick::LeftY, _)))) {
        return t("Both pedals").to_string();
    }
    let one = a.0.name(kind);
    match a.1.map(|b| (b, b.name(kind))) {
        None => one,
        Some((b, name)) if a.0.opposite() == Some(b) => format!("{one} {}", name.rsplit(' ').next().unwrap_or("")),
        Some((_, name)) => format!("{one}, {name}"),
    }
}

pub fn list(s: &str) -> Vec<Input> {
    s.split(',').filter_map(Input::parse).collect()
}

fn listed(v: &[Input]) -> String {
    v.iter().map(Input::text).collect::<Vec<_>>().join(",")
}

/// What is pressed now and how far (0 to 1).
#[derive(Clone, Default, Debug)]
pub struct Now(pub HashMap<Input, f64>);

impl Now {
    pub fn add(&mut self, i: Input, far: f64) {
        let x = self.0.entry(i).or_insert(0.0);
        *x = x.max(far.clamp(0.0, 1.0));
    }

    pub fn of(&self, any: &[Input]) -> f64 {
        any.iter().filter_map(|i| self.0.get(i)).fold(0.0, |a, b| a.max(*b))
    }

    /// The one pushed far that was not at `before`.
    pub fn new_since(&self, before: &Now) -> Option<Input> {
        self.0.iter().filter(|(i, x)| **x > 0.6 && before.of(&[**i]) < 0.4).max_by(|a, b| a.1.total_cmp(b.1)).map(|x| *x.0)
    }
}

/// What drives the whole car.
#[derive(Clone, PartialEq, Debug)]
pub struct Drive {
    /// Ahead, back, left, right, the brake and the clutch.
    pub by: [Vec<Input>; 6],
    /// The same for the second of two players.
    pub second: [Vec<Input>; 6],
    /// Its other end is the front.
    pub turned: bool,
    /// The project is realistic: motors need power (`wiring`), and cables can tear.
    pub real: bool,
}

pub const WAYS: [&str; 6] = ["ahead", "back", "left", "right", "brake", "clutch"];

impl Default for Drive {
    fn default() -> Drive {
        let by = ["key:W,key:ArrowUp,pad:r2,pad:ly+", "key:S,key:ArrowDown,pad:l2,pad:ly-", "key:A,key:ArrowLeft,pad:lx-", "key:D,key:ArrowRight,pad:lx+", "key:Space,pad:south", "key:Q,pad:east"];
        let second = ["key:ArrowUp,pad:r2,pad:ly+", "key:ArrowDown,pad:l2,pad:ly-", "key:ArrowLeft,pad:lx-", "key:ArrowRight,pad:lx+", "key:0,key:/,pad:south", "key:;,pad:east"];
        Drive { by: by.map(list), second: second.map(list), turned: false, real: false }
    }
}

impl Drive {
    /// Those of the first (0) or the second player (1).
    pub fn of(&self, who: usize) -> &[Vec<Input>; 6] {
        if who == 0 { &self.by } else { &self.second }
    }

    pub fn of_mut(&mut self, who: usize) -> &mut [Vec<Input>; 6] {
        if who == 0 { &mut self.by } else { &mut self.second }
    }

    fn text(&self) -> String {
        let plain = Drive::default();
        let mut out: Vec<String> = (0..WAYS.len()).filter(|k| self.by[*k] != plain.by[*k]).map(|k| format!("{}={}", WAYS[k], listed(&self.by[k]))).collect();
        out.extend((0..WAYS.len()).filter(|k| self.second[*k] != plain.second[*k]).map(|k| format!("second-{}={}", WAYS[k], listed(&self.second[k]))));
        out.extend(self.turned.then(|| "turned".to_string()));
        out.extend(self.real.then(|| "realistic".to_string()));
        out.join(" ")
    }

    fn parse(s: &str) -> Drive {
        let mut d = Drive::default();
        for w in s.split_whitespace() {
            match w.split_once('=') {
                Some((k, v)) => {
                    let (who, k) = k.strip_prefix("second-").map_or((0, k), |k| (1, k));
                    if let Some(k) = WAYS.iter().position(|x| *x == k) {
                        d.of_mut(who)[k] = list(v);
                    }
                }
                None => {
                    d.turned |= w == "turned";
                    d.real |= w == "realistic";
                }
            }
        }
        d
    }
}

/// What happens when its key is let go.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LetGo {
    /// A motor stops, a servo stays where it is.
    #[default]
    Stays,
    /// A servo goes back to where it began.
    Back,
    /// A motor runs until the key is pressed again, a servo goes on to its end.
    GoesOn,
}

/// What was chosen for one motor.
#[derive(Clone, PartialEq, Debug)]
pub struct Own {
    /// It doesn't listen to what drives the car, but to its own keys.
    pub own: bool,
    /// For one way and the other, where they were chosen.
    pub by: [Option<Vec<Input>>; 2],
    /// The same for the second of two players.
    pub second: [Option<Vec<Input>>; 2],
    /// How much of its speed, or of the way it steers, it uses.
    pub speed: f64,
    pub turned: bool,
    pub let_go: LetGo,
    /// From where to where a servo turns (degrees on its dial).
    pub from: Option<f64>,
    pub to: Option<f64>,
    /// Angles that it goes to when their keys are pressed.
    pub spots: Vec<Spot>,
}

/// An angle (degrees: on a servo's dial, or from how a motor is built), and the keys that turn it there.
#[derive(Clone, PartialEq, Debug)]
pub struct Spot {
    pub at: f64,
    pub by: Vec<Input>,
    pub second: Vec<Input>,
}

/// The most of them for one motor.
pub const SPOTS: usize = 12;

impl Default for Own {
    fn default() -> Own {
        Own { own: false, by: [None, None], second: [None, None], speed: 1.0, turned: false, let_go: LetGo::Stays, from: None, to: None, spots: vec![] }
    }
}

/// How slow a motor can be made.
pub const SLOWEST: f64 = 0.05;

impl Own {
    /// The keys chosen by the first (0) or the second player (1).
    pub fn of(&self, who: usize) -> &[Option<Vec<Input>>; 2] {
        if who == 0 { &self.by } else { &self.second }
    }

    pub fn of_mut(&mut self, who: usize) -> &mut [Option<Vec<Input>>; 2] {
        if who == 0 { &mut self.by } else { &mut self.second }
    }

    pub fn text(&self) -> String {
        let mut out = Vec::new();
        out.extend(self.own.then(|| "own".to_string()));
        for (name, by) in ["one", "other"].iter().zip(&self.by) {
            out.extend(by.as_ref().map(|v| format!("{name}={}", listed(v))));
        }
        for (name, by) in ["one2", "other2"].iter().zip(&self.second) {
            out.extend(by.as_ref().map(|v| format!("{name}={}", listed(v))));
        }
        if (self.speed - 1.0).abs() > 0.001 {
            out.push(format!("speed={:.2}", self.speed));
        }
        out.extend(self.turned.then(|| "turned".to_string()));
        match self.let_go {
            LetGo::Stays => {}
            LetGo::Back => out.push("let-go=back".into()),
            LetGo::GoesOn => out.push("let-go=goes-on".into()),
        }
        out.extend(self.from.map(|x| format!("from={x:.0}")));
        out.extend(self.to.map(|x| format!("to={x:.0}")));
        if !self.spots.is_empty() {
            out.push(format!("at={}", self.spots.iter().map(|s| format!("{:.0}@{}", s.at, listed(&s.by))).collect::<Vec<_>>().join(";")));
        }
        if self.spots.iter().any(|s| !s.second.is_empty()) {
            out.push(format!("at2={}", self.spots.iter().map(|s| listed(&s.second)).collect::<Vec<_>>().join(";")));
        }
        out.join(" ")
    }

    pub fn parse(s: &str) -> Own {
        let mut o = Own::default();
        let num = |v: &str| v.parse::<f64>().ok().filter(|x| x.is_finite());
        for w in s.split_whitespace() {
            match w.split_once('=') {
                Some(("one", v)) => o.by[0] = Some(list(v)),
                Some(("other", v)) => o.by[1] = Some(list(v)),
                Some(("one2", v)) => o.second[0] = Some(list(v)),
                Some(("other2", v)) => o.second[1] = Some(list(v)),
                Some(("speed", v)) => o.speed = num(v).map_or(1.0, |x| x.clamp(SLOWEST, 1.0)),
                Some(("let-go", v)) => {
                    o.let_go = match v {
                        "back" => LetGo::Back,
                        "goes-on" => LetGo::GoesOn,
                        _ => LetGo::Stays,
                    }
                }
                Some(("from", v)) => o.from = num(v),
                Some(("to", v)) => o.to = num(v),
                Some(("at", v)) => o.spots = v.split(';').filter_map(|s| s.split_once('@')).filter_map(|(at, by)| Some(Spot { at: num(at)?, by: list(by), second: vec![] })).take(SPOTS).collect(),
                Some(("at2", v)) => o.spots.iter_mut().zip(v.split(';')).for_each(|(s, v)| s.second = list(v)),
                _ => {
                    o.own |= w == "own";
                    o.turned |= w == "turned";
                }
            }
        }
        o
    }

    /// Of the motors of one part: those that turn a wheel of it have its side before them.
    pub fn read(note: Option<&str>, side: Option<&str>) -> Own {
        let parts = note.unwrap_or("").split('|').map(str::trim);
        let of = |s: &'_ str| ["left", "right"].iter().find_map(|w| s.strip_prefix(w)?.strip_prefix(':').map(|r| (*w, r.to_string())));
        parts.into_iter().map(|s| of(s).map_or((None, s.to_string()), |(w, r)| (Some(w), r))).find(|x| x.0 == side).map_or(Own::default(), |x| Own::parse(&x.1))
    }

    /// The note of a part with these motors, or none when nothing was chosen.
    pub fn write(all: &[(Option<&str>, &Own)]) -> Option<String> {
        let one = |(side, o): &(Option<&str>, &Own)| Some(o.text()).filter(|s| !s.is_empty()).map(|s| side.map_or(s.clone(), |w| format!("{w}: {s}")));
        let out: Vec<String> = all.iter().filter_map(one).collect();
        (!out.is_empty()).then(|| out.join(" | "))
    }
}

impl Document {
    fn drive_line(&self, sm: &SubModel) -> Option<usize> {
        (sm.start..sm.end).find(|i| matches!(&self.lines[*i], Line::Raw(r) if r.starts_with(DRIVE)))
    }

    pub fn drive(&self, sm: &SubModel) -> Drive {
        match self.drive_line(sm).map(|i| &self.lines[i]) {
            Some(Line::Raw(r)) => Drive::parse(&r[DRIVE.len()..]),
            _ => Drive::default(),
        }
    }

    /// Whether anything had to be written.
    pub fn set_drive(&mut self, sm: &SubModel, d: &Drive) -> bool {
        if self.drive(sm) == *d {
            return false;
        }
        let text = d.text();
        match (self.drive_line(sm), text.is_empty()) {
            (Some(i), true) => drop(self.lines.remove(i)),
            (Some(i), false) => self.lines[i] = Line::Raw(format!("{DRIVE}{text}")),
            (None, _) => {
                let first = (sm.start..sm.end).find(|i| match &self.lines[*i] {
                    Line::Part(_) => true,
                    Line::Raw(r) => is_step(r),
                });
                let at = first.unwrap_or_else(|| self.insert_index(sm, usize::MAX));
                self.lines.insert(at, Line::Raw(format!("{DRIVE}{text}")));
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_that_can_be_pressed_is_written_and_read_back() {
        let mut all: Vec<Input> = Key::ALL.iter().map(|k| Input::Key(*k)).collect();
        all.extend(MOUSE.iter().map(|m| Input::Mouse(m.0)));
        all.extend(PAD.iter().map(|p| Input::Pad(p.0)));
        all.extend([P::Button(12), P::Axis(3, Way::Whole), P::Axis(0, Way::Minus)].map(Input::Pad));
        for i in &all {
            let s = i.text();
            assert_eq!(Input::parse(&s), Some(*i), "{s}");
            assert!(!s.contains([' ', ',', '=', '|']) && !i.name(Kind::Xbox).is_empty(), "{s}");
            assert_eq!(i.opposite().and_then(|o| o.opposite()), i.opposite().map(|_| *i), "{s}");
        }
        for bad in ["", "key", "key:", "pad:", "pad:a", "pad:a+", "pad:a3", "pad:b", "pad:bx", "pad:é", "mouse:up", "foot:left"] {
            assert_eq!(Input::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn buttons_are_called_as_on_the_controller() {
        let name = |p: PadIn, k: Kind| Input::Pad(p).name(k);
        assert_eq!((name(P::South, Kind::Xbox), name(P::South, Kind::DualShock), name(P::South, Kind::Nintendo)), ("A".into(), "Cross".into(), "B".into()));
        assert_eq!((name(P::Select, Kind::DualShock), name(P::Select, Kind::DualSense)), ("Share".into(), "Create".into()));
        assert_eq!((name(P::R2, Kind::Xbox), name(P::R2, Kind::DualSense), name(P::Button(4), Kind::Unknown)), ("RT".into(), "R2".into(), "Button 5".into()));
    }

    #[test]
    fn sticks_and_triggers_have_names_for_both_ways() {
        let names = |k: Kind, n: &[(PadIn, Option<PadIn>)]| axes(k, n).into_iter().map(|a| axis_name(a, k)).collect::<Vec<_>>();
        assert_eq!(names(Kind::DualSense, &[]), ["Left stick ↑ ↓", "Left stick → ←", "Right stick ↑ ↓", "Right stick → ←", "R2, L2", "R2", "L2", "Mouse ↑ ↓", "Mouse → ←"]);
        // One that isn't known has its first stick and numbers.
        let n = [(P::Axis(2, Way::Plus), Some(P::Axis(2, Way::Minus))), (P::Axis(5, Way::Whole), None)];
        assert_eq!(names(Kind::Unknown, &n), ["Left stick ↑ ↓", "Left stick → ←", "Axis 3 + -", "Axis 6", "Mouse ↑ ↓", "Mouse → ←"]);
        assert!(axes(Kind::Xbox, &[]).iter().all(|a| a.0.by_degrees() && a.1.is_none_or(|b| b.by_degrees())) && !Input::Pad(P::Up).by_degrees());
    }

    #[test]
    fn only_what_was_chosen_is_written() {
        assert_eq!((Own::default().text(), Drive::default().text()), (String::new(), String::new()));
        let mut o = Own { own: true, speed: 0.5, turned: true, let_go: LetGo::Back, from: Some(-40.0), to: Some(35.0), ..Own::default() };
        o.by = [Some(list("key:I,pad:up")), Some(vec![])];
        assert_eq!(o.text(), "own one=key:I,pad:up other= speed=0.50 turned let-go=back from=-40 to=35");
        assert_eq!(Own::parse(&o.text()), o);
        o.spots = vec![Spot { at: 45.0, by: list("key:1,pad:up"), second: vec![] }, Spot { at: -90.0, by: vec![], second: vec![] }];
        assert!(o.text().ends_with(" to=35 at=45@key:1,pad:up;-90@"), "{}", o.text());
        assert_eq!(Own::parse(&o.text()), o);
        assert!(Own::parse("at=@;x@key:I;45;nan@key:I").spots.is_empty());
        // Nonsense, and what a later version may add, is passed over.
        assert_eq!(Own::parse("own speed=fast from=nan one=key:Nope,key:I flies wings=2"), Own { own: true, by: [Some(list("key:I")), None], ..Own::default() });
        let mut d = Drive { turned: true, ..Drive::default() };
        d.by[4] = list("key:B");
        assert_eq!((d.text().as_str(), Drive::parse(&d.text())), ("brake=key:B turned", d));
        let plain = Drive::default();
        assert!(plain.by.iter().chain(&plain.second).all(|b| b.len() > 1), "{plain:?}");
        let d = Drive { by: { let mut b = plain.by.clone(); b[5] = list("key:X"); b }, ..plain };
        assert_eq!((d.text().as_str(), Drive::parse(&d.text())), ("clutch=key:X", d));
        // What the second of two players chose.
        o.second = [None, Some(list("key:8"))];
        o.spots[1].second = list("key:9");
        assert!(o.text().contains(" other2=key:8 ") && o.text().ends_with(" at2=;key:9"), "{}", o.text());
        assert_eq!(Own::parse(&o.text()), o);
        let mut d = Drive::default();
        d.second[0] = list("key:Home");
        assert_eq!((d.text().as_str(), Drive::parse(&d.text())), ("second-ahead=key:Home", d));
        // A part with a motor on each side.
        let plain = Own::default();
        let both = Own::write(&[(Some("left"), &plain), (Some("right"), &o)]).unwrap();
        assert!(both.starts_with("right: own "));
        assert_eq!((Own::read(Some(&both), Some("left")), Own::read(Some(&both), Some("right")), Own::read(Some(&both), None)), (plain.clone(), o, plain.clone()));
        assert_eq!(Own::write(&[(None, &plain)]), None);
    }

    #[test]
    fn the_model_keeps_them_with_the_part() {
        let part = "1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat";
        let src = format!("0 Car\n0 Name: car.ldr\n0 !BRICKCRAFT DRIVE brake=key:B\n0 !BRICKCRAFT PLAY own one=key:T\n0 !BRICKCRAFT GLUE 1\n{part}\n0 !BRICKCRAFT PLAY loose\n0 STEP\n{part}\n");
        let mut doc = Document::parse(src.as_bytes());
        assert_eq!(String::from_utf8(doc.serialize()).unwrap(), src, "as it was");
        let sm = doc.submodels()[0].clone();
        let at: Vec<usize> = doc.parts_with_steps(&sm).iter().map(|p| p.0).collect();
        let p = doc.part(at[0]).unwrap();
        assert_eq!((p.play.as_deref(), p.glue), (Some("own one=key:T"), Some(1)));
        assert_eq!(doc.part(at[1]).unwrap().play, None, "a note before a step is no part's");
        assert_eq!(doc.drive(&sm).by[4], list("key:B"));
        // The way it was at first leaves no line behind, and a new one comes before the parts.
        assert!(doc.set_drive(&sm, &Drive::default()));
        let sm = doc.submodels()[0].clone();
        assert!(!doc.set_drive(&sm, &Drive::default()));
        assert!(!String::from_utf8(doc.serialize()).unwrap().contains("DRIVE"));
        assert!(doc.set_drive(&sm, &Drive { turned: true, ..Drive::default() }));
        assert!(String::from_utf8(doc.serialize()).unwrap().starts_with("0 Car\n0 Name: car.ldr\n0 !BRICKCRAFT DRIVE turned\n0 !BRICKCRAFT PLAY own"));
    }
}
