//! Surroundings for the photo-real render: real 3D geometry around the model that it reflects
//! and that lights it. Built in: a showroom (plank floor, brick walls with steel pillars, a dark
//! ceiling with light panels, a window), sized to the model; endless stud and Technic plates; a
//! brick forest by day or night. The person's own: an OBJ file
//! (with its MTL colours), placed with its floor under the model and scaled to the room size.

use super::Material;
use glam::Vec3;
use std::path::Path;

/// One triangle of the surroundings with its surface.
pub type EnvTri = ([Vec3; 3], Material);

#[derive(Clone, Debug, PartialEq)]
pub enum Surround {
    /// The lighting's own backdrop (no geometry).
    None,
    Showroom,
    /// An endless studded plate in this colour (sRGB).
    Studs([u8; 3]),
    /// An endless Technic floor with pin holes in this colour (sRGB).
    Technic([u8; 3]),
    /// A brick-built forest on a green plate; `true` = at night.
    Forest(bool),
    /// An OBJ file, scaled by `size` (1 = as wide as the showroom).
    Custom(std::path::PathBuf, f32),
}

/// The plate colours the floors start with: LEGO Green and Light Bluish Grey.
pub const STUD_GREEN: [u8; 3] = [0x23, 0x78, 0x41];
pub const TECHNIC_GREY: [u8; 3] = [0xA0, 0xA5, 0xA9];

impl Surround {
    /// The triangles around a model between `lo` and `hi` (the endless plates are not
    /// triangles: see `ground`).
    pub fn tris(&self, lo: Vec3, hi: Vec3) -> Result<Vec<EnvTri>, String> {
        Ok(match self {
            Surround::None | Surround::Studs(_) | Surround::Technic(_) => Vec::new(),
            Surround::Showroom => showroom(lo, hi),
            Surround::Forest(night) => forest(lo, hi, *night),
            Surround::Custom(p, s) => load_obj(p, *s, lo, hi)?,
        })
    }

    /// The endless plate under a model between `lo` and `hi`, if these surroundings have one.
    pub fn ground(&self, lo: Vec3, hi: Vec3) -> Option<Ground> {
        let (holes, c) = match self {
            Surround::Studs(c) => (false, *c),
            Surround::Technic(c) => (true, *c),
            Surround::Forest(night) => (false, if *night { [0x18, 0x46, 0x32] } else { STUD_GREEN }),
            _ => return None,
        };
        let (ox, oz) = grid(lo, hi);
        let k = if matches!(self, Surround::Forest(true)) { 0.45 } else { 1.0 };
        Some(Ground { holes, y: hi.y, ox, oz, albedo: Vec3::new(lin(c[0]), lin(c[1]), lin(c[2])) * k })
    }

    /// Both, for the renderer (a broken OBJ gives no triangles).
    pub fn build(&self, lo: Vec3, hi: Vec3) -> (Vec<EnvTri>, Option<Ground>) {
        (self.tris(lo, hi).unwrap_or_default(), self.ground(lo, hi))
    }

    /// A short name that changes when the surroundings do (the scene cache key).
    pub fn key(&self) -> String {
        match self {
            Surround::None => String::new(),
            Surround::Custom(p, s) => format!("{}@{s}", p.display()),
            other => format!("{other:?}"),
        }
    }
}

fn lin(v: u8) -> f32 {
    let v = v as f32 / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn plastic(c: [u8; 3], k: f32) -> Material {
    Material::surround([lin(c[0]) * k, lin(c[1]) * k, lin(c[2]) * k], 0.3, 0.05, [0.0; 3])
}

/// The stud grid's corner: the model's own edge, so the plate's studs line up with its bricks.
fn grid(lo: Vec3, hi: Vec3) -> (f32, f32) {
    let ox = lo.x + 10.0 + ((hi.x - lo.x) / 40.0).floor() * 20.0;
    let oz = lo.z + 10.0 + ((hi.z - lo.z) / 40.0).floor() * 20.0;
    (ox, oz)
}

/// An endless plate with its top at `y` (y down): studs (radius 6, 4 high) or Technic pin
/// holes (radius 6, 16 deep) every 20 LDU around (ox, oz). The renderer intersects it as a
/// pattern, so it goes on to the horizon without triangles. trace.wgsl has the same test.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    pub holes: bool,
    pub y: f32,
    pub ox: f32,
    pub oz: f32,
    /// Linear colour.
    pub albedo: Vec3,
}

