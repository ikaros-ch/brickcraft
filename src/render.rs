//! Meshes, the orbit camera and the wgpu renderer (draws into an offscreen texture that
//! egui shows as an image).

use crate::ldraw::{Aabb, ColourTable, Instance, Library, PartGeom};
use eframe::egui;
use eframe::egui_wgpu::{self, wgpu};
use glam::{Mat4, Vec2, Vec3};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub nrm: [f32; 3],
    pub col: [f32; 4],
}

#[derive(Clone, Default)]
pub struct Mesh {
    pub opaque: Vec<Vertex>,
    pub trans: Vec<Vertex>,
    pub lines: Vec<Vertex>,
    pub bbox: Option<Aabb>,
    /// For `draw_driven`: what is seen of it from far away, and the plates and tiles that it lays on the floor.
    pub far: Option<Box<Mesh>>,
    pub mosaic: Option<std::sync::Arc<Mosaic>>,
    /// Ground that isn't level.
    pub hills: Option<std::sync::Arc<Hills>>,
}

/// Ground made of plates in steps: the pieces that lie on top, and the tops and sides of its steps, each as
/// [x, z, wide, deep, high, low, side, 0] in studs and plates (`vs_hill`).
pub struct Hills {
    pub cells: std::sync::Arc<Mosaic>,
    pub faces: Vec<[u16; 8]>,
    pub lots: Vec<Lot>,
}

/// Some of its faces that are near each other, and the box round them (LDU).
pub struct Lot {
    pub faces: std::ops::Range<u32>,
    pub low: [f32; 3],
    pub high: [f32; 3],
}

/// Plates and tiles that lie on the floor, one cell for each stud.
pub struct Mosaic {
    /// Where the first cell begins (LDU, x and z), and how many are in a row.
    pub low: [f32; 2],
    pub wide: u32,
    /// The colour, and what there is besides (`LIES` and so on).
    pub cells: Vec<[u8; 4]>,
}

/// Bits of a cell: something lies there, it has a stud, a piece begins there (to the left, above).
pub const LIES: u8 = 1;
pub const STUD: u8 = 2;
pub const LEFT: u8 = 4;
pub const ABOVE: u8 = 8;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Look {
    Normal,
    Selected,
    Ghost,
    /// Overlaps another part (collision display on).
    Colliding,
    /// Marked by the stability check: not attached to the main build.
    Unstable,
    /// Drawn wholly in this LDraw colour (the clutch-power test's marks).
    Paint(u32),
    /// Normal, with the light it gives off (`Instance::glow`): bright and unshaded.
    Lit,
    /// An earlier step's part in an instruction picture: paler, so the new parts stand out.
    Faded,
}

/// Selection colour: the theme's blue accent.
pub const HIGHLIGHT: [f32; 3] = [0.18, 0.52, 1.0];
pub const COLLIDE: [f32; 3] = [0.95, 0.12, 0.12];
pub const UNSTABLE: [f32; 3] = [1.0, 0.72, 0.0];

/// Seams between bricks (setting `seams`, on unless turned off): each part is drawn a shade lighter
/// or darker than its neighbour, so bricks that touch show where one ends instead of looking like
/// one block. They keep their real size: with a gap between them they look badly joined up close.
/// A photo-real render has no edge lines, so there each part is `SEAM` LDU smaller on every side.
static SEAMS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
pub const SEAM: f32 = 0.35;

pub fn seams_on() -> bool {
    SEAMS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Turns them on or off. The automatic tests can't: they run side by side in one program, and one
/// would change the picture that another is measuring.
pub fn set_seams(on: bool) {
    if !cfg!(test) {
        SEAMS.store(on, std::sync::atomic::Ordering::Relaxed);
    }
}

/// `m` with the part pulled in by `SEAM` on each side of its body box `body`, for photo-real renders
/// (as it is when seams are off). Sides thinner than a few seams stay as they are.
pub fn seam_matrix(m: &Mat4, body: Aabb) -> Mat4 {
    if !seams_on() || body.is_empty() {
        return *m;
    }
    let (c, e) = (body.center(), body.max - body.min);
    let f = |d: f32| if d > 4.0 * SEAM { 1.0 - 2.0 * SEAM / d } else { 1.0 };
    *m * Mat4::from_translation(c) * Mat4::from_scale(Vec3::new(f(e.x), f(e.y), f(e.z))) * Mat4::from_translation(-c)
}

/// How much lighter (> 1) or darker (< 1) part `line` is drawn, up to 6 %, the same each time.
pub fn seam_shade(line: usize) -> f32 {
    if !seams_on() {
        return 1.0;
    }
    let h = (line as u32).wrapping_mul(2_654_435_761) >> 24;
    0.94 + 0.12 * h as f32 / 255.0
}

pub fn build_mesh(lib: &mut Library, items: &[(Instance, Look)], edges: bool) -> Mesh {
    mesh_of(lib, items, edges, seams_on())
}

/// The mesh in the parts' own colours, not a shade apart (3D files for other programs and printing).
pub fn build_mesh_exact(lib: &mut Library, items: &[(Instance, Look)], edges: bool) -> Mesh {
    mesh_of(lib, items, edges, false)
}

/// How long the normal of a face is that gives off light this strong.
pub(crate) fn glowing(strength: f32) -> f32 {
    2.0 + strength.clamp(0.0, 100.0) * 0.01
}

/// A light that a piece carries: the middle of some of its glowing faces.
#[derive(Clone, Copy, Debug)]
struct Shine {
    at: Vec3,
    colour: Vec3,
    /// Area times strength.
    power: f32,
}

/// So many lights at most fall on what is round them in one picture, those that matter most.
const SHINES: usize = 24;

/// What glows in this mesh, faces that are near each other as one light.
fn shines(m: &Mesh, size: f32) -> Vec<Shine> {
    let wide = (size * 0.5).max(60.0);
    let mut lots: std::collections::HashMap<[i32; 3], Shine> = Default::default();
    for f in m.opaque.chunks_exact(3) {
        let long = Vec3::from(f[0].nrm).length();
        if long < 1.5 {
            continue;
        }
        let p = [0, 1, 2].map(|k| Vec3::from(f[k].pos));
        let power = (p[1] - p[0]).cross(p[2] - p[0]).length() * 0.5 * ((long - 2.0) * 100.0).max(1.0);
        let mid = (p[0] + p[1] + p[2]) / 3.0;
        let s = lots.entry((mid / wide).round().to_array().map(|x| x as i32)).or_insert(Shine { at: Vec3::ZERO, colour: Vec3::ZERO, power: 0.0 });
        s.at += mid * power;
        s.colour += Vec3::new(f[0].col[0], f[0].col[1], f[0].col[2]) * power;
        s.power += power;
    }
    let mut all: Vec<Shine> = lots.into_values().filter(|s| s.power > 1.0).map(|s| Shine { at: s.at / s.power, colour: s.colour / s.power, power: s.power }).collect();
    all.sort_by(|a, b| b.power.total_cmp(&a.power));
    all.truncate(8);
    all
}

/// How much of a lit spot is seen through the clear faces in front of it.
const THROUGH: f32 = 0.75;

fn mesh_of(lib: &mut Library, items: &[(Instance, Look)], edges: bool, seams: bool) -> Mesh {
    let shapes: Vec<_> = items.iter().map(|(i, _)| lib.part(&i.name)).collect();
    let [mut mesh, through] = drawn_apart(&shapes, &lib.colours, items, edges, seams);
    mesh.trans.extend(through.trans);
    mesh
}

/// The parts, whose shapes are these, and apart from them the lit spots again, which are to be drawn after all else.
pub(crate) fn drawn_apart(shapes: &[std::sync::Arc<PartGeom>], colours: &ColourTable, items: &[(Instance, Look)], edges: bool, seams: bool) -> [Mesh; 2] {
    let mut mesh = Mesh::default();
    mesh.opaque.reserve(shapes.iter().map(|g| g.tris.len() * 3).sum());
    mesh.lines.reserve(shapes.iter().map(|g| g.edges.len() * 2).sum());
    let mut bb = Aabb::empty();
    // The lit spots again, drawn last: they shine through clear faces in front of them.
    let mut through: Vec<Vertex> = Vec::new();
    for ((inst, look), g) in items.iter().zip(shapes) {
        let lights = inst.glow.as_ref().filter(|_| matches!(look, Look::Lit | Look::Selected));
        let whole = lights.and_then(|l| l.whole).filter(|_| *look == Look::Lit);
        let shining = crate::lamp::shining(g, lights);
        let m = inst.m;
        let shade = if seams && whole.is_none() && matches!(look, Look::Normal | Look::Lit | Look::Paint(_)) { seam_shade(inst.line) } else { 1.0 };
        // A lit spot is solid and in the light's colour, paler when it is turned down.
        let lamp = |own: [f32; 4], l: &crate::lamp::Lit| {
            let k = 0.35 + 0.65 * l.percent as f32 / 100.0;
            let mix = |c: usize| own[c] * (1.0 - k) + l.color[c] as f32 / 255.0 * k;
            [mix(0), mix(1), mix(2), 1.0]
        };
        for (face, (v, c)) in g.tris.iter().enumerate() {
            let code = match look {
                Look::Paint(p) => *p,
                _ if *c == 16 => inst.color,
                _ => *c,
            };
            let colour = colours.get(code);
            let mut col = colour.rgba.map(|x| x as f32 / 255.0);
            match look {
                Look::Selected => {
                    for k in 0..3 {
                        col[k] = col[k] * 0.6 + HIGHLIGHT[k] * 0.4;
                    }
                }
                Look::Ghost => col[3] = col[3].min(0.55),
                Look::Faded => {
                    for k in 0..3 {
                        col[k] = col[k] * 0.4 + 0.6;
                    }
                }
                Look::Colliding => {
                    for k in 0..3 {
                        col[k] = col[k] * 0.45 + COLLIDE[k] * 0.55;
                    }
                }
                Look::Unstable => {
                    for k in 0..3 {
                        col[k] = col[k] * 0.45 + UNSTABLE[k] * 0.55;
                    }
                }
                Look::Normal | Look::Lit | Look::Paint(_) => {}
            }
            for k in 0..3 {
                col[k] = whole.map_or(col[k] * shade, |g| col[k] * 0.15 + g.color[k] as f32 / 255.0).min(1.0);
            }
            let spot = shining.faces.get(&(face as u32));
            if let Some((l, _)) = spot {
                col = lamp(colour.rgba.map(|x| x as f32 / 255.0), l);
            }
            let p = v.map(|p| m.transform_point3(p));
            let mut n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            // A normal twice as long tells the shader the face gives off light, and what it is longer than that how much.
            if let Some(s) = spot.map(|s| s.1).or(whole.map(|g| g.strength)) {
                n *= glowing(s);
            }
            if spot.is_some() {
                through.extend(p.map(|q| Vertex { pos: q.into(), nrm: n.into(), col: [col[0], col[1], col[2], THROUGH] }));
            }
            let target = if col[3] < 0.99 { &mut mesh.trans } else { &mut mesh.opaque };
            for q in p {
                bb.add(q);
                target.push(Vertex { pos: q.into(), nrm: n.into(), col });
            }
        }
        let own = colours.get(inst.color).rgba.map(|x| x as f32 / 255.0);
        for (v, (l, s)) in &shining.patches {
            let p = v.map(|p| m.transform_point3(p));
            let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero() * glowing(*s);
            let col = lamp(own, l);
            mesh.opaque.extend(p.map(|q| Vertex { pos: q.into(), nrm: n.into(), col }));
            through.extend(p.map(|q| Vertex { pos: q.into(), nrm: n.into(), col: [col[0], col[1], col[2], THROUGH] }));
        }
        if edges || matches!(look, Look::Selected | Look::Colliding | Look::Unstable) {
            let ec = match look {
                Look::Selected => [HIGHLIGHT[0], HIGHLIGHT[1], HIGHLIGHT[2], 1.0],
                Look::Colliding => [COLLIDE[0], COLLIDE[1], COLLIDE[2], 1.0],
                Look::Unstable => [UNSTABLE[0], UNSTABLE[1], UNSTABLE[2], 1.0],
                _ => {
                    let e = colours.get(if let Look::Paint(p) = look { *p } else { inst.color }).edge;
                    [e[0] as f32 / 255.0, e[1] as f32 / 255.0, e[2] as f32 / 255.0, 1.0]
                }
            };
            for e in &g.edges {
                for p in e {
                    let q = m.transform_point3(*p);
                    mesh.lines.push(Vertex { pos: q.into(), nrm: [0.0; 3], col: ec });
                }
            }
        }
    }
    if !bb.is_empty() {
        mesh.bbox = Some(bb);
    }
    [mesh, Mesh { trans: through, ..Default::default() }]
}

/// How far the workplane reaches under a build, in studs: [from x, to x, from z, to z]. The build
/// with 8 studs of room, in whole blocks of 8, at least 32 wide and never beyond 2000 from the origin.
pub fn ground_area(build: &Aabb) -> [i32; 4] {
    if build.is_empty() {
        return [-16, 16, -16, 16];
    }
    let side = |min: f32, max: f32| {
        // The hair off: a turned plate that ends on a block edge must not add a block.
        let block = |v: f32| (v.clamp(-2000.0, 2000.0) / 8.0) as i32 * 8;
        let mut lo = block(((min / 20.0 - 8.0) / 8.0 + 0.001).floor() * 8.0).min(2000 - 32);
        let mut hi = block(((max / 20.0 + 8.0) / 8.0 - 0.001).ceil() * 8.0).max(-2000 + 32);
        if hi - lo < 32 {
            lo = (lo - 8).max(-2000);
        }
        hi = hi.max(lo + 32);
        (lo, hi)
    };
    let ((x0, x1), (z0, z1)) = (side(build.min.x, build.max.x), side(build.min.z, build.max.z));
    [x0, x1, z0, z1]
}

/// Light grey stud grid on the ground over `area` (studs, as `ground_area` gives it), at height `y`
/// (LDraw y points down; 0 = ground).
pub fn add_ground_grid(mesh: &mut Mesh, area: [i32; 4], y: f32, col: [f32; 4]) {
    let [x0, x1, z0, z1] = area;
    let at = |i: i32| (i * 20) as f32;
    let along_z = (x0..=x1).map(|i| ([at(i), y, at(z0)], [at(i), y, at(z1)]));
    let along_x = (z0..=z1).map(|i| ([at(x0), y, at(i)], [at(x1), y, at(i)]));
    for (a, b) in along_z.chain(along_x) {
        mesh.lines.push(Vertex { pos: a, nrm: [0.0; 3], col });
        mesh.lines.push(Vertex { pos: b, nrm: [0.0; 3], col });
    }
}

// ---------------------------------------------------------------- camera

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub dist: f32,
    pub fov: f32,
    /// Orthographic (no perspective) projection.
    pub ortho: bool,
    /// It sees at least so far.
    pub sees: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Camera { target: Vec3::new(0.0, -20.0, 0.0), yaw: 0.6, pitch: 0.5, dist: 500.0, fov: 35f32.to_radians(), ortho: false, sees: 0.0 }
    }
}

