//! What stands on Play's floor besides the car: ramps, bumps, stairs, walls, cones, bricks, balls and other models of
//! the person, and those parts of the model that are not part of the car.
//!
//! They are kept in the model as notes, one line each: `0 !BRICKCRAFT FLOOR ramp at=120,-300 turn=90 size=1`; another
//! model with its parts on the lines after it, so that it is there wherever the file is opened.

use super::sky::Sky;
use super::keys::{Input, Mouse, Now};
use super::land::{self, Land, Made};
use super::Play;
use crate::App;
use crate::editor::Editor;
use crate::i18n::t;
use crate::ldraw::{Document, Instance, Line, Places, SubModel};
use crate::motion::drive;
use crate::motion::things::{Thing, Turf};
use crate::look;
use crate::render::Mesh;
use crate::tools::Icon;
use eframe::egui::{self, Rect};
use glam::{DVec3, Mat4, Vec3};
use std::sync::Arc;

pub const FLOOR: &str = "0 !BRICKCRAFT FLOOR ";
/// The parts of another model, each after this as LDraw writes it.
pub const PART: &str = "0 !BRICKCRAFT FLOOR + ";
/// So much bigger or smaller is each of the three sizes.
const SIZES: [f64; 3] = [0.6, 1.0, 1.7];
/// How far a thing moves at least when it is dragged (half a stud), and how far the wheel turns it (degrees).
const GRID: f64 = 10.0;
pub const TURN: f64 = 15.0;
/// The most things that can be there, and the most parts of another model.
const MOST: usize = 160;
const PARTS: usize = 3000;
const COLOURS: [u32; 5] = [4, 14, 1, 2, 25];
/// Those of what shines.
const LIGHTS: [u32; 5] = [322, 25, 5, 27, 226];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Ramp,
    Bumps,
    Stairs,
    Wall,
    Cone,
    Ball,
    Brick,
    /// A wall of loose bricks.
    Pile,
    /// Bricks that shine.
    Light,
    /// A pallet with a load, for a forklift.
    Pallet,
    Barrel,
    Model,
    /// The timed track (`track.rs`).
    Track,
    /// Ground that isn't level (`land.rs`): the off-road course, the showroom, or one that was described.
    Land,
}

impl Kind {
    pub const ALL: [Kind; 14] = [Kind::Ramp, Kind::Bumps, Kind::Stairs, Kind::Wall, Kind::Cone, Kind::Ball, Kind::Brick, Kind::Pile, Kind::Light, Kind::Pallet, Kind::Barrel, Kind::Model, Kind::Track, Kind::Land];

    /// As it is written in a file.
    pub fn word(self) -> &'static str {
        ["ramp", "bumps", "stairs", "wall", "cone", "ball", "brick", "brick-wall", "light", "pallet", "barrel", "model", "track", "land"][self as usize]
    }

    pub fn of(word: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.word() == word)
    }

    pub fn name(self) -> &'static str {
        ["Ramp", "Bumps", "Stairs", "Wall", "Cone", "Ball", "Brick", "Brick wall", "Glowing brick", "Pallet", "Barrel", "Model", "Track", "Playground"][self as usize]
    }

    pub fn tip(self) -> &'static str {
        [
            "A ramp to drive up and jump from. Two of them back to back make a hill.",
            "Four low bumps: the best way to see springs at work.",
            "Three steps up and three down.",
            "A wall that stands fast.",
            "A cone to drive round, or to knock over.",
            "A ball to push.",
            "A loose brick to push or to lift.",
            "A wall of loose bricks to knock down.",
            "Bricks that shine. At night and in Render they light up what is round them. Each new one has another colour.",
            "A pallet with a load. The forks of a forklift go in under it.",
            "A barrel to push, to roll or to lift.",
            "Another model of yours, from a file. It stands fast, or can be pushed.",
            "A kart track with a lap clock. The car begins at its start.",
            "Ground with hills and roads of its own.",
        ][self as usize]
    }

    fn colour(self) -> u32 {
        [14, 25, 1, 72, 25, 4, 4, 4, 322, 1, 25, 16, 16, 16][self as usize]
    }

    fn fixed(self) -> bool {
        matches!(self, Kind::Ramp | Kind::Bumps | Kind::Stairs | Kind::Wall | Kind::Model | Kind::Track | Kind::Land)
    }

    /// Whether everything else stands on it: there is only one.
    pub fn ground(self) -> bool {
        matches!(self, Kind::Track | Kind::Land)
    }
}

/// One thing as the person put it there.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub kind: Kind,
    pub size: usize,
    pub at: [f64; 2],
    /// Degrees, to the right as seen from above.
    pub turn: f64,
    pub colour: u32,
    /// Another model: whether it can be pushed, its name and its parts.
    pub loose: bool,
    pub name: String,
    pub parts: Arc<Vec<(u32, Mat4, String)>>,
    /// The track: which way round, and the best times, each with the layout, its size and how strong the motors were.
    /// A land: which of `land::OWN`, or past those when it has its own description.
    pub layout: usize,
    pub best: Vec<[f64; 4]>,
    pub land: Option<Arc<Land>>,
}

impl Item {
    pub fn new(kind: Kind, size: usize) -> Item {
        Item { kind, size, at: [0.0; 2], turn: 0.0, colour: kind.colour(), loose: false, name: String::new(), parts: Default::default(), layout: 0, best: vec![], land: None }
    }

    /// A land that was described.
    pub fn land(l: Land) -> Item {
        Item { name: l.name.clone(), layout: land::OWN.len(), land: Some(Arc::new(l)), ..Item::new(Kind::Land, 1) }
    }

    /// What a land is made of, and that made.
    pub fn described(&self) -> Option<&Arc<Land>> {
        (self.kind == Kind::Land).then(|| self.land.as_ref().unwrap_or_else(|| land::of(self.layout)))
    }

    pub fn made(&self) -> Option<Arc<Made>> {
        self.described().map(|l| Made::of(l, self.land.is_none().then_some(self.size)))
    }

    /// Whether both are the same ground, as big or not.
    fn same_ground(&self, o: &Item) -> bool {
        self.kind == o.kind && (self.kind == Kind::Track || self.layout == o.layout && self.land.is_none() && o.land.is_none())
    }

    pub fn called(&self) -> String {
        match self.kind {
            Kind::Model | Kind::Land if !self.name.is_empty() => self.name.clone(),
            Kind::Land if self.land.is_none() => t(land::OWN[self.layout.min(land::OWN.len() - 1)].1).to_string(),
            k => t(k.name()).to_string(),
        }
    }

    fn lines(&self) -> Vec<String> {
        let mut s = format!("{FLOOR}{} at={:.0},{:.0}", self.kind.word(), self.at[0], self.at[1]);
        if self.turn != 0.0 {
            s += &format!(" turn={:.0}", self.turn);
        }
        if self.kind != Kind::Model {
            s += &format!(" size={}", self.size);
        }
        if self.colour != self.kind.colour() {
            s += &format!(" colour={}", self.colour);
        }
        if self.loose {
            s += " loose";
        }
        if self.kind == Kind::Land {
            s += &land::OWN.get(self.layout).map(|o| format!(" of={}", o.0)).unwrap_or_default();
        } else if self.layout > 0 {
            s += &format!(" way={}", self.layout);
        }
        if !self.best.is_empty() {
            s += &format!(" best={}", self.best.iter().map(|b| format!("{}/{}/{:.1}/{:.2}", b[0], b[1], b[2], b[3])).collect::<Vec<_>>().join(","));
        }
        if !self.name.is_empty() {
            s += &format!(" name={}", self.name);
        }
        let part = |p: &(u32, Mat4, String)| format!("{PART}{}", line(p.0, p.1, &p.2).text());
        std::iter::once(s).chain(self.parts.iter().map(part)).chain(self.land.iter().flat_map(|l| l.lines())).collect()
    }

    fn parse(s: &str) -> Option<Item> {
        let (s, name) = s.split_once(" name=").unwrap_or((s, ""));
        let mut words = s.split_whitespace();
        let mut i = Item::new(Kind::of(words.next()?)?, 1);
        i.name = name.trim().to_string();
        if i.kind == Kind::Land {
            i.layout = land::OWN.len();
        }
        let num = |v: &str| v.parse::<f64>().ok().filter(|x| x.is_finite() && x.abs() < 1e6);
        for w in words {
            match w.split_once('=') {
                Some(("at", v)) => {
                    let mut p = v.split(',').map(num);
                    i.at = [p.next()??, p.next()??];
                }
                Some(("turn", v)) => i.turn = num(v)?.rem_euclid(360.0),
                Some(("size", v)) => i.size = v.parse::<usize>().ok()?.min(SIZES.len() - 1),
                Some(("colour", v)) => i.colour = v.parse().ok()?,
                Some(("way", v)) => i.layout = v.parse::<usize>().ok()?.min(super::track::LAYOUTS.len() - 1),
                Some(("of", v)) => i.layout = land::own(v)?,
                Some(("best", v)) => {
                    let one = |b: &str| <[f64; 4]>::try_from(b.split('/').filter_map(num).collect::<Vec<_>>()).ok();
                    i.best = v.split(',').filter_map(one).filter(|b| b[3] > 0.0).take(100).collect();
                }
                _ => i.loose |= w == "loose",
            }
        }
        Some(i)
    }
}

fn line(color: u32, m: Mat4, name: &str) -> crate::ldraw::PartLine {
    crate::ldraw::PartLine { color, m, name: name.to_string(), orig: None, hidden: false, glow: None, glue: None, play: None }
}

fn part_of(raw: &str) -> Option<crate::ldraw::PartLine> {
    Document::parse(raw.strip_prefix(PART)?.as_bytes()).lines.into_iter().find_map(|l| if let Line::Part(p) = l { Some(p) } else { None })
}

/// The line of another model's part for a model whose parts are in the places of `to`.
pub fn moved(raw: &str, from: Places, to: Places) -> Option<String> {
    let mut p = part_of(raw)?;
    from.changed_part(to, &mut p);
    Some(format!("{PART}{}", p.text()))
}

impl Document {
    /// What stands on the floor of this model.
    pub fn floor(&self, sm: &SubModel) -> Vec<Item> {
        let mut out: Vec<Item> = Vec::new();
        let mut said: Vec<Vec<serde_json::Value>> = Vec::new();
        for l in &self.lines[sm.start..sm.end] {
            let Line::Raw(r) = l else { continue };
            if let Some(p) = part_of(r) {
                if let Some(i) = out.last_mut().filter(|i| i.kind == Kind::Model) {
                    Arc::make_mut(&mut i.parts).push((p.color, p.m, p.name));
                }
            } else if let Some(v) = r.strip_prefix(land::LINE) {
                said.last_mut().into_iter().for_each(|s| s.extend(serde_json::from_str(v)));
            } else if let Some(i) = r.strip_prefix(FLOOR).and_then(Item::parse) {
                out.push(i);
                said.push(vec![]);
            }
        }
        for (i, s) in out.iter_mut().zip(said).filter(|x| x.0.kind == Kind::Land && x.0.layout >= land::OWN.len()) {
            i.land = Land::from_lines(&i.name, &s).map(Arc::new);
        }
        out.retain(|i| match i.kind {
            Kind::Model => !i.parts.is_empty(),
            Kind::Land => i.land.is_some() || i.layout < land::OWN.len(),
            _ => true,
        });
        out
    }

    fn set_floor(&mut self, sm: &SubModel, items: &[Item]) {
        let mut end = sm.end;
        for i in (sm.start..sm.end).rev() {
            if matches!(&self.lines[i], Line::Raw(r) if r.starts_with(FLOOR)) {
                self.lines.remove(i);
                end -= 1;
            }
        }
        let first = (sm.start..end).find(|i| match &self.lines[*i] {
            Line::Part(_) => true,
            Line::Raw(r) => crate::ldraw::is_step(r),
        });
        let at = first.unwrap_or(end);
        let new: Vec<Line> = items.iter().flat_map(Item::lines).map(Line::Raw).collect();
        self.lines.splice(at..at, new);
    }
}

// ---------------------------------------------------------------- on the floor

/// Whose thing it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Owner {
    /// Of those that the person put there.
    Item(usize),
    /// Parts of the model that stand beside the car.
    Apart(usize),
}

/// A thing as it is before anything moves it.
#[derive(Clone)]
pub struct Laid {
    pub owner: Owner,
    thing: Thing,
    /// Where it is from the middle of its item, and how it is turned there.
    off: DVec3,
    turn: f64,
}

/// A group of the model's parts that stands beside the car.
#[derive(Clone)]
pub struct Apart {
    pub parts: usize,
    at: DVec3,
    /// Degrees, for as long as it is played with.
    pub turn: f64,
}

/// What the person has hold of: where on the floor the hand took it, from its middle, and where the mouse was.
#[derive(Clone, Copy)]
pub struct Held {
    from: [f64; 2],
    mouse: egui::Pos2,
    moved: bool,
}

/// How something that came off looks: as only it does, or like one of the pieces that the things here can break into.
#[derive(Clone)]
pub enum Look {
    Own(Arc<Mesh>),
    Shard(usize),
}

