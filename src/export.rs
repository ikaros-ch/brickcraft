//! Software picture renderer (step pictures, thumbnails) and PDF instruction export.

use crate::ins::{flat_steps, page_shapes, pic_instances, FlatStep, Ins, Pic, Shape};
use crate::ldraw::{Document, Instance, Library};
use crate::render::{build_mesh, Look, Mesh, LIGHT};
use glam::{Mat4, Vec3};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;

// ---------------------------------------------------------------- rasteriser

/// Orthographic picture of a mesh, framed to fit, 2x supersampled.
pub fn raster(mesh: &Mesh, w: u32, h: u32, yaw: f32, pitch: f32, bg: [u8; 3]) -> image::RgbImage {
    raster_zoom(mesh, w, h, yaw, pitch, 1.0, bg)
}

/// `raster`, closer in (`zoom` above 1) or further out.
pub fn raster_zoom(mesh: &Mesh, w: u32, h: u32, yaw: f32, pitch: f32, zoom: f32, bg: [u8; 3]) -> image::RgbImage {
    raster_focus(mesh, w, h, yaw, pitch, zoom, bg, None)
}

/// `raster_zoom` that, closer in, moves towards `focus` (a step's new parts) so they stay in
/// the picture: fully centred on them from zoom 2.
#[allow(clippy::too_many_arguments)]
pub fn raster_focus(mesh: &Mesh, w: u32, h: u32, yaw: f32, pitch: f32, zoom: f32, bg: [u8; 3], focus: Option<crate::ldraw::Aabb>) -> image::RgbImage {
    let (sw, sh) = (w * 2, h * 2);
    let Some(f) = frame(mesh, sw, sh, yaw, pitch, zoom, focus) else { return image::RgbImage::from_pixel(w, h, image::Rgb(bg)) };
    let (view, s, cx, cy) = (f.view, f.s, f.cx, f.cy);
    let proj = |p: [f32; 3]| {
        let v = view.transform_point3(Vec3::from(p));
        Some(Vec3::new(cx + v.x * s, cy - v.y * s, -v.z))
    };
    let img = raster_core(mesh, sw, sh, &proj, [bg[0], bg[1], bg[2], 255]);
    let rgb = image::DynamicImage::ImageRgba8(img).into_rgb8();
    image::imageops::resize(&rgb, w, h, image::imageops::FilterType::Triangle)
}

/// How a picture `sw` x `sh` frames the mesh: the view, the scale (pixels per LDU), the
/// screen point of the view's origin, and the view-space depth range.
pub struct Frame {
    pub view: Mat4,
    pub s: f32,
    pub cx: f32,
    pub cy: f32,
    pub zlo: f32,
    pub zhi: f32,
}

