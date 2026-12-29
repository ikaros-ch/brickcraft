//! Chains: links that hang in each other and run round gears (3711 and its like), and the treads of tracks (57518 and
//! its like), which run round sprockets of their own. A closed one goes round as it was built: each link moves to where
//! the next one was. `laid` puts a new one round gears.

use crate::ldraw::{ConnKind, Instance, Library, norm_name, placed};
use crate::motion::{Kind, Ring, rings};
use glam::{Mat4, Vec2, Vec3};
use std::collections::HashMap;
use std::f32::consts::TAU;

/// What a chain holds together: each two links that hang in each other, and each gear with the links that lie on it.
/// These may be in each other.
pub fn joined(lib: &mut Library, inst: &[Instance]) -> Vec<(usize, usize)> {
    let whole = treads(lib, inst).into_iter().flat_map(|t| t.on.into_iter().map(move |w| (w.0, t.run.parts[0])));
    let mut out: Vec<(usize, usize)> = whole.collect();
    let all = loops(inst);
    if all.is_empty() {
        return out;
    }
    let hung = all.iter().flat_map(|l| (0..l.parts.len()).map(|k| (l.parts[k], l.parts[(k + 1) % l.parts.len()])));
    out.extend(hung);
    for (g, i) in inst.iter().enumerate() {
        for r in rings(lib, &i.name) {
            let r = Ring { at: i.m.transform_point3(r.at), axis: i.m.transform_vector3(r.axis).normalize_or_zero(), ..r };
            for l in all.iter().filter(|l| l.runs_on(&r).is_some()) {
                // (as far as a link and a tooth reach)
                out.extend((0..l.parts.len()).filter(|k| l.at[*k].distance(r.at) < r.radius + l.size.pitch() * 2.0).map(|k| (g, l.parts[k])));
            }
        }
    }
    out
}

/// The two sizes there are.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    /// For ordinary gears: a link lies over two teeth.
    Chain,
    /// Wide treads, for sprockets.
    Track,
}

impl Size {
    /// How far apart the places are where a link hangs on the one before and where the next one hangs on it.
    pub fn pitch(self) -> f32 {
        if self == Size::Chain { 16.0 } else { 30.0 }
    }

    /// Those two places, in the link's own frame. (Its other side, to which it lies on the ground, is -y.)
    fn ends(self) -> [Vec3; 2] {
        [Vec3::ZERO, if self == Size::Chain { Vec3::Z * 16.0 } else { Vec3::Z * -30.0 }]
    }

    /// The one that runs on such a gear, if any does.
    pub fn of(r: &Ring) -> Option<Size> {
        [Size::Chain, Size::Track].into_iter().find(|s| s.round(r).is_some())
    }

    /// How many links go once round such a gear, if one like this runs on it at all.
    fn round(self, r: &Ring) -> Option<usize> {
        let teeth = r.teeth.round() as usize;
        match (self, r.kind) {
            (Size::Chain, Kind::Spur | Kind::Double | Kind::Crown) => (teeth >= 8 && teeth % 2 == 0 && (r.radius - 1.25 * r.teeth).abs() < 0.6).then_some(teeth / 2),
            (Size::Track, Kind::Sprocket) => Some(teeth),
            _ => None,
        }
    }

    /// How far from the middle of a gear the links hang together that lie on it, `n` to go round.
    fn radius(self, n: usize) -> f32 {
        self.pitch() / 2.0 / (std::f32::consts::PI / n as f32).sin()
    }

    /// The links to choose from: their numbers, the usual one first.
    pub fn links(self) -> &'static [&'static str] {
        if self == Size::Chain { &["3711", "3873"] } else { &["88323", "88323c03", "69910"] }
    }
}

/// Which size of link a part is, if it is one.
pub fn link(name: &str) -> Option<Size> {
    let n = norm_name(name);
    // (57518c01: with its rubber foot on)
    let n = n.trim_end_matches(".dat").split('c').next().unwrap_or_default();
    match n {
        "3711" | "3711a" | "3711b" | "14696" | "3873" | "15379" | "3249" => Some(Size::Chain),
        "57518" | "88323" | "69900" | "69910" => Some(Size::Track),
        _ => None,
    }
}

/// A closed chain in a model.
#[derive(Clone, Debug)]
pub struct Loop {
    pub size: Size,
    /// Its links one after the other, and where each hangs on the one before.
    pub parts: Vec<usize>,
    pub at: Vec<Vec3>,
    /// The line that its links bend about, so that it goes round as a right hand's fingers do.
    pub axis: Vec3,
}