/// Something that came off the car, or off one of the things: which of them that was.
#[derive(Clone)]
pub struct Fallen {
    pub id: u32,
    pub of: Option<usize>,
    pub look: Look,
    pub parts: Arc<Vec<Instance>>,
    /// Of what came off a car: which player's, and which of its shapes that car has had since then.
    pub who: usize,
    pub shape: u32,
}

impl Fallen {
    pub fn own(&self) -> bool {
        matches!(self.look, Look::Own(_))
    }
}

#[derive(Default)]
pub struct Ground {
    pub items: Vec<Item>,
    laid: Vec<Laid>,
    /// Which of the meshes each thing of `laid` has.
    looks: Vec<usize>,
    meshes: Vec<Arc<Mesh>>,
    /// The parts of each of them; none for what is only built for its look (`bricks::Kit`).
    parts: Vec<Vec<Instance>>,
    pub apart: Vec<Apart>,
    apart_laid: Vec<(Laid, Arc<Mesh>, Vec<Instance>)>,
    pub picked: Option<Owner>,
    pub held: Option<Held>,
    /// Why something could not be put there, and since when that is shown.
    pub says: Option<(String, std::time::Instant)>,
    /// The track as it lies there, if there is one, what is solid on it, and how it looks once that was needed.
    pub course: Option<super::track::Course>,
    /// The ground where it isn't the plain floor, where the car begins on it and which way it looks there.
    pub turf: Option<Arc<Turf>>,
    pub begin: Option<(DVec3, DVec3)>,
    pub land: Option<Arc<Made>>,
    /// The machines on it.
    pub machines: Vec<super::machines::Installed>,
    /// The box round each item, in its own frame.
    boxes: Vec<[DVec3; 2]>,
    /// The wheels of the cars of a derby: which thing each is on, how it looks and where it is on that.
    rolling: Vec<(usize, usize, Mat4)>,
    /// The items as the model has them.
    kept: Vec<Item>,
    walls: Vec<Laid>,
    /// What fell off the car and what broke off the things: the last things in its world.
    pub(super) fallen: Vec<Fallen>,
    /// How many ever did.
    count: u32,
    scenery: Option<super::bricks::Scenery>,
    /// What the walls can fall apart into, and how that looks.
    broken: Option<Arc<super::bricks::Broken>>,
    shards: Vec<Arc<Mesh>>,
}

impl Ground {
    /// How many there are besides the ground they stand on.
    pub fn count(&self) -> usize {
        self.items.iter().filter(|i| !i.kind.ground()).count()
    }

    /// How high the plates of the land are, if it has any.
    pub(super) fn steps(&self) -> Option<super::skids::Steps<'_>> {
        let (m, t) = (self.land.as_ref()?, self.turf.as_ref().filter(|t| t.hilly())?);
        Some(super::skids::Steps { turf: t, low: m.grid.low, wide: m.grid.wide, high: &m.high })
    }

    /// The track or the land.
    pub fn under(&self) -> Option<&Item> {
        self.items.iter().find(|i| i.kind.ground())
    }

    /// How high the ground is there.
    pub fn high(&self, p: DVec3) -> f64 {
        self.turf.as_ref().map_or(0.0, |t| t.high(p))
    }

    /// How high something stands: what stands fast is as low as the ground under it, all else on top of it.
    fn level(&self, [low, high]: [DVec3; 2], at: DVec3, yaw: f64, fixed: bool) -> f64 {
        let Some(t) = self.turf.as_ref().filter(|t| t.hilly()) else { return 0.0 };
        let (q, size) = (glam::DQuat::from_rotation_y(yaw), high - low);
        let n = |x: f64| (x / 20.0).ceil().clamp(1.0, 24.0) as i32;
        let (a, b) = (n(size.x), n(size.z));
        let all = (0..=a).flat_map(|i| (0..=b).map(move |j| DVec3::new(low.x + size.x * i as f64 / a as f64, 0.0, low.z + size.z * j as f64 / b as f64)));
        let all = all.map(|p| t.high(at + q * p));
        if fixed { all.fold(f64::MAX, f64::min) } else { all.fold(0.0, f64::max) }
    }

    pub fn track(&self) -> Option<&Item> {
        self.items.iter().find(|i| i.kind == Kind::Track)
    }

    /// The place and the turn (radians) of a thing at the start.
    fn start(&self, l: &Laid) -> (DVec3, f64) {
        match l.owner {
            Owner::Item(i) => {
                let (it, yaw) = (&self.items[i], self.items[i].turn.to_radians());
                let at = DVec3::new(it.at[0], 0.0, it.at[1]);
                let up = if it.kind.ground() { 0.0 } else { self.level(self.boxes[i], at, yaw, it.kind.fixed() && !it.loose) };
                (at - DVec3::Y * up + glam::DQuat::from_rotation_y(yaw) * l.off, yaw + l.turn)
            }
            Owner::Apart(g) => {
                let (at, yaw) = (self.apart[g].at, self.apart[g].turn.to_radians());
                let mut t = l.thing.clone();
                t.put(DVec3::ZERO, 0.0);
                (at - DVec3::Y * self.level(t.bounds().into(), at, yaw, false), yaw)
            }
        }
    }

    pub fn turned(&self, o: Owner) -> f64 {
        match o {
            Owner::Item(i) => self.items[i].turn,
            Owner::Apart(g) => self.apart[g].turn,
        }
    }

    fn all(&self) -> impl Iterator<Item = &Laid> {
        self.apart_laid.iter().map(|x| &x.0).chain(&self.laid).chain(&self.walls)
    }

    /// One for each thing but the walls of the track, then those of the track, and what fell off the car.
    pub fn meshes(&self) -> impl Iterator<Item = &Arc<Mesh>> {
        self.apart_laid.iter().map(|x| &x.1).chain(&self.meshes).chain(self.scenery.iter().flat_map(|s| &s.meshes)).chain(&self.shards).chain(self.fallen.iter().filter_map(|f| if let Look::Own(m) = &f.look { Some(m) } else { None }))
    }

    /// The parts that each of the `meshes` is built of, where that is known.
    pub fn parts(&self) -> impl Iterator<Item = &[Instance]> {
        let none = self.scenery.iter().flat_map(|s| s.meshes.iter().map(|_| &[][..]));
        let shards = self.broken.iter().flat_map(|b| &b.shards).map(|s| &s.parts[..]).take(self.shards.len());
        self.apart_laid.iter().map(|x| &x.2[..]).chain(self.parts.iter().map(|p| &p[..])).chain(none).chain(shards).chain(self.fallen.iter().filter(|f| f.own()).map(|f| &f.parts[..]))
    }

    /// Where each thing and all of the track is, seen from `base`, and which of the meshes it has.
    /// (`view`: from where to where it is looked at; what is in the way there is left out.)
    pub fn poses(&self, things: &[Thing], base: DVec3, view: Option<(DVec3, DVec3)>) -> Vec<(usize, Mat4)> {
        let hides = |t: &Thing| {
            let Some((eye, to)) = view else { return false };
            let (far, way) = (eye.distance(to), (to - eye).normalize_or(DVec3::Y));
            t.hit(eye, way).is_some_and(|d| d < far * 0.9 && t.bounds().1.distance(t.bounds().0) > 150.0)
        };
        let first = self.apart_laid.len();
        let look = |k: usize| if k < first { k } else { first + self.looks[k - first] };
        let mut out: Vec<(usize, Mat4)> = things.iter().take(first + self.laid.len()).enumerate().filter(|t| !t.1.gone).map(|(k, t)| (look(k), t.pose(base))).collect();
        out.extend(self.rolling.iter().filter_map(|(k, mesh, m)| Some((first + mesh, things.get(first + k).filter(|t| !t.gone)?.pose(base) * *m))));
        let n = first + self.meshes.len();
        if let (Some(s), Some(i)) = (&self.scenery, self.under()) {
            let to = Mat4::from_translation((DVec3::new(i.at[0], 0.0, i.at[1]) - base).as_vec3()) * Mat4::from_rotation_y(i.turn.to_radians() as f32);
            out.extend(s.at.iter().map(|(k, m)| (n + k, to * *m)));
            // (what is broken is drawn in its pieces)
            let walls = things.get(self.apart_laid.len() + self.laid.len()..).unwrap_or_default();
            out.extend(s.props.iter().zip(walls).filter(|x| !x.1.gone && !hides(x.1)).map(|((k, m), _)| (n + k, to * *m)));
        }
        let n = n + self.scenery.as_ref().map_or(0, |s| s.meshes.len());
        let m = n + self.shards.len();
        let first = things.len().saturating_sub(self.fallen.len());
        let mut own = m..;
        out.extend(things[first..].iter().zip(&self.fallen).map(|(t, f)| (if let Look::Shard(k) = f.look { n + k } else { own.next().unwrap() }, t.pose(base))));
        out
    }

    /// Which of the meshes a laid thing has now (for tests).
    #[cfg(test)]
    pub fn look_of(&self, laid: usize) -> usize {
        self.looks[laid]
    }

    /// Which of the things in the car's world are its.
    pub fn of(&self, o: Owner) -> Vec<usize> {
        self.all().enumerate().filter(|l| l.1.owner == o).map(|l| l.0).collect()
    }

    pub fn owner(&self, thing: usize) -> Option<Owner> {
        self.all().nth(thing).map(|l| l.owner)
    }
}

impl Play {
    /// Something came off the car, or off thing `of`, and is a thing of its own now.
    pub(super) fn fell_off(&mut self, of: Option<usize>, look: Look, parts: Arc<Vec<Instance>>, thing: Thing) {
        self.ground.count += 1;
        let f = Fallen { id: self.ground.count, of, look, parts, who: self.who, shape: self.trail.next_shape() };
        self.trail.fell(&f, &thing);
        self.ground.fallen.push(f);
        self.car.iter_mut().for_each(|c| c.world.things.push(thing.clone()));
    }

    /// These things in the car's world fell apart: their pieces are its last things, in that order.
    pub(super) fn fell_apart(&mut self, broken: Vec<(usize, std::ops::Range<usize>)>) {
        let Some(c) = &self.car else { return };
        let first = self.ground.all().count();
        for (n, which) in broken {
            self.heard.get_or_insert_default().snaps += which.len();
            for k in which {
                self.ground.count += 1;
                let f = Fallen { id: self.ground.count, of: Some(n), look: Look::Shard(k), parts: Default::default(), who: 0, shape: 0 };
                self.trail.fell(&f, &c.world.things[first + self.ground.fallen.len()]);
                self.ground.fallen.push(f);
            }
        }
        self.tidy();
    }

    /// Takes away the pieces that have lain about longest when there are too many.
    fn tidy(&mut self) {
        const MANY: usize = 420;
        let Some(c) = &mut self.car else { return };
        let mut over = self.ground.fallen.len().saturating_sub(MANY);
        let mut k = self.ground.all().count();
        self.ground.fallen.retain(|f| {
            let goes = over > 0 && f.of.is_some() && !c.world.things[k].moves();
            if goes {
                c.world.things.remove(k);
                over -= 1;
            } else {
                k += 1;
            }
            !goes
        });
    }

    /// These that fell off are gone.
    pub(super) fn sweep(&mut self, goes: impl Fn(&Fallen) -> bool) {
        let Some(c) = &mut self.car else { return };
        let mut k = c.world.things.len() - self.ground.fallen.len();
        self.ground.fallen.retain(|f| {
            let goes = goes(f);
            if goes { drop(c.world.things.remove(k)) } else { k += 1 }
            !goes
        });
    }

    /// What fell off lies there again as it did, with its things, after the others were made anew.
    fn bring_back(&mut self, fallen: Vec<Fallen>, things: impl Iterator<Item = Thing>) {
        self.ground.fallen = fallen;
        if let Some(c) = &mut self.car {
            c.world.things.extend(things);
        }
    }

    /// Puts everything where it is at the start.
    pub fn lay(&mut self) {
        self.each(Play::mend);
        self.ground.fallen.clear();
        self.trail.laid();
        let things: Vec<Thing> = (self.ground.all())
            .map(|l| {
                let mut t = l.thing.clone();
                let (at, yaw) = self.ground.start(l);
                t.put(at, yaw);
                t
            })
            .collect();
        if let Some(c) = &mut self.car {
            c.world = Default::default();
            c.world.things = things;
            c.world.shards = self.ground.broken.as_ref().map_or_else(Default::default, |b| b.things.clone());
            c.world.turf = self.ground.turf.clone();
            let first = self.ground.apart_laid.len();
            let under = self.ground.under().map(|i| (DVec3::new(i.at[0], 0.0, i.at[1]), glam::DQuat::from_rotation_y(i.turn.to_radians())));
            let all = self.ground.machines.iter().zip(self.ground.land.iter().flat_map(|m| &m.machines)).zip(std::iter::repeat(under));
            let all = all.filter_map(|((m, s), under)| {
                let ((to, q), (at, turn)) = (under?, s.place());
                let mut x = m.machine.clone();
                let from = first + m.first;
                x.parts.iter_mut().for_each(|n| *n += from);
                (x.shots, x.at, x.turn) = (x.shots.start + from..x.shots.end + from, to + q * at, q * turn);
                Some(x)
            });
            let all = all.collect();
            c.world.install(all);
        }
        self.count_up();
        self.rest = 0.0;
    }

