//! Cartoon renderer: flat "toon" bands of light plus dark outlines.
//!
//! One function does it all: `render(mesh, w, h, vp, view, &CartoonSettings)`.
//! Steps (each is a few lines, easy to change):
//!   1. G-buffer: a z-buffered pass storing depth, surface normal and base colour per pixel.
//!   2. Shade: light = normal . light direction, cut into `bands` steps, times the base colour.
//!   3. Outlines: a pixel next to a depth jump (silhouette) or a sharp normal change (crease)
//!      is painted in the outline colour, `outline_width` pixels thick.
//! To look at the G-buffer, set the environment variable BRICKCRAFT_CARTOON_DEBUG to a folder:
//! every render then writes cartoon-normal.png, -depth.png, -color.png and -edges.png there.

use crate::render::Mesh;
use glam::{Mat4, Vec3};

/// Every knob of the cartoon look, in one place.
#[derive(Clone, Debug, PartialEq)]
pub struct CartoonSettings {
    /// How many light steps (1 = completely flat). Default 3.
    pub bands: u32,
    /// Darkest tone, as a share of the colour (the shadow band). Default 0.45.
    pub ambient: f32,
    /// Outline thickness in output pixels (0 = no outlines). Default 2.
    pub outline_width: f32,
    /// Outline colour, RGB 0..255. Default near-black.
    pub outline_color: [u8; 3],
    /// Direction TOWARDS the light, in model space (LDraw: y points down, so -y is up).
    pub light: [f32; 3],
    /// Colour boost: 1 = as is, above 1 more vivid, below 1 greyer. Default 1.25.
    pub saturation: f32,
    /// Background RGBA (alpha 0 = transparent picture). Default light grey.
    pub background: [u8; 4],
    /// A crease is drawn where neighbouring surface normals differ by more than this
    /// (dot product; 1 = identical, lower = only sharper creases). Default 0.6.
    pub crease: f32,
    /// A silhouette is drawn where neighbouring depths differ by more than this share of
    /// the depth. Default 0.02.
    pub depth_edge: f32,
    /// Draw at this many times the size and shrink (smooth edges). Default 2; 1 = fastest.
    pub supersample: u32,
}

impl Default for CartoonSettings {
    fn default() -> Self {
        CartoonSettings { bands: 3, ambient: 0.45, outline_width: 2.0, outline_color: [20, 20, 28], light: crate::render::LIGHT, saturation: 1.25, background: [237, 240, 245, 255], crease: 0.6, depth_edge: 0.02, supersample: 2 }
    }
}

impl CartoonSettings {
    /// The defaults with any of these keys of a JSON object laid over them (the MCP tool's args):
    /// bands, ambient, outline_width, outline_color [r,g,b], light [x,y,z], saturation,
    /// background [r,g,b] or [r,g,b,a], crease, depth_edge, supersample.
    pub fn from_json(a: &serde_json::Value) -> CartoonSettings {
        let mut s = CartoonSettings::default();
        let f = |k: &str| a.get(k).and_then(|v| v.as_f64()).map(|v| v as f32);
        let arr = |k: &str| a.get(k).and_then(|v| v.as_array()).map(|v| v.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect::<Vec<_>>());
        s.bands = f("bands").map_or(s.bands, |v| v as u32).clamp(1, 16);
        s.ambient = f("ambient").unwrap_or(s.ambient).clamp(0.0, 1.0);
        s.outline_width = f("outline_width").unwrap_or(s.outline_width).clamp(0.0, 20.0);
        s.saturation = f("saturation").unwrap_or(s.saturation).clamp(0.0, 3.0);
        s.crease = f("crease").unwrap_or(s.crease).clamp(-1.0, 1.0);
        s.depth_edge = f("depth_edge").unwrap_or(s.depth_edge).clamp(0.0, 1.0);
        s.supersample = f("supersample").map_or(s.supersample, |v| v as u32).clamp(1, 4);
        if let Some(v) = arr("outline_color").filter(|v| v.len() >= 3) {
            s.outline_color = [v[0] as u8, v[1] as u8, v[2] as u8];
        }
        if let Some(v) = arr("light").filter(|v| v.len() >= 3) {
            s.light = [v[0], v[1], v[2]];
        }
        if let Some(v) = arr("background").filter(|v| v.len() >= 3) {
            s.background = [v[0] as u8, v[1] as u8, v[2] as u8, v.get(3).map_or(255, |a| *a as u8)];
        }
        s
    }
}

