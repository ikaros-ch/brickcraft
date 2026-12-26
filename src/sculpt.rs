//! File > Import > 3D model (OBJ, STL) as bricks: Studio's sculpture import, rebuilt from
//! Studio (`Import3DModel::Voxelize`, `Import3DModelDialog`).
//!
//! What follows Studio:
//! - the grid: `size + 2` cells across the wider of the two flat axes, the up axis divided by
//!   1.2 first so one cell is one 1x1 brick (20 x 24 x 20 LDU), a one-cell border, the model
//!   centred;
//! - the surface: each triangle is sampled on a 2-per-cell grid along its edges and every
//!   sample's rounded cell is marked surface;
//! - the inside: cells reachable from a corner through empty cells are outside; empty cells
//!   within `skin` cells (straight-line distance) of the surface are filled, the rest stays
//!   hollow. `skin = 0` keeps only the shell;
//! - the base: the lowest `base` layers are filled solid inside the shell;
//! - the parts: Studio's eleven bricks (3005 ... 3007); colours are the average texture
//!   colour of a brick's surface cells, matched to the nearest LDraw colour in CIE Lab, white
//!   when it has none; or one colour per layer from Studio's list [1, 15, 3, 2, 19, 20, 27, 13];
//! - one step per layer with parts when `steps` is on.
//!
//! Where BrickCraft differs (Studio's own merge, ~4000 IL instructions, is not rebuilt):
//! - merging is a greedy fill per layer, largest brick first, the long side alternating
//!   between X and Z from layer to layer so seams cross; a brick only spans cells whose
//!   surface colour matches, so merging never blurs the colours;
//! - each up-axis choice is a rotation (nothing is mirrored), and the model is set on the
//!   ground (Studio leaves it where its grid puts it);
//! - textures are sampled with true 3D barycentric UVs, and an OBJ material's flat `Kd`
//!   colour is used when it has no texture.

use crate::ldraw::*;
use glam::{Mat4, Vec2, Vec3};
use std::collections::HashMap;
use std::path::Path;

/// Studio's bricks: (file, long side, short side), as `OnClickImport` lists them.
pub const BRICKS: [(&str, u32, u32); 11] = [
    ("3005.dat", 1, 1),
    ("3004.dat", 2, 1),
    ("3622.dat", 3, 1),
    ("3010.dat", 4, 1),
    ("3009.dat", 6, 1),
    ("3008.dat", 8, 1),
    ("3003.dat", 2, 2),
    ("3002.dat", 3, 2),
    ("3001.dat", 4, 2),
    ("2456.dat", 6, 2),
    ("3007.dat", 8, 2),
];

/// `Import3DModelDialog.colorList`: the "colour by layer" cycle.
pub const LAYER_COLOURS: [u32; 8] = [1, 15, 3, 2, 19, 20, 27, 13];

/// Which axis of the file points up (Studio's UpDirection 0..5 picks the same six).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Up {
    PosX,
    PosY,
    PosZ,
    NegX,
    NegY,
    NegZ,
}

