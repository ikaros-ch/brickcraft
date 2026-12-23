//! 3D export helpers: triangle clean-up (hidden faces, welding) and the OBJ / STL writers.
//!
//! Hidden-face removal is a ray test, not a voxel fill. A triangle is kept if, from a few points
//! on it (a 10-point lattice), a ray starting a hair off either face can leave the model in some
//! direction without hitting an opaque triangle. Faces between touching parts, covered stud tops,
//! the underside of a brick sitting on another and sealed cavities fail that test. Testing both
//! sides makes it independent of triangle winding. A triangle that is only partly covered is
//! kept whole, unless splitting it in four (up to 3 times) leaves a single piece; the covered
//! part of a kept triangle lies inside the model anyway. Aggressive also drops small triangles
//! (under 0.3 mm^2) that are almost entirely covered, and slivers (see `simplify`).
//! Transparent triangles are never removed and never block.
//! Limits: a visible face seen only through a gap narrower than the lattice / the 26 test
//! directions could be dropped; splitting leaves T-junctions (fine for viewing and slicing, but
//! the mesh is not guaranteed watertight, as the parts themselves are not).

use glam::Vec3;
use std::collections::HashMap;
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug)]
pub struct Tri {
    pub p: [Vec3; 3],
    pub col: [u8; 4],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Level {
    #[default]
    Off,
    Normal,
    Aggressive,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Off, Level::Normal, Level::Aggressive];
    pub fn label(self) -> &'static str {
        match self {
            Level::Off => "Off",
            Level::Normal => "Normal",
            Level::Aggressive => "Aggressive",
        }
    }
    pub fn parse(s: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|l| l.label().eq_ignore_ascii_case(s))
    }
}

fn opaque(t: &Tri) -> bool {
    t.col[3] >= 252
}

fn area(t: &Tri) -> f32 {
    (t.p[1] - t.p[0]).cross(t.p[2] - t.p[0]).length() * 0.5
}

pub fn surface_area(tris: &[Tri]) -> f32 {
    tris.iter().map(area).sum()
}

// ------------------------------------------------------------------ ray test

struct Node {
    min: Vec3,
    max: Vec3,
    /// Leaf (`n` > 0): first triangle `a`, `n` triangles. Inner: children `a` and `b`.
    a: u32,
    b: u32,
    n: u32,
}

struct Bvh {
    nodes: Vec<Node>,
    tris: Vec<[Vec3; 3]>,
}

impl Bvh {
    fn new(mut tris: Vec<[Vec3; 3]>) -> Bvh {
        let mut b = Bvh { nodes: Vec::new(), tris: Vec::new() };
        let n = tris.len();
        if n > 0 {
            b.build(&mut tris, 0, n);
        }
        b.tris = tris;
        b
    }

    fn build(&mut self, t: &mut [[Vec3; 3]], lo: usize, hi: usize) -> usize {
        let (mut mn, mut mx) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        let (mut cmn, mut cmx) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for tri in &t[lo..hi] {
            let c = (tri[0] + tri[1] + tri[2]) / 3.0;
            cmn = cmn.min(c);
            cmx = cmx.max(c);
            for v in tri {
                mn = mn.min(*v);
                mx = mx.max(*v);
            }
        }
        let id = self.nodes.len();
        self.nodes.push(Node { min: mn, max: mx, a: lo as u32, b: 0, n: (hi - lo) as u32 });
        if hi - lo > 4 {
            let e = cmx - cmn;
            let ax = if e.x >= e.y && e.x >= e.z { 0 } else if e.y >= e.z { 1 } else { 2 };
            t[lo..hi].sort_by(|a, b| {
                let ca = a[0][ax] + a[1][ax] + a[2][ax];
                let cb = b[0][ax] + b[1][ax] + b[2][ax];
                ca.total_cmp(&cb)
            });
            let mid = (lo + hi) / 2;
            let l = self.build(t, lo, mid);
            let r = self.build(t, mid, hi);
            self.nodes[id].a = l as u32;
            self.nodes[id].b = r as u32;
            self.nodes[id].n = 0;
        }
        id
    }

