//! Play's ground for the photo-real render: the plates and tiles of a track or a land (`render::Mosaic`), each cell a stud
//! that may lie some plates high. Rays walk through the cells themselves, so that a ground of millions of studs needs no
//! triangles. trace.wgsl has the same walk (`plates_hit`), on the same numbers.

use crate::render::{Mosaic, ABOVE, LEFT, LIES, STUD};
use glam::{Mat4, Vec3};

/// Steps of the walk before a ray counts as lost.
const STEPS: usize = 512;
/// How many levels of blocks there are above the cells, each eight times as wide as the one below.
const LEVELS: u32 = 3;
/// How wide the dark line between two pieces is on each of them (LDU), and how much of the colour is left there.
const GAP: f32 = 0.4;
const SEAM: f32 = 0.35;
const R: f32 = 6.0;
const STUD_H: f32 = 4.0;
/// What a step is made of under its top plate, by the cell's last three bits (as in mosaic.wgsl); 0 and those not here:
/// the colour on top.
const UNDER: [[f32; 3]; 5] = [[0.37, 0.24, 0.15], [0.40, 0.41, 0.40], [0.62, 0.56, 0.44], [0.66, 0.70, 0.74], [0.14, 0.14, 0.15]];

/// Where a ray meets the plates: how far away, which way the face looks, and its colour (linear).
pub struct Met {
    pub t: f32,
    pub n: Vec3,
    pub albedo: Vec3,
}

pub struct Plates {
    pub wide: u32,
    pub deep: u32,
    /// The highest cell, in plates.
    pub most: u32,
    /// How it is turned about the vertical (cosine, sine) and where its first cell begins (LDU, x and z).
    pub turn: [f32; 2],
    pub low: [f32; 2],
    /// The cells (`Mosaic::cells`), then, when they are not all as low as the floor, how high each is, and the highest of each
    /// block, level by level.
    pub data: Vec<u32>,
}

/// How many blocks of a level there are along so many cells.
fn blocks(cells: u32, level: u32) -> u32 {
    cells.div_ceil(1 << (3 * level))
}

impl Plates {
    /// `high`: how many plates each cell has, or none for a ground as low as the floor. `at`: where its frame is.
    pub fn new(m: &Mosaic, high: &[u16], at: &Mat4) -> Plates {
        let (wide, deep) = (m.wide, m.cells.len() as u32 / m.wide.max(1));
        let mut data: Vec<u32> = m.cells.iter().map(|c| u32::from_le_bytes(*c)).collect();
        let most = high.iter().copied().max().unwrap_or(0) as u32;
        if most > 0 {
            data.extend(high.iter().map(|h| *h as u32));
            let mut from = (wide * deep) as usize;
            for level in 1..=LEVELS {
                let (w, w0, d0) = (blocks(wide, level), blocks(wide, level - 1), blocks(deep, level - 1));
                let to = data.len();
                data.resize(to + (w * blocks(deep, level)) as usize, 0);
                for z in 0..d0 {
                    for x in 0..w0 {
                        let h = data[from + (z * w0 + x) as usize];
                        let k = to + ((z >> 3) * w + (x >> 3)) as usize;
                        data[k] = data[k].max(h);
                    }
                }
                from = to;
            }
        }
        let first = at.transform_point3(Vec3::new(m.low[0], 0.0, m.low[1]));
        let side = at.transform_vector3(Vec3::X);
        Plates { wide, deep, most, turn: [side.x, side.z], low: [first.x, first.z], data }
    }

    fn cell(&self, x: i32, z: i32) -> u32 {
        if x < 0 || z < 0 || x >= self.wide as i32 || z >= self.deep as i32 { 0 } else { self.data[(z as u32 * self.wide + x as u32) as usize] }
    }

    /// The highest of a block (LDU).
    fn high(&self, level: u32, x: i32, z: i32) -> f32 {
        if self.most == 0 {
            return 0.0;
        }
        let from: u32 = self.wide * self.deep + (0..level).map(|l| blocks(self.wide, l) * blocks(self.deep, l)).sum::<u32>();
        self.data[(from + z as u32 * blocks(self.wide, level) + x as u32) as usize] as f32 * 8.0
    }

    /// Into its own frame (its first cell at 0, y up) and back.
    fn into(&self, v: Vec3) -> Vec3 {
        let [c, s] = self.turn;
        Vec3::new(v.x * c + v.z * s, -v.y, -v.x * s + v.z * c)
    }