    /// The boards of the machines show what those have to tell now.
    pub(super) fn count_up(&mut self) {
        let Some(c) = &self.car else { return };
        let mut rolling = Vec::new();
        for (m, w) in self.ground.machines.iter().zip(&c.world.machines) {
            for (n, d) in m.numbers.iter().zip(super::machines::shown(w.state.reads)) {
                self.ground.looks[*n] = m.digits + d;
            }
            for (k, (n, looks)) in m.machine.parts.iter().zip(&m.rivals).enumerate() {
                self.ground.looks[m.first + n] = looks[(w.state.minds[k].lost as usize).min(2)];
                let [front, rear] = w.wheels(k, super::rivals::RADIUS);
                let all = [front, front, rear, rear].into_iter().enumerate();
                rolling.extend(all.map(|(j, q)| (m.first + n, m.wheel, super::rivals::wheel_at(j, q))));
            }
        }
        self.ground.rolling = rolling;
    }

    /// Puts what is this one's there again, over what lies there now.
    pub fn put(&mut self, o: Owner) {
        self.trail.laid();
        let own = self.ground.of(o);
        let start: Vec<(DVec3, f64)> = self.ground.all().filter(|l| l.owner == o).map(|l| self.ground.start(l)).collect();
        let Some(c) = &mut self.car else { return };
        for (n, (at, yaw)) in own.iter().zip(start) {
            c.world.things[*n].put(at, yaw);
        }
        // (several belong on each other as they are)
        if let [n] = own[..] {
            if !c.world.things[n].fixed {
                c.world.clear(n);
            }
        }
        c.world.stir();
        self.rest = 0.0;
    }

    /// Where a thing is now, from above.
    pub fn middle(&self, o: Owner) -> [f64; 2] {
        let own = self.ground.of(o);
        match (o, &own[..], &self.car) {
            // One that was pushed is where it is, several are where they were put.
            (Owner::Item(_), [n], Some(c)) if !c.world.things[*n].fixed => [c.world.things[*n].origin().x, c.world.things[*n].origin().z],
            (Owner::Apart(_), [n], Some(c)) => [c.world.things[*n].at.0.x, c.world.things[*n].at.0.z],
            (Owner::Item(i), ..) => self.ground.items[i].at,
            (Owner::Apart(g), ..) => [self.ground.apart[g].at.x, self.ground.apart[g].at.z],
        }
    }

    /// Moves it there from wherever it is, unless the car stands there. Whether it did.
    pub fn move_to(&mut self, o: Owner, at: [f64; 2]) -> bool {
        let at = at.map(|x| (x / GRID).round() * GRID);
        let was = match o {
            Owner::Item(i) => self.ground.items[i].at,
            Owner::Apart(g) => [self.ground.apart[g].at.x, self.ground.apart[g].at.z],
        };
        let set = |p: &mut Play, at: [f64; 2]| match o {
            Owner::Item(i) => p.ground.items[i].at = at,
            Owner::Apart(g) => (p.ground.apart[g].at.x, p.ground.apart[g].at.z) = (at[0], at[1]),
        };
        // What the model has beside the car is moved by its middle.
        let to = match (o, self.ground.of(o).first(), &self.car) {
            (Owner::Apart(g), Some(n), Some(c)) => {
                let mid = glam::DQuat::from_rotation_y(self.ground.apart[g].turn.to_radians()) * c.world.things[*n].com;
                [at[0] - mid.x, at[1] - mid.z]
            }
            _ => at,
        };
        if to == was && self.middle(o) == at {
            return false;
        }
        set(self, to);
        self.put(o);
        if self.in_the_way() {
            set(self, was);
            self.put(o);
            return false;
        }
        true
    }

    /// The box of a thing on the floor, turned as it was put: its corners all round.
    pub fn outline(&self, o: Owner) -> Vec<DVec3> {
        let Some(c) = &self.car else { return vec![] };
        let q = glam::DQuat::from_rotation_y(self.ground.turned(o).to_radians());
        let (mut low, mut high) = (DVec3::MAX, DVec3::MIN);
        for n in self.ground.of(o) {
            for p in c.world.things[n].points() {
                let p = q.inverse() * p;
                (low, high) = (low.min(p), high.max(p));
            }
        }
        if low.x > high.x {
            return vec![];
        }
        let (low, high) = (low - 8.0, high + 8.0);
        [[low.x, low.z], [high.x, low.z], [high.x, high.z], [low.x, high.z]].map(|[x, z]| q * DVec3::new(x, 0.0, z)).to_vec()
    }

    /// Which thing a line from `from` that goes `way` meets first, if not the car.
    pub fn hit(&self, from: DVec3, way: DVec3) -> Option<Owner> {
        let c = self.car.as_ref()?;
        let hits = c.world.things.iter().enumerate().filter_map(|(n, t)| Some((t.hit(from, way)?, n)));
        let (far, n) = hits.min_by(|a, b| a.0.total_cmp(&b.0))?;
        // (nor what belongs to the track: that lies where the car begins)
        let track = |o: &Owner| matches!(o, Owner::Item(i) if self.ground.items[*i].kind.ground());
        if c.hit(from, way).is_some_and(|x| x < far) { None } else { self.ground.owner(n).filter(|o| !track(o)) }
    }

    /// The size of things that suits the car.
    pub fn suits(&self) -> usize {
        self.car.as_ref().map_or(1, |c| [150.0, 420.0].iter().filter(|x| c.size() > **x).count())
    }

    /// A free place for something that reaches `reach` all round, ahead of the car, and which way that is (degrees).
    /// `beside`: rather where the car is not before it.
    fn free(&self, reach: f64, beside: bool) -> ([f64; 2], f64) {
        let Some(c) = &self.car else { return ([0.0; 2], 0.0) };
        let (mid, way) = (c.weight().1, c.heading());
        let right = way.cross(DVec3::NEG_Y);
        let taken: Vec<(DVec3, f64)> = (c.world.things.iter())
            .map(|t| t.bounds())
            .map(|(a, b)| ((a + b) / 2.0, (b - a).length() / 2.0))
            .chain([(self.first.0, c.size())])
            .chain(self.mate.iter().filter_map(|m| m.car.as_ref()).map(|o| (o.weight().1, o.size())))
            .collect();
        let first = c.size() + reach + 60.0;
        let sides: &[f64] = if beside { &[1.0, -1.0] } else { &[0.0, 1.0, -1.0, 2.0, -2.0] };
        let wide = if beside { c.size() * 0.7 + reach } else { reach * 2.0 + 40.0 };
        let spots = (0..12).flat_map(|k| sides.iter().map(move |s| (first + k as f64 * (reach + 40.0), s * wide)));
        let at = |(ahead, side): (f64, f64)| mid + way * ahead + right * side;
        let level = |a: DVec3, b: DVec3| (a.x - b.x).hypot(a.z - b.z);
        let spot = spots.map(at).find(|p| taken.iter().all(|(q, r)| level(*p, *q) > r + reach)).unwrap_or(at((first, 0.0)));
        ([spot.x, spot.z].map(|x| (x / GRID).round() * GRID), (-way.x).atan2(-way.z).to_degrees())
    }
}

impl Play {
    /// The place on the floor so far ahead of where the car began and to the right of it (LDU), and what is turned so
    /// many degrees to the right of how it looked there.
    pub fn spot(&self, ahead: f64, right: f64, turn: f64) -> ([f64; 2], f64) {
        let (at, way) = self.first;
        let p = at + way * ahead + way.cross(DVec3::NEG_Y) * right;
        ([p.x, p.z], ((-way.x).atan2(-way.z).to_degrees() + turn).rem_euclid(360.0))
    }

    /// And back.
    pub fn from_start(&self, at: [f64; 2], turn: f64) -> [f64; 3] {
        let (first, way) = self.first;
        let d = DVec3::new(at[0] - first.x, 0.0, at[1] - first.z);
        [d.dot(way), d.dot(way.cross(DVec3::NEG_Y)), (turn - (-way.x).atan2(-way.z).to_degrees()).rem_euclid(360.0)]
    }

    /// How much higher than the ground something is now (LDU).
    pub fn lifted(&self, o: Owner) -> f64 {
        let Some(c) = &self.car else { return 0.0 };
        let own = self.ground.of(o).into_iter().map(|n| &c.world.things[n]).filter(|t| !t.fixed);
        let far = |t: &Thing| { let (low, high) = t.bounds(); -high.y - self.ground.high((low + high) / 2.0) };
        own.map(far).fold(f64::MAX, f64::min).clamp(0.0, 1e6) % 1e6
    }

    /// Whether something that was put there fell over or was pushed away.
    pub fn upset(&self, o: Owner) -> bool {
        let Some(c) = &self.car else { return false };
        let own: Vec<&Laid> = self.ground.all().collect();
        self.ground.of(o).into_iter().any(|n| {
            let (t, (at, yaw)) = (&c.world.things[n], self.ground.start(own[n]));
            let q = glam::DQuat::from_rotation_y(yaw);
            !t.fixed && (t.origin().distance(at) > 15.0 || q.angle_between(t.at.1) > 0.2 && t.at.1.mul_vec3(DVec3::Y).y < 0.97)
        })
    }
}

/// What is done with the things on the floor.
#[derive(Clone, PartialEq, Debug)]
pub enum Do {
    Add(Kind),
    /// A model from this file.
    Model(std::path::PathBuf),
    /// This one, where it says.
    Put(Box<Item>),
    /// The playground, one of `land::OWN`.
    Playground,
    Turn(f64),
    Size(usize),
    Loose(bool),
    Copy,
    Remove,
    /// Everything but the ground it stands on.
    Clear,
    /// The track, as big as this, and this way round.
    Track(usize),
    Way(usize),
    /// Neither a track nor a land.
    NoTrack,
}

/// Parts as they are drawn in Play.
pub(super) fn seen(lib: &mut crate::ldraw::Library, parts: &[Instance]) -> Mesh {
    crate::render::build_mesh(lib, &parts.iter().map(|i| (i.clone(), crate::render::Look::Lit)).collect::<Vec<_>>(), true)
}

impl Editor {
    /// What stands on the floor, made from what the model says (after `make_play`), and put there.
    pub(super) fn furnish(&mut self) {
        let sm = self.sm();
        let items = self.doc.floor(&sm);
        let inst = self.instances.clone();
        let weights = self.part_weights();
        let Some(own) = self.play.as_ref().and_then(|p| p.car.as_ref()).map(|c| (c.parts.clone(), c.shift)) else { return };
        let mut ground = Ground { kept: items.clone(), items, ..Default::default() };
        let mut left = 0;
        for g in drive::apart(&mut self.lib, &inst, &own.0) {
            let parts: Vec<Instance> = g.iter().map(|k| inst[*k].clone()).collect();
            let mut t = drive::thing(&mut self.lib, &parts, &weights, false);
            t.put(own.1, 0.0);
            // (what the model has under its wheels can't stand on the floor)
            let at = own.1 - DVec3::Y * t.depth().max(0.0);
            t.put(at, 0.0);
            let p = self.play.as_mut().unwrap().car.as_mut().unwrap();
            p.world.things = vec![t.clone()];
            let inside = p.in_the_way();
            p.world.things.clear();
            if inside {
                left += g.len();
                continue;
            }
            let mesh = seen(&mut self.lib, &parts);
            ground.apart_laid.push((Laid { owner: Owner::Apart(ground.apart.len()), thing: t, off: DVec3::ZERO, turn: 0.0 }, Arc::new(mesh), parts));
            ground.apart.push(Apart { parts: g.len(), at, turn: 0.0 });
        }
        let p = self.play.as_mut().unwrap();
        p.ground = ground;
        if left > 0 {
            p.trouble.push(format!("{} {left}", t("Parts that are not part of the car and are left out, because it stands on them:")));
        }
        self.make_things();
    }

