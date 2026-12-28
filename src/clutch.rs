//! Clutch-power test: how well each joint holds what hangs on it. This is Studio's algorithm
//! (StabilitySimulator::SimulateClutchPowers) run on
//! BrickCraft's own connection model from LDraw geometry (`ldraw::connectivity` links and
//! `ldraw::clutch_weight`); no Studio connectivity data is used.
//!
//! For n = 4, 3, 2, 1 the parts are cut into chunks held together by more than n connections
//! per joined pair. Each chunk is weighed against every group of parts hanging on it: the
//! strength is (sum of connection weights - 0.38) / mass * 12, with the mass of the group, or of
//! everything else when the group is at least 40% of the structure. Below 4 the parts on the
//! group's side of the joint are marked: 3 caution (351), 2 caution (5), 1 warning (4),
//! 0 warning (320). Part weights in grams come from the person's Studio install
//! (`<Studio>/data/elementInfoList.json` via `StudioPartDefinition2.txt`), read at runtime;
//! without it, or for parts it doesn't list, they are estimated from the part's box.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// Colour each key is shown in (Studio's ColorCodeForStabilityTest), index = key 0..=3.
pub const KEY_COLOUR: [u32; 4] = [320, 4, 5, 351];
/// Colour of parts that hold well: Trans-Clear.
pub const FINE_COLOUR: u32 = 47;

/// Grams per cubic LDU of a part's box, for parts with no listed weight: a 2 x 4 brick
/// (80 x 28 x 40 LDU with its studs) weighs about 2.3 g.
const GRAMS_PER_LDU3: f32 = 2.6e-5;

/// Part weights in grams by LDraw file name (lower case, e.g. "3001.dat").
#[derive(Default)]
pub struct Weights {
    pub by_part: HashMap<String, f32>,
    pub source: Option<PathBuf>,
}

/// `<Studio>/data` next to the LDraw folder in use, or in the default install.
pub fn studio_data_dir(ldraw_root: Option<&Path>) -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    if let Some(p) = ldraw_root.and_then(|r| r.parent()) {
        c.push(p.join("data"));
    }
    if let Some(p) = crate::ldraw::studio_dir().as_deref() {
        c.push(p.join("data"));
    }
    c.into_iter().find(|d| d.join("elementInfoList.json").is_file())
}

impl Weights {
    pub fn load(data: Option<PathBuf>) -> Weights {
        let Some(d) = data else { return Weights::default() };
        let (Ok(defs), Ok(info)) = (std::fs::read_to_string(d.join("StudioPartDefinition2.txt")), std::fs::read_to_string(d.join("elementInfoList.json"))) else {
            return Weights::default();
        };
        // BL item -> grams (the first colour listed; colours differ by a few hundredths).
        let mut grams: HashMap<String, f32> = HashMap::new();
        if let Ok(serde_json::Value::Array(rows)) = serde_json::from_str::<serde_json::Value>(&info) {
            for r in rows {
                let (Some(item), Some(w)) = (r.get("blItemNo").and_then(|v| v.as_str()), r.get("weight").and_then(|v| v.as_str()).and_then(|w| w.trim().parse::<f32>().ok())) else { continue };
                if w > 0.0 {
                    grams.entry(item.to_string()).or_insert(w);
                }
            }
        }
        // Columns: Studio ItemNo, BaseStudioItemNo, BL ItemNo, BL ItemKey, LDraw ItemNo, ...
        let mut by_part = HashMap::new();
        for line in defs.lines().skip(1) {
            let col: Vec<&str> = line.split('\t').collect();
            if col.len() < 5 || col[4].trim().is_empty() {
                continue;
            }
            if let Some(w) = grams.get(col[2].trim()) {
                by_part.entry(crate::splittable::norm(col[4])).or_insert(*w);
            }
        }
        Weights { by_part, source: Some(d) }
    }

    /// Grams for part file `name` whose body box measures `size` LDU.
    pub fn grams(&self, name: &str, size: glam::Vec3) -> f32 {
        match self.by_part.get(&crate::splittable::norm(name)) {
            Some(w) => *w,
            None => (size.x.abs() * size.y.abs() * size.z.abs() * GRAMS_PER_LDU3).max(0.01),
        }
    }
}

/// Grams for part `name`: what the bundle it is from says, or else as `weights` has it for that size.
pub fn grams(lib: &mut crate::ldraw::Library, weights: &Weights, name: &str, size: glam::Vec3) -> f32 {
    if let Some(g) = lib.extra(name, |x| x.grams.is_some()).and_then(|x| x.grams) {
        return g;
    }
    if crate::flex::is_flex(name) && let Some(g) = crate::flex::grams(name, &lib.part(name).desc) {
        return g;
    }
    weights.grams(name, size)
}