#[allow(clippy::too_many_arguments)]
pub fn frame(mesh: &Mesh, sw: u32, sh: u32, yaw: f32, pitch: f32, zoom: f32, focus: Option<crate::ldraw::Aabb>) -> Option<Frame> {
    let bb = mesh.bbox?;
    let dir = Vec3::new(pitch.cos() * yaw.sin(), -pitch.sin(), pitch.cos() * yaw.cos());
    let c = bb.center();
    let view = glam::camera::rh::view::look_at_mat4(c + dir * 1000.0, c, Vec3::NEG_Y);
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for p in bb.corners() {
        let v = view.transform_point3(p);
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let s = ((sw as f32 * 0.92) / (hi.x - lo.x).max(1.0)).min((sh as f32 * 0.92) / (hi.y - lo.y).max(1.0)) * zoom.clamp(0.1, 10.0);
    let mut mid = ((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0);
    if let Some(f) = focus.filter(|_| zoom > 1.0) {
        let (mut flo, mut fhi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for p in f.corners() {
            let v = view.transform_point3(p);
            flo = flo.min(v);
            fhi = fhi.max(v);
        }
        let k = (zoom - 1.0).min(1.0);
        mid.0 += ((flo.x + fhi.x) / 2.0 - mid.0) * k;
        mid.1 += ((flo.y + fhi.y) / 2.0 - mid.1) * k;
    }
    let (cx, cy) = (sw as f32 / 2.0 - mid.0 * s, sh as f32 / 2.0 + mid.1 * s);
    Some(Frame { view, s, cx, cy, zlo: lo.z, zhi: hi.z })
}

/// `raster_focus` on the graphics card (the same framing, drawn by the GPU at twice the size
/// and shrunk); `None` when there is no card or it can't draw that big.
#[allow(clippy::too_many_arguments)]
pub fn gpu_focus(gpu: &mut crate::render::Headless, mesh: &Mesh, w: u32, h: u32, yaw: f32, pitch: f32, zoom: f32, bg: [u8; 3], focus: Option<crate::ldraw::Aabb>) -> Option<image::RgbImage> {
    let (sw, sh) = (w * 2, h * 2);
    let f = frame(mesh, sw, sh, yaw, pitch, zoom, focus)?;
    // Screen (cx + x*s, cy - y*s) as clip space; depth: nearest point 0, farthest 1.
    let m = 10.0;
    let d = (f.zhi - f.zlo + 2.0 * m).max(1.0);
    let proj = Mat4::from_cols(
        glam::Vec4::new(2.0 * f.s / sw as f32, 0.0, 0.0, 0.0),
        glam::Vec4::new(0.0, 2.0 * f.s / sh as f32, 0.0, 0.0),
        glam::Vec4::new(0.0, 0.0, -1.0 / d, 0.0),
        glam::Vec4::new(2.0 * f.cx / sw as f32 - 1.0, 1.0 - 2.0 * f.cy / sh as f32, (f.zhi + m) / d, 1.0),
    );
    let c = |v: u8| v as f32 / 255.0;
    let img = gpu.picture(mesh, [sw, sh], proj * f.view, [c(bg[0]), c(bg[1]), c(bg[2]), 1.0]).ok()?;
    let rgb = image::DynamicImage::ImageRgba8(img).into_rgb8();
    Some(image::imageops::resize(&rgb, w, h, image::imageops::FilterType::Triangle))
}

/// Picture of a mesh through a perspective view-projection (the editor's own camera).
/// `bg` alpha 0 gives a transparent background.
pub fn raster_view(mesh: &Mesh, w: u32, h: u32, vp: Mat4, view: Mat4, bg: [u8; 4]) -> image::RgbaImage {
    let (sw, sh) = (w * 2, h * 2);
    let proj = |p: [f32; 3]| {
        let c = vp * Vec3::from(p).extend(1.0);
        if c.w <= 1e-3 {
            return None;
        }
        // Depth = distance in front of the camera, so orthographic views sort correctly too.
        let depth = -view.transform_point3(Vec3::from(p)).z;
        Some(Vec3::new((c.x / c.w + 1.0) * 0.5 * sw as f32, (1.0 - c.y / c.w) * 0.5 * sh as f32, depth))
    };
    let img = raster_core(mesh, sw, sh, &proj, bg);
    image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle)
}

/// Z-buffered flat-shaded triangles, then edges, then see-through triangles. `proj` maps a
/// world point to (pixel x, pixel y, depth) or None when it is behind the camera.
fn raster_core(mesh: &Mesh, sw: u32, sh: u32, proj: &dyn Fn([f32; 3]) -> Option<Vec3>, bg: [u8; 4]) -> image::RgbaImage {
    let mut img = image::RgbaImage::from_pixel(sw, sh, image::Rgba(bg));
    let light = Vec3::from(LIGHT).normalize();
    let mut z = vec![f32::MAX; (sw * sh) as usize];
    let tri_pass = |verts: &[crate::render::Vertex], blend: bool, img: &mut image::RgbaImage, z: &mut Vec<f32>| {
        for t in verts.chunks_exact(3) {
            let (Some(a), Some(b), Some(c)) = (proj(t[0].pos), proj(t[1].pos), proj(t[2].pos)) else { continue };
            let p = [a, b, c];
            let area = (p[1].x - p[0].x) * (p[2].y - p[0].y) - (p[2].x - p[0].x) * (p[1].y - p[0].y);
            if area.abs() < 1e-6 {
                continue;
            }
            let (n, col) = (Vec3::from(t[0].nrm), t[0].col);
            let k = 0.5 + 0.5 * n.dot(light).abs();
            // A normal twice as long: the face gives off light (as in render.rs's shader).
            let rgb = [col[0], col[1], col[2]].map(|c| if n.length() > 1.5 { (c * 1.15 + 0.08).min(1.0) } else { c * k });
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
                    // A lit spot is drawn a second time where it already is, over clear faces.
                    if d < z[i] || (blend && d == z[i] && n.length() > 1.5) {
                        let px = img.get_pixel_mut(x as u32, y as u32);
                        if blend {
                            let a = col[3];
                            for c in 0..3 {
                                px.0[c] = (px.0[c] as f32 * (1.0 - a) + rgb[c] * 255.0 * a) as u8;
                            }
                            px.0[3] = px.0[3].max((a * 255.0) as u8);
                        } else {
                            z[i] = d;
                            let v = rgb.map(|v| (v * 255.0).clamp(0.0, 255.0) as u8);
                            px.0 = [v[0], v[1], v[2], 255];
                        }
                    }
                }
            }
        }
    };
    tri_pass(&mesh.opaque, false, &mut img, &mut z);
    for l in mesh.lines.chunks_exact(2) {
        let (Some(a), Some(b)) = (proj(l[0].pos), proj(l[1].pos)) else { continue };
        let n = ((b - a).truncate().length() * 1.5).ceil().clamp(1.0, 20000.0) as i32;
        let rgb = l[0].col.map(|v| (v * 255.0) as u8);
        for k in 0..=n {
            let p = a.lerp(b, k as f32 / n as f32);
            let (x, y) = (p.x as i32, p.y as i32);
            if x < 0 || y < 0 || x >= sw as i32 || y >= sh as i32 {
                continue;
            }
            let i = (y as u32 * sw + x as u32) as usize;
            if p.z <= z[i] + 1.5 {
                img.get_pixel_mut(x as u32, y as u32).0 = [rgb[0], rgb[1], rgb[2], 255];
            }
        }
    }
    tri_pass(&mesh.trans, true, &mut img, &mut z);
    img
}

