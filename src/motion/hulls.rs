//! A part as solids without hollows, for what it touches: one around all of it, or several where something as big as
//! two studs fits in between (an arch, a frame, a bucket).

use super::drive::outermost;
use super::things::Piece;
use crate::ldraw::{Aabb, PartGeom};
use glam::{IVec3, Vec3};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

/// The smallest thing that has room in an opening, and how finely a part is looked at.
const ROOM: f32 = 36.0;
const CELL: f32 = 6.0;
/// At most so many cells along a part, and so many solids for it.
const CELLS: f32 = 64.0;
const MOST: usize = 12;
/// How many points tell the shape of a solid.
const POINTS: usize = 40;

/// Cells in a box, `n` along each axis.
struct Grid {
    n: IVec3,
    on: Vec<bool>,
}

impl Grid {
    fn new(n: IVec3) -> Grid {
        Grid { n, on: vec![false; (n.x * n.y * n.z) as usize] }
    }

    fn at(&self, p: IVec3) -> usize {
        ((p.z * self.n.y + p.y) * self.n.x + p.x) as usize
    }

    fn all(n: IVec3) -> impl Iterator<Item = IVec3> {
        (0..n.z).flat_map(move |z| (0..n.y).flat_map(move |y| (0..n.x).map(move |x| IVec3::new(x, y, z))))
    }

    /// Every cell that one within `by` cells before it (along one axis after the other) makes true.
    fn spread(&mut self, by: i32) {
        for step in [IVec3::X, IVec3::Y, IVec3::Z] {
            let was = std::mem::take(&mut self.on);
            self.on = vec![false; was.len()];
            for p in Grid::all(self.n) {
                let k = self.at(p);
                self.on[k] = (0..by).any(|d| (p - step * d).cmpge(IVec3::ZERO).all() && was[self.at(p - step * d)]);
            }
        }
    }
}

/// The part's faces, without what its studs add to it.
fn faces(g: &PartGeom, b: &Aabb) -> Vec<[Vec3; 3]> {
    g.tris.iter().map(|t| t.0.map(|p| p.clamp(b.min, b.max))).collect()
}

/// What is left of a face inside a box.
fn cut(face: &[Vec3; 3], low: Vec3, high: Vec3) -> Vec<Vec3> {
    let mut p = face.to_vec();
    for k in 0..3 {
        for (edge, sign) in [(low[k], 1.0f32), (high[k], -1.0)] {
            let far = |q: Vec3| (q[k] - edge) * sign;
            let was = std::mem::take(&mut p);
            for (n, a) in was.iter().enumerate() {
                let b = was[(n + 1) % was.len()];
                if far(*a) >= 0.0 {
                    p.push(*a);
                }
                if (far(*a) > 0.0) != (far(b) > 0.0) && far(*a) != far(b) {
                    p.push(*a + (b - *a) * (far(*a) / (far(*a) - far(b))));
                }
            }
        }
    }
    p
}

/// Which cells something is in, or is shut in by the part so that nothing gets there.
fn filled(faces: &[[Vec3; 3]], low: Vec3, n: IVec3, cell: f32) -> Grid {
    let room = (ROOM / cell).ceil() as i32;
    let edge = IVec3::splat(room + 1);
    let all = n + edge * 2;
    let mut taken = Grid::new(all);
    for f in faces {
        let long = f[0].distance(f[1]).max(f[1].distance(f[2])).max(f[2].distance(f[0]));
        let steps = (long / (cell * 0.5)).ceil().clamp(1.0, 400.0) as i32;
        for i in 0..=steps {
            for j in 0..=steps - i {
                let (a, b) = (i as f32 / steps as f32, j as f32 / steps as f32);
                let p = f[0] + (f[1] - f[0]) * a + (f[2] - f[0]) * b;
                let c = ((p - low) / cell).floor().as_ivec3().clamp(IVec3::ZERO, n - 1) + edge;
                let k = taken.at(c);
                taken.on[k] = true;
            }
        }
    }
    // Where a cube of that size has its first corner without meeting anything.
    let mut meets = Grid::new(all);
    for p in Grid::all(all) {
        let (k, back) = (meets.at(p), meets.at(all - 1 - p));
        meets.on[back] = taken.on[k];
    }
    meets.spread(room);
    let free = |p: IVec3| (p + room).cmple(all).all() && !meets.on[meets.at(all - 1 - p)];
    // From outside it goes wherever there is room.
    let mut been = Grid::new(all);
    let mut next = vec![IVec3::ZERO];
    been.on[0] = true;
    while let Some(p) = next.pop() {
        for d in [IVec3::X, IVec3::Y, IVec3::Z] {
            for q in [p + d, p - d] {
                if q.cmpge(IVec3::ZERO).all() && q.cmplt(all).all() && free(q) && !been.on[been.at(q)] {
                    let k = been.at(q);
                    been.on[k] = true;
                    next.push(q);
                }
            }
        }
    }
    been.spread(room);
    let mut out = Grid::new(n);
    for p in Grid::all(n) {
        let k = out.at(p);
        out.on[k] = !been.on[been.at(p + edge)];
    }
    out
}