impl Camera {
    pub fn dir(&self) -> Vec3 {
        Vec3::new(self.pitch.cos() * self.yaw.sin(), -self.pitch.sin(), self.pitch.cos() * self.yaw.cos())
    }
    pub fn eye(&self) -> Vec3 {
        self.target + self.dir() * self.dist
    }
    pub fn view(&self) -> Mat4 {
        glam::camera::rh::view::look_at_mat4(self.eye(), self.target, Vec3::NEG_Y)
    }
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let far = (self.dist * 20.0 + 5000.0).max(self.sees);
        let p = if self.ortho {
            // Same apparent size at the target as the perspective view.
            let h = self.dist * (self.fov * 0.5).tan();
            let w = h * aspect.max(0.01);
            glam::camera::rh::proj::directx::orthographic(-w, w, -h, h, -far, far)
        } else {
            glam::camera::rh::proj::directx::perspective(self.fov, aspect.max(0.01), (self.dist * 0.02).max(1.0), far)
        };
        p * self.view()
    }
    /// World ray through a normalised device coordinate (-1..1, y up).
    pub fn ray(&self, ndc: Vec2, aspect: f32) -> (Vec3, Vec3) {
        let inv = self.view_proj(aspect).inverse();
        let a = inv.project_point3(Vec3::new(ndc.x, ndc.y, 0.0));
        let b = inv.project_point3(Vec3::new(ndc.x, ndc.y, 1.0));
        (a, (b - a).normalize())
    }
    /// Brings all of `b` into a view that is `aspect` times as wide as high.
    pub fn fit(&mut self, b: Aabb, aspect: f32) {
        self.target = b.center();
        let r = ((b.max - b.min).length() * 0.5).max(20.0);
        // Half the angle that is seen across the narrower side.
        let half = ((self.fov * 0.5).tan() * aspect.clamp(0.1, 1.0)).atan();
        self.dist = r / half.sin() * 1.05;
    }
    /// Screen-plane pan: right and up vectors scaled to world units per pixel.
    pub fn pan(&mut self, dx: f32, dy: f32, px_height: f32) {
        let fwd = -self.dir();
        let right = fwd.cross(Vec3::NEG_Y).normalize_or_zero();
        let up = right.cross(fwd).normalize_or_zero();
        let k = 2.0 * self.dist * (self.fov * 0.5).tan() / px_height.max(1.0);
        self.target += (-right * dx + up * dy) * k;
    }
}

// ---------------------------------------------------------------- GPU