/// The closed chains among the parts.
pub fn loops(inst: &[Instance]) -> Vec<Loop> {
    // (laid by hand they don't always meet exactly)
    const NEAR: f32 = 6.0;
    let cell = |p: Vec3| (p / NEAR).round().as_ivec3();
    let mut first: HashMap<(glam::IVec3, bool), Vec<usize>> = HashMap::new();
    let mut ends: HashMap<usize, (Size, [Vec3; 2])> = HashMap::new();
    for (k, i) in inst.iter().enumerate() {
        if let Some(size) = link(&i.name) {
            let e = size.ends().map(|p| i.m.transform_point3(p));
            ends.insert(k, (size, e));
            first.entry((cell(e[0]), size == Size::Chain)).or_default().push(k);
        }
    }
    let next = |k: usize| {
        let (size, e) = ends[&k];
        let around = (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| glam::IVec3::new(x, y, z))));
        let near = around.filter_map(|d| first.get(&(cell(e[1]) + d, size == Size::Chain))).flatten().copied();
        near.filter(|j| *j != k).map(|j| (j, ends[&j].1[0].distance(e[1]))).filter(|x| x.1 < NEAR).min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0))).map(|x| x.0)
    };
    let mut seen: Vec<bool> = vec![false; inst.len()];
    let mut out = Vec::new();
    let mut all: Vec<usize> = ends.keys().copied().collect();
    all.sort();
    for k in all {
        if seen[k] {
            continue;
        }
        let mut parts = vec![k];
        seen[k] = true;
        let closed = loop {
            match next(*parts.last().unwrap()) {
                Some(j) if j == k => break true,
                Some(j) if !seen[j] => {
                    seen[j] = true;
                    parts.push(j);
                }
                _ => break false,
            }
        };
        if !closed || parts.len() < 4 {
            // (another link may be where it closes)
            parts.iter().filter(|j| **j != k).for_each(|j| seen[*j] = false);
            continue;
        }
        let at: Vec<Vec3> = parts.iter().map(|j| ends[j].1[0]).collect();
        let mid = at.iter().sum::<Vec3>() / at.len() as f32;
        let axis: Vec3 = (0..at.len()).map(|j| (at[j] - mid).cross(at[(j + 1) % at.len()] - mid)).sum();
        let Some(axis) = axis.try_normalize().filter(|a| at.iter().all(|p| (*p - mid).dot(*a).abs() < 4.0)) else { continue };
        out.push(Loop { size: ends[&k].0, parts, at, axis });
    }
    out
}

/// A rubber tread in one piece, which lies round its wheels as it is drawn: it goes round there as a chain does.
#[derive(Clone, Debug)]
pub struct Whole {
    /// Its one part, and where its ridges begin.
    pub run: Loop,
    /// The wheels in it, each with what turns and how far that takes the tread for each radian.
    pub on: Vec<(usize, Ring, f32)>,
}

/// The rubber treads among the parts.
pub fn treads(lib: &mut Library, inst: &[Instance]) -> Vec<Whole> {
    let mut out = Vec::new();
    for (p, i) in inst.iter().enumerate() {
        let g = lib.part(&i.name);
        let Some(t) = g.tread else { continue };
        let at: Vec<Vec3> = t.places().into_iter().map(|p| i.m.transform_point3(p)).collect();
        let mid = at.iter().sum::<Vec3>() / at.len() as f32;
        let axis = (0..at.len()).map(|j| (at[j] - mid).cross(at[(j + 1) % at.len()] - mid)).sum::<Vec3>().normalize_or_zero();
        let seats = placed(&g.conns, &i.m);
        let mut on = Vec::new();
        for (q, o) in inst.iter().enumerate().filter(|x| x.0 != p) {
            let wheel = lib.part(&o.name);
            for c in placed(&wheel.conns, &o.m).iter().filter(|c| matches!(c.kind, ConnKind::Rim(..))) {
                let seat = seats.iter().position(|s| s.kind.mates(c.kind) && s.pos.distance(c.pos) < 3.0 && s.axis.dot(c.axis).abs() > 0.99);
                if let Some(k) = seat {
                    let radius = t.wheels[k].z;
                    on.push((q, Ring { kind: Kind::Sprocket, teeth: 0.0, at: c.pos, axis: c.axis.normalize_or_zero(), radius, dial: None }, radius));
                }
            }
        }
        out.push(Whole { run: Loop { size: Size::Track, parts: vec![p], at, axis }, on });
    }
    out
}

impl Loop {
    /// How far it goes for each radian that this gear turns about its axis (in the world), if it runs on it: less than
    /// nothing for one that it goes past on the outside.
    pub fn runs_on(&self, r: &Ring) -> Option<f32> {
        let n = self.size.round(r)?;
        let mid = self.at.iter().sum::<Vec3>() / self.at.len() as f32;
        if r.axis.dot(self.axis).abs() < 0.99 || (r.at - mid).dot(self.axis).abs() > 6.0 {
            return None;
        }
        let far = self.size.radius(n);
        let flat = |p: Vec3| (p - r.at) - self.axis * (p - r.at).dot(self.axis);
        let off = |k: usize| (flat(self.at[k]).length() - far).abs();
        let on: Vec<usize> = (0..self.at.len()).filter(|k| off(*k) < 3.5).collect();
        let way: f32 = on.iter().map(|k| self.axis.cross(flat(self.at[*k])).dot(self.way(*k)).signum()).sum();
        ((on.len() >= 2 || on.iter().any(|k| off(*k) < 1.0)) && way != 0.0).then(|| way.signum() * n as f32 * self.size.pitch() / TAU)
    }