/// Some of the cells: from and to where, and how many of them are full.
#[derive(Clone, Copy)]
struct Lot {
    low: IVec3,
    high: IVec3,
    full: usize,
}

impl Lot {
    const NONE: Lot = Lot { low: IVec3::MAX, high: IVec3::MIN, full: 0 };

    fn with(self, o: Lot) -> Lot {
        Lot { low: self.low.min(o.low), high: self.high.max(o.high), full: self.full + o.full }
    }

    fn room(&self) -> i64 {
        if self.full == 0 { 0 } else { (self.high - self.low).as_i64vec3().element_product() }
    }
}

/// How full each layer between `low` and `high` is, along one axis.
fn layers(g: &Grid, low: IVec3, high: IVec3, axis: usize) -> Vec<Lot> {
    let mut out = vec![Lot::NONE; (high[axis] - low[axis]) as usize];
    for p in Grid::all(high - low).map(|p| p + low).filter(|p| g.on[g.at(*p)]) {
        let l = &mut out[(p[axis] - low[axis]) as usize];
        *l = l.with(Lot { low: p, high: p + 1, full: 1 });
    }
    out
}

/// What a part is as solid as: its outermost points, and the lots of points that `hulls` finds.
pub struct Solid {
    pub outer: Vec<Vec3>,
    pub lots: Vec<Vec<Vec3>>,
}

/// The same for a part of the library, worked out once.
pub fn solid(g: &Arc<PartGeom>) -> Arc<Solid> {
    static KNOWN: Mutex<BTreeMap<usize, (Weak<PartGeom>, Arc<Solid>)>> = Mutex::new(BTreeMap::new());
    let key = Arc::as_ptr(g) as usize;
    let known = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = known().get(&key).filter(|k| k.0.upgrade().is_some_and(|x| Arc::ptr_eq(&x, g))) {
        return s.1.clone();
    }
    let s = Arc::new(Solid { outer: outermost(&g.tris.iter().flat_map(|t| t.0).collect::<Vec<_>>(), 40), lots: hulls(g) });
    let mut all = known();
    all.retain(|_, k| k.0.strong_count() > 0);
    all.insert(key, (Arc::downgrade(g), s.clone()));
    s
}