const SHADER: &str = concat!(r#"
struct U {
    vp: mat4x4<f32>, light: vec4<f32>,
    // For what is driven about on the endless floor: where the piece is, the view, the floor's colour, what it fades
    // into, and the eye (w: how far it sees the floor).
    at: mat4x4<f32>, view: mat4x4<f32>, floor: vec4<f32>, back: vec4<f32>, eye: vec4<f32>,
    // Where the light sees something: near the car, and farther round it.
    suns: array<mat4x4<f32>, 2>,
};
@group(0) @binding(0) var<uniform> u: U;
// The sky (`Air`), the same for all pieces of a picture, and the lights that shine in it.
struct Lamp { at: vec4<f32>, colour: vec4<f32> };
struct Sky {
    sun: vec4<f32>, top: vec4<f32>, disc: vec4<f32>, cloud: vec4<f32>, bright: vec4<f32>, how: vec4<f32>,
    back: mat4x4<f32>,
    lamps: array<Lamp, 24>,
};
@group(0) @binding(1) var<uniform> sky: Sky;
struct VIn { @location(0) pos: vec3<f32>, @location(1) nrm: vec3<f32>, @location(2) col: vec4<f32> };
struct VOut { @builtin(position) p: vec4<f32>, @location(0) n: vec3<f32>, @location(1) c: vec4<f32> };
@vertex fn vs(v: VIn) -> VOut {
    var o: VOut;
    o.p = u.vp * vec4<f32>(v.pos, 1.0);
    o.n = v.nrm;
    o.c = v.col;
    return o;
}
fn lit(n: vec3<f32>, c: vec4<f32>) -> vec4<f32> {
    if (length(n) > 1.5) { return vec4<f32>(min(c.rgb * 1.15 + vec3<f32>(0.08), vec3<f32>(1.0)), c.a); }
    let l = abs(dot(normalize(n + vec3<f32>(0.0, 0.0, 1e-6)), normalize(u.light.xyz)));
    return vec4<f32>(c.rgb * (0.5 + 0.5 * l), c.a);
}
@fragment fn fs(i: VOut) -> @location(0) vec4<f32> { return lit(i.n, i.c); }
@fragment fn fs_line(i: VOut) -> @location(0) vec4<f32> { return i.c; }

// The same on the endless floor, where everything fades with the distance.
struct FOut { @builtin(position) p: vec4<f32>, @location(0) n: vec3<f32>, @location(1) c: vec4<f32>, @location(2) at: vec3<f32> };
fn fade(at: vec3<f32>) -> f32 { return smoothstep(0.3 * u.eye.w, 0.8 * u.eye.w, length(at - u.eye.xyz)); }
// How bright it is at a place: the sky's light, and that of the lamps round it.
fn shine(at: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var s = sky.bright.rgb;
    for (var k = 0; k < i32(sky.how.x); k++) {
        let l = sky.lamps[k];
        let to = l.at.xyz - at;
        let far = length(to);
        let t = far / l.at.w;
        if (t >= 1.0) { continue; }
        let q = t * t;
        s += l.colour.rgb * (1.2 * (1.0 - q) * (1.0 - q) / (1.0 + 8.0 * q)) * (0.3 + 0.7 * abs(dot(n, to)) / max(far, 1.0));
    }
    return min(s, vec3<f32>(1.35));
}
@vertex fn vs_far(v: VIn) -> FOut {
    var o: FOut;
    o.p = u.vp * vec4<f32>(v.pos, 1.0);
    o.n = v.nrm;
    o.c = v.col;
    o.at = (u.at * vec4<f32>(v.pos, 1.0)).xyz;
    return o;
}
@fragment fn fs_far(i: FOut) -> @location(0) vec4<f32> {
    var c = lit(i.n, i.c);
    if (length(i.n) < 1.5) {
        let n = normalize((u.at * vec4<f32>(i.n + vec3<f32>(0.0, 0.0, 1e-6), 0.0)).xyz);
        c = vec4<f32>(c.rgb * shine(i.at, n), c.a);
    }
    return vec4<f32>(mix(c.rgb, u.back.rgb, fade(i.at)), c.a);
}
@fragment fn fs_far_line(i: FOut) -> @location(0) vec4<f32> { return vec4<f32>(mix(i.c.rgb * min(sky.bright.rgb, vec3<f32>(1.0)), u.back.rgb, fade(i.at)), 1.0); }

// ---- The sky, behind everything.
struct SOut { @builtin(position) p: vec4<f32>, @location(0) at: vec2<f32> };
@vertex fn vs_sky(v: VIn) -> SOut {
    var o: SOut;
    o.p = vec4<f32>(v.pos.xz, 1.0, 1.0);
    o.at = v.pos.xz;
    return o;
}
fn hashed(p: vec2<i32>) -> f32 {
    var h = (bitcast<u32>(p.x) * 73856093u) ^ (bitcast<u32>(p.y) * 19349663u);
    h ^= h >> 13u;
    h *= 0x5bd1e995u;
    h ^= h >> 15u;
    return f32(h & 0xFFFFu) / 65535.0;
}
fn hashes(p: vec2<f32>) -> f32 {
    let b = vec2<i32>(floor(p));
    let f = fract(p);
    let t = f * f * (3.0 - 2.0 * f);
    return mix(mix(hashed(b), hashed(b + vec2<i32>(1, 0)), t.x), mix(hashed(b + vec2<i32>(0, 1)), hashed(b + vec2<i32>(1, 1)), t.x), t.y);
}
// Whether there is a cloud at one of the squares that they are made of (pathtrace.rs has the same).
fn cloudy(c: vec2<f32>) -> f32 {
    return select(0.0, 1.0, 0.7 * hashes(c * 0.21 + 7.0) + 0.3 * hashes(c * 0.53) > 1.0 - sky.cloud.w);
}
@fragment fn fs_sky(i: SOut) -> @location(0) vec4<f32> {
    let far = sky.back * vec4<f32>(i.at, 1.0, 1.0);
    let d = normalize(far.xyz / far.w - u.eye.xyz);
    let up = -d.y;
    let h = exp(-max(up, 0.0) * 3.6);
    var c = mix(sky.top.rgb, u.back.rgb, h);
    if (sky.top.w > 0.0 && up > 0.0) {
        let q = vec3<i32>(floor(d * 210.0));
        let s = hashed(vec2<i32>(q.x + q.z * 811, q.y));
        c += vec3<f32>(sky.top.w * smoothstep(0.9968, 1.0, s) * (1.0 - h));
    }
    let near = dot(d, normalize(sky.sun.xyz));
    let w = max(fwidth(near), 1e-6);
    c += sky.disc.rgb * (0.30 * pow(max(near, 0.0), 220.0) + 0.16 * pow(max(near, 0.0), 14.0)) * (1.0 - 0.7 * sky.cloud.w);
    c = mix(c, sky.disc.rgb, smoothstep(-0.5 * w, 0.5 * w, near - sky.disc.w) * select(0.0, 1.0, up > 0.0 && sky.disc.w < 1.0));
    if (up > 0.015 && sky.cloud.w > 0.0) {
        let p = d.xz / (up + 0.12) * 3.5;
        let wide = clamp(max(fwidth(p.x), fwidth(p.y)), 1e-4, 1.0);
        let m = p - 0.5;
        let b = floor(m);
        let t = clamp((m - b - 0.5) / wide + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
        let on = mix(mix(cloudy(b), cloudy(b + vec2<f32>(1.0, 0.0)), t.x), mix(cloudy(b + vec2<f32>(0.0, 1.0)), cloudy(b + vec2<f32>(1.0, 1.0)), t.x), t.y);
        // (they are of bricks: each a little lighter or darker, with seams where they are near)
        let e = min(fract(p), 1.0 - fract(p));
        let seam = (1.0 - smoothstep(0.02, 0.02 + wide, min(e.x, e.y))) * (1.0 - smoothstep(0.1, 0.4, wide));
        let tone = 0.95 + 0.05 * hashed(vec2<i32>(floor(p))) - 0.05 * seam;
        c = mix(c, sky.cloud.rgb * tone, on * smoothstep(0.02, 0.10, up) * 0.92);
    }
    return vec4<f32>(c, 1.0);
}

@vertex fn vs_floor(v: VIn) -> VOut {
    var o: VOut;
    o.n = vec3<f32>(u.eye.x + v.pos.x * u.eye.w, 0.0, u.eye.z + v.pos.z * u.eye.w);
    o.p = u.view * vec4<f32>(o.n, 1.0);
    o.c = vec4<f32>(1.0);
    return o;
}
// A piece's shadow: every corner goes along the light down to the floor.
@vertex fn vs_shadow(v: VIn) -> VOut {
    var o: VOut;
    let p = u.at * vec4<f32>(v.pos, 1.0);
    let l = sky.sun.xyz;
    o.n = vec3<f32>(p.x - l.x * p.y / l.y, 0.0, p.z - l.z * p.y / l.y);
    o.p = u.view * vec4<f32>(o.n, 1.0);
    // (before everything, which marks its place for the plates on the floor; `Gpu::draw_driven` then puts the floor's own
    // depth back. A hair before the floor was too little: on surfaces so large the rounding is more than that)
    o.p.z = 0.0;
    o.c = vec4<f32>(sky.bright.w);
    return o;
}
// Marks on the ground: what they leave of the light. They lie a little nearer than it, or they would flicker.
struct MarkOut { @builtin(position) p: vec4<f32>, @location(0) at: vec3<f32>, @location(1) own: vec3<f32>, @location(2) left: vec3<f32> };
@vertex fn vs_mark(v: VIn) -> MarkOut {
    var o: MarkOut;
    o.at = (u.at * vec4<f32>(v.pos, 1.0)).xyz;
    o.p = u.view * vec4<f32>(o.at, 1.0);
    let near = u.view * vec4<f32>(mix(o.at, u.eye.xyz, 0.004), 1.0);
    if (near.w > 0.0 && o.p.w > 0.0) { o.p.z = near.z / near.w * o.p.w; }
    o.own = v.nrm;
    o.left = v.col.rgb;
    return o;
}
@fragment fn fs_mark(i: MarkOut) -> @location(0) vec4<f32> {
    let x = i.own.x;
    // Ribs of the tread, as long as they can be told apart, and darker edges.
    let fine = 1.0 - smoothstep(0.12, 0.5, fwidth(x));
    let ribs = mix(0.86, 0.84 + 0.16 * cos(x * 15.7), fine);
    let worn = 1.0 - 0.12 * fine * (0.5 + 0.5 * sin(i.own.y * 0.21 + x * 3.0));
    let edge = 1.0 - smoothstep(0.86, 1.0, abs(x));
    let k = clamp(i.own.z * ribs * worn * edge, 0.0, 1.0) * (1.0 - fade(i.at));
    return vec4<f32>(mix(vec3<f32>(1.0), i.left, k), 1.0);
}
// The plate of the showroom without its walls: a pin hole every stud, 16 deep, and the seams between plates of 32.
fn holes(p: vec2<f32>, w: f32, see: vec3<f32>) -> f32 {
    let hole = (floor(p / 20.0) + vec2<f32>(0.5)) * 20.0;
    let d = length(p - hole) - 6.0;
    let deep = p + see.xz * (16.0 / max(see.y, 0.02));
    let inside = select(0.52, 0.2, length(deep - hole) < 6.0);
    let far = smoothstep(5.0, 13.0, w);
    let in_hole = mix(1.0 - smoothstep(-0.6 * w, 0.6 * w, d), 0.2827, far);
    let k = mix(1.0, mix(inside, 0.36, far), in_hole);
    let seam = abs(p - round(p / 640.0) * 640.0);
    return k * (1.0 - 0.3 * (1.0 - smoothstep(0.6, 0.6 + max(w, 0.8), min(seam.x, seam.y))) * (1.0 - smoothstep(8.0, 40.0, w)));
}
@fragment fn fs_floor(i: VOut) -> @location(0) vec4<f32> {
    let p = i.n.xz;
    let dx = dpdx(p);
    let dy = dpdy(p);
    // (as the plates in `mosaic.wgsl`: several samples along the strip that a point of the picture is)
    let along = select(dy, dx, dot(dx, dx) > dot(dy, dy));
    let long = length(along);
    let wide = abs(dx.x * dy.y - dx.y * dy.x) / max(long, 1e-6);
    let n = clamp(ceil(long / max(wide, 2.4)), 1.0, 8.0);
    let see = normalize(i.n - u.eye.xyz);
    var k = 0.0;
    for (var a = 0.0; a < n; a += 1.0) { k += holes(p + along * ((a + 0.5) / n - 0.5), max(wide, long / n), see); }
    return vec4<f32>(mix(u.floor.rgb * (k / n) * i.c.r * shine(i.n, vec3<f32>(0.0, -1.0, 0.0)), u.back.rgb, fade(i.n)), 1.0);
}
"#, include_str!("mosaic.wgsl"));

pub const LIGHT: [f32; 3] = [-0.35, -1.0, 0.55];
const SAMPLES: u32 = 4;
const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// One piece's numbers on the graphics card (`U` in the shader), and how far apart they lie.
const PIECE: u64 = 512;

/// How many numbers the sky has (`Sky` in the shader).
const AIR: usize = 40 + SHINES * 8;

/// How many points the pictures of what the light sees have each way.
const SUN: u32 = 2048;

/// The sky over the endless floor, and the light that comes from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Air {
    /// Towards the sun or the moon.
    pub sun: [f32; 3],
    /// Whether a sky is seen at all; without it `Floor::back` is all over.
    pub open: bool,
    /// Its colour overhead (near the horizon it is `Floor::back`), and how bright the stars are.
    pub top: [f32; 3],
    pub stars: f32,
    /// The sun or the moon: its colour, and how wide it looks (the cosine of half of it; 1: not seen).
    pub disc: [f32; 3],
    pub wide: f32,
    /// The clouds' colour, and how much of the sky they fill.
    pub cloud: [f32; 3],
    pub clouds: f32,
    /// How bright everything is, and what is left of that in a shadow.
    pub bright: [f32; 3],
    pub shadow: f32,
}

impl Air {
    /// Plain light without a sky.
    pub const NONE: Air = Air { sun: LIGHT, open: false, top: [0.0; 3], stars: 0.0, disc: [0.0; 3], wide: 1.0, cloud: [0.0; 3], clouds: 0.0, bright: [1.0; 3], shadow: 0.62 };

    /// Whether lamps make a difference.
    fn dim(&self) -> bool {
        self.bright.iter().sum::<f32>() < 2.55
    }
}

/// The endless floor (at y = 0) under what is driven, and how it is seen.
#[derive(Clone, Copy)]
pub struct Floor {
    pub view: Mat4,
    pub eye: Vec3,
    pub colour: [f32; 3],
    /// What it fades into far away, and how far that is.
    pub back: [f32; 3],
    pub far: f32,
    /// Where shadows on hills are the sharpest, and how far round that.
    pub mid: Vec3,
    pub wide: f32,
    pub air: Air,
}

struct Targets {
    size: [u32; 2],
    color_tex: wgpu::Texture,
    color: wgpu::TextureView,
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
}

pub struct Gpu {
    tri: wgpu::RenderPipeline,
    tri_blend: wgpu::RenderPipeline,
    line: wgpu::RenderPipeline,
    floor: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    /// The floor's depth alone, where shadows left theirs.
    floor_depth: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    /// Faces, lines and see-through faces that fade with the distance.
    fading: [wgpu::RenderPipeline; 3],
    /// Plates and tiles on the floor, and those again where a shadow lies on them.
    mosaic: wgpu::RenderPipeline,
    shade: wgpu::RenderPipeline,
    cells: wgpu::BindGroupLayout,
    /// Hills, and what the light sees for their shadows: near the car and farther round.
    hill: wgpu::RenderPipeline,
    cast: [wgpu::RenderPipeline; 2],
    sun: wgpu::BindGroupLayout,
    suns: Option<([wgpu::TextureView; 2], wgpu::BindGroup)>,
    /// The floor's square.
    square: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    ubuf: wgpu::Buffer,
    /// The numbers of the sky and its lamps.
    air: wgpu::Buffer,
    bind: wgpu::BindGroup,
    targets: Option<Targets>,
    tex_id: Option<egui::TextureId>,
    /// The same of a second view.
    second: (Option<Targets>, Option<egui::TextureId>),
    /// Solid, line and see-through vertices, each split into buffers under the card's
    /// largest buffer size (a big model's mesh is several hundred MB).
    vb: Buffers,
    /// What moves, sent again for every picture while the rest stays.
    moving: Buffers,
    /// Marks on the ground: multiplied with what they lie on; the lots that were sent (which of them, how often it had
    /// changed, how many corners), and what to take away from their places.
    marks: wgpu::RenderPipeline,
    marked: Vec<(u64, u32, wgpu::Buffer, u32)>,
    apart: Vec3,
    /// What is drawn each at its own place (`draw_driven`), and for how many there are numbers.
    pieces: Vec<Piece>,
    /// Plates that lay on the card for pieces that are gone, in case the next ones have them too.
    spare: (Vec<Laid>, Vec<Slopes>),
    /// How many pieces were sent so far.
    sent: usize,
    places: usize,
}

/// Some marks on the ground: a new number for new ones, and how often they changed since. `Vertex::nrm`: how far across
/// (-1 to 1) and along, and how dark; `Vertex::col`: how much of the light the darkest leave.
pub struct Marks {
    pub id: u64,
    pub version: u32,
    pub corners: Vec<Vertex>,
}

/// Something that is drawn at its own place, or at several.
struct Piece {
    of: std::sync::Arc<Mesh>,
    /// From when it was first in a picture.
    card: Option<OnCard>,
}

struct OnCard {
    near: Buffers,
    far: Option<Buffers>,
    mosaic: Option<Laid>,
    hills: Option<Slopes>,
    shines: Vec<Shine>,
    /// A ball that all of it is in.
    mid: Vec3,
    reach: f32,
}

/// Plates and tiles on the graphics card: their square, and the pictures it is drawn with.
struct Laid {
    of: std::sync::Arc<Mosaic>,
    square: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

/// Hills on the graphics card.
struct Slopes {
    of: std::sync::Arc<Hills>,
    laid: Laid,
    faces: wgpu::Buffer,
}

/// Something that `draw_driven` draws now.
struct Shown<'a> {
    piece: &'a OnCard,
    at: Mat4,
    /// With its simpler look, and without its lines.
    simple: bool,
    small: bool,
    seen: bool,
    casts: [bool; 2],
}

/// Faces, lines and see-through faces on the graphics card, each in pieces with their numbers of corners.
pub(crate) type Buffers = [Vec<(wgpu::Buffer, u32)>; 3];

impl Gpu {
    pub fn new(rs: &egui_wgpu::RenderState) -> Gpu {
        Gpu::new_on(&rs.device)
    }

    /// The pipelines on any device: the window's, or a windowless one (`Headless`).
    pub fn new_on(dev: &wgpu::Device) -> Gpu {
        let module = dev.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("brick shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bgl = dev.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[true, false].map(|own| wgpu::BindGroupLayoutEntry {
                binding: !own as u32,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: own, min_binding_size: None },
                count: None,
            }),
        });
        let air = dev.create_buffer(&wgpu::BufferDescriptor { label: None, size: AIR as u64 * 4, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let layout = dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        // (plates and tiles need their pictures besides)
        let picture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let sampler = wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None };
        let cells = dev.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[picture(0), picture(1), sampler] });
        let with_cells = dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&bgl), Some(&cells)], immediate_size: 0 });
        let (ubuf, bind) = Self::numbers(dev, &bgl, 1, &air);
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4];
        let make_with = |layout: &wgpu::PipelineLayout, topology, vs: &str, fs: &str, blend: Option<wgpu::BlendState>, bias: i32, when: wgpu::CompareFunction, write_mask: wgpu::ColorWrites| {
            dev.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attrs,
                    })],
                },
                primitive: wgpu::PrimitiveState { topology, cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(blend.is_none()),
                    depth_compare: Some(when),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState { constant: bias, slope_scale: if bias != 0 { 1.0 } else { 0.0 }, clamp: 0.0 },
                }),
                multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR_FORMAT,
                        blend,
                        write_mask,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let make_so = |layout: &wgpu::PipelineLayout, topology, vs: &str, fs: &str, blend: bool, bias: i32, when: wgpu::CompareFunction| make_with(layout, topology, vs, fs, blend.then_some(wgpu::BlendState::ALPHA_BLENDING), bias, when, wgpu::ColorWrites::ALL);
        let make = |topology, vs: &str, fs: &str, blend: bool, bias: i32| make_so(&layout, topology, vs, fs, blend, bias, wgpu::CompareFunction::LessEqual);
        let tri = make(wgpu::PrimitiveTopology::TriangleList, "vs", "fs", false, 2);
        let tri_blend = make(wgpu::PrimitiveTopology::TriangleList, "vs", "fs", true, 2);
        let line = make(wgpu::PrimitiveTopology::LineList, "vs", "fs_line", false, 0);
        let floor = make(wgpu::PrimitiveTopology::TriangleList, "vs_floor", "fs_floor", false, 0);
        let sky = make(wgpu::PrimitiveTopology::TriangleList, "vs_sky", "fs_sky", false, 0);
        let shadow = make(wgpu::PrimitiveTopology::TriangleList, "vs_shadow", "fs_floor", false, 0);
        let fading = [
            make(wgpu::PrimitiveTopology::TriangleList, "vs_far", "fs_far", false, 2),
            make(wgpu::PrimitiveTopology::LineList, "vs_far", "fs_far_line", false, 0),
            make(wgpu::PrimitiveTopology::TriangleList, "vs_far", "fs_far", true, 2),
        ];
        let floor_depth = make_with(&layout, wgpu::PrimitiveTopology::TriangleList, "vs_floor", "fs_line", None, 0, wgpu::CompareFunction::Always, wgpu::ColorWrites::empty());
        let times = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::Src, operation: wgpu::BlendOperation::Add };
        let keep = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let marks = make_with(&layout, wgpu::PrimitiveTopology::TriangleList, "vs_mark", "fs_mark", Some(wgpu::BlendState { color: times, alpha: keep }), 0, wgpu::CompareFunction::LessEqual, wgpu::ColorWrites::ALL);
        // The floor alone is there when plates are laid on it; a shadow is before everything, and they are shaded behind that.
        let mosaic = make_so(&with_cells, wgpu::PrimitiveTopology::TriangleList, "vs_mosaic", "fs_mosaic", true, 0, wgpu::CompareFunction::Always);
        let shade = make_so(&with_cells, wgpu::PrimitiveTopology::TriangleList, "vs_shade", "fs_shade", true, 0, wgpu::CompareFunction::Greater);
        let sun = dev.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison), count: None },
            ],
        });
        let with_sun = dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&bgl), Some(&cells), Some(&sun)], immediate_size: 0 });
        let depth = |bias: i32| wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: wgpu::DepthBiasState { constant: bias, slope_scale: if bias != 0 { 1.5 } else { 0.0 }, clamp: 0.0 },
        };
        let faces = wgpu::vertex_attr_array![0 => Uint16x4, 1 => Uint16x4];
        let hill = dev.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hills"),
            layout: Some(&with_sun),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_hill"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: 16, step_mode: wgpu::VertexStepMode::Instance, attributes: &faces })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(depth(0)),
            multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_hill"),
                compilation_options: Default::default(),
                targets: &[Some(COLOR_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let cast = ["vs_cast_near", "vs_cast_wide"].map(|vs| {
            dev.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("shadows on hills"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs })],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(depth(2)),
                multisample: Default::default(),
                fragment: None,
                multiview_mask: None,
                cache: None,
            })
        });
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, z)| Vertex { pos: [x, 0.0, z], nrm: [0.0; 3], col: [1.0; 4] });
        let square = dev.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&corners), usage: wgpu::BufferUsages::VERTEX });
        Gpu { tri, tri_blend, line, floor, sky, air, floor_depth, shadow, fading, mosaic, shade, cells, hill, cast, sun, suns: None, square, layout: bgl, marks, marked: vec![], apart: Vec3::ZERO, pieces: vec![], spare: (vec![], vec![]), sent: 0, places: 0, ubuf, bind, targets: None, tex_id: None, second: (None, None), vb: Default::default(), moving: Default::default() }
    }

    /// Room for the numbers of `n` pieces.
    fn numbers(dev: &wgpu::Device, layout: &wgpu::BindGroupLayout, n: u64, air: &wgpu::Buffer) -> (wgpu::Buffer, wgpu::BindGroup) {
        let buf = dev.create_buffer(&wgpu::BufferDescriptor { label: None, size: n * PIECE, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let one = wgpu::BufferBinding { buffer: &buf, offset: 0, size: std::num::NonZeroU64::new(PIECE) };
        let bind = dev.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(one) }, wgpu::BindGroupEntry { binding: 1, resource: air.as_entire_binding() }] });
        (buf, bind)
    }

    pub fn upload(&mut self, rs: &egui_wgpu::RenderState, mesh: &Mesh) {
        self.upload_on(&rs.device, mesh);
    }

    pub fn upload_on(&mut self, dev: &wgpu::Device, mesh: &Mesh) {
        self.vb = Self::buffers(dev, mesh);
    }

    /// What is on the card already, to be drawn from now on.
    pub fn show(&mut self, parts: Buffers) {
        self.vb = parts;
    }

    /// Draws the same as another view.
    pub fn show_as(&mut self, other: &Gpu) {
        (self.vb, self.moving) = (other.vb.clone(), other.moving.clone());
    }

    /// The parts that move, drawn with the rest until they are sent again (an empty mesh: none).
    pub fn upload_moving(&mut self, dev: &wgpu::Device, mesh: &Mesh) {
        self.moving = Self::buffers(dev, mesh);
    }

    /// What `draw_driven` draws, each at its own place.
    pub fn set_pieces(&mut self, pieces: &[std::sync::Arc<Mesh>]) {
        // What is on the card already stays there: things that break by the dozen would send all the rest again.
        let mut before: std::collections::HashMap<*const Mesh, OnCard> = std::mem::take(&mut self.pieces).into_iter().filter_map(|p| Some((std::sync::Arc::as_ptr(&p.of), p.card?))).collect();
        self.pieces = pieces.iter().map(|m| Piece { of: m.clone(), card: before.remove(&std::sync::Arc::as_ptr(m)) }).collect();
        // (the ground may be the same although what is on it is made anew)
        self.spare = (vec![], vec![]);
        for c in before.into_values() {
            self.spare.0.extend(c.mosaic);
            self.spare.1.extend(c.hills);
        }
    }

    fn send(&mut self, dev: &wgpu::Device, queue: &wgpu::Queue, m: &Mesh) -> OnCard {
        self.sent += 1;
        let all = || [&m.opaque, &m.trans, &m.lines].into_iter().flatten().map(|v| Vec3::from(v.pos));
        let (low, high) = all().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(p), b.max(p)));
        let mid = (low + high) / 2.0;
        let mosaic = m.mosaic.as_ref().map(|x| match self.spare.0.iter().position(|b| std::sync::Arc::ptr_eq(&b.of, x)) {
            Some(n) => self.spare.0.swap_remove(n),
            None => self.lay(dev, queue, x),
        });
        let hills = m.hills.as_ref().map(|x| match self.spare.1.iter().position(|b| std::sync::Arc::ptr_eq(&b.of, x)) {
            Some(n) => self.spare.1.swap_remove(n),
            None => Slopes {
                laid: self.lay(dev, queue, &x.cells),
                faces: dev.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&x.faces), usage: wgpu::BufferUsages::VERTEX }),
                of: x.clone(),
            },
        });
        let reach = if mosaic.is_some() || hills.is_some() { f32::MAX } else { (high - low).length() / 2.0 };
        let shines = shines(m, (high - low).length() / 2.0);
        OnCard { near: Self::buffers(dev, m), far: m.far.as_ref().map(|f| Self::buffers(dev, f)), mosaic, hills, shines, mid, reach }
    }

    /// What is on the card of the piece `n`, once it was in a picture.
    fn on_card(&self, n: usize) -> Option<&OnCard> {
        self.pieces.get(n)?.card.as_ref()
    }

    /// Plates and tiles as pictures: one point for each stud, and again smaller and smaller for far away.
    fn lay(&self, dev: &wgpu::Device, queue: &wgpu::Queue, m: &std::sync::Arc<Mosaic>) -> Laid {
        let (wide, high) = (m.wide, m.cells.len() as u32 / m.wide.max(1));
        let picture = |size: [u32; 2], levels: u32| {
            dev.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let write = |t: &wgpu::Texture, level: u32, size: [u32; 2], cells: &[[u8; 4]]| {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: t, mip_level: level, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                bytemuck::cast_slice(cells),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size[0] * 4), rows_per_image: None },
                wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            );
        };
        let cells = picture([wide, high], 1);
        write(&cells, 0, [wide, high], &m.cells);
        // (the colours times how much of it is covered)
        let mut size = [wide, high];
        let mut level: Vec<[u8; 4]> = m.cells.iter().map(|c| if c[3] & LIES != 0 { [c[0], c[1], c[2], 255] } else { [0; 4] }).collect();
        let half = |s: [u32; 2]| s.map(|x| (x / 2).max(1));
        let levels = 32 - half(size).into_iter().max().unwrap().leading_zeros();
        let small = picture(half(size), levels);
        for l in 0..levels {
            let (from, to) = (size, half(size));
            level = (0..to[1])
                .flat_map(|y| (0..to[0]).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let mut sum = [2u32; 4];
                    for (a, b) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let c = level[((y * 2 + b).min(from[1] - 1) * from[0] + (x * 2 + a).min(from[0] - 1)) as usize];
                        (0..4).for_each(|k| sum[k] += c[k] as u32);
                    }
                    sum.map(|s| (s / 4) as u8)
                })
                .collect();
            size = to;
            write(&small, l, size, &level);
        }
        let soft = dev.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 16,
            ..Default::default()
        });
        let bind = dev.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.cells,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&cells.create_view(&Default::default())) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&small.create_view(&Default::default())) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&soft) },
            ],
        });
        let corners = [(0, 0), (1, 0), (1, 1), (0, 0), (1, 1), (0, 1)].map(|(x, y)| [(x * wide) as f32, (y * high) as f32]);
        let corners = corners.map(|[x, y]| Vertex { pos: [m.low[0] + x * 20.0, 0.0, m.low[1] + y * 20.0], nrm: [x, y, 0.0], col: [1.0; 4] });
        let square = dev.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&corners), usage: wgpu::BufferUsages::VERTEX });
        Laid { of: m.clone(), square, bind }
    }

    pub(crate) fn buffers(dev: &wgpu::Device, mesh: &Mesh) -> Buffers {
        // Whole triangles and lines per buffer: a multiple of 6 vertices.
        let max = dev.limits().max_buffer_size as usize / std::mem::size_of::<Vertex>();
        let per = (max.min(1 << 24) / 6 * 6).max(6);
        [&mesh.opaque, &mesh.lines, &mesh.trans].map(|data| {
            data
                .chunks(per)
                .map(|part| {
                    let b = dev.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(part), usage: wgpu::BufferUsages::VERTEX });
                    (b, part.len() as u32)
                })
                .collect()
        })
    }

    /// Makes the offscreen textures for `size`; true when they were (re)made.
    fn ensure_targets(&mut self, dev: &wgpu::Device, size: [u32; 2]) -> bool {
        if self.targets.as_ref().map(|t| t.size) == Some(size) {
            return false;
        }
        let tex = |format, samples, usage| {
            dev.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let color_tex = tex(COLOR_FORMAT, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC);
        let color = color_tex.create_view(&Default::default());
        let msaa = tex(COLOR_FORMAT, SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT).create_view(&Default::default());
        let depth = tex(DEPTH_FORMAT, SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT).create_view(&Default::default());
        self.targets = Some(Targets { size, color_tex, color, msaa, depth });
        true
    }

    pub fn render(&mut self, rs: &egui_wgpu::RenderState, size: [u32; 2], vp: Mat4, bg: [f32; 3]) -> egui::TextureId {
        let id = self.shown_as(rs, size);
        self.draw(&rs.device, &rs.queue, vp, [bg[0], bg[1], bg[2], 1.0]);
        id
    }

    /// The uploaded pieces on the endless floor, `at` where they are now.
    pub fn render_driven(&mut self, rs: &egui_wgpu::RenderState, size: [u32; 2], at: &[(usize, Mat4)], floor: &Floor) -> egui::TextureId {
        let id = self.shown_as(rs, size);
        self.draw_driven(&rs.device, &rs.queue, at, floor);
        id
    }

    /// Draws into the picture of the other view from now on, until this is called again.
    pub fn other_view(&mut self) {
        std::mem::swap(&mut self.targets, &mut self.second.0);
        std::mem::swap(&mut self.tex_id, &mut self.second.1);
    }

    /// There is no second view any more.
    pub fn only_one(&mut self, rs: &egui_wgpu::RenderState) {
        self.second.0 = None;
        self.second.1.take().iter().for_each(|id| rs.renderer.write().free_texture(id));
    }

    /// The picture that egui shows, `size` pixels big.
    fn shown_as(&mut self, rs: &egui_wgpu::RenderState, size: [u32; 2]) -> egui::TextureId {
        let size = [size[0].clamp(1, 8192), size[1].clamp(1, 8192)];
        if self.ensure_targets(&rs.device, size) || self.tex_id.is_none() {
            let color = &self.targets.as_ref().unwrap().color;
            let mut r = rs.renderer.write();
            match self.tex_id {
                Some(id) => r.update_egui_texture_from_wgpu_texture(&rs.device, color, wgpu::FilterMode::Linear, id),
                None => self.tex_id = Some(r.register_native_texture(&rs.device, color, wgpu::FilterMode::Linear)),
            }
        }
        self.tex_id.unwrap()
    }

    /// Draws the uploaded mesh into the offscreen textures over `bg` (RGBA; alpha 0 = clear).
    pub fn draw(&mut self, dev: &wgpu::Device, queue: &wgpu::Queue, vp: Mat4, bg: [f32; 4]) {
        let mut u = [0f32; 20];
        u[..16].copy_from_slice(&vp.to_cols_array());
        u[16..19].copy_from_slice(&LIGHT);
        queue.write_buffer(&self.ubuf, 0, bytemuck::cast_slice(&u));
        self.pass(dev, queue, bg, |rp| {
            rp.set_bind_group(0, &self.bind, &[0]);
            for (k, pipe) in [(0, &self.tri), (1, &self.line), (2, &self.tri_blend)] {
                if !self.vb[k].is_empty() || !self.moving[k].is_empty() {
                    rp.set_pipeline(pipe);
                }
                for (b, n) in self.vb[k].iter().chain(&self.moving[k]) {
                    rp.set_vertex_buffer(0, b.slice(..));
                    rp.draw(0..*n, 0..1);
                }
            }
        });
    }

    /// The marks on the ground for the pictures that follow, seen from `base`: what changed of them is sent.
    pub fn mark<'a>(&mut self, dev: &wgpu::Device, queue: &wgpu::Queue, lots: impl Iterator<Item = &'a Marks>, base: Vec3) {
        self.apart = base;
        let mut before = std::mem::take(&mut self.marked);
        for l in lots {
            let bytes: &[u8] = bytemuck::cast_slice(&l.corners);
            let old = before.iter().position(|b| b.0 == l.id).map(|k| before.swap_remove(k));
            let n = l.corners.len() as u32;
            let buffer = match old {
                Some((_, v, b, _)) if v == l.version => b,
                Some((_, _, b, _)) if b.size() >= bytes.len() as u64 => {
                    queue.write_buffer(&b, 0, bytes);
                    b
                }
                _ => {
                    let size = (bytes.len() as u64).next_power_of_two().max(4096);
                    let b = dev.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                    queue.write_buffer(&b, 0, bytes);
                    b
                }
            };
            self.marked.push((l.id, l.version, buffer, n));
        }
    }

    /// The endless floor, the pieces' shadows on it and the pieces, each `at` its place.
    pub fn draw_driven(&mut self, dev: &wgpu::Device, queue: &wgpu::Queue, at: &[(usize, Mat4)], floor: &Floor) {
        for (n, _) in at {
            if let Some(m) = self.pieces.get(*n).filter(|p| p.card.is_none()).map(|p| p.of.clone()) {
                self.pieces[*n].card = Some(self.send(dev, queue, &m));
            }
        }
        let rgb = |c: [f32; 3]| [c[0], c[1], c[2], 1.0];
        // What is out of sight is left out, and what is small gets the simpler look that it has for that.
        let row = [0, 1, 2, 3].map(|k| floor.view.row(k));
        let sides = [row[3] + row[0], row[3] - row[0], row[3] + row[1], row[3] - row[1]];
        let zoom = row[1].truncate().length();
        // (points on the screen for a stud one LDU away)
        let stud = 10.0 * zoom * self.targets.as_ref().map_or(600.0, |t| t.size[1] as f32);
        let hilly = at.iter().any(|(n, _)| self.on_card(*n).is_some_and(|p| p.hills.is_some()));
        let light = Vec3::from(floor.air.sun).normalize();
        // (how far a shadow reaches beside what throws it)
        let slant = 1.05 + light.x.hypot(light.z) / light.y.abs().max(0.1);
        let wide = [floor.wide, floor.wide * 9.0];
        let mut seen: Vec<Shown> = Vec::new();
        for (n, m) in at {
            let Some(p) = self.pieces.get(*n).and_then(|p| p.card.as_ref()) else { continue };
            let mid = m.transform_point3(p.mid);
            let far = mid.distance(floor.eye);
            let flat = p.mosaic.is_some() || p.hills.is_some();
            let reach = p.reach * slant;
            let inside = flat || !(far - reach > 0.8 * floor.far || sides.iter().any(|s| s.truncate().dot(mid) + s.w < -reach * s.truncate().length()));
            let off = mid - floor.mid;
            let off = (off - light * off.dot(light)).length() - p.reach;
            let casts = wide.map(|w| hilly && !flat && off < w * 1.42);
            if !inside && casts == [false; 2] {
                continue;
            }
            let far = (far - p.reach).max(1.0);
            // (what has very many faces gets simple sooner)
            let heavy = p.near[0].iter().map(|b| b.1).sum::<u32>() > 120_000;
            let least = if heavy { 3.4 } else { 1.8 };
            seen.push(Shown { piece: p, at: *m, simple: p.far.is_some() && (p.reach * zoom < 0.045 * far || stud < least * far), small: stud < 4.5 * far, seen: inside, casts });
        }
        if hilly && self.suns.is_none() {
            self.suns = Some(Self::sunlit(dev, &self.sun));
        }
        let suns = wide.map(|w| sun_view(light, floor.mid, w));
        if seen.len() + 2 > self.places {
            self.places = (seen.len() + 2).next_power_of_two();
            (self.ubuf, self.bind) = Self::numbers(dev, &self.layout, self.places as u64, &self.air);
        }
        let mut u = vec![0f32; (seen.len() + 2) * PIECE as usize / 4];
        let marks = Mat4::from_translation(-self.apart);
        for (m, to) in std::iter::once(&Mat4::IDENTITY).chain(seen.iter().map(|s| &s.at)).chain([&marks]).zip(u.chunks_mut(PIECE as usize / 4)) {
            to[..16].copy_from_slice(&(floor.view * *m).to_cols_array());
            // (the light as the piece sees it)
            to[16..19].copy_from_slice(&m.inverse().transform_vector3(light).normalize_or(Vec3::NEG_Y).to_array());
            to[20..36].copy_from_slice(&m.to_cols_array());
            to[36..52].copy_from_slice(&floor.view.to_cols_array());
            to[52..56].copy_from_slice(&rgb(floor.colour));
            to[56..60].copy_from_slice(&rgb(floor.back));
            to[60..63].copy_from_slice(&floor.eye.to_array());
            to[63] = floor.far;
            to[64..80].copy_from_slice(&suns[0].to_cols_array());
            to[80..96].copy_from_slice(&suns[1].to_cols_array());
        }
        queue.write_buffer(&self.ubuf, 0, bytemuck::cast_slice(&u));
        queue.write_buffer(&self.air, 0, bytemuck::cast_slice(&self.lit(at, floor)));
        let place = |n: usize| [(n as u32 + 1) * PIECE as u32];
        if let Some((views, _)) = self.suns.as_ref().filter(|_| hilly) {
            let mut enc = dev.create_command_encoder(&Default::default());
            for (k, view) in views.iter().enumerate() {
                let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }), stencil_ops: None }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                rp.set_pipeline(&self.cast[k]);
                for (n, s) in seen.iter().enumerate().filter(|s| s.1.casts[k]) {
                    // (what is far from the car has a shadow as simple as itself)
                    let b = s.piece.far.as_ref().filter(|_| s.simple || k == 1).unwrap_or(&s.piece.near);
                    rp.set_bind_group(0, &self.bind, &place(n));
                    for (b, n) in &b[0] {
                        rp.set_vertex_buffer(0, b.slice(..));
                        rp.draw(0..*n, 0..1);
                    }
                }
            }
            queue.submit([enc.finish()]);
        }
        self.pass(dev, queue, rgb(floor.back), |rp| {
            rp.set_bind_group(0, &self.bind, &[0]);
            rp.set_vertex_buffer(0, self.square.slice(..));
            if floor.air.open {
                rp.set_pipeline(&self.sky);
                rp.draw(0..6, 0..1);
            }
            rp.set_pipeline(&self.floor);
            rp.draw(0..6, 0..1);
            let lay = |rp: &mut wgpu::RenderPass, pipe: &wgpu::RenderPipeline| {
                for (n, l) in seen.iter().enumerate().filter_map(|(n, s)| Some((n, s.piece.mosaic.as_ref()?))) {
                    rp.set_pipeline(pipe);
                    rp.set_bind_group(0, &self.bind, &place(n));
                    rp.set_bind_group(1, &l.bind, &[]);
                    rp.set_vertex_buffer(0, l.square.slice(..));
                    rp.draw(0..6, 0..1);
                }
            };
            lay(rp, &self.mosaic);
            for (k, pipe) in [(0, &self.shadow), (0, &self.fading[0]), (1, &self.fading[1]), (2, &self.fading[2])] {
                rp.set_pipeline(pipe);
                for (n, s) in seen.iter().enumerate().filter(|s| s.1.seen) {
                    let b = s.piece.far.as_ref().filter(|_| s.simple).unwrap_or(&s.piece.near);
                    // (so many lines so close together are only dark)
                    if b[k].is_empty() || k == 1 && s.small {
                        continue;
                    }
                    rp.set_bind_group(0, &self.bind, &place(n));
                    for (b, n) in &b[k] {
                        rp.set_vertex_buffer(0, b.slice(..));
                        rp.draw(0..*n, 0..1);
                    }
                }
                if std::ptr::eq(pipe, &self.shadow) {
                    lay(rp, &self.shade);
                    rp.set_pipeline(&self.floor_depth);
                    rp.set_bind_group(0, &self.bind, &[0]);
                    rp.set_vertex_buffer(0, self.square.slice(..));
                    rp.draw(0..6, 0..1);
                    for (n, h, at) in seen.iter().enumerate().filter_map(|(n, s)| Some((n, s.piece.hills.as_ref()?, s.at))) {
                        rp.set_pipeline(&self.hill);
                        rp.set_bind_group(0, &self.bind, &place(n));
                        rp.set_bind_group(1, &h.laid.bind, &[]);
                        rp.set_bind_group(2, &self.suns.as_ref().unwrap().1, &[]);
                        rp.set_vertex_buffer(0, h.faces.slice(..));
                        for l in &h.of.lots {
                            let (low, high) = (Vec3::from(l.low), Vec3::from(l.high));
                            let (mid, reach) = (at.transform_point3((low + high) / 2.0), low.distance(high) / 2.0);
                            if mid.distance(floor.eye) - reach < 0.8 * floor.far && !sides.iter().any(|s| s.truncate().dot(mid) + s.w < -reach * s.truncate().length()) {
                                rp.draw(0..6, l.faces.clone());
                            }
                        }
                    }
                    // (before what stands on them)
                    rp.set_pipeline(&self.marks);
                    rp.set_bind_group(0, &self.bind, &place(seen.len()));
                    for (_, _, b, n) in self.marked.iter().filter(|m| m.3 > 0) {
                        rp.set_vertex_buffer(0, b.slice(..));
                        rp.draw(0..*n, 0..1);
                    }
                }
            }
        });
    }

    /// The numbers of the sky (`Sky` in the shader), with those lights of the pieces that count the most near the car.
    fn lit(&self, at: &[(usize, Mat4)], floor: &Floor) -> [f32; AIR] {
        let a = &floor.air;
        let mut to = [0f32; AIR];
        let mut put = |k: usize, v: [f32; 3], w: f32| to[k * 4..k * 4 + 4].copy_from_slice(&[v[0], v[1], v[2], w]);
        put(0, a.sun, 0.0);
        put(1, a.top, a.stars);
        put(2, a.disc, a.wide);
        put(3, a.cloud, a.clouds);
        put(4, a.bright, a.shadow);
        let mut lamps: Vec<(f32, Vec3, f32, Vec3)> = Vec::new();
        if a.dim() {
            for (n, m) in at {
                for s in self.on_card(*n).iter().flat_map(|p| &p.shines) {
                    let (p, reach) = (m.transform_point3(s.at), (5.5 * s.power.sqrt()).clamp(80.0, 2600.0));
                    let off = p.distance(floor.mid) / reach;
                    lamps.push((reach / (1.0 + off * off), p, reach, s.colour));
                }
            }
            lamps.sort_by(|a, b| b.0.total_cmp(&a.0));
            lamps.truncate(SHINES);
        }
        put(5, [lamps.len() as f32, 0.0, 0.0], 0.0);
        for (k, (_, p, reach, c)) in lamps.iter().enumerate() {
            put(10 + 2 * k, p.to_array(), *reach);
            put(11 + 2 * k, c.to_array(), 0.0);
        }
        to[24..40].copy_from_slice(&floor.view.inverse().to_cols_array());
        to
    }

    /// The pictures of what the light sees, one near the car and one farther round it.
    fn sunlit(dev: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> ([wgpu::TextureView; 2], wgpu::BindGroup) {
        let t = dev.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: SUN, height: SUN, depth_or_array_layers: 2 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let one = |k| t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_array_layer: k, array_layer_count: Some(1), ..Default::default() });
        let all = t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let soft = dev.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, compare: Some(wgpu::CompareFunction::LessEqual), ..Default::default() });
        let bind = dev.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&all) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&soft) },
            ],
        });
        ([one(0), one(1)], bind)
    }

    /// One picture into the offscreen textures over `bg`.
    fn pass(&self, dev: &wgpu::Device, queue: &wgpu::Queue, bg: [f32; 4], add: impl FnOnce(&mut wgpu::RenderPass)) {
        let t = self.targets.as_ref().unwrap();
        let mut enc = dev.create_command_encoder(&Default::default());
        add(&mut enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &t.msaa,
                depth_slice: None,
                resolve_target: Some(&t.color),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r: bg[0] as f64, g: bg[1] as f64, b: bg[2] as f64, a: bg[3] as f64 }),
                    store: wgpu::StoreOp::Discard,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &t.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }));
        queue.submit([enc.finish()]);
    }

    /// The last drawn picture, read back from the GPU.
    pub fn read_rgba(&self, dev: &wgpu::Device, queue: &wgpu::Queue) -> Result<image::RgbaImage, String> {
        let t = self.targets.as_ref().ok_or("nothing drawn yet")?;
        let [w, h] = t.size;
        // Rows of a texture copy are padded to 256 bytes.
        let row = (w * 4).div_ceil(256) * 256;
        let buf = dev.create_buffer(&wgpu::BufferDescriptor { label: None, size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = dev.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &t.color_tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        dev.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
        let data = buf.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
        let mut img = image::RgbaImage::new(w, h);
        for y in 0..h {
            let src = &data[(y * row) as usize..(y * row + w * 4) as usize];
            img.as_mut()[(y * w * 4) as usize..((y + 1) * w * 4) as usize].copy_from_slice(src);
        }
        Ok(img)
    }
}

/// How the light sees what is within `wide` round `mid`.
fn sun_view(light: Vec3, mid: Vec3, wide: f32) -> Mat4 {
    let deep = wide * 3.0 + 6000.0;
    let v = glam::camera::rh::view::look_at_mat4(light, Vec3::ZERO, Vec3::X);
    // (in steps of a point of its picture, so that the edges of shadows don't crawl)
    let (m, step) = (v.transform_point3(mid), 2.0 * wide / SUN as f32);
    let at = Vec3::new((m.x / step).round() * step, (m.y / step).round() * step, m.z);
    glam::camera::rh::proj::directx::orthographic(-wide, wide, -wide, wide, -deep, deep) * Mat4::from_translation(-at) * v
}

/// The renderer on its own GPU device, with no window or surface (`--mcp`, `--headless`).
pub struct Headless {
    dev: wgpu::Device,
    queue: wgpu::Queue,
    gpu: Gpu,
}

impl Headless {
    pub fn new() -> Result<Headless, String> {
        let inst = wgpu::Instance::default();
        // (for tests: Windows' own stand-in for a card)
        let stand_in = std::env::var_os("BRICKCRAFT_SOFTWARE_CARD").is_some();
        let adapter = block_on(inst.request_adapter(&wgpu::RequestAdapterOptions { compatible_surface: None, force_fallback_adapter: stand_in, ..Default::default() })).map_err(|e| format!("no GPU adapter: {e}"))?;
        let (dev, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()), ..Default::default() }))
            .map_err(|e| format!("no GPU device: {e}"))?;
        Ok(Headless { gpu: Gpu::new_on(&dev), dev, queue })
    }

    /// A picture `size` pixels big; an error when the GPU can't make one that big.
    pub fn picture(&mut self, mesh: &Mesh, size: [u32; 2], vp: Mat4, bg: [f32; 4]) -> Result<image::RgbaImage, String> {
        let max = self.dev.limits().max_texture_dimension_2d;
        if size[0] == 0 || size[1] == 0 || size[0] > max || size[1] > max {
            return Err(format!("{} x {} is more than the GPU draws ({max})", size[0], size[1]));
        }
        self.gpu.upload_on(&self.dev, mesh);
        self.gpu.ensure_targets(&self.dev, size);
        self.gpu.draw(&self.dev, &self.queue, vp, bg);
        self.gpu.read_rgba(&self.dev, &self.queue)
    }
}