    /// The way it goes at a place where two links hang together.
    fn way(&self, k: usize) -> Vec3 {
        let n = self.at.len();
        (self.at[(k + 1) % n] - self.at[(k + n - 1) % n]).normalize_or_zero()
    }

    /// Where that place is when it has gone on by `by` links.
    fn place(&self, k: usize, by: f32) -> Vec3 {
        let n = self.at.len() as i64;
        let (whole, t) = (by.floor(), by - by.floor());
        let p = |d: i64| self.at[(k as i64 + whole as i64 + d).rem_euclid(n) as usize];
        // (as a curve through the places before and after)
        let (a, b, c, d) = (p(-1), p(0), p(1), p(2));
        b + (c - a) * (0.5 * t) + (a * 2.0 - b * 5.0 + c * 4.0 - d) * (0.5 * t * t) + (b * 3.0 - a - c * 3.0 + d) * (0.5 * t * t * t)
    }

    /// Its `k`th link seen along its way: its middle, and how it lies.
    fn lies(&self, k: usize, by: f32) -> Mat4 {
        let (a, b) = (self.place(k, by), self.place(k + 1, by));
        let way = (b - a).normalize_or(Vec3::X);
        let up = self.axis.cross(way).normalize_or(Vec3::Y);
        Mat4::from_cols(way.extend(0.0), up.extend(0.0), way.cross(up).extend(0.0), ((a + b) / 2.0).extend(1.0))
    }

    /// What moves its `k`th link to where it is after the chain has gone `far` (LDU).
    pub fn moved(&self, k: usize, far: f32) -> Mat4 {
        self.lies(k, far / self.size.pitch()) * self.lies(k, 0.0).inverse()
    }

}

/// A gear to lay a chain round, flat: its middle, how many gaps between teeth go round, how many of them a link takes,
/// where the first one is, and how far from the middle the chain lies.
#[derive(Clone, Copy, Debug)]
struct Seat {
    at: Vec2,
    steps: usize,
    each: usize,
    from: f32,
    radius: f32,
}

/// Why no chain fits.
pub const TWO: &str = "Select two or more gears first, or two or more sprockets.";
pub const LEVEL: &str = "These gears don't stand in one line: a chain needs gears on parallel axles, side by side.";
pub const CLOSE: &str = "These gears are too close together for a chain.";

/// There is one already.
pub const TWICE: &str = "There is a chain round these gears already.";
const NO_LINK: &str = "That part is not a link of a chain.";

impl crate::editor::Editor {
    /// Which of these parts of the model a chain can run on.
    pub fn gears_for_chain(&mut self, lines: &[usize]) -> Vec<Instance> {
        let all = |i: &Instance, lib: &mut Library| rings(lib, &i.name).iter().any(|r| Size::of(r).is_some());
        let own: Vec<Instance> = lines.iter().filter_map(|l| self.doc.part(*l)).map(|p| Instance { line: 0, step: 0, m: p.m, color: 0, name: p.name.clone(), glow: None, glue: None }).collect();
        own.into_iter().filter(|i| all(i, &mut self.lib)).collect()
    }

    /// Lays a chain of new links round these gears, one for each side of a tank. Returns the links, which are selected
    /// then.
    pub fn chain_round(&mut self, lines: &[usize], with: Option<&str>) -> Result<Vec<usize>, &'static str> {
        let gears = self.gears_for_chain(lines);
        // Those that stand in one line belong together.
        let mut sides: Vec<Vec<Instance>> = Vec::new();
        for g in gears {
            let r = rings(&mut self.lib, &g.name)[0];
            let (at, axis) = (g.m.transform_point3(r.at), g.m.transform_vector3(r.axis).normalize_or_zero());
            let same = |lib: &mut Library, o: &Instance| rings(lib, &o.name).iter().any(|q| o.m.transform_vector3(q.axis).normalize_or_zero().dot(axis).abs() > 0.99 && (o.m.transform_point3(q.at) - at).dot(axis).abs() < 5.0);
            match sides.iter().position(|s| same(&mut self.lib, &s[0])) {
                Some(k) => sides[k].push(g),
                None => sides.push(vec![g]),
            }
        }
        if sides.is_empty() || sides.len() == 1 && sides[0].len() < 2 {
            return Err(TWO);
        }
        if sides.iter().any(|s| s.len() < 2) {
            return Err(LEVEL);
        }
        let there = loops(&self.instances);
        let mut new: Vec<(String, u32, Vec<Mat4>)> = Vec::new();
        for s in &sides {
            let has = |l: &Loop, lib: &mut Library| s.iter().filter(|g| rings(lib, &g.name).into_iter().any(|r| l.runs_on(&Ring { at: g.m.transform_point3(r.at), axis: g.m.transform_vector3(r.axis).normalize_or_zero(), ..r }).is_some())).count() >= 2;
            if there.iter().any(|l| has(l, &mut self.lib)) {
                return Err(TWICE);
            }
            let (name, at) = laid(&mut self.lib, s, with)?;
            new.push((name, 0, at));
        }
        Ok(self.put_links(vec![], new, None))
    }

    /// Takes the links at the lines `old` out and puts new ones in (the part, its colour, where they go), as one undo
    /// step. Returns the new ones, which are selected then.
    pub fn put_links(&mut self, mut old: Vec<usize>, new: Vec<(String, u32, Vec<Mat4>)>, step: Option<usize>) -> Vec<usize> {
        self.push_undo();
        let step = step.unwrap_or(if self.all_steps && self.mode == crate::Mode::Build { self.step_count() - 1 } else { self.step }.max(self.step));
        old.sort_unstable();
        old.into_iter().rev().for_each(|l| { self.doc.lines.remove(l); });
        let mut links: Vec<usize> = Vec::new();
        for (name, color, places) in new {
            for m in places {
                let sm = self.sm();
                let (idx, n) = self.doc.insert_part(&sm, step, crate::ldraw::PartLine { color, m, name: name.clone(), orig: None, hidden: false, glow: None, glue: None, play: None });
                links.iter_mut().filter(|l| **l >= idx).for_each(|l| *l += n);
                links.push(idx);
            }
        }
        self.selection = links.clone();
        self.changed();
        if !links.is_empty() {
            self.status = format!("{} {}", crate::i18n::t("Links in the chain:"), links.len());
        }
        links
    }
}