/// The points of each solid that the part is taken for.
fn hulls(g: &PartGeom) -> Vec<Vec<Vec3>> {
    let b = g.body();
    let size = b.max - b.min;
    let faces = faces(g, &b);
    if faces.is_empty() {
        return vec![b.corners().to_vec()];
    }
    let whole = || vec![outermost(&faces.iter().flatten().copied().collect::<Vec<_>>(), POINTS)];
    // Room in between takes two sides that are longer than that.
    if (0..3).filter(|k| size[*k] > ROOM + CELL).count() < 2 {
        return whole();
    }
    let cell = (size.max_element() / CELLS).max(CELL);
    let n = (size / cell).ceil().as_ivec3().max(IVec3::ONE);
    let grid = filled(&faces, b.min, n, cell);
    let every = layers(&grid, IVec3::ZERO, n, 0).into_iter().fold(Lot::NONE, Lot::with);
    let at = |p: IVec3| (b.min + p.as_vec3() * cell).min(b.max);
    // The points of a lot and how much of it is hollow.
    let look = |l: &Lot| -> (Vec<Vec3>, f64) {
        let (low, high) = (at(l.low), at(l.high));
        let p: Vec<Vec3> = faces.iter().filter(|f| f.iter().copied().fold(Vec3::MAX, Vec3::min).cmple(high).all() && f.iter().copied().fold(Vec3::MIN, Vec3::max).cmpge(low).all()).flat_map(|f| cut(f, low, high)).collect();
        let p = outermost(&p, POINTS);
        let all = Piece::around(&p.iter().map(|p| p.as_dvec3()).collect::<Vec<_>>()).map_or(0.0, |x| x.room());
        let hollow = all - l.full as f64 * (cell as f64).powi(3);
        (p, if hollow > (all * 0.25).max((ROOM as f64).powi(3) * 0.8) { hollow } else { 0.0 })
    };
    if every.full == 0 {
        return whole();
    }
    let first = look(&every);
    if first.1 == 0.0 {
        return whole();
    }
    let mut lots = vec![(every, first)];
    while lots.len() < MOST {
        let Some(k) = (0..lots.len()).filter(|k| lots[*k].1.1 > 0.0).max_by(|a, b| lots[*a].1.1.total_cmp(&lots[*b].1.1)) else { break };
        let l = lots[k].0;
        // Cut where the two halves together take the least room, or else where the most comes off that is full.
        let solid = |l: &Lot| if l.full as i64 == l.room() { l.room() } else { 0 };
        let mut best: Option<(i64, Lot, Lot)> = None;
        for axis in 0..3 {
            let rows = layers(&grid, l.low, l.high, axis);
            let mut after = vec![Lot::NONE; rows.len() + 1];
            for i in (0..rows.len()).rev() {
                after[i] = after[i + 1].with(rows[i]);
            }
            let mut before = Lot::NONE;
            for i in 1..rows.len() {
                before = before.with(rows[i - 1]);
                let takes = 2 * (before.room() + after[i].room()) - solid(&before) - solid(&after[i]);
                if best.as_ref().is_none_or(|b| takes < b.0) {
                    best = Some((takes, before, after[i]));
                }
            }
        }
        let Some((_, x, y)) = best else { break };
        lots.swap_remove(k);
        lots.extend([x, y].into_iter().filter(|l| l.full > 0).map(|l| (l, look(&l))));
    }
    lots.into_iter().map(|l| l.1.0).filter(|p| p.len() > 2).collect()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{lib, solid};
    use super::*;

    #[test]
    fn a_part_is_taken_apart_only_where_something_fits_in() {
        let mut l = lib(&[
            ("brick", &format!("Brick\n{}{}{}{}{}", solid([-40, 0, -20], [40, 4, 20]), solid([-40, 4, -20], [-36, 24, 20]), solid([36, 4, -20], [40, 24, 20]), solid([-36, 4, -20], [36, 24, -16]), solid([-36, 4, 16], [36, 24, 20]))),
            ("arch", &format!("Arch\n{}{}{}", solid([-120, 0, -10], [120, 24, 10]), solid([-120, 24, -10], [-100, 72, 10]), solid([100, 24, -10], [120, 72, 10]))),
            ("wedge", "Wedge\n4 16 -60 60 -60 60 60 -60 60 60 60 -60 60 60\n4 16 60 0 -60 60 60 -60 60 60 60 60 0 60\n4 16 -60 60 -60 60 0 -60 60 0 60 -60 60 60\n3 16 -60 60 -60 60 60 -60 60 0 -60\n3 16 -60 60 60 60 60 60 60 0 60"),
            ("tray", &format!("Tray\n{}{}{}{}{}", solid([-80, 60, -80], [80, 68, 80]), solid([-80, 0, -80], [-72, 60, 80]), solid([72, 0, -80], [80, 60, 80]), solid([-72, 0, -80], [72, 60, -72]), solid([-72, 0, 72], [72, 60, 80]))),
        ]);
        let mut of = |n: &str| hulls(&l.part(&format!("{n}.dat")));
        assert_eq!(of("brick").len(), 1, "nothing fits under a brick");
        assert_eq!(of("wedge").len(), 1);
        let inside = |h: &[Vec<Vec3>], p: Vec3| {
            h.iter().any(|h| Piece::around(&h.iter().map(|p| p.as_dvec3()).collect::<Vec<_>>()).is_some_and(|x| x.holds(p.as_dvec3())))
        };
        let arch = of("arch");
        assert_eq!(arch.len(), 3);
        assert!(!inside(&arch, Vec3::new(0.0, 50.0, 0.0)) && !inside(&arch, Vec3::new(-90.0, 34.0, 0.0)) && inside(&arch, Vec3::new(0.0, 12.0, 0.0)) && inside(&arch, Vec3::new(110.0, 60.0, 0.0)));
        let tray = of("tray");
        assert!((5..8).contains(&tray.len()) && !inside(&tray, Vec3::new(0.0, 30.0, 0.0)) && inside(&tray, Vec3::new(-76.0, 30.0, 0.0)) && inside(&tray, Vec3::new(0.0, 64.0, 0.0)), "{}", tray.len());
    }
}