    fn back(&self, v: Vec3) -> Vec3 {
        let [c, s] = self.turn;
        Vec3::new(v.x * c - v.z * s, -v.y, v.x * s + v.z * c)
    }

    /// The nearest place closer than `tmax` where a ray meets them.
    pub fn hit(&self, o: Vec3, d: Vec3, tmax: f32) -> Option<Met> {
        const FAR: f32 = 1e30;
        let (o, d) = (self.into(o - Vec3::new(self.low[0], 0.0, self.low[1])), self.into(d));
        // Where it is over them and no higher than their highest stud.
        let (mut t, mut end, mut axis) = (1e-3f32, tmax, 1);
        for (a, from, to) in [(0, 0.0, self.wide as f32 * 20.0), (2, 0.0, self.deep as f32 * 20.0), (1, 0.0, self.most as f32 * 8.0 + STUD_H)] {
            if d[a].abs() < 1e-9 {
                if o[a] < from || o[a] > to {
                    return None;
                }
                continue;
            }
            let (x, y) = ((from - o[a]) / d[a], (to - o[a]) / d[a]);
            if x.min(y) > t {
                (t, axis) = (x.min(y), a);
            }
            // (the lowest plates lie on the very end of it)
            end = end.min(x.max(y) + if a == 1 { 0.01 + x.max(y).abs() * 1e-5 } else { 0.0 });
        }
        if t >= end {
            return None;
        }
        let top = if self.most > 0 { LEVELS } else { 0 };
        let mut level = top;
        let begin = o + d * t;
        let mut c = [((begin.x / 20.0).floor() as i32).clamp(0, self.wide as i32 - 1), ((begin.z / 20.0).floor() as i32).clamp(0, self.deep as i32 - 1)];
        for _ in 0..STEPS {
            let (shift, side) = (3 * level, 1i32 << (3 * level));
            let b = [c[0] >> shift, c[1] >> shift];
            // Where it leaves this block.
            let out = |k: usize, o: f32, d: f32| {
                if d.abs() < 1e-9 { FAR } else { (((b[k] + (d > 0.0) as i32) * side) as f32 * 20.0 - o) / d }
            };
            let (ex, ez) = (out(0, o.x, d.x), out(1, o.z, d.z));
            let leave = ex.min(ez).min(end);
            let high = self.high(level, b[0], b[1]);
            let (now, then) = (o.y + d.y * t, o.y + d.y * leave);
            if now.min(then) <= high + STUD_H {
                if level > 0 {
                    level -= 1;
                    continue;
                }
                if let Some(m) = self.meet(c, high, o, d, [t, leave], axis) {
                    return (m.t < tmax).then(|| Met { n: self.back(m.n), ..m });
                }
            }
            if leave >= end {
                return None;
            }
            t = leave;
            let k = (ez < ex) as usize;
            let (oo, dd) = if k == 0 { (o.z, d.z) } else { (o.x, d.x) };
            c[k] = if [d.x, d.z][k] > 0.0 { (b[k] + 1) * side } else { b[k] * side - 1 };
            c[1 - k] = (((oo + dd * t) / 20.0).floor() as i32).clamp(b[1 - k] * side, b[1 - k] * side + side - 1);
            axis = k * 2;
            if c[0] < 0 || c[1] < 0 || c[0] >= self.wide as i32 || c[1] >= self.deep as i32 {
                return None;
            }
            level = (level + 1).min(top);
        }
        None
    }