    /// Makes the things of all items anew.
    fn make_things(&mut self) {
        let items = self.play.as_ref().map_or(vec![], |p| p.ground.items.clone());
        let weights = self.part_weights();
        let last = self.play.as_ref().and_then(|p| p.ground.broken.clone());
        let (mut laid, mut meshes, mut made_of, mut walls, mut under, mut broken) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), None, None);
        // (which mesh each thing has: those that look the same share one)
        let (mut looks, mut same) = (Vec::new(), std::collections::HashMap::new());
        let mut built = Vec::new();
        for (n, i) in items.iter().enumerate() {
            let owner = Owner::Item(n);
            if i.kind.ground() {
                under = i.made();
                let of = under.clone().map_or(super::bricks::Of::Track(i.layout, i.size), super::bricks::Of::Land);
                let (all, b) = super::bricks::solids(&mut self.lib, &weights, &of, last.clone());
                let mut groups = b.rivals.iter();
                broken = Some(b.clone());
                walls = all.into_iter().map(|thing| Laid { owner, thing, off: DVec3::ZERO, turn: 0.0 }).collect();
                let mut digits = std::collections::HashMap::new();
                for s in under.iter().flat_map(|m| &m.machines) {
                    let (all, machine) = super::machines::built(s);
                    let (at, q) = s.place();
                    let first = laid.len();
                    let ahead = s.kind == crate::motion::machines::Kind::Cannon;
                    let zero = *digits.entry((s.class().min(1), ahead)).or_insert_with(|| {
                        let from = meshes.len();
                        for k in super::machines::numbers(s.class(), ahead) {
                            meshes.push(k.mesh(&mut self.lib));
                            made_of.push(vec![]);
                        }
                        from
                    });
                    let mut m = super::machines::Installed { machine, first, numbers: [0; 4], digits: zero, rivals: vec![], wheel: 0 };
                    let derby = s.kind == crate::motion::machines::Kind::Rivals;
                    let board = all.iter().find(|p| p.role == super::machines::Role::Stands).map_or(DVec3::ZERO, |p| p.at);
                    if derby {
                        m.wheel = meshes.len();
                        meshes.push(super::rivals::wheel().mesh(&mut self.lib));
                        made_of.push(vec![]);
                    }
                    for (n, p) in all.into_iter().enumerate() {
                        use super::machines::Role;
                        let mut off = at + q * p.at;
                        if let (true, Some(land)) = (derby, &under) {
                            // (its cars and its board stand on the ground wherever that is)
                            let (foot, reach) = if p.role == Role::Rival { (off, 11.0) } else { (at + q * board, 2.0) };
                            off.y -= land.top_near(glam::DVec2::new(foot.x, foot.z) / 20.0, reach);
                        }
                        laid.push(Laid { owner, thing: p.thing, off, turn: s.yaw + p.turn });
                        match p.role {
                            Role::Number(k) => {
                                m.numbers[k] = first + n;
                                looks.push(zero + 10);
                                continue;
                            }
                            Role::Moves => m.machine.parts.push(n),
                            Role::Rival => {
                                // (each on this land has its own number)
                                let k = built.iter().map(|b: &super::machines::Installed| b.rivals.len()).sum::<usize>() + m.rivals.len();
                                m.machine.parts.push(n);
                                m.machine.groups.extend(groups.next().cloned());
                                let looks_of = [0, 1, 2].map(|lost| {
                                    meshes.push(super::rivals::car(k, lost..3, false).mesh(&mut self.lib));
                                    made_of.push(vec![]);
                                    meshes.len() - 1
                                });
                                looks.push(looks_of[0]);
                                m.rivals.push(looks_of);
                                continue;
                            }
                            Role::Shot if m.machine.shots.is_empty() => m.machine.shots = n..n + 1,
                            Role::Shot => m.machine.shots.end = n + 1,
                            Role::Stands => {}
                        }
                        // (bricks of one colour look the same)
                        let of = if p.role == Role::Shot { Some((usize::MAX, n % 5, 0)) } else { None };
                        if let Some(k) = of.and_then(|o| same.get(&o)) {
                            looks.push(*k);
                            continue;
                        }
                        of.into_iter().for_each(|o| _ = same.insert(o, meshes.len()));
                        looks.push(meshes.len());
                        meshes.push(p.kit.mesh(&mut self.lib));
                        made_of.push(vec![]);
                    }
                    built.push(m);
                }
                continue;
            }
            if let Some((k, grams, ball)) = super::bricks::kit(i) {
                let thing = if let Some(r) = ball { Thing::ball(r, grams) } else { Thing::solid(&k.plain.solids, grams, i.kind.fixed()) };
                laid.push(Laid { owner, thing, off: DVec3::ZERO, turn: 0.0 });
                looks.push(*same.entry((i.kind as usize, i.size, i.colour)).or_insert_with(|| {
                    meshes.push(k.mesh(&mut self.lib));
                    made_of.push(vec![]);
                    meshes.len() - 1
                }));
                continue;
            }
            for (parts, off, fixed) in self.built(i) {
                let mut thing = drive::thing(&mut self.lib, &parts, &weights, fixed);
                // It stands on the floor, or as high as it is said to.
                thing.put(DVec3::ZERO, 0.0);
                let off = off - DVec3::Y * thing.depth();
                laid.push(Laid { owner, thing, off, turn: 0.0 });
                looks.push(meshes.len());
                meshes.push(seen(&mut self.lib, &parts));
                made_of.push(parts);
            }
        }
        let Some(p) = &mut self.play else { return };
        let meshes = meshes.into_iter().map(Arc::new).collect();
        (p.ground.laid, p.ground.looks, p.ground.meshes, p.ground.parts, p.ground.walls) = (laid, looks, meshes, made_of, walls);
        if p.ground.broken.as_ref().map(Arc::as_ptr) != broken.as_ref().map(Arc::as_ptr) {
            (p.ground.broken, p.ground.shards) = (broken, vec![]);
        }
        p.ground.machines = built;
        p.ground.boxes = vec![[DVec3::ZERO; 2]; p.ground.items.len()];
        let mut seen = vec![false; p.ground.items.len()];
        for l in &p.ground.laid {
            let Owner::Item(n) = l.owner else { continue };
            let mut t = l.thing.clone();
            t.put(l.off, 0.0);
            let ((low, high), b) = (t.bounds(), &mut p.ground.boxes[n]);
            *b = if seen[n] { [b[0].min(low), b[1].max(high)] } else { [low, high] };
            seen[n] = true;
        }
        p.ground.course = p.ground.track().map(super::track::Course::new);
        (p.ground.turf, p.ground.begin) = p.ground.course.as_ref().map(|c| (c.turf.clone(), c.start)).unzip();
        p.ground.land = under;
        if let (Some(m), Some(i)) = (&p.ground.land, p.ground.under()) {
            let (at, yaw) = (DVec3::new(i.at[0], 0.0, i.at[1]), i.turn.to_radians());
            let turf = Arc::new(m.turf(at, yaw));
            let ((from, way), q) = (land::begin(m), glam::DQuat::from_rotation_y(yaw));
            let begin = (at + q * DVec3::new(from.x, 0.0, from.y) * 20.0, q * DVec3::new(way.x, 0.0, way.y));
            p.ground.course = super::track::Course::of_land(i, m, &turf, begin);
            (p.ground.turf, p.ground.begin) = (Some(turf), Some(begin));
        }
        p.made += 1;
        p.lay();
        p.skids.clear();
    }

    /// Makes what the track looks like, unless that is there: only where it is seen.
    pub(super) fn dress_track(&mut self) {
        use super::bricks::Of;
        let g = &self.play().ground;
        let want = match (&g.land, g.track()) {
            (Some(m), _) => Some(Of::Land(m.clone())),
            (None, i) => i.map(|i| Of::Track(i.layout, i.size)),
        };
        if g.scenery.as_ref().map(|s| &s.of) != want.as_ref() {
            let made = want.map(|w| match w {
                Of::Track(layout, size) => super::bricks::scenery(&mut self.lib, layout, size),
                Of::Land(m) => super::bricks::land_scenery(&mut self.lib, &m),
            });
            self.play().ground.scenery = made;
        }
        let g = &self.play().ground;
        if let Some(b) = g.broken.clone().filter(|b| g.shards.len() != b.shards.len()) {
            self.play().ground.shards = b.shards.iter().map(|s| Arc::new(s.mesh(&mut self.lib))).collect();
        }
    }

    /// What is made of real parts: the parts of each thing, where it is from the middle, and whether it stands fast.
    fn built(&mut self, i: &Item) -> Vec<(Vec<Instance>, DVec3, bool)> {
        let of = |line: usize, color: u32, m: Mat4, name: &str| Instance { line, step: 0, m, color, name: name.to_string(), glow: None, glue: None };
        if i.kind == Kind::Model {
            let parts: Vec<Instance> = i.parts.iter().enumerate().map(|(k, (c, m, n))| of(k, *c, *m, n)).collect();
            return vec![(parts, DVec3::ZERO, !i.loose)];
        }
        let name = ["3003.dat", "3001.dat", "3011.dat"][i.size];
        let b = self.lib.part(name).body();
        let (mid, size) = ((b.min + b.max) / 2.0, b.max - b.min);
        let at = Mat4::from_translation(-Vec3::new(mid.x, b.max.y, mid.z));
        if i.kind == Kind::Brick {
            return vec![(vec![of(0, i.colour, at, name)], DVec3::ZERO, false)];
        }
        let wide = [5, 4, 3][i.size];
        (0..4usize)
            .flat_map(|row| (0..wide - row % 2).map(move |k| (row, k)))
            .enumerate()
            .map(|(n, (row, k))| {
                let x = (k as f64 - (wide - row % 2 - 1) as f64 / 2.0) * (size.x as f64 + 0.6);
                (vec![of(n, COLOURS[(k + row * 2) % 5], at, name)], DVec3::new(x, -(size.y as f64 + 0.02) * row as f64, 0.0), false)
            })
            .collect()
    }

    /// Something for the floor as it is told to an AI assistant and kept in a playground's file, but for where it stands.
    pub fn thing_of(&mut self, x: &serde_json::Value) -> Result<Item, String> {
        let get = |k: &str| x.get(k);
        let word = get("kind").and_then(|v| v.as_str()).unwrap_or("");
        let few: Vec<&str> = Kind::ALL.iter().filter(|k| !k.ground()).map(|k| k.word()).collect();
        let kind = Kind::of(word).filter(|k| !k.ground() || get("at").is_none()).ok_or_else(|| format!("things: kind is one of {}, not {word:?}", few.join(", ")))?;
        let suits = self.play().suits();
        let mut item = match (kind, get("parts").and_then(|v| v.as_array()), get("file").and_then(|v| v.as_str())) {
            (Kind::Model, Some(lines), _) => {
                let parts: Vec<_> = lines.iter().filter_map(|l| part_of(&format!("{PART}{}", l.as_str()?))).map(|p| (p.color, p.m, p.name)).collect();
                if parts.is_empty() {
                    return Err("things: parts of a model are lines of an LDraw file, e.g. \"1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\"".into());
                }
                Item { parts: Arc::new(parts), name: get("name").and_then(|v| v.as_str()).unwrap_or("").into(), ..Item::new(kind, 1) }
            }
            (Kind::Model, None, Some(f)) => self.other_model(std::path::Path::new(f))?,
            (Kind::Model, ..) => return Err("things: a model needs its file".into()),
            _ => Item::new(kind, get("size").and_then(|v| v.as_f64()).map_or(suits, |s| s.clamp(0.0, 2.0) as usize)),
        };
        item.colour = get("colour").and_then(|v| v.as_u64()).map_or(item.colour, |c| c as u32);
        item.loose = kind == Kind::Model && get("loose").and_then(|v| v.as_bool()) == Some(true);
        Ok(item)
    }

    /// The same with where it stands on a land that is so many times as big.
    fn thing_at(&mut self, x: &serde_json::Value, by: f64) -> Result<Item, String> {
        let at: Vec<f64> = x.get("at").and_then(|a| a.as_array()).into_iter().flatten().filter_map(|n| n.as_f64()).collect();
        let [ahead, right] = at[..] else { return Err(format!("things: at is missing: [ahead, right] in studs from the middle, in {x}")) };
        let turn = x.get("turn").and_then(|t| t.as_f64()).unwrap_or(0.0).rem_euclid(360.0);
        Ok(Item { at: [-right, -ahead].map(|a| (a * 20.0 * by).round()), turn, ..self.thing_of(x)? })
    }

    /// Lays a playground as it is described, with the car at its start and its loose things on it.
    pub fn lay_playground(&mut self, v: &serde_json::Value) -> Result<(), String> {
        let new = Item::land(Land::read(v)?);
        let mut things = vec![];
        for x in v.get("things").and_then(|t| t.as_array()).into_iter().flatten() {
            things.push(self.thing_at(x, 1.0)?);
        }
        if things.len() >= MOST {
            return Err(t("There are too many things on the floor. Remove some first.").into());
        }
        self.lay_ground(Some(new.clone()), things.clone())?;
        self.play().ground.picked = None;
        if !self.play().in_the_way() {
            return Ok(());
        }
        // (one after another, to find the one that is where the car stands)
        self.lay_ground(None, vec![])?;
        self.play().ground.items.clear();
        self.lay_ground(Some(new), vec![])?;
        for (n, i) in things.into_iter().enumerate() {
            self.floor(Do::Put(Box::new(i))).map_err(|e| format!("things[{n}]: {e}"))?;
        }
        self.play().ground.picked = None;
        Ok(())
    }

    /// The playground that lies there now, with the loose things on it.
    pub fn playground(&mut self) -> Option<serde_json::Value> {
        let g = &self.play().ground;
        let l = g.under()?;
        let mut v = l.described()?.json();
        // (one of BrickCraft's own can be of another size, and its things lie as that has it)
        let things = g.items.iter().filter(|i| !i.kind.ground()).map(|i| {
            let mut x = serde_json::json!({ "kind": i.kind.word(), "at": [-i.at[1] / 20.0, -i.at[0] / 20.0], "turn": i.turn, "size": i.size, "colour": i.colour });
            if i.kind == Kind::Model {
                let line = |p: &(u32, Mat4, String)| line(p.0, p.1, &p.2).text();
                x = serde_json::json!({ "kind": "model", "name": i.name, "at": x["at"], "turn": i.turn, "loose": i.loose, "parts": i.parts.iter().map(line).collect::<Vec<_>>() });
            }
            x
        });
        let things: Vec<_> = things.collect();
        if !things.is_empty() {
            v["things"] = things.into();
        }
        Some(v)
    }

    /// The parts of the model in a file, for the floor.
    pub fn other_model(&mut self, path: &std::path::Path) -> Result<Item, String> {
        let (mut doc, custom) = crate::roundtrip::read_model(path)?;
        for (k, v) in custom {
            self.lib.custom.entry(k).or_insert(v);
        }
        Places::of(path).changed(self.lib.places(), &mut doc);
        let main = doc.submodels().into_iter().next().ok_or("it has no parts")?;
        let inst = crate::ldraw::collect_instances(&doc, &main);
        if inst.is_empty() {
            return Err(t("it has no parts").into());
        }
        if inst.len() > PARTS {
            return Err(format!("{} {PARTS}", t("it has too many parts. The most is")));
        }
        // Its middle is where it is held.
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        for i in &inst {
            let b = self.lib.part(&i.name).body().transformed(&i.m);
            (low, high) = (low.min(b.min), high.max(b.max));
        }
        let to = Mat4::from_translation(-Vec3::new((low.x + high.x) / 2.0, high.y, (low.z + high.z) / 2.0));
        let parts = inst.iter().map(|i| (i.color, to * i.m, i.name.clone())).collect();
        let name = path.file_stem().map(|s| s.to_string_lossy().split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        Ok(Item { name, parts: Arc::new(parts), ..Item::new(Kind::Model, 1) })
    }

    /// Does something with the things on the floor, or with the one that is picked.
    pub fn floor(&mut self, what: Do) -> Result<(), String> {
        let suits = self.play().suits();
        let track = self.play().ground.track().cloned().unwrap_or_else(|| Item::new(Kind::Track, suits));
        let under = match &what {
            Do::Add(k) if k.ground() => Some(Some(if track.kind == *k { track } else { Item::new(*k, suits) })),
            Do::Put(i) if i.kind.ground() => Some(Some((**i).clone())),
            Do::Track(size) => Some(Some(Item { size: *size, ..track })),
            Do::Way(n) => Some(Some(Item { layout: (*n).min(super::track::LAYOUTS.len() - 1), ..track })),
            Do::Playground => Some(Some(Item { layout: land::PLAYGROUND, ..Item::new(Kind::Land, suits) })),
            Do::NoTrack => Some(None),
            _ => None,
        };
        if let Some(i) = under {
            let i = i.map(|i| Item { size: i.size.min(SIZES.len() - 1), ..i });
            let things = i.as_ref().map_or(vec![], |i| self.own_things(i));
            return self.lay_ground(i, things);
        }
        let new: Vec<Item> = match &what {
            Do::Add(kind) => vec![Item::new(*kind, suits)],
            Do::Model(path) => vec![self.other_model(path)?],
            Do::Put(i) => vec![(**i).clone()],
            Do::Copy => match self.play().ground.picked {
                Some(Owner::Item(i)) => vec![self.play().ground.items[i].clone()],
                _ => vec![],
            },
            _ => vec![],
        };
        let p = self.play();
        if p.car.is_none() {
            return Err(t("There is nothing to drive yet. Build a car or open one.").into());
        }
        if !new.is_empty() {
            let bricks = |i: &Item| match i.kind {
                Kind::Pile => 15,
                Kind::Track | Kind::Land => 0,
                _ => 1,
            };
            if p.ground.items.iter().chain(&new).map(bricks).sum::<usize>() > MOST {
                return Err(t("There are too many things on the floor. Remove some first.").into());
            }
            for mut i in new {
                if let (Some(all), Do::Add(_)) = (match i.kind { Kind::Brick | Kind::Pallet | Kind::Barrel => Some(COLOURS), Kind::Light => Some(LIGHTS), _ => None }, &what) {
                    i.colour = all[self.play().ground.items.iter().filter(|o| o.kind == i.kind).count() % 5];
                }
                let p = self.play();
                // What lies about stays where it is.
                let mut now = p.car.as_ref().map_or(vec![], |c| c.world.things.clone()).into_iter();
                let fallen = std::mem::take(&mut p.ground.fallen);
                // (far away until its size is known)
                let given = std::mem::replace(&mut i.at, [1e5, 1e5]);
                p.ground.items.push(i);
                self.make_things();
                let p = self.play();
                let o = Owner::Item(p.ground.items.len() - 1);
                let own = p.ground.of(o);
                let c = p.car.as_mut().unwrap();
                let (low, high) = own.iter().map(|n| c.world.things[*n].bounds()).fold((DVec3::MAX, DVec3::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
                // (the walls of a track or a course come after it)
                let others: Vec<usize> = (0..c.world.things.len()).filter(|n| !own.contains(n)).collect();
                others.into_iter().zip(&mut now).for_each(|(n, t)| c.world.things[n] = t);
                p.bring_back(fallen, now);
                let over = matches!(p.ground.items.last().unwrap().kind, Kind::Ramp | Kind::Bumps | Kind::Stairs);
                let (at, turn) = p.free((high.x - low.x).hypot(high.z - low.z) / 2.0, !over);
                let i = p.ground.items.last_mut().unwrap();
                let put = matches!(what, Do::Put(_));
                i.at = if put { given } else { at };
                if !put && what != Do::Copy {
                    i.turn = (turn / TURN).round() * TURN;
                    i.turn = i.turn.rem_euclid(360.0);
                }
                p.put(o);
                p.ground.picked = Some(o);
                if p.in_the_way() {
                    self.floor(Do::Remove)?;
                    return Err(t("The car stands there.").into());
                }
            }
            return Ok(());
        }
        let p = self.play();
        if what == Do::Clear {
            p.ground.items.retain(|i| i.kind.ground());
            p.ground.picked = None;
            self.make_things();
            return Ok(());
        }
        if let (Some(o @ Owner::Apart(g)), Do::Turn(by)) = (p.ground.picked, &what) {
            // (about its middle)
            let (old, mid) = (p.ground.apart[g].clone(), p.middle(o));
            p.ground.apart[g].turn = (old.turn + by).rem_euclid(360.0);
            let n = p.ground.of(o)[0];
            let com = glam::DQuat::from_rotation_y(p.ground.apart[g].turn.to_radians()) * p.car.as_ref().unwrap().world.things[n].com;
            (p.ground.apart[g].at.x, p.ground.apart[g].at.z) = (mid[0] - com.x, mid[1] - com.z);
            p.put(o);
            if p.in_the_way() {
                p.ground.apart[g] = old;
                p.put(o);
            }
            return Ok(());
        }
        let Some(Owner::Item(n)) = p.ground.picked else { return Ok(()) };
        let old = p.ground.items[n].clone();
        let i = &mut p.ground.items[n];
        match what {
            Do::Turn(by) => {
                i.turn = (i.turn + by).rem_euclid(360.0);
                p.put(Owner::Item(n));
                if p.in_the_way() {
                    p.ground.items[n] = old;
                    p.put(Owner::Item(n));
                }
                return Ok(());
            }
            Do::Size(size) => i.size = size.min(SIZES.len() - 1),
            Do::Loose(loose) => i.loose = loose,
            Do::Remove => {
                p.ground.items.remove(n);
                p.ground.picked = None;
            }
            _ => return Ok(()),
        }
        if self.play().ground.items.get(n) == Some(&old) {
            return Ok(());
        }
        // The others stay as they lie.
        let p = self.play();
        let gone = p.ground.items.len() < p.ground.laid.iter().filter_map(|l| if let Owner::Item(i) = l.owner { Some(i + 1) } else { None }).max().unwrap_or(0);
        let things = &p.car.as_ref().unwrap().world.things;
        let now: Vec<Thing> = (p.ground.all().zip(things)).filter(|(l, _)| l.owner != Owner::Item(n)).map(|x| x.1.clone()).collect();
        let loose: Vec<Thing> = things[p.ground.all().count()..].to_vec();
        let fallen = std::mem::take(&mut p.ground.fallen);
        self.make_things();
        let p = self.play();
        let others: Vec<usize> = p.ground.all().enumerate().filter(|(_, l)| gone || l.owner != Owner::Item(n)).map(|x| x.0).collect();
        let c = p.car.as_mut().unwrap();
        others.into_iter().zip(now).for_each(|(k, t)| c.world.things[k] = t);
        c.world.stir();
        p.bring_back(fallen, loose.into_iter());
        if !gone {
            p.put(Owner::Item(n));
            // (a bigger one may no longer have room before the car)
            if p.in_the_way() {
                let reach = p.outline(Owner::Item(n)).first().map_or(200.0, |a| a.distance(p.outline(Owner::Item(n))[2]) / 2.0);
                let was = std::mem::replace(&mut p.ground.items[n].at, [1e5, 1e5]);
                p.put(Owner::Item(n));
                p.ground.items[n].at = if p.car.is_some() { p.free(reach, false).0 } else { was };
                p.put(Owner::Item(n));
            }
        }
        Ok(())
    }

    /// The loose things that belong to a land of BrickCraft's own, as they lie on it at first.
    fn own_things(&mut self, i: &Item) -> Vec<Item> {
        if i.kind != Kind::Land || i.land.is_some() {
            return vec![];
        }
        let by = land::SCALE[i.size];
        let own = |mut x: serde_json::Value| {
            x["size"] = (x["size"].as_f64().unwrap_or(1.0) + i.size as f64 - 1.0).clamp(0.0, 2.0).into();
            self.thing_at(&x, by).ok()
        };
        land::things(i.layout).into_iter().filter_map(own).collect()
    }

    /// Lays a track or a land under the car with these things on it, or takes away what is there. There is only one, and
    /// nothing that stood there before is left on it, unless it is only as big as before no longer.
    fn lay_ground(&mut self, new: Option<Item>, things: Vec<Item>) -> Result<(), String> {
        let was = self.play().ground.under().cloned().map_or(vec![], |i| self.own_things(&i));
        let p = self.play();
        if p.car.is_none() {
            return Err(t("There is nothing to drive yet. Build a car or open one.").into());
        }
        let way = p.first.1;
        p.ground.picked = None;
        p.ground.items.retain(|i| !was.contains(i));
        match (new, p.ground.items.iter_mut().find(|i| i.kind.ground())) {
            (Some(new), Some(i)) if new.same_ground(i) => (i.size, i.layout) = (new.size, new.layout),
            (Some(new), _) => {
                let turn = if new.kind == Kind::Track { (-way.x).atan2(-way.z).to_degrees().rem_euclid(360.0) } else { 0.0 };
                p.ground.items = vec![Item { at: [0.0; 2], turn, ..new }];
            }
            (None, _) => p.ground.items.retain(|i| !i.kind.ground()),
        }
        p.ground.items.extend(things);
        self.make_things();
        let p = self.play();
        p.race = Default::default();
        p.restart();
        p.settle();
        Ok(())
    }

    /// Writes into the model what stands on the floor, once that was changed.
    pub(super) fn keep_floor(&mut self) -> bool {
        let sm = self.sm();
        let Some(p) = self.play.as_ref() else { return false };
        let new: Vec<Item> = p.ground.items.iter().map(|i| Item { at: i.at.map(f64::round), turn: i.turn.round(), ..i.clone() }).collect();
        // (this is asked for every picture: what is big is only the same one)
        let light = |i: &Item| Item { parts: Default::default(), land: None, ..i.clone() };
        let same = |a: &Item, b: &Item| Arc::ptr_eq(&a.parts, &b.parts) && a.land.as_ref().map(Arc::as_ptr) == b.land.as_ref().map(Arc::as_ptr) && light(a) == light(b);
        if new.len() == p.ground.kept.len() && new.iter().zip(&p.ground.kept).all(|(a, b)| same(a, b)) {
            return false;
        }
        self.play.as_mut().unwrap().ground.kept = new.clone();
        // (as it is read back)
        let lines = |all: &[Item]| all.iter().flat_map(Item::lines).collect::<Vec<_>>();
        let old = self.doc.floor(&sm);
        if lines(&new) == lines(&old) {
            return false;
        }
        // (a new best time is nothing to undo)
        let plain = |all: &[Item]| lines(&all.iter().map(|i| Item { best: vec![], ..i.clone() }).collect::<Vec<_>>());
        if plain(&new) != plain(&old) {
            self.push_undo();
        }
        self.doc.set_floor(&sm, &new);
        true
    }
}

// ---------------------------------------------------------------- in the window

impl App {
    /// Does it, and says so when it can't.
    pub(super) fn do_floor(&mut self, what: Do) {
        self.play().ground.says = None;
        if let Err(e) = self.floor(what) {
            self.play().ground.says = Some((e.clone(), std::time::Instant::now()));
            self.status = e;
        }
    }

    pub(super) fn floor_ribbon(&mut self, ui: &mut egui::Ui, tk: &look::Tokens) {
        use crate::ribbon::{big_button, small_button, small_menu_button, text_width};
        let (mut wants, mut other) = (None, None);
        App::group_box(ui, "On the floor", tk, |ui| {
            let under = self.play().ground.under().filter(|i| i.kind == Kind::Land).map(|i| i.layout);
            let there = under == Some(land::PLAYGROUND);
            if big_button(ui, Icon::Ramp, &t("Playground"), there, true, &t("Lays a playground under the car: a yard for forklifts, slopes, bumps, ice and mud, a slalom, a football pitch, and walls to crash through")).clicked() {
                wants = Some(if there { Do::NoTrack } else { Do::Playground });
            }
            let there = self.play().ground.track().is_some();
            if big_button(ui, Icon::Track, &t("Track"), there, true, &t("Lays a kart track with a lap clock on the floor, with the car at its start. What else stands there is taken away.")).clicked() {
                wants = Some(if there { Do::NoTrack } else { Do::Add(Kind::Track) });
            }
            if big_button(ui, Icon::Hills, &t("Off-road"), under == Some(0), true, &t("Lays an off-road course under the car: hills, ruts, mud, water, stones and logs, with a lap clock. What else stands there is taken away.")).clicked() {
                wants = Some(if under == Some(0) { Do::NoTrack } else { Do::Add(Kind::Land) });
            }
            ui.vertical(|ui| {
                let label = t("More places");
                let r = small_menu_button(ui, label, text_width(ui, label, 12.0) + 32.0, &t("The showroom, and the playgrounds that you keep"));
                egui::Popup::menu(&r).show(|ui| {
                    for (n, o) in land::OWN.iter().enumerate().filter(|o| o.0 != 0 && o.0 != land::PLAYGROUND) {
                        if ui.selectable_label(under == Some(n), t(o.1)).on_hover_text(t(o.2)).clicked() {
                            wants = Some(Do::Put(Box::new(Item { layout: n, ..Item::new(Kind::Land, 1) })));
                        }
                    }
                    ui.separator();
                    let all = land::folder().map(|f| land::kept(&f)).unwrap_or_default();
                    if all.is_empty() {
                        ui.add(egui::Label::new(egui::RichText::new(t("Your own come here. An AI assistant can make you one: ask it for a playground or a showroom.")).small().color(tk.text_dim)).wrap());
                    }
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for (name, file) in all {
                            if ui.selectable_label(false, name).clicked() {
                                other = Some(Some(file));
                            }
                        }
                    });
                    ui.separator();
                    if ui.button(t("From a file...")).clicked() {
                        other = Some(None);
                    }
                });
                let label = t("Sky");
                let r = small_menu_button(ui, label, text_width(ui, t("More places"), 12.0) + 32.0, &t("Daylight, sunset, clouds or night. Pictures made with Render have the same sky."));
                egui::Popup::menu(&r).show(|ui| {
                    for s in Sky::ALL {
                        let p = self.play();
                        if ui.selectable_label(p.sky == s, t(s.name())).on_hover_text(t(s.tip())).clicked() && p.sky != s {
                            p.sky = s;
                            s.keep();
                        }
                    }
                });
            });
            for some in Kind::ALL[..12].chunks(4) {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let label = |k: Kind| if k == Kind::Model { format!("{}...", t("My model")) } else { t(k.name()).to_string() };
                    let w = some.iter().map(|k| text_width(ui, &label(*k), 12.0)).fold(40.0, f32::max) + 16.0;
                    for k in some {
                        if small_button(ui, &label(*k), w, true, &t(k.tip())).clicked() {
                            wants = Some(Do::Add(*k));
                        }
                    }
                });
            }
        });
        if let Some(file) = other {
            let file = file.or_else(|| rfd::FileDialog::new().add_filter(t("Playgrounds"), &["json"]).pick_file());
            if let Some(f) = file {
                let done = land::open(&f).and_then(|v| self.lay_playground(&v));
                self.play().ground.says = done.err().map(|e| (e, std::time::Instant::now()));
            }
        }
        match wants {
            Some(Do::Add(Kind::Model)) => {
                if let Some(p) = rfd::FileDialog::new().add_filter("Models", &["io", "ldr", "mpd", "dat"]).pick_file() {
                    self.do_floor(Do::Model(p));
                }
            }
            Some(w) => self.do_floor(w),
            None => {}
        }
    }

    /// Takes hold of what the mouse presses on, and moves and turns it. Whether the wheel is for that now.
    pub(super) fn hold_things(&mut self, ctx: &egui::Context, view: Rect, over: bool, now: &mut Now) -> bool {
        let (mouse, pressed, down, scroll) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_pressed(), i.pointer.primary_down(), i.raw.events.iter().map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum::<f32>()));
        let p = self.play();
        let Some(shown) = p.shown else { return false };
        let base = p.base();
        // Where the mouse points: from the eye, and to where on the floor.
        let line = |m: egui::Pos2| {
            let ndc = Vec3::new((m.x - view.left()) / view.width() * 2.0 - 1.0, 1.0 - (m.y - view.top()) / view.height() * 2.0, 0.5);
            let far = shown.view.inverse().project_point3(ndc);
            (shown.eye.as_dvec3() + base, (far - shown.eye).normalize().as_dvec3())
        };
        let ground = |m: egui::Pos2| {
            let (from, way) = line(m);
            match &p.ground.turf {
                Some(t) => t.meets(from, way),
                None => (way.y > 0.01).then(|| from + way * (-from.y / way.y)),
            }
            .map(|p| [p.x, p.z])
        };
        if let Some(m) = mouse.filter(|_| pressed && over && p.asks.is_none()) {
            let (from, way) = line(m);
            let hit = p.hit(from, way);
            p.ground.picked = hit;
            p.ground.held = hit.zip(ground(m)).map(|(o, g)| {
                let mid = p.middle(o);
                Held { from: [g[0] - mid[0], g[1] - mid[1]], mouse: m, moved: false }
            });
        }
        let (Some(mut held), Some(o)) = (p.ground.held, p.ground.picked) else { return false };
        // While something is held the mouse does nothing else.
        for m in [Mouse::Left, Mouse::ToLeft, Mouse::ToRight, Mouse::ToTop, Mouse::ToBottom, Mouse::WheelUp, Mouse::WheelDown] {
            now.0.remove(&Input::Mouse(m));
        }
        if !down {
            p.ground.held = None;
            return true;
        }
        if let Some(m) = mouse {
            held.moved |= m.distance(held.mouse) > 4.0;
            if let Some(g) = ground(m).filter(|_| held.moved) {
                p.move_to(o, [g[0] - held.from[0], g[1] - held.from[1]]);
            }
        }
        p.ground.held = Some(held);
        if scroll != 0.0 {
            self.do_floor(Do::Turn(TURN * scroll.signum() as f64));
        }
        ctx.request_repaint();
        true
    }

    /// The panel's part about the floor: the thing that is picked, or how many there are.
    pub(super) fn floor_panel(&mut self, ui: &mut egui::Ui, tk: &look::Tokens) {
        let g = &self.play().ground;
        let mut wants = None;
        let dim = |s: String| egui::RichText::new(s).color(tk.text_dim);
        let turns = |ui: &mut egui::Ui, wants: &mut Option<Do>| {
            ui.horizontal(|ui| {
                ui.label(dim(t("Turn").to_string()));
                for (k, by) in [("←", -TURN), ("→", TURN)] {
                    if ui.button(k).on_hover_text(t("Turns it. While you hold it with the mouse, the wheel does too.")).clicked() {
                        *wants = Some(Do::Turn(by));
                    }
                }
            });
        };
        match g.picked {
            Some(Owner::Item(n)) => {
                let i = g.items[n].clone();
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(egui::RichText::new(i.called()).strong().color(tk.accent)).truncate());
                });
                turns(ui, &mut wants);
                if i.kind != Kind::Model {
                    ui.horizontal(|ui| {
                        ui.label(dim(t("Size").to_string()));
                        for (k, name) in ["Small", "Medium", "Large"].into_iter().enumerate() {
                            if ui.selectable_label(i.size == k, t(name)).clicked() {
                                wants = Some(Do::Size(k));
                            }
                        }
                    });
                } else {
                    let mut loose = i.loose;
                    if ui.checkbox(&mut loose, t("The car can push it")).on_hover_text(t("Off: it stands fast.")).changed() {
                        wants = Some(Do::Loose(loose));
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button(t("One more")).on_hover_text(t("Puts another one like it on the floor.")).clicked() {
                        wants = Some(Do::Copy);
                    }
                    if ui.button(t("Remove")).on_hover_text(t("Takes it away (Delete).")).clicked() {
                        wants = Some(Do::Remove);
                    }
                });
            }
            Some(Owner::Apart(n)) => {
                let s = format!("{} {}. {}", t("Parts of your model that stand beside the car:"), g.apart[n].parts, t("Push them, lift them or drag them. In the model they stay where they are."));
                ui.add(egui::Label::new(egui::RichText::new(s).color(tk.text)).wrap());
                turns(ui, &mut wants);
            }
            None if g.count() == 0 => {}
            None => {
                ui.horizontal(|ui| {
                    ui.label(dim(format!("{} {}", t("Things:"), g.count())));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(t("Remove all")).clicked() {
                            wants = Some(Do::Clear);
                        }
                    });
                });
                ui.add(egui::Label::new(egui::RichText::new(t("Click one to turn it, change its size or remove it. Drag it to move it.")).small().color(tk.text_dim)).wrap());
            }
        }
        if let Some(i) = g.track() {
            ui.label(egui::RichText::new(t("Track")).strong().color(tk.text));
            ui.horizontal(|ui| {
                ui.label(dim(t("Size").to_string()));
                for (k, name) in ["Small", "Medium", "Large"].into_iter().enumerate() {
                    if ui.selectable_label(i.size == k, t(name)).clicked() && i.size != k {
                        wants = Some(Do::Track(k));
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(dim(t("Layout").to_string()));
                for (k, (name, tip)) in super::track::LAYOUTS.iter().enumerate() {
                    if ui.selectable_label(i.layout == k, t(name)).on_hover_text(t(tip)).clicked() && i.layout != k {
                        wants = Some(Do::Way(k));
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(dim(format!("{} {:.0} {}", t("A lap is"), g.course.as_ref().map_or(0.0, |c| c.long()), t("m long."))));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(t("Remove")).clicked() {
                        wants = Some(Do::NoTrack);
                    }
                });
            });
        }
        let (mut keep, mut visit) = (false, None);
        if let Some(i) = g.under().filter(|i| i.kind == Kind::Land) {
            ui.add(egui::Label::new(egui::RichText::new(i.called()).strong().color(tk.text)).truncate());
            if i.land.is_none() {
                ui.horizontal(|ui| {
                    ui.label(dim(t("Size").to_string()));
                    for (k, name) in ["Small", "Medium", "Large"].into_iter().enumerate() {
                        if ui.selectable_label(i.size == k, t(name)).clicked() && i.size != k {
                            wants = Some(Do::Put(Box::new(Item { size: k, best: vec![], ..i.clone() })));
                        }
                    }
                });
            }
            ui.horizontal(|ui| {
                if let Some(c) = &g.course {
                    ui.label(dim(format!("{} {:.0} {}", t("A lap is"), c.long(), t("m long."))));
                } else if i.land.is_some() {
                    keep |= ui.button(t("Keep it")).on_hover_text(t("Puts it under More places, for your other cars.")).clicked();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(t("Remove")).clicked() {
                        wants = Some(Do::NoTrack);
                    }
                    if g.course.is_some() && i.land.is_some() {
                        keep |= ui.button(t("Keep it")).on_hover_text(t("Puts it under More places, for your other cars.")).clicked();
                    }
                });
            });
        }
        // The machines on it: what each shows now, and a way to them.
        let all = self.play().car.as_ref().map_or(vec![], |c| c.world.machines.iter().map(|m| (m.kind, m.state.reads, m.does())).collect());
        if !all.is_empty() {
            egui::Grid::new("machines").num_columns(3).spacing([8.0, 4.0]).show(ui, |ui| {
                for (k, (kind, reads, does)) in all.into_iter().enumerate() {
                    ui.label(egui::RichText::new(t(kind.name())).color(tk.text)).on_hover_text(t(kind.tip()));
                    ui.add_sized([72.0, 18.0], egui::Label::new(dim(format!("{reads:.0} {}", t(kind.unit()))))).on_hover_text(t(does));
                    if ui.button(t("Go there")).on_hover_text(t("Puts the car before it.")).clicked() {
                        visit = Some(k);
                    }
                    ui.end_row();
                }
            });
        }
        if let Some(k) = visit {
            self.play().visit(k);
        }
        if keep {
            let done = self.playground().zip(land::folder()).ok_or_else(String::new).and_then(|(mut v, f)| {
                if v["name"].as_str().is_none_or(str::is_empty) {
                    v["name"] = t("Playground").into();
                }
                land::keep(&f, &v, false)
            });
            let says = match done {
                Ok(_) => t("It is under More places now.").to_string(),
                Err(e) => e,
            };
            self.play().ground.says = Some((says, std::time::Instant::now()));
        }
        if let Some(w) = wants {
            self.do_floor(w);
        }
    }
}

