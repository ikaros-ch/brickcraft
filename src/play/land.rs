//! Ground that isn't level: hills, ditches, roads and pads of LEGO plates, and what is built on them. The off-road course
//! and the showroom are such lands, and so is every playground that an AI assistant makes.
//!
//! A land is a list of what it is made of, in the order it is done (`assets/playground-guide.md` tells it all). In a model
//! it is kept with the line of its item, each on a line of its own after `LINE`. Places are [ahead, right] in studs from
//! its middle, heights are plates, and turns are degrees to the right.

use super::bricks::{cloud, hash, What};
use super::machines::{self, Site};
use super::track;
use crate::motion::machines::Kind as Machine;
use crate::motion::things::{Kerbs, Turf};
use crate::render::{Hills, Lot, Mosaic, ABOVE, LEFT, LIES, STUD};
use glam::{DQuat, DVec2, DVec3};
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::f64::consts::TAU;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Each line of a land in a model.
pub const LINE: &str = "0 !BRICKCRAFT FLOOR > ";
/// The most studs along a side, and how many there can be in all.
const LONG: f64 = 1600.0;
const ROOM: f64 = 1_500_000.0;
/// The highest it can be, and how many plates it can rise from one stud to the next.
const TALL: f64 = 500.0;
const STEEP: i32 = 2;
/// The most things that can be built on it, and the most machines.
const MOST: usize = 1500;
const MACHINES: usize = 12;
/// How high a lift goes at least and at most (plates).
const LIFTS: [f64; 2] = [30.0, 600.0];

// ---------------------------------------------------------------- what it is made of

#[derive(Clone, Copy, PartialEq, Debug)]
enum Laid {
    Studs,
    Tiles,
    /// Some of both.
    Mixed,
    /// Squares of two colours.
    Checks,
    Planks,
}

/// What the ground is covered with.
#[derive(Clone, PartialEq, Debug)]
pub struct Paint {
    colours: Vec<u32>,
    laid: Laid,
    /// How many studs a square of `Checks` has.
    every: usize,
    /// Its number in `things::GRIPS`, and what is seen of the plates under it (`UNDER` in `mosaic.wgsl`).
    grip: u8,
    under: u8,
}

type Named = (&'static str, &'static [u32], Laid, u8, u8);
const PAINTS: [Named; 17] = [
    ("grass", &[288, 2, 2, 10, 330], Laid::Studs, 1, 1),
    ("dry", &[330, 330, 28, 19, 28], Laid::Studs, 1, 1),
    ("earth", &[70, 28, 84, 70], Laid::Studs, 2, 1),
    ("dirt", &[28, 84, 28, 19], Laid::Mixed, 2, 1),
    ("sand", &[19, 19, 28, 19], Laid::Mixed, 3, 3),
    ("gravel", &[72, 71, 8, 71, 72], Laid::Mixed, 3, 2),
    ("rock", &[72, 8, 71, 72], Laid::Studs, 2, 2),
    ("mud", &[308, 70, 308], Laid::Mixed, 4, 1),
    ("water", &[1, 73, 1], Laid::Tiles, 4, 2),
    ("snow", &[15, 15, 151, 15], Laid::Studs, 3, 4),
    ("ice", &[212, 151, 15, 212], Laid::Tiles, 5, 4),
    ("lava", &[4, 25, 191, 25], Laid::Tiles, 2, 5),
    ("asphalt", &[72, 72, 8], Laid::Tiles, 2, 2),
    ("concrete", &[71, 71, 151], Laid::Tiles, 2, 2),
    ("wood", &[84, 70, 84, 28], Laid::Planks, 2, 1),
    ("marble", &[15, 151, 15], Laid::Tiles, 2, 4),
    ("black", &[0, 0, 72], Laid::Tiles, 2, 5),
];

impl Paint {
    /// Whether it is laid as nature would.
    fn wild(&self) -> bool {
        matches!(self.laid, Laid::Mixed | Laid::Studs) || self.under == 2 && self.grip == 4
    }

    pub fn names() -> String {
        PAINTS.map(|p| p.0).join(", ")
    }

    fn named(name: &str) -> Option<Paint> {
        PAINTS.iter().find(|p| p.0 == name).map(|p| Paint { colours: p.1.to_vec(), laid: p.2, every: 4, grip: p.3, under: p.4 })
    }

    fn read(v: &Value) -> Result<Paint, String> {
        let plain = |colours: Vec<u32>| Paint { colours, laid: Laid::Tiles, every: 4, grip: 2, under: 0 };
        match v {
            Value::String(s) => Paint::named(s).ok_or_else(|| format!("there is no paint {s:?}: {}, or a colour's number", Paint::names())),
            Value::Number(n) => Ok(plain(vec![n.as_u64().ok_or("a colour is a whole number, e.g. 72")? as u32])),
            Value::Object(m) => {
                let r = Read::new("paint", m);
                let mut p = match r.text("like")? {
                    Some(n) => Paint::read(&json!(n))?,
                    None => plain(vec![71]),
                };
                if let Some(c) = m.get("colours") {
                    r.uses("colours");
                    p.colours = c.as_array().map(|a| a.iter().filter_map(Value::as_u64).map(|c| c as u32).collect()).filter(|c: &Vec<u32>| !c.is_empty()).ok_or("paint: colours is a list of colour numbers, e.g. [72, 71]")?;
                }
                if let Some(l) = r.text("laid")? {
                    p.laid = match l.as_str() {
                        "studs" => Laid::Studs,
                        "tiles" => Laid::Tiles,
                        "mixed" => Laid::Mixed,
                        "checks" => Laid::Checks,
                        "planks" => Laid::Planks,
                        _ => return Err(format!("paint: laid is studs, tiles, mixed, checks or planks, not {l:?}")),
                    };
                }
                p.every = r.num("every", Some(4.0), 1.0, 64.0)? as usize;
                r.done()?;
                Ok(p)
            }
            _ => Err(format!("a paint is one of {}, a colour's number, or {{\"colours\": [72, 71], \"laid\": \"checks\", \"every\": 4}}", Paint::names())),
        }
    }
}

/// Where something is on the ground: its middle (to the side, back), half its size, and how it is turned.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Area {
    at: DVec2,
    half: DVec2,
    yaw: f64,
    round: bool,
}

impl Area {
    /// A place seen from it, as parts of its half size.
    fn own(&self, p: DVec2) -> DVec2 {
        let (d, (s, c)) = (p - self.at, self.yaw.sin_cos());
        DVec2::new(d.x * c - d.y * s, d.x * s + d.y * c)
    }

    /// How far a place is beyond its edge (less than 0: in it).
    fn off(&self, p: DVec2) -> f64 {
        let q = self.own(p);
        if self.round {
            return ((q / self.half).length() - 1.0) * self.half.min_element();
        }
        let d = q.abs() - self.half;
        d.max(DVec2::ZERO).length() + d.max_element().min(0.0)
    }

    /// The cells that it reaches with so much around it.
    fn cells(&self, g: &Grid, more: f64) -> [usize; 4] {
        g.cells(self.at, self.half.length() + more)
    }
}

/// A line over the ground with how high it is where that was said.
#[derive(Clone, PartialEq, Debug)]
struct Path {
    at: Vec<(DVec2, Option<f64>)>,
    closed: bool,
    half: f64,
}

/// One thing the ground is made of or that stands on it.
#[derive(Clone, PartialEq, Debug)]
enum Piece {
    Hill { on: Area, high: f64, flat: f64, paint: Option<Paint> },
    Ridge { path: Path, high: f64, paint: Option<Paint> },
    Level { on: Area, high: f64, soft: f64, paint: Option<Paint> },
    Rough { on: Area, high: f64, grain: f64, seed: i64 },
    Waves { on: Area, high: f64, every: f64 },
    /// Rises along the way it is turned, and ends there.
    /// `even`: as steep everywhere, or else it begins gently.
    Jump { on: Area, high: f64, even: bool, paint: Option<Paint> },
    Paint { on: Area, paint: Paint },
    Line { path: Path, paint: Paint },
    Road { path: Path, soft: f64, rough: f64, lap: bool, paint: Paint, edge: Option<Paint> },
    /// `firm`: it stays whole whatever hits it.
    Stand { what: Stuff, at: DVec2, yaw: f64, up: f64, firm: bool },
    Row { what: Stuff, path: Path, every: f64, up: f64 },
    Scatter { of: Vec<Stuff>, on: Option<Area>, count: usize, seed: i64, clear: f64 },
    Start { at: DVec2, yaw: f64 },
    /// `high`: how high a lift goes (plates).
    Machine { kind: Machine, size: usize, high: f64, at: DVec2, yaw: f64 },
}

/// Something that is built of parts.
#[derive(Clone, PartialEq, Debug)]
pub enum Stuff {
    What(What, usize),
    /// A block of bricks: how wide and deep it is (studs), how many bricks high, the colours of its rows from below, and
    /// what lies on top of it. How strongly its bricks shine.
    Block { size: [usize; 2], rows: usize, colours: Vec<u32>, top: Option<u32>, glow: f32 },
    /// Letters of bricks: how many studs a point of them has, their colour and that behind them, and, for a gate, how
    /// far apart its towers are. How strongly the letters shine.
    Sign { text: String, point: usize, colour: u32, back: u32, wide: Option<usize>, glow: f32 },
    Part { name: String, colour: u32 },
}

#[derive(Clone, PartialEq, Debug)]
struct Base {
    size: DVec2,
    high: f64,
    paint: Paint,
    rough: f64,
    grain: f64,
    seed: i64,
    sloping: bool,
    steep: Option<Paint>,
}

/// A land as it is described.
#[derive(Clone, PartialEq, Debug)]
pub struct Land {
    pub name: String,
    base: Base,
    pieces: Vec<Piece>,
    source: Vec<Value>,
}

/// Reads what is said about one thing, and tells what is wrong with it.
struct Read<'a> {
    what: &'a str,
    of: &'a Map<String, Value>,
    used: RefCell<Vec<&'static str>>,
}