impl Headless {
    /// The pieces on the endless floor, each `at` its place.
    pub fn driven(&mut self, pieces: &[std::sync::Arc<Mesh>], at: &[(usize, Mat4)], floor: &Floor, size: [u32; 2]) -> Result<image::RgbaImage, String> {
        self.keep_pieces(pieces);
        self.kept(at, floor, size)
    }

    /// Sends pieces to the card for the pictures that follow.
    pub fn keep_pieces(&mut self, pieces: &[std::sync::Arc<Mesh>]) {
        self.gpu.set_pieces(pieces);
    }

    /// The marks on the ground for the pictures that follow.
    pub fn mark<'a>(&mut self, lots: impl Iterator<Item = &'a Marks>, base: Vec3) {
        self.gpu.mark(&self.dev, &self.queue, lots, base);
    }

    /// `driven`, of the pieces that were sent last.
    pub fn kept(&mut self, at: &[(usize, Mat4)], floor: &Floor, size: [u32; 2]) -> Result<image::RgbaImage, String> {
        self.gpu.ensure_targets(&self.dev, size);
        self.gpu.draw_driven(&self.dev, &self.queue, at, floor);
        self.gpu.read_rgba(&self.dev, &self.queue)
    }
}

/// Runs a future that finishes without outside events (wgpu's native requests do).
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