#[cfg(test)]
mod tests {
    /// A light car before a barrier on the track, so many LDU from it, which looks straight at it. Which thing that is.
    fn before_a_barrier(ed: &mut Editor, far: f64) -> usize {
        ed.floor(Do::Track(0)).unwrap();
        let p = ed.play();
        let c = p.car.as_mut().unwrap();
        let first = p.ground.apart_laid.len() + p.ground.laid.len();
        let b = p.ground.broken.clone().unwrap();
        // (one with room before it: from its middle, straight away from its long side)
        for n in first..c.world.things.len() {
            let x = c.world.things[n].breaks.unwrap();
            let t = &c.world.things[n];
            // (a barrier, as long as it is there)
            let (low, high) = b.shards[x.first..x.first + x.count].iter().map(|s| s.thing.bounds()).fold((DVec3::MAX, DVec3::MIN), |a, s| (a.0.min(s.0), a.1.max(s.1)));
            if (high.x - low.x - 240.0).abs() > 2.0 || high.y - low.y > 60.0 {
                continue;
            }
            let (q, mid) = (t.at.1 * glam::DQuat::from_rotation_y(x.yaw), t.origin() + t.at.1 * x.at);
            for way in [q * DVec3::Z, q * DVec3::NEG_Z] {
                let yaw = way.x.atan2(way.z) - c.ahead.x.atan2(c.ahead.z);
                c.put(mid - way * far, yaw);
                let free = c.world.things.iter().enumerate().all(|(k, o)| k == n || {
                    let (a, b) = o.bounds();
                    (0..20).all(|s| {
                        let p = mid - way * (far * s as f64 / 20.0);
                        p.x < a.x - 60.0 || p.x > b.x + 60.0 || p.z < a.z - 60.0 || p.z > b.z + 60.0
                    })
                });
                if free && !c.in_the_way() {
                    return n;
                }
            }
        }
        panic!("no barrier has room before it");
    }