impl<'a> Read<'a> {
    fn new(what: &'a str, of: &'a Map<String, Value>) -> Read<'a> {
        Read { what, of, used: RefCell::new(vec![]) }
    }

    fn uses(&self, key: &'static str) -> Option<&'a Value> {
        self.used.borrow_mut().push(key);
        self.of.get(key).filter(|v| !v.is_null())
    }

    fn num(&self, key: &'static str, or: Option<f64>, low: f64, high: f64) -> Result<f64, String> {
        match self.uses(key) {
            None => or.ok_or_else(|| format!("{}: {key} is missing", self.what)),
            Some(v) => v.as_f64().filter(|x| (low..=high).contains(x)).ok_or_else(|| format!("{}: {key} is a number from {low} to {high}, not {v}", self.what)),
        }
    }

    fn text(&self, key: &'static str) -> Result<Option<String>, String> {
        self.uses(key).map(|v| v.as_str().map(str::to_string).ok_or_else(|| format!("{}: {key} is a text, not {v}", self.what))).transpose()
    }

    fn flag(&self, key: &'static str) -> Result<bool, String> {
        self.uses(key).map_or(Ok(false), |v| v.as_bool().ok_or_else(|| format!("{}: {key} is true or false, not {v}", self.what)))
    }

    /// [ahead, right] as (to the side, back).
    fn pair(&self, key: &'static str) -> Result<Option<DVec2>, String> {
        let Some(v) = self.uses(key) else { return Ok(None) };
        let n: Vec<f64> = v.as_array().into_iter().flatten().filter_map(Value::as_f64).filter(|x| x.abs() <= LONG).collect();
        let [ahead, side] = n[..] else { return Err(format!("{}: {key} is [ahead, right] in studs, not {v}", self.what)) };
        Ok(Some(DVec2::new(-side, -ahead)))
    }

    fn at(&self) -> Result<DVec2, String> {
        Ok(self.pair("at")?.unwrap_or(DVec2::ZERO))
    }

    fn yaw(&self) -> Result<f64, String> {
        Ok(self.num("turn", Some(0.0), -720.0, 720.0)?.to_radians())
    }

    fn area(&self) -> Result<Area, String> {
        let size = self.pair("size")?.ok_or_else(|| format!("{}: size is missing: [ahead, right] in studs", self.what))?.abs();
        Ok(Area { at: self.at()?, half: size.max(DVec2::ONE) / 2.0, yaw: self.yaw()?, round: self.flag("round")? })
    }

    fn paint(&self, key: &'static str) -> Result<Option<Paint>, String> {
        self.uses(key).map(|v| Paint::read(v).map_err(|e| format!("{}: {e}", self.what))).transpose()
    }

    fn colour(&self, key: &'static str, or: u32) -> Result<u32, String> {
        Ok(self.num(key, Some(or as f64), 0.0, 100_000.0)? as u32)
    }

    fn path(&self, least: usize) -> Result<Path, String> {
        let bad = || format!("{}: through is a list of places [ahead, right] or [ahead, right, plates high], at least {least}", self.what);
        let list = self.uses("through").and_then(Value::as_array).ok_or_else(bad)?;
        let mut at: Vec<(DVec2, Option<f64>)> = Vec::new();
        for p in list {
            let n: Vec<f64> = p.as_array().into_iter().flatten().filter_map(Value::as_f64).filter(|x| x.abs() <= LONG).collect();
            let (q, high) = match n[..] {
                [a, r] => (DVec2::new(-r, -a), None),
                [a, r, h] => (DVec2::new(-r, -a), Some(h)),
                _ => return Err(bad()),
            };
            // (the same place twice has no way to go)
            if at.last().is_none_or(|l| l.0.distance(q) > 0.5) {
                at.push((q, high));
            }
        }
        let closed = self.flag("closed")?;
        if closed && at.len() > 2 && at[0].0.distance(at[at.len() - 1].0) < 0.5 {
            at.pop();
        }
        if at.len() < least.max(if closed { 3 } else { 2 }) || at.len() > 400 {
            return Err(bad());
        }
        Ok(Path { at, closed, half: self.num("wide", Some(2.0), 1.0, 400.0)? / 2.0 })
    }

    fn done(&self) -> Result<(), String> {
        let used = self.used.borrow();
        match self.of.keys().find(|k| *k != "what" && *k != "note" && !used.contains(&k.as_str())) {
            Some(k) => Err(format!("{} has no {k:?}. It can have: {}", self.what, used.join(", "))),
            None => Ok(()),
        }
    }
}

/// What can stand somewhere by its name alone.
const STANDS: [(&str, What); 18] = [
    ("tree", What::Tree),
    ("cypress", What::Cypress),
    ("stone", What::Stone),
    ("log", What::Log),
    ("lamp", What::Mast),
    ("tyres", What::Tyres),
    ("barrier", What::Barrier),
    ("fence", What::Fence),
    ("pillar", What::Pillar),
    ("garage", What::Garage),
    ("bush", What::Bush),
    ("lantern", What::Lantern),
    ("blue-light", What::Blue),
    ("orange-light", What::Orange),
    ("spectators", What::Crowd),
    ("fans", What::Fans),
    ("oak", What::Oak),
    ("fir", What::Fir),
];

fn stand(name: &str, size: usize) -> Option<Stuff> {
    STANDS.iter().find(|s| s.0 == name).map(|s| Stuff::What(s.1, size))
}

impl Piece {
    fn read(v: &Value) -> Result<Piece, String> {
        let m = v.as_object().ok_or_else(|| format!("each thing in build is an object with what it is, not {v}"))?;
        let what = m.get("what").and_then(Value::as_str).ok_or_else(|| format!("what is missing in {v}"))?;
        let r = Read::new(what, m);
        let high = |or: Option<f64>| r.num("high", or, -TALL, TALL);
        let of = |v: &Value, size: usize| -> Result<Stuff, String> {
            let n = v.as_str().unwrap_or("");
            stand(n, size).ok_or_else(|| format!("{what}: of is one of {}, not {v}", STANDS.map(|s| s.0).join(", ")))
        };
        let size = |or: f64| r.num("scale", Some(or), 0.0, 2.0).map(|s| s as usize);
        let glow = || r.num("glow", Some(0.0), 0.0, 100.0).map(|g| g as f32);
        let piece = match what {
            "hill" => Piece::Hill { on: Area { round: true, ..r.area()? }, high: high(None)?, flat: r.num("flat", Some(0.0), 0.0, 0.95)?, paint: r.paint("paint")? },
            "ridge" => Piece::Ridge { path: r.path(2)?, high: high(Some(0.0))?, paint: r.paint("paint")? },
            "level" => Piece::Level { on: r.area()?, high: high(None)?, soft: r.num("soft", Some(8.0), 0.0, 200.0)?, paint: r.paint("paint")? },
            "rough" => Piece::Rough { on: r.area()?, high: high(None)?, grain: r.num("grain", Some(8.0), 2.0, 400.0)?, seed: r.num("seed", Some(1.0), 0.0, 1e6)? as i64 },
            "waves" => Piece::Waves { on: r.area()?, high: high(None)?, every: r.num("every", Some(12.0), 3.0, 400.0)? },
            "jump" => Piece::Jump { on: r.area()?, high: high(None)?, even: r.flag("even")?, paint: r.paint("paint")? },
            "paint" => {
                let paint = r.paint("paint")?.ok_or("paint: paint is missing")?;
                if m.contains_key("through") { Piece::Line { path: r.path(2)?, paint } } else { Piece::Paint { on: r.area()?, paint } }
            }
            "road" => Piece::Road {
                path: r.path(2)?,
                soft: r.num("soft", Some(10.0), 0.0, 200.0)?,
                rough: r.num("rough", Some(0.0), 0.0, 30.0)?,
                lap: r.flag("lap")?,
                paint: r.paint("paint")?.unwrap_or_else(|| Paint::named("dirt").unwrap()),
                edge: r.paint("edge")?,
            },
            "block" => {
                let s = r.pair("size")?.ok_or("block: size is missing: [ahead, right] in studs")?.abs().max(DVec2::ONE);
                let rows = (r.num("high", Some(3.0), 1.0, TALL)? / 3.0).round().max(1.0) as usize;
                let colours = match r.uses("colours") {
                    Some(c) => c.as_array().into_iter().flatten().filter_map(Value::as_u64).map(|c| c as u32).collect(),
                    None => vec![r.colour("colour", 71)?],
                };
                if s.x > 400.0 || s.y > 400.0 || rows > 60 || colours.is_empty() {
                    return Err("block: it can be 400 studs long and 180 plates high at most, and needs a colour".into());
                }
                let top = r.uses("top").map(|_| r.colour("top", 71)).transpose()?;
                Piece::Stand { what: Stuff::Block { size: [s.x.round() as usize, s.y.round() as usize], rows, colours, top, glow: glow()? }, at: r.at()?, yaw: r.yaw()?, up: r.num("up", Some(0.0), 0.0, TALL)?, firm: r.flag("firm")? }
            }
            "sign" | "gate" => {
                let text = r.text("text")?.unwrap_or_default().to_uppercase();
                if text.trim().is_empty() || text.chars().count() > 24 {
                    return Err(format!("{what}: text has 1 to 24 letters"));
                }
                if let Some(c) = text.chars().find(|c| !super::bricks::has_letter(*c)) {
                    return Err(format!("{what}: there is no {c:?}: letters (Latin or Greek), digits and . , ! ? - + : / & ' are there"));
                }
                let wide = if what == "gate" { Some(r.num("wide", None, 8.0, 400.0)?.ceil() as usize) } else { None };
                let s = Stuff::Sign { text, point: r.num("scale", Some(1.0), 1.0, 4.0)? as usize, colour: r.colour("colour", 14)?, back: r.colour("back", 0)?, wide, glow: glow()? };
                Piece::Stand { what: s, at: r.at()?, yaw: r.yaw()?, up: r.num("up", Some(0.0), 0.0, TALL)?, firm: r.flag("firm")? }
            }
            "part" => {
                let name = r.text("part")?.ok_or("part: part is missing: a part's file, e.g. \"3001.dat\"")?.to_lowercase();
                let name = if name.ends_with(".dat") { name } else { format!("{name}.dat") };
                Piece::Stand { what: Stuff::Part { name, colour: r.colour("colour", 71)? }, at: r.at()?, yaw: r.yaw()?, up: r.num("up", Some(0.0), -TALL, TALL)?, firm: r.flag("firm")? }
            }
            "row" => Piece::Row { what: of(r.uses("of").unwrap_or(&Value::Null), size(1.0)?)?, path: r.path(2)?, every: r.num("every", Some(0.0), 0.0, 400.0)?, up: r.num("up", Some(0.0), -TALL, TALL)? },
            "scatter" => {
                let size = size(1.0)?;
                let list = match r.uses("of") {
                    Some(Value::Array(a)) => a.iter().map(|v| of(v, size)).collect::<Result<Vec<_>, _>>()?,
                    v => vec![of(v.unwrap_or(&Value::Null), size)?],
                };
                if list.is_empty() {
                    return Err("scatter: of is empty".into());
                }
                Piece::Scatter { of: list, on: if m.contains_key("size") { Some(r.area()?) } else { None }, count: r.num("count", None, 1.0, MOST as f64)? as usize, seed: r.num("seed", Some(1.0), 0.0, 1e6)? as i64, clear: r.num("clear", Some(6.0), 0.0, 200.0)? }
            }
            "start" => Piece::Start { at: r.at()?, yaw: r.yaw()? },
            _ if Machine::ALL.iter().any(|k| k.word() == what) => {
                let kind = *Machine::ALL.iter().find(|k| k.word() == what).unwrap();
                let high = match kind {
                    Machine::Lift => r.num("high", Some(300.0), LIFTS[0], LIFTS[1])?,
                    // (how many there are)
                    Machine::Rivals => r.num("count", Some(5.0), 1.0, crate::motion::rivals::MOST as f64)?.round(),
                    _ => 0.0,
                };
                // (an arena is as big as it is said to be)
                let size = if kind == Machine::Rivals { (r.num("wide", Some(200.0), 100.0, 800.0)? / 2.0).round() as usize } else { size(1.0)? };
                Piece::Machine { kind, size, high, at: r.at()?.round(), yaw: r.yaw()? }
            }
            _ => match stand(what, 1) {
                Some(_) => Piece::Stand { what: stand(what, size(1.0)?).unwrap(), at: r.at()?, yaw: r.yaw()?, up: r.num("up", Some(0.0), -TALL, TALL)?, firm: r.flag("firm")? },
                None => {
                    return Err(format!("there is no {what:?} to build. There are: hill, ridge, level, rough, waves, jump, paint, road, start, block, sign, gate, part, row, scatter, {}, {}", Machine::ALL.map(|k| k.word()).join(", "), STANDS.map(|s| s.0).join(", ")));
                }
            },
        };
        r.done()?;
        Ok(piece)
    }
}