/// Weak-joint key (0..=3) for each part, or None where it holds well. `links` are the joined
/// pairs (lower index first) with each connection's weight; `mass` is grams per part.
pub fn simulate(links: &HashMap<(usize, usize), Vec<f32>>, mass: &[f32]) -> Vec<Option<u8>> {
    let n = mass.len();
    // Neighbours: (other part, number of connections, their summed weight).
    let mut adj: Vec<Vec<(usize, usize, f32)>> = vec![Vec::new(); n];
    let mut keys: Vec<&(usize, usize)> = links.keys().collect();
    keys.sort();
    for k in keys {
        let w = &links[k];
        let (a, b) = *k;
        if a < n && b < n && a != b && !w.is_empty() {
            adj[a].push((b, w.len(), w.iter().sum()));
            adj[b].push((a, w.len(), w.iter().sum()));
        }
    }
    // Parts reachable from `start` through pairs with more than `more_than` connections,
    // never entering `skip`.
    let flood = |start: usize, more_than: usize, skip: &BTreeSet<usize>| -> BTreeSet<usize> {
        let mut seen = BTreeSet::from([start]);
        let mut stack = vec![start];
        while let Some(p) = stack.pop() {
            for &(q, c, _) in &adj[p] {
                if c > more_than && !skip.contains(&q) && seen.insert(q) {
                    stack.push(q);
                }
            }
        }
        seen
    };
    let none = BTreeSet::new();
    let mut structure_mass: Vec<f32> = vec![-1.0; n];
    let mut tested: Vec<BTreeSet<usize>> = Vec::new();
    // Keys in the order they were first met, each with the parts to mark (Studio colours them
    // in that order, so a later key overwrites an earlier one).
    let mut buckets: Vec<(i64, Vec<usize>)> = Vec::new();
    for level in (1..=4).rev() {
        let mut left: Vec<usize> = (0..n).collect();
        let mut chunks = Vec::new();
        while let Some(&p) = left.first() {
            let chunk = flood(p, level, &none);
            left.retain(|q| !chunk.contains(q));
            chunks.push(chunk);
        }
        for chunk in chunks {
            if tested.contains(&chunk) {
                continue;
            }
            tested.push(chunk.clone());
            let first = *chunk.iter().next().unwrap();
            if structure_mass[first] < 0.0 {
                let all = flood(first, 0, &none);
                let m: f32 = all.iter().map(|&p| mass[p]).sum();
                for p in all {
                    structure_mass[p] = m;
                }
            }
            let mass_all = structure_mass[first];
            // The groups hanging on this chunk: the rest of its structure, split where the
            // chunk was taken out.
            let mut grouped: BTreeSet<usize> = BTreeSet::new();
            let starts: Vec<usize> = chunk.iter().flat_map(|&p| adj[p].iter().map(|e| e.0)).filter(|q| !chunk.contains(q)).collect();
            for s in starts {
                if grouped.contains(&s) {
                    continue;
                }
                let group = flood(s, 0, &chunk);
                grouped.extend(group.iter().copied());
                let mut held = 0.0;
                let mut touching = Vec::new();
                for &q in &group {
                    let mut t = false;
                    for &(r, _, w) in &adj[q] {
                        if chunk.contains(&r) {
                            held += w;
                            t = true;
                        }
                    }
                    if t {
                        touching.push(q);
                    }
                }
                let mass_g: f32 = group.iter().map(|&p| mass[p]).sum();
                let held = (held - 0.38f32).max(0.0);
                let strength = if mass_g / mass_all >= 0.4 { held / (mass_all - mass_g).max(1e-6) * 12.0 } else { held / mass_g.max(1e-6) * 12.0 };
                let key = strength.floor() as i64;
                match buckets.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, v)) => v.extend(touching),
                    None => buckets.push((key, touching)),
                }
            }
        }
    }
    let mut out = vec![None; n];
    for (key, parts) in buckets {
        if (0..=3).contains(&key) {
            for p in parts {
                out[p] = Some(key as u8);
            }
        }
    }
    out
}

/// How far below the lowest part's bottom other parts still count as standing on the floor:
/// one plate (Studio's MediumPlate grid height).
pub const SUPPORT_BAND: f32 = 8.0;

/// Balance of one connected structure (Studio's centre-of-mass test).
#[derive(Clone, Debug)]
pub struct Tipping {
    /// Indices (into the slices given to `centre_of_mass`) of the structure's parts.
    pub parts: Vec<usize>,
    /// Weighted centre of the part boxes.
    pub com: glam::Vec3,
    /// World box of the parts standing on the structure's floor (within `SUPPORT_BAND`).
    pub support_min: glam::Vec3,
    pub support_max: glam::Vec3,
    /// How far the centre sits from the middle of the support box along X or Z: 0 centred,
    /// 1 on its edge, above 1 outside it (it tips).
    pub ratio: f32,
}