#[cfg(test)]
mod workplane_tests {
    use super::*;

    /// The workplane was always 48 x 48 studs. It grows and shrinks with the build, eight studs at a time,
    /// with room left to build on, and is never smaller than a 32 x 32 plate.
    #[test]
    fn the_workplane_is_as_large_as_the_build_needs() {
        let build = |x0: f32, x1: f32, z0: f32, z1: f32| Aabb { min: Vec3::new(x0, -24.0, z0) * 20.0, max: Vec3::new(x1, 0.0, z1) * 20.0 };
        assert_eq!(ground_area(&Aabb::empty()), [-16, 16, -16, 16]);
        assert_eq!(ground_area(&build(-2.0, 2.0, -1.0, 1.0)), [-16, 16, -16, 16]);
        assert_eq!(ground_area(&build(-2.0, 9.0, -1.0, 1.0)), [-16, 24, -16, 16]);
        assert_eq!(ground_area(&build(-40.0, 50.0, -1.0, 12.0)), [-48, 64, -16, 24]);
        assert_eq!(ground_area(&build(100.0, 102.0, -1.0, 1.0)), [80, 112, -16, 16]);
        // A part dragged towards the horizon, and a build wholly beyond the limit.
        assert_eq!(ground_area(&build(-1.0, 1e7, -1.0, 1.0)), [-16, 2000, -16, 16]);
        assert_eq!(ground_area(&build(5000.0, 5002.0, -1.0, 1.0)), [1968, 2000, -16, 16]);
        // A 16 stud plate turned about ends a hair over the block edge.
        assert_eq!(ground_area(&build(-8.0, 8.00001, -8.00001, 8.0)), [-16, 16, -16, 16]);
        let mut m = Mesh::default();
        add_ground_grid(&mut m, [-16, 24, -16, 16], 8.0, [1.0; 4]);
        assert_eq!(m.lines.len(), 2 * (41 + 33));
        let (lo, hi) = m.lines.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), v| (a.min(v.pos.into()), b.max(v.pos.into())));
        assert_eq!((lo, hi), (Vec3::new(-320.0, 8.0, -320.0), Vec3::new(480.0, 8.0, 320.0)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All of a model is in view after Zoom to Fit, in a wide window and in a narrow one, from any side.
    #[test]
    fn fit_shows_the_whole_model_in_a_view_of_any_shape() {
        let b = Aabb { min: Vec3::new(-200.0, -60.0, -40.0), max: Vec3::new(120.0, 0.0, 40.0) };
        for aspect in [2.5, 1.0, 0.45, 0.2] {
            let mut far = 0f32;
            for (yaw, ortho) in (0..12).flat_map(|k| [(k as f32 * 0.55, false), (k as f32 * 0.55, true)]) {
                let mut cam = Camera { yaw, ortho, ..Default::default() };
                cam.fit(b, aspect);
                let vp = cam.view_proj(aspect);
                for k in 0..8 {
                    let c = Vec3::new([b.min.x, b.max.x][k & 1], [b.min.y, b.max.y][k >> 1 & 1], [b.min.z, b.max.z][k >> 2]);
                    let p = vp.project_point3(c);
                    assert!(p.x.abs() < 1.0 && p.y.abs() < 1.0, "a view {aspect} times as wide as high, turned {yaw}: a corner is at {p}");
                    far = far.max(p.x.abs()).max(p.y.abs());
                }
            }
            assert!(far > 0.6, "and it isn't small: {far} at {aspect}");
        }
    }

    /// Plates on the floor are darker where a shadow lies and nowhere else, wherever they are seen from.
    #[test]
    fn plates_on_the_floor_are_dark_only_in_a_shadow() {
        let Ok(mut gpu) = Headless::new() else { return eprintln!("no graphics card: not tried") };
        // A field as large as the kart track, and a brick high over one corner of it.
        let n = 600;
        let field = Mesh { mosaic: Some(std::sync::Arc::new(Mosaic { low: [-4000.0, -3000.0], wide: n, cells: vec![[200, 200, 200, LIES]; (n * n) as usize] })), ..Default::default() };
        let mut brick = Mesh::default();
        let corner = |x: f32, z: f32| Vertex { pos: [x, 0.0, z], nrm: [0.0, -1.0, 0.0], col: [1.0, 0.0, 0.0, 1.0] };
        brick.opaque = [(-40.0, -40.0), (40.0, -40.0), (40.0, 40.0), (-40.0, -40.0), (40.0, 40.0), (-40.0, 40.0)].map(|(x, z)| corner(x, z)).to_vec();
        let (pieces, size) = ([field, brick].map(std::sync::Arc::new), [240, 160]);
        for k in 0..60 {
            let at = Vec3::new(-700.0 + 73.7 * k as f32, 0.0, 311.3 + 41.9 * k as f32);
            let cam = Camera { target: at + Vec3::Y * -30.0, yaw: 0.37 * k as f32, pitch: 0.42, dist: 420.0, sees: 60_000.0, ..Default::default() };
            let floor = Floor { view: cam.view_proj(1.5), eye: cam.eye(), colour: [0.5; 3], back: [0.3; 3], far: 60_000.0, mid: Vec3::ZERO, wide: 400.0, air: Air::NONE };
            // (its shadow falls where the middle of the picture is)
            let up = Vec3::new(-LIGHT[0], -LIGHT[1], -LIGHT[2]) * -120.0;
            let over = Mat4::from_translation(at + Vec3::new(up.x, -120.0, up.z));
            let img = gpu.driven(&pieces, &[(0, Mat4::IDENTITY), (1, over)], &floor, size).unwrap();
            let bright = |x: u32, y: u32| img.get_pixel(x, y)[1];
            let p = floor.view.project_point3(at);
            let mid = bright(((p.x + 1.0) * 120.0) as u32, ((1.0 - p.y) * 80.0) as u32);
            let low: Vec<u8> = (0..12).map(|i| bright(10 + 20 * i, 155)).collect();
            assert!(low.iter().all(|b| *b > 150), "picture {k}: dark without a shadow, {low:?}");
            assert!((90..140).contains(&mid), "picture {k}: no shadow under the brick, {mid}");
        }
    }

    /// When something breaks, only what is new goes to the card, and a piece that isn't in the picture doesn't.
    #[test]
    fn only_new_pieces_are_sent_to_the_card() {
        let Ok(mut gpu) = Headless::new() else { return eprintln!("no graphics card: not tried") };
        let one = |c: f32| std::sync::Arc::new(Mesh { opaque: [(0.0, 0.0), (40.0, 0.0), (0.0, 40.0)].map(|(x, z)| Vertex { pos: [x, -8.0, z], nrm: [0.0, -1.0, 0.0], col: [c, 0.0, 0.0, 1.0] }).to_vec(), ..Default::default() });
        let field = std::sync::Arc::new(Mesh { mosaic: Some(std::sync::Arc::new(Mosaic { low: [-80.0; 2], wide: 8, cells: vec![[200, 200, 200, LIES]; 64] })), ..Default::default() });
        let cam = Camera { target: Vec3::ZERO, yaw: 0.4, pitch: 0.7, dist: 300.0, sees: 9000.0, ..Default::default() };
        let floor = Floor { view: cam.view_proj(1.0), eye: cam.eye(), colour: [0.5; 3], back: [0.3; 3], far: 9000.0, mid: Vec3::ZERO, wide: 400.0, air: Air::NONE };
        let (a, b, c) = (one(1.0), one(0.8), one(0.6));
        let at = |n: usize| (n, Mat4::from_translation(Vec3::X * 50.0 * n as f32));
        let first = gpu.driven(&[field.clone(), a.clone(), b.clone()], &[at(0), at(1)], &floor, [64, 64]).unwrap();
        assert_eq!(gpu.gpu.sent, 2, "the third isn't in the picture");
        gpu.driven(&[field.clone(), a.clone(), b.clone(), c.clone()], &[at(0), at(1), at(3)], &floor, [64, 64]).unwrap();
        assert_eq!(gpu.gpu.sent, 3, "only the new one");
        // In another order, one gone, and the same ground under a new mesh.
        let again = std::sync::Arc::new(Mesh { mosaic: field.mosaic.clone(), ..Default::default() });
        assert!(gpu.driven(&[again, c, a], &[at(0), (2, at(1).1)], &floor, [64, 64]).unwrap() == first);
        assert_eq!((gpu.gpu.sent, gpu.gpu.spare.0.len()), (4, 0), "its plates were there already");
    }

    /// Bricks that touch are drawn touching: no gap to look into, just two shades of their colour.
    #[test]
    fn touching_bricks_are_drawn_flush_and_in_two_shades() {
        let mut lib = Library::new(None);
        let p = |k: usize| format!("{} {} {}", [-10, 10][k & 1], [0, 24][k >> 1 & 1], [-10, 10][k >> 2]);
        let faces: String = [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]].iter().map(|q| format!("4 16 {} {} {} {}\n", p(q[0]), p(q[1]), p(q[2]), p(q[3]))).collect();
        lib.put_virtual("block.dat", format!("0 block\n{faces}").into_bytes());
        let at = |line: usize, x: f32, y: f32| Instance { line, step: 0, m: Mat4::from_translation(Vec3::new(x, y, 0.0)), color: 4, name: "block.dat".into(), glow: None, glue: None };
        let mut drawn = |i: Instance| {
            let mesh = build_mesh(&mut lib, &[(i, Look::Normal)], true);
            (mesh.bbox.unwrap(), mesh.opaque[0].col)
        };
        let ((a, shade), (beside, other), (below, _)) = (drawn(at(1, 0.0, 0.0)), drawn(at(2, 20.0, 0.0)), drawn(at(3, 0.0, 24.0)));
        assert!((beside.min.x - a.max.x).abs() < 1e-3, "a gap of {} beside it", beside.min.x - a.max.x);
        assert!((below.min.y - a.max.y).abs() < 1e-3, "a gap of {} below it", below.min.y - a.max.y);
        assert_ne!(shade, other);
    }
}