const R: f32 = 6.0;
const STUD_H: f32 = 4.0;
const HOLE_D: f32 = 16.0;
/// Cells a grazing ray walks through the studs' layer before it counts as hitting the plate.
const STEPS: i32 = 48;

impl Ground {
    fn cell(&self, x: f32, z: f32) -> (f32, f32) {
        (self.ox + ((x - self.ox) / 20.0).round() * 20.0, self.oz + ((z - self.oz) / 20.0).round() * 20.0)
    }

    /// The ray's crossings of the upright circle (radius R) round (cx, cz): (enter, leave).
    fn circle(o: Vec3, d: Vec3, cx: f32, cz: f32) -> Option<(f32, f32)> {
        let (px, pz) = (o.x - cx, o.z - cz);
        let a = d.x * d.x + d.z * d.z;
        if a < 1e-12 {
            return if px * px + pz * pz < R * R { Some((f32::MIN, f32::MAX)) } else { None };
        }
        let b = px * d.x + pz * d.z;
        let c = px * px + pz * pz - R * R;
        let disc = b * b - a * c;
        if disc < 0.0 {
            return None;
        }
        let q = disc.sqrt();
        Some(((-b - q) / a, (-b + q) / a))
    }

    /// The nearest hit closer than `tmax`: distance, normal (towards the ray) and how much of
    /// the plate's colour shows (less deep in a hole).
    pub fn hit(&self, o: Vec3, d: Vec3, tmax: f32) -> Option<(f32, Vec3, f32)> {
        let up = Vec3::new(0.0, -1.0, 0.0);
        let y = self.y;
        if self.holes {
            // Starting inside a hole (a ray bouncing off its wall or floor)?
            let (cx, cz) = self.cell(o.x, o.z);
            let inside = o.y > y - 1e-3 && o.y < y + HOLE_D && (o.x - cx).powi(2) + (o.z - cz).powi(2) < R * R;
            let (t0, cx, cz) = if inside {
                (0.0, cx, cz)
            } else {
                if d.y <= 1e-6 || o.y >= y {
                    return None;
                }
                let t = (y - o.y) / d.y;
                if t <= 1e-3 || t >= tmax {
                    return None;
                }
                let p = o + d * t;
                let (cx, cz) = self.cell(p.x, p.z);
                if (p.x - cx).powi(2) + (p.z - cz).powi(2) >= R * R {
                    return Some((t, up, 1.0));
                }
                (t, cx, cz)
            };
            // In the hole: its floor, or its wall where the ray leaves the circle.
            let leave = Self::circle(o, d, cx, cz).map(|c| c.1).unwrap_or(f32::MAX);
            let floor = if d.y > 1e-6 { (y + HOLE_D - o.y) / d.y } else { f32::MAX };
            if floor <= leave && floor > t0.max(1e-3) && floor < tmax {
                return Some((floor, up, 0.08));
            }
            if leave > t0.max(1e-3) && leave < tmax {
                let p = o + d * leave;
                if p.y > y && p.y < y + HOLE_D {
                    let n = Vec3::new(cx - p.x, 0.0, cz - p.z).normalize_or(up);
                    return Some((leave, n, 0.25 + 0.5 * (y + HOLE_D - p.y) / HOLE_D));
                }
            }
            return None;
        }
        // Studs: walk the cells the ray crosses inside the studs' layer, nearest first.
        let top = y - STUD_H;
        let plate = if d.y > 1e-6 && o.y < y { Some((y - o.y) / d.y).filter(|t| *t > 1e-3 && *t < tmax) } else { None };
        let (ta, tb) = if d.y.abs() < 1e-6 {
            if o.y > top && o.y < y { (0.0, f32::MAX) } else { return None }
        } else {
            let (t1, t2) = ((top - o.y) / d.y, (y - o.y) / d.y);
            (t1.min(t2).max(1e-3), t1.max(t2).min(tmax))
        };
        if ta >= tb {
            return plate.map(|t| (t, up, 1.0));
        }
        let p = o + d * ta;
        let (mut cx, mut cz) = self.cell(p.x, p.z);
        let (sx, sz) = (if d.x > 0.0 { 20.0 } else { -20.0 }, if d.z > 0.0 { 20.0 } else { -20.0 });
        for _ in 0..STEPS {
            if let Some((t_in, _)) = Self::circle(o, d, cx, cz) {
                // The top of the stud, or its side.
                if d.y > 1e-6 && o.y < top {
                    let t = (top - o.y) / d.y;
                    let q = o + d * t;
                    if t > 1e-3 && t < tmax && (q.x - cx).powi(2) + (q.z - cz).powi(2) < R * R {
                        return Some((t, up, 1.0));
                    }
                }
                if t_in > 1e-3 && t_in < tmax {
                    let q = o + d * t_in;
                    if q.y > top && q.y < y {
                        return Some((t_in, Vec3::new(q.x - cx, 0.0, q.z - cz).normalize_or(up), 1.0));
                    }
                }
            }
            // On to the next cell: whichever cell edge the ray reaches first.
            let ex = if d.x.abs() > 1e-9 { (cx + sx / 2.0 - o.x) / d.x } else { f32::MAX };
            let ez = if d.z.abs() > 1e-9 { (cz + sz / 2.0 - o.z) / d.z } else { f32::MAX };
            if ex.min(ez) > tb {
                break;
            }
            if ex < ez { cx += sx } else { cz += sz }
        }
        plate.map(|t| (t, up, 1.0))
    }
}