    /// Does the ray from `o` along `d` hit any triangle (either side)?
    fn hit(&self, o: Vec3, d: Vec3) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let nz = |v: f32| if v == 0.0 { 1e-9 } else { v };
        let inv = Vec3::new(1.0 / nz(d.x), 1.0 / nz(d.y), 1.0 / nz(d.z));
        let mut stack = [0usize; 64];
        let mut sp = 1;
        while sp > 0 {
            sp -= 1;
            let nd = &self.nodes[stack[sp]];
            let (t1, t2) = ((nd.min - o) * inv, (nd.max - o) * inv);
            let (tn, tf) = (t1.min(t2), t1.max(t2));
            if tn.max_element().max(0.0) > tf.min_element() {
                continue;
            }
            if nd.n == 0 {
                stack[sp] = nd.a as usize;
                stack[sp + 1] = nd.b as usize;
                sp += 2;
            } else {
                for t in &self.tris[nd.a as usize..(nd.a + nd.n) as usize] {
                    if ray_tri(o, d, t).is_some() {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// How far ahead (in lengths of `d`) the line from `o` along `d` meets the triangle.
pub fn ray_tri(o: Vec3, d: Vec3, t: &[Vec3; 3]) -> Option<f32> {
    let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let s = o - t[0];
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = d.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    Some(e2.dot(q) * inv).filter(|far| *far > 1e-5)
}

// ------------------------------------------------------------------ simplify

/// Where a ray may start: a hair off the face.
const LIFT: f32 = 0.02;

fn directions() -> Vec<Vec3> {
    let mut v = Vec::new();
    for x in -1..=1 {
        for y in -1..=1 {
            for z in -1..=1 {
                if x != 0 || y != 0 || z != 0 {
                    v.push(Vec3::new(x as f32, y as f32, z as f32).normalize());
                }
            }
        }
    }
    v
}

fn point_visible(bvh: &Bvh, dirs: &[Vec3], p: Vec3, n: Vec3) -> bool {
    for side in [1.0f32, -1.0] {
        let nn = n * side;
        let o = p + nn * LIFT;
        if !bvh.hit(o, nn) {
            return true;
        }
        if dirs.iter().any(|d| d.dot(nn) > 0.02 && !bvh.hit(o, *d)) {
            return true;
        }
    }
    false
}

/// Keeps the visible part of `t`: whole, split, or nothing.
fn classify(bvh: &Bvh, dirs: &[Vec3], t: Tri, depth: u32, aggr: bool, out: &mut Vec<Tri>) {
    let n = (t.p[1] - t.p[0]).cross(t.p[2] - t.p[0]).normalize_or_zero();
    let c = (t.p[0] + t.p[1] + t.p[2]) / 3.0;
    let (mut vis, mut hid) = (0, 0);
    // Sample spacing of about 3 LDU (at least a 10 point lattice, at most 325), so a visible strip
    // between two covered areas of a big triangle is found.
    let edge = (t.p[1] - t.p[0]).length().max((t.p[2] - t.p[1]).length()).max((t.p[0] - t.p[2]).length());
    let k = ((edge / 1.5).ceil() as i32).clamp(3, 48);
    for i in 0..=k {
        for j in 0..=k - i {
            let b = Vec3::new(i as f32, j as f32, (k - i - j) as f32) / k as f32;
            let p = (t.p[0] * b.x + t.p[1] * b.y + t.p[2] * b.z) * 0.98 + c * 0.02;
            if point_visible(bvh, dirs, p, n) {
                vis += 1;
            } else {
                hid += 1;
            }
        }
    }
    // Aggressive: a small triangle that is almost entirely covered goes too (under 0.3 mm^2).
    if aggr && depth == 0 && vis <= 2 && area(&t) < 2.0 {
        return;
    }
    if hid == 0 || (vis > 0 && depth >= 3) {
        out.push(t);
    } else if vis > 0 {
        let mut sub = Vec::new();
        let m = [(t.p[0] + t.p[1]) / 2.0, (t.p[1] + t.p[2]) / 2.0, (t.p[2] + t.p[0]) / 2.0];
        for p in [[t.p[0], m[0], m[2]], [m[0], t.p[1], m[1]], [m[2], m[1], t.p[2]], [m[0], m[1], m[2]]] {
            classify(bvh, dirs, Tri { p, col: t.col }, depth + 1, aggr, &mut sub);
        }
        // Splitting only pays when little is left; otherwise the whole triangle stays (the
        // covered part of it is inside the model anyway).
        if sub.len() <= 1 {
            out.extend(sub);
        } else {
            out.push(t);
        }
    }
}

fn remove_hidden(tris: Vec<Tri>, aggr: bool) -> Vec<Tri> {
    let bvh = Bvh::new(tris.iter().filter(|t| opaque(t)).map(|t| t.p).collect());
    let dirs = directions();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let chunk = tris.len().div_ceil(threads).max(1);
    let parts: Vec<Vec<Tri>> = std::thread::scope(|s| {
        let hs: Vec<_> = tris
            .chunks(chunk)
            .map(|c| {
                let (bvh, dirs) = (&bvh, &dirs);
                s.spawn(move || {
                    let mut out = Vec::new();
                    for t in c {
                        if opaque(t) {
                            classify(bvh, dirs, *t, 0, aggr, &mut out)
                        } else {
                            out.push(*t)
                        }
                    }
                    out
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    parts.concat()
}

type Key = [[i64; 3]; 3];

/// The corners rotated so the smallest comes first (same triangle, same winding = same key).
fn canon(k: Key) -> Key {
    let m = (0..3).min_by_key(|&i| k[i]).unwrap();
    [k[m], k[(m + 1) % 3], k[(m + 2) % 3]]
}

/// Snaps vertices to a grid of `q`, then drops degenerate triangles and duplicates of the
/// same triangle (same corners and winding).
fn weld(tris: Vec<Tri>, q: f32) -> Vec<Tri> {
    let snap = |v: Vec3| Vec3::new((v.x / q).round() * q, (v.y / q).round() * q, (v.z / q).round() * q);
    let key = |v: Vec3| [(v.x / q).round() as i64, (v.y / q).round() as i64, (v.z / q).round() as i64];
    let mut seen: std::collections::HashSet<Key> = Default::default();
    let mut out: Vec<Tri> = Vec::new();
    for mut t in tris {
        t.p = t.p.map(snap);
        let k = t.p.map(key);
        if k[0] == k[1] || k[1] == k[2] || k[0] == k[2] || area(&t) < 1e-7 {
            continue;
        }
        let fwd = canon(k);
        if seen.contains(&fwd) {
            continue;
        }
        // (The same triangle facing the other way is not dropped here: it may be the back of a
        // thin double-sided face. The ray test removes real inside faces.)
        seen.insert(fwd);
        out.push(t);
    }
    out
}

/// Returns the cleaned triangles. Off returns them unchanged.
pub fn simplify(tris: Vec<Tri>, level: Level) -> Vec<Tri> {
    if level == Level::Off {
        return tris;
    }
    let q = if level == Level::Aggressive { 0.05 } else { 0.0025 };
    let mut t = weld(remove_hidden(weld(tris, q), level == Level::Aggressive), q);
    if level == Level::Aggressive {
        // Slivers too small to see; never more than 0.1 % of the surface in total.
        let cap = surface_area(&t) * 0.001;
        let mut small: Vec<(f32, usize)> = t.iter().enumerate().map(|(i, x)| (area(x), i)).filter(|(a, _)| *a < 0.05).collect();
        small.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut sum, mut drop) = (0.0, std::collections::HashSet::new());
        for (a, i) in small {
            if sum + a > cap {
                break;
            }
            sum += a;
            drop.insert(i);
        }
        t = t.into_iter().enumerate().filter(|(i, _)| !drop.contains(i)).map(|(_, x)| x).collect();
    }
    t
}

/// Safety check: draws both meshes from the 6 axis directions into a depth buffer (`res` x `res`)
/// and counts the pixels whose coverage or depth differs. 0 = the outside looks identical.
pub fn view_diff(a: &[Tri], b: &[Tri], res: usize) -> usize {
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for p in a.iter().flat_map(|t| t.p) {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let size = (hi - lo).max_element().max(1e-3);
    let draw = |tris: &[Tri], ax: usize, sign: f32| -> Vec<f32> {
        let (u, v) = ((ax + 1) % 3, (ax + 2) % 3);
        let mut z = vec![f32::MIN; res * res];
        let s = (res - 2) as f32 / size;
        for t in tris.iter().filter(|t| opaque(t)) {
            let q = t.p.map(|p| Vec3::new((p[u] - lo[u]) * s + 1.0, (p[v] - lo[v]) * s + 1.0, p[ax] * sign));
            let d = (q[1].y - q[2].y) * (q[0].x - q[2].x) + (q[2].x - q[1].x) * (q[0].y - q[2].y);
            if d.abs() < 1e-9 {
                continue;
            }
            let (x0, x1) = (q.iter().map(|p| p.x).fold(f32::MAX, f32::min).max(0.0) as usize, (q.iter().map(|p| p.x).fold(f32::MIN, f32::max) as usize + 1).min(res - 1));
            let (y0, y1) = (q.iter().map(|p| p.y).fold(f32::MAX, f32::min).max(0.0) as usize, (q.iter().map(|p| p.y).fold(f32::MIN, f32::max) as usize + 1).min(res - 1));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let (gx, gy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let l0 = ((q[1].y - q[2].y) * (gx - q[2].x) + (q[2].x - q[1].x) * (gy - q[2].y)) / d;
                    let l1 = ((q[2].y - q[0].y) * (gx - q[2].x) + (q[0].x - q[2].x) * (gy - q[2].y)) / d;
                    let l2 = 1.0 - l0 - l1;
                    if l0 >= 0.0 && l1 >= 0.0 && l2 >= 0.0 {
                        let zz = l0 * q[0].z + l1 * q[1].z + l2 * q[2].z;
                        let at = &mut z[y * res + x];
                        *at = at.max(zz);
                    }
                }
            }
        }
        z
    };
    let mut bad = 0;
    for ax in 0..3 {
        for sign in [1.0, -1.0] {
            let (za, zb) = (draw(a, ax, sign), draw(b, ax, sign));
            // A pixel only counts when no neighbour in the other picture matches it: a seam a
            // thousandth of a unit wide may show or not, a missing face does not.
            let same = |p: f32, q: f32| (p == f32::MIN && q == f32::MIN) || (p != f32::MIN && q != f32::MIN && (p - q).abs() <= 0.2);
            let near = |buf: &[f32], x: usize, y: usize, z: f32| (y.saturating_sub(1)..=(y + 1).min(res - 1)).any(|yy| (x.saturating_sub(1)..=(x + 1).min(res - 1)).any(|xx| same(buf[yy * res + xx], z)));
            for y in 0..res {
                for x in 0..res {
                    if !near(&zb, x, y, za[y * res + x]) || !near(&za, x, y, zb[y * res + x]) {
                        bad += 1;
                    }
                }
            }
        }
    }
    bad
}

// ------------------------------------------------------------------ writers

pub const MM_PER_LDU: f32 = 0.4;

/// Wavefront OBJ + MTL text in millimetres, Y up (a 180 degree turn about X; LDraw Y points down).
/// One material per colour (Kd; d below 1 for transparent). `share` joins equal corners into one
/// `v` line (after `simplify`); otherwise there are 3 per triangle.
pub fn obj_text(tris: &[Tri], mtl_name: &str, share: bool) -> (String, String) {
    let mut obj = format!("# BrickCraft export, millimetres\nmtllib {mtl_name}\n");
    let mut mats: Vec<[u8; 4]> = Vec::new();
    let mut faces: Vec<Vec<[usize; 3]>> = Vec::new();
    let mut index: HashMap<[u32; 3], usize> = HashMap::new();
    let mut nv = 0;
    for t in tris {
        let m = mats.iter().position(|c| *c == t.col).unwrap_or_else(|| {
            mats.push(t.col);
            faces.push(Vec::new());
            mats.len() - 1
        });
        let mut f = [0; 3];
        for (k, v) in t.p.iter().enumerate() {
            let bits = v.to_array().map(f32::to_bits);
            f[k] = match index.get(&bits).filter(|_| share) {
                Some(&at) => at,
                None => {
                    let _ = writeln!(obj, "v {:.3} {:.3} {:.3}", v.x * MM_PER_LDU, -v.y * MM_PER_LDU, -v.z * MM_PER_LDU);
                    index.insert(bits, nv);
                    nv += 1;
                    nv - 1
                }
            };
        }
        faces[m].push(f);
    }
    for (m, list) in faces.iter().enumerate() {
        let _ = writeln!(obj, "usemtl c{m}");
        for f in list {
            let _ = writeln!(obj, "f {} {} {}", f[0] + 1, f[1] + 1, f[2] + 1);
        }
    }
    let mut mtl = String::new();
    for (k, c) in mats.iter().enumerate() {
        let _ = writeln!(mtl, "newmtl c{k}\nKd {:.3} {:.3} {:.3}\nd {:.3}\n", c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, c[3] as f32 / 255.0);
    }
    (obj, mtl)
}

/// Binary STL in millimetres, Z up. With `colour`, each triangle's 2 attribute bytes hold the
/// VisCAM / SolidView colour: bit 15 = valid, then 5 bits each of red (10-14), green (5-9),
/// blue (0-4). Some programs ignore it, and some (Materialise) read red and blue the other way.
pub fn stl_bytes(tris: &[Tri], colour: bool) -> Vec<u8> {
    // LDraw (x, y down, z) -> (x, z, -y): a proper rotation, so nothing is mirrored.
    let conv = |p: Vec3| Vec3::new(p.x, p.z, -p.y) * MM_PER_LDU;
    let mut out = vec![0u8; 80];
    out[..24].copy_from_slice(b"BrickCraft STL export mm");
    out.extend_from_slice(&(tris.len() as u32).to_le_bytes());
    for t in tris {
        let p = t.p.map(conv);
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        for v in [n, p[0], p[1], p[2]] {
            for k in 0..3 {
                out.extend_from_slice(&v[k].to_le_bytes());
            }
        }
        let a: u16 = if colour { 0x8000 | ((t.col[0] as u16 >> 3) << 10) | ((t.col[1] as u16 >> 3) << 5) | (t.col[2] as u16 >> 3) } else { 0 };
        out.extend_from_slice(&a.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box as 12 triangles, outward winding.
    fn cuboid(min: Vec3, max: Vec3, col: [u8; 4], flip_diag: bool) -> Vec<Tri> {
        let c = |x: usize, y: usize, z: usize| Vec3::new([min.x, max.x][x], [min.y, max.y][y], [min.z, max.z][z]);
        let quads = [
            [c(0, 0, 0), c(0, 1, 0), c(1, 1, 0), c(1, 0, 0)],
            [c(0, 0, 1), c(1, 0, 1), c(1, 1, 1), c(0, 1, 1)],
            [c(0, 0, 0), c(1, 0, 0), c(1, 0, 1), c(0, 0, 1)],
            [c(0, 1, 0), c(0, 1, 1), c(1, 1, 1), c(1, 1, 0)],
            [c(0, 0, 0), c(0, 0, 1), c(0, 1, 1), c(0, 1, 0)],
            [c(1, 0, 0), c(1, 1, 0), c(1, 1, 1), c(1, 0, 1)],
        ];
        let mut v = Vec::new();
        for q in quads {
            let (a, b) = if flip_diag { ([q[1], q[2], q[3]], [q[1], q[3], q[0]]) } else { ([q[0], q[1], q[2]], [q[0], q[2], q[3]]) };
            v.push(Tri { p: a, col });
            v.push(Tri { p: b, col });
        }
        v
    }

    #[test]
    fn two_stacked_bricks_drop_the_interface_triangles() {
        let mut t = cuboid(Vec3::ZERO, Vec3::new(20.0, 8.0, 20.0), RED, false);
        t.extend(cuboid(Vec3::new(0.0, 8.0, 0.0), Vec3::new(20.0, 16.0, 20.0), RED, true));
        let area0 = surface_area(&t);
        let s = simplify(t, Level::Normal);
        assert_eq!(s.len(), 20);
        assert!((surface_area(&s) - (area0 - 800.0)).abs() < 0.5);
    }

    fn bounds(t: &[Tri]) -> (Vec3, Vec3) {
        let (mut a, mut b) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for x in t.iter().flat_map(|t| t.p) {
            a = a.min(x);
            b = b.max(x);
        }
        (a, b)
    }

    const RED: [u8; 4] = [200, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 200, 255];

    #[test]
    fn stacked_boxes_lose_the_shared_faces() {
        let mut t = cuboid(Vec3::ZERO, Vec3::new(20.0, 8.0, 20.0), RED, false);
        // The top box covers only half of the lower one and is triangulated differently.
        t.extend(cuboid(Vec3::new(0.0, 8.0, 0.0), Vec3::new(20.0, 16.0, 10.0), BLUE, true));
        let before = t.len();
        let area0 = surface_area(&t);
        let s = simplify(t, Level::Normal);
        // The upper box's bottom (200) is gone; the half-covered top of the lower box stays whole
        // (never cut into many pieces), so nothing visible is lost and the count never grows.
        let a = surface_area(&s);
        assert!(a <= area0 - 200.0 + 0.5 && a >= area0 - 600.0 - 0.5, "{a} vs {area0}");
        assert!(s.len() < before);
        assert_eq!(bounds(&s), (Vec3::ZERO, Vec3::new(20.0, 16.0, 20.0)));
    }

    #[test]
    fn single_box_keeps_its_surface() {
        let t = cuboid(Vec3::ZERO, Vec3::new(20.0, 24.0, 40.0), RED, false);
        for l in [Level::Normal, Level::Aggressive] {
            let s = simplify(t.clone(), l);
            assert_eq!(s.len(), t.len());
            assert!((surface_area(&s) - surface_area(&t)).abs() < 0.01);
            assert_eq!(bounds(&s), bounds(&t));
        }
    }

    #[test]
    fn sealed_cavity_goes_but_transparent_stays() {
        let mut t = cuboid(Vec3::ZERO, Vec3::splat(30.0), RED, false);
        let mut hole = cuboid(Vec3::splat(10.0), Vec3::splat(20.0), RED, false);
        for x in &mut hole {
            x.p.reverse();
        }
        t.extend(hole);
        assert_eq!(simplify(t.clone(), Level::Normal).len(), 12);
        for x in &mut t[12..] {
            x.col = [255, 255, 0, 120];
        }
        assert_eq!(simplify(t, Level::Normal).len(), 24);
    }

    #[test]
    fn obj_and_stl_carry_colour() {
        let mut t = cuboid(Vec3::ZERO, Vec3::splat(10.0), RED, false);
        t.extend(cuboid(Vec3::new(20.0, 0.0, 0.0), Vec3::new(30.0, 10.0, 10.0), [0, 0, 200, 128], false));
        let (obj, mtl) = obj_text(&t, "m.mtl", false);
        assert_eq!(mtl.matches("newmtl").count(), 2);
        assert!(mtl.contains("Kd 0.784 0.000 0.000") && mtl.contains("d 0.502"));
        assert!(obj.contains("usemtl c0") && obj.contains("usemtl c1") && obj.contains("mtllib m.mtl"));
        assert_eq!(obj.lines().filter(|l| l.starts_with("v ")).count(), 72);
        assert_eq!(obj_text(&simplify(t.clone(), Level::Normal), "m.mtl", true).0.lines().filter(|l| l.starts_with("v ")).count(), 16);
        let s = stl_bytes(&t, true);
        assert_eq!(s.len(), 84 + 50 * 24);
        assert_eq!(u16::from_le_bytes([s[84 + 48], s[84 + 49]]), 0x8000 | (25 << 10));
        assert_eq!(u16::from_le_bytes([s[84 + 50 * 12 + 48], s[84 + 50 * 12 + 49]]), 0x8000 | 25);
        assert_eq!(stl_bytes(&t, false)[84 + 48..84 + 50], [0, 0]);
    }
}
