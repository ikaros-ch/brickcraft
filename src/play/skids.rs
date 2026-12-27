//! The marks that tyres leave where they spin, lock or slide: dark on a road and on the floor, brown on grass, and dug
//! into what is loose. They stay until the ground is another one; rewind takes them away again.

use crate::motion::drive::Skid;
use crate::motion::things::Turf;
use crate::render::{Marks, Mesh, Vertex};
use glam::{DVec2, DVec3, Vec3, Vec3Swizzles};
use std::collections::VecDeque;

/// So many are sent to the graphics card at a time, and so many times that many are kept.
const LOT: usize = 200;
const LOTS: usize = 60;
/// How fast a tyre has to slide to leave any (metres a second), and how much faster for the darkest.
const FROM: f64 = 0.06;
const MORE: f64 = 0.45;
/// How dark one place gets at most.
const DARKEST: f64 = 0.94;

/// What is left of the light on nothing, grass, a road, loose ground, what is wet and ice (see `things::GRIPS`).
const LEFT: [[f32; 3]; 6] = [[0.17, 0.17, 0.18], [0.52, 0.38, 0.27], [0.17, 0.17, 0.18], [0.60, 0.54, 0.48], [0.45, 0.38, 0.32], [0.70, 0.79, 0.88]];

/// One piece of a mark: its two ends (what is at the left of the way first), how dark it is there, and how far along the
/// mark they are.
#[derive(Clone, Copy, Debug)]
pub struct Strip {
    pub ends: [[DVec3; 2]; 2],
    pub dark: [f64; 2],
    along: [f64; 2],
    on: u8,
    /// When it was made (seconds driven).
    when: f64,
}

/// How high each stud of a ground of plates is.
pub struct Steps<'a> {
    pub turf: &'a Turf,
    pub low: DVec2,
    pub wide: usize,
    pub high: &'a [u16],
}

impl Steps<'_> {
    fn into(&self, p: DVec3) -> DVec2 {
        let d = self.turf.turn * (p - self.turf.at);
        d.xz() / 20.0 - self.low
    }

    fn back(&self, q: DVec2, high: f64) -> DVec3 {
        let d = (q + self.low) * 20.0;
        let p = self.turf.turn.inverse() * DVec3::new(d.x, 0.0, d.y) + self.turf.at;
        DVec3::new(p.x, -high, p.z)
    }

    fn at(&self, x: i64, y: i64) -> f64 {
        if x < 0 || y < 0 || x >= self.wide as i64 { 0.0 } else { self.high.get(y as usize * self.wide + x as usize).map_or(0.0, |h| *h as f64 * 8.0) }
    }
}

/// Where a wheel left its mark last.
#[derive(Clone, Copy)]
struct Last {
    at: DVec3,
    way: DVec3,
    edge: Option<[DVec3; 2]>,
    dark: f64,
    along: f64,
    /// Which one it was: of which lot, and which of its strips.
    strip: (u64, usize),
}

#[derive(Default)]
pub struct Skids {
    lots: VecDeque<(Marks, Vec<(Strip, usize)>)>,
    count: u64,
    last: Vec<Option<Last>>,
}

/// A corner of a piece: where it is (in cells), and where in the mark: across, along, and how dark.
type Corner = (DVec2, [f64; 3]);

/// The part of a flat piece on one side of a line: where `far` isn't less than 0.
fn cut(all: &[Corner], far: impl Fn(DVec2) -> f64) -> Vec<Corner> {
    let mut out = Vec::with_capacity(all.len() + 1);
    for (k, a) in all.iter().enumerate() {
        let b = &all[(k + 1) % all.len()];
        let (fa, fb) = (far(a.0), far(b.0));
        if fa >= 0.0 {
            out.push(*a);
        }
        if (fa < 0.0) != (fb < 0.0) {
            let t = fa / (fa - fb);
            out.push((a.0.lerp(b.0, t), [0, 1, 2].map(|i| a.1[i] + (b.1[i] - a.1[i]) * t)));
        }
    }
    out
}