impl Up {
    pub const ALL: [Up; 6] = [Up::PosY, Up::PosZ, Up::PosX, Up::NegY, Up::NegZ, Up::NegX];
    pub fn label(self) -> &'static str {
        match self {
            Up::PosX => "+X",
            Up::PosY => "+Y",
            Up::PosZ => "+Z",
            Up::NegX => "-X",
            Up::NegY => "-Y",
            Up::NegZ => "-Z",
        }
    }
    pub fn parse(s: &str) -> Option<Up> {
        Up::ALL.into_iter().find(|u| u.label().eq_ignore_ascii_case(s.trim()))
    }
    /// The usual up axis of a file type: STL (3D printing, CAD) is Z up, OBJ is Y up.
    pub fn for_file(p: &Path) -> Up {
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("stl")) { Up::PosZ } else { Up::PosY }
    }
    /// A rotation taking this axis to +Y (right-handed, Y up).
    fn to_y_up(self, v: Vec3) -> Vec3 {
        match self {
            Up::PosY => v,
            Up::NegY => Vec3::new(v.x, -v.y, -v.z),
            Up::PosZ => Vec3::new(v.x, v.z, -v.y),
            Up::NegZ => Vec3::new(v.x, -v.z, v.y),
            Up::PosX => Vec3::new(-v.y, v.x, v.z),
            Up::NegX => Vec3::new(v.y, -v.x, v.z),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Opts {
    /// Cells (studs) across the wider flat side.
    pub size: u32,
    /// Wall thickness in cells; 0 = shell only.
    pub skin: u32,
    /// Solid layers at the bottom.
    pub base: u32,
    pub up: Up,
    pub merge: bool,
    /// Which of `BRICKS` (after 3005, which is always used) may be used when merging.
    pub use_brick: [bool; 11],
    pub layer_colours: bool,
    pub steps: bool,
    pub submodel: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { size: 32, skin: 2, base: 1, up: Up::PosY, merge: true, use_brick: [true; 11], layer_colours: false, steps: true, submodel: false }
    }
}

// ------------------------------------------------------------------ meshes

/// A triangle soup with an optional colour source per triangle.
#[derive(Default)]
pub struct Mesh {
    pub tris: Vec<[Vec3; 3]>,
    pub paint: Vec<Paint>,
    pub textures: Vec<image::RgbaImage>,
}

#[derive(Clone, Copy)]
pub enum Paint {
    None,
    Flat([f32; 3]),
    /// Texture index and the corners' UVs.
    Tex(usize, [Vec2; 3]),
}

impl Mesh {
    pub fn load(path: &Path) -> Result<Mesh, String> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let m = match ext.as_str() {
            "stl" => read_stl(&bytes)?,
            "obj" => read_obj(&String::from_utf8_lossy(&bytes), path.parent())?,
            _ => return Err("pick an .obj or .stl file".into()),
        };
        if m.tris.is_empty() {
            return Err("the file has no triangles".into());
        }
        Ok(m)
    }

    fn colour_at(&self, k: usize, w: [f32; 3]) -> Option<[f32; 3]> {
        match self.paint.get(k).copied().unwrap_or(Paint::None) {
            Paint::None => None,
            Paint::Flat(c) => Some(c),
            Paint::Tex(t, uv) => {
                let img = &self.textures[t];
                let p = uv[0] * w[0] + uv[1] * w[1] + uv[2] * w[2];
                let (u, v) = (p.x.rem_euclid(1.0), p.y.rem_euclid(1.0));
                let x = ((u * img.width() as f32) as u32).min(img.width() - 1);
                let y = (((1.0 - v) * img.height() as f32) as u32).min(img.height() - 1);
                let px = img.get_pixel(x, y).0;
                Some([px[0] as f32 / 255.0, px[1] as f32 / 255.0, px[2] as f32 / 255.0])
            }
        }
    }
}

fn read_stl(b: &[u8]) -> Result<Mesh, String> {
    let mut m = Mesh::default();
    // Binary: 80-byte header, count, 50 bytes per triangle. ASCII files start with "solid"
    // but some binary ones do too, so the size decides.
    let binary = b.len() >= 84 && {
        let n = u32::from_le_bytes([b[80], b[81], b[82], b[83]]) as usize;
        84 + n * 50 == b.len()
    };
    if binary {
        let n = u32::from_le_bytes([b[80], b[81], b[82], b[83]]) as usize;
        let f = |o: usize| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        for i in 0..n {
            let o = 84 + i * 50 + 12;
            let v = |k: usize| Vec3::new(f(o + k * 12), f(o + k * 12 + 4), f(o + k * 12 + 8));
            m.tris.push([v(0), v(1), v(2)]);
            m.paint.push(Paint::None);
        }
        return Ok(m);
    }
    let text = String::from_utf8_lossy(b);
    let mut cur = Vec::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        if it.next() == Some("vertex") {
            let n: Vec<f32> = it.filter_map(|s| s.parse().ok()).collect();
            if n.len() == 3 {
                cur.push(Vec3::new(n[0], n[1], n[2]));
            }
            if cur.len() == 3 {
                m.tris.push([cur[0], cur[1], cur[2]]);
                m.paint.push(Paint::None);
                cur.clear();
            }
        } else if line.trim_start().starts_with("endloop") {
            cur.clear();
        }
    }
    Ok(m)
}

