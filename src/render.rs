//! Meshes, the orbit camera and the wgpu renderer (draws into an offscreen texture that
//! egui shows as an image).

use crate::ldraw::{Aabb, Instance, Library};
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
}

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

/// How much of a lit spot is seen through the clear faces in front of it.
const THROUGH: f32 = 0.75;

fn mesh_of(lib: &mut Library, items: &[(Instance, Look)], edges: bool, seams: bool) -> Mesh {
    let mut mesh = Mesh::default();
    let mut bb = Aabb::empty();
    // The lit spots again, drawn last: they shine through clear faces in front of them.
    let mut through: Vec<Vertex> = Vec::new();
    for (inst, look) in items {
        let g = lib.part(&inst.name);
        let lights = inst.glow.as_ref().filter(|_| matches!(look, Look::Lit | Look::Selected));
        let whole = lights.and_then(|l| l.whole).filter(|_| *look == Look::Lit);
        let shining = crate::lamp::shining(&g, lights);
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
            let colour = lib.colours.get(code);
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
            // A normal twice as long tells the shader the face gives off light.
            if spot.is_some() || whole.is_some() {
                n *= 2.0;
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
        let own = lib.colours.get(inst.color).rgba.map(|x| x as f32 / 255.0);
        for (v, (l, _)) in &shining.patches {
            let p = v.map(|p| m.transform_point3(p));
            let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero() * 2.0;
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
                    let e = lib.colours.get(if let Look::Paint(p) = look { *p } else { inst.color }).edge;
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
    mesh.trans.extend(through);
    if !bb.is_empty() {
        mesh.bbox = Some(bb);
    }
    mesh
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
}

impl Default for Camera {
    fn default() -> Self {
        Camera { target: Vec3::new(0.0, -20.0, 0.0), yaw: 0.6, pitch: 0.5, dist: 500.0, fov: 35f32.to_radians(), ortho: false }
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
        let far = self.dist * 20.0 + 5000.0;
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

const SHADER: &str = r#"
struct U {
    vp: mat4x4<f32>, light: vec4<f32>,
    // For what is driven about on the endless floor: where the piece is, the view, the floor's colour, what it fades
    // into, and the eye (w: how far it sees the floor).
    at: mat4x4<f32>, view: mat4x4<f32>, floor: vec4<f32>, back: vec4<f32>, eye: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
struct VIn { @location(0) pos: vec3<f32>, @location(1) nrm: vec3<f32>, @location(2) col: vec4<f32> };
struct VOut { @builtin(position) p: vec4<f32>, @location(0) n: vec3<f32>, @location(1) c: vec4<f32> };
@vertex fn vs(v: VIn) -> VOut {
    var o: VOut;
    o.p = u.vp * vec4<f32>(v.pos, 1.0);
    o.n = v.nrm;
    o.c = v.col;
    return o;
}
@fragment fn fs(i: VOut) -> @location(0) vec4<f32> {
    if (length(i.n) > 1.5) { return vec4<f32>(min(i.c.rgb * 1.15 + vec3<f32>(0.08), vec3<f32>(1.0)), i.c.a); }
    let n = normalize(i.n + vec3<f32>(0.0, 0.0, 1e-6));
    let l = abs(dot(n, normalize(u.light.xyz)));
    let k = 0.5 + 0.5 * l;
    return vec4<f32>(i.c.rgb * k, i.c.a);
}
@fragment fn fs_line(i: VOut) -> @location(0) vec4<f32> { return i.c; }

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
    let l = vec3<f32>(LIGHT);
    o.n = vec3<f32>(p.x - l.x * p.y / l.y, -0.15, p.z - l.z * p.y / l.y);
    o.p = u.view * vec4<f32>(o.n, 1.0);
    o.c = vec4<f32>(0.62);
    return o;
}
// The plate of the showroom without its walls: a pin hole every stud, 16 deep, and the seams between plates of 32.
@fragment fn fs_floor(i: VOut) -> @location(0) vec4<f32> {
    let p = i.n.xz;
    let w = max(length(dpdx(p)), length(dpdy(p)));
    let hole = (floor(p / 20.0) + vec2<f32>(0.5)) * 20.0;
    let d = length(p - hole) - 6.0;
    let see = normalize(i.n - u.eye.xyz);
    let deep = p + see.xz * (16.0 / max(see.y, 0.02));
    let inside = select(0.52, 0.2, length(deep - hole) < 6.0);
    let far = smoothstep(3.0, 9.0, w);
    let in_hole = mix(1.0 - smoothstep(-0.6 * w, 0.6 * w, d), 0.2827, far);
    var k = mix(1.0, mix(inside, 0.36, far), in_hole);
    let seam = abs(p - round(p / 640.0) * 640.0);
    k = k * (1.0 - 0.3 * (1.0 - smoothstep(0.6, 0.6 + max(w, 0.8), min(seam.x, seam.y))) * (1.0 - smoothstep(8.0, 40.0, w)));
    let fade = smoothstep(0.12 * u.eye.w, 0.8 * u.eye.w, length(i.n - u.eye.xyz));
    return vec4<f32>(mix(u.floor.rgb * k * i.c.r, u.back.rgb, fade), 1.0);
}
"#;

pub const LIGHT: [f32; 3] = [-0.35, -1.0, 0.55];
const SAMPLES: u32 = 4;
const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// One piece's numbers on the graphics card (`U` in the shader), and how far apart they lie.
const PIECE: u64 = 256;

/// The endless floor (at y = 0) under what is driven, and how it is seen.
#[derive(Clone, Copy)]
pub struct Floor {
    pub view: Mat4,
    pub eye: Vec3,
    pub colour: [f32; 3],
    /// What it fades into far away, and how far that is.
    pub back: [f32; 3],
    pub far: f32,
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
    shadow: wgpu::RenderPipeline,
    /// The floor's square.
    square: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    ubuf: wgpu::Buffer,
    bind: wgpu::BindGroup,
    targets: Option<Targets>,
    tex_id: Option<egui::TextureId>,
    /// Solid, line and see-through vertices, each split into buffers under the card's
    /// largest buffer size (a big model's mesh is several hundred MB).
    vb: Buffers,
    /// What moves, sent again for every picture while the rest stays.
    moving: Buffers,
    /// What is drawn each at its own place (`draw_driven`).
    pieces: Vec<Buffers>,
}

/// Faces, lines and see-through faces on the graphics card, each in pieces with their numbers of corners.
type Buffers = [Vec<(wgpu::Buffer, u32)>; 3];

impl Gpu {
    pub fn new(rs: &egui_wgpu::RenderState) -> Gpu {
        Gpu::new_on(&rs.device)
    }

    /// The pipelines on any device: the window's, or a windowless one (`Headless`).
    pub fn new_on(dev: &wgpu::Device) -> Gpu {
        let module = dev.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("brick shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.replace("LIGHT", &format!("{:?}, {:?}, {:?}", LIGHT[0], LIGHT[1], LIGHT[2])).into()),
        });
        let bgl = dev.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let (ubuf, bind) = Self::numbers(dev, &bgl, 1);
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4];
        let make = |topology, vs: &str, fs: &str, blend: bool, bias: i32| {
            dev.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: Some(&layout),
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
                    depth_write_enabled: Some(!blend),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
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
                        blend: if blend { Some(wgpu::BlendState::ALPHA_BLENDING) } else { None },
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let tri = make(wgpu::PrimitiveTopology::TriangleList, "vs", "fs", false, 2);
        let tri_blend = make(wgpu::PrimitiveTopology::TriangleList, "vs", "fs", true, 2);
        let line = make(wgpu::PrimitiveTopology::LineList, "vs", "fs_line", false, 0);
        let floor = make(wgpu::PrimitiveTopology::TriangleList, "vs_floor", "fs_floor", false, 0);
        let shadow = make(wgpu::PrimitiveTopology::TriangleList, "vs_shadow", "fs_floor", false, 0);
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, z)| Vertex { pos: [x, 0.0, z], nrm: [0.0; 3], col: [1.0; 4] });
        let square = dev.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&corners), usage: wgpu::BufferUsages::VERTEX });
        Gpu { tri, tri_blend, line, floor, shadow, square, layout: bgl, pieces: vec![], ubuf, bind, targets: None, tex_id: None, vb: Default::default(), moving: Default::default() }
    }

    /// Room for the numbers of `n` pieces.
    fn numbers(dev: &wgpu::Device, layout: &wgpu::BindGroupLayout, n: u64) -> (wgpu::Buffer, wgpu::BindGroup) {
        let buf = dev.create_buffer(&wgpu::BufferDescriptor { label: None, size: n * PIECE, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let one = wgpu::BufferBinding { buffer: &buf, offset: 0, size: std::num::NonZeroU64::new(PIECE) };
        let bind = dev.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(one) }] });
        (buf, bind)
    }

    pub fn upload(&mut self, rs: &egui_wgpu::RenderState, mesh: &Mesh) {
        self.upload_on(&rs.device, mesh);
    }

    pub fn upload_on(&mut self, dev: &wgpu::Device, mesh: &Mesh) {
        self.vb = Self::buffers(dev, mesh);
    }

    /// The parts that move, drawn with the rest until they are sent again (an empty mesh: none).
    pub fn upload_moving(&mut self, dev: &wgpu::Device, mesh: &Mesh) {
        self.moving = Self::buffers(dev, mesh);
    }

    /// What `draw_driven` draws, each at its own place.
    pub fn upload_pieces(&mut self, dev: &wgpu::Device, pieces: &[Mesh]) {
        self.pieces = pieces.iter().map(|m| Self::buffers(dev, m)).collect();
        (self.ubuf, self.bind) = Self::numbers(dev, &self.layout, pieces.len() as u64 + 1);
    }

    fn buffers(dev: &wgpu::Device, mesh: &Mesh) -> Buffers {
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
    pub fn render_driven(&mut self, rs: &egui_wgpu::RenderState, size: [u32; 2], at: &[Mat4], floor: &Floor) -> egui::TextureId {
        let id = self.shown_as(rs, size);
        self.draw_driven(&rs.device, &rs.queue, at, floor);
        id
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

    /// The endless floor, the pieces' shadows on it and the pieces, each `at` its place.
    pub fn draw_driven(&mut self, dev: &wgpu::Device, queue: &wgpu::Queue, at: &[Mat4], floor: &Floor) {
        let rgb = |c: [f32; 3]| [c[0], c[1], c[2], 1.0];
        let mut u = vec![0f32; (at.len() + 1) * PIECE as usize / 4];
        for (m, to) in std::iter::once(&Mat4::IDENTITY).chain(at).zip(u.chunks_mut(PIECE as usize / 4)) {
            to[..16].copy_from_slice(&(floor.view * *m).to_cols_array());
            // (the light as the piece sees it)
            to[16..19].copy_from_slice(&m.inverse().transform_vector3(Vec3::from(LIGHT)).normalize_or(Vec3::NEG_Y).to_array());
            to[20..36].copy_from_slice(&m.to_cols_array());
            to[36..52].copy_from_slice(&floor.view.to_cols_array());
            to[52..56].copy_from_slice(&rgb(floor.colour));
            to[56..60].copy_from_slice(&rgb(floor.back));
            to[60..63].copy_from_slice(&floor.eye.to_array());
            to[63] = floor.far;
        }
        queue.write_buffer(&self.ubuf, 0, bytemuck::cast_slice(&u[..(at.len().min(self.pieces.len()) + 1) * PIECE as usize / 4]));
        self.pass(dev, queue, rgb(floor.back), |rp| {
            rp.set_pipeline(&self.floor);
            rp.set_bind_group(0, &self.bind, &[0]);
            rp.set_vertex_buffer(0, self.square.slice(..));
            rp.draw(0..6, 0..1);
            for (k, pipe) in [(0, &self.shadow), (0, &self.tri), (1, &self.line), (2, &self.tri_blend)] {
                rp.set_pipeline(pipe);
                for (n, piece) in self.pieces.iter().take(at.len()).enumerate().filter(|p| !p.1[k].is_empty()) {
                    rp.set_bind_group(0, &self.bind, &[(n as u32 + 1) * PIECE as u32]);
                    for (b, n) in &piece[k] {
                        rp.set_vertex_buffer(0, b.slice(..));
                        rp.draw(0..*n, 0..1);
                    }
                }
            }
        });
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

/// The renderer on its own GPU device, with no window or surface (`--mcp`, `--headless`).
pub struct Headless {
    dev: wgpu::Device,
    queue: wgpu::Queue,
    gpu: Gpu,
}

impl Headless {
    pub fn new() -> Result<Headless, String> {
        let inst = wgpu::Instance::default();
        let adapter = block_on(inst.request_adapter(&wgpu::RequestAdapterOptions { compatible_surface: None, ..Default::default() })).map_err(|e| format!("no GPU adapter: {e}"))?;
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
    pub fn driven(&mut self, pieces: &[Mesh], at: &[Mat4], floor: &Floor, size: [u32; 2]) -> Result<image::RgbaImage, String> {
        self.gpu.upload_pieces(&self.dev, pieces);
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