/// A forest of brick-built trees on a green studded plate, around a model between `lo` and
/// `hi`, by day or (with a moon and fireflies) at night.
pub fn forest(lo: Vec3, hi: Vec3, night: bool) -> Vec<EnvTri> {
    let (mid, half, _) = room(lo, hi);
    let y0 = mid.y;
    let mut out = Vec::new();
    let k = if night { 0.45 } else { 1.0 };
    let trunk = plastic([0x58, 0x2A, 0x12], k);
    let leaves = [plastic([0x23, 0x78, 0x41], k), plastic([0x18, 0x46, 0x32], k), plastic([0xBB, 0xE9, 0x0B], k * 0.8), plastic([0x4B, 0x9F, 0x4A], k)];
    // Trees in a wide ring, clear of the model and the space the camera usually looks through.
    let (inner, outer) = (half * 0.7, half * 2.6);
    let mut placed = 0;
    let mut t = 0;
    while placed < 170 && t < 800 {
        t += 1;
        let a = hash(t, 1) * std::f32::consts::TAU;
        // More trees further out, where the ring is bigger.
        let d = inner + (outer - inner) * hash(t, 2).sqrt();
        let (x, z) = (mid.x + d * a.cos(), mid.z + d * a.sin());
        let s = 0.8 + 0.8 * hash(t, 3);
        let snap = |v: f32| (v / 20.0).round() * 20.0;
        let (x, z) = (snap(x), snap(z));
        let leaf = leaves[(hash(t, 4) * 3.99) as usize];
        if hash(t, 5) < 0.7 {
            // A pine: a 2x2 trunk six bricks high, then 8x8, 6x6, 4x4 and 2x2 layers.
            let th = (6.0 * s).round() * 24.0;
            cube(&mut out, Vec3::new(x - 20.0, y0 - th, z - 20.0), Vec3::new(x + 20.0, y0, z + 20.0), trunk);
            let mut y = y0 - th + 24.0;
            for w in [80.0, 60.0, 40.0, 20.0] {
                let h = 48.0 * s.round().max(1.0);
                cube(&mut out, Vec3::new(x - w, y - h, z - w), Vec3::new(x + w, y, z + w), leaf);
                y -= h;
            }
        } else {
            // A round tree: a short trunk under a wide crown, and a bush.
            let th = (4.0 * s).round() * 24.0;
            cube(&mut out, Vec3::new(x - 20.0, y0 - th, z - 20.0), Vec3::new(x + 20.0, y0, z + 20.0), trunk);
            let w = 60.0 * s;
            cube(&mut out, Vec3::new(x - w, y0 - th - 2.0 * w, z - w), Vec3::new(x + w, y0 - th, z + w), leaf);
            cube(&mut out, Vec3::new(x - w * 0.6, y0 - th - 2.5 * w, z - w * 0.6), Vec3::new(x + w * 0.6, y0 - th - 2.0 * w, z + w * 0.6), leaf);
            cube(&mut out, Vec3::new(x + 30.0, y0 - 40.0, z - 30.0), Vec3::new(x + 90.0, y0, z + 30.0), leaves[1]);
        }
        placed += 1;
    }
    if night {
        // A big moon low in the sky and fireflies among the trees.
        let moon = Material::surround([0.9, 0.92, 1.0], 1.0, 0.0, [3.0, 3.1, 3.4]);
        let (mx, mz, my, mr) = (mid.x - half * 4.0, mid.z + half * 6.0, y0 - half * 3.0, half * 0.5);
        for k in 0..16 {
            let a = |k: usize| k as f32 / 16.0 * std::f32::consts::TAU;
            let p = |k: usize| Vec3::new(mx + mr * a(k).cos(), my + mr * a(k).sin(), mz);
            out.push(([Vec3::new(mx, my, mz), p(k), p(k + 1)], moon));
        }
        let glow = Material::surround([1.0, 1.0, 0.6], 1.0, 0.0, [6.0, 6.0, 2.0]);
        for f in 0..40 {
            let a = hash(f, 11) * std::f32::consts::TAU;
            let d = half * (0.5 + 1.5 * hash(f, 12));
            let p = Vec3::new(mid.x + d * a.cos(), y0 - 20.0 - 160.0 * hash(f, 13), mid.z + d * a.sin());
            cube(&mut out, p - Vec3::splat(1.5), p + Vec3::splat(1.5), glow);
        }
    }
    out
}

