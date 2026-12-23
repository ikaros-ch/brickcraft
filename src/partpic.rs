//! Pictures Studio's PartDesigner keeps inside a custom part's file (`0 PE_TEX_INFO`), painted
//! on the part as coloured faces, the way decals are.

use crate::ldraw::PartGeom;
use glam::{Mat3, Vec3};

/// The size of a painted square (LDU).
const CELL: f32 = 0.4;

/// Paints one `PE_TEX_INFO x y z <3 x 3 matrix> left bottom right top <base64 PNG>` line. The
/// matrix is the box the picture is pressed through: every face in it that looks out along its
/// -y gets the picture.
// ponytail: only pictures projected onto a part; the other form (no box, texture coordinates on
// each face, as printed parts have) is skipped. Read those too when printed parts matter.
pub fn paint(g: &mut PartGeom, line: &str) -> Option<()> {
    let t: Vec<&str> = line.trim().strip_prefix("PE_TEX_INFO ")?.split_whitespace().collect();
    if t.len() != 17 {
        return None;
    }
    let f: Vec<f32> = t[..16].iter().map(|v| v.parse().ok().filter(|v: &f32| v.is_finite())).collect::<Option<_>>()?;
    let at = Vec3::new(f[0], f[1], f[2]);
    let m = Mat3::from_cols(Vec3::new(f[3], f[6], f[9]), Vec3::new(f[4], f[7], f[10]), Vec3::new(f[5], f[8], f[11]));
    let half = Vec3::new(m.x_axis.length(), m.y_axis.length(), m.z_axis.length()) * 0.5;
    if half.min_element() < 0.01 {
        return None;
    }
    // Image rows run towards the box's -z.
    let (x, y, z) = (m.x_axis.normalize(), m.y_axis.normalize(), -m.z_axis.normalize());
    let img = image::load_from_memory(&crate::b64::decode(t[16])?).ok()?.into_rgba8();
    let (x0, z0, w, h) = (f[12], f[15], f[14] - f[12], f[13] - f[15]);
    if !(w > 0.1 && h > 0.1) {
        return None;
    }
    let (nx, ny) = (((w / CELL) as usize).clamp(1, 512), ((h / CELL) as usize).clamp(1, 512));
    let (cw, ch) = (w / nx as f32, h / ny as f32);
    // How deep the outermost face in the box is, under the middle of each square, and which it is.
    let mut depth = vec![(f32::INFINITY, 0); nx * ny];
    for (at_face, (v, _)) in g.tris.iter().enumerate() {
        let n = (v[1] - v[0]).cross(v[2] - v[0]).normalize_or_zero();
        if n.dot(y).abs() < 0.7 {
            continue;
        }
        let p = v.map(|q| Vec3::new((q - at).dot(x), (q - at).dot(y), (q - at).dot(z)));
        let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
        if lo.cmpgt(half).any() || hi.cmplt(-half).any() {
            continue;
        }
        let area = (p[1].x - p[0].x) * (p[2].z - p[0].z) - (p[2].x - p[0].x) * (p[1].z - p[0].z);
        let cells = |lo: f32, hi: f32, o: f32, c: f32, n: usize| (((lo - o) / c).floor().max(0.0) as usize)..(((hi - o) / c).ceil().max(0.0) as usize).min(n);
        for j in cells(lo.z, hi.z, z0, ch, ny) {
            for i in cells(lo.x, hi.x, x0, cw, nx) {
                let (px, pz) = (x0 + (i as f32 + 0.5) * cw, z0 + (j as f32 + 0.5) * ch);
                let b = ((px - p[0].x) * (p[2].z - p[0].z) - (p[2].x - p[0].x) * (pz - p[0].z)) / area;
                let c = ((p[1].x - p[0].x) * (pz - p[0].z) - (px - p[0].x) * (p[1].z - p[0].z)) / area;
                let d = p[0].y + b * (p[1].y - p[0].y) + c * (p[2].y - p[0].y);
                if b >= -1e-4 && c >= -1e-4 && b + c <= 1.0002 && d.abs() <= half.y && px.abs() <= half.x && pz.abs() <= half.z {
                    let k = &mut depth[j * nx + i];
                    if d < k.0 {
                        *k = (d, at_face as u32);
                    }
                }
            }
        }
    }
    let small = image::imageops::resize(&img, nx as u32, ny as u32, image::imageops::FilterType::Triangle);
    // Colour (16 shades a channel, so smooth edges stay few faces) and depth of each square, and the
    // light it is painted over: the picture lights up with it.
    let light: std::collections::HashMap<u32, usize> = g.lamps.iter().enumerate().flat_map(|(l, p)| p.tris.iter().map(move |t| (*t, l))).collect();
    let mut cell: Vec<Option<(u32, i32, Option<usize>)>> = (0..nx * ny).map(|k| {
        let p = small.get_pixel((k % nx) as u32, (k / nx) as u32);
        let q = |v: u8| (v as u32 + 8) / 17 * 17;
        (p[3] >= 128 && depth[k].0.is_finite()).then(|| (0x200_0000 | q(p[0]) << 16 | q(p[1]) << 8 | q(p[2]), (depth[k].0 * 20.0).round() as i32, light.get(&depth[k].1).copied()))
    }).collect();
    for j in 0..ny {
        for i in 0..nx {
            let Some(c) = cell[j * nx + i] else { continue };
            // The largest block of equal squares: along the row, then down.
            let i1 = (i..nx).find(|k| cell[j * nx + k] != Some(c)).unwrap_or(nx);
            let j1 = (j..ny).find(|r| (i..i1).any(|k| cell[r * nx + k] != Some(c))).unwrap_or(ny);
            for r in j..j1 {
                cell[r * nx + i..r * nx + i1].fill(None);
            }
            let q = |i: usize, j: usize| at + x * (x0 + i as f32 * cw) + y * (c.1 as f32 / 20.0 - 0.08) + z * (z0 + j as f32 * ch);
            let q = [q(i, j), q(i1, j), q(i1, j1), q(i, j1)];
            if let Some(l) = c.2 {
                g.lamps[l].tris.extend([g.tris.len() as u32, g.tris.len() as u32 + 1]);
            }
            g.tris.push(([q[0], q[1], q[2]], c.0));
            g.tris.push(([q[0], q[2], q[3]], c.0));
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture 20 wide with a red left and a clear right half, pressed onto the top of a slab.
    #[test]
    fn a_stored_picture_is_painted_the_right_way_round_on_the_top_only() {
        let mut img = image::RgbaImage::new(20, 10);
        for (x, y, p) in img.enumerate_pixels_mut() {
            if x < 10 {
                *p = image::Rgba(if y < 5 { [255, 0, 0, 255] } else { [0, 0, 255, 255] });
            }
        }
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let mut g = PartGeom::default();
        for y in [0.0, 1.0, 8.0] {
            let v = |x: f32, z: f32| Vec3::new(x, y, z);
            g.tris.push(([v(-20.0, -20.0), v(20.0, -20.0), v(20.0, 20.0)], 16));
            g.tris.push(([v(-20.0, -20.0), v(20.0, 20.0), v(-20.0, 20.0)], 16));
        }
        let line = format!("PE_TEX_INFO 0 0 3 30 0 0 0 2.2 0 0 0 30 -10 5 10 -5 {}", crate::b64::encode(&png));
        paint(&mut g, &line).unwrap();
        let new = &g.tris[6..];
        assert!(new.iter().all(|(v, _)| v.iter().all(|p| p.x <= 0.5 && p.x >= -10.01 && (p.y + 0.08).abs() < 0.01)));
        // Its top is at +z; colours only blend where the two meet.
        let color = |z: f32| new.iter().find(|(v, _)| {
            let side = |a: Vec3, b: Vec3| (b.x - a.x) * (z - a.z) - (b.z - a.z) * (-5.03 - a.x);
            let s = [side(v[0], v[1]), side(v[1], v[2]), side(v[2], v[0])];
            s.iter().all(|s| *s >= 0.0) || s.iter().all(|s| *s <= 0.0)
        }).map(|t| t.1);
        assert_eq!((color(6.0), color(0.0), color(9.0)), (Some(0x2FF0000), Some(0x20000FF), None));
        assert!(paint(&mut g, "PE_TEX_INFO 0 0 3 nonsense").is_none() && paint(&mut g, "PE_TEX_INFO aGk=").is_none());
    }
}