fn read_obj(text: &str, dir: Option<&Path>) -> Result<Mesh, String> {
    let mut m = Mesh::default();
    let (mut v, mut vt): (Vec<Vec3>, Vec<Vec2>) = (Vec::new(), Vec::new());
    // material name -> paint source (texture index or flat colour)
    let mut mats: HashMap<String, (Option<usize>, Option<[f32; 3]>)> = HashMap::new();
    let mut cur: (Option<usize>, Option<[f32; 3]>) = (None, None);
    let idx = |s: &str, n: usize| -> Option<usize> {
        let i: i64 = s.parse().ok()?;
        let k = if i < 0 { n as i64 + i } else { i - 1 };
        (k >= 0 && (k as usize) < n).then_some(k as usize)
    };
    for line in text.lines() {
        let line = line.trim();
        let (key, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let nums = || rest.split_whitespace().filter_map(|s| s.parse::<f32>().ok()).collect::<Vec<_>>();
        match key {
            "v" => {
                let n = nums();
                if n.len() >= 3 {
                    v.push(Vec3::new(n[0], n[1], n[2]));
                }
            }
            "vt" => {
                let n = nums();
                if n.len() >= 2 {
                    vt.push(Vec2::new(n[0], n[1]));
                }
            }
            "mtllib" => {
                if let Some(d) = dir {
                    if let Ok(t) = std::fs::read_to_string(d.join(rest.trim())) {
                        read_mtl(&t, d, &mut mats, &mut m.textures);
                    }
                }
            }
            "usemtl" => cur = mats.get(rest.trim()).copied().unwrap_or((None, None)),
            "f" => {
                let corners: Vec<(usize, Option<usize>)> = rest
                    .split_whitespace()
                    .filter_map(|c| {
                        let mut p = c.split('/');
                        let vi = idx(p.next()?, v.len())?;
                        let ti = p.next().filter(|s| !s.is_empty()).and_then(|s| idx(s, vt.len()));
                        Some((vi, ti))
                    })
                    .collect();
                // A fan for polygons.
                for k in 1..corners.len().saturating_sub(1) {
                    let c = [corners[0], corners[k], corners[k + 1]];
                    m.tris.push([v[c[0].0], v[c[1].0], v[c[2].0]]);
                    m.paint.push(match (cur, c[0].1, c[1].1, c[2].1) {
                        ((Some(t), _), Some(a), Some(b), Some(d)) => Paint::Tex(t, [vt[a], vt[b], vt[d]]),
                        ((_, Some(col)), ..) => Paint::Flat(col),
                        _ => Paint::None,
                    });
                }
            }
            _ => {}
        }
    }
    Ok(m)
}

fn read_mtl(text: &str, dir: &Path, mats: &mut HashMap<String, (Option<usize>, Option<[f32; 3]>)>, textures: &mut Vec<image::RgbaImage>) {
    let mut name = String::new();
    for line in text.lines() {
        let line = line.trim();
        let (key, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        match key {
            "newmtl" => {
                name = rest.trim().to_string();
                mats.entry(name.clone()).or_insert((None, None));
            }
            "Kd" => {
                let n: Vec<f32> = rest.split_whitespace().filter_map(|s| s.parse().ok()).collect();
                if n.len() >= 3 {
                    if let Some(e) = mats.get_mut(&name) {
                        e.1 = Some([n[0], n[1], n[2]]);
                    }
                }
            }
            "map_Kd" => {
                // The file name is the last word (options like -s come first).
                let file = rest.split_whitespace().last().unwrap_or("");
                if let Ok(img) = image::open(dir.join(file)) {
                    textures.push(img.into_rgba8());
                    if let Some(e) = mats.get_mut(&name) {
                        e.0 = Some(textures.len() - 1);
                    }
                }
            }
            _ => {}
        }
    }
}

// ------------------------------------------------------------------ voxels

pub const EMPTY: u8 = 0;
pub const OUTSIDE: u8 = 1;
pub const SURFACE: u8 = 2;
pub const FILL: u8 = 3;

pub struct Grid {
    pub w: usize,
    pub h: usize,
    pub cells: Vec<u8>,
    /// Summed colour and sample count of painted surface cells.
    pub colour: HashMap<usize, ([f32; 3], u32)>,
}

impl Grid {
    pub fn at(&self, x: usize, y: usize, z: usize) -> usize {
        (y * self.w + z) * self.w + x
    }
    pub fn get(&self, x: usize, y: usize, z: usize) -> u8 {
        self.cells[self.at(x, y, z)]
    }
    pub fn solid(&self, x: usize, y: usize, z: usize) -> bool {
        matches!(self.get(x, y, z), SURFACE | FILL)
    }
    pub fn count_solid(&self) -> usize {
        self.cells.iter().filter(|c| matches!(**c, SURFACE | FILL)).count()
    }
}

/// Studio's `Import3DModel::Voxelize`, on a Y-up copy of the mesh.
pub fn voxelize(mesh: &Mesh, o: &Opts) -> Grid {
    let pts: Vec<[Vec3; 3]> = mesh.tris.iter().map(|t| t.map(|p| { let q = o.up.to_y_up(p); Vec3::new(q.x, q.y / 1.2, q.z) })).collect();
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for p in pts.iter().flatten() {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    let w = o.size.clamp(4, 256) as usize + 2;
    let ext = (hi.x - lo.x).max(hi.z - lo.z).max(1e-6);
    let scale = (w as f32 - 3.0) / ext;
    let h = ((hi.y - lo.y) * scale).ceil() as usize + 3;
    let dims = ((hi - lo) * scale).ceil();
    let off = Vec3::new(((w as i32 - dims.x as i32) / 2) as f32, 1.0, ((w as i32 - dims.z as i32) / 2) as f32);
    let mut g = Grid { w, h, cells: vec![EMPTY; w * w * h], colour: HashMap::new() };
    for (k, t) in pts.iter().enumerate() {
        let v = t.map(|p| (p - lo) * scale + off);
        let (mut e1, mut e2) = (v[1] - v[0], v[2] - v[0]);
        // The longer edge is walked in the outer loop (indices follow the swap, as in Studio).
        let swapped = e1.length() < e2.length();
        if swapped {
            std::mem::swap(&mut e1, &mut e2);
        }
        let n1 = 2 * (e1.length().ceil() as usize).max(1);
        for i in 0..=n1 {
            let t1 = i as f32 / n1 as f32;
            let d = (e2 - e1) * t1;
            let n2 = 2 * (d.length().ceil() as usize).max(1);
            for j in 0..=n2 {
                let s = j as f32 / n2 as f32;
                let q = v[0] + e1 * t1 + d * s;
                let (x, y, z) = (q.x.round(), q.y.round(), q.z.round());
                if x < 0.0 || y < 0.0 || z < 0.0 || x as usize >= w || y as usize >= h || z as usize >= w {
                    continue;
                }
                let at = g.at(x as usize, y as usize, z as usize);
                g.cells[at] = SURFACE;
                // q = v0 + e1·t1 + (e2 - e1)·t1·s → weights on (v0, e1-end, e2-end).
                let (a, b) = (t1 * (1.0 - s), t1 * s);
                let wts = if swapped { [1.0 - t1, b, a] } else { [1.0 - t1, a, b] };
                if let Some(c) = mesh.colour_at(k, wts) {
                    let e = g.colour.entry(at).or_insert(([0.0; 3], 0));
                    for (acc, v) in e.0.iter_mut().zip(c) {
                        *acc += v;
                    }
                    e.1 += 1;
                }
            }
        }
    }
    let skin = o.skin as i32;
    if skin > 0 || o.base > 0 {
        mark_outside(&mut g);
    }
    if skin > 0 {
        // Every empty cell within `skin` of the surface fills (Studio scans a cube around each
        // empty cell; spreading a sphere from each surface cell gives the same cells).
        let mut ball = Vec::new();
        for dx in -skin..=skin {
            for dy in -skin..=skin {
                for dz in -skin..=skin {
                    if ((dx * dx + dy * dy + dz * dz) as f32).sqrt() <= skin as f32 {
                        ball.push((dx, dy, dz));
                    }
                }
            }
        }
        let surface: Vec<(usize, usize, usize)> = (0..h).flat_map(|y| (0..w).flat_map(move |z| (0..w).map(move |x| (x, y, z)))).filter(|&(x, y, z)| g.get(x, y, z) == SURFACE).collect();
        for (x, y, z) in surface {
            for &(dx, dy, dz) in &ball {
                let (nx, ny, nz) = (x as i32 + dx, y as i32 + dy, z as i32 + dz);
                if nx < 0 || ny < 0 || nz < 0 || nx as usize >= w || ny as usize >= h || nz as usize >= w {
                    continue;
                }
                let at = g.at(nx as usize, ny as usize, nz as usize);
                if g.cells[at] == EMPTY {
                    g.cells[at] = FILL;
                }
            }
        }
    }
    if o.base > 0 {
        if let Some(y0) = (0..h).find(|&y| (0..w * w).any(|i| matches!(g.cells[y * w * w + i], SURFACE | FILL))) {
            for y in y0..(y0 + o.base as usize).min(h) {
                for i in 0..w * w {
                    if g.cells[y * w * w + i] == EMPTY {
                        g.cells[y * w * w + i] = FILL;
                    }
                }
            }
        }
    }
    g
}

/// Cells reachable from the corner through empty cells (6 neighbours) are outside.
fn mark_outside(g: &mut Grid) {
    let (w, h) = (g.w, g.h);
    let mut q = std::collections::VecDeque::new();
    if g.cells[0] == EMPTY {
        g.cells[0] = OUTSIDE;
        q.push_back((0usize, 0usize, 0usize));
    }
    while let Some((x, y, z)) = q.pop_front() {
        let mut go = |nx: usize, ny: usize, nz: usize| {
            let at = (ny * w + nz) * w + nx;
            if g.cells[at] == EMPTY {
                g.cells[at] = OUTSIDE;
                q.push_back((nx, ny, nz));
            }
        };
        if x > 0 { go(x - 1, y, z) }
        if x + 1 < w { go(x + 1, y, z) }
        if y > 0 { go(x, y - 1, z) }
        if y + 1 < h { go(x, y + 1, z) }
        if z > 0 { go(x, y, z - 1) }
        if z + 1 < w { go(x, y, z + 1) }
    }
}

// ------------------------------------------------------------------ bricks

/// One brick: grid corner (x, z), layer y (0 = lowest), its footprint along X and Z, and
/// which of `BRICKS` it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub brick: usize,
    pub x: usize,
    pub z: usize,
    pub y: usize,
    pub sx: usize,
    pub sz: usize,
    pub colour: u32,
}

impl Placed {
    /// LDraw placement: bricks have their origin at the top centre; LDraw's Y points down and
    /// grid Z is flipped so the turn from the file's Y-up space is a rotation.
    pub fn matrix(&self, w: usize) -> Mat4 {
        let cx = (self.x as f32 + (self.sx as f32 - 1.0) / 2.0) * STUD_LDU;
        let cz = ((w - self.z - self.sz) as f32 + (self.sz as f32 - 1.0) / 2.0) * STUD_LDU;
        let top = -BRICK_LDU * (self.y as f32 + 1.0);
        let t = Mat4::from_translation(Vec3::new(cx, top, cz));
        if self.sz > self.sx { t * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2) } else { t }
    }
}

const STUD_LDU: f32 = 20.0;
const BRICK_LDU: f32 = 24.0;

/// Nearest colour in CIE Lab (Studio matches with `GetSimilarColorCodeForColor_CIE`).
pub fn nearest_colour(pal: &[(u32, [f32; 3])], rgb: [f32; 3]) -> u32 {
    let lab = to_lab(rgb);
    pal.iter()
        .map(|(c, l)| (*c, (l[0] - lab[0]).powi(2) + (l[1] - lab[1]).powi(2) + (l[2] - lab[2]).powi(2)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|c| c.0)
        .unwrap_or(15)
}

pub fn to_lab(c: [f32; 3]) -> [f32; 3] {
    let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let (r, g, b) = (lin(c[0]), lin(c[1]), lin(c[2]));
    let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883;
    let f = |t: f32| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// Bricks for the grid, lowest layer first. `pal` = (code, Lab) of the colours to match to.
pub fn bricks(g: &Grid, o: &Opts, pal: &[(u32, [f32; 3])]) -> Vec<Placed> {
    let w = g.w;
    let Some(y0) = (0..g.h).find(|&y| (0..w).any(|z| (0..w).any(|x| g.solid(x, y, z)))) else { return Vec::new() };
    // Each painted surface cell's average colour; interior and unpainted cells have none.
    let cell_colour = |x: usize, y: usize, z: usize| -> Option<[f32; 3]> {
        let at = g.at(x, y, z);
        if g.cells[at] != SURFACE {
            return None;
        }
        match g.colour.get(&at) {
            Some((s, n)) if *n > 0 => Some([s[0] / *n as f32, s[1] / *n as f32, s[2] / *n as f32]),
            _ => None,
        }
    };
    // Bricks to try, biggest first; 3005 always.
    let mut sizes: Vec<usize> = (0..BRICKS.len()).filter(|&b| b == 0 || (o.merge && o.use_brick[b])).collect();
    sizes.sort_by_key(|&b| std::cmp::Reverse((BRICKS[b].1 * BRICKS[b].2, BRICKS[b].1)));
    let mut out = Vec::new();
    // Which brick (index into `out`) holds each cell of the layer below.
    let mut below: Vec<Option<usize>> = vec![None; w * w];
    for y in y0..g.h {
        let layer = y - y0;
        // With one colour per layer the surface colours don't matter to merging.
        let colours: Vec<Option<[f32; 3]>> = if o.layer_colours { vec![None; w * w] } else { (0..w * w).map(|i| cell_colour(i % w, y, i / w)).collect() };
        // Long side along X on even layers, along Z on odd ones, so seams cross.
        let along_x = layer % 2 == 0;
        // Every placement that fits the layer, best first:
        // 1. bricks below it holds together (0, 1, 2+): a brick on nothing is loose, and a wall
        //    stepping out a cell per layer needs bricks that bridge its columns;
        // 2. most cells; 3. the layer's long direction; 4. scan order.
        // Colour plays no part (as in Studio): a brick takes the nearest colour to the
        // average of its surface cells.
        let mut cands: Vec<((usize, usize, bool), usize, usize, usize, usize, Option<[f32; 3]>)> = Vec::new();
        let mut ids: Vec<usize> = Vec::new();
        let mut sum = [0f32; 3];
        let mut cn = 0u32;
        for z in 0..w {
            for x in 0..w {
                if !g.solid(x, y, z) {
                    continue;
                }
                for &b in &sizes {
                    let (l, s) = (BRICKS[b].1 as usize, BRICKS[b].2 as usize);
                    let turns: &[(usize, usize)] = if l == s { &[(l, s)][..] } else { &[(l, s), (s, l)][..] };
                    for &(sx, sz) in turns {
                        if x + sx > w || z + sz > w {
                            continue;
                        }
                        ids.clear();
                        sum = [0.0; 3];
                        cn = 0;
                        let fits = (0..sz).all(|dz| {
                            (0..sx).all(|dx| {
                                let (cx, cz) = (x + dx, z + dz);
                                if !g.solid(cx, y, cz) {
                                    return false;
                                }
                                if let Some(id) = below[cz * w + cx] {
                                    if !ids.contains(&id) {
                                        ids.push(id);
                                    }
                                }
                                if let Some(c) = colours[cz * w + cx] {
                                    (0..3).for_each(|i| sum[i] += c[i]);
                                    cn += 1;
                                }
                                true
                            })
                        });
                        if fits {
                            let pref = sx == sz || (sx > sz) == along_x;
                            let col = (cn > 0).then(|| sum.map(|v| v / cn as f32));
                            cands.push(((ids.len().min(2), sx * sz, pref), b, x, z, sx * 1000 + sz, col));
                        }
                    }
                }
            }
        }
        // Stable: equal scores keep scan order.
        cands.sort_by(|a, b| b.0.cmp(&a.0));
        let mut used: Vec<Option<usize>> = vec![None; w * w];
        for (_, b, x, z, s, col) in cands {
            let (sx, sz) = (s / 1000, s % 1000);
            if (0..sz).any(|dz| (0..sx).any(|dx| used[(z + dz) * w + x + dx].is_some())) {
                continue;
            }
            for dz in 0..sz {
                for dx in 0..sx {
                    used[(z + dz) * w + x + dx] = Some(out.len());
                }
            }
            let colour = if o.layer_colours { LAYER_COLOURS[y % LAYER_COLOURS.len()] } else { col.map_or(15, |c| nearest_colour(pal, c)) };
            out.push(Placed { brick: b, x, z, y: layer, sx, sz, colour });
        }
        below = used;
    }
    out
}

/// The solid LDraw colours as (code, Lab), for `bricks`.
pub fn lab_palette(colours: &ColourTable) -> Vec<(u32, [f32; 3])> {
    colours
        .palette()
        .into_iter()
        .filter(|c| *c < 512 && colours.get(*c).rgba[3] == 255)
        .map(|c| {
            let k = colours.get(c).rgba;
            (c, to_lab([k[0] as f32 / 255.0, k[1] as f32 / 255.0, k[2] as f32 / 255.0]))
        })
        .collect()
}

impl crate::editor::Editor {
    /// Builds the sculpture of `path` beside the model, starting a new step (one per layer when
    /// `o.steps`), optionally wrapped in a submodel. Returns the number of bricks.
    pub fn import_sculpture(&mut self, path: &Path, o: &Opts) -> Result<usize, String> {
        let mesh = Mesh::load(path)?;
        self.import_sculpture_mesh(&mesh, o)
    }

    pub fn import_sculpture_mesh(&mut self, mesh: &Mesh, o: &Opts) -> Result<usize, String> {
        let g = voxelize(mesh, o);
        let pal = lab_palette(&self.lib.colours);
        let placed = bricks(&g, o, &pal);
        if placed.is_empty() {
            return Err("nothing to build: the model came out empty".into());
        }
        // Beside what is already there, on the stud grid.
        let mut bb = Aabb::empty();
        for i in &self.instances {
            let b = self.lib.part(&i.name).bbox().transformed(&i.m);
            bb.add(b.min);
            bb.add(b.max);
        }
        let shift = if bb.is_empty() {
            Vec3::new(-((g.w / 2) as f32) * STUD_LDU, 0.0, -((g.w / 2) as f32) * STUD_LDU)
        } else {
            Vec3::new(((bb.max.x + 40.0) / STUD_LDU).ceil() * STUD_LDU, 0.0, (bb.min.z / STUD_LDU).floor() * STUD_LDU)
        };
        let mut lines: Vec<Line> = Vec::new();
        let mut layer = placed[0].y;
        for p in &placed {
            if o.steps && p.y != layer {
                lines.push(Line::Raw("0 STEP".into()));
                layer = p.y;
            }
            let m = Mat4::from_translation(shift) * p.matrix(g.w);
            lines.push(Line::Part(PartLine { color: p.colour, m, name: BRICKS[p.brick].0.into(), orig: None, hidden: false, glow: None, glue: None, play: None }));
        }
        self.push_undo();
        let sm = self.sm();
        // A new step after the last one; an empty model starts in its first step.
        let step = if self.doc.parts_with_steps(&sm).is_empty() { 0 } else { self.step_count() };
        let mut rest = lines.into_iter();
        let Some(Line::Part(first)) = rest.next() else { unreachable!() };
        let (idx, _) = self.doc.insert_part(&sm, step, first);
        let rest: Vec<Line> = rest.collect();
        let n = rest.len();
        self.doc.lines.splice(idx + 1..idx + 1, rest);
        self.selection = (idx..=idx + n).filter(|l| self.doc.part(*l).is_some()).collect();
        self.changed();
        if o.submodel {
            let name = self.new_submodel_name();
            self.create_submodel(&name);
        }
        Ok(placed.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An axis-aligned box as 12 triangles.
    fn cube(lo: Vec3, hi: Vec3) -> Mesh {
        let c = |i: u8| Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
        let faces = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
        let mut m = Mesh::default();
        for f in faces {
            m.tris.push([c(f[0]), c(f[1]), c(f[2])]);
            m.tris.push([c(f[0]), c(f[2]), c(f[3])]);
            m.paint.extend([Paint::None, Paint::None]);
        }
        m
    }

    #[test]
    fn a_box_fills_with_skin_and_stays_hollow_without() {
        // 1.2 high per unit wide, so the box is as many layers high as it is wide.
        let m = cube(Vec3::ZERO, Vec3::new(10.0, 12.0, 10.0));
        let full = voxelize(&m, &Opts { size: 10, skin: 10, base: 0, ..Default::default() });
        let shell = voxelize(&m, &Opts { size: 10, skin: 0, base: 0, ..Default::default() });
        // size 10 -> grid 12 wide, the box spans 9 cells + rounding: a solid block.
        let solid = full.count_solid();
        let side = (solid as f32).cbrt().round() as usize;
        assert_eq!(side * side * side, solid, "solid box is a cube of cells ({solid})");
        assert!(shell.count_solid() < solid, "shell {} < solid {solid}", shell.count_solid());
        let inner = side - 2;
        assert_eq!(shell.count_solid(), solid - inner * inner * inner);
    }

    #[test]
    fn bricks_cover_every_cell_once_and_alternate() {
        let m = cube(Vec3::ZERO, Vec3::new(10.0, 12.0, 10.0));
        let o = Opts { size: 10, skin: 10, base: 0, ..Default::default() };
        let g = voxelize(&m, &o);
        let pal = vec![(15, to_lab([1.0; 3]))];
        let b = bricks(&g, &o, &pal);
        let cells: usize = b.iter().map(|p| p.sx * p.sz).sum();
        assert_eq!(cells, g.count_solid());
        assert!(b.len() < cells / 3, "{} bricks for {cells} cells", b.len());
        // Mostly: at the edges a brick may turn to fit.
        let share = |y: usize, x_long: bool| {
            let long: Vec<&Placed> = b.iter().filter(|p| p.y == y && p.sx != p.sz).collect();
            long.iter().filter(|p| (p.sx > p.sz) == x_long).count() * 2 > long.len()
        };
        assert!(share(0, true) && share(1, false), "long sides along X on layer 0, Z on layer 1");
        let unmerged = bricks(&g, &Opts { merge: false, ..o.clone() }, &pal);
        assert_eq!(unmerged.len(), g.count_solid());
    }

    #[test]
    fn colours_split_bricks_and_layers_cycle() {
        let mut m = cube(Vec3::ZERO, Vec3::new(8.0, 2.4, 8.0));
        // Left half red, right half blue.
        for (t, p) in m.tris.iter().zip(m.paint.iter_mut()) {
            let cx = (t[0].x + t[1].x + t[2].x) / 3.0;
            *p = Paint::Flat(if cx < 4.0 { [0.7, 0.0, 0.0] } else { [0.1, 0.35, 0.66] });
        }
        let ct = ColourTable::builtin();
        let pal = lab_palette(&ct);
        let o = Opts { size: 8, skin: 0, base: 0, ..Default::default() };
        let b = bricks(&voxelize(&m, &o), &o, &pal);
        // Colour doesn't split bricks (as in Studio): one spans the red/blue edge, and the
        // ends of the model keep their own colour.
        let mid = 5; // 8 cells + border, split in the middle
        assert!(b.iter().any(|p| p.x < mid && p.x + p.sx > mid), "{:?}", b.iter().map(|p| (p.x, p.sx)).collect::<Vec<_>>());
        assert!(b.iter().any(|p| p.colour == 4) && b.iter().any(|p| p.colour == 1), "{:?}", b.iter().map(|p| p.colour).collect::<Vec<_>>());
        let lc = bricks(&voxelize(&m, &o), &Opts { layer_colours: true, ..o.clone() }, &pal);
        assert!(lc.iter().all(|p| LAYER_COLOURS.contains(&p.colour)));
    }

    #[test]
    fn stl_ascii_and_binary_read_alike() {
        let ascii = "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n";
        let a = read_stl(ascii.as_bytes()).unwrap();
        let mut bin = vec![0u8; 80];
        bin.extend(1u32.to_le_bytes());
        bin.extend([0f32; 3].iter().flat_map(|f| f.to_le_bytes()));
        for v in [[0f32, 0., 0.], [1., 0., 0.], [0., 1., 0.]] {
            bin.extend(v.iter().flat_map(|f| f.to_le_bytes()));
        }
        bin.extend([0u8; 2]);
        let b = read_stl(&bin).unwrap();
        assert_eq!(a.tris, b.tris);
    }

    #[test]
    fn up_axes_are_rotations() {
        let (x, y, z) = (Vec3::X, Vec3::Y, Vec3::Z);
        for u in Up::ALL {
            let (a, b, c) = (u.to_y_up(x), u.to_y_up(y), u.to_y_up(z));
            assert!((a.cross(b) - c).length() < 1e-6, "{u:?} keeps handedness");
        }
        assert_eq!(Up::PosZ.to_y_up(z), y);
        assert_eq!(Up::NegX.to_y_up(-x), y);
    }
}