/// A flat piece cell by cell.
fn by_cell(all: &[Corner], mut each: impl FnMut(i64, i64, Vec<Corner>)) {
    let (low, high) = all.iter().fold((DVec2::MAX, DVec2::MIN), |(a, b), c| (a.min(c.0), b.max(c.0)));
    for x in low.x.floor() as i64..=(high.x.ceil() as i64 - 1).min(low.x as i64 + 400) {
        let (x0, x1) = (x as f64, x as f64 + 1.0);
        let row = cut(&cut(all, |p| p.x - x0), |p| x1 - p.x);
        if row.len() < 3 {
            continue;
        }
        for y in low.y.floor() as i64..=(high.y.ceil() as i64 - 1).min(low.y as i64 + 400) {
            let (y0, y1) = (y as f64, y as f64 + 1.0);
            let one = cut(&cut(&row, |p| p.y - y0), |p| y1 - p.y);
            if one.len() > 2 {
                each(x, y, one);
            }
        }
    }
}

impl Strip {
    /// Its corners with this frame, in order round it: a part of it across (-1 to 1).
    fn corners(&self, [from, to]: [f64; 2], into: impl Fn(DVec3) -> DVec2) -> [Corner; 4] {
        let one = |end: usize, x: f64| {
            let [a, b] = self.ends[end];
            (into(a.lerp(b, (x + 1.0) / 2.0)), [x, self.along[end], self.dark[end]])
        };
        [one(0, from), one(0, to), one(1, to), one(1, from)]
    }

    /// Its faces for the quick view.
    fn faces(&self, steps: Option<&Steps>) -> Vec<Vertex> {
        let left = LEFT[(self.on as usize).min(5)];
        let v = |p: DVec3, w: [f64; 3]| Vertex { pos: p.as_vec3().to_array(), nrm: w.map(|x| x as f32), col: [left[0], left[1], left[2], 1.0] };
        let mut out = Vec::new();
        match steps {
            None => {
                let c = self.corners([-1.0, 1.0], |p| p.xz()).map(|(p, w)| v(DVec3::new(p.x, 0.0, p.y), w));
                out.extend([c[0], c[1], c[2], c[0], c[2], c[3]]);
            }
            Some(s) => by_cell(&self.corners([-1.0, 1.0], |p| s.into(p)), |x, y, all| {
                let high = s.at(x, y);
                let c: Vec<Vertex> = all.into_iter().map(|(p, w)| v(s.back(p, high), w)).collect();
                (2..c.len()).for_each(|k| out.extend([c[0], c[k - 1], c[k]]));
            }),
        }
        out
    }
}

impl Skids {
    /// The wheels as they slide now, `dt` seconds after the last time, `when` on the clock that rewind goes by.
    pub fn slide(&mut self, all: &[Option<Skid>], dt: f64, when: f64, steps: Option<&Steps>) {
        self.last.resize(all.len(), None);
        for (n, s) in all.iter().enumerate() {
            let dark = s.as_ref().map_or(0.0, |s| ((s.slides - FROM) / MORE).clamp(0.0, 1.0));
            let Some(s) = s.as_ref().filter(|_| dark > 0.0) else {
                self.last[n] = None;
                continue;
            };
            // (what carries much is pressed on harder)
            let dark = (0.38 + 0.5 * dark) * (0.55 + 1.4 * s.share).min(1.0);
            let across = |way: DVec3| {
                let side = way.cross(DVec3::Y);
                let wide = s.half * s.axis.dot(side).abs() + s.long / 2.0 * s.way.dot(side).abs();
                side * wide
            };
            let last = self.last[n].filter(|l| l.at.distance(s.at) < 500.0);
            let Some(l) = last else {
                // The place where the tyre stands on the ground.
                let (side, half) = (s.way.cross(DVec3::Y) * s.half, s.way * s.long / 2.0);
                let ends = [s.at - half, s.at + half].map(|p| [p - side, p + side]);
                let strip = self.add(Strip { ends, dark: [dark * 0.5, dark], along: [0.0, s.long], on: s.on, when }, steps);
                self.last[n] = Some(Last { at: s.at, way: s.way, edge: None, dark, along: s.long, strip });
                continue;
            };
            let gone = DVec3::new(s.at.x - l.at.x, 0.0, s.at.z - l.at.z);
            let far = gone.length();
            if far < s.long * 0.45 {
                // It spins on the spot: that gets darker and darker.
                if l.edge.is_none() {
                    self.darker(l.strip, dt * dark * 1.6, steps);
                }
                continue;
            }
            let way = gone / far;
            let side = across(way);
            let from = l.edge.filter(|_| way.dot(l.way) > 0.5).unwrap_or([l.at - side, l.at + side]);
            let to = [s.at - side, s.at + side];
            let strip = self.add(Strip { ends: [from, to], dark: [l.dark, dark], along: [l.along, l.along + far], on: s.on, when }, steps);
            self.last[n] = Some(Last { at: s.at, way, edge: Some(to), dark, along: l.along + far, strip });
        }
    }