    /// What a ray meets in the cell that it is in from `t` to `leave`: the side of its step, its stud or its top.
    fn meet(&self, c: [i32; 2], high: f32, o: Vec3, d: Vec3, [t, leave]: [f32; 2], axis: usize) -> Option<Met> {
        let me = self.cell(c[0], c[1]);
        let bits = (me >> 24) as u8;
        if bits & LIES == 0 {
            return None;
        }
        let rgb = [me & 255, me >> 8 & 255, me >> 16 & 255].map(|x| x as f32 / 255.0);
        if axis != 1 && o.y + d.y * t < high - 1e-3 {
            let mut n = Vec3::ZERO;
            n[axis] = -d[axis].signum();
            return Some(Met { t, n, albedo: self.end(me, rgb, high, o + d * t, axis) });
        }
        if bits & STUD != 0 {
            let mid = Vec3::new(c[0] as f32 + 0.5, 0.0, c[1] as f32 + 0.5) * 20.0;
            let (px, pz) = (o.x - mid.x, o.z - mid.z);
            let (a, b, e) = (d.x * d.x + d.z * d.z, px * d.x + pz * d.z, px * px + pz * pz - R * R);
            let over = (high + STUD_H - o.y) / d.y;
            if d.y < -1e-6 && over > 1e-3 {
                let q = o + d * over;
                if (q.x - mid.x).powi(2) + (q.z - mid.z).powi(2) < R * R {
                    return Some(Met { t: over, n: Vec3::Y, albedo: linear(rgb) });
                }
            }
            let disc = b * b - a * e;
            if a > 1e-12 && disc > 0.0 {
                let into = (-b - disc.sqrt()) / a;
                let q = o + d * into;
                if into > 1e-3 && q.y > high && q.y < high + STUD_H {
                    return Some(Met { t: into, n: Vec3::new(q.x - mid.x, 0.0, q.z - mid.z).normalize_or(Vec3::Y), albedo: linear(rgb) });
                }
            }
        }
        let down = (high - o.y) / d.y;
        if d.y > -1e-6 || down < 1e-3 || down > leave + 0.02 + leave * 1e-5 {
            return None;
        }
        // The seams between the pieces.
        let q = o + d * down;
        let (x, z) = (q.x - c[0] as f32 * 20.0, q.z - c[1] as f32 * 20.0);
        let begins = |x: i32, z: i32, bit: u8| (self.cell(x, z) >> 24) as u8 & bit != 0;
        let gap = [(bits & LEFT != 0, x), (bits & ABOVE != 0, z), (begins(c[0] + 1, c[1], LEFT), 20.0 - x), (begins(c[0], c[1] + 1, ABOVE), 20.0 - z)];
        let seam = gap.iter().any(|g| g.0 && g.1 < GAP);
        Some(Met { t: down, n: Vec3::Y, albedo: linear(rgb) * if seam { SEAM } else { 1.0 } })
    }

    /// The end of a step's plates at `q`: the one on top as it lies there, and plates four studs long under it.
    fn end(&self, me: u32, rgb: [f32; 3], high: f32, q: Vec3, axis: usize) -> Vec3 {
        let along = if axis == 0 { q.z } else { q.x } / 20.0;
        let up = q.y / 8.0;
        let layer = up.floor();
        let first = high - q.y <= 8.0;
        let edge = (up - layer) * 8.0;
        let mut gap = edge.min(8.0 - edge);
        let mut c = linear(rgb);
        if first {
            if (me >> 24) as u8 & if axis == 0 { ABOVE } else { LEFT } != 0 {
                gap = gap.min((along - along.floor()) * 20.0);
            }
        } else {
            let shift = (along + 2.0 * (layer - 2.0 * (layer / 2.0).floor())) / 4.0;
            let s = (shift - shift.floor()) * 80.0;
            gap = gap.min(s.min(80.0 - s));
            if let Some(u) = (me >> 29).checked_sub(1).and_then(|k| UNDER.get(k as usize)) {
                c = linear(*u);
            }
            c *= 0.88 + 0.24 * chance(shift.floor(), layer);
        }
        c * if gap < GAP { SEAM } else { 1.0 }
    }
}

fn linear(c: [f32; 3]) -> Vec3 {
    Vec3::from(c.map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }))
}