    #[test]
    fn a_car_breaks_through_what_stands_on_the_track() {
        let mut ed = super::super::tests::opened();
        let n = before_a_barrier(&mut ed, 500.0);
        let whole = ed.play().car.as_ref().unwrap().world.things.len();
        // Gently pushed it stands.
        ed.play().power = 0.25;
        let go = |ed: &mut Editor, seconds: f64| (0..(seconds * 60.0) as usize).for_each(|_| _ = ed.drive_on(1.0 / 60.0, &super::super::Wish { ahead: 1.0, ..Default::default() }));
        let now = |ed: &mut Editor| {
            let p = ed.play();
            let c = p.car.as_ref().unwrap();
            (c.world.things[n].gone, c.world.things.len(), p.ground.fallen.len(), c.weight().1)
        };
        go(&mut ed, 3.0);
        let slow = now(&mut ed);
        assert!(!slow.0 && slow.1 == whole, "{slow:?}");
        // From where it stands it can't get through with more strength either: its smooth tyres only spin on the grass.
        ed.play().power = 4.0;
        let still = ed.play().car.as_ref().unwrap().weight().1;
        assert!(still.distance(slow.3) < 1.0);
        go(&mut ed, 4.0);
        let spun = now(&mut ed);
        assert!(!spun.0 && spun.1 == whole && spun.3.distance(slow.3) < 10.0, "{spun:?} after {slow:?}");
        // At full speed it falls into its bricks, and the car goes on through them.
        before_a_barrier(&mut ed, 500.0);
        ed.play().power = 4.0;
        ed.play().heard = None;
        let from = now(&mut ed).3;
        go(&mut ed, 2.0);
        let fast = now(&mut ed);
        println!("{fast:?} from {from}");
        let pieces = fast.2;
        assert!(fast.0 && pieces > 3 && fast.1 == whole + pieces && fast.3.distance(from) > 560.0, "{fast:?}");
        let p = ed.play();
        assert!(p.heard.as_ref().unwrap().snaps >= pieces && p.heard.as_ref().unwrap().blow > 0.02, "{:?}", p.heard);
        let c = p.car.as_ref().unwrap();
        let moved = c.world.things[whole..].iter().filter(|t| t.at.0.distance(c.world.things[n].at.0) > 90.0).count();
        assert!(moved >= 1 && c.world.things[whole..].iter().all(|t| t.at.0.y < 1.0 && t.at.0.y > -400.0), "{moved}");
        // It is drawn in its pieces, and each has a look.
        ed.dress_track();
        let p = ed.play();
        let count = p.ground.meshes().count();
        assert_eq!(count, p.ground.parts().count());
        let c = p.car.as_ref().unwrap();
        let at = p.ground.poses(&c.world.things, DVec3::ZERO, None);
        assert!(at.iter().all(|x| x.0 < count));
        let of: Vec<&Arc<Mesh>> = p.ground.meshes().collect();
        assert!(at[at.len() - pieces..].iter().all(|x| !of[x.0].opaque.is_empty()));
        // Back in time it stands again.
        p.rewind(3.0);
        assert!(!p.car.as_ref().unwrap().world.things[n].gone && p.ground.fallen.is_empty());
        assert_eq!(p.car.as_ref().unwrap().world.things.len(), whole);
    }