    fn add(&mut self, s: Strip, steps: Option<&Steps>) -> (u64, usize) {
        if self.lots.back().is_none_or(|l| l.1.len() >= LOT) {
            self.count += 1;
            self.lots.push_back((Marks { id: self.count, version: 0, corners: Vec::new() }, Vec::new()));
            if self.lots.len() > LOTS {
                self.lots.pop_front();
            }
        }
        let (lot, own) = self.lots.back_mut().unwrap();
        lot.corners.extend(s.faces(steps));
        lot.version += 1;
        own.push((s, lot.corners.len()));
        (lot.id, own.len() - 1)
    }

    /// One of them gets darker.
    fn darker(&mut self, (id, n): (u64, usize), by: f64, steps: Option<&Steps>) {
        let Some((lot, own)) = self.lots.iter_mut().find(|l| l.0.id == id).filter(|l| n < l.1.len()) else { return };
        let from = n.checked_sub(1).map_or(0, |k| own[k].1);
        let (s, end) = &mut own[n];
        if s.dark[1] < DARKEST {
            s.dark = s.dark.map(|d| (d + by).min(DARKEST));
            lot.corners.splice(from..*end, s.faces(steps));
            lot.version += 1;
        }
    }

    /// Those made after that moment were never made.
    pub fn back(&mut self, when: f64) {
        self.last.clear();
        while let Some((lot, own)) = self.lots.back_mut() {
            let keep = own.partition_point(|s| s.0.when <= when);
            if keep < own.len() {
                own.truncate(keep);
                lot.corners.truncate(own.last().map_or(0, |s| s.1));
                lot.version += 1;
            }
            if keep > 0 {
                break;
            }
            self.lots.pop_back();
        }
    }

    /// The clock begins anew: these stay whatever it says.
    pub fn stay(&mut self) {
        self.last.clear();
        self.lots.iter_mut().flat_map(|l| &mut l.1).for_each(|s| s.0.when = f64::MIN);
    }

    pub fn clear(&mut self) {
        (self.lots, self.last) = Default::default();
    }

    /// Marks of the second of two players: other ones than those of the first.
    pub fn second() -> Skids {
        Skids { count: 1 << 32, ..Skids::default() }
    }

    pub fn lots(&self) -> impl Iterator<Item = &Marks> {
        self.lots.iter().map(|l| &l.0)
    }

    pub fn strips(&self) -> impl Iterator<Item = &Strip> {
        self.lots.iter().flat_map(|l| l.1.iter().map(|s| &s.0))
    }

    /// Changes whenever they do.
    pub fn stamp(&self) -> (u64, u32, usize) {
        (self.count, self.lots.back().map_or(0, |l| l.0.version), self.lots.len())
    }

    /// How long they are altogether (LDU).
    pub fn long(&self) -> f64 {
        self.strips().map(|s| s.along[1] - s.along[0]).sum()
    }

