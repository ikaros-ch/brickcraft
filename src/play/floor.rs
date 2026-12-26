//! What stands on Play's floor besides the car: ramps, bumps, stairs, walls, cones, bricks, balls and other models of
//! the person, and those parts of the model that are not part of the car.
//!
//! They are kept in the model as notes, one line each: `0 !BRICKCRAFT FLOOR ramp at=120,-300 turn=90 size=1`; another
//! model with its parts on the lines after it, so that it is there wherever the file is opened.

use super::keys::{Input, Mouse, Now};
use super::Play;
use crate::App;
use crate::editor::Editor;
use crate::i18n::t;
use crate::ldraw::{Document, Instance, Line, Places, SubModel};
use crate::motion::drive;
use crate::motion::things::Thing;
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
    Model,
    /// The timed track (`track.rs`).
    Track,
}

impl Kind {
    pub const ALL: [Kind; 10] = [Kind::Ramp, Kind::Bumps, Kind::Stairs, Kind::Wall, Kind::Cone, Kind::Ball, Kind::Brick, Kind::Pile, Kind::Model, Kind::Track];

    /// As it is written in a file.
    pub fn word(self) -> &'static str {
        ["ramp", "bumps", "stairs", "wall", "cone", "ball", "brick", "brick-wall", "model", "track"][self as usize]
    }

    pub fn of(word: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.word() == word)
    }

    pub fn name(self) -> &'static str {
        ["Ramp", "Bumps", "Stairs", "Wall", "Cone", "Ball", "Brick", "Brick wall", "Model", "Track"][self as usize]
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
            "Another model of yours, from a file. It stands fast, or can be pushed.",
            "A kart track with a lap clock. The car begins at its start.",
        ][self as usize]
    }

    fn colour(self) -> u32 {
        [14, 25, 1, 72, 25, 4, 4, 4, 16, 16][self as usize]
    }

    fn fixed(self) -> bool {
        matches!(self, Kind::Ramp | Kind::Bumps | Kind::Stairs | Kind::Wall | Kind::Model | Kind::Track)
    }
}

/// One thing as the person put it there.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub kind: Kind,
    pub size: usize,
    pub at: [f64; 2],
    /// Degrees, to the left as seen from above.
    pub turn: f64,
    pub colour: u32,
    /// Another model: whether it can be pushed, its name and its parts.
    pub loose: bool,
    pub name: String,
    pub parts: Arc<Vec<(u32, Mat4, String)>>,
    /// The track: which way round, and the best times, each with the layout, its size and how strong the motors were.
    pub layout: usize,
    pub best: Vec<[f64; 4]>,
}

impl Item {
    pub fn new(kind: Kind, size: usize) -> Item {
        Item { kind, size, at: [0.0; 2], turn: 0.0, colour: kind.colour(), loose: false, name: String::new(), parts: Default::default(), layout: 0, best: vec![] }
    }

    pub fn called(&self) -> String {
        if self.kind == Kind::Model && !self.name.is_empty() { self.name.clone() } else { t(self.kind.name()).to_string() }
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
        if self.layout > 0 {
            s += &format!(" way={}", self.layout);
        }
        if !self.best.is_empty() {
            s += &format!(" best={}", self.best.iter().map(|b| format!("{}/{}/{:.1}/{:.2}", b[0], b[1], b[2], b[3])).collect::<Vec<_>>().join(","));
        }
        if !self.name.is_empty() {
            s += &format!(" name={}", self.name);
        }
        let part = |p: &(u32, Mat4, String)| format!("{PART}{}", line(p.0, p.1, &p.2).text());
        std::iter::once(s).chain(self.parts.iter().map(part)).collect()
    }