fn quad(out: &mut Vec<EnvTri>, a: Vec3, b: Vec3, c: Vec3, d: Vec3, m: Material) {
    out.push(([a, b, c], m));
    out.push(([a, c, d], m));
}

/// An axis-aligned box (all six faces).
fn cube(out: &mut Vec<EnvTri>, lo: Vec3, hi: Vec3, m: Material) {
    let p = |x: bool, y: bool, z: bool| Vec3::new(if x { hi.x } else { lo.x }, if y { hi.y } else { lo.y }, if z { hi.z } else { lo.z });
    quad(out, p(false, false, false), p(true, false, false), p(true, true, false), p(false, true, false), m);
    quad(out, p(false, false, true), p(false, true, true), p(true, true, true), p(true, false, true), m);
    quad(out, p(false, false, false), p(false, true, false), p(false, true, true), p(false, false, true), m);
    quad(out, p(true, false, false), p(true, false, true), p(true, true, true), p(true, true, false), m);
    quad(out, p(false, false, false), p(false, false, true), p(true, false, true), p(true, false, false), m);
    quad(out, p(false, true, false), p(true, true, false), p(true, true, true), p(false, true, true), m);
}

fn hash(a: i32, b: i32) -> f32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

/// The room's half width and height for a model between `lo` and `hi` (LDU, y down).
fn room(lo: Vec3, hi: Vec3) -> (Vec3, f32, f32) {
    let ext = (hi.x - lo.x).max(hi.z - lo.z).max(200.0);
    let half = ext * 3.2;
    (Vec3::new((lo.x + hi.x) / 2.0, hi.y, (lo.z + hi.z) / 2.0), half, half * 0.8)
}