    /// How long the looks of each ground take to make, and how many faces they have.
    #[test]
    #[ignore]
    fn how_long_dressing_takes() {
        let mut ed = Editor::new(crate::ldraw::Library::new(std::env::var("LDRAWDIR").ok().map(Into::into)), None, crate::creator::Creator::new(None, None));
        ed.add_part("3001.dat", Mat4::IDENTITY, 4);
        for n in 0..3 {
            let t = std::time::Instant::now();
            match n {
                0 => ed.floor(Do::Track(1)).unwrap(),
                1 => _ = ed.lay_playground(&serde_json::from_str(land::OWN[0].3).unwrap()).unwrap(),
                _ => _ = ed.lay_playground(&serde_json::from_str(land::OWN[1].3).unwrap()).unwrap(),
            }
            let laid = t.elapsed();
            let t = std::time::Instant::now();
            ed.dress_track();
            let g = &ed.play().ground;
            let faces: Vec<usize> = g.scenery.as_ref().unwrap().meshes.iter().map(|m| m.opaque.len() / 3).collect();
            println!("laid {laid:.2?}, dressed {:.2?}, {} pieces of {} faces, props {faces:?}", t.elapsed(), g.shards.len(), g.shards.iter().map(|m| m.opaque.len() / 3).sum::<usize>());
        }
    }

    #[test]
    fn what_hides_the_car_is_left_out() {
        let mut ed = super::super::tests::opened();
        ed.floor(Do::Track(0)).unwrap();
        ed.dress_track();
        let p = ed.play();
        let c = p.car.as_ref().unwrap();
        let first = p.ground.apart_laid.len() + p.ground.laid.len();
        let (low, high) = c.world.things[first + 3].bounds();
        let mid = (low + high) / 2.0;
        let count = |view| p.ground.poses(&c.world.things, DVec3::ZERO, view).len();
        let all = count(None);
        // From inside of it, from behind it, and with it behind the car.
        let far = DVec3::new(0.0, 0.0, 400.0);
        assert!(count(Some((mid, mid + far))) < all && count(Some((mid - far, mid + far))) < all);
        assert_eq!(count(Some((mid - DVec3::Y * 3000.0, mid - DVec3::Y * 2000.0))), all);
    }

    #[test]
    fn breaking_through_damages_the_car() {
        // (whether something comes off hangs on how it hits: so it is tried from a few places)
        let lost = |brittle: bool| -> usize {
            let hit = |far: f64| {
                let mut ed = super::super::tests::opened();
                before_a_barrier(&mut ed, far);
                (ed.play().power, ed.play().brittle) = (5.0, brittle);
                (0..120).for_each(|_| _ = ed.drive_on(1.0 / 60.0, &super::super::Wish { ahead: 1.0, ..Default::default() }));
                ed.play().lost.len()
            };
            [500.0, 550.0, 600.0, 650.0, 700.0].into_iter().map(hit).sum()
        };
        let (on, off) = (lost(true), lost(false));
        assert!(on > 0 && off == 0, "{on} {off}");
    }

    /// Only what broke is new for the graphics card: all that stands there still is the very same as before.
    #[test]
    fn a_crash_makes_nothing_new_but_what_broke() {
        let crash = |far: f64| {
            let mut ed = super::super::tests::opened();
            before_a_barrier(&mut ed, far);
            (ed.play().power, ed.play().brittle) = (5.0, true);
            let (before, made) = (ed.play_meshes(), ed.play().made);
            (0..120).for_each(|_| _ = ed.drive_on(1.0 / 60.0, &super::super::Wish { ahead: 1.0, ..Default::default() }));
            (!ed.play().lost.is_empty()).then_some((ed, before, made))
        };
        let (mut ed, before, made) = [700.0, 650.0, 600.0, 550.0, 500.0].into_iter().find_map(crash).unwrap();
        let (after, car) = (ed.play_meshes(), ed.play().car.as_ref().unwrap().pieces(&[]).len());
        assert!(ed.play().made > made && !ed.play().lost.is_empty() && before.len() > 20);
        let new = after.iter().filter(|m| !before.iter().any(|b| Arc::ptr_eq(b, m))).count();
        let fell = ed.play().ground.fallen.len();
        assert!(new <= car + fell, "{new} new ones for {car} pieces of the car and {fell} that fell off, of {}", after.len());
    }

    use super::super::tests::{opened, playing};
    use super::super::Wish;
    use super::*;
    use crate::motion::drive::tests::model;

    /// Drives ahead for so long; how high the middle of its weight came and how steep it stood (degrees).
    fn drive(p: &mut Play, seconds: f64) -> (f64, f64) {
        let rest = -p.car.as_ref().unwrap().weight().1.y;
        let (mut high, mut steep) = (0.0f64, 0.0f64);
        for _ in 0..(seconds * 60.0) as usize {
            p.run(1.0 / 60.0, &Wish { ahead: 1.0, ..Wish::default() });
            let c = p.car.as_ref().unwrap();
            high = high.max(-c.weight().1.y - rest);
            steep = steep.max(c.tilt());
        }
        (high, steep)
    }

    fn with(kind: Kind) -> Editor {
        let mut ed = playing(model(40));
        ed.floor(Do::Add(kind)).unwrap();
        ed.floor(Do::Size(1)).unwrap();
        ahead(&mut ed);
        ed
    }

    /// Moves what was added right before the car.
    fn ahead(ed: &mut Editor) {
        let p = ed.play();
        let o = p.ground.picked.unwrap();
        let [far, side, _] = p.from_start(p.middle(o), 0.0);
        let over = matches!(p.ground.items[0].kind, Kind::Ramp | Kind::Bumps | Kind::Stairs);
        assert!(far > 100.0 && (side.abs() < 1.0) == over, "one is put before the car, the others where they are seen: {far} {side}");
        p.move_to(o, p.spot(far, 0.0, 0.0).0);
    }

    fn things(p: &Play) -> &[Thing] {
        &p.car.as_ref().unwrap().world.things
    }

    #[test]
    fn a_car_climbs_a_ramp_and_lands_behind_it() {
        let mut ed = with(Kind::Ramp);
        let p = ed.play();
        let up = (p.ground.items[0].at[0] - p.first.0.x).abs();
        let half = |p: &mut Play| while p.gone()[0] < up { drive(p, 0.02); };
        half(p);
        let c = p.car.as_ref().unwrap();
        assert!((c.tilt() - 11.31).abs() < 1.0 && (p.first.0.y - c.weight().1.y - 48.0).abs() < 6.0, "{} {}", c.tilt(), p.first.0.y - c.weight().1.y);
        drive(p, 3.0);
        let c = p.car.as_ref().unwrap();
        assert!(c.stands() && p.gone()[0] > up + 400.0 && c.weight().1.y > -60.0, "{:?}", p.gone());
        // Left alone on the slope it stays there.
        p.restart();
        half(p);
        let stop = Wish { brake: true, ..Wish::default() };
        (0..90).for_each(|_| drop(p.run(1.0 / 60.0, &stop)));
        let was = p.car.as_ref().unwrap().weight().1;
        assert!(p.car.as_ref().unwrap().tilt() > 8.0, "{}", p.car.as_ref().unwrap().tilt());
        (0..90).for_each(|_| drop(p.run(1.0 / 60.0, &stop)));
        assert!(p.car.as_ref().unwrap().weight().1.distance(was) < 1.0, "{was} {}", p.car.as_ref().unwrap().weight().1);
    }