    /// For the photo-real picture, seen from `base`, those up to `most` of it away: `ground` tells the colour of a cell (on
    /// the plain floor there is none: that is `floor`, with a hole in the middle of every stud).
    pub fn seen(&self, base: DVec3, most: f64, steps: Option<&Steps>, floor: [u8; 3], ground: impl Fn(DVec3) -> Option<[u8; 3]>) -> Mesh {
        let mut out = Mesh::default();
        for s in self.strips().filter(|s| s.ends[0][0].distance(base) < most) {
            let left = LEFT[(s.on as usize).min(5)];
            // (darkest where the edges of the tread are)
            for (part, much) in [([-0.94, -0.45], 1.0), ([-0.45, 0.45], 0.8), ([0.45, 0.94], 1.0)] {
                let into = |p: DVec3| steps.map_or(p.xz() / 20.0, |s| s.into(p));
                by_cell(&s.corners(part, into), |x, y, all| {
                    let mid = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
                    let place = |q: DVec2| steps.map_or(DVec3::new(q.x * 20.0, 0.0, q.y * 20.0), |s| s.back(q, s.at(x, y)));
                    let own = ground(place(mid));
                    let dark = all.iter().map(|c| c.1[2]).sum::<f64>() / all.len() as f64 * much;
                    let c = own.unwrap_or(floor);
                    let c = [0, 1, 2].map(|k| c[k] as f32 / 255.0 * (1.0 + (left[k] - 1.0) * dark as f32));
                    let mut lay = |all: &[Corner]| {
                        let p: Vec<Vec3> = all.iter().map(|c| (place(c.0) - base).as_vec3() - Vec3::Y * 0.25).collect();
                        for k in 2..p.len() {
                            out.opaque.extend([p[0], p[k - 1], p[k]].map(|p| Vertex { pos: p.to_array(), nrm: [0.0, -1.0, 0.0], col: [c[0], c[1], c[2], 1.0] }));
                        }
                    };
                    if own.is_some() {
                        return lay(&all);
                    }
                    // Round the hole.
                    for k in 0..12 {
                        let to = |k: usize| DVec2::from_angle(k as f64 * std::f64::consts::TAU / 12.0);
                        let (a, b) = (to(k), to(k + 1));
                        let wedge = cut(&cut(&all, |p| a.perp_dot(p - mid)), |p| (p - mid).perp_dot(b));
                        let rim = cut(&wedge, |p| (p - mid).dot((a + b).normalize()) - 0.305);
                        if rim.len() > 2 {
                            lay(&rim);
                        }
                    }
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::floor::Do;
    use crate::play::tests::playing;
    use crate::play::Wish;

    fn skid(x: f64, slides: f64) -> Option<Skid> {
        Some(Skid { at: DVec3::new(x, 0.0, 0.0), way: DVec3::X, axis: DVec3::Z, half: 20.0, long: 16.0, slides, share: 0.25, on: 2 })
    }

    fn area(m: &[Vertex]) -> f64 {
        m.chunks_exact(3).map(|t| { let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(t[k].pos)); (b - a).cross(c - a).length() as f64 / 2.0 }).sum()
    }

    #[test]
    fn a_wheel_that_slides_leaves_one_mark_as_wide_as_it_is() {
        let mut s = Skids::default();
        (0..=30).for_each(|k| s.slide(&[skid(k as f64 * 10.0, 0.5)], 1.0 / 60.0, k as f64 / 60.0, None));
        let all: Vec<Vertex> = s.lots().flat_map(|l| l.corners.clone()).collect();
        // 300 long and half a patch before that; the first patch lies half on the rest.
        assert!((area(&all) - 40.0 * (300.0 + 16.0)).abs() < 400.0, "{}", area(&all));
        // Back in time some of it goes, and what rolls leaves nothing.
        s.back(0.25);
        let left = s.lots().flat_map(|l| &l.corners).map(|v| v.pos[0]).fold(f32::MIN, f32::max);
        assert!((140.0..=160.0).contains(&left), "{left}");
        let n = s.strips().count();
        s.slide(&[skid(400.0, 0.02)], 1.0 / 60.0, 9.0, None);
        s.slide(&[None], 1.0 / 60.0, 9.0, None);
        assert_eq!(s.strips().count(), n);
        s.stay();
        s.back(0.0);
        assert_eq!(s.strips().count(), n);
    }

    #[test]
    fn on_the_spot_it_gets_darker_and_no_more_of_it() {
        let mut s = Skids::default();
        s.slide(&[skid(0.0, 0.3)], 1.0 / 60.0, 0.0, None);
        let first = s.strips().next().unwrap().dark[1];
        (0..200).for_each(|k| s.slide(&[skid(0.0, 0.3)], 1.0 / 60.0, k as f64 / 60.0, None));
        assert!(s.strips().count() == 1 && s.strips().next().unwrap().dark[1] > first + 0.3);
        assert!(s.lots().map(|l| l.corners.len()).sum::<usize>() == 6);
    }

    #[test]
    fn it_never_grows_without_end() {
        let mut s = Skids::default();
        (0..LOT * LOTS * 2).for_each(|k| s.slide(&[skid(k as f64 * 10.0, 0.5)], 1.0 / 60.0, k as f64, None));
        assert!(s.strips().count() <= LOT * LOTS && s.lots().count() == LOTS);
    }

    #[test]
    fn in_a_photo_the_holes_of_the_floor_stay_open() {
        let mut s = Skids::default();
        (0..=10).for_each(|k| s.slide(&[skid(k as f64 * 10.0, 0.5)], 1.0 / 60.0, 0.0, None));
        let m = s.seen(DVec3::ZERO, 1e4, None, [160; 3], |_| None);
        let holes = |p: Vec3| ((p.x / 20.0).floor() * 20.0 + 10.0 - p.x).hypot((p.z / 20.0).floor() * 20.0 + 10.0 - p.z);
        let nearest = m.opaque.chunks_exact(3).map(|t| holes((Vec3::from(t[0].pos) + Vec3::from(t[1].pos) + Vec3::from(t[2].pos)) / 3.0)).fold(f32::MAX, f32::min);
        assert!(m.opaque.len() > 300 && nearest > 5.8, "{} {nearest}", m.opaque.len());
        assert!(m.opaque.iter().all(|v| v.col[0] < 0.5));
        let whole = s.seen(DVec3::ZERO, 1e4, None, [160; 3], |_| Some([100, 90, 60]));
        assert!(area(&whole.opaque) > area(&m.opaque) * 1.2);
    }

    #[test]
    fn full_power_leaves_marks_and_rewind_takes_them_away() {
        let mut ed = playing(crate::motion::drive::tests::robot());
        ed.play().power = 4.0;
        let go = |ed: &mut crate::editor::Editor, ahead: f64, n: usize| (0..n).for_each(|_| _ = ed.drive_on(1.0 / 60.0, &Wish { ahead, ..Wish::default() }));
        go(&mut ed, 1.0, 90);
        go(&mut ed, -1.0, 60);
        let made = ed.play().skids.long();
        assert!(made > 60.0, "{made}");
        ed.play().rewind(10.0);
        assert!(ed.play().skids.long() < made * 0.2, "{} of {made}", ed.play().skids.long());
        // They are gone with the ground that they were on.
        go(&mut ed, 1.0, 90);
        go(&mut ed, -1.0, 60);
        assert!(ed.play().skids.long() > 0.0);
        ed.floor(Do::Track(0)).unwrap();
        assert_eq!(ed.play().skids.long(), 0.0);
    }

    #[test]
    fn on_hills_they_lie_on_the_plates() {
        let mut ed = playing(crate::motion::drive::tests::robot());
        ed.lay_playground(&serde_json::from_str(crate::play::land::OWN[0].3).unwrap()).unwrap();
        let p = ed.play();
        let at = p.ground.begin.unwrap().0;
        let own = |k: f64| Some(Skid { at: at + DVec3::X * k * 10.0, ..skid(0.0, 0.5).unwrap() });
        (0..200).for_each(|k| p.mark(&[own(k as f64)], 1.0 / 60.0));
        let ground = p.ground.land.clone().unwrap();
        assert!(ground.high.iter().any(|h| *h > 0));
        for v in p.skids.lots().flat_map(|l| &l.corners) {
            assert!((v.pos[1] / 8.0).fract().abs() < 1e-3 && (-v.pos[1] as f64 - p.ground.high(Vec3::from(v.pos).as_dvec3())).abs() < 24.0, "{:?}", v.pos);
        }
        assert!(p.skids.lots().map(|l| area(&l.corners)).sum::<f64>() > 60_000.0);
    }
}