impl Land {
    /// From {"name", "ground": {...}, "build": [...]}.
    pub fn read(v: &Value) -> Result<Land, String> {
        let ground = v.get("ground").cloned().unwrap_or_else(|| json!({}));
        let build = v.get("build").and_then(Value::as_array).cloned().unwrap_or_default();
        let name = v.get("name").and_then(Value::as_str).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
        Land::made_of(name, std::iter::once(ground).chain(build).collect())
    }

    fn made_of(name: String, source: Vec<Value>) -> Result<Land, String> {
        let r = Read::new("ground", source.first().and_then(Value::as_object).ok_or("ground is an object, e.g. {\"size\": [200, 200], \"paint\": \"grass\"}")?);
        let size = r.pair("size")?.unwrap_or(DVec2::splat(200.0)).abs().round();
        if size.min_element() < 16.0 || size.max_element() > LONG || size.x * size.y > ROOM {
            return Err(format!("ground: size is from 16 to {LONG} studs each way, and {ROOM} studs in all at most"));
        }
        let base = Base {
            size,
            high: r.num("high", Some(3.0), 1.0, TALL)?,
            paint: r.paint("paint")?.unwrap_or_else(|| Paint::named("grass").unwrap()),
            rough: r.num("rough", Some(0.0), 0.0, 100.0)?,
            grain: r.num("grain", Some(40.0), 3.0, 800.0)?,
            seed: r.num("seed", Some(1.0), 0.0, 1e6)? as i64,
            sloping: match r.text("edge")?.as_deref() {
                None | Some("slope") => true,
                Some("wall") => false,
                Some(e) => return Err(format!("ground: edge is slope or wall, not {e:?}")),
            },
            steep: r.paint("steep")?,
        };
        r.done()?;
        if source.len() > 1000 {
            return Err("build has more than 1000 things".into());
        }
        let read = |(n, v): (usize, &Value)| Piece::read(v).map_err(|e| format!("build[{n}] {e}"));
        let pieces = source[1..].iter().enumerate().map(read).collect::<Result<Vec<_>, _>>()?;
        if pieces.iter().filter(|p| matches!(p, Piece::Road { lap: true, .. })).count() > 1 {
            return Err("only one road can have lap".into());
        }
        if let Some(Piece::Road { path, .. }) = pieces.iter().find(|p| matches!(p, Piece::Road { lap: true, .. })) {
            if !path.closed {
                return Err("a road with lap must be closed".into());
            }
        }
        Ok(Land { name, base, pieces, source })
    }

    /// As it was described.
    pub fn json(&self) -> Value {
        json!({ "name": self.name, "ground": self.source[0], "build": self.source[1..] })
    }

    pub fn lines(&self) -> Vec<String> {
        self.source.iter().map(|v| format!("{LINE}{v}")).collect()
    }

    pub fn from_lines(name: &str, lines: &[Value]) -> Option<Land> {
        Land::made_of(name.to_string(), lines.to_vec()).ok()
    }

    /// The same, everything so many times as big. (What stands there comes in sizes of its own.)
    fn scaled(&self, by: f64) -> Land {
        let mut l = self.clone();
        let area = |a: &mut Area| (a.at, a.half) = (a.at * by, a.half * by);
        let path = |p: &mut Path| {
            p.half *= by;
            p.at.iter_mut().for_each(|q| *q = (q.0 * by, q.1.map(|h| h * by)));
        };
        let b = &mut l.base;
        (b.size, b.high, b.rough, b.grain) = ((b.size * by).round(), (b.high * by).max(1.0), b.rough * by, b.grain * by);
        let stuff = |s: &mut Stuff| match s {
            Stuff::What(_, size) => *size = if by < 0.75 { size.saturating_sub(1) } else if by > 1.25 { (*size + 1).min(2) } else { *size },
            Stuff::Block { size, rows, .. } => (*size, *rows) = (size.map(|s| ((s as f64 * by).round() as usize).max(1)), ((*rows as f64 * by).round() as usize).max(1)),
            Stuff::Sign { point, wide, .. } => (*point, *wide) = (((*point as f64 * by).round() as usize).clamp(1, 4), wide.map(|w| (w as f64 * by).ceil() as usize)),
            _ => {}
        };
        for p in &mut l.pieces {
            match p {
                Piece::Hill { on, high, .. } => (area(on), *high *= by).1,
                Piece::Ridge { path: p, high, .. } => (path(p), *high *= by).1,
                Piece::Level { on, high, soft, .. } => (area(on), *high *= by, *soft *= by).2,
                Piece::Rough { on, high, grain, .. } => (area(on), *high *= by, *grain *= by).2,
                Piece::Waves { on, high, every } => (area(on), *high *= by, *every *= by).2,
                Piece::Jump { on, high, .. } => (area(on), *high *= by).1,
                Piece::Paint { on, .. } => area(on),
                Piece::Line { path: p, .. } => path(p),
                Piece::Road { path: p, soft, rough, .. } => (path(p), *soft *= by, *rough *= by).2,
                Piece::Stand { what, at, up, .. } => (stuff(what), *at *= by, *up *= by).2,
                Piece::Row { what, path: p, every, .. } => (stuff(what), path(p), *every *= by).2,
                Piece::Scatter { of, on, clear, .. } => {
                    of.iter_mut().for_each(stuff);
                    on.iter_mut().for_each(area);
                    *clear *= by;
                }
                Piece::Start { at, .. } => *at *= by,
                Piece::Machine { kind: Machine::Rivals, size, at, .. } => (*size, *at) = ((*size as f64 * by).round() as usize, (*at * by).round()),
                Piece::Machine { size, high, at, .. } => {
                    *size = if by < 0.75 { size.saturating_sub(1) } else if by > 1.25 { (*size + 1).min(2) } else { *size };
                    (*at, *high) = ((*at * by).round(), (*high * by).min(LIFTS[1]));
                }
            }
        }
        l
    }
}

// ---------------------------------------------------------------- those that BrickCraft has

/// The lands of its own: the word in a file, the name, what it does, and what it is made of.
pub const OWN: [(&str, &str, &str, &str); 5] = [
    ("off-road", "Off-road", "An off-road course with a lap clock: hills, ruts, mud, stones and logs.", include_str!("../../assets/off-road.json")),
    ("showroom", "Showroom", "A hall with a stage to show a model on.", include_str!("../../assets/showroom.json")),
    ("playground", "Playground", "Much to try for every car: a mountain with an ice slide, big jumps, a half-pipe and a crater, stairs, rocks, ditches, a village to wreck, a brick cannon and a free fall. In the middle a yard for forklifts, slopes, ice and mud, a slalom and a football pitch.", include_str!("../../assets/playground.json")),
    ("stress-test", "Stress test", "Machines that test a car: scales, a lift that lets it fall, walls that press it, plates that shake it, a brick cannon, a moose test and a road for springs.", include_str!("../../assets/stress-test.json")),
    ("derby", "Demolition derby", "An arena with cars that ram you and each other until only one is left. Hard hits cost them pieces; their sides and their rear hold the least.", include_str!("../../assets/derby.json")),
];
pub const PLAYGROUND: usize = 2;

/// The loose things on one of its own, as they are described.
pub fn things(n: usize) -> Vec<Value> {
    OWN.get(n).and_then(|o| serde_json::from_str::<Value>(o.3).ok()).and_then(|v| v["things"].as_array().cloned()).unwrap_or_default()
}

pub fn own(word: &str) -> Option<usize> {
    OWN.iter().position(|o| o.0 == word)
}

/// How much bigger or smaller its own lands are on each size.
pub const SCALE: [f64; 3] = [0.85, 1.0, 1.6];

/// One of its own.
pub fn of(n: usize) -> &'static Arc<Land> {
    static ALL: std::sync::OnceLock<Vec<Arc<Land>>> = std::sync::OnceLock::new();
    let read = |o: &(&str, &str, &str, &str)| Arc::new(serde_json::from_str(o.3).map_err(|e| e.to_string()).and_then(|v| Land::read(&v)).unwrap_or_else(|e| panic!("{}: {e}", o.0)));
    &ALL.get_or_init(|| OWN.iter().map(read).collect())[n.min(OWN.len() - 1)]
}

// ---------------------------------------------------------------- how it is made

/// Its studs: where the first is, how many are in a row, and how many rows there are.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Grid {
    pub low: DVec2,
    pub wide: usize,
    pub deep: usize,
}

impl Grid {
    /// The cells around a place: from and to, each way.
    fn cells(&self, at: DVec2, reach: f64) -> [usize; 4] {
        let (a, b) = (at - reach - self.low, at + reach - self.low);
        let part = |x: f64, most: usize| (x.max(0.0) as usize).min(most);
        [part(a.x.floor(), self.wide), part(b.x.ceil() + 1.0, self.wide), part(a.y.floor(), self.deep), part(b.y.ceil() + 1.0, self.deep)]
    }

    fn middle(&self, x: usize, z: usize) -> DVec2 {
        self.low + DVec2::new(x as f64 + 0.5, z as f64 + 0.5)
    }

    fn cell(&self, p: DVec2) -> Option<usize> {
        let q = (p - self.low).floor();
        (q.x >= 0.0 && q.y >= 0.0 && q.x < self.wide as f64 && q.y < self.deep as f64).then(|| q.y as usize * self.wide + q.x as usize)
    }

    fn each(&self, c: [usize; 4], mut f: impl FnMut(usize, DVec2)) {
        for z in c[2]..c[3] {
            for x in c[0]..c[1] {
                f(z * self.wide + x, self.middle(x, z));
            }
        }
    }
}

/// Something that stands on it: which of `Made::stuff`, where, how it is turned and how high it stands (LDU).
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub of: usize,
    pub at: DVec2,
    pub yaw: f64,
    pub up: f64,
    /// It stays whole whatever hits it.
    pub firm: bool,
}