    /// Also on a track or a course, whose own walls come after it in the car's world.
    #[test]
    fn what_is_put_on_a_track_is_in_the_way() {
        let mut stops = |under: Option<Do>, kind: Kind| {
            let mut ed = playing(model(40));
            if let Some(d) = under {
                ed.floor(d).unwrap();
            }
            let walls: Vec<_> = things(ed.play()).iter().map(|t| t.bounds()).collect();
            let mut item = Item::new(kind, 1);
            (item.at, item.turn) = ed.play().spot(600.0, 0.0, 0.0);
            let want = item.at;
            ed.floor(Do::Put(Box::new(item))).unwrap();
            let p = ed.play();
            // It is there, and every wall is still where it was.
            let own = p.ground.of(p.ground.picked.unwrap());
            let (low, high) = own.iter().map(|n| things(p)[*n].bounds()).fold((DVec3::MAX, DVec3::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
            let mid = (low + high) / 2.0;
            assert!((mid.x - want[0]).hypot(mid.z - want[1]) < 30.0 && (high - low).length() < 400.0, "{kind:?} {low} {high} {want:?}");
            let left: Vec<_> = things(p).iter().enumerate().filter(|(n, _)| !own.contains(n)).map(|(_, t)| t.bounds()).collect();
            assert_eq!(left, walls);
            drive(p, 3.0);
            p.gone()[0]
        };
        let grounds = || [Do::Track(0), Do::Put(Box::new(Item::new(Kind::Land, 0)))];
        for g in grounds() {
            let far = stops(Some(g), Kind::Wall);
            assert!((400.0..600.0).contains(&far), "it stops at the wall: {far}");
        }
        for g in grounds() {
            assert!(stops(Some(g), Kind::Pile) > 600.0, "it goes through what is loose");
        }
    }

    #[test]
    fn a_wall_stops_it_and_bumps_and_stairs_shake_it() {
        let mut ed = with(Kind::Wall);
        let p = ed.play();
        let at = p.ground.items[0].at;
        let far = (at[0] - p.first.0.x).hypot(at[1] - p.first.0.z);
        drive(p, 4.0);
        // (its wheels reach 120 from the middle)
        assert!((far - 12.0 - 160.0..far - 100.0).contains(&p.gone()[0]), "{far} {:?}", p.gone());
        for (kind, up) in [(Kind::Bumps, 5.0), (Kind::Stairs, 30.0)] {
            let mut ed = with(kind);
            let p = ed.play();
            let (high, _) = drive(p, 5.0);
            let c = p.car.as_ref().unwrap();
            assert!(high > up && c.stands() && p.gone()[0] > 700.0, "{kind:?} {high} {:?}", p.gone());
        }
    }

    #[test]
    fn it_pushes_what_is_loose_and_the_start_puts_it_back() {
        for kind in [Kind::Brick, Kind::Ball, Kind::Cone] {
            let mut ed = playing(model(40));
            // (a smaller one goes between the wheels)
            let [x, y, z] = [80, 48, 40];
            let face = |p: [[i32; 3]; 4]| format!("4 16 {}\n", p.iter().flatten().map(|v| v.to_string()).collect::<Vec<_>>().join(" "));
            let sides = [-1, 1].map(|s| face([[x * s, y, z], [x * s, y, -z], [x * s, 0, -z], [x * s, 0, z]]) + &face([[x, y, z * s], [-x, y, z * s], [-x, 0, z * s], [x, 0, z * s]]));
            let top = face([[x, 0, z], [-x, 0, z], [-x, 0, -z], [x, 0, -z]]);
            ed.lib.put_virtual("3011.dat", format!("0 Brick\n{}{top}", sides.concat()).into_bytes());
            ed.floor(Do::Add(kind)).unwrap();
            ed.floor(Do::Size(2)).unwrap();
            ahead(&mut ed);
            let p = ed.play();
            p.restart();
            let was = things(p)[0].at;
            let (far, wide) = (was.0 - p.first.0, things(p)[0].bounds());
            drive(p, 3.0);
            let now = things(p)[0].at.0;
            assert!((now - was.0).length() > 100.0 && things(p)[0].depth() < 1.0, "{kind:?} {far} {wide:?}: {was:?} {now}");
            p.restart();
            let back = things(p)[0].at;
            assert!(back.0.distance(was.0) < 0.5, "{kind:?} {was:?} {back:?}");
        }
        // Once all lies still nothing is worked out any more.
        let mut ed = with(Kind::Pile);
        let p = ed.play();
        assert_eq!(things(p).len(), 14);
        drive(p, 3.0);
        assert!(things(p).iter().any(|t| (t.at.1 * DVec3::Y).y < 0.9 || t.at.0.distance(DVec3::new(p.ground.items[0].at[0], t.at.0.y, p.ground.items[0].at[1])) > 300.0));
        assert!(things(p).iter().all(|t| t.at.0.is_finite() && t.depth() < 2.0));
        let stop = Wish { brake: true, ..Wish::default() };
        let rests = (0..600).position(|_| !p.run(1.0 / 60.0, &stop));
        assert!(rests.is_some());
    }

    #[test]
    fn it_is_kept_in_the_model() {
        let mut ed = opened();
        ed.floor(Do::Playground).unwrap();
        let n = ed.play().ground.count();
        assert!(n > 10 && !ed.play().car.as_ref().unwrap().in_the_way());
        ed.keep_controls();
        let made = ed.play().made;
        let sm = ed.sm();
        assert_eq!((ed.doc.floor(&sm).len(), made), (n + 1, ed.play().made), "it is the same car still");
        // As it is opened again, with its colours and turns.
        let text = String::from_utf8(ed.doc.serialize()).unwrap();
        let doc = Document::parse(text.as_bytes());
        let read = doc.floor(&doc.submodels()[0]);
        assert_eq!(read, ed.doc.floor(&sm));
        assert_eq!(read.iter().filter(|i| i.kind == Kind::Brick).map(|i| i.colour).collect::<Vec<_>>(), [4, 14]);
        // It comes first, and the parts stay as they were.
        assert_eq!(ed.instances.len(), crate::ldraw::collect_instances(&doc, &doc.submodels()[0]).len());
        // Another size has its own things, and what the person put there stays.
        ed.floor(Do::Add(Kind::Ball)).unwrap();
        let first = ed.play().ground.items.iter().find(|i| i.kind == Kind::Pallet).cloned().unwrap();
        ed.floor(Do::Put(Box::new(Item { layout: land::PLAYGROUND, ..Item::new(Kind::Land, 2) }))).unwrap();
        let g = &ed.play().ground;
        assert!(g.count() == n + 1 && g.meshes.len() < g.laid.len() && !g.items.contains(&first));
        ed.floor(Do::NoTrack).unwrap();
        assert_eq!(ed.play().ground.items.iter().map(|i| i.kind).collect::<Vec<_>>(), [Kind::Ball]);
        ed.floor(Do::Clear).unwrap();
        ed.keep_controls();
        assert!(!String::from_utf8(ed.doc.serialize()).unwrap().contains("FLOOR"));
        // Put at a place of its own, but not where the car is.
        let (at, turn) = ed.play().spot(300.0, 40.0, 90.0);
        ed.floor(Do::Put(Box::new(Item { at, turn, ..Item::new(Kind::Cone, 0) }))).unwrap();
        let p = ed.play();
        let i = &p.ground.items[0];
        assert!(p.from_start(i.at, i.turn).iter().zip([300.0, 40.0, 90.0]).all(|(a, b)| (a - b).abs() < 1e-6));
        let at = p.spot(0.0, 0.0, 0.0).0;
        assert!(ed.floor(Do::Put(Box::new(Item { at, ..Item::new(Kind::Wall, 1) }))).is_err() && ed.play().ground.count() == 1);
    }

    #[test]
    fn the_track_lies_on_an_empty_floor() {
        let mut ed = opened();
        ed.floor(Do::Playground).unwrap();
        ed.keep_controls();
        assert!(ed.play().ground.count() > 10);
        ed.floor(Do::Add(Kind::Track)).unwrap();
        let g = &ed.play().ground;
        assert!(g.count() == 0 && g.track().is_some() && g.meshes.is_empty());
        // What is put on it afterwards stays there, also when it gets bigger.
        ed.floor(Do::Add(Kind::Cone)).unwrap();
        ed.floor(Do::Track(2)).unwrap();
        assert!(ed.play().ground.count() == 1 && ed.play().ground.track().unwrap().size == 2);
        // One step back, and the playground is there again.
        ed.keep_controls();
        ed.undo();
        assert!(ed.play().ground.count() > 10 && ed.play().ground.track().is_none());
    }

    #[test]
    fn another_model_stands_there_with_all_its_parts() {
        let mut ed = opened();
        let dir = std::env::temp_dir().join(format!("bc-floor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("My house.ldr");
        std::fs::write(&path, "0 House\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 box.dat\n1 1 0 -40 0 1 0 0 0 1 0 0 0 1 box.dat\n").unwrap();
        ed.floor(Do::Model(path)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let p = ed.play();
        let i = &p.ground.items[0];
        assert_eq!((i.called().as_str(), i.parts.len(), things(p).len(), things(p)[0].fixed), ("My house", 2, 1, true));
        assert!(things(p)[0].depth().abs() < 0.1 && (things(p)[0].bounds().0.y + 80.0).abs() < 0.5, "{:?}", things(p)[0].bounds());
        ed.floor(Do::Loose(true)).unwrap();
        assert!(!things(ed.play())[0].fixed);
        ed.keep_controls();
        let sm = ed.sm();
        let read = Document::parse(&ed.doc.serialize());
        assert_eq!(read.floor(&read.submodels()[0]), ed.play().ground.items);
        assert_eq!(ed.doc.floor(&sm)[0].parts[1].0, 1);
        // Its parts are no parts of this model.
        assert_eq!(crate::ldraw::collect_instances(&ed.doc, &sm).len(), ed.instances.len());
        // Whose places the parts are in changes for them too.
        let raw = format!("{PART}1 4 10 0 0 1 0 0 0 1 0 0 0 1 3536.dat");
        let there = moved(&raw, Places::LDraw, Places::Studio).unwrap();
        assert!(there != raw && moved(&there, Places::Studio, Places::LDraw).unwrap() == raw, "{there}");
    }

    #[test]
    fn it_is_moved_turned_and_taken_away() {
        let mut ed = with(Kind::Ramp);
        let p = ed.play();
        let o = p.ground.picked.unwrap();
        let at = p.middle(o);
        assert!(p.move_to(o, [at[0] + 103.0, at[1] - 52.0]) && !p.move_to(o, [at[0] + 101.0, at[1] - 48.0]));
        assert_eq!(p.middle(o), [((at[0] + 103.0) / 10.0f64).round() * 10.0, ((at[1] - 52.0) / 10.0f64).round() * 10.0]);
        // Not onto the car.
        let first = p.first.0;
        assert!(!p.move_to(o, [first.x, first.z]) && p.middle(o) != [first.x, first.z]);
        // It is hit where it is, seen from above, and nothing beside it.
        let mid = p.middle(o);
        assert_eq!(p.hit(DVec3::new(mid[0], -500.0, mid[1]), DVec3::Y), Some(o));
        assert_eq!(p.hit(DVec3::new(mid[0] + 900.0, -500.0, mid[1]), DVec3::Y), None);
        // Nor through the car.
        let (car, to) = (p.car.as_ref().unwrap().weight().1, DVec3::new(mid[0], -5.0, mid[1]));
        let way = (to - car).normalize();
        assert_eq!(p.hit(car - way * 400.0, way), None);
        let turn = p.ground.items[0].turn;
        ed.floor(Do::Turn(TURN)).unwrap();
        assert!(((ed.play().ground.items[0].turn - turn).rem_euclid(360.0) - 15.0).abs() < 1e-9);
        ed.floor(Do::Copy).unwrap();
        let p = ed.play();
        assert!(p.ground.count() == 2 && p.ground.picked == Some(Owner::Item(1)) && p.middle(Owner::Item(1)) != p.middle(Owner::Item(0)));
        // A pushed brick stays where it lies when something else changes.
        ed.floor(Do::Clear).unwrap();
        ed.floor(Do::Add(Kind::Brick)).unwrap();
        let p = ed.play();
        drive(p, 3.0);
        let lies = things(p)[0].at.0;
        ed.floor(Do::Add(Kind::Cone)).unwrap();
        ed.floor(Do::Size(2)).unwrap();
        assert!(things(ed.play())[0].at.0.distance(lies) < 0.01);
        ed.floor(Do::Remove).unwrap();
        assert!(ed.play().ground.count() == 1 && things(ed.play())[0].at.0.distance(lies) < 0.01);
    }

    #[test]
    fn what_stands_beside_the_car_in_the_model_is_there_to_be_pushed() {
        let mut m = model(40);
        // One ahead of it, and one that it stands on.
        let way = playing(model(40)).play().first.1;
        let mut ahead = m.1[0].clone();
        ahead.m.w_axis.x += way.x as f32 * 400.0;
        let mut under = m.1[0].clone();
        under.m.w_axis.y += 80.0;
        m.1.extend([ahead, under]);
        let mut ed = playing(m);
        let p = ed.play();
        assert_eq!((p.ground.apart.len(), things(p).len()), (1, 1));
        assert!(p.trouble.iter().any(|s| s.ends_with(": 1")), "{:?}", p.trouble);
        let far = p.middle(Owner::Apart(0))[0] - p.car.as_ref().unwrap().weight().1.x;
        assert!((far * way.x - 400.0).abs() < 30.0, "{far}");
        // Turned about its middle, and moved to and fro.
        let (o, was) = (Owner::Apart(0), p.middle(Owner::Apart(0)));
        p.ground.picked = Some(o);
        (0..6).for_each(|_| ed.floor(Do::Turn(TURN)).unwrap());
        let p = ed.play();
        let now = p.middle(o);
        assert!(p.ground.apart[0].turn == 90.0 && (now[0] - was[0]).hypot(now[1] - was[1]) < 0.01, "{was:?} {now:?}");
        assert!(p.move_to(o, [was[0], was[1] + 200.0]) && (p.middle(o)[1] - was[1] - 200.0).abs() < 5.1 && p.move_to(o, was));
        drive(p, 3.0);
        assert!((p.middle(Owner::Apart(0))[0] - was[0]) * way.x > 60.0);
    }
}