pub const VIEW_YAW: f32 = 0.6;
pub const VIEW_PITCH: f32 = 0.5;

pub fn part_picture(lib: &mut Library, name: &str, color: u32, size: u32, bg: [u8; 3]) -> image::RgbImage {
    let inst = Instance { line: 0, step: 0, m: Mat4::IDENTITY, color, name: name.to_string(), glow: None, glue: None };
    let mesh = build_mesh(lib, &[(inst, Look::Normal)], true);
    raster(&mesh, size, size, VIEW_YAW, VIEW_PITCH, bg)
}

pub fn png_bytes(img: &image::RgbImage) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let _ = img.write_to(&mut out, image::ImageFormat::Png);
    out.into_inner()
}

// ---------------------------------------------------------------- PDF

struct Pdf {
    objs: Vec<Vec<u8>>,
    pages: Vec<usize>,
}

fn esc(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '(' | ')' | '\\' => format!("\\{c}"),
            c if c.is_ascii() && !c.is_control() => c.to_string(),
            _ => "?".into(),
        })
        .collect()
}

impl Pdf {
    fn new() -> Pdf {
        let mut p = Pdf { objs: vec![Vec::new(), Vec::new()], pages: Vec::new() };
        p.add(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec());
        p.add(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_vec());
        p
    }
    /// Returns the object number (1-based).
    fn add(&mut self, body: Vec<u8>) -> usize {
        self.objs.push(body);
        self.objs.len()
    }
    fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
        let mut v = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
        v.extend_from_slice(data);
        v.extend_from_slice(b"\nendstream");
        v
    }
    fn image(&mut self, img: &image::RgbImage) -> usize {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(img.as_raw()).unwrap();
        let data = z.finish().unwrap();
        let dict = format!(
            "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode",
            img.width(),
            img.height()
        );
        self.add(Pdf::stream(&dict, &data))
    }
    fn page(&mut self, content: &str, images: &[usize], size: [f32; 2]) {
        let c = self.add(Pdf::stream("", content.as_bytes()));
        let xo: String = images.iter().map(|i| format!("/Im{i} {i} 0 R ")).collect();
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Contents {c} 0 R /Resources << /Font << /F1 3 0 R /F2 4 0 R >> /XObject << {xo}>> >> >>",
            size[0].round(),
            size[1].round()
        );
        let p = self.add(page.into_bytes());
        self.pages.push(p);
    }
    fn finish(mut self) -> Vec<u8> {
        self.objs[0] = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
        let kids: String = self.pages.iter().map(|p| format!("{p} 0 R ")).collect();
        self.objs[1] = format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", self.pages.len()).into_bytes();
        let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offs = Vec::new();
        for (i, o) in self.objs.iter().enumerate() {
            offs.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(o);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        let mut x = format!("xref\n0 {}\n0000000000 65535 f \n", self.objs.len() + 1);
        for o in offs {
            let _ = write!(x, "{o:010} 00000 n \n");
        }
        let _ = write!(x, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", self.objs.len() + 1);
        out.extend_from_slice(x.as_bytes());
        out
    }
}

fn text(c: &mut String, font: &str, size: f32, x: f32, y: f32, s: &str) {
    let _ = writeln!(c, "BT /{font} {size} Tf {x} {y} Td ({}) Tj ET", esc(s));
}

fn draw_image(c: &mut String, id: usize, x: f32, y: f32, w: f32, h: f32) {
    let _ = writeln!(c, "q {w} 0 0 {h} {x} {y} cm /Im{id} Do Q");
}

/// The instruction booklet as laid out (`Ins`: Studio's model.ins, or the default layout).
/// Returns the number of pages.
pub fn export_instructions(lib: &mut Library, doc: &Document, ins: &Ins, title: &str, path: &std::path::Path) -> Result<usize, String> {
    let bytes = pages_pdf(lib, doc, ins, title);
    let pages = count_pages(&bytes);
    std::fs::write(path, bytes).map_err(|e| e.to_string())?;
    Ok(pages)
}

pub fn count_pages(pdf: &[u8]) -> usize {
    String::from_utf8_lossy(pdf).matches("/Type /Page ").count()
}

const PT_PER_MM: f32 = 72.0 / 25.4;

/// Pictures for pages (steps, parts, submodels, the model, pictures from the file), drawn in
/// software and kept by what they show and their size. Keep one while the model is unchanged.
#[derive(Default)]
pub struct PicCache {
    map: HashMap<String, image::RgbImage>,
    /// The graphics card for step pictures, opened on first use (`Err` = none: software).
    gpu: Option<Result<crate::render::Headless, String>>,
}

impl PicCache {
    pub fn get(&mut self, lib: &mut Library, doc: &Document, steps: &[FlatStep], ins: &Ins, pic: &Pic, w: u32, h: u32) -> &image::RgbImage {
        let (w, h) = (w.clamp(8, 2400), h.clamp(8, 2400));
        let fade = matches!(pic, Pic::Step(..)) && ins.highlight_new();
        let key = format!("{pic:?}/{w}x{h}/{fade}");
        let gpu = &mut self.gpu;
        self.map.entry(key).or_insert_with(|| {
            let white = [255, 255, 255];
            match pic {
                Pic::File(path) => match ins.image(path).and_then(|b| image::load_from_memory(b).ok()) {
                    Some(img) => {
                        let rgba = img.into_rgba8();
                        let mut flat = image::RgbImage::from_pixel(rgba.width(), rgba.height(), image::Rgb(white));
                        for (x, y, p) in rgba.enumerate_pixels() {
                            let a = p[3] as f32 / 255.0;
                            let mix = |c: u8| (c as f32 * a + 255.0 * (1.0 - a)) as u8;
                            flat.put_pixel(x, y, image::Rgb([mix(p[0]), mix(p[1]), mix(p[2])]));
                        }
                        image::imageops::resize(&flat, w, h, image::imageops::FilterType::Triangle)
                    }
                    None => image::RgbImage::from_pixel(w, h, image::Rgb([235, 235, 235])),
                },
                _ => {
                    let insts = pic_instances(pic, doc, steps);
                    // A step's new parts: zooming in keeps them in the picture.
                    let focus = match pic {
                        Pic::Step(k, Some(v)) if v.zoom > 1.0 => insts.iter().filter(|i| i.step == steps[*k].step).map(|i| lib.part(&i.name).body().transformed(&i.m)).reduce(|a, b| crate::ldraw::Aabb { min: a.min.min(b.min), max: a.max.max(b.max) }),
                        _ => None,
                    };
                    // Earlier steps paler when the layout asks for it: the new parts stand out.
                    let now = match pic {
                        Pic::Step(k, _) => steps[*k].step,
                        _ => 0,
                    };
                    let items: Vec<_> = insts.into_iter().map(|i| {
                        let look = if fade && i.step < now { Look::Faded } else { Look::Normal };
                        (i, look)
                    }).collect();
                    let (yaw, pitch, zoom) = match pic {
                        Pic::Step(_, Some(v)) => (v.yaw.to_radians(), v.pitch.to_radians(), v.zoom),
                        _ => (VIEW_YAW, VIEW_PITCH, 1.0),
                    };
                    let mesh = build_mesh(lib, &items, true);
                    // BRICKCRAFT_SOFTWARE_PICTURES=1 draws them on the processor (checks, comparisons).
                    if std::env::var_os("BRICKCRAFT_SOFTWARE_PICTURES").is_none() {
                        if let Ok(g) = gpu.get_or_insert_with(crate::render::Headless::new) {
                            if let Some(img) = gpu_focus(g, &mesh, w, h, yaw, pitch, zoom, white, focus) {
                                return img;
                            }
                        }
                    }
                    raster_focus(&mesh, w, h, yaw, pitch, zoom, white, focus)
                }
            }
        })
    }
}

/// Page pictures are drawn at this many dots per inch in PDFs.
const PDF_DPI: f32 = 170.0;

/// Every part's description, for the names on instruction pages.
fn part_names(lib: &mut Library, doc: &Document) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for sm in doc.submodels() {
        for i in crate::ldraw::collect_instances(doc, &sm) {
            let k = i.name.to_lowercase();
            if !m.contains_key(&k) {
                let d = lib.description(&i.name);
                m.insert(k, d);
            }
        }
    }
    m
}