/// A road as it was laid: its middle, one place every two studs.
#[derive(Clone)]
pub struct Way {
    pub at: Vec<DVec2>,
    pub half: f64,
    pub closed: bool,
    pub lap: bool,
    /// How steep it is at most, over about its width (up and down, in parts of the way).
    pub steep: f64,
}

impl Way {
    fn off(&self, p: DVec2) -> f64 {
        self.at.iter().map(|q| q.distance_squared(p)).fold(f64::MAX, f64::min).sqrt() - self.half
    }
}

/// A land made of plates.
pub struct Made {
    pub grid: Grid,
    /// How many plates there are on each stud, and which paint.
    pub high: Vec<u16>,
    paint: Vec<u8>,
    paints: Vec<Paint>,
    pub ways: Vec<Way>,
    pub stuff: Vec<Stuff>,
    pub placed: Vec<Placed>,
    pub start: Option<(DVec2, f64)>,
    pub machines: Vec<Site>,
    /// What didn't go as it was described.
    pub notes: Vec<String>,
}

fn soft(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Slow changes over the ground, from about -1 to 1.
fn noise(p: DVec2, grain: f64, seed: i64) -> f64 {
    let at = |far: f64, k: i64| {
        // (cells of a quarter of a stud: `cloud` takes whole ones)
        let q = p * 4.0;
        cloud(q.x as i64 + (seed * 7 + k) * 7919, q.y as i64 + (seed * 13 + k) * 6007, (grain * far * 4.0).max(2.0))
    };
    (at(1.0, 1) * 0.62 + at(0.43, 2) * 0.27 + at(0.19, 3) * 0.11) * 2.0 - 1.0
}

/// A line drawn smoothly through its places, one every `step`, with how high it is where that was said.
fn drawn(p: &Path, step: f64) -> (Vec<DVec2>, Option<Vec<f64>>) {
    let line: Vec<DVec2> = p.at.iter().map(|x| x.0).collect();
    let at = if line.len() == 2 { track::spaced(&line, step) } else { track::smoothed(&line, p.closed, step) };
    if p.at.iter().all(|x| x.1.is_none()) {
        return (at, None);
    }
    // Where each place that has a height is along it.
    let n = at.len();
    let mut from = 0;
    let mut said: Vec<(f64, f64)> = Vec::new();
    for (q, high) in &p.at {
        let near = (from..n).min_by(|a, b| at[*a].distance_squared(*q).total_cmp(&at[*b].distance_squared(*q))).unwrap_or(from);
        // (it goes on from there, so that a line that comes by again is not mixed up)
        from = near;
        if let Some(h) = high {
            said.push((near as f64, *h));
        }
    }
    let all = n as f64;
    let (first, last) = (said[0], *said.last().unwrap());
    let high = (0..n)
        .map(|k| {
            let k = k as f64;
            let j = said.partition_point(|s| s.0 <= k);
            let (a, b) = match (j, p.closed) {
                (0, true) => ((last.0 - all, last.1), first),
                (0, false) => (first, first),
                (j, true) if j == said.len() => (last, (first.0 + all, first.1)),
                (j, false) if j == said.len() => (last, last),
                (j, _) => (said[j - 1], said[j]),
            };
            a.1 + (b.1 - a.1) * soft((k - a.0) / (b.0 - a.0).max(1e-9))
        })
        .collect();
    (at, Some(high))
}

/// For each cell near a line: how far it is from it, and where along it (in its places).
fn near(g: &Grid, line: &[DVec2], closed: bool, reach: f64) -> Vec<(f32, f32)> {
    let mut to = vec![(f32::MAX, 0f32); g.wide * g.deep];
    let n = line.len();
    for i in 0..if closed { n } else { n - 1 } {
        let (a, b) = (line[i], line[(i + 1) % n]);
        let (d, long) = (b - a, a.distance_squared(b).max(1e-9));
        g.each(g.cells((a + b) / 2.0, reach + a.distance(b) / 2.0), |k, p| {
            let t = ((p - a).dot(d) / long).clamp(0.0, 1.0);
            let far = (p - a - d * t).length() as f32;
            if far < to[k].0 {
                to[k] = (far, (i as f64 + t) as f32);
            }
        });
    }
    to
}

/// The mean of what is around each, `by` to both sides.
fn even(v: &[f64], by: usize, closed: bool) -> Vec<f64> {
    let n = v.len() as i64;
    let at = |i: i64| v[if closed { i.rem_euclid(n) } else { i.clamp(0, n - 1) } as usize];
    (0..n).map(|i| (-(by as i64)..=by as i64).map(|k| at(i + k)).sum::<f64>() / (2 * by + 1) as f64).collect()
}

impl Made {
    pub fn new(l: &Land) -> Made {
        let b = &l.base;
        let [wide, deep] = b.size.as_usizevec2().to_array();
        let grid = Grid { low: -(b.size / 2.0).floor(), wide, deep };
        let mut m = Made { grid, high: vec![], paint: vec![0; wide * deep], paints: vec![b.paint.clone()], ways: vec![], stuff: vec![], placed: vec![], start: None, machines: vec![], notes: vec![] };
        let mut h = vec![b.high as f32; wide * deep];
        if b.rough > 0.0 {
            grid.each([0, wide, 0, deep], |k, p| h[k] += (noise(p, b.grain, b.seed) * b.rough) as f32);
        }
        for p in &l.pieces {
            m.shape(p, &mut h);
        }
        m.round_off(&h, b);
        // (the start first: nothing is scattered over it)
        let first = |p: &&Piece| matches!(p, Piece::Start { .. });
        l.pieces.iter().filter(first).chain(l.pieces.iter().filter(|p| !first(p))).for_each(|p| m.build(p));
        if m.start.is_none() && !m.ways.iter().any(|w| w.lap) {
            m.start = Some((DVec2::ZERO, 0.0));
        }
        if m.machines.len() > MACHINES {
            m.notes.push(format!("There are {} machines on it; only the first {MACHINES} are built.", m.machines.len()));
            m.machines.truncate(MACHINES);
        }
        if m.placed.len() > MOST {
            m.notes.push(format!("There are {} things on it; only the first {MOST} are built.", m.placed.len()));
            m.placed.truncate(MOST);
        }
        m
    }

    /// One of BrickCraft's own as big as `size`, or any other. (The last one is kept: it is asked for often.)
    pub fn of(l: &Arc<Land>, size: Option<usize>) -> Arc<Made> {
        type Last = Option<(Arc<Land>, Option<usize>, Arc<Made>)>;
        static LAST: Mutex<Last> = Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, m)) = last.as_ref().filter(|x| x.1 == size && (Arc::ptr_eq(&x.0, l) || x.0 == *l)) {
            return m.clone();
        }
        let by = size.map_or(1.0, |s| SCALE[s.min(2)]);
        let m = Arc::new(if by == 1.0 { Made::new(l) } else { Made::new(&l.scaled(by)) });
        *last = Some((l.clone(), size, m.clone()));
        m
    }

    fn colour(&mut self, p: &Paint) -> u8 {
        match self.paints.iter().position(|q| q == p) {
            Some(n) => n as u8,
            None if self.paints.len() < 250 => {
                self.paints.push(p.clone());
                self.paints.len() as u8 - 1
            }
            None => 0,
        }
    }

    /// Shapes the ground.
    fn shape(&mut self, p: &Piece, h: &mut [f32]) {
        let g = self.grid;
        match p {
            Piece::Hill { on, high, flat, paint } => {
                let c = paint.as_ref().map(|p| self.colour(p));
                let grain = on.half.min_element().max(8.0);
                g.each(on.cells(&g, 0.0), |k, q| {
                    // (no hill is quite round)
                    let r = (on.own(q) / on.half).length() * (1.0 + 0.16 * noise(q, grain, 5));
                    if r < 1.0 {
                        let f = soft((1.0 - r) / (1.0 - flat));
                        h[k] += (high * f) as f32;
                        if let Some(c) = c.filter(|_| f > 0.3 + 0.2 * noise(q, 9.0, 3)) {
                            self.paint[k] = c;
                        }
                    }
                });
            }
            Piece::Ridge { path, high, paint } => {
                let c = paint.as_ref().map(|p| self.colour(p));
                let (line, own) = drawn(path, 2.0);
                let to = near(&g, &line, path.closed, path.half);
                for (k, (far, along)) in to.iter().enumerate().filter(|t| (t.1 .0 as f64) < path.half) {
                    let f = soft(1.0 - *far as f64 / path.half);
                    let high = own.as_ref().map_or(*high, |o| o[(*along as usize).min(o.len() - 1)]);
                    h[k] += (high * f) as f32;
                    if let Some(c) = c.filter(|_| f > 0.35) {
                        self.paint[k] = c;
                    }
                }
            }
            Piece::Level { on, high, soft: by, paint } => {
                let c = paint.as_ref().map(|p| self.colour(p));
                g.each(on.cells(&g, *by), |k, q| {
                    let off = on.off(q);
                    let f = if off <= 0.0 { 1.0 } else { soft(1.0 - off / by.max(1e-9)) };
                    h[k] += (*high as f32 - h[k]) * f as f32;
                    if let Some(c) = c.filter(|_| off <= 0.0) {
                        self.paint[k] = c;
                    }
                });
            }
            Piece::Rough { on, high, grain, seed } => g.each(on.cells(&g, 0.0), |k, q| {
                let f = soft(-on.off(q) / (grain * 1.5).min(on.half.min_element() * 0.5));
                h[k] += (noise(q, *grain, *seed) * high * f) as f32;
            }),
            Piece::Waves { on, high, every } => {
                // (whole waves, so that it begins and ends level)
                let long = (on.half.y * 2.0 / every).floor().max(1.0) * every;
                g.each(on.cells(&g, 0.0), |k, q| {
                    let o = on.own(q);
                    if on.off(q) <= 0.0 && o.y.abs() < long / 2.0 {
                        let f = soft((on.half.x - o.x.abs()) / 3.0);
                        h[k] += (high * f * (0.5 - 0.5 * ((o.y + long / 2.0) / every * TAU).cos())) as f32;
                    }
                });
            }
            Piece::Jump { on, high, even, paint } => {
                let c = paint.as_ref().map(|p| self.colour(p));
                g.each(on.cells(&g, 0.0), |k, q| {
                    if on.off(q) <= 0.0 {
                        let t = 0.5 - on.own(q).y / on.half.y / 2.0;
                        h[k] += (high * t * if *even { 1.0 } else { 0.4 + 0.6 * t }) as f32;
                        if let Some(c) = c {
                            self.paint[k] = c;
                        }
                    }
                });
            }
            Piece::Paint { on, paint } => {
                let c = self.colour(paint);
                // (nothing that lies about has straight edges)
                let ragged = if paint.wild() && on.round { (on.half.min_element() * 0.3).min(7.0) } else { 0.0 };
                g.each(on.cells(&g, ragged), |k, q| {
                    if on.off(q) + noise(q, 14.0, 4) * ragged <= 0.0 {
                        self.paint[k] = c;
                    }
                });
            }
            Piece::Line { path, paint } => {
                let c = self.colour(paint);
                let line = drawn(path, 2.0).0;
                let to = near(&g, &line, path.closed, path.half);
                to.iter().enumerate().filter(|t| (t.1 .0 as f64) < path.half).for_each(|(k, _)| self.paint[k] = c);
            }
            Piece::Road { path, soft: by, rough, lap, paint, edge } => {
                let (c, e) = (self.colour(paint), edge.as_ref().map(|p| self.colour(p)));
                let (line, own) = drawn(path, 2.0);
                let to = near(&g, &line, path.closed, path.half + by + 2.0);
                let told = own.is_some();
                let high = own.unwrap_or_else(|| {
                    // As the ground is, but smoothly.
                    let under = |p: &DVec2| {
                        let r = path.half * 0.7;
                        let all: Vec<f64> = [[0.0, 0.0], [r, 0.0], [-r, 0.0], [0.0, r], [0.0, -r]].iter().filter_map(|d| g.cell(*p + DVec2::from_array(*d))).map(|k| h[k] as f64).collect();
                        all.iter().sum::<f64>() / all.len().max(1) as f64
                    };
                    line.iter().map(under).collect()
                });
                let high = even(&high, if told { 2 } else { (path.half * 0.75) as usize + 2 }, path.closed);
                let n = line.len();
                let natural = paint.wild();
                for (k, (far, along)) in to.iter().enumerate().filter(|t| t.1 .0 < f32::MAX) {
                    let far = *far as f64;
                    let f = if far <= path.half { 1.0 } else { soft(1.0 - (far - path.half) / by.max(1e-9)) };
                    if f <= 0.0 {
                        continue;
                    }
                    let q = g.middle(k % g.wide, k / g.wide);
                    let i = *along as usize % n;
                    let t = *along as f64 % 1.0;
                    let mut to = high[i] + (high[if path.closed { (i + 1) % n } else { (i + 1).min(n - 1) }] - high[i]) * t;
                    if *rough > 0.0 {
                        to += noise(q, 9.0, 11) * rough;
                    }
                    h[k] += (to as f32 - h[k]) * f as f32;
                    let edge = if natural { noise(q, 7.0, 4) * 1.6 } else { 0.0 };
                    if far + edge <= path.half {
                        self.paint[k] = match e {
                            Some(e) if far > path.half * 0.86 => e,
                            _ => c,
                        };
                    }
                }
                let over = (path.half.max(4.0) as usize).min(n / 3).max(1);
                let rise = |i: usize| (high[(i + over) % n] - high[i]).abs() * 8.0 / (over as f64 * 40.0);
                let steep = (0..if path.closed { n } else { n.saturating_sub(over) }).map(rise).fold(0.0, f64::max);
                self.ways.push(Way { at: line, half: path.half, closed: path.closed, lap: *lap, steep });
            }
            // (they drive on whatever is there)
            Piece::Machine { kind: Machine::Rivals, size, high, at, yaw } => self.machines.push(Site { kind: Machine::Rivals, size: *size, high: *high, at: *at, yaw: *yaw, up: 0.0 }),
            // It stands on level ground, which is dug out where its plates are.
            Piece::Machine { kind, size, at, yaw, .. } => {
                let on = Area { at: *at, half: machines::half(*kind, *size), yaw: *yaw, round: false };
                let high = g.cell(*at).map_or(1.0, |k| h[k]).round().max(1.0 + machines::pit(*kind) as f32);
                g.each(on.cells(&g, 12.0), |k, q| {
                    let off = on.off(q);
                    if off < 0.0 {
                        h[k] = high - machines::pit(*kind) as f32;
                    } else if off < 12.0 {
                        h[k] += (high - h[k]) * soft((12.0 - off) / 9.0) as f32;
                    }
                });
                self.machines.push(Site { kind: *kind, size: *size, high: 0.0, at: *at, yaw: *yaw, up: high as f64 * 8.0 });
            }
            _ => {}
        }
    }

    /// Makes whole plates of it, nowhere steeper than a car could stand on.
    fn round_off(&mut self, h: &[f32], b: &Base) {
        let (w, d) = (self.grid.wide, self.grid.deep);
        let edge = |x: usize, z: usize| x.min(w - 1 - x).min(z).min(d - 1 - z) as f64;
        let mut out: Vec<i32> = (0..w * d)
            .map(|k| {
                let most = if b.sloping { 1.0 + edge(k % w, k / w) * 0.6 } else { TALL };
                (h[k] as f64).min(most).round().clamp(1.0, TALL) as i32
            })
            .collect();
        let before: i64 = out.iter().map(|x| *x as i64).sum();
        // (there and back, each no higher than its neighbours let it be)
        for k in 0..w * d {
            let a = if k % w > 0 { out[k - 1] + STEEP } else { i32::MAX };
            let c = if k >= w { out[k - w] + STEEP } else { i32::MAX };
            out[k] = out[k].min(a).min(c);
        }
        for k in (0..w * d).rev() {
            let a = if k % w < w - 1 { out[k + 1] + STEEP } else { i32::MAX };
            let c = if k + w < w * d { out[k + w] + STEEP } else { i32::MAX };
            out[k] = out[k].min(a).min(c);
        }
        let gone = before - out.iter().map(|x| *x as i64).sum::<i64>();
        if gone * 50 > before {
            self.notes.push(format!("Some of it was too steep and was made gentler: ground can rise {STEEP} plates from one stud to the next. Use block for walls and cliffs."));
        }
        self.high = out.into_iter().map(|x| x as u16).collect();
        if let Some(p) = &b.steep {
            let c = self.colour(p);
            let high = |x: usize, z: usize| self.high[z.min(d - 1) * w + x.min(w - 1)] as f64;
            let steep: Vec<usize> = (0..w * d)
                .filter(|k| {
                    let (x, z) = (k % w, k / w);
                    let (dx, dz) = (high(x + 2, z) - high(x.saturating_sub(2), z), high(x, z + 2) - high(x, z.saturating_sub(2)));
                    self.paint[*k] == 0 && dx.hypot(dz) > 3.4 + noise(self.grid.middle(x, z), 6.0, 8)
                })
                .collect();
            steep.into_iter().for_each(|k| self.paint[k] = c);
        }
    }

    /// How high the ground is there (LDU); 0 beside it.
    pub fn level(&self, p: DVec2) -> f64 {
        self.grid.cell(p).map_or(0.0, |k| self.high[k] as f64 * 8.0)
    }

    /// The lowest place under something so wide and deep (half of it, studs).
    fn under(&self, at: DVec2, half: [f64; 2], yaw: f64) -> f64 {
        let (s, c) = yaw.sin_cos();
        let spot = |x: f64, z: f64| at + DVec2::new(x * c + z * s, -x * s + z * c);
        let n = |h: f64| (h / 2.0).ceil().clamp(1.0, 40.0) as i32;
        let (nx, nz) = (n(half[0]), n(half[1]));
        let all = (-nx..=nx).flat_map(|i| (-nz..=nz).map(move |j| (i, j))).map(|(i, j)| spot(half[0] * 0.96 * i as f64 / nx as f64, half[1] * 0.96 * j as f64 / nz as f64));
        all.map(|p| self.level(p)).fold(f64::MAX, f64::min)
    }

    fn place(&mut self, what: &Stuff, at: DVec2, yaw: f64, up: f64, firm: bool) {
        let of = self.stuff.iter().position(|s| s == what).unwrap_or_else(|| {
            self.stuff.push(what.clone());
            self.stuff.len() - 1
        });
        let up = self.under(at, what.half(), yaw) + up * 8.0;
        self.placed.push(Placed { of, at, yaw, up, firm });
    }

    /// How far a place is from the edge of the nearest road.
    pub fn off_road(&self, p: DVec2) -> f64 {
        self.ways.iter().map(|w| w.off(p)).fold(f64::MAX, f64::min)
    }

    /// Builds what stands on it.
    fn build(&mut self, p: &Piece) {
        match p {
            Piece::Stand { what, at, yaw, up, firm } => self.place(what, *at, *yaw, *up, *firm),
            Piece::Row { what, path, every, up } => {
                let line = drawn(path, 1.0).0;
                let line = if path.closed { line.iter().chain(&line[..1]).copied().collect() } else { line };
                let own = what.half()[0] * 2.0;
                let step = if *every > 0.0 { *every } else { own };
                // (each in the middle of its own piece of the line)
                let ends = track::spaced(&line, step);
                for w in ends.windows(2).take(MOST) {
                    let way = (w[1] - w[0]).normalize_or(DVec2::X);
                    self.place(what, (w[0] + w[1]) / 2.0, f64::atan2(-way.y, way.x), *up, false);
                }
            }
            Piece::Scatter { of, on, count, seed, clear } => {
                let g = self.grid;
                let on = on.unwrap_or(Area { at: g.low + DVec2::new(g.wide as f64, g.deep as f64) / 2.0, half: DVec2::new(g.wide as f64, g.deep as f64) / 2.0 - 6.0, yaw: 0.0, round: false });
                let (mut done, mut tries) = (0, 0i64);
                let mut own: Vec<(DVec2, f64)> = self.placed.iter().map(|p| (p.at, self.stuff[p.of].reach())).chain(self.machines.iter().map(|s| (s.at, machines::reach(s.kind, s.size)))).collect();
                while done < *count && tries < *count as i64 * 12 {
                    tries += 1;
                    let r = |k: i64| hash(tries * 31 + seed * 1009, k + seed * 77);
                    let what = &of[(r(4) * of.len() as f64) as usize % of.len()];
                    let o = DVec2::new(r(1) * 2.0 - 1.0, r(2) * 2.0 - 1.0) * on.half;
                    let (s, c) = on.yaw.sin_cos();
                    let at = on.at + DVec2::new(o.x * c + o.y * s, -o.x * s + o.y * c);
                    let reach = what.reach();
                    // (nor in lava, or on what is black)
                    let wet = |k: usize| matches!(self.paints[self.paint[k] as usize], Paint { grip: 4 | 5, .. } | Paint { under: 5, .. });
                    let good = on.off(at) < 0.0
                        && (0..9).all(|k| {
                            let (s, c) = (k as f64 * TAU / 8.0).sin_cos();
                            g.cell(at + if k == 8 { DVec2::ZERO } else { DVec2::new(c, s) * (reach + 4.0) }).is_none_or(|k| !wet(k))
                        })
                        && self.off_road(at) > clear + reach
                        && self.start.is_none_or(|s| s.0.distance(at) > 24.0 + reach)
                        && own.iter().all(|(q, r)| q.distance(at) > r + reach);
                    if good {
                        self.place(what, at, r(3) * TAU, 0.0, false);
                        own.push((at, reach));
                        done += 1;
                    }
                }
                if done * 2 < *count {
                    self.notes.push(format!("scatter: there was room for only {done} of {count}."));
                }
            }
            Piece::Start { at, yaw } => self.start = Some((*at, *yaw)),
            Piece::Machine { kind, size, high, at, yaw } if *kind != Machine::Rivals => {
                if let Some(s) = self.machines.iter_mut().find(|s| (s.kind, s.size, s.at, s.yaw) == (*kind, *size, *at, *yaw)) {
                    s.high = high * 8.0;
                }
            }
            _ => {}
        }
    }

    /// How high the ground is at most within so many studs of a place (LDU).
    pub fn top_near(&self, at: DVec2, reach: f64) -> f64 {
        let n = reach.ceil() as i32;
        let all = (-n..=n).flat_map(|x| (-n..=n).map(move |z| DVec2::new(x as f64, z as f64)));
        all.filter_map(|d| self.grid.cell(at + d)).map(|k| self.high[k]).max().unwrap_or(0) as f64 * 8.0
    }

    /// The turf that the wheels feel, for a land whose middle is at `at` and that is turned by `yaw`.
    pub fn turf(&self, at: DVec3, yaw: f64) -> Turf {
        let g = self.grid;
        // A row more all round, where the floor is level again.
        const MORE: usize = 2;
        let wide = g.wide + 2 * MORE;
        let deep = g.deep + 2 * MORE;
        let high = |x: i64, z: i64| if x < 0 || z < 0 || x >= g.wide as i64 || z >= g.deep as i64 { 0 } else { self.high[z as usize * g.wide + x as usize] as u32 };
        // Its steps are felt a little rounder than they are.
        let felt = |k: usize| {
            let (x, z) = ((k % wide) as i64 - MORE as i64, (k / wide) as i64 - MORE as i64);
            let row = |z: i64| high(x - 1, z) + 2 * high(x, z) + high(x + 1, z);
            ((row(z - 1) + 2 * row(z) + row(z + 1)) * 8) as u16
        };
        let top = self.high.iter().max().copied().unwrap_or(0) as f64 * 8.0;
        Turf {
            at,
            turn: DQuat::from_rotation_y(yaw).inverse(),
            cell: 20.0,
            low: g.low,
            wide: g.wide,
            cells: Arc::new(self.paint.iter().map(|p| self.paints[*p as usize].grip).collect()),
            kerbs: Kerbs { low: g.low - MORE as f64, wide, high: Arc::new((0..wide * deep).map(felt).collect()) },
            top: top.max(17.0),
        }
    }
}