/// Lays a chain (of part `with`) round these gears as they stand: where each of its links goes.
pub fn laid(lib: &mut Library, gears: &[Instance], with: Option<&str>) -> Result<(String, Vec<Mat4>), &'static str> {
    let mut found: Vec<(Ring, &Instance)> = Vec::new();
    for i in gears {
        for r in rings(lib, &i.name) {
            found.push((Ring { at: i.m.transform_point3(r.at), axis: i.m.transform_vector3(r.axis).normalize_or_zero(), ..r }, i));
        }
    }
    let all = |s: Size| found.iter().filter(|x| s.round(&x.0).is_some()).count();
    let size = match with.map(link) {
        Some(Some(s)) => s,
        Some(None) => return Err(NO_LINK),
        None if all(Size::Track) >= 2 => Size::Track,
        None => Size::Chain,
    };
    found.retain(|x| size.round(&x.0).is_some());
    if found.len() < 2 {
        return Err(TWO);
    }
    let axis = found[0].0.axis;
    let first = found[0].0.at;
    // (a part with two gears: the one in line with the others)
    found.retain(|x| x.0.axis.dot(axis).abs() > 0.99 && (x.0.at - first).dot(axis).abs() < 5.0);
    let on: Vec<&Instance> = found.iter().map(|x| x.1).collect();
    if !gears.iter().filter(|g| rings(lib, &g.name).iter().any(|r| size.round(r).is_some())).all(|g| on.iter().any(|o| std::ptr::eq(*o, g))) {
        return Err(LEVEL);
    }
    // (where two gears mesh, nothing goes in between)
    let apart = |a: &Ring, b: &Ring| a.at.distance(b.at) > size.radius(size.round(a).unwrap()) + size.radius(size.round(b).unwrap()) + 4.0;
    if (0..found.len()).any(|a| (0..a).any(|b| !apart(&found[a].0, &found[b].0))) {
        return Err(CLOSE);
    }
    let (u, v) = axis.any_orthonormal_pair();
    let v = if u.cross(v).dot(axis) < 0.0 { -v } else { v };
    let flat = |p: Vec3| Vec2::new((p - first).dot(u), (p - first).dot(v));
    let seats: Vec<Seat> = (found.iter())
        .map(|(r, i)| {
            let n = size.round(r).unwrap();
            let each = if size == Size::Chain { 2 } else { 1 };
            // Where its teeth are: the links hang together between them.
            let (mut cos, mut sin) = (0.0, 0.0);
            for p in lib.part(&i.name).tris.iter().flat_map(|t| t.0) {
                let d = i.m.transform_point3(p) - r.at;
                let (x, y) = (d.dot(u), d.dot(v));
                if d.dot(axis).abs() < 11.0 && (r.radius + 1.2..r.radius + 6.0).contains(&x.hypot(y)) {
                    let a = y.atan2(x) * (n * each) as f32;
                    (cos, sin) = (cos + a.cos(), sin + a.sin());
                }
            }
            let steps = n * each;
            Seat { at: flat(r.at), steps, each, from: (sin.atan2(cos) + TAU / 2.0) / steps as f32, radius: size.radius(n) }
        })
        .collect();
    let down = Vec2::new(Vec3::Y.dot(u), Vec3::Y.dot(v));
    let at = path(&seats, size, down).ok_or(CLOSE)?;
    let world = |p: Vec2| first + u * p.x + v * p.y;
    let put = |k: usize| {
        let (a, b) = (world(at[k]), world(at[(k + 1) % at.len()]));
        let way = (b - a).normalize();
        let along = if size == Size::Chain { way } else { -way };
        let inner = axis.cross(way).normalize();
        Mat4::from_cols(inner.cross(along).extend(0.0), inner.extend(0.0), along.extend(0.0), a.extend(1.0))
    };
    Ok((with.map_or(size.links()[0].to_string() + ".dat", |w| w.to_string()), (0..at.len()).map(put).collect()))
}