/// The mesh as a cartoon, `w` x `h` pixels, seen through `vp` (view-projection) and `view`.
pub fn render(mesh: &Mesh, w: u32, h: u32, vp: Mat4, view: Mat4, s: &CartoonSettings) -> image::RgbaImage {
    let k = s.supersample.clamp(1, 4);
    let (sw, sh) = (w * k, h * k);
    let n = (sw * sh) as usize;
    // 1. G-buffer. depth f32::MAX = nothing drawn there.
    let mut depth = vec![f32::MAX; n];
    let mut nrm = vec![Vec3::ZERO; n];
    let mut col = vec![[0f32; 3]; n];
    let proj = |p: [f32; 3]| {
        let c = vp * Vec3::from(p).extend(1.0);
        if c.w <= 1e-3 {
            return None;
        }
        let d = -view.transform_point3(Vec3::from(p)).z;
        Some(Vec3::new((c.x / c.w + 1.0) * 0.5 * sw as f32, (1.0 - c.y / c.w) * 0.5 * sh as f32, d))
    };
    // Glass is drawn like solid parts: a cartoon has no see-through.
    for t in mesh.opaque.chunks_exact(3).chain(mesh.trans.chunks_exact(3)) {
        let (Some(a), Some(b), Some(c)) = (proj(t[0].pos), proj(t[1].pos), proj(t[2].pos)) else { continue };
        let p = [a, b, c];
        let area = (p[1].x - p[0].x) * (p[2].y - p[0].y) - (p[2].x - p[0].x) * (p[1].y - p[0].y);
        if area.abs() < 1e-6 {
            continue;
        }
        let ns = [Vec3::from(t[0].nrm), Vec3::from(t[1].nrm), Vec3::from(t[2].nrm)];
        let x0 = p.iter().map(|v| v.x).fold(f32::MAX, f32::min).max(0.0) as i32;
        let x1 = p.iter().map(|v| v.x).fold(f32::MIN, f32::max).min(sw as f32 - 1.0) as i32;
        let y0 = p.iter().map(|v| v.y).fold(f32::MAX, f32::min).max(0.0) as i32;
        let y1 = p.iter().map(|v| v.y).fold(f32::MIN, f32::max).min(sh as f32 - 1.0) as i32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let w0 = ((p[1].x - px) * (p[2].y - py) - (p[2].x - px) * (p[1].y - py)) / area;
                let w1 = ((p[2].x - px) * (p[0].y - py) - (p[0].x - px) * (p[2].y - py)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let d = w0 * p[0].z + w1 * p[1].z + w2 * p[2].z;
                let i = (y as u32 * sw + x as u32) as usize;
                if d < depth[i] {
                    depth[i] = d;
                    let mut nv = (ns[0] * w0 + ns[1] * w1 + ns[2] * w2).normalize_or_zero();
                    if view.transform_vector3(nv).z < 0.0 {
                        nv = -nv; // back faces light like front faces
                    }
                    nrm[i] = nv;
                    col[i] = [t[0].col[0], t[0].col[1], t[0].col[2]];
                }
            }
        }
    }
    // 2. Shade: light cut into bands.
    let light = Vec3::from(s.light).normalize_or_zero();
    let bands = s.bands.max(1) as f32;
    let bg = image::Rgba(s.background);
    let mut out = image::RgbaImage::from_pixel(sw, sh, bg);
    for i in 0..n {
        if depth[i] == f32::MAX {
            continue;
        }
        let step = (nrm[i].dot(light).max(0.0) * bands).floor().min(bands - 1.0);
        let tone = s.ambient + (1.0 - s.ambient) * (step + 1.0) / bands;
        let c = col[i].map(|v| v * tone);
        let l = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
        let rgb = c.map(|v| ((l + (v - l) * s.saturation).clamp(0.0, 1.0) * 255.0).round() as u8);
        out.put_pixel(i as u32 % sw, i as u32 / sw, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
    }
    // 3. Outlines: compare each pixel with its right and lower neighbour.
    let mut edge = vec![false; n];
    if s.outline_width > 0.0 {
        let differ = |a: usize, b: usize, edge: &mut Vec<bool>| {
            let (da, db) = (depth[a], depth[b]);
            if da == f32::MAX && db == f32::MAX {
                return;
            }
            if da == f32::MAX || db == f32::MAX || (da - db).abs() > s.depth_edge * da.min(db) {
                edge[if da > db { a } else { b }] = true; // the farther side, so lines sit outside shapes
            } else if nrm[a].dot(nrm[b]) < s.crease {
                edge[a] = true;
                edge[b] = true;
            }
        };
        for y in 0..sh as usize {
            for x in 0..sw as usize {
                let i = y * sw as usize + x;
                if x + 1 < sw as usize {
                    differ(i, i + 1, &mut edge);
                }
                if y + 1 < sh as usize {
                    differ(i, i + sw as usize, &mut edge);
                }
            }
        }
    }
    let debug_edges = edge.clone();
    let r = ((s.outline_width * k as f32 - 1.0) / 2.0).round().max(0.0) as i32;
    let oc = image::Rgba([s.outline_color[0], s.outline_color[1], s.outline_color[2], 255]);
    for (i, _) in debug_edges.iter().enumerate().filter(|(_, e)| **e) {
        let (cx, cy) = ((i as u32 % sw) as i32, (i as u32 / sw) as i32);
        for y in (cy - r).max(0)..=(cy + r).min(sh as i32 - 1) {
            for x in (cx - r).max(0)..=(cx + r).min(sw as i32 - 1) {
                out.put_pixel(x as u32, y as u32, oc);
            }
        }
    }
    if let Ok(dir) = std::env::var("BRICKCRAFT_CARTOON_DEBUG") {
        dump(std::path::Path::new(&dir), sw, sh, &depth, &nrm, &col, &debug_edges);
    }
    if k == 1 {
        out
    } else {
        image::imageops::resize(&out, w, h, image::imageops::FilterType::Triangle)
    }
}