impl Stuff {
    /// Half as wide and deep as it is (studs).
    pub fn half(&self) -> [f64; 2] {
        match self {
            Stuff::What(w, size) => w.half(*size),
            Stuff::Block { size, .. } => size.map(|s| s as f64 / 2.0),
            // (a gate stands on its two towers)
            Stuff::Sign { text, point, wide, .. } => [wide.map_or(super::bricks::sign_studs(text, *point) as f64 / 2.0, |w| w as f64 / 2.0 + 2.0), 1.0],
            Stuff::Part { .. } => [1.0, 1.0],
        }
    }

    pub fn reach(&self) -> f64 {
        let [a, b] = self.half();
        a.hypot(b)
    }
}

// ---------------------------------------------------------------- how it looks

/// How many studs along each side are drawn together.
const LOT: usize = 64;

impl Made {
    /// Its plates and tiles, and the sides of its steps. `rgb`: the colours by their numbers.
    pub fn hills(&self, rgb: impl Fn(u32) -> [u8; 4] + Sync) -> Hills {
        let g = self.grid;
        let cells = self.laid(&rgb);
        let (mut faces, mut lots) = (Vec::new(), Vec::new());
        for z in (0..g.deep).step_by(LOT) {
            for x in (0..g.wide).step_by(LOT) {
                let from = faces.len();
                self.faces([x, (x + LOT).min(g.wide), z, (z + LOT).min(g.deep)], &mut faces);
                let high = (z..(z + LOT).min(g.deep)).flat_map(|z| self.high[z * g.wide + x..z * g.wide + (x + LOT).min(g.wide)].iter()).max().copied().unwrap_or(0);
                lots.push(Lot { faces: from as u32..faces.len() as u32, low: [x as f32 * 20.0, -(high as f32) * 8.0, z as f32 * 20.0], high: [((x + LOT) as f32) * 20.0, 0.0, (z + LOT) as f32 * 20.0] });
            }
        }
        Hills { cells: Arc::new(Mosaic { low: [0.0, 0.0], wide: g.wide as u32, cells }), faces, lots }
    }

