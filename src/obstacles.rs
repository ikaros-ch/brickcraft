//! What is in the way of a model's moving parts: which of them run into another part at a given moment.

use crate::ldraw::{connectivity, excused, moved_into, nests, Aabb, Instance, Library, PartGeom, OWN_PIECE};
use glam::{DVec3, Mat4, Vec3};
use std::collections::HashSet;
use std::sync::Arc;

/// How far (LDU) a part may go into another before it counts as in the way: what only slides along
/// something else never comes to that.
const DEPTH: f32 = 2.0;

/// Two parts that run into each other.
pub struct Meeting {
    pub parts: (usize, usize),
    pub body: [usize; 2],
    pub at: Vec3,
}

pub struct Obstacles {
    /// All that can be in the way: the parts, those that move inside as their first piece, then their other pieces
    /// (`part`: which part each is of).
    geoms: Vec<Arc<PartGeom>>,
    part: Vec<usize>,
    /// The body each is in, and where it stands in the model.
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
    /// For the parts `inst`, each in the body `of` says (0: it stands still), which turn about `middle`. `inside`:
    /// the pieces of those that move inside, each with its part, its body and its place in the part.
    pub fn new(lib: &mut Library, inst: &[Instance], inside: &[(usize, usize, String, Mat4)], of: &[usize], middle: &[DVec3]) -> Obstacles {
        let mut geoms: Vec<Arc<PartGeom>> = inst.iter().map(|i| lib.part(&i.name)).collect();
        let mut built: Vec<Mat4> = inst.iter().map(|i| i.m).collect();
        let (mut of, mut part) = (of[..inst.len()].to_vec(), (0..inst.len()).collect::<Vec<_>>());
        let mut begun: HashSet<usize> = HashSet::new();
        // (the wheels of a robot don't)
        let gives: HashSet<usize> = inside.iter().filter(|x| !x.2.starts_with(OWN_PIECE)).map(|x| x.0).collect();
        for (p, body, name, m) in inside {
            let (g, at) = (lib.part(name), inst[*p].m * *m);
            if begun.insert(*p) {
                (geoms[*p], built[*p], of[*p]) = (g, at, *body);
            } else {
                geoms.push(g);
                built.push(at);
                of.push(*body);
                part.push(*p);
            }
        }
        let of = &of;
        let boxes: Vec<Aabb> = geoms.iter().zip(&built).map(|(g, m)| g.body().transformed(m)).collect();
        // Cables and hoses bend out of the way, and a chain that goes round stays where it is.
        let links: HashSet<usize> = crate::chain::loops(inst).into_iter().chain(crate::chain::treads(lib, inst).into_iter().map(|t| t.run)).flat_map(|l| l.parts).collect();
        let solid = |k: &usize| !crate::flex::is_flex(&inst[part[*k]].name) && !links.contains(&part[*k]) && !geoms[*k].missing && !geoms[*k].tris.is_empty();
        let (moving, mut still): (Vec<usize>, Vec<usize>) = (0..geoms.len()).filter(solid).partition(|k| of[*k] > 0);
        still.sort_by(|a, b| boxes[*a].min.x.total_cmp(&boxes[*b].min.x));
        let widest = still.iter().map(|k| boxes[*k].max.x - boxes[*k].min.x).fold(0.0, f32::max);
        let mut reach = vec![0.0f64; middle.len()];
        for &k in &moving {
            let far = geoms[k].body().corners().map(|c| built[k].transform_point3(c).as_dvec3().distance(middle[of[k]]));
            reach[of[k]] = far.into_iter().fold(reach[of[k]], f64::max);
        }
        let joined = connectivity(lib, inst).1;
        let whole: Vec<Arc<PartGeom>> = inst.iter().map(|i| lib.part(&i.name)).collect();
        // Side by side on one axle they stay so, however they turn on it.
        let side = joined.nested.iter().filter(|(k, line)| nests(line, [(&whole[k.0], &inst[k.0].m), (&whole[k.1], &inst[k.1].m)])).map(|x| *x.0);
        // What belongs in a part belongs in each of its pieces.
        let mut pieces: Vec<Vec<usize>> = vec![vec![]; inst.len()];
        part.iter().enumerate().for_each(|(k, p)| pieces[*p].push(k));
        let pairs = joined.pinned.iter().copied().chain(side).flat_map(|(a, b)| pieces[a].iter().flat_map(|x| pieces[b].iter().map(|y| (*x.min(y), *x.max(y)))).collect::<Vec<_>>());
        let free: HashSet<(usize, usize)> = pairs.collect();
        let mut o = Obstacles { geoms, part, of: of.to_vec(), built, boxes, moving, still, widest, free, reach };
        // Teeth reach into each other's.
        let toothed = |k: &usize| lib.description(&inst[*k].name).to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| ["gear", "tooth", "worm", "turntable", "knob"].contains(&w));
        let teeth: Vec<usize> = (0..inst.len()).filter(toothed).collect();
        for (n, &a) in teeth.iter().enumerate() {
            o.free.extend(teeth[n + 1..].iter().map(|&b| (a, b)));
        }
        // What gives way turns a little beside the parts that it sits against.
        for a in (0..o.part.len()).filter(|k| gives.contains(&o.part[*k])) {
            let near = Aabb { min: o.boxes[a].min - Vec3::splat(2.0), max: o.boxes[a].max + Vec3::splat(2.0) };
            let beside = (0..o.part.len()).filter(|b| o.boxes[*b].min.cmple(near.max).all() && o.boxes[*b].max.cmpge(near.min).all());
            let beside: Vec<(usize, usize)> = beside.map(|b| (a.min(b), a.max(b))).collect();
            o.free.extend(beside);
        }
        let already = o.pairs(&vec![Mat4::IDENTITY; middle.len()], usize::MAX);
        o.free.extend(already.into_iter().map(|(a, b)| (a.min(b), a.max(b))));
        o
    }

    /// Lets parts go into each other that are made to.
    pub fn let_in(&mut self, pairs: impl Iterator<Item = (usize, usize)>) {
        self.free.extend(pairs.map(|(a, b)| (a.min(b), a.max(b))));
    }

    /// The fastest that any point of body `b` moves, when it goes at `v` and turns at `w`.
    pub fn fastest(&self, b: usize, v: DVec3, w: DVec3) -> f64 {
        v.length() + w.length() * self.reach[b]
    }

    /// A moving part and the one it runs into, when each body has moved by `by`.
    pub fn hit(&self, by: &[Mat4]) -> Option<(usize, usize)> {
        self.pairs(by, 1).pop().map(|(a, b)| (self.part[a], self.part[b]))
    }

    /// The same with the body of each and about where they meet.
    pub fn meeting(&self, by: &[Mat4]) -> Option<Meeting> {
        let (a, b) = self.pairs(by, 1).pop()?;
        let now = |k: usize| self.geoms[k].body().transformed(&(by[self.of[k]] * self.built[k]));
        let (x, y) = (now(a), now(b));
        Some(Meeting { parts: (self.part[a], self.part[b]), body: [self.of[a], self.of[b]], at: (x.min.max(y.min) + x.max.min(y.max)) / 2.0 })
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
            self.part[a] != self.part[b] && !self.free.contains(&(a.min(b), a.max(b))) && !excused(&self.geoms[a], &self.geoms[b]) && moved_into(&self.geoms[a], ma, &self.geoms[b], mb, DEPTH)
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
