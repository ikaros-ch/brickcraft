//! What is in the way of a model's moving parts: which of them run into another part at a given moment.

use crate::ldraw::{connectivity, excused, moved_into, nests, Aabb, Instance, Library, PartGeom};
use glam::{DVec3, Mat4, Vec3};
use std::collections::HashSet;
use std::sync::Arc;

/// How far (LDU) a part may go into another before it counts as in the way: what only slides along
/// something else never comes to that.
const DEPTH: f32 = 2.0;

pub struct Obstacles {
    geoms: Vec<Arc<PartGeom>>,
    /// The body each part is in, and where it stands in the model.
    of: Vec<usize>,
    built: Vec<Mat4>,
    boxes: Vec<Aabb>,
    /// The parts that move, and those that stand still from left to right with the widest one's width.
    moving: Vec<usize>,
    still: Vec<usize>,
    widest: f32,
    /// Pairs that belong inside each other (a pin in its hole, gears that mesh), or are as the model is built.
    free: HashSet<(usize, usize)>,
    /// How far from `middle` each body reaches.
    reach: Vec<f64>,
}

impl Obstacles {
    /// For the parts `inst`, each in the body `of` says (0: it stands still), which turn about `middle`.
    pub fn new(lib: &mut Library, inst: &[Instance], of: &[usize], middle: &[DVec3]) -> Obstacles {
        let geoms: Vec<Arc<PartGeom>> = inst.iter().map(|i| lib.part(&i.name)).collect();
        let built: Vec<Mat4> = inst.iter().map(|i| i.m).collect();
        let boxes: Vec<Aabb> = geoms.iter().zip(&built).map(|(g, m)| g.body().transformed(m)).collect();
        // Cables and hoses bend out of the way.
        let solid = |k: &usize| !crate::flex::is_flex(&inst[*k].name) && !geoms[*k].missing && !geoms[*k].tris.is_empty();
        let (moving, mut still): (Vec<usize>, Vec<usize>) = (0..inst.len()).filter(solid).partition(|k| of[*k] > 0);
        still.sort_by(|a, b| boxes[*a].min.x.total_cmp(&boxes[*b].min.x));
        let widest = still.iter().map(|k| boxes[*k].max.x - boxes[*k].min.x).fold(0.0, f32::max);
        let mut reach = vec![0.0f64; middle.len()];
        for &k in &moving {
            let far = geoms[k].body().corners().map(|c| built[k].transform_point3(c).as_dvec3().distance(middle[of[k]]));
            reach[of[k]] = far.into_iter().fold(reach[of[k]], f64::max);
        }
        let joined = connectivity(lib, inst).1;
        let mut free = joined.pinned;
        for (&(a, b), line) in &joined.nested {
            // Side by side on one axle they stay so, however they turn on it.
            if nests(line, [(&geoms[a], &built[a]), (&geoms[b], &built[b])]) {
                free.insert((a, b));
            }
        }
        let mut o = Obstacles { geoms, of: of.to_vec(), built, boxes, moving, still, widest, free, reach };
        // Teeth reach into each other's.
        let mut toothed = |k: &usize| lib.description(&inst[*k].name).to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| ["gear", "tooth", "worm", "turntable", "knob"].contains(&w));
        let teeth: Vec<usize> = (0..inst.len()).filter(toothed).collect();
        for (n, &a) in teeth.iter().enumerate() {
            o.free.extend(teeth[n + 1..].iter().map(|&b| (a, b)));
        }
        let already = o.pairs(&vec![Mat4::IDENTITY; middle.len()], usize::MAX);
        o.free.extend(already.into_iter().map(|(a, b)| (a.min(b), a.max(b))));
        o
    }

    /// The fastest that any point of body `b` moves, when it goes at `v` and turns at `w`.
    pub fn fastest(&self, b: usize, v: DVec3, w: DVec3) -> f64 {
        v.length() + w.length() * self.reach[b]
    }

    /// A moving part and the one it runs into, when each body has moved by `by`.
    pub fn hit(&self, by: &[Mat4]) -> Option<(usize, usize)> {
        self.pairs(by, 1).pop()
    }

    /// Up to `most` such pairs.
    fn pairs(&self, by: &[Mat4], most: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let now: Vec<(usize, Mat4, Aabb)> = self
            .moving
            .iter()
            .map(|&k| {
                let m = by[self.of[k]] * self.built[k];
                (k, m, self.geoms[k].body().transformed(&m))
            })
            .collect();
        let meet = |a: &Aabb, b: &Aabb| (a.max.min(b.max) - a.min.max(b.min)).cmpgt(Vec3::splat(DEPTH)).all();
        let hits = |a: usize, ma: &Mat4, b: usize, mb: &Mat4| {
            !self.free.contains(&(a.min(b), a.max(b))) && !excused(&self.geoms[a], &self.geoms[b]) && moved_into(&self.geoms[a], ma, &self.geoms[b], mb, DEPTH)
        };
        for (n, (a, ma, ba)) in now.iter().enumerate() {
            let from = self.still.partition_point(|k| self.boxes[*k].min.x < ba.min.x - self.widest);
            for &b in self.still[from..].iter().take_while(|k| self.boxes[**k].min.x < ba.max.x) {
                if meet(ba, &self.boxes[b]) && hits(*a, ma, b, &self.built[b]) {
                    out.push((*a, b));
                    if out.len() >= most {
                        return out;
                    }
                }
            }
            for (b, mb, bb) in &now[n + 1..] {
                if self.of[*a] != self.of[*b] && meet(ba, bb) && hits(*a, ma, *b, mb) {
                    out.push((*a, *b));
                    if out.len() >= most {
                        return out;
                    }
                }
            }
        }
        out
    }
}