    /// The tops and sides of some of its studs, each as [x, z, wide, deep, high, low, which way it looks, 0]: 0 up, then to
    /// -x, +x, -z and +z; those of a side say where it begins and how long it is.
    fn faces(&self, [x0, x1, z0, z1]: [usize; 4], out: &mut Vec<[u16; 8]>) {
        let g = self.grid;
        let w = x1 - x0;
        let high = |x: usize, z: usize| self.high[z * g.wide + x];
        let mut done = vec![false; w * (z1 - z0)];
        for z in z0..z1 {
            for x in x0..x1 {
                if done[(z - z0) * w + x - x0] {
                    continue;
                }
                let h = high(x, z);
                let free = |x: usize, z: usize| !done[(z - z0) * w + x - x0] && high(x, z) == h;
                let wide = (x..x1).take_while(|x| free(*x, z)).count();
                let deep = (z..z1).take_while(|z| (x..x + wide).all(|x| free(x, *z))).count();
                (z..z + deep).for_each(|z| done[(z - z0) * w + x - x0..(z - z0) * w + x - x0 + wide].fill(true));
                out.push([x as u16, z as u16, wide as u16, deep as u16, h, 0, 0, 0]);
            }
        }
        // (what is beside it all is the floor)
        let near = |x: i64, z: i64| if x < 0 || z < 0 || x >= g.wide as i64 || z >= g.deep as i64 { 0 } else { high(x as usize, z as usize) };
        for (k, (dx, dz)) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)].into_iter().enumerate() {
            let along = dx == 0;
            let (rows, long) = if along { (z0..z1, x0..x1) } else { (x0..x1, z0..z1) };
            for r in rows {
                let step = |i: usize| {
                    let (x, z) = if along { (i, r) } else { (r, i) };
                    let (h, n) = (high(x, z), near(x as i64 + dx, z as i64 + dz));
                    (n < h).then_some((h, n))
                };
                let mut i = long.start;
                while i < long.end {
                    let Some((h, n)) = step(i) else {
                        i += 1;
                        continue;
                    };
                    let count = (i..long.end).take_while(|j| step(*j) == Some((h, n))).count();
                    let at = r + (dx > 0 || dz > 0) as usize;
                    let (x, z) = if along { (i, at) } else { (at, i) };
                    out.push([x as u16, z as u16, count as u16, 0, h, n, k as u16 + 1, 0]);
                    i += count;
                }
            }
        }
    }

    /// The pieces that lie on top: the colour of each stud, and where a piece begins.
    fn laid(&self, rgb: &(impl Fn(u32) -> [u8; 4] + Sync)) -> Vec<[u8; 4]> {
        const STUDDED: [[usize; 2]; 12] = [[8, 8], [8, 4], [4, 8], [6, 4], [4, 4], [4, 2], [2, 4], [2, 2], [4, 1], [2, 1], [1, 2], [1, 1]];
        const SMOOTH: [[usize; 2]; 10] = [[6, 6], [6, 2], [2, 6], [4, 4], [4, 2], [2, 4], [2, 2], [2, 1], [1, 2], [1, 1]];
        const PLANKS: [[usize; 2]; 6] = [[8, 1], [6, 1], [4, 1], [3, 1], [2, 1], [1, 1]];
        let g = self.grid;
        let (wide, deep) = (g.wide, g.deep);
        // Lighter where it stands out and darker in a hollow: that shows its shape.
        let mut sums = vec![0u32; (wide + 1) * (deep + 1)];
        for z in 0..deep {
            let mut row = 0;
            for x in 0..wide {
                row += self.high[z * wide + x] as u32;
                sums[(z + 1) * (wide + 1) + x + 1] = sums[z * (wide + 1) + x + 1] + row;
            }
        }
        const AROUND: usize = 9;
        let open = |x: usize, z: usize| {
            let (a, b, c, d) = (x.saturating_sub(AROUND), (x + AROUND + 1).min(wide), z.saturating_sub(AROUND), (z + AROUND + 1).min(deep));
            let at = |x: usize, z: usize| sums[z * (wide + 1) + x] as i64;
            let mean = (at(b, d) - at(a, d) - at(b, c) + at(a, c)) as f64 / ((b - a) * (d - c)) as f64;
            // (and as much light as its slope gets)
            let high = |x: usize, z: usize| self.high[z.min(deep - 1) * wide + x.min(wide - 1)] as f64;
            let slope = |a: f64, b: f64| (a - b) * 8.0 / (7.0 * 20.0);
            let (dx, dz) = (slope(high(x + 3, z), high(x.saturating_sub(4), z)), slope(high(x, z + 3), high(x, z.saturating_sub(4))));
            let sun = crate::render::LIGHT.map(|l| l as f64);
            let light = (1.0 + sun[0] * -dx + sun[2] * -dz) / (1.0 + dx * dx + dz * dz).sqrt();
            (1.0 + (self.high[z * wide + x] as f64 - mean) * 0.012).clamp(0.82, 1.1) * (1.0 + 1.1 * (light - 1.0))
        };
        let table: Vec<Vec<[f64; 3]>> = self.paints.iter().map(|p| p.colours.iter().map(|c| rgb(*c)).map(|c| [c[0], c[1], c[2]].map(f64::from)).collect()).collect();
        // What a piece can't reach over: another paint or height, a square of another colour, studs beside tiles.
        let kind = |x: usize, z: usize| -> (u8, u16, bool) {
            let k = z * wide + x;
            let p = &self.paints[self.paint[k] as usize];
            let sub = match p.laid {
                Laid::Checks => (x / p.every + z / p.every) % 2 == 1,
                Laid::Mixed => cloud(x as i64 / 2, z as i64 / 2, 5.0) + 0.5 * hash(x as i64 / 4, z as i64 / 4) > 0.86,
                Laid::Studs => true,
                _ => false,
            };
            (self.paint[k], self.high[k], sub)
        };
        let band = |z0: usize| -> Vec<[u8; 4]> {
            let rows = LOT.min(deep - z0);
            let kinds: Vec<(u8, u16, bool)> = (0..rows * wide).map(|k| kind(k % wide, z0 + k / wide)).collect();
            let mut out = vec![[0u8; 4]; rows * wide];
            let mut done = vec![false; rows * wide];
            for k in 0..rows * wide {
                if done[k] {
                    continue;
                }
                let (x, y) = (k % wide, k / wide);
                let (own, z) = (kinds[k], (z0 + y) as i64);
                let p = &self.paints[own.0 as usize];
                let studs = own.2 && p.laid != Laid::Checks;
                let chance = hash(x as i64 + 3, z);
                let fits = |s: &&[usize; 2]| {
                    let [w, h] = **s;
                    let even = !studs || (x % w.min(4) == 0 && (z0 + y) % h.min(4) == 0);
                    even && x + w <= wide && y + h <= rows && (0..h).all(|j| (0..w).all(|i| !done[k + j * wide + i] && kinds[k + j * wide + i] == own))
                };
                let sizes: &[[usize; 2]] = if studs { &STUDDED } else if p.laid == Laid::Planks { &PLANKS[(chance * 3.0) as usize..] } else { &SMOOTH[(chance * 2.5) as usize..] };
                let [w, h] = *sizes.iter().find(fits).unwrap_or(&[1, 1]);
                let list = &table[own.0 as usize];
                let c = if p.laid == Laid::Checks {
                    list[own.2 as usize % list.len()]
                } else {
                    // Patches of each colour, not one beside the other at random.
                    let n = cloud(x as i64 + own.0 as i64 * 311, z, 22.0) * 0.6 + cloud(x as i64, z + 991, 7.0) * 0.25 + chance * 0.15;
                    list[(((n - 0.2) / 0.6).clamp(0.0, 0.999) * list.len() as f64) as usize]
                };
                let shade = (0.955 + 0.09 * hash(x as i64 + 77, z)) * open(x + w / 2, z0 + y + h / 2);
                let c = c.map(|v| (v * shade).min(255.0) as u8);
                for j in 0..h {
                    for i in 0..w {
                        let bits = LIES | if studs { STUD } else { 0 } | if i == 0 { LEFT } else { 0 } | if j == 0 { ABOVE } else { 0 } | p.under << 5;
                        out[k + j * wide + i] = [c[0], c[1], c[2], bits];
                        done[k + j * wide + i] = true;
                    }
                }
            }
            out
        };
        let starts: Vec<usize> = (0..deep).step_by(LOT).collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let parts = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()).min(16) {
                s.spawn(|| {
                    while let Some(z) = starts.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                        let made = band(*z);
                        parts.lock().unwrap().push((*z, made));
                    }
                });
            }
        });
        let mut parts = parts.into_inner().unwrap();
        parts.sort_by_key(|p| p.0);
        parts.into_iter().flat_map(|p| p.1).collect()
    }
}