/// From 0 to 1, the same for the same two numbers.
fn chance(a: f32, b: f32) -> f32 {
    let mut h = (a as i32 as u32).wrapping_mul(0x9E37_79B1) ^ (b as i32 as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small ground with a hill in it, and the same as boxes and studs one by one.
    fn hill() -> (Plates, Vec<u16>, Vec<[u8; 4]>, Mat4) {
        let (wide, deep) = (70usize, 90usize);
        let high: Vec<u16> = (0..wide * deep).map(|k| (18.0 * (1.0 - ((k % wide) as f32 - 30.0).hypot((k / wide) as f32 - 50.0) / 22.0)).max(0.0) as u16).collect();
        let cells: Vec<[u8; 4]> = (0..wide * deep).map(|k| [(k % 251) as u8, (k % 13 * 19) as u8, 90, if k % 97 == 5 && high[k] == 0 { 0 } else { LIES | if k % 3 == 0 { STUD } else { 0 } | 1 << 5 }]).collect();
        let at = Mat4::from_translation(Vec3::new(-310.0, 0.0, 95.0)) * Mat4::from_rotation_y(0.7);
        let m = Mosaic { low: [-40.0, 60.0], wide: wide as u32, cells: cells.clone() };
        (Plates::new(&m, &high, &at), high, cells, at)
    }

    /// The plain way: every cell on its own.
    fn slowly(high: &[u16], cells: &[[u8; 4]], at: &Mat4, o: Vec3, d: Vec3) -> Option<f32> {
        let to = at.inverse();
        let (o, d) = (to.transform_point3(o) - Vec3::new(-40.0, 0.0, 60.0), to.transform_vector3(d));
        let (o, d) = (Vec3::new(o.x, -o.y, o.z), Vec3::new(d.x, -d.y, d.z));
        let mut best = f32::MAX;
        for (k, (h, c)) in high.iter().zip(cells).enumerate() {
            if c[3] & LIES == 0 {
                continue;
            }
            let (x, z, h) = ((k % 70) as f32 * 20.0, (k / 70) as f32 * 20.0, *h as f32 * 8.0);
            let (lo, hi) = (Vec3::new(x, -1.0, z), Vec3::new(x + 20.0, h, z + 20.0));
            let (a, b) = ((lo - o) / d, (hi - o) / d);
            let (near, far) = (a.min(b).max_element(), a.max(b).min_element());
            if near <= far && near > 1e-3 {
                best = best.min(near);
            }
            if c[3] & STUD != 0 {
                let n = (0..4000).map(|s| (near - 60.0).max(0.0) + s as f32 * 0.05).take_while(|t| *t < best).find(|t| {
                    let q = o + d * *t;
                    q.y > h && q.y < h + STUD_H && (q.x - x - 10.0).hypot(q.z - z - 10.0) < R
                });
                if let Some(t) = n.filter(|_| near <= far + 60.0) {
                    best = best.min(t);
                }
            }
        }
        (best < f32::MAX).then_some(best)
    }

    #[test]
    fn rays_meet_the_plates_where_they_are() {
        let (p, high, cells, at) = hill();
        assert_eq!(p.most, 18);
        let mid = at.transform_point3(Vec3::new(560.0, -40.0, 1060.0));
        let (mut met, mut sides) = (0, 0);
        for k in 0..400 {
            let (a, up) = (k as f32 * 2.399, 0.03 + 0.9 * (k % 20) as f32 / 20.0);
            let from = mid + Vec3::new(a.cos() * 900.0, -900.0 * up, a.sin() * 900.0);
            let aim = mid + Vec3::new((a * 3.1).sin() * 420.0, 40.0, (a * 1.7).cos() * 420.0);
            let d = (aim - from).normalize();
            let (got, want) = (p.hit(from, d, f32::MAX), slowly(&high, &cells, &at, from, d));
            match (&got, want) {
                (Some(g), Some(w)) => {
                    assert!((g.t - w).abs() < 0.12 + w * 1e-4, "ray {k}: {} and {w}", g.t);
                    assert!(g.n.dot(d) < 1e-3 && (g.n.length() - 1.0).abs() < 1e-3, "ray {k}: {}", g.n);
                    met += 1;
                    sides += (g.n.y.abs() < 0.5) as usize;
                }
                (None, None) => {}
                _ => panic!("ray {k}: {:?} and {want:?}", got.map(|g| g.t)),
            }
        }
        assert!(met > 250 && sides > 30, "{met} {sides}");
    }

    #[test]
    fn a_flat_ground_has_its_colours_and_leaves_the_floor_free() {
        let cells = vec![[255, 0, 0, LIES | LEFT | ABOVE], [0, 0, 255, LIES | LEFT | ABOVE | STUD], [0, 0, 0, 0], [0, 255, 0, LIES | LEFT | ABOVE]];
        let p = Plates::new(&Mosaic { low: [0.0, 0.0], wide: 2, cells }, &[], &Mat4::IDENTITY);
        assert_eq!((p.most, p.data.len()), (0, 4));
        let down = |x: f32, z: f32| p.hit(Vec3::new(x, -100.0, z), Vec3::Y, f32::MAX).map(|m| (m.t, m.albedo));
        assert_eq!(down(10.0, 10.0), Some((100.0, Vec3::X)));
        assert_eq!(down(30.0, 10.0), Some((96.0, Vec3::Z)));
        assert_eq!(down(38.0, 10.0), Some((100.0, Vec3::Z)));
        assert_eq!(down(10.0, 30.0), None);
        assert_eq!(down(0.1, 10.0), Some((100.0, Vec3::X * SEAM)));
        assert_eq!(down(19.9, 10.0), Some((100.0, Vec3::X * SEAM)));
        assert_eq!(down(50.0, 10.0), None);
        // (from on it, up: nothing)
        assert!(p.hit(Vec3::new(10.0, -0.02, 10.0), Vec3::new(0.3, -0.9, 0.1).normalize(), f32::MAX).is_none());
    }
}