    fn parse(s: &str) -> Option<Item> {
        let (s, name) = s.split_once(" name=").unwrap_or((s, ""));
        let mut words = s.split_whitespace();
        let mut i = Item::new(Kind::of(words.next()?)?, 1);
        i.name = name.trim().to_string();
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
        for l in &self.lines[sm.start..sm.end] {
            let Line::Raw(r) = l else { continue };
            if let Some(p) = part_of(r) {
                if let Some(i) = out.last_mut().filter(|i| i.kind == Kind::Model) {
                    Arc::make_mut(&mut i.parts).push((p.color, p.m, p.name));
                }
            } else if let Some(i) = r.strip_prefix(FLOOR).and_then(Item::parse) {
                out.push(i);
            }
        }
        out.retain(|i| i.kind != Kind::Model || !i.parts.is_empty());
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
    /// Where it is from the middle of its item.
    off: DVec3,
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

#[derive(Default)]
pub struct Ground {
    pub items: Vec<Item>,
    laid: Vec<Laid>,
    meshes: Vec<Mesh>,
    pub apart: Vec<Apart>,
    apart_laid: Vec<(Laid, Mesh)>,
    pub picked: Option<Owner>,
    pub held: Option<Held>,
    /// Why something could not be put there, and since when that is shown.
    pub says: Option<(String, std::time::Instant)>,
    /// The track as it lies there, if there is one, what is solid on it, and how it looks once that was needed.
    pub course: Option<super::track::Course>,
    walls: Vec<Laid>,
    /// What fell off the car: the last things in its world.
    pub(super) fallen: Vec<Mesh>,
    scenery: Option<super::bricks::Scenery>,
}

impl Ground {
    /// How many there are besides the track.
    pub fn count(&self) -> usize {
        self.items.iter().filter(|i| i.kind != Kind::Track).count()
    }

    pub fn track(&self) -> Option<&Item> {
        self.items.iter().find(|i| i.kind == Kind::Track)
    }

    /// The place and the turn (radians) of a thing at the start.
    fn start(&self, l: &Laid) -> (DVec3, f64) {
        match l.owner {
            Owner::Item(i) => {
                let (at, yaw) = (self.items[i].at, self.items[i].turn.to_radians());
                (DVec3::new(at[0], 0.0, at[1]) + glam::DQuat::from_rotation_y(yaw) * l.off, yaw)
            }
            Owner::Apart(g) => (self.apart[g].at, self.apart[g].turn.to_radians()),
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
    pub fn meshes(&self) -> impl Iterator<Item = &Mesh> {
        self.apart_laid.iter().map(|x| &x.1).chain(&self.meshes).chain(self.scenery.iter().flat_map(|s| &s.meshes)).chain(&self.fallen)
    }

    /// Where each thing and all of the track is, seen from `base`, and which of the meshes it has.
    pub fn poses(&self, things: &[Thing], base: DVec3) -> Vec<(usize, Mat4)> {
        let n = self.apart_laid.len() + self.meshes.len();
        let mut out: Vec<(usize, Mat4)> = things.iter().take(n).map(|t| t.pose(base)).enumerate().collect();
        if let (Some(s), Some(i)) = (&self.scenery, self.track()) {
            let to = Mat4::from_translation((DVec3::new(i.at[0], 0.0, i.at[1]) - base).as_vec3()) * Mat4::from_rotation_y(i.turn.to_radians() as f32);
            out.extend(s.at.iter().map(|(k, m)| (n + k, to * *m)));
        }
        let m = n + self.scenery.as_ref().map_or(0, |s| s.meshes.len());
        let first = things.len().saturating_sub(self.fallen.len());
        out.extend(things[first..].iter().enumerate().map(|(k, t)| (m + k, t.pose(base))));
        out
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
    /// Puts everything where it is at the start.
    pub fn lay(&mut self) {
        self.mend();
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
            c.world.turf = self.ground.course.as_ref().map(|c| c.turf.clone());
        }
        self.rest = 0.0;
    }

    /// Puts what is this one's there again, over what lies there now.
    pub fn put(&mut self, o: Owner) {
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
        if self.car.as_ref().is_some_and(|c| c.in_the_way()) {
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
        let track = |o: &Owner| matches!(o, Owner::Item(i) if self.ground.items[*i].kind == Kind::Track);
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
        ([p.x, p.z], ((-way.x).atan2(-way.z).to_degrees() - turn).rem_euclid(360.0))
    }

    /// And back.
    pub fn from_start(&self, at: [f64; 2], turn: f64) -> [f64; 3] {
        let (first, way) = self.first;
        let d = DVec3::new(at[0] - first.x, 0.0, at[1] - first.z);
        [d.dot(way), d.dot(way.cross(DVec3::NEG_Y)), ((-way.x).atan2(-way.z).to_degrees() - turn).rem_euclid(360.0)]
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
    /// Some of everything.
    Playground,
    Turn(f64),
    Size(usize),
    Loose(bool),
    Copy,
    Remove,
    /// Everything but the track.
    Clear,
    /// The track, as big as this, and this way round.
    Track(usize),
    Way(usize),
    NoTrack,
}

impl Editor {
    /// What stands on the floor, made from what the model says (after `make_play`), and put there.
    pub(super) fn furnish(&mut self) {
        let sm = self.sm();
        let items = self.doc.floor(&sm);
        let inst = self.instances.clone();
        let weights = self.part_weights();
        let Some(own) = self.play.as_ref().and_then(|p| p.car.as_ref()).map(|c| (c.parts.clone(), c.shift)) else { return };
        let mut ground = Ground { items, ..Default::default() };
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
            let mesh = crate::render::build_mesh(&mut self.lib, &parts.into_iter().map(|i| (i, crate::render::Look::Lit)).collect::<Vec<_>>(), true);
            ground.apart_laid.push((Laid { owner: Owner::Apart(ground.apart.len()), thing: t, off: DVec3::ZERO }, mesh));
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
        let (mut laid, mut meshes, mut walls) = (Vec::new(), Vec::new(), Vec::new());
        for (n, i) in items.iter().enumerate() {
            let owner = Owner::Item(n);
            if i.kind == Kind::Track {
                walls = super::bricks::solids(i.layout, i.size).into_iter().map(|thing| Laid { owner, thing, off: DVec3::ZERO }).collect();
                continue;
            }
            if let Some((k, grams, ball)) = super::bricks::kit(i) {
                let thing = if let Some(r) = ball { Thing::ball(r, grams) } else { Thing::solid(&k.plain.solids, grams, i.kind.fixed()) };
                laid.push(Laid { owner, thing, off: DVec3::ZERO });
                meshes.push(k.mesh(&mut self.lib));
                continue;
            }
            for (parts, off, fixed) in self.built(i) {
                let mut thing = drive::thing(&mut self.lib, &parts, &weights, fixed);
                // It stands on the floor, or as high as it is said to.
                thing.put(DVec3::ZERO, 0.0);
                let off = off - DVec3::Y * thing.depth();
                laid.push(Laid { owner, thing, off });
                meshes.push(crate::render::build_mesh(&mut self.lib, &parts.into_iter().map(|i| (i, crate::render::Look::Lit)).collect::<Vec<_>>(), true));
            }
        }
        let Some(p) = &mut self.play else { return };
        (p.ground.laid, p.ground.meshes, p.ground.walls) = (laid, meshes, walls);
        p.ground.course = p.ground.track().map(super::track::Course::new);
        p.made += 1;
        p.lay();
    }

    /// Makes what the track looks like, unless that is there: only where it is seen.
    pub(super) fn dress_track(&mut self) {
        let want = self.play().ground.track().map(|i| (i.layout, i.size));
        if self.play().ground.scenery.as_ref().map(|s| s.of) != want {
            let made = want.map(|(layout, size)| super::bricks::scenery(&mut self.lib, layout, size));
            self.play().ground.scenery = made;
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

    /// The parts of the model in a file, for the floor.
    pub fn other_model(&mut self, path: &std::path::Path) -> Result<Item, String> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let (mut doc, custom) = if ext == "io" {
            let io = crate::iofile::IoFile::read(path)?;
            let primary = io.primary_ldraw().ok_or("the file has no model inside")?;
            (Document::parse(io.get(primary).unwrap()), io.custom_parts())
        } else {
            crate::roundtrip::parse_ldraw(&std::fs::read(path).map_err(|e| e.to_string())?)
        };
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
        let track = match &what {
            Do::Add(Kind::Track) => Some(suits),
            Do::Put(i) if i.kind == Kind::Track => Some(i.size),
            Do::Track(size) => Some(*size),
            Do::Way(_) => Some(self.play().ground.track().map_or(suits, |i| i.size)),
            _ => None,
        };
        let layout = match &what {
            Do::Put(i) => Some(i.layout),
            Do::Way(n) => Some((*n).min(super::track::LAYOUTS.len() - 1)),
            _ => None,
        };
        if track.is_some() || what == Do::NoTrack {
            return self.lay_track(track.map(|s| s.min(SIZES.len() - 1)), layout);
        }
        let new: Vec<Item> = match &what {
            Do::Add(kind) => vec![Item::new(*kind, suits)],
            Do::Model(path) => vec![self.other_model(path)?],
            Do::Put(i) => vec![(**i).clone()],
            Do::Playground => playground(suits),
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
                Kind::Track => 0,
                _ => 1,
            };
            if p.ground.items.iter().chain(&new).map(bricks).sum::<usize>() > MOST {
                return Err(t("There are too many things on the floor. Remove some first.").into());
            }
            let first = p.ground.items.len();
            if what == Do::Playground {
                p.ground.items.extend(new);
                self.make_things();
                // It lies ahead of the car, all together.
                let p = self.play();
                let own: Vec<usize> = (first..p.ground.items.len()).collect();
                let reach = own.iter().map(|i| p.ground.items[*i].at).map(|a| a[0].hypot(a[1])).fold(0.0, f64::max) + 250.0 * SIZES[suits];
                let (at, turn) = if first == 0 { p.ahead() } else { p.free(reach, false) };
                let q = glam::DQuat::from_rotation_y(turn.to_radians());
                for i in own {
                    let i = &mut p.ground.items[i];
                    let to = q * DVec3::new(i.at[0], 0.0, i.at[1]) + DVec3::new(at[0], 0.0, at[1]);
                    (i.at, i.turn) = ([to.x, to.z], (i.turn + turn).rem_euclid(360.0));
                }
                p.ground.picked = None;
                p.lay();
                return Ok(());
            }
            for mut i in new {
                if i.kind == Kind::Brick && matches!(what, Do::Add(_)) {
                    i.colour = COLOURS[self.play().ground.items.iter().filter(|o| o.kind == Kind::Brick).count() % 5];
                }
                let p = self.play();
                // What lies about stays where it is.
                let now: Vec<Thing> = p.car.as_ref().map_or(vec![], |c| c.world.things.clone());
                // (far away until its size is known)
                let given = std::mem::replace(&mut i.at, [1e5, 1e5]);
                p.ground.items.push(i);
                self.make_things();
                let p = self.play();
                let o = Owner::Item(p.ground.items.len() - 1);
                let own = p.ground.of(o);
                let c = p.car.as_mut().unwrap();
                let (low, high) = own.iter().map(|n| c.world.things[*n].bounds()).fold((DVec3::MAX, DVec3::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
                now.into_iter().enumerate().for_each(|(n, t)| c.world.things[n] = t);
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
                if p.car.as_ref().is_some_and(|c| c.in_the_way()) {
                    self.floor(Do::Remove)?;
                    return Err(t("The car stands there.").into());
                }
            }
            return Ok(());
        }
        let p = self.play();
        if what == Do::Clear {
            p.ground.items.retain(|i| i.kind == Kind::Track);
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
            if p.car.as_ref().is_some_and(|c| c.in_the_way()) {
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
                if p.car.as_ref().is_some_and(|c| c.in_the_way()) {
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
        let now: Vec<Thing> = (p.ground.all().zip(&p.car.as_ref().unwrap().world.things)).filter(|(l, _)| l.owner != Owner::Item(n)).map(|x| x.1.clone()).collect();
        self.make_things();
        let p = self.play();
        let others: Vec<usize> = p.ground.all().enumerate().filter(|(_, l)| gone || l.owner != Owner::Item(n)).map(|x| x.0).collect();
        let c = p.car.as_mut().unwrap();
        others.into_iter().zip(now).for_each(|(k, t)| c.world.things[k] = t);
        c.world.stir();
        if !gone {
            p.put(Owner::Item(n));
            // (a bigger one may no longer have room before the car)
            if p.car.as_ref().is_some_and(|c| c.in_the_way()) {
                let reach = p.outline(Owner::Item(n)).first().map_or(200.0, |a| a.distance(p.outline(Owner::Item(n))[2]) / 2.0);
                let was = std::mem::replace(&mut p.ground.items[n].at, [1e5, 1e5]);
                p.put(Owner::Item(n));
                p.ground.items[n].at = if p.car.is_some() { p.free(reach, false).0 } else { was };
                p.put(Owner::Item(n));
            }
        }
        Ok(())
    }

    /// Lays the track under the car, as big as this and this way round (or as it was), or takes it away. There is only
    /// one, and nothing that stood there before is left on it.
    fn lay_track(&mut self, size: Option<usize>, layout: Option<usize>) -> Result<(), String> {
        let p = self.play();
        if p.car.is_none() {
            return Err(t("There is nothing to drive yet. Build a car or open one.").into());
        }
        let way = p.first.1;
        p.ground.picked = None;
        match (size, p.ground.items.iter_mut().find(|i| i.kind == Kind::Track)) {
            (Some(s), Some(i)) => (i.size, i.layout) = (s, layout.unwrap_or(i.layout)),
            (Some(s), None) => p.ground.items = vec![Item { layout: layout.unwrap_or(0), turn: (-way.x).atan2(-way.z).to_degrees().rem_euclid(360.0), ..Item::new(Kind::Track, s) }],
            (None, _) => p.ground.items.retain(|i| i.kind != Kind::Track),
        }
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

impl Play {
    /// Where a playground begins: straight ahead of the car.
    fn ahead(&self) -> ([f64; 2], f64) {
        let Some(c) = &self.car else { return ([0.0; 2], 0.0) };
        let (mid, way) = (c.weight().1 + c.heading() * (c.size() + 80.0), c.heading());
        ([mid.x, mid.z], (-way.x).atan2(-way.z).to_degrees())
    }
}

/// Some of everything, ahead of the car (which looks along -z) from where it stands.
fn playground(size: usize) -> Vec<Item> {
    let s = SIZES[size];
    let one = |kind: Kind, x: f64, ahead: f64, turn: f64| Item { at: [x * s, -ahead * s], turn, ..Item::new(kind, size) };
    let mut all = vec![
        // A hill to drive over.
        one(Kind::Ramp, 0.0, 420.0, 0.0),
        one(Kind::Ramp, 0.0, 820.0, 180.0),
        one(Kind::Pile, 0.0, 1500.0, 0.0),
        one(Kind::Bumps, -480.0, 420.0, 0.0),
        one(Kind::Stairs, -480.0, 1100.0, 0.0),
        one(Kind::Ball, -220.0, 160.0, 0.0),
        one(Kind::Wall, 480.0, 1500.0, 0.0),
    ];
    all.extend((0..5).map(|k| one(Kind::Cone, if k % 2 == 0 { 420.0 } else { 540.0 }, 200.0 + 240.0 * k as f64, 0.0)));
    all.extend((0..3).map(|k| Item { colour: COLOURS[k], ..one(Kind::Brick, 200.0 + 50.0 * k as f64, 100.0 - 60.0 * k as f64, 30.0 * k as f64) }));
    all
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
        use crate::ribbon::{big_button, small_button, text_width};
        let mut wants = None;
        App::group_box(ui, "On the floor", tk, |ui| {
            if big_button(ui, Icon::Ramp, &t("Playground"), false, true, &t("Puts some of everything before the car: a hill, bumps, stairs, cones, bricks and a ball")).clicked() {
                wants = Some(Do::Playground);
            }
            let there = self.play().ground.track().is_some();
            if big_button(ui, Icon::Track, &t("Track"), there, true, &t("Lays a kart track with a lap clock on the floor, with the car at its start. What else stands there is taken away.")).clicked() {
                wants = Some(if there { Do::NoTrack } else { Do::Add(Kind::Track) });
            }
            for three in Kind::ALL[..9].chunks(3) {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let label = |k: Kind| if k == Kind::Model { format!("{}...", t("My model")) } else { t(k.name()).to_string() };
                    let w = three.iter().map(|k| text_width(ui, &label(*k), 12.0)).fold(40.0, f32::max) + 16.0;
                    for k in three {
                        if small_button(ui, &label(*k), w, true, &t(k.tip())).clicked() {
                            wants = Some(Do::Add(*k));
                        }
                    }
                });
            }
        });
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
            (way.y > 0.01).then(|| from + way * (-from.y / way.y)).map(|p| [p.x, p.z])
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
                for (k, by) in [("←", TURN), ("→", -TURN)] {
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
        if let Some(w) = wants {
            self.do_floor(w);
        }
    }
}

#[cfg(test)]
mod tests {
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
        assert_eq!((ed.doc.floor(&sm).len(), made), (n, ed.play().made), "it is the same car still");
        // As it is opened again, with its colours and turns.
        let text = String::from_utf8(ed.doc.serialize()).unwrap();
        let doc = Document::parse(text.as_bytes());
        let read = doc.floor(&doc.submodels()[0]);
        assert_eq!(read, ed.doc.floor(&sm));
        assert_eq!(read.iter().filter(|i| i.kind == Kind::Brick).map(|i| i.colour).collect::<Vec<_>>(), [4, 14, 1]);
        // It comes first, and the parts stay as they were.
        assert_eq!(ed.instances.len(), crate::ldraw::collect_instances(&doc, &doc.submodels()[0]).len());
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