/// The showroom around a model between `lo` and `hi`.
pub fn showroom(lo: Vec3, hi: Vec3) -> Vec<EnvTri> {
    let (c, half, height) = room(lo, hi);
    let y0 = c.y; // floor (y down)
    let top = y0 - height;
    let mut out = Vec::new();
    // Plank floor: strips across, each cut into boards of slightly different wood.
    let woods = [[0.36, 0.19, 0.08], [0.45, 0.25, 0.11], [0.30, 0.16, 0.07], [0.40, 0.23, 0.10]];
    let plank = (half * 0.06).max(12.0);
    let board = plank * 7.0;
    let rows = (2.0 * half / plank).ceil() as i32;
    for r in 0..rows {
        let z0 = c.z - half + r as f32 * plank;
        let z1 = (z0 + plank).min(c.z + half);
        let shift = hash(r, 7) * board;
        let mut x = c.x - half - shift;
        let mut k = 0;
        while x < c.x + half {
            let (xa, xb) = (x.max(c.x - half), (x + board).min(c.x + half));
            if xb > xa {
                let w = woods[(hash(r, k) * 3.99) as usize];
                let shade = 0.85 + 0.3 * hash(k, r);
                let m = Material::surround([w[0] * shade, w[1] * shade, w[2] * shade], 0.12, 0.05, [0.0; 3]);
                quad(&mut out, Vec3::new(xa, y0, z0), Vec3::new(xa, y0, z1), Vec3::new(xb, y0, z1), Vec3::new(xb, y0, z0), m);
            }
            x += board;
            k += 1;
        }
    }
    // Brick walls with a grey band at the top, steel pillars, a dark ceiling.
    let brick = Material::surround([0.30, 0.13, 0.08], 1.0, 0.0, [0.0; 3]);
    let band = Material::surround([0.32, 0.32, 0.33], 0.5, 0.03, [0.0; 3]);
    let steel = Material::surround([0.12, 0.13, 0.14], 0.3, 0.06, [0.0; 3]);
    let ceiling = Material::surround([0.05, 0.05, 0.055], 1.0, 0.0, [0.0; 3]);
    let (x0, x1, z0, z1) = (c.x - half, c.x + half, c.z - half, c.z + half);
    let ymid = top + height * 0.18;
    for (a, b) in [(Vec3::new(x0, 0.0, z0), Vec3::new(x1, 0.0, z0)), (Vec3::new(x1, 0.0, z0), Vec3::new(x1, 0.0, z1)), (Vec3::new(x1, 0.0, z1), Vec3::new(x0, 0.0, z1)), (Vec3::new(x0, 0.0, z1), Vec3::new(x0, 0.0, z0))] {
        let at = |p: Vec3, y: f32| Vec3::new(p.x, y, p.z);
        quad(&mut out, at(a, y0), at(b, y0), at(b, ymid), at(a, ymid), brick);
        quad(&mut out, at(a, ymid), at(b, ymid), at(b, top), at(a, top), band);
        for k in 1..6 {
            let t = k as f32 / 6.0;
            let p = a + (b - a) * t;
            let w = half * 0.025;
            cube(&mut out, Vec3::new(p.x - w, top, p.z - w), Vec3::new(p.x + w, y0, p.z + w), steel);
        }
    }
    quad(&mut out, Vec3::new(x0, top, z0), Vec3::new(x0, top, z1), Vec3::new(x1, top, z1), Vec3::new(x1, top, z0), ceiling);
    // Light panels in the ceiling and a bright window on the back wall.
    let panel = Material::surround([0.9, 0.9, 0.9], 1.0, 0.0, [2.6, 2.6, 2.5]);
    let (pw, pd) = (half * 0.22, half * 0.11);
    for i in 0..4 {
        for j in 0..3 {
            let px = x0 + (i as f32 + 0.5) * 2.0 * half / 4.0;
            let pz = z0 + (j as f32 + 0.5) * 2.0 * half / 3.0;
            let y = top + 0.5;
            quad(&mut out, Vec3::new(px - pw, y, pz - pd), Vec3::new(px + pw, y, pz - pd), Vec3::new(px + pw, y, pz + pd), Vec3::new(px - pw, y, pz + pd), panel);
        }
    }
    let window = Material::surround([0.8, 0.9, 1.0], 1.0, 0.0, [1.4, 1.6, 1.8]);
    let (wx, ww, wy0, wy1) = (c.x - half * 0.55, half * 0.18, y0 - height * 0.1, y0 - height * 0.55);
    quad(&mut out, Vec3::new(wx - ww, wy0, z1 - 0.5), Vec3::new(wx + ww, wy0, z1 - 0.5), Vec3::new(wx + ww, wy1, z1 - 0.5), Vec3::new(wx - ww, wy1, z1 - 0.5), window);
    out
}