pub fn pages_pdf(lib: &mut Library, doc: &Document, ins: &Ins, title: &str) -> Vec<u8> {
    let steps = flat_steps(doc);
    let descs = part_names(lib, doc);
    let setup = ins.setup();
    let pages = ins.pages(steps.len());
    let (pw, ph) = (setup.w * PT_PER_MM, setup.h * PT_PER_MM);
    let mut pdf = Pdf::new();
    let mut cache = PicCache::default();
    let mut ids: HashMap<String, usize> = HashMap::new();
    let k = PT_PER_MM;
    for (i, page) in pages.iter().enumerate() {
        let mut c = String::new();
        let mut used: Vec<usize> = Vec::new();
        let shapes = page_shapes(page, i, pages.len(), &steps, doc, title, &setup, &crate::ins::PartNames { desc: &descs, colours: &lib.colours });
        for sh in shapes {
            match sh {
                Shape::Rect { r, fill, stroke } => {
                    let (x, y, w, h) = (r[0] * k, ph - (r[1] + r[3]) * k, r[2] * k, r[3] * k);
                    if let Some(f) = fill {
                        let _ = writeln!(c, "{} {} {} rg {x} {y} {w} {h} re f", f[0] as f32 / 255.0, f[1] as f32 / 255.0, f[2] as f32 / 255.0);
                    }
                    if let Some((s, t)) = stroke {
                        let _ = writeln!(c, "{} {} {} RG {} w {x} {y} {w} {h} re S", s[0] as f32 / 255.0, s[1] as f32 / 255.0, s[2] as f32 / 255.0, t * k);
                    }
                }
                Shape::Pic { r, pic } => {
                    let (w, h) = ((r[2] / 25.4 * PDF_DPI) as u32, (r[3] / 25.4 * PDF_DPI) as u32);
                    let key = format!("{pic:?}/{w}x{h}");
                    let id = match ids.get(&key) {
                        Some(id) => *id,
                        None => {
                            let img = cache.get(lib, doc, &steps, ins, &pic, w, h).clone();
                            let id = pdf.image(&img);
                            ids.insert(key, id);
                            id
                        }
                    };
                    draw_image(&mut c, id, r[0] * k, ph - (r[1] + r[3]) * k, r[2] * k, r[3] * k);
                    if !used.contains(&id) {
                        used.push(id);
                    }
                }
                Shape::Text { x, y, size, bold, color, text: t } => {
                    let _ = writeln!(c, "{} {} {} rg", color[0] as f32 / 255.0, color[1] as f32 / 255.0, color[2] as f32 / 255.0);
                    text(&mut c, if bold { "F2" } else { "F1" }, size * k, x * k, ph - (y + size * 0.8) * k, &t);
                    let _ = writeln!(c, "0 g");
                }
                Shape::Poly { pts, fill, stroke } => {
                    let path: Vec<String> = pts.iter().enumerate().map(|(n, p)| format!("{} {} {}", p[0] * k, ph - p[1] * k, if n == 0 { "m" } else { "l" })).collect();
                    let rgb = |c: [u8; 3]| format!("{} {} {}", c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0);
                    if let Some(f) = fill {
                        let _ = writeln!(c, "{} rg {} h f", rgb(f), path.join(" "));
                    }
                    if let Some((s, t)) = stroke {
                        let _ = writeln!(c, "{} RG {} w {} h S", rgb(s), t * k, path.join(" "));
                    }
                    let _ = writeln!(c, "0 g");
                }
                Shape::Line { pts, width, color, head } => {
                    let col = format!("{} {} {}", color[0] as f32 / 255.0, color[1] as f32 / 255.0, color[2] as f32 / 255.0);
                    let path: Vec<String> = pts.iter().enumerate().map(|(n, p)| format!("{} {} {}", p[0] * k, ph - p[1] * k, if n == 0 { "m" } else { "l" })).collect();
                    let _ = writeln!(c, "{col} RG {} w {} S", width * k, path.join(" "));
                    if head {
                        if let Some(tri) = arrow_head(&pts, width) {
                            let t: Vec<String> = tri.iter().enumerate().map(|(n, p)| format!("{} {} {}", p[0] * k, ph - p[1] * k, if n == 0 { "m" } else { "l" })).collect();
                            let _ = writeln!(c, "{col} rg {} h f 0 g", t.join(" "));
                        }
                    }
                }
            }
        }
        pdf.page(&c, &used, [pw, ph]);
    }
    pdf.finish()
}