impl Tipping {
    pub fn tips(&self) -> bool {
        self.ratio > 1.0
    }
    /// Overlay colour as (r, g, b, alpha), alpha growing with the margin either way.
    pub fn rgba(&self) -> [f32; 4] {
        if self.tips() { [1.0, 0.0, 0.0, ((self.ratio - 1.0) * 2.0).max(0.3)] } else { [0.0, 1.0, 0.0, (1.0 - self.ratio).max(0.2)] }
    }
}

/// Centre-of-mass test. `boxes` are world boxes (min, max) in LDraw space (y down, so
/// `max.y` is a part's bottom), `mass` grams per part, `links` the joined pairs. Each
/// connected structure, taken lowest part first, gets its weighted centre and the box of the
/// parts on its floor; it tips when the centre leaves that box along X or Z.
pub fn centre_of_mass(boxes: &[(glam::Vec3, glam::Vec3)], mass: &[f32], links: &HashMap<(usize, usize), Vec<f32>>) -> Vec<Tipping> {
    let n = boxes.len().min(mass.len());
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (&(a, b), w) in links {
        if a < n && b < n && a != b && !w.is_empty() {
            adj[a].push(b);
            adj[b].push(a);
        }
    }
    // Lowest bottom first, then by x, then by z. Studio compares with a 1 LDU tolerance
    // (Vertex::FastCompare), which is not a total order (Rust's sort panics on it). The seed
    // order only decides the order structures are listed in, so values within 1 LDU are put
    // in the same bucket instead: rounded to whole LDU, then exact as a tie-break.
    let q = |v: f32| v.round() as i64;
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        let (pa, pb) = (boxes[a].1, boxes[b].1);
        q(pb.y).cmp(&q(pa.y)).then(q(pa.x).cmp(&q(pb.x))).then(q(pa.z).cmp(&q(pb.z))).then(pb.y.total_cmp(&pa.y)).then(pa.x.total_cmp(&pb.x)).then(pa.z.total_cmp(&pb.z))
    });
    let rank: HashMap<usize, usize> = order.iter().enumerate().map(|(r, &p)| (p, r)).collect();
    let mut taken = vec![false; n];
    let mut out = Vec::new();
    for &seed in &order {
        if taken[seed] {
            continue;
        }
        let mut comp = vec![seed];
        taken[seed] = true;
        let mut k = 0;
        while k < comp.len() {
            for &q in &adj[comp[k]] {
                if !taken[q] {
                    taken[q] = true;
                    comp.push(q);
                }
            }
            k += 1;
        }
        let total: f32 = comp.iter().map(|&p| mass[p]).sum();
        let com = if total > 0.0 {
            comp.iter().map(|&p| (boxes[p].0 + boxes[p].1) * 0.5 * mass[p]).sum::<glam::Vec3>() / total
        } else {
            comp.iter().map(|&p| (boxes[p].0 + boxes[p].1) * 0.5).sum::<glam::Vec3>() / comp.len() as f32
        };
        comp.sort_by(|&a, &b| q(boxes[b].1.y).cmp(&q(boxes[a].1.y)).then(rank[&a].cmp(&rank[&b])));
        let y0 = boxes[comp[0]].1.y;
        let (mut lo, mut hi) = boxes[comp[0]];
        for &p in &comp[1..] {
            if boxes[p].1.y < y0 - SUPPORT_BAND {
                break;
            }
            lo = lo.min(boxes[p].0);
            hi = hi.max(boxes[p].1);
        }
        let (c, size) = ((lo + hi) * 0.5, hi - lo);
        let off = |d: f32, s: f32| if s > 1e-6 { d.abs() * 2.0 / s } else if d.abs() > 1e-6 { f32::INFINITY } else { 0.0 };
        let ratio = off(com.x - c.x, size.x).max(off(com.z - c.z, size.z));
        out.push(Tipping { parts: comp, com, support_min: lo, support_max: hi, ratio });
    }
    out
}