/// The person's own surroundings from an OBJ file (with its MTL colours; y up in the file),
/// standing on the model's floor, centred on it, `size` times as wide as the showroom.
pub fn load_obj(path: &Path, size: f32, lo: Vec3, hi: Vec3) -> Result<Vec<EnvTri>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut colours: std::collections::HashMap<String, ([f32; 3], [f32; 3])> = Default::default();
    for line in text.lines() {
        if let Some(lib) = line.trim().strip_prefix("mtllib ") {
            if let Ok(mtl) = std::fs::read_to_string(path.with_file_name(lib.trim())) {
                let mut cur = String::new();
                for l in mtl.lines() {
                    let t: Vec<&str> = l.split_whitespace().collect();
                    let f = |i: usize| t.get(i).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                    match t.first().copied() {
                        Some("newmtl") => cur = t.get(1).unwrap_or(&"").to_string(),
                        Some("Kd") => colours.entry(cur.clone()).or_insert(([0.7; 3], [0.0; 3])).0 = [f(1), f(2), f(3)],
                        Some("Ke") => colours.entry(cur.clone()).or_insert(([0.7; 3], [0.0; 3])).1 = [f(1), f(2), f(3)],
                        _ => {}
                    }
                }
            }
        }
    }
    let mut verts: Vec<Vec3> = Vec::new();
    let mut faces: Vec<([Vec3; 3], ([f32; 3], [f32; 3]))> = Vec::new();
    let mut cur = ([0.7f32; 3], [0.0f32; 3]);
    for line in text.lines() {
        let t: Vec<&str> = line.split_whitespace().collect();
        match t.first().copied() {
            Some("v") if t.len() >= 4 => verts.push(Vec3::new(t[1].parse().unwrap_or(0.0), t[2].parse().unwrap_or(0.0), t[3].parse().unwrap_or(0.0))),
            Some("usemtl") => cur = colours.get(t.get(1).copied().unwrap_or("")).copied().unwrap_or(([0.7; 3], [0.0; 3])),
            Some("f") if t.len() >= 4 => {
                let idx: Vec<usize> = t[1..]
                    .iter()
                    .filter_map(|v| v.split('/').next()?.parse::<i64>().ok())
                    .filter_map(|i| if i < 0 { (verts.len() as i64 + i).try_into().ok() } else { (i as usize).checked_sub(1) })
                    .collect();
                for k in 1..idx.len().saturating_sub(1) {
                    if let (Some(a), Some(b), Some(c)) = (verts.get(idx[0]), verts.get(idx[k]), verts.get(idx[k + 1])) {
                        faces.push(([*a, *b, *c], cur));
                    }
                }
            }
            _ => {}
        }
    }
    if faces.is_empty() {
        return Err(format!("{} has no faces", path.display()));
    }
    let (mut elo, mut ehi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for (f, _) in &faces {
        for p in f {
            elo = elo.min(*p);
            ehi = ehi.max(*p);
        }
    }
    let (c, half, _) = room(lo, hi);
    let wide = (ehi.x - elo.x).max(ehi.z - elo.z).max(1e-3);
    let k = 2.0 * half * size.clamp(0.05, 20.0) / wide;
    let mid = (elo + ehi) / 2.0;
    // OBJ is y up, LDraw y down: flip y; the file's floor (its lowest point) goes on the model's.
    let place = |p: Vec3| Vec3::new(c.x + (p.x - mid.x) * k, c.y - (p.y - elo.y) * k, c.z + (p.z - mid.z) * k);
    let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    Ok(faces
        .into_iter()
        .map(|(f, (kd, ke))| (f.map(place), Material::surround([lin(kd[0]), lin(kd[1]), lin(kd[2])], 0.8, 0.03, [ke[0] * 2.0, ke[1] * 2.0, ke[2] * 2.0])))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn showroom_surrounds_the_model() {
        let (lo, hi) = (Vec3::new(-40.0, -48.0, -20.0), Vec3::new(40.0, 0.0, 20.0));
        let tris = showroom(lo, hi);
        assert!(tris.len() > 500);
        let floor_y = tris.iter().flat_map(|t| t.0).map(|p| p.y).fold(f32::MIN, f32::max);
        assert!((floor_y - hi.y).abs() < 1e-3, "the floor is under the model");
        assert!(tris.iter().any(|t| t.1.emit != Vec3::ZERO), "it has lights");
    }

    #[test]
    fn endless_plates_are_hit_where_they_should_be() {
        let (lo, hi) = (Vec3::new(-40.0, -48.0, -20.0), Vec3::new(40.0, 0.0, 20.0));
        let studs = Surround::Studs(STUD_GREEN).ground(lo, hi).unwrap();
        assert_eq!(studs.y, hi.y);
        // The studs line up with the model's edge (lo + 10).
        assert!(((studs.ox - lo.x - 10.0) / 20.0).fract().abs() < 1e-4);
        let down = Vec3::new(0.0, 1.0, 0.0);
        let (cx, cz) = (studs.ox + 20.0 * 30.0, studs.oz - 20.0 * 50.0);
        // Straight down onto a stud far away: its top, 4 above the plate. Between studs: the plate.
        let t = studs.hit(Vec3::new(cx, -100.0, cz), down, f32::MAX).unwrap().0;
        assert!((t - 96.0).abs() < 1e-3, "{t}");
        let t = studs.hit(Vec3::new(cx + 10.0, -100.0, cz + 10.0), down, f32::MAX).unwrap().0;
        assert!((t - 100.0).abs() < 1e-3, "{t}");
        // Sideways, just above the plate: the side of the next stud, facing the ray.
        let (t, n, _) = studs.hit(Vec3::new(cx - 15.0, -2.0, cz), Vec3::X, f32::MAX).unwrap();
        assert!((t - 9.0).abs() < 1e-3 && n.x < -0.99, "{t} {n}");
        // Looking up from above, nothing.
        assert!(studs.hit(Vec3::new(cx, -100.0, cz), -down, f32::MAX).is_none());

        let holes = Surround::Technic(TECHNIC_GREY).ground(lo, hi).unwrap();
        let (hx, hz) = (holes.ox - 20.0 * 70.0, holes.oz);
        // Down into a hole: its dark floor 16 below. Beside it: the plate.
        let (t, _, shade) = holes.hit(Vec3::new(hx, -100.0, hz), down, f32::MAX).unwrap();
        assert!((t - 116.0).abs() < 1e-3 && shade < 0.2, "{t}");
        let t = holes.hit(Vec3::new(hx + 9.0, -100.0, hz), down, f32::MAX).unwrap().0;
        assert!((t - 100.0).abs() < 1e-3);
        // Slanting into a hole: its wall, facing back into the hole.
        let d = Vec3::new(1.0, 1.0, 0.0).normalize();
        let (t, n, _) = holes.hit(Vec3::new(hx - 100.0, -100.0, hz), d, f32::MAX).unwrap();
        let p = Vec3::new(hx - 100.0, -100.0, hz) + d * t;
        assert!((p.x - (hx + 6.0)).abs() < 1e-2 && p.y > 0.0 && n.x < -0.99, "{p} {n}");
        // Bouncing off the hole's floor, back up and out.
        assert!(holes.hit(Vec3::new(hx, 15.9, hz), -down, f32::MAX).is_none());

        // The forest stands on a green plate; at night it has its own lights, by day none.
        assert!(Surround::Forest(false).ground(lo, hi).is_some());
        assert!(forest(lo, hi, true).iter().any(|t| t.1.emit != Vec3::ZERO));
        assert!(forest(lo, hi, false).iter().all(|t| t.1.emit == Vec3::ZERO));
    }

    #[test]
    fn obj_is_read_with_colours() {
        let dir = std::env::temp_dir().join(format!("bc-env-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("r.mtl"), "newmtl red\nKd 1 0 0\n").unwrap();
        std::fs::write(dir.join("r.obj"), "mtllib r.mtl\nv 0 0 0\nv 10 0 0\nv 10 0 10\nv 0 0 10\nusemtl red\nf 1 2 3 4\n").unwrap();
        let t = load_obj(&dir.join("r.obj"), 1.0, Vec3::splat(-20.0), Vec3::splat(20.0)).unwrap();
        assert_eq!(t.len(), 2);
        assert!(t[0].1.albedo.x > 0.9 && t[0].1.albedo.y < 0.01);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