/// The filled head at the end of an arrow (mm), if it has a direction.
fn arrow_head(pts: &[[f32; 2]], width: f32) -> Option<[[f32; 2]; 3]> {
    let (a, b) = (pts.get(pts.len().wrapping_sub(2))?, pts.last()?);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-3 {
        return None;
    }
    let (ux, uy) = (dx / len, dy / len);
    let s = (width * 4.0).max(2.5);
    let base = [b[0] - ux * s, b[1] - uy * s];
    Some([*b, [base[0] - uy * s * 0.5, base[1] + ux * s * 0.5], [base[0] + uy * s * 0.5, base[1] - ux * s * 0.5]])
}

// ---------------------------------------------------------------- PNG pages

/// Fills polygons (nonzero winding) with 4 sub-rows per pixel and exact horizontal coverage.
fn fill_polys(img: &mut image::RgbaImage, polys: &[Vec<[f32; 2]>], color: [u8; 3]) {
    let (mut y0, mut y1) = (f32::MAX, f32::MIN);
    for p in polys.iter().flatten() {
        y0 = y0.min(p[1]);
        y1 = y1.max(p[1]);
    }
    if y0 > y1 {
        return;
    }
    let (w, h) = (img.width() as i32, img.height() as i32);
    let mut cov = vec![0f32; w as usize + 2];
    for py in (y0.floor() as i32).max(0)..(y1.ceil() as i32).min(h) {
        cov.iter_mut().for_each(|c| *c = 0.0);
        let (mut lo, mut hi) = (i32::MAX, i32::MIN);
        for sub in 0..4 {
            let sy = py as f32 + (sub as f32 + 0.5) / 4.0;
            let mut xs: Vec<(f32, i32)> = Vec::new();
            for poly in polys {
                for k in 0..poly.len() {
                    let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
                    if (a[1] <= sy && b[1] > sy) || (b[1] <= sy && a[1] > sy) {
                        let t = (sy - a[1]) / (b[1] - a[1]);
                        xs.push((a[0] + t * (b[0] - a[0]), if b[1] > a[1] { 1 } else { -1 }));
                    }
                }
            }
            xs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut wind = 0;
            for k in 0..xs.len() {
                wind += xs[k].1;
                if wind != 0 && k + 1 < xs.len() {
                    let (xa, xb) = (xs[k].0.max(0.0), xs[k + 1].0.min(w as f32));
                    if xb <= xa {
                        continue;
                    }
                    let (ia, ib) = (xa.floor() as i32, xb.floor() as i32);
                    lo = lo.min(ia);
                    hi = hi.max(ib);
                    if ia == ib {
                        cov[ia as usize] += (xb - xa) / 4.0;
                    } else {
                        cov[ia as usize] += (ia as f32 + 1.0 - xa) / 4.0;
                        for x in ia + 1..ib {
                            cov[x as usize] += 0.25;
                        }
                        if (ib as usize) < cov.len() {
                            cov[ib as usize] += (xb - ib as f32) / 4.0;
                        }
                    }
                }
            }
        }
        for x in lo.max(0)..=hi.min(w - 1) {
            let a = cov[x as usize].min(1.0);
            if a > 0.0 {
                let p = img.get_pixel_mut(x as u32, py as u32);
                for c in 0..3 {
                    p[c] = (p[c] as f32 * (1.0 - a) + color[c] as f32 * a) as u8;
                }
            }
        }
    }
}