/// Parts with keys 0 and 1 are warnings, 2 and 3 cautions (Studio's counters).
pub fn counts(keys: &[Option<u8>]) -> (usize, usize) {
    let warn = keys.iter().filter(|k| matches!(k, Some(0 | 1))).count();
    let caution = keys.iter().filter(|k| matches!(k, Some(2 | 3))).count();
    (warn, caution)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn studs(pairs: &[((usize, usize), usize)]) -> HashMap<(usize, usize), Vec<f32>> {
        pairs.iter().map(|(k, n)| (*k, vec![1.0; *n])).collect()
    }

    /// A long cable that goes round a model is not as heavy as the box round it.
    #[test]
    fn a_cable_weighs_what_is_in_it() {
        let g = crate::flex::grams("bc-flex-0123.dat", "Flexible Hose 25.0 Studs").unwrap();
        assert!((3.0..6.0).contains(&g), "{g}");
        assert!(crate::flex::grams("3001.dat", "Brick  2 x  4").is_none());
    }

    #[test]
    fn a_full_stack_of_bricks_holds() {
        // Three 2x4 bricks (2.3 g) stacked on all eight studs.
        let k = simulate(&studs(&[((0, 1), 8), ((1, 2), 8)]), &[2.3, 2.3, 2.3]);
        assert_eq!(k, vec![None, None, None]);
    }

    #[test]
    fn a_heavy_part_on_one_stud_is_a_warning() {
        // A 30 g part on one stud of a 2x4 brick: either way the joint is weighed against the
        // 2.3 g brick, (1 - 0.38) / 2.3 * 12 = 3.2: key 3 (caution) on both sides.
        let k = simulate(&studs(&[((0, 1), 1)]), &[2.3, 30.0]);
        assert_eq!(k, vec![Some(3), Some(3)]);
        // A 10 g part hanging off a 30 g base by one stud: 0.62 / 10 * 12 = 0.74 -> key 0.
        let k = simulate(&studs(&[((0, 1), 1), ((0, 2), 8)]), &[2.3, 10.0, 30.0]);
        assert_eq!(k[1], Some(0));
        assert_eq!(counts(&k).0, 2, "{k:?}");
    }

    #[test]
    fn overhang_tips_when_the_centre_leaves_the_floor_box() {
        use glam::Vec3;
        // A 2x4 brick on the floor (x -40..40) and a 2x4 brick on top shifted along x.
        let b = |x: f32, y: f32| (Vec3::new(x - 40.0, y - 28.0, -20.0), Vec3::new(x + 40.0, y, 20.0));
        let one = HashMap::from([((0usize, 1usize), vec![1.0; 2])]);
        // Shifted 60 LDU: centre at x 30 of a box -40..40 -> 0.75, holds.
        let t = centre_of_mass(&[b(0.0, 0.0), b(60.0, -24.0)], &[2.3, 2.3], &one);
        assert_eq!(t.len(), 1);
        assert!((t[0].ratio - 0.75).abs() < 1e-4 && !t[0].tips(), "{t:?}");
        // The top brick is three times heavier: centre at x 45 -> 1.125, tips.
        let t = centre_of_mass(&[b(0.0, 0.0), b(60.0, -24.0)], &[2.3, 6.9], &one);
        assert!(t[0].tips(), "{t:?}");
        // A part standing within a plate of the bottom widens the floor box.
        let t = centre_of_mass(&[b(0.0, 0.0), b(60.0, -24.0), b(80.0, -4.0)], &[2.3, 6.9, 2.3], &HashMap::from([((0, 1), vec![1.0; 2]), ((1, 2), vec![1.0; 2])]));
        assert_eq!(t[0].support_max.x, 120.0);
        assert!(!t[0].tips(), "{t:?}");
        // Unconnected parts are separate structures, lowest first.
        let t = centre_of_mass(&[b(0.0, -100.0), b(0.0, 0.0)], &[1.0, 1.0], &HashMap::new());
        assert_eq!(t.iter().map(|t| t.parts.clone()).collect::<Vec<_>>(), vec![vec![1], vec![0]]);
    }

    #[test]
    fn many_near_equal_bottoms_do_not_break_the_sort() {
        // Bottoms 0.0, 0.6, 1.2, ... are each within 1 LDU of their neighbours but not of each
        // other: a tolerance comparator is not a total order and the sort used to panic.
        use glam::Vec3;
        let boxes: Vec<(Vec3, Vec3)> = (0..400).map(|k| {
            let (y, x, z) = ((k % 37) as f32 * 0.6, (k % 11) as f32 * 0.7, (k % 7) as f32 * 0.9);
            (Vec3::new(x - 10.0, y - 8.0, z - 10.0), Vec3::new(x + 10.0, y, z + 10.0))
        }).collect();
        let t = centre_of_mass(&boxes, &vec![1.0; boxes.len()], &HashMap::new());
        assert_eq!(t.len(), boxes.len());
    }

    #[test]
    fn upright_axle_is_weak_flat_axle_strong() {
        use crate::ldraw::{clutch_weight, Conn, ConnKind};
        let c = |kind, axis| Conn { kind, pos: glam::Vec3::ZERO, axis, lo: 0.0, hi: 0.0 };
        let up = clutch_weight(&c(ConnKind::Axle, glam::Vec3::Y), &c(ConnKind::AxleHole, glam::Vec3::Y));
        let flat = clutch_weight(&c(ConnKind::Axle, glam::Vec3::X), &c(ConnKind::AxleHole, glam::Vec3::X));
        assert!((up - 0.1).abs() < 1e-6 && (flat - 400.0).abs() < 1e-3);
    }
}