/// Which gears an outline round all of them touches, one after the other.
fn outline(seats: &[Seat]) -> Vec<usize> {
    const FINE: usize = 360;
    let mut points: Vec<(Vec2, usize)> = Vec::new();
    for (n, s) in seats.iter().enumerate() {
        points.extend((0..FINE).map(|k| (s.at + Vec2::from_angle(k as f32 * TAU / FINE as f32) * s.radius, n)));
    }
    points.sort_by(|a, b| a.0.x.total_cmp(&b.0.x).then(a.0.y.total_cmp(&b.0.y)));
    let half = |it: &mut dyn Iterator<Item = (Vec2, usize)>| {
        let mut h: Vec<(Vec2, usize)> = Vec::new();
        for p in it {
            while h.len() >= 2 && (h[h.len() - 1].0 - h[h.len() - 2].0).perp_dot(p.0 - h[h.len() - 1].0) <= 0.0 {
                h.pop();
            }
            h.push(p);
        }
        h.pop();
        h
    };
    let mut hull = half(&mut points.iter().copied());
    hull.extend(half(&mut points.iter().rev().copied()));
    let mut out: Vec<usize> = hull.into_iter().map(|p| p.1).collect();
    out.dedup();
    while out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

/// How much play there is where two links hang together: so much longer or shorter each may count (LDU).
const PLAY: f32 = 0.3;

/// A stretch of the way that a chain takes: how many links long it is, and what it is.
enum Way {
    /// Round a gear, from an angle on.
    Round { seat: Seat, from: f32, turn: f32 },
    /// Between two gears, as a bow to `side` that is `long` in all.
    Free { from: Vec2, to: Vec2, long: f32, side: Vec2 },
}

impl Way {
    fn links(&self, pitch: f32) -> f32 {
        match self {
            Way::Round { seat, turn, .. } => turn / (TAU * seat.each as f32 / seat.steps as f32),
            Way::Free { long, .. } => long / pitch,
        }
    }

    /// The place `t` (0 to 1) of it.
    fn at(&self, t: f32) -> Vec2 {
        match *self {
            Way::Round { seat, from, turn } => seat.at + Vec2::from_angle(from + turn * t) * seat.radius,
            Way::Free { from, to, long, side } => {
                let far = from.distance(to);
                if long <= far * 1.0001 {
                    return from.lerp(to, t);
                }
                // As a part of a circle: half the angle that it goes round.
                let (mut low, mut high) = (1e-3, TAU / 2.0);
                for _ in 0..40 {
                    let a = (low + high) / 2.0;
                    if a.sin() / a > far / long { low = a } else { high = a }
                }
                let (way, r) = ((to - from) / far, long / 2.0 / low);
                let a = low * (2.0 * t - 1.0);
                (from + to) / 2.0 + way * r * a.sin() + side * r * (a.cos() - low.cos())
            }
        }
    }
}

/// Where the links hang together, all the way round. `down`: which way the chain sags.
fn path(seats: &[Seat], size: Size, down: Vec2) -> Option<Vec<Vec2>> {
    let on = outline(seats);
    if on.len() < 2 {
        return None;
    }
    let pitch = size.pitch();
    // Which way is out where it goes straight from one gear to the next.
    let out: Vec<f32> = (0..on.len())
        .map(|k| {
            let (a, b) = (&seats[on[k]], &seats[on[(k + 1) % on.len()]]);
            let d = b.at - a.at;
            d.y.atan2(d.x) - ((a.radius - b.radius) / d.length()).clamp(-1.0, 1.0).acos()
        })
        .collect();
    let mut ways: Vec<Way> = Vec::new();
    for k in 0..on.len() {
        let (a, b, came) = (seats[on[k]], seats[on[(k + 1) % on.len()]], out[(k + on.len() - 1) % on.len()]);
        ways.push(Way::Round { seat: a, from: came, turn: (out[k] - came + 0.01).rem_euclid(TAU) - 0.01 });
        let n = Vec2::from_angle(out[k]);
        let (from, to) = (a.at + n * a.radius, b.at + n * b.radius);
        // Hanging it goes down; a track lies on the ground.
        ways.push(Way::Free { from, to, long: from.distance(to), side: if size == Size::Chain && n.dot(down) > 0.3 { n } else { -n } });
    }
    let links: f32 = ways.iter().map(|w| w.links(pitch)).sum();
    // As many as fit with the play that they have; if there is one too many it hangs down where it goes farthest.
    let play = PLAY / pitch;
    let count = if (links.round() - links).abs() <= links * play { links.round() } else { links.ceil() };
    let over = (count * (1.0 - play) - links).max(0.0) * pitch;
    if over > 0.0 {
        let much = |w: &Way| if let Way::Free { from, to, .. } = w { from.distance(*to) - (*from + *to).dot(down) * if size == Size::Track { 10.0 } else { 0.01 } } else { f32::MIN };
        let k = (0..ways.len()).max_by(|a, b| much(&ways[*a]).total_cmp(&much(&ways[*b]))).unwrap();
        if let Way::Free { long, .. } = &mut ways[k] {
            *long += over;
        }
    }
    let count = count as usize;
    let lengths: Vec<f32> = ways.iter().map(|w| w.links(pitch)).collect();
    let step = lengths.iter().sum::<f32>() / count as f32;
    // Each place with the way that it is on.
    let places = |begin: f32| {
        (0..count).map(|k| (k as f32 + begin) * step).map(|mut u| {
            let n = (0..ways.len() - 1).find(|n| { let on = u <= lengths[*n]; if !on { u -= lengths[*n] } on }).unwrap_or(ways.len() - 1);
            (n, ways[n].at((u / lengths[n]).min(1.0)))
        }).collect::<Vec<_>>()
    };
    // It begins where the teeth of its gears come as near as they can to the middle of its links.
    let off = |begin: f32| {
        let one = |(n, p): (usize, Vec2)| match ways[n] {
            Way::Round { seat, .. } => {
                let d = p - seat.at;
                let x = (d.y.atan2(d.x) - seat.from) / TAU * seat.steps as f32;
                ((x - x.round()) * seat.radius / seat.steps as f32).powi(2)
            }
            _ => 0.0,
        };
        places(begin).into_iter().map(one).sum::<f32>()
    };
    const TRIES: usize = 60;
    let begin = (0..TRIES).map(|k| k as f32 / TRIES as f32).min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap();
    (count >= 4).then(|| places(begin).into_iter().map(|p| p.1).collect())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::motion::tests::{at, lib};

    /// A gear drawn as its teeth only: `n` of them, the first at `from` degrees.
    fn teeth(n: usize, from: f32) -> String {
        let r = 1.25 * n as f32 + 2.4;
        (0..n)
            .map(|k| {
                let a = (from + k as f32 * 360.0 / n as f32).to_radians();
                let p = |d: f32| format!("{} {}", (a + d).cos() * r, (a + d).sin() * r);
                format!("3 16 {} -8 {} -8 {} 8\n", p(-0.01), p(0.01), p(0.0))
            })
            .collect()
    }

    pub fn parts() -> Library {
        let gear = |n: usize, from: f32| format!("Technic Gear {n} Tooth\n{}0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20", teeth(n, from));
        let block = |a: [i32; 3], b: [i32; 3]| crate::motion::tests::solid(a, b);
        lib(&[
            ("gear8", &gear(8, 0.0)),
            ("gear24", &gear(24, 7.5)),
            ("gear40", &gear(40, 0.0)),
            ("3711", &format!("Technic Chain Link\n{}", block([-9, -5, -5], [9, 5, 21]))),
            ("88323", &format!("Technic Chain Tread\n{}", block([-48, -14, -36], [48, 7, 6]))),
        ])
    }

    /// A box about `at` that lies along `a` (radians), as it is seen from the front.
    fn brick(at: Vec2, a: f32, half: Vec2, wide: f32) -> String {
        let p = |x: f32, y: f32, z: f32| {
            let q = at + Vec2::from_angle(a).rotate(half * Vec2::new(x, y));
            format!("{} {} {}", q.x, q.y, z * wide)
        };
        let side = |a: (f32, f32), b: (f32, f32)| format!("4 16 {} {} {} {}\n", p(a.0, a.1, -1.0), p(b.0, b.1, -1.0), p(b.0, b.1, 1.0), p(a.0, a.1, 1.0));
        let c = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        let ends: String = [-1.0, 1.0].map(|z| format!("4 16 {}\n", c.map(|c| p(c.0, c.1, z)).join(" "))).concat();
        (0..4).map(|k| side(c[k], c[(k + 1) % 4])).collect::<String>() + &ends
    }

    /// The wheel and the rubber tread of `engine::TESTED`.
    pub fn rubber() -> [(&'static str, String); 2] {
        let round = |k: usize| Vec2::from_angle(k as f32 / 48.0 * TAU) * 38.0;
        let rim: String = (0..48).map(|k| (round(k), round(k + 1))).map(|(a, b)| format!("4 16 {} {} -25 {} {} -25 {} {} 25 {} {} 25\n3 16 0 0 -25 {} {} -25 {} {} -25\n3 16 0 0 25 {} {} 25 {} {} 25\n", a.x, a.y, b.x, b.y, b.x, b.y, a.x, a.y, a.x, a.y, b.x, b.y, a.x, a.y, b.x, b.y)).collect();
        let t = crate::motion::engine::Loop::read_tread("38 50  28 0 9 -25 25  -80 0 38.2  80 0 38.2").unwrap();
        let at = t.places();
        let ridges: String = (0..28).map(|k| (at[k].truncate(), at[(k + 1) % 28].truncate())).map(|(a, b)| brick((a + b) / 2.0, (b - a).to_angle(), Vec2::new(9.0, 6.0), 25.0)).collect();
        [("rim", format!("Wheel Rim 20 x 30 Test\n{rim}0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20")), ("tread", format!("Test Tread\n{ridges}"))]
    }

    fn chain(lib: &mut Library, gears: &[Instance]) -> Vec<Instance> {
        let (name, at) = laid(lib, gears, None).unwrap();
        at.into_iter().map(|m| Instance { m, name: name.clone(), ..gears[0].clone() }).collect()
    }

    /// The links hang in each other all the way round, lie between the teeth, and don't hang down much.
    #[test]
    fn a_chain_is_laid_round_gears() {
        let mut l = parts();
        for (gears, least) in [
            (vec![at("gear24", 0.0, 0.0, 0.0, 0.0), at("gear24", 160.0, 0.0, 0.0, 0.0)], 32),
            (vec![at("gear8", 0.0, 0.0, 0.0, 0.0), at("gear40", 200.0, 0.0, 0.0, 0.0)], 37),
            (vec![at("gear24", 0.0, 0.0, 0.0, 0.0), at("gear40", 140.0, 60.0, 0.0, 0.0), at("gear8", 40.0, 160.0, 0.0, 0.0)], 41),
            // (one above the other)
            (vec![at("gear8", 0.0, 0.0, 0.0, 0.0), at("gear8", 0.0, -100.0, 0.0, 0.0)], 15),
        ] {
            let links = chain(&mut l, &gears);
            let found = loops(&links);
            assert_eq!((found.len(), found[0].parts.len()), (1, links.len()), "one chain, closed");
            assert!((least..least + 3).contains(&links.len()), "{} links", links.len());
            for (k, p) in found[0].at.iter().enumerate() {
                let far = p.distance(found[0].at[(k + 1) % links.len()]);
                assert!((far - 16.0).abs() < 0.8, "link {k} is {far} long");
            }
            for g in &gears {
                let r = Ring { at: g.m.w_axis.truncate(), ..rings(&mut l, &g.name)[0] };
                let per = found[0].runs_on(&r).unwrap();
                assert!((per.abs() - r.teeth * 8.0 / TAU).abs() < 0.01, "{per}");
                // Where a link's end lies on it is a gap between two teeth.
                let teeth: Vec<Vec3> = l.part(&g.name).tris.iter().map(|t| g.m.transform_point3(t.0[2])).collect();
                let far = Size::Chain.radius(r.teeth as usize / 2);
                let on = || found[0].at.iter().filter(|p| (p.distance(r.at) - far).abs() < 0.05);
                assert!(on().count() >= 1);
                for p in on() {
                    let gap = teeth.iter().map(|t| (*t - *p).truncate().length()).fold(f32::MAX, f32::min);
                    assert!(gap > r.radius * 0.45 * TAU / r.teeth / 2.0, "a tooth is {gap} from where two links hang together");
                }
            }
        }
        let far = [at("gear24", 0.0, 0.0, 0.0, 0.0), at("gear24", 160.0, 0.0, 40.0, 0.0)];
        assert_eq!(laid(&mut l, &far, None).unwrap_err(), LEVEL);
        assert_eq!(laid(&mut l, &far[..1], None).unwrap_err(), TWO);
        let meshed = [at("gear24", 0.0, 0.0, 0.0, 0.0), at("gear8", 40.0, 0.0, 0.0, 0.0)];
        assert_eq!(laid(&mut l, &meshed, None).unwrap_err(), CLOSE);
    }

    /// Gone on by one link, each is where the next one was; and between that they still hang in each other.
    #[test]
    fn a_chain_goes_round_as_it_was_laid() {
        let mut l = parts();
        let links = chain(&mut l, &[at("gear8", 0.0, 0.0, 0.0, 0.0), at("gear24", 120.0, 30.0, 0.0, 0.0)]);
        let c = &loops(&links)[0];
        let n = links.len();
        let ends = |k: usize, far: f32| Size::Chain.ends().map(|p| (c.moved(k, far) * links[c.parts[k]].m).transform_point3(p));
        for k in 0..n {
            assert!(ends(k, 0.0)[0].distance(c.at[k]) < 0.01);
            for whole in [1i32, 5, -3] {
                let to = (k as i32 + whole).rem_euclid(n as i32) as usize;
                assert!(ends(k, 16.0 * whole as f32)[0].distance(c.at[to]) < 0.2);
            }
            for part in [4.0, 8.0, 13.0] {
                let gap = ends(k, part)[1].distance(ends((k + 1) % n, part)[0]);
                assert!(gap < 1.8, "link {k} at {part}: {gap} apart");
            }
        }
    }

    /// The real links hang in each other without Stud.io too, where the next one is a pitch on.
    #[test]
    fn links_snap_to_each_other() {
        for n in ["3711", "14696", "3873", "3249"] {
            let conns: Vec<_> = crate::shapes::of_part(n, Mat4::IDENTITY).collect();
            let kind = |k: usize| conns.iter().find(|c| c.pos.distance(Size::Chain.ends()[k]) < 0.1).unwrap_or_else(|| panic!("{n} has nothing at its end {k}")).kind;
            assert!(kind(0).mates(kind(1)) && link(n) == Some(Size::Chain), "{n}");
        }
        for (n, studs) in [("24375", 1), ("14149", 2)] {
            assert_eq!(crate::shapes::of_part(n, Mat4::IDENTITY).filter(|c| c.kind == crate::ldraw::ConnKind::Stud && c.axis.y > 0.9).count(), studs, "{n}");
        }
    }

    /// A rubber tread takes its wheels as a tyre does, however it is turned over, and goes round them ridge by ridge.
    #[test]
    fn a_rubber_tread_goes_round_its_wheels() {
        let own = rubber();
        let mut l = lib(&own.each_ref().map(|x| (x.0, x.1.as_str())));
        let parts = [at("tread", 0.0, 0.0, 0.0, 0.0), at("rim", -80.0, 0.0, 0.0, 0.0), at("rim", 80.0, 0.0, 0.0, 30.0), at("rim", 0.0, 90.0, 0.0, 0.0)];
        let found = treads(&mut l, &parts);
        assert_eq!((found.len(), found[0].on.iter().map(|w| w.0).collect::<Vec<_>>()), (1, vec![1, 2]));
        assert_eq!(joined(&mut l, &parts), [(1, 0), (2, 0)]);
        let c = crate::ldraw::connectivity(&mut l, &parts).1;
        assert!(c.pinned.contains(&(0, 1)) && c.pinned.contains(&(0, 2)) && !c.pinned.contains(&(0, 3)), "{:?}", c.pinned);
        // Each of its pieces is one ridge, and goes to where the next one was.
        let moves = l.own_moves("tread.dat").unwrap();
        let ridge = |l: &mut Library, k: usize| l.part(&format!("{}{k}/tread.dat", crate::ldraw::OWN_PIECE));
        // (`lib` gives each part a face in its middle)
        assert_eq!(ridge(&mut l, 0).tris.len(), 1);
        for k in 1..=28 {
            assert_eq!(ridge(&mut l, k).tris.len(), 12, "piece {k}");
            let (a, b) = (ridge(&mut l, k).body().center(), ridge(&mut l, k % 28 + 1).body().center());
            let gone = |far: f64| moves.now(&[0.0, 0.0, far, 0.0, 0.0, 0.0])[k];
            assert!(gone(0.0).transform_point3(a).distance(a) < 0.01);
            assert!(gone(19.9).transform_point3(a).distance(b) < 1.5, "piece {k}: {} {b}", gone(19.9).transform_point3(a));
            assert!(gone(-0.1).transform_point3(a).distance(b) < 1.5, "piece {k}, the other way");
        }
    }

    /// Every tread in the list is read, with its wheels as far apart as its ridges say.
    #[test]
    fn the_real_rubber_treads_are_known() {
        let all: Vec<_> = crate::ldraw::part_extras().iter().filter(|x| x.0 != "Test Tread").filter_map(|(n, x)| Some((n, x.moves.loops.iter().find(|l| l.rims.is_some())?))).collect();
        assert_eq!(all.len(), 16);
        for (n, t) in all {
            let at = t.places();
            for (k, p) in at.iter().enumerate() {
                let far = p.distance(at[(k + 1) % at.len()]);
                assert!((far - 20.0).abs() < 1.2, "{n}: ridge {k} is {far} long");
            }
            assert!(t.rims.is_some_and(|r| r[0] < t.wheels[0].z + 1.0 && t.wheels.len() >= 2), "{n}");
        }
    }

    /// Laid by hand, with small gaps and one larger one where it closes, it is still one chain, and runs on both gears.
    #[test]
    fn a_chain_may_be_a_little_off() {
        let mut l = parts();
        let gears = [at("gear24", 0.0, 0.0, 0.0, 0.0), at("gear24", 160.0, 0.0, 0.0, 0.0)];
        let mut links = chain(&mut l, &gears);
        for (k, i) in links.iter_mut().enumerate() {
            let off = Vec3::new([0.0, 1.5, -1.0][k % 3], [1.0, -1.5][k % 2], 0.5) * if k == 9 { 2.2 } else { 1.0 };
            i.m = Mat4::from_translation(off) * i.m;
        }
        let found = loops(&links);
        assert_eq!((found.len(), found[0].parts.len()), (1, links.len()));
        for g in &gears {
            let r = Ring { at: g.m.w_axis.truncate(), ..rings(&mut l, &g.name)[0] };
            assert!(found[0].runs_on(&r).is_some());
        }
    }

    /// One that isn't closed doesn't go round.
    #[test]
    fn an_open_chain_is_none() {
        let mut l = parts();
        let mut links = chain(&mut l, &[at("gear24", 0.0, 0.0, 0.0, 0.0), at("gear24", 160.0, 0.0, 0.0, 0.0)]);
        links.remove(7);
        assert!(loops(&links).is_empty());
    }
}