/// Writes the G-buffer as pictures (see the module note).
fn dump(dir: &std::path::Path, w: u32, h: u32, depth: &[f32], nrm: &[Vec3], col: &[[f32; 3]], edge: &[bool]) {
    let _ = std::fs::create_dir_all(dir);
    let (lo, hi) = depth.iter().filter(|d| **d != f32::MAX).fold((f32::MAX, f32::MIN), |(a, b), d| (a.min(*d), b.max(*d)));
    let mk = |f: &dyn Fn(usize) -> [u8; 3]| image::RgbImage::from_fn(w, h, |x, y| image::Rgb(f((y * w + x) as usize)));
    let _ = mk(&|i| if depth[i] == f32::MAX { [0; 3] } else { [(255.0 - (depth[i] - lo) / (hi - lo).max(1e-3) * 200.0) as u8; 3] }).save(dir.join("cartoon-depth.png"));
    let _ = mk(&|i| (nrm[i] * 0.5 + Vec3::splat(0.5)).to_array().map(|v| (v * 255.0) as u8)).save(dir.join("cartoon-normal.png"));
    let _ = mk(&|i| col[i].map(|v| (v * 255.0) as u8)).save(dir.join("cartoon-color.png"));
    let _ = mk(&|i| if edge[i] { [255; 3] } else { [0; 3] }).save(dir.join("cartoon-edges.png"));
}

impl crate::editor::Editor {
    /// The visible model from the editor's camera as a cartoon, `w` x `h` pixels (works with no
    /// window; the same mesh as the quick view). The camera is the caller's to set.
    pub fn cartoon(&mut self, w: u32, h: u32, s: &CartoonSettings) -> image::RgbaImage {
        use crate::render::Look;
        let items: Vec<_> = self.visible_instances().into_iter().map(|i| (i, Look::Normal)).collect();
        let mesh = crate::render::build_mesh(&mut self.lib, &items, true);
        render(&mesh, w, h, self.cam.view_proj(w as f32 / h.max(1) as f32), self.cam.view(), s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ldraw::{collect_instances, Document, Library};
    use crate::render::{build_mesh, Camera, Look};

    #[test]
    fn brick_has_outlines_and_few_tones() {
        let mut lib = Library::new(None);
        let doc = Document::parse(b"1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n");
        let items: Vec<_> = collect_instances(&doc, &doc.submodels()[0]).into_iter().map(|i| (i, Look::Normal)).collect();
        let mesh = build_mesh(&mut lib, &items, true);
        let mut cam = Camera::default();
        cam.fit(mesh.bbox.unwrap(), 400.0 / 300.0);
        let s = CartoonSettings { supersample: 1, ..Default::default() };
        let img = render(&mesh, 400, 300, cam.view_proj(400.0 / 300.0), cam.view(), &s);
        let dark = img.pixels().filter(|p| p.0[..3] == s.outline_color).count();
        assert!(dark > 200, "only {dark} outline pixels");
        let tones: std::collections::HashSet<_> = img.pixels().map(|p| p.0).filter(|p| p[..3] != s.outline_color && *p != s.background).collect();
        assert!(!tones.is_empty() && tones.len() <= s.bands as usize, "{} tones: {tones:?}", tones.len());
    }
}