/// Glyph outlines as polygons.
struct GlyphPen {
    polys: Vec<Vec<[f32; 2]>>,
    cur: Vec<[f32; 2]>,
    at: [f32; 2],
    ox: f32,
    oy: f32,
}

impl GlyphPen {
    fn p(&self, x: f32, y: f32) -> [f32; 2] {
        [self.ox + x, self.oy - y]
    }
}

impl skrifa::outline::OutlinePen for GlyphPen {
    fn move_to(&mut self, x: f32, y: f32) {
        if self.cur.len() > 2 {
            self.polys.push(std::mem::take(&mut self.cur));
        }
        self.cur.clear();
        self.at = [x, y];
        self.cur.push(self.p(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.at = [x, y];
        self.cur.push(self.p(x, y));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let a = self.at;
        for i in 1..=6 {
            let t = i as f32 / 6.0;
            let u = 1.0 - t;
            self.cur.push(self.p(u * u * a[0] + 2.0 * u * t * cx + t * t * x, u * u * a[1] + 2.0 * u * t * cy + t * t * y));
        }
        self.at = [x, y];
    }
    fn curve_to(&mut self, c0x: f32, c0y: f32, c1x: f32, c1y: f32, x: f32, y: f32) {
        let a = self.at;
        for i in 1..=8 {
            let t = i as f32 / 8.0;
            let u = 1.0 - t;
            let f = |p0: f32, p1: f32, p2: f32, p3: f32| u * u * u * p0 + 3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t * p3;
            self.cur.push(self.p(f(a[0], c0x, c1x, x), f(a[1], c0y, c1y, y)));
        }
        self.at = [x, y];
    }
    fn close(&mut self) {
        if self.cur.len() > 2 {
            self.polys.push(std::mem::take(&mut self.cur));
        }
        self.cur.clear();
    }
}

/// Draws text with egui's bundled Ubuntu font; `top` is the top of the em box, `px` its size.
fn draw_text(img: &mut image::RgbaImage, x: f32, top: f32, px: f32, bold: bool, color: [u8; 3], text: &str) {
    use skrifa::prelude::*;
    let Ok(font) = FontRef::new(epaint_default_fonts::UBUNTU_LIGHT) else { return };
    let size = Size::new(px);
    let metrics = font.glyph_metrics(size, LocationRef::default());
    let outlines = font.outline_glyphs();
    let charmap = font.charmap();
    let mut pen = GlyphPen { polys: Vec::new(), cur: Vec::new(), at: [0.0; 2], ox: x, oy: top + px * 0.8 };
    for ch in text.chars() {
        let gid = charmap.map(ch).unwrap_or(GlyphId::NOTDEF);
        if let Some(g) = outlines.get(gid) {
            let _ = g.draw(skrifa::outline::DrawSettings::unhinted(size, LocationRef::default()), &mut pen);
            if bold {
                pen.ox += px * 0.035;
                let _ = g.draw(skrifa::outline::DrawSettings::unhinted(size, LocationRef::default()), &mut pen);
                pen.ox -= px * 0.035;
            }
        }
        pen.ox += metrics.advance_width(gid).unwrap_or(px * 0.5) + if bold { px * 0.035 } else { 0.0 };
    }
    fill_polys(img, &pen.polys, color);
}

/// One page as a picture at `dpi` (the designer shows these; PNG export writes them).
pub fn page_image(lib: &mut Library, doc: &Document, ins: &Ins, title: &str, index: usize, dpi: f32, cache: &mut PicCache) -> Option<image::RgbaImage> {
    let steps = flat_steps(doc);
    let descs = part_names(lib, doc);
    let setup = ins.setup();
    let pages = ins.pages(steps.len());
    let page = pages.get(index)?;
    let k = dpi / 25.4;
    let mut img = image::RgbaImage::from_pixel((setup.w * k) as u32, (setup.h * k) as u32, image::Rgba([255, 255, 255, 255]));
    let rect = |img: &mut image::RgbaImage, r: [f32; 4], col: [u8; 3]| {
        fill_polys(img, &[vec![[r[0] * k, r[1] * k], [(r[0] + r[2]) * k, r[1] * k], [(r[0] + r[2]) * k, (r[1] + r[3]) * k], [r[0] * k, (r[1] + r[3]) * k]]], col);
    };
    let shapes = page_shapes(page, index, pages.len(), &steps, doc, title, &setup, &crate::ins::PartNames { desc: &descs, colours: &lib.colours });
    for sh in shapes {
        match sh {
            Shape::Rect { r, fill, stroke } => {
                if let Some(f) = fill {
                    rect(&mut img, r, f);
                }
                if let Some((s, t)) = stroke {
                    for e in [[r[0], r[1], r[2], t], [r[0], r[1] + r[3] - t, r[2], t], [r[0], r[1], t, r[3]], [r[0] + r[2] - t, r[1], t, r[3]]] {
                        rect(&mut img, e, s);
                    }
                }
            }
            Shape::Pic { r, pic } => {
                let (w, h) = ((r[2] * k).round() as u32, (r[3] * k).round() as u32);
                let p = cache.get(lib, doc, &steps, ins, &pic, w, h);
                let (ox, oy) = ((r[0] * k).round() as i64, (r[1] * k).round() as i64);
                for (x, y, c) in p.enumerate_pixels() {
                    let (tx, ty) = (ox + x as i64, oy + y as i64);
                    if tx >= 0 && ty >= 0 && (tx as u32) < img.width() && (ty as u32) < img.height() && c.0 != [255, 255, 255] {
                        img.put_pixel(tx as u32, ty as u32, image::Rgba([c[0], c[1], c[2], 255]));
                    }
                }
            }
            Shape::Text { x, y, size, bold, color, text } => draw_text(&mut img, x * k, y * k, size * k, bold, color, &text),
            Shape::Poly { pts, fill, stroke } => {
                let scaled: Vec<[f32; 2]> = pts.iter().map(|p| [p[0] * k, p[1] * k]).collect();
                if let Some(f) = fill {
                    fill_polys(&mut img, std::slice::from_ref(&scaled), f);
                }
                if let Some((s, t)) = stroke {
                    let hw = (t * k / 2.0).max(0.5);
                    for i in 0..scaled.len() {
                        let (a, b) = (scaled[i], scaled[(i + 1) % scaled.len()]);
                        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                        let len = (dx * dx + dy * dy).sqrt().max(1e-3);
                        let (nx, ny) = (-dy / len * hw, dx / len * hw);
                        fill_polys(&mut img, &[vec![[a[0] + nx, a[1] + ny], [b[0] + nx, b[1] + ny], [b[0] - nx, b[1] - ny], [a[0] - nx, a[1] - ny]]], s);
                    }
                }
            }
            Shape::Line { pts, width, color, head } => {
                let hw = (width * k / 2.0).max(0.6);
                let mut polys = Vec::new();
                for s in pts.windows(2) {
                    let (a, b) = ([s[0][0] * k, s[0][1] * k], [s[1][0] * k, s[1][1] * k]);
                    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                    let len = (dx * dx + dy * dy).sqrt().max(1e-3);
                    let (nx, ny) = (-dy / len * hw, dx / len * hw);
                    polys.push(vec![[a[0] + nx, a[1] + ny], [b[0] + nx, b[1] + ny], [b[0] - nx, b[1] - ny], [a[0] - nx, a[1] - ny]]);
                }
                if head {
                    if let Some(t) = arrow_head(&pts, width) {
                        polys.push(t.iter().map(|p| [p[0] * k, p[1] * k]).collect());
                    }
                }
                for p in polys {
                    fill_polys(&mut img, &[p], color);
                }
            }
        }
    }
    Some(img)
}

/// Every page as page-001.png, page-002.png ... in `dir`. Returns the files.
pub fn pages_png(lib: &mut Library, doc: &Document, ins: &Ins, title: &str, dir: &std::path::Path, dpi: f32) -> Result<Vec<std::path::PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let n = ins.pages(flat_steps(doc).len()).len();
    let mut cache = PicCache::default();
    let mut out = Vec::new();
    for i in 0..n {
        let img = page_image(lib, doc, ins, title, i, dpi, &mut cache).ok_or("page missing")?;
        let p = dir.join(format!("page-{:03}.png", i + 1));
        img.save(&p).map_err(|e| e.to_string())?;
        out.push(p);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ldraw::collect_instances;

    #[test]
    fn step_picture_has_content() {
        let mut lib = Library::new(None);
        let doc = Document::parse(crate::builtin::demo_model().as_bytes());
        let inst = collect_instances(&doc, &doc.submodels()[0]);
        let items: Vec<_> = inst.into_iter().map(|i| (i, Look::Normal)).collect();
        let img = raster(&build_mesh(&mut lib, &items, true), 700, 420, VIEW_YAW, VIEW_PITCH, [255, 255, 255]);
        let drawn = img.pixels().filter(|p| p.0 != [255, 255, 255]).count();
        assert!(drawn > 700 * 420 / 10, "only {drawn} pixels drawn");
        let _ = img.save(std::env::temp_dir().join("brickcraft-step.png"));
    }
}