// ---------------------------------------------------------------- what is told about it

/// The steepest a road should be for any car (so many up on a hundred along).
const EASY: f64 = 0.36;

impl Made {
    /// What someone who made it without seeing it has to know: how big it all is, and what looks like a mistake.
    pub fn report(&self) -> Value {
        let g = self.grid;
        let tenth = |x: f64| (x * 10.0).round() / 10.0;
        // (as places are said: ahead and right of the middle)
        let said = |p: DVec2| json!([tenth(-p.y), tenth(-p.x)]);
        let mut look = self.notes.clone();
        let mut roads = vec![];
        for w in &self.ways {
            let n = w.at.len();
            let long: f64 = w.at.windows(2).map(|p| p[0].distance(p[1])).sum::<f64>() + if w.closed { w.at[n - 1].distance(w.at[0]) } else { 0.0 };
            let (bend, at) = w.bend();
            let name = if w.lap { "the road with the lap" } else { "a road" };
            if w.steep > EASY {
                look.push(format!("{name} rises up to {:.0} studs on 100: many cars don't get up there. Under {:.0} is good.", w.steep * 100.0, EASY * 100.0));
            }
            if bend < w.half + 6.0 {
                look.push(format!("{name} bends too tightly at {}: about {bend:.0} studs round its middle, and it is {:.0} wide.", said(at), w.half * 2.0));
            }
            roads.push(json!({ "lap": w.lap, "metres": tenth(long / 125.0), "wide": tenth(w.half * 2.0), "rises_on_100": (w.steep * 100.0).round(), "tightest_bend": if bend < 999.0 { json!(bend.round()) } else { Value::Null } }));
        }
        let mut count = Map::new();
        let (mut on_road, mut beside) = (vec![], vec![]);
        for p in &self.placed {
            let (s, name) = (&self.stuff[p.of], self.stuff[p.of].name());
            let n = count.get(&name).and_then(Value::as_u64).unwrap_or(0);
            let small = matches!(s, Stuff::What(What::Log, _) | Stuff::Sign { wide: Some(_), .. });
            if g.cell(p.at).is_none() {
                beside.push(format!("{name} at {}", said(p.at)));
            } else if !small && self.off_road(p.at) < s.half()[1] - 1.0 {
                on_road.push(format!("{name} at {}", said(p.at)));
            }
            count.insert(name, json!(n + 1));
        }
        for (list, what) in [(on_road, "On a road (is that meant?)"), (beside, "Beside the ground, where nobody sees it belongs")] {
            if !list.is_empty() {
                let more = if list.len() > 8 { format!(" and {} more", list.len() - 8) } else { String::new() };
                look.push(format!("{what}: {}{more}.", list[..list.len().min(8)].join(", ")));
            }
        }
        for s in &self.machines {
            let n = count.get(s.kind.word()).and_then(Value::as_u64).unwrap_or(0);
            count.insert(s.kind.word().into(), json!(n + 1));
            let reach = machines::reach(s.kind, s.size);
            if (g.cell(s.at - reach * 0.8).is_none()) || g.cell(s.at + reach * 0.8).is_none() {
                look.push(format!("The {} at {} stands too near the edge of the ground.", s.kind.word(), said(s.at)));
            }
            for o in self.machines.iter().take_while(|o| *o != s) {
                if o.at.distance(s.at) < (reach + machines::reach(o.kind, o.size)) * 0.8 {
                    look.push(format!("The {} and the {} at {} are very near each other.", o.kind.word(), s.kind.word(), said(s.at)));
                }
            }
        }
        let (at, way) = begin(self);
        json!({
            "size": [g.deep, g.wide],
            "metres": [tenth(g.deep as f64 / 125.0), tenth(g.wide as f64 / 125.0)],
            "highest": self.high.iter().max(),
            "roads": roads,
            "built": count,
            "car_starts": { "at": said(at), "turn": (-way.x).atan2(-way.y).to_degrees().round().rem_euclid(360.0) },
            "look_at_this": look,
        })
    }

    /// The names of the single parts that stand on it.
    pub fn parts(&self) -> Vec<&str> {
        self.stuff.iter().filter_map(|s| if let Stuff::Part { name, .. } = s { Some(name.as_str()) } else { None }).collect()
    }
}

impl Way {
    /// How tightly it bends where it does most (the radius of its middle, studs), and where.
    fn bend(&self) -> (f64, DVec2) {
        let (n, by) = (self.at.len(), 4);
        let all = if self.closed { 0..n } else { by..n.saturating_sub(by).max(by) };
        all.map(|i| {
            let [a, b, c] = [i + n - by, i, i + by].map(|k| self.at[k % n]);
            let (u, v) = (b - a, c - b);
            let turn = u.perp_dot(v).atan2(u.dot(v)).abs();
            ((u.length() + v.length()) / 2.0 / turn.max(1e-6), b)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap_or((f64::MAX, DVec2::ZERO))
    }
}

impl Stuff {
    fn name(&self) -> String {
        match self {
            Stuff::What(w, _) => STANDS.iter().find(|s| s.1 == *w).map_or("thing", |s| s.0).into(),
            Stuff::Block { .. } => "block".into(),
            Stuff::Sign { wide: None, .. } => "sign".into(),
            Stuff::Sign { .. } => "gate".into(),
            Stuff::Part { name, .. } => format!("part {name}"),
        }
    }
}

// ---------------------------------------------------------------- the person's own, in files

/// Where the playgrounds are that the person keeps.
pub fn folder() -> Option<PathBuf> {
    Some(crate::settings_path()?.parent()?.join("playgrounds"))
}

/// A name as a file can have it.
fn file_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '-' } else { c }).collect();
    let s = s.trim_matches(|c: char| c == '.' || c.is_whitespace()).to_string();
    // (Windows keeps some names for itself)
    let first = s.split('.').next().unwrap_or("").trim().to_uppercase();
    let kept = ["CON", "PRN", "AUX", "NUL"].contains(&first.as_str()) || first.len() == 4 && (first.starts_with("COM") || first.starts_with("LPT")) && first.ends_with(|c: char| c.is_ascii_digit());
    if kept || s.is_empty() { format!("_{s}") } else { s }
}

/// What is kept in a folder: the names and their files.
pub fn kept(folder: &std::path::Path) -> Vec<(String, PathBuf)> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let mut all: Vec<_> = all.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"))).map(|p| (p.file_stem().unwrap_or_default().to_string_lossy().to_string(), p)).collect();
    all.sort_by_key(|x| x.0.to_lowercase());
    all
}

/// Keeps one under its name. Another of that name is only replaced when that is wanted.
pub fn keep(folder: &std::path::Path, v: &Value, replace: bool) -> Result<PathBuf, String> {
    let name = v.get("name").and_then(Value::as_str).unwrap_or("").trim();
    if name.is_empty() {
        return Err("It needs a name to be saved.".into());
    }
    let to = folder.join(file_name(name) + ".json");
    let text = serde_json::to_string_pretty(v).unwrap_or_default();
    if !replace && std::fs::read_to_string(&to).is_ok_and(|old| old != text) {
        return Err(format!("There is already one that is called {name:?}. Give this one another name, or replace that one."));
    }
    std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&to, text)).map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(to)
}

/// Reads one from a file.
pub fn open(path: &std::path::Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("{}: {e}", path.display()))?;
    Land::read(&v)?;
    Ok(v)
}

