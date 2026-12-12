//! Surroundings for the photo-real render: real 3D geometry around the model that it reflects
//! and that lights it. Built in: a showroom (plank floor, brick walls with steel pillars, a dark
//! ceiling with light panels, a window), sized to the model. The person's own: an OBJ file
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
    /// An OBJ file, scaled by `size` (1 = as wide as the showroom).
    Custom(std::path::PathBuf, f32),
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