/// Where the car begins: a place behind the line of the lap, where it was said, or the middle.
pub fn begin(m: &Made) -> (DVec2, DVec2) {
    if let Some((at, yaw)) = m.start {
        return (at, DVec2::new(-yaw.sin(), -yaw.cos()));
    }
    match m.ways.iter().find(|w| w.lap) {
        Some(w) => {
            let n = w.at.len();
            let back = ((w.half * 1.1 + 8.0) / 2.0) as usize % n;
            let i = (n - back) % n;
            (w.at[i], (w.at[(i + 1) % n] - w.at[i]).normalize_or(DVec2::NEG_Y))
        }
        None => (DVec2::ZERO, DVec2::NEG_Y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::drive::{tests::model, Car, Order};
    use crate::play::floor::{Do, Item, Kind};
    use crate::play::tests::{opened, playing};

    fn land(build: Value) -> Land {
        Land::read(&json!({ "name": "A place", "ground": { "size": [200, 160], "high": 4, "paint": "grass" }, "build": build })).unwrap()
    }

    #[test]
    fn its_own_lands_are_as_they_should_be() {
        for (n, own) in OWN.iter().enumerate() {
            let l = of(n);
            assert_eq!((own.0, n), (OWN[super::own(own.0).unwrap()].0, n));
            for size in 0..3 {
                let m = Made::of(l, Some(size));
                let r = m.report();
                assert!(m.notes.is_empty() && r["look_at_this"].as_array().unwrap().iter().all(|s| s.as_str().unwrap().contains("is that meant")), "{} {size}: {r}", own.0);
                // Nowhere steeper than a car could stand on.
                let g = m.grid;
                let steps = (0..m.high.len()).filter(|k| k % g.wide > 0).map(|k| m.high[k].abs_diff(m.high[k - 1]));
                assert!(steps.max().unwrap() <= STEEP as u16 && *m.high.iter().min().unwrap() >= 1);
            }
        }
    }

    #[test]
    fn what_is_wrong_with_a_description_is_told() {
        let wrong = |v: Value, says: &str| {
            let e = Land::read(&v).unwrap_err();
            assert!(e.contains(says), "{e}");
        };
        let one = |p: Value| json!({ "ground": {}, "build": [{ "what": "tree", "at": [0, 0] }, p] });
        wrong(json!({ "ground": { "size": [4, 4] } }), "from 16 to 1600");
        wrong(json!({ "ground": { "colour": 4 } }), "ground has no \"colour\". It can have: size");
        wrong(one(json!({ "at": [0, 0] })), "build[1] what is missing");
        wrong(one(json!({ "what": "volcano" })), "there is no \"volcano\" to build. There are: hill");
        wrong(one(json!({ "what": "hill", "at": [0, 0], "size": [20, 20] })), "build[1] hill: high is missing");
        wrong(one(json!({ "what": "hill", "at": [0], "size": [20, 20], "high": 4 })), "at is [ahead, right]");
        wrong(one(json!({ "what": "hill", "at": [0, 0], "size": [20, 20], "high": 4, "paint": "gras" })), "there is no paint \"gras\": grass, dry");
        wrong(one(json!({ "what": "road", "through": [[0, 0]] })), "through is a list of places");
        wrong(one(json!({ "what": "road", "lap": true, "through": [[0, 0], [50, 0]] })), "must be closed");
        wrong(one(json!({ "what": "sign", "text": "A~B" })), "there is no '~'");
        wrong(one(json!({ "what": "row", "of": "house", "through": [[0, 0], [50, 0]] })), "of is one of tree");
    }

    /// Places are ahead and to the right of the middle, turns to the right, heights in plates.
    #[test]
    fn things_are_where_they_were_said_to_be() {
        let l = land(json!([
            { "what": "level", "at": [40, 30], "size": [20, 20], "high": 30, "soft": 30 },
            { "what": "jump", "at": [-50, -40], "size": [30, 10], "turn": 90, "high": 12 },
            { "what": "tree", "at": [40, 30] },
            { "what": "block", "at": [0, 0], "size": [40, 4], "high": 9, "turn": 90 },
            { "what": "start", "at": [-80, 10], "turn": 90 }
        ]));
        let m = Made::new(&l);
        let high = |ahead: f64, right: f64| m.level(DVec2::new(-right, -ahead)) / 8.0;
        assert_eq!((high(40.0, 30.0), high(-40.0, -30.0), high(90.0, 30.0) as i32, high(300.0, 0.0)), (30.0, 4.0, 4, 0.0));
        // It rises to the right, where it is turned to.
        assert!(high(-50.0, -27.0) > 9.0 && high(-50.0, -53.0) < 6.0 && high(-36.0, -40.0) < 5.0, "{} {}", high(-50.0, -27.0), high(-50.0, -53.0));
        assert_eq!(m.placed[0].up, 240.0, "the tree stands on the pad");
        let (at, way) = begin(&m);
        assert!(at == DVec2::new(-10.0, 80.0) && way.distance(DVec2::new(-1.0, 0.0)) < 1e-9, "{at} {way}");
        // The same as the wheels feel it, wherever it lies and however it is turned.
        let (middle, yaw) = (DVec3::new(900.0, 0.0, -400.0), 0.7);
        let t = m.turf(middle, yaw);
        let on = |ahead: f64, right: f64| t.high(middle + DQuat::from_rotation_y(yaw) * DVec3::new(-right, 0.0, -ahead) * 20.0);
        assert!((on(40.0, 30.0) - 240.0).abs() < 0.1 && (on(-40.0, -30.0) - 32.0).abs() < 0.1 && on(140.0, 0.0) == 0.0);
        // A line of sight ends on it.
        let eye = middle + DQuat::from_rotation_y(yaw) * DVec3::new(-30.0, 0.0, -40.0) * 20.0 - DVec3::Y * 900.0;
        assert!((t.meets(eye, DVec3::Y).unwrap().y + 240.0).abs() < 1.0);
    }

    #[test]
    fn too_steep_ground_is_made_gentler_and_that_is_told() {
        let m = Made::new(&land(json!([{ "what": "level", "at": [0, 0], "size": [40, 40], "high": 90, "soft": 0 }])));
        assert!(m.notes[0].contains("too steep") && m.high.windows(2).enumerate().filter(|(k, _)| (k + 1) % m.grid.wide != 0).all(|(_, w)| w[0].abs_diff(w[1]) <= 2));
        let r = Made::new(&land(json!([
            { "what": "road", "wide": 20, "through": [[-60, 0, 4], [0, 0, 60], [60, 0, 4]] },
            { "what": "stone", "at": [30, 0] },
            { "what": "pillar", "at": [0, 300] },
            { "what": "gate", "at": [20, 0], "wide": 30, "text": "ΠΑΜΕ" }
        ]))).report();
        let look = r["look_at_this"].to_string();
        assert!(look.contains("many cars don't get up") && look.contains("stone at [30") && look.contains("pillar at [0") && !look.contains("gate at"), "{look}");
        assert_eq!((r["built"]["gate"].as_u64(), r["size"].to_string().as_str()), (Some(1), "[200,160]"));
    }

    #[test]
    fn a_car_goes_over_hills_and_what_is_loose_lies_on_them() {
        let l = land(json!([
            { "what": "road", "wide": 40, "through": [[-90, 0, 4], [-40, 0, 4], [0, 0, 20], [40, 0, 20], [90, 0, 6]] },
            { "what": "start", "at": [-70, 0] }
        ]));
        let mut ed = playing(model(40));
        ed.floor(Do::Add(Kind::Cone)).unwrap();
        ed.floor(Do::Put(Box::new(Item::land(l)))).unwrap();
        let p = ed.play();
        assert!(p.ground.items.len() == 1 && p.ground.course.is_none(), "what stood there before is gone");
        let at = |p: &crate::play::Play| p.car.as_ref().unwrap().weight().1;
        let rest = -at(p).y - 32.0;
        assert!((at(p) - DVec3::new(0.0, at(p).y, 1400.0)).length() < 60.0 && rest > 0.0, "{}", at(p));
        let mut top = 0.0f64;
        for _ in 0..600 {
            p.run(1.0 / 60.0, &crate::play::Wish { ahead: 1.0, ..Default::default() });
            top = top.max(-at(p).y);
            if at(p).z < -1100.0 {
                break;
            }
        }
        let c = p.car.as_ref().unwrap();
        assert!((top - rest - 160.0).abs() < 25.0 && at(p).z < -1100.0 && c.stands(), "{top} {rest} {}", at(p));
        // Back to the start, which is on it.
        p.restart();
        assert!((at(p).z - 1400.0).abs() < 60.0);
        ed.floor(Do::Put(Box::new(Item { at: [0.0, -400.0], ..Item::new(Kind::Cone, 1) }))).unwrap();
        let p = ed.play();
        let low = p.car.as_ref().unwrap().world.things.last().unwrap().depth();
        assert!((low + 160.0).abs() < 6.0, "{low}");
    }

    /// A model keeps it, and a file does, with what lies on it.
    #[test]
    fn it_is_kept_and_read_back() {
        let v = json!({ "name": "Mine: a <test>", "ground": { "size": [120, 120], "high": 4 }, "build": [
            { "what": "road", "lap": true, "closed": true, "wide": 16, "through": [[-40, -40], [-40, 40], [40, 40], [40, -40]] }, { "what": "tree", "at": [0, 0] }
        ], "things": [{ "kind": "ball", "at": [10, -20], "turn": 0, "size": 1, "colour": 4 }] });
        let mut ed = opened();
        ed.lay_playground(&v).unwrap();
        ed.keep_controls();
        assert!(ed.play().ground.course.is_some());
        let sm = ed.sm();
        let back = ed.doc.floor(&sm);
        assert!(back.len() == 2 && back[0].described().unwrap().json()["build"] == v["build"] && back[1].at == [400.0, -200.0], "{back:?}");
        ed.play = None;
        assert_eq!(ed.play().ground.items.len(), 2);
        let now = ed.playground().unwrap();
        assert_eq!((&now["ground"], &now["build"], &now["things"][0]["at"]), (&v["ground"], &v["build"], &json!([10.0, -20.0])));
        // (a file)
        let dir = std::env::temp_dir().join(format!("bc-lands-{}", std::process::id()));
        let file = keep(&dir, &now, false).unwrap();
        assert!(file.file_name().unwrap() == "Mine- a -test-.json" && open(&file).unwrap() == now && keep(&dir, &now, false).is_ok());
        let mut other = now.clone();
        other["build"] = json!([]);
        assert!(keep(&dir, &other, false).unwrap_err().contains("already one") && keep(&dir, &other, true).is_ok());
        assert!(kept(&dir).len() == 1 && kept(&dir)[0].0 == "Mine- a -test-" && file_name("con") == "_con" && file_name("..") == "_");
        std::fs::remove_dir_all(dir).unwrap();
        // Something wrong in it changes nothing.
        let bad = json!({ "ground": {}, "build": [], "things": [{ "kind": "whale", "at": [0, 0] }] });
        assert!(ed.lay_playground(&bad).unwrap_err().contains("not \"whale\"") && ed.play().ground.items.len() == 2);
    }

    /// The laps of the off-road course are counted on its hills, and a car gets round with the strength of its motor.
    #[test]
    fn the_off_road_course_has_a_lap() {
        let mut ed = playing(model(40));
        ed.floor(Do::Add(Kind::Land)).unwrap();
        let p = ed.play();
        let c = p.ground.course.as_ref().unwrap();
        assert!((10.0..30.0).contains(&c.long()) && c.checks() >= 8, "{} {}", c.long(), c.checks());
        let (lib, parts, weights) = &mut model(40);
        let mut car = Car::new(lib, parts, weights).unwrap();
        car.world.turf = p.ground.turf.clone();
        let (at, way) = p.ground.begin.unwrap();
        car.put(at, way.x.atan2(way.z) - car.ahead.x.atan2(car.ahead.z));
        car.settle();
        let was = car.weight().1;
        (0..60).for_each(|_| car.run(1.0 / 60.0, &[Order { to: 0.0, hold: true }]));
        assert!(car.stands() && car.weight().1.distance(was) < 4.0, "it stands at the start");
    }
}
