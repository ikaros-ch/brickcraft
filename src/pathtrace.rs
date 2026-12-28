//! Photo-real rendering (File > Render Image, Studio's "Photo Realistic" render): a CPU path
//! tracer over the model's triangles. Smoothed normals, LDraw colours turned into materials by
//! their finish (ABS plastic with a clear coat, transparent, chrome, metallic, pearl, rubber,
//! glow), image-based lighting presets with a key light, a floor that catches shadows (also on
//! a transparent background), depth of field, progressive passes and a denoiser. BrickCraft's
//! own code; Studio's renderer is not used.

use crate::ldraw::{Instance, Library};
use crate::render::Camera;
use glam::{Vec2, Vec3};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

mod gpu;
pub mod anim;
pub mod env;
pub mod plates;
pub mod window;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lighting {
    /// Soft white studio dome with a key light (Studio's default look).
    Studio,
    /// Blue sky with a warm sun.
    Daylight,
    /// The sun low over the horizon, in an orange sky.
    Sunset,
    /// A grey sky, bright all over.
    Cloudy,
    /// Dark room with a strong key and a rim light.
    Dark,
    /// A clear night: a cool moon, a dark blue sky with stars.
    Night,
    /// Absolute Dark: no light at all; only parts that give off light (and glowing
    /// surroundings) are seen.
    Black,
}

impl Lighting {
    pub const ALL: [Lighting; 7] = [Lighting::Studio, Lighting::Daylight, Lighting::Sunset, Lighting::Cloudy, Lighting::Night, Lighting::Dark, Lighting::Black];

    pub fn label(self) -> &'static str {
        match self {
            Lighting::Studio => "Studio",
            Lighting::Daylight => "Daylight",
            Lighting::Sunset => "Sunset",
            Lighting::Cloudy => "Cloudy",
            Lighting::Dark => "Dark",
            Lighting::Night => "Night",
            Lighting::Black => "Absolute Dark",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Background {
    /// The lighting's own surroundings.
    Environment,
    Colour([u8; 3]),
    /// Nothing behind the model (PNG alpha); the floor keeps only its shadow.
    Transparent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub width: u32,
    pub height: u32,
    /// Samples per pixel.
    pub samples: u32,
    pub bounces: u32,
    pub lighting: Lighting,
    pub background: Background,
    /// A floor under the model that catches shadows.
    pub floor: bool,
    /// Depth of field: lens size as a share of the distance to the target (0 = all sharp).
    pub aperture: f32,
    pub denoise: bool,
    pub exposure: f32,
    /// Render on the graphics card when there is one (the CPU otherwise).
    pub gpu: bool,
    /// Which graphics card: 0 = the best one automatically, k = the k-th of `gpu::cards()`.
    pub gpu_index: u32,
    /// Floor height (LDU, y down); under the scene when None.
    pub floor_at: Option<f32>,
    /// Depth of field: the distance from the camera that is sharp (LDU); the camera's target
    /// when None.
    pub focus: Option<f32>,
    /// Where the key light comes from, turned about the vertical (degrees; 0 = left-front), and
    /// how bright the lights are (1 = the preset's own).
    pub light_turn: f32,
    pub light_strength: f32,
    /// Where the sun or the moon stands (a direction), whichever way the camera looks.
    pub sun: Option<Vec3>,
    /// How much of the sky is full of clouds (Play's sky; 0: none).
    pub clouds: f32,
    /// Ambient occlusion: how much darker it gets where surfaces meet than the light alone makes it (0 to 1).
    pub corners: f32,
    /// Live preview: report pictures often.
    pub preview: bool,
    /// Fall to the ground: the model drops onto the floor and tips over until it rests the way
    /// it would really land.
    pub settle: bool,
    /// Every cable, hose and string falls to the ground, still connected.
    pub cables_fall: bool,
}

/// Ambient occlusion, as it is when nobody has chosen.
pub const CORNERS: f32 = 0.7;

/// How far off something may be to darken a surface (LDU): further in a picture of something large.
fn corner_reach(cam: &Camera) -> f32 {
    (cam.dist * 0.15).clamp(60.0, 400.0)
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { width: 1280, height: 720, samples: 64, bounces: 6, lighting: Lighting::Studio, background: Background::Environment, floor: true, aperture: 0.0, denoise: true, corners: CORNERS, exposure: 1.0, gpu: true, gpu_index: 0, floor_at: None, focus: None, light_turn: 0.0, light_strength: 1.0, sun: None, clouds: 0.0, preview: false, settle: false, cables_fall: false }
    }
}

/// Studio's quality steps: samples per pixel.
pub const QUALITY: [(&str, u32); 4] = [("Draft", 16), ("Medium", 64), ("High", 256), ("Ultra", 1024)];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Plastic,
    Glass,
    Metal,
    Rubber,
}

#[derive(Clone, Copy, Debug)]
pub struct Material {
    albedo: Vec3,
    kind: Kind,
    rough: f32,
    /// Clear-coat reflectance at normal incidence.
    f0: f32,
    /// Light it gives off (linear; zero for most). The surface keeps its own shading under it.
    emit: Vec3,
    /// How many times `emit` reaches the matte surfaces around it: more than once for a strong lit
    /// spot, which would burn out to white if it were seen that bright. 0: the surroundings' own
    /// lights and glowing colours (as once).
    cast: f32,
}

impl Material {
    /// A plain surface for surroundings: matte (`rough` 1) to glossy (0), and light it gives off.
    pub fn surround(rgb: [f32; 3], rough: f32, f0: f32, emit: [f32; 3]) -> Material {
        Material { albedo: Vec3::from(rgb), kind: if rough >= 0.99 { Kind::Rubber } else { Kind::Plastic }, rough, f0, emit: Vec3::from(emit), cast: 0.0 }
    }

    /// A lit spot of a part: plastic in the light's colour, seen no brighter than strength 6.
    fn lamp(l: &crate::lamp::Lit, strength: f32) -> Material {
        let [r, g, b] = l.color;
        let plastic = material("", [r, g, b, 255]);
        let look = strength.min(6.0);
        Material { emit: plastic.albedo * look * (l.percent as f32 / 100.0) * 0.25, cast: strength / look, ..plastic }
    }
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// A material from an LDraw colour: its finish from the name, its colour in linear light.
fn material(name: &str, rgba: [u8; 4]) -> Material {
    let n = name.to_lowercase();
    let albedo = Vec3::new(srgb_to_linear(rgba[0]), srgb_to_linear(rgba[1]), srgb_to_linear(rgba[2]));
    if rgba[3] < 250 || n.starts_with("trans") || n.contains("opal") {
        Material { albedo, kind: Kind::Glass, rough: if n.contains("opal") || n.contains("glitter") { 0.15 } else { 0.0 }, f0: 0.04, emit: Vec3::ZERO, cast: 0.0 }
    } else if n.contains("chrome") {
        Material { albedo: albedo.max(Vec3::splat(0.25)), kind: Kind::Metal, rough: 0.03, f0: 1.0, emit: Vec3::ZERO, cast: 0.0 }
    } else if n.contains("metal") || n.contains("copper") || n.contains("silver") && !n.contains("flat") || n.contains("gold") && !n.contains("pearl") {
        Material { albedo, kind: Kind::Metal, rough: 0.22, f0: 1.0, emit: Vec3::ZERO, cast: 0.0 }
    } else if n.contains("pearl") || n.contains("satin") {
        Material { albedo, kind: Kind::Plastic, rough: 0.25, f0: 0.12, emit: Vec3::ZERO, cast: 0.0 }
    } else if n.contains("rubber") {
        Material { albedo, kind: Kind::Rubber, rough: 1.0, f0: 0.0, emit: Vec3::ZERO, cast: 0.0 }
    } else if n.contains("glow") {
        Material { albedo, kind: Kind::Plastic, rough: 0.06, f0: 0.045, emit: albedo * 0.6, cast: 0.0 }
    } else {
        // ABS: a coloured base under a thin, slightly rough clear coat.
        Material { albedo, kind: Kind::Plastic, rough: 0.06, f0: 0.045, emit: Vec3::ZERO, cast: 0.0 }
    }
}

struct Tri {
    v: [Vec3; 3],
    n: [Vec3; 3],
    mat: u32,
}

impl Tri {
    /// Straight out of its real face (its `n` are smoothed), as long as twice its area.
    fn across(&self) -> Vec3 {
        (self.v[1] - self.v[0]).cross(self.v[2] - self.v[0])
    }

    /// Its smoothed normal at a spot (barycentric u, v).
    fn normal(&self, u: f32, v: f32) -> Vec3 {
        (self.n[0] * (1.0 - u - v) + self.n[1] * u + self.n[2] * v).normalize_or(self.n[0])
    }
}

#[derive(Clone, Copy)]
struct Node {
    lo: Vec3,
    hi: Vec3,
    /// Leaf: first triangle; inner: left child (right is left + 1).
    start: u32,
    count: u32,
}

pub struct Scene {
    tris: Vec<Tri>,
    mats: Vec<Material>,
    nodes: Vec<Node>,
    /// The model's bounds (without its surroundings).
    hi: Vec3,
    lo: Vec3,
    /// Materials from this index on belong to the surroundings: they don't shadow the lights
    /// (the key light shines into a showroom through its ceiling).
    env_mat: u32,
    /// The endless studded or Technic plate under everything (env.rs), if any.
    ground: Option<env::Ground>,
    /// The track or the land of Play that lies on it.
    plates: Option<plates::Plates>,
    /// The lit faces (those with `Material::cast`), to aim rays at: each one's number and the running
    /// sum of area times light (times `near`).
    lamps: Vec<(u32, f32)>,
    /// What the picture is of, and 1 / how far round it squared: lit faces near it are aimed at more often than those
    /// far off (0: all alike).
    heart: [f32; 4],
}

impl Scene {
    /// Its many lights are lit for a picture of what is `at` there, so far round it: the ones that matter there are
    /// aimed at most, and all fall so many `times` on what is round them.
    pub fn light_up(&mut self, at: Vec3, within: f32, times: f32) {
        self.heart = [at.x, at.y, at.z, within.max(1.0).powi(-2)];
        self.mats.iter_mut().for_each(|m| m.cast *= times);
        self.find_lamps();
    }

    /// How much more often a lit face is aimed at for being near what the picture is of.
    fn near(&self, tri: u32) -> f32 {
        let [x, y, z, w] = self.heart;
        1.0 / (1.0 + self.tris[tri as usize].v[0].distance_squared(Vec3::new(x, y, z)) * w)
    }

    fn find_lamps(&mut self) {
        self.lamps.clear();
        let mut sum = 0.0;
        for (i, t) in self.tris.iter().enumerate() {
            let m = &self.mats[t.mat as usize];
            let light = t.across().length() * 0.5 * m.cast * m.emit.element_sum() * self.near(i as u32);
            if light > 0.0 {
                sum += light;
                self.lamps.push((i as u32, sum));
            }
        }
    }
}

/// Triangles of the instances with the light they give off, their normals smoothed across edges
/// flatter than 35 degrees.
pub fn scene(lib: &mut Library, insts: &[Instance]) -> Scene {
    scene_with(lib, insts, &|_, _| env::Built::default())
}

/// `scene` with surroundings: `surround` gets the model's bounds and gives the triangles around
/// it (env.rs).
pub fn scene_with(lib: &mut Library, insts: &[Instance], surround: &dyn Fn(Vec3, Vec3) -> env::Built) -> Scene {
    let mut tris: Vec<Tri> = Vec::new();
    let mut mats: Vec<Material> = Vec::new();
    let mut mat_of: std::collections::HashMap<MatKey, u32> = Default::default();
    for inst in insts {
        add_part(lib, inst, &mut tris, &mut mats, &mut mat_of);
    }
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for t in &tris {
        for p in t.v {
            lo = lo.min(p);
            hi = hi.max(p);
        }
    }
    if tris.is_empty() {
        (lo, hi) = (Vec3::ZERO, Vec3::ZERO);
    }
    let built = surround(lo, hi);
    // The surroundings' LEGO trees are real parts: they shade and cast shadows like the model.
    for inst in tree_instances(lib, hi.y, &built.trees) {
        add_part(lib, &inst, &mut tris, &mut mats, &mut mat_of);
    }
    smooth(&mut tris);
    // The surroundings: flat faces, their own materials.
    let env_mat = mats.len() as u32;
    for (v, m) in built.tris {
        let n = (v[1] - v[0]).cross(v[2] - v[0]);
        if n.length_squared() < 1e-12 {
            continue;
        }
        mats.push(m);
        tris.push(Tri { v, n: [n.normalize(); 3], mat: (mats.len() - 1) as u32 });
    }
    let mut s = Scene { tris, mats, nodes: Vec::new(), hi, lo, env_mat, ground: built.ground, plates: None, lamps: Vec::new(), heart: [0.0; 4] };
    s.build();
    s
}

/// Makes a scene of pieces that each have a place of their own, some of them many times (Play's).
#[derive(Default)]
pub struct Pieces {
    tris: Vec<Tri>,
    mats: Vec<Material>,
    mat_of: std::collections::HashMap<MatKey, u32>,
}

/// One of them, in its own frame.
pub struct Piece(Vec<Tri>);

impl Piece {
    pub fn triangles(&self) -> usize {
        self.0.len()
    }

    /// The box round it, there.
    pub fn bounds(&self, at: &glam::Mat4) -> [Vec3; 2] {
        self.0.iter().flat_map(|t| t.v).map(|v| at.transform_point3(v)).fold([Vec3::MAX, Vec3::MIN], |[a, b], p| [a.min(p), b.max(p)])
    }
}

impl Pieces {
    /// Parts that belong together.
    pub fn parts(&mut self, lib: &mut Library, parts: &[Instance]) -> Piece {
        let mut tris = Vec::new();
        parts.iter().for_each(|i| add_part(lib, i, &mut tris, &mut self.mats, &mut self.mat_of));
        smooth(&mut tris);
        Piece(tris)
    }

    /// What is only known as it is drawn: plastic in the colours of its faces.
    pub fn mesh(&mut self, m: &crate::render::Mesh) -> Piece {
        let mut tris = Vec::new();
        for f in m.opaque.chunks_exact(3).chain(m.trans.chunks_exact(3)) {
            let v = [0, 1, 2].map(|k| Vec3::from(f[k].pos));
            let n = (v[1] - v[0]).cross(v[2] - v[0]);
            if n.length_squared() < 1e-12 {
                continue;
            }
            let c = f[0].col.map(|x| (x * 255.0).round().clamp(0.0, 255.0) as u8);
            // (a normal as long as that: it gives off light, `render::glowing`)
            let long = Vec3::from(f[0].nrm).length();
            let glow = if long > 1.5 { ((long - 2.0) * 100.0).round().max(1.0) as u32 } else { 0 };
            let mat = *self.mat_of.entry(MatKey::Seen(c, glow)).or_insert_with(|| {
                let mut m = material("", c);
                if glow > 0 {
                    m.emit = Vec3::new(srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2])) * glow as f32 * 0.25;
                    m.cast = 1.0;
                }
                self.mats.push(m);
                (self.mats.len() - 1) as u32
            });
            tris.push(Tri { v, n: [n.normalize(); 3], mat });
        }
        smooth(&mut tris);
        Piece(tris)
    }

    pub fn put(&mut self, p: &Piece, at: &glam::Mat4) {
        self.tris.extend(p.0.iter().map(|t| Tri { v: t.v.map(|v| at.transform_point3(v)), n: t.n.map(|n| at.transform_vector3(n).normalize_or(UP)), mat: t.mat }));
    }

    pub fn count(&self) -> usize {
        self.tris.len()
    }

    /// The scene, on this ground. `around`: what it is all about.
    pub fn done(self, [lo, hi]: [Vec3; 2], ground: Option<env::Ground>, plates: Option<plates::Plates>) -> Scene {
        let mut s = Scene { env_mat: self.mats.len() as u32, tris: self.tris, mats: self.mats, nodes: Vec::new(), hi, lo, ground, plates, lamps: Vec::new(), heart: [0.0; 4] };
        s.build();
        s
    }
}

/// What a part's faces share a material by.
#[derive(PartialEq, Eq, Hash)]
enum MatKey {
    /// Its colour, the light the whole part gives off, and whether it is rubber.
    Face(u32, Option<([u8; 3], u32)>, bool),
    /// A lit spot: its colour, how far it is turned up, and its strength.
    Lamp([u8; 3], u8, u32),
    /// A face that is known by its look only, and how strong its light is.
    Seen([u8; 4], u32),
}

/// One part's triangles with its materials.
fn add_part(lib: &mut Library, inst: &Instance, tris: &mut Vec<Tri>, mats: &mut Vec<Material>, mat_of: &mut std::collections::HashMap<MatKey, u32>) {
    let g = lib.part(&inst.name);
    let glow = inst.glow.as_ref().and_then(|g| g.whole);
    // Tyres, rubber bands and belts are matte rubber whatever their colour is called.
    let desc = lib.description(&inst.name).to_lowercase();
    let rubber = ["tyre", "tire", "rubber", "band", "belt", "treads", "technic tread (", "technic tread with", "caterpillar"].iter().any(|w| desc.contains(w));
    // Seams between bricks: nothing else shows where one ends here.
    let pm = crate::render::seam_matrix(&inst.m, g.body());
    let shining = crate::lamp::shining(&g, inst.glow.as_ref());
    let faces = g.tris.iter().enumerate().map(|(k, (v, c))| (v, *c, shining.faces.get(&(k as u32))));
    for (v, c, lamp) in faces.chain(shining.patches.iter().map(|(v, l)| (v, 16, Some(l)))) {
        let code = if c == 16 { inst.color } else { c };
        let key = match lamp {
            Some((l, strength)) => MatKey::Lamp(l.color, l.percent, strength.to_bits()),
            None => MatKey::Face(code, glow.map(|g| (g.color, g.strength.to_bits())), rubber),
        };
        let m = *mat_of.entry(key).or_insert_with(|| {
            if let Some((l, strength)) = lamp {
                mats.push(Material::lamp(l, *strength));
                return (mats.len() - 1) as u32;
            }
            let mut m = material(&lib.colours.name(code), lib.colours.get(code).rgba);
            if rubber && m.kind != Kind::Glass {
                m = Material { kind: Kind::Rubber, rough: 1.0, f0: 0.0, ..m };
            }
            if let Some(g) = glow {
                // A light: its colour times its brightness (shown as Kind::Glow emission).
                // A light keeps its plastic and its shading; the light is added on top.
                m.emit = Vec3::new(srgb_to_linear(g.color[0]), srgb_to_linear(g.color[1]), srgb_to_linear(g.color[2])) * g.strength * 0.25;
                m.cast = 1.0;
            }
            mats.push(m);
            (mats.len() - 1) as u32
        });
        let p = v.map(|p| pm.transform_point3(p));
        let n = (p[1] - p[0]).cross(p[2] - p[0]);
        if n.length_squared() < 1e-12 {
            continue;
        }
        let n = n.normalize();
        tris.push(Tri { v: p, n: [n; 3], mat: m });
    }
}

/// The forest's trees as parts standing on the floor at `floor_y`: each trunk brick on the
/// one below, the tree part on top, the whole tree scaled up from its foot. A tree part the
/// library doesn't have leaves just its trunk.
pub fn tree_instances(lib: &mut Library, floor_y: f32, trees: &[env::Tree]) -> Vec<Instance> {
    let mut out = Vec::new();
    for t in trees {
        let foot = glam::Mat4::from_translation(Vec3::new(t.x, floor_y, t.z)) * glam::Mat4::from_scale(Vec3::splat(t.scale));
        let inst = |name: &str, color: u32, y: f32| Instance { line: usize::MAX, step: 0, m: foot * glam::Mat4::from_translation(Vec3::new(0.0, y, 0.0)), color, name: name.to_string(), glow: None, glue: None };
        // A 2x2 round brick is 24 high with its origin at its top.
        let mut y = 0.0;
        for _ in 0..t.trunk {
            y -= 24.0;
            out.push(inst("3941.dat", 70, y));
        }
        let b = lib.part(t.top).body();
        if b.max.y > b.min.y {
            out.push(inst(t.top, t.colour, y - b.max.y));
        }
    }
    out
}

fn smooth(tris: &mut [Tri]) {
    let key = |p: Vec3| ((p.x * 20.0).round() as i64, (p.y * 20.0).round() as i64, (p.z * 20.0).round() as i64);
    let mut at: std::collections::HashMap<(i64, i64, i64), Vec<u32>> = Default::default();
    for (i, t) in tris.iter().enumerate() {
        for p in t.v {
            at.entry(key(p)).or_default().push(i as u32);
        }
    }
    let face: Vec<Vec3> = tris.iter().map(|t| t.n[0]).collect();
    let cos = 35f32.to_radians().cos();
    for (i, t) in tris.iter_mut().enumerate() {
        let f = face[i];
        for k in 0..3 {
            let mut sum = Vec3::ZERO;
            for &j in &at[&key(t.v[k])] {
                let g = face[j as usize];
                if g.dot(f) > cos {
                    sum += g;
                }
            }
            t.n[k] = sum.normalize_or(f);
        }
    }
}

impl Scene {
    /// How far along a ray the first surface is (focus picking).
    pub fn pick(&self, o: Vec3, d: Vec3) -> Option<f32> {
        let on = |t: Option<f32>| t.unwrap_or(f32::MAX);
        let model = on(self.hit(o, d, f32::MAX).map(|h| h.0));
        // (on the ground too)
        let plate = on(self.ground.and_then(|g| g.hit(o, d, model)).map(|h| h.0));
        let t = model.min(plate).min(on(self.plates.as_ref().and_then(|p| p.hit(o, d, model)).map(|m| m.t)));
        (t < f32::MAX).then_some(t)
    }

    /// The model's bounds (without its surroundings).
    pub fn bounds(&self) -> (Vec3, Vec3) {
        (self.lo, self.hi)
    }

    pub fn triangles(&self) -> usize {
        self.tris.len()
    }

    fn build(&mut self) {
        let n = self.tris.len();
        let cent: Vec<Vec3> = self.tris.iter().map(|t| (t.v[0] + t.v[1] + t.v[2]) / 3.0).collect();
        let mut idx: Vec<u32> = (0..n as u32).collect();
        self.nodes.push(Node { lo: Vec3::ZERO, hi: Vec3::ZERO, start: 0, count: n as u32 });
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            let (start, count) = (self.nodes[ni].start as usize, self.nodes[ni].count as usize);
            let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            let (mut clo, mut chi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for &t in &idx[start..start + count] {
                for p in self.tris[t as usize].v {
                    lo = lo.min(p);
                    hi = hi.max(p);
                }
                clo = clo.min(cent[t as usize]);
                chi = chi.max(cent[t as usize]);
            }
            self.nodes[ni].lo = lo;
            self.nodes[ni].hi = hi;
            if count <= 4 {
                continue;
            }
            // Binned surface-area split.
            let ext = chi - clo;
            let axis = if ext.x >= ext.y && ext.x >= ext.z { 0 } else if ext.y >= ext.z { 1 } else { 2 };
            if ext[axis] < 1e-6 {
                continue;
            }
            const BINS: usize = 12;
            let bin = |c: Vec3| (((c[axis] - clo[axis]) / ext[axis] * BINS as f32) as usize).min(BINS - 1);
            let mut bl = [(Vec3::splat(f32::MAX), Vec3::splat(f32::MIN), 0u32); BINS];
            for &t in &idx[start..start + count] {
                let b = &mut bl[bin(cent[t as usize])];
                for p in self.tris[t as usize].v {
                    b.0 = b.0.min(p);
                    b.1 = b.1.max(p);
                }
                b.2 += 1;
            }
            let area = |lo: Vec3, hi: Vec3| {
                let d = (hi - lo).max(Vec3::ZERO);
                d.x * d.y + d.y * d.z + d.z * d.x
            };
            let (mut best, mut cost) = (0, f32::MAX);
            for s in 1..BINS {
                let (mut a, mut b) = ((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN), 0u32), (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN), 0u32));
                for (k, x) in bl.iter().enumerate() {
                    let side = if k < s { &mut a } else { &mut b };
                    if x.2 > 0 {
                        side.0 = side.0.min(x.0);
                        side.1 = side.1.max(x.1);
                        side.2 += x.2;
                    }
                }
                if a.2 == 0 || b.2 == 0 {
                    continue;
                }
                let c = area(a.0, a.1) * a.2 as f32 + area(b.0, b.1) * b.2 as f32;
                if c < cost {
                    cost = c;
                    best = s;
                }
            }
            if best == 0 {
                continue;
            }
            let slice = &mut idx[start..start + count];
            let mut i = 0;
            for j in 0..slice.len() {
                if bin(cent[slice[j] as usize]) < best {
                    slice.swap(i, j);
                    i += 1;
                }
            }
            if i == 0 || i == count {
                continue;
            }
            let left = self.nodes.len();
            self.nodes.push(Node { lo, hi, start: start as u32, count: i as u32 });
            self.nodes.push(Node { lo, hi, start: (start + i) as u32, count: (count - i) as u32 });
            self.nodes[ni].start = left as u32;
            self.nodes[ni].count = 0;
            stack.push(left);
            stack.push(left + 1);
        }
        // Leaves point into the triangle list in BVH order.
        let old = std::mem::take(&mut self.tris);
        let mut slots: Vec<Option<Tri>> = old.into_iter().map(Some).collect();
        self.tris = idx.iter().map(|&i| slots[i as usize].take().unwrap()).collect();
        // The lit faces, now that the order stays.
        self.find_lamps();
    }

    /// Nearest hit: (distance, triangle, barycentric u, v).
    fn hit(&self, o: Vec3, d: Vec3, tmax: f32) -> Option<(f32, usize, f32, f32)> {
        let mut best = None;
        self.walk(o, d, tmax, |h| {
            best = Some(h);
            h.0
        });
        best
    }

    /// Goes through the faces a ray meets, in no order: `met` gets each one's distance, number and
    /// barycentric u, v, and says how far to look from there on.
    fn walk(&self, o: Vec3, d: Vec3, mut tmax: f32, mut met: impl FnMut((f32, usize, f32, f32)) -> f32) {
        if self.nodes.is_empty() || self.tris.is_empty() {
            return;
        }
        let inv = Vec3::ONE / d;
        let mut stack = [0u32; 64];
        let mut sp = 1;
        while sp > 0 {
            sp -= 1;
            let n = self.nodes[stack[sp] as usize];
            let t0 = (n.lo - o) * inv;
            let t1 = (n.hi - o) * inv;
            let tn = t0.min(t1).max_element();
            let tf = t0.max(t1).min_element();
            if tn > tf || tf < 0.0 || tn > tmax {
                continue;
            }
            if n.count > 0 {
                for i in n.start as usize..(n.start + n.count) as usize {
                    let t = &self.tris[i];
                    let (e1, e2) = (t.v[1] - t.v[0], t.v[2] - t.v[0]);
                    let p = d.cross(e2);
                    let det = e1.dot(p);
                    if det.abs() < 1e-9 {
                        continue;
                    }
                    let id = 1.0 / det;
                    let s = o - t.v[0];
                    let u = s.dot(p) * id;
                    if !(0.0..=1.0).contains(&u) {
                        continue;
                    }
                    let q = s.cross(e1);
                    let v = d.dot(q) * id;
                    if v < 0.0 || u + v > 1.0 {
                        continue;
                    }
                    let dist = e2.dot(q) * id;
                    if dist > 1e-3 && dist < tmax {
                        tmax = met((dist, i, u, v));
                    }
                }
            } else if sp + 2 <= stack.len() {
                stack[sp] = n.start;
                stack[sp + 1] = n.start + 1;
                sp += 2;
            }
        }
    }

    /// Whether a shadow ray meets the model or the ground it is on; the surroundings let it pass.
    fn blocked(&self, o: Vec3, d: Vec3, tmax: f32) -> bool {
        if self.plates.as_ref().is_some_and(|p| p.hit(o, d, tmax).is_some()) {
            return true;
        }
        let mut met = false;
        self.walk(o, d, tmax, |(_, i, ..)| {
            met |= self.tris[i].mat < self.env_mat;
            if met { f32::MIN } else { tmax }
        });
        met
    }

    /// What is left of light on its way from `o` along `d` as far as `far`: nothing behind a solid face;
    /// each clear one tints it and reflects a little away.
    fn way(&self, o: Vec3, d: Vec3, far: f32) -> Vec3 {
        let mut left = Vec3::ONE;
        self.walk(o, d, far, |(_, i, u, v)| {
            let t = &self.tris[i];
            let m = &self.mats[t.mat as usize];
            if m.kind != Kind::Glass {
                left = Vec3::ZERO;
                return f32::MIN;
            }
            left *= m.albedo.powf(0.5) * (1.0 - schlick(0.05, t.normal(u, v).dot(d).abs()));
            far
        });
        left
    }
}

/// A small, fast random generator per pixel and pass.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn basis(n: Vec3) -> (Vec3, Vec3) {
    let a = if n.x.abs() > 0.9 { Vec3::Y } else { Vec3::X };
    let t = n.cross(a).normalize();
    (t, n.cross(t))
}

fn cosine_dir(n: Vec3, r: &mut Rng) -> Vec3 {
    let (u1, u2) = (r.next(), r.next());
    let (rad, phi) = (u1.sqrt(), u2 * std::f32::consts::TAU);
    let (t, b) = basis(n);
    (t * rad * phi.cos() + b * rad * phi.sin() + n * (1.0 - u1).max(0.0).sqrt()).normalize()
}

/// A direction in a cone around `d` (cos of the half angle `cmax`).
fn cone_dir(d: Vec3, cmax: f32, r: &mut Rng) -> Vec3 {
    let c = 1.0 - r.next() * (1.0 - cmax);
    let s = (1.0 - c * c).max(0.0).sqrt();
    let phi = r.next() * std::f32::consts::TAU;
    let (t, b) = basis(d);
    (t * s * phi.cos() + b * s * phi.sin() + d * c).normalize()
}

fn reflect(d: Vec3, n: Vec3) -> Vec3 {
    d - n * 2.0 * d.dot(n)
}

/// A rough mirror: the mirror direction nudged by `rough`, kept above the surface.
fn glossy(d: Vec3, n: Vec3, rough: f32, r: &mut Rng) -> Vec3 {
    let m = reflect(d, n);
    if rough <= 0.0 {
        return m;
    }
    let jitter = Vec3::new(r.next() - 0.5, r.next() - 0.5, r.next() - 0.5) * 2.0 * rough;
    let g = (m + jitter).normalize_or(m);
    if g.dot(n) > 0.0 { g } else { m }
}

fn schlick(f0: f32, cos: f32) -> f32 {
    f0 + (1.0 - f0) * (1.0 - cos.clamp(0.0, 1.0)).powi(5)
}

/// Up in LDraw is -Y.
const UP: Vec3 = Vec3::NEG_Y;

struct Light {
    dir: Vec3,
    cos_max: f32,
    radiance: Vec3,
}

/// The surroundings' light (without the lights, which are sampled on their own).
fn environment(l: Lighting, d: Vec3) -> Vec3 {
    let up = d.dot(UP);
    match l {
        Lighting::Studio => {
            let t = (up * 0.5 + 0.5).clamp(0.0, 1.0);
            Vec3::splat(0.22 + 0.33 * t * t)
        }
        Lighting::Daylight => {
            if up < 0.0 {
                Vec3::new(0.30, 0.29, 0.26)
            } else {
                // Deep blue overhead, paling to a hazy white-blue at the horizon.
                let h = (1.0 - up).powi(5);
                Vec3::new(0.12, 0.26, 0.72) * (1.0 - h) + Vec3::new(0.66, 0.76, 0.92) * h
            }
        }
        Lighting::Sunset => {
            if up < 0.0 {
                Vec3::new(0.20, 0.13, 0.09)
            } else {
                let h = (1.0 - up).powi(4);
                Vec3::new(0.09, 0.10, 0.23) * (1.0 - h) + Vec3::new(0.95, 0.40, 0.15) * h
            }
        }
        Lighting::Cloudy => {
            if up < 0.0 {
                Vec3::new(0.24, 0.24, 0.24)
            } else {
                Vec3::new(0.50, 0.56, 0.63) + Vec3::splat(0.16 * (1.0 - up).powi(3))
            }
        }
        Lighting::Night => {
            if up < 0.0 {
                Vec3::new(0.004, 0.005, 0.008)
            } else {
                let h = (1.0 - up).powi(3);
                Vec3::new(0.004, 0.008, 0.026) * (1.0 - h) + Vec3::new(0.022, 0.032, 0.06) * h
            }
        }
        Lighting::Dark => Vec3::splat(0.035) + Vec3::splat(0.05 * up.max(0.0)),
        Lighting::Black => Vec3::ZERO,
    }
}

/// A star in direction `d` (night sky): a few bright points in a fixed pattern. trace.wgsl has
/// the same.
fn star(d: Vec3) -> f32 {
    let q = (d * 300.0).floor();
    let mut h = (q.x as i32 as u32).wrapping_mul(73_856_093) ^ (q.y as i32 as u32).wrapping_mul(19_349_663) ^ (q.z as i32 as u32).wrapping_mul(83_492_791);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    let v = (h & 0xFFFF) as f32 / 65535.0;
    if v > 0.9985 { (v - 0.9985) / 0.0015 * 1.5 } else { 0.0 }
}

/// A number for a square of the clouds, and one that changes slowly from square to square.
fn hashed(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(73_856_093) ^ (y as u32).wrapping_mul(19_349_663);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65535.0
}

fn hashes(p: glam::Vec2) -> f32 {
    let (b, f) = (p.floor(), p - p.floor());
    let t = f * f * (glam::Vec2::splat(3.0) - 2.0 * f);
    let (x, y) = (b.x as i32, b.y as i32);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    mix(mix(hashed(x, y), hashed(x + 1, y), t.x), mix(hashed(x, y + 1), hashed(x + 1, y + 1), t.x), t.y)
}

/// The colour of the clouds in direction `d`, and how much they hide of the sky: squares as large as in Play's view
/// (render.rs), which has the same ones. trace.wgsl too.
fn clouds(l: Lighting, much: f32, d: Vec3) -> (Vec3, f32) {
    let up = d.dot(UP);
    if much <= 0.0 || up < 0.015 {
        return (Vec3::ZERO, 0.0);
    }
    let p = glam::Vec2::new(d.x, d.z) / (up + 0.12) * 3.5;
    let c = p.floor();
    if 0.7 * hashes(c * 0.21 + 7.0) + 0.3 * hashes(c * 0.53) <= 1.0 - much {
        return (Vec3::ZERO, 0.0);
    }
    let colour = match l {
        Lighting::Daylight => Vec3::new(1.15, 1.17, 1.20),
        Lighting::Sunset => Vec3::new(0.95, 0.30, 0.17),
        Lighting::Cloudy => Vec3::new(0.42, 0.46, 0.51),
        Lighting::Night => Vec3::new(0.012, 0.015, 0.03),
        _ => return (Vec3::ZERO, 0.0),
    };
    let t = ((up - 0.02) / 0.08).clamp(0.0, 1.0);
    (colour * (0.93 + 0.07 * hashed(c.x as i32, c.y as i32)), t * t * (3.0 - 2.0 * t) * 0.92)
}

/// The sun or moon seen in the sky: its disc and a soft glow round it.
fn sky_light(set: &Settings, lights: &[Light], d: Vec3) -> Vec3 {
    let glow = match set.lighting {
        Lighting::Daylight | Lighting::Sunset => 0.5,
        Lighting::Night => 0.08,
        _ => return Vec3::ZERO,
    };
    lights.iter().map(|l| {
        let c = d.dot(l.dir);
        let tint = l.radiance / l.radiance.max_element().max(1e-6);
        if c >= l.cos_max { l.radiance } else { tint * glow * c.max(0.0).powf(400.0) + tint * glow * 0.15 * c.max(0.0).powf(16.0) }
    }).sum()
}

fn lights(set: &Settings, view_dir: Vec3) -> Vec<Light> {
    // Key light from above, to the side of the camera (turned by light_turn about the vertical).
    let turn = glam::Quat::from_axis_angle(UP, set.light_turn.to_radians());
    let right = view_dir.cross(UP).normalize_or(Vec3::X);
    let key = turn * (UP * 1.3 - view_dir * 0.6 + right * 0.7).normalize();
    let k = set.light_strength.max(0.0);
    let high = |follows: Vec3| turn * set.sun.unwrap_or(follows).normalize();
    let mut ls = match set.lighting {
        Lighting::Studio => vec![Light { dir: key, cos_max: 12f32.to_radians().cos(), radiance: Vec3::splat(17.0) }],
        Lighting::Daylight => vec![Light { dir: high(UP * 1.6 + right * 0.9 - view_dir * 0.3), cos_max: 0.6f32.to_radians().cos(), radiance: Vec3::new(1.0, 0.93, 0.82) * 4200.0 }],
        // (low, and red from all the air it has come through)
        Lighting::Sunset => vec![Light { dir: high(UP * 0.4 + right * 0.9 + view_dir * 0.35), cos_max: 0.9f32.to_radians().cos(), radiance: Vec3::new(1.0, 0.52, 0.24) * 1700.0 }],
        // (only brighter where the sun is behind the clouds)
        Lighting::Cloudy => vec![Light { dir: high(UP * 1.6 + right * 0.9 - view_dir * 0.3), cos_max: 28f32.to_radians().cos(), radiance: Vec3::new(1.0, 0.98, 0.95) * 0.9 }],
        Lighting::Dark => vec![
            Light { dir: key, cos_max: 8f32.to_radians().cos(), radiance: Vec3::splat(11.0) },
            Light { dir: turn * (UP * 0.6 + view_dir * 1.0 - right * 0.5).normalize(), cos_max: 10f32.to_radians().cos(), radiance: Vec3::new(0.7, 0.8, 1.0) * 4.0 },
        ],
        // The moon: cool, soft, from the side and a little behind.
        Lighting::Night => vec![Light { dir: high(UP * 0.8 + right * 0.9 + view_dir * 0.25), cos_max: 1.2f32.to_radians().cos(), radiance: Vec3::new(0.62, 0.72, 1.0) * 650.0 }],
        Lighting::Black => Vec::new(),
    };
    for l in &mut ls {
        l.radiance *= k;
    }
    ls
}

fn solid_angle(cos_max: f32) -> f32 {
    std::f32::consts::TAU * (1.0 - cos_max)
}

/// How rough Play's plates are and how much they shine: plates that many feet and tyres have been on.
const PLATES: (f32, f32) = (0.42, 0.035);

struct Ctx<'a> {
    scene: &'a Scene,
    set: Settings,
    lights: Vec<Light>,
    floor_y: f32,
    /// `corner_reach`.
    reach: f32,
}

/// What a surface is at a hit: position, shading normal, material.
struct Surf {
    p: Vec3,
    n: Vec3,
    mat: Material,
    floor: bool,
    /// Its face's number (0 for the floor and the endless plate).
    tri: u32,
}

impl Ctx<'_> {
    fn intersect(&self, o: Vec3, d: Vec3) -> Option<Surf> {
        let floor_t = if self.set.floor && d.y.abs() > 1e-6 { Some((self.floor_y - o.y) / d.y).filter(|t| *t > 1e-3) } else { None };
        let mut tmax = floor_t.unwrap_or(f32::MAX);
        let ground = self.scene.ground.and_then(|g| g.hit(o, d, tmax).map(|h| (g.albedo, h)));
        if let Some((_, (t, _, _))) = ground {
            tmax = t;
        }
        // (the lowest plates lie as high as the floor, and are what is seen there)
        let plates = self.scene.plates.as_ref().and_then(|p| p.hit(o, d, tmax * 1.00001 + 0.01));
        if let Some(m) = &plates {
            tmax = m.t;
        }
        if let Some((t, i, u, v)) = self.scene.hit(o, d, tmax) {
            let tri = &self.scene.tris[i];
            let mut n = tri.normal(u, v);
            // LDraw triangles don't reliably face outwards: shade the side the ray sees.
            if n.dot(d) > 0.0 {
                n = -n;
            }
            return Some(Surf { p: o + d * t, n, mat: self.scene.mats[tri.mat as usize], floor: false, tri: i as u32 });
        }
        if let Some(m) = plates {
            return Some(Surf { p: o + d * m.t, n: m.n, mat: Material::surround(m.albedo.into(), PLATES.0, PLATES.1, [0.0; 3]), floor: false, tri: 0 });
        }
        if let Some((albedo, (t, n, shade))) = ground {
            return Some(Surf { p: o + d * t, n, mat: Material::surround((albedo * shade).into(), 0.5, 0.03, [0.0; 3]), floor: false, tri: 0 });
        }
        let t = floor_t?;
        let p = o + d * t;
        Some(Surf { p, n: UP, mat: Material { albedo: Vec3::splat(0.8), kind: Kind::Rubber, rough: 1.0, f0: 0.0, emit: Vec3::ZERO, cast: 0.0 }, floor: true, tri: 0 })
    }

    /// Light from the lit faces at a matte point: one ray to a random spot on one of them, the ones
    /// that give more light more often. Clear walls on its way let it through.
    // ponytail: near and far lights are picked alike; pick by distance too if big models with many lights look grainy.
    fn aimed(&self, p: Vec3, n: Vec3, r: &mut Rng) -> Vec3 {
        let lamps = &self.scene.lamps;
        let Some(&(_, total)) = lamps.last() else { return Vec3::ZERO };
        let x = r.next() * total;
        let face = lamps[lamps.partition_point(|l| l.1 <= x).min(lamps.len() - 1)].0;
        let t = &self.scene.tris[face as usize];
        let (a, b) = (r.next().sqrt(), r.next());
        let (u, v) = (a * (1.0 - b), a * b);
        let s = Surf { p: t.v[0] * (1.0 - a) + t.v[1] * u + t.v[2] * v, n: t.normal(u, v), mat: self.scene.mats[t.mat as usize], floor: false, tri: face };
        let d = (s.p - p).normalize_or_zero();
        let cos = d.dot(n);
        // Just short of the light's own face.
        let far = p.distance(s.p) * 0.9999 - 0.01;
        let under = self.set.floor && (p.y < self.floor_y) != (s.p.y < self.floor_y);
        if cos <= 0.0 || under || self.scene.ground.is_some_and(|g| g.hit(p, d, far).is_some()) || self.scene.plates.as_ref().is_some_and(|x| x.hit(p, d, far).is_some()) {
            return Vec3::ZERO;
        }
        self.scene.way(p, d, far) * s.mat.emit * (0.3 + 0.7 * s.n.dot(d).abs()) * self.cast_times(&s, p, d, cos)
    }

    /// How many times its `emit` a lit face counts for a ray that came to it from the matte point `p`
    /// along `d`, `cos` off that point's normal: aimed at it or by chance, the two share its light by
    /// how likely each is to come here. So neither a face nearby nor a tiny one far away gets grainy.
    fn cast_times(&self, s: &Surf, p: Vec3, d: Vec3, cos: f32) -> f32 {
        let Some(&(_, total)) = self.scene.lamps.last() else { return s.mat.cast };
        let facing = self.scene.tris[s.tri as usize].across().normalize_or_zero().dot(d).abs();
        let aimed = s.mat.cast * s.mat.emit.element_sum() * self.scene.near(s.tri) / total * p.distance_squared(s.p) / facing.max(1e-9);
        let chance = cos / std::f32::consts::PI;
        s.mat.cast * chance / (chance + aimed)
    }

    /// Light arriving straight from the lights at a diffuse point.
    fn direct(&self, p: Vec3, n: Vec3, r: &mut Rng) -> Vec3 {
        let mut sum = Vec3::ZERO;
        for l in &self.lights {
            let d = cone_dir(l.dir, l.cos_max, r);
            let c = d.dot(n);
            if c <= 0.0 || self.scene.blocked(p + n * 0.02, d, f32::MAX) {
                continue;
            }
            sum += l.radiance * solid_angle(l.cos_max) * c / std::f32::consts::PI;
        }
        sum
    }

    /// The share of the lights a point on the floor sees (for shadows on a transparent background).
    fn lit_share(&self, p: Vec3, r: &mut Rng) -> f32 {
        let (mut seen, mut all) = (0.0, 0.0);
        for l in &self.lights {
            let w = l.radiance.length() * solid_angle(l.cos_max);
            all += w;
            if !self.scene.blocked(p + UP * 0.02, cone_dir(l.dir, l.cos_max, r), f32::MAX) {
                seen += w;
            }
        }
        // The soft dome shades too: a few rays upward.
        let mut sky = 0.0;
        for _ in 0..2 {
            if !self.scene.blocked(p + UP * 0.02, cosine_dir(UP, r), f32::MAX) {
                sky += 0.5;
            }
        }
        if all > 0.0 { 0.7 * seen / all + 0.3 * sky } else { sky }
    }

    /// The surroundings, with their clouds. (The stars are only for the eye: what shines would have specks from them.)
    fn sky(&self, d: Vec3, eye: bool) -> Vec3 {
        let (c, much) = clouds(self.set.lighting, self.set.clouds, d);
        let stars = if eye && self.set.lighting == Lighting::Night && d.dot(UP) > 0.0 { star(d) } else { 0.0 };
        (environment(self.set.lighting, d) + Vec3::splat(stars)).lerp(c, much)
    }

    fn light_hit(&self, d: Vec3) -> Vec3 {
        self.lights.iter().filter(|l| d.dot(l.dir) >= l.cos_max).map(|l| l.radiance).sum()
    }

    /// Radiance along a camera ray, its alpha, and the first surface's colour and normal.
    fn trace(&self, o: Vec3, d: Vec3, r: &mut Rng) -> (Vec3, f32, Vec3, Vec3) {
        let first = self.intersect(o, d);
        let Some(s0) = first else {
            let bg = match self.set.background {
                Background::Environment => ((self.sky(d, true) * if self.set.lighting == Lighting::Studio { 2.2 } else { 1.0 } + sky_light(&self.set, &self.lights, d)).min(Vec3::splat(1.2)), 1.0),
                Background::Colour(c) => (Vec3::new(srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2])), 1.0),
                Background::Transparent => (Vec3::ZERO, 0.0),
            };
            return (bg.0, bg.1, bg.0, Vec3::ZERO);
        };
        if s0.floor && self.set.background != Background::Environment {
            // The floor shows only as a shadow on a coloured or see-through background.
            let shade = self.lit_share(s0.p, r);
            return match self.set.background {
                Background::Transparent => (Vec3::ZERO, (1.0 - shade).clamp(0.0, 1.0) * 0.75, Vec3::ZERO, UP),
                Background::Colour(c) => {
                    let bg = Vec3::new(srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]));
                    (bg * (0.35 + 0.65 * shade), 1.0, bg, UP)
                }
                Background::Environment => unreachable!(),
            };
        }
        let (albedo, normal) = (s0.mat.albedo, s0.n);
        let mut radiance = Vec3::ZERO;
        let mut through = Vec3::ONE;
        let mut d = d;
        let mut o;
        let mut hit = Some(s0);
        let mut specular = true;
        // Where the ray comes from when that is a matte surface, straight or through clear walls, and
        // the cosine it left at.
        let mut matte = None;
        // Ambient occlusion: how far the ray gets that leaves the first matte surface tells how much stands round it. That
        // darkens all the light from there; this is what there was before.
        let mut corner = None;
        let mut corners = self.set.corners.clamp(0.0, 1.0);
        for bounce in 0..self.set.bounces.max(1) {
            let Some(s) = hit.take() else {
                radiance += through * if specular { self.sky(d, false) } else { environment(self.set.lighting, d) };
                if specular {
                    radiance += through * self.light_hit(d);
                }
                break;
            };
            let m = s.mat;
            let cos_i = (-d).dot(s.n).max(0.0);
            // A glowing surface: its light, a little brighter face-on so its shape still shows,
            // on top of its own plastic shading and reflections.
            if m.emit != Vec3::ZERO {
                let times = match matte {
                    Some((from, cos)) if m.cast > 0.0 => self.cast_times(&s, from, d, cos),
                    _ => 1.0,
                };
                radiance += through * m.emit * (0.3 + 0.7 * cos_i) * times;
            }
            match m.kind {
                Kind::Metal => {
                    through *= m.albedo + (Vec3::ONE - m.albedo) * (1.0 - cos_i).powi(5);
                    d = glossy(d, s.n, m.rough, r);
                    o = s.p + s.n * 0.02;
                    specular = m.rough < 0.1;
                    matte = None;
                }
                Kind::Glass => {
                    // A thin wall: reflects by Fresnel, otherwise the light passes straight on,
                    // tinted by the colour (each wall it crosses tints it again).
                    let f = schlick(0.05, cos_i);
                    if r.next() < f {
                        d = glossy(d, s.n, m.rough * 0.5, r);
                        o = s.p + s.n * 0.02;
                        matte = None;
                    } else {
                        if m.rough > 0.0 {
                            d = (d + Vec3::new(r.next() - 0.5, r.next() - 0.5, r.next() - 0.5) * m.rough).normalize_or(d);
                        }
                        o = s.p - s.n * 0.02;
                        through *= m.albedo.powf(0.5);
                    }
                    specular = true;
                }
                Kind::Plastic | Kind::Rubber => {
                    // Rubber is rough and matte: no shine, even at a grazing angle.
                    let f = if m.kind == Kind::Rubber { 0.0 } else { schlick(m.f0, cos_i) };
                    if r.next() < f {
                        d = glossy(d, s.n, m.rough, r);
                        o = s.p + s.n * 0.02;
                        specular = m.rough < 0.1;
                        matte = None;
                    } else {
                        if corners > 0.0 {
                            corner = Some((radiance, std::mem::take(&mut corners)));
                        }
                        through *= m.albedo;
                        o = s.p + s.n * 0.02;
                        radiance += through * self.direct(o, s.n, r);
                        // Before the aimed ray: a pixel's first random numbers are spread evenly over its
                        // passes, and this makes the most of them.
                        d = cosine_dir(s.n, r);
                        radiance += through * self.aimed(o, s.n, r);
                        specular = false;
                        matte = Some((o, d.dot(s.n)));
                    }
                }
            }
            if bounce > 2 {
                let q = through.max_element().clamp(0.05, 0.95);
                if r.next() > q {
                    break;
                }
                through /= q;
            }
            hit = self.intersect(o, d);
            if let (Some((before, much)), Some(s)) = (corner.take(), &hit) {
                let near = 1.0 - (s.p.distance(o) / self.reach).powi(2);
                // (light comes through a clear part)
                if near > 0.0 && s.mat.emit == Vec3::ZERO && s.mat.kind != Kind::Glass {
                    let left = 1.0 - much * near;
                    radiance = before + (radiance - before) * left;
                    through *= left;
                }
            }
        }
        (radiance, 1.0, albedo, normal)
    }
}

/// Where a render is: passes done, the latest picture, and whether it is finished.
#[derive(Default)]
pub struct Progress {
    pub passes: u32,
    pub total: u32,
    pub image: Option<image::RgbaImage>,
    pub done: bool,
    pub seconds: f32,
    /// What renders it: the graphics card's name, or the CPU.
    pub device: String,
    /// What the counts count ("" samples; "frames" for an animation).
    pub unit: &'static str,
}

/// Filmic tone curve (ACES fit) to sRGB.
fn to_srgb(x: f32) -> u8 {
    let a = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
    let a = a.clamp(0.0, 1.0);
    let s = if a <= 0.0031308 { a * 12.92 } else { 1.055 * a.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}

/// Renders `insts` as `cam` sees them. `report` gets a picture after some passes (return false
/// to stop early); `cancel` stops it too. Returns the finished picture.
#[cfg(test)]
pub fn render(lib: &mut Library, insts: &[Instance], cam: &Camera, set: Settings, cancel: &AtomicBool, report: impl FnMut(&Progress) -> bool) -> image::RgbaImage {
    let scene = scene(lib, insts);
    render_scene(&scene, cam, set, cancel, report)
}

pub fn render_scene(scene: &Scene, cam: &Camera, set: Settings, cancel: &AtomicBool, mut report: impl FnMut(&Progress) -> bool) -> image::RgbaImage {
    if set.gpu {
        let t0 = std::time::Instant::now();
        let mut device = String::new();
        let mut fwd = |p: &Progress| {
            let mut p2 = Progress { passes: p.passes, total: p.total, image: p.image.clone(), done: p.done, seconds: p.seconds, device: device.clone(), unit: "" };
            if p2.device.is_empty() {
                p2.device = "graphics card".into();
            }
            report(&p2)
        };
        match gpu::render(scene, cam, set, cancel, &mut fwd) {
            Ok((img, name)) => {
                device = name;
                let _ = &device;
                let done = Progress { passes: set.samples, total: set.samples, image: Some(img.clone()), done: true, seconds: t0.elapsed().as_secs_f32(), device: format!("graphics card ({device})"), unit: "" };
                report(&done);
                return img;
            }
            Err(e) => eprintln!("photoreal: graphics card not used ({e}); rendering on the CPU"),
        }
    }
    let started = std::time::Instant::now();
    let (w, h) = (set.width.clamp(16, 8192), set.height.clamp(16, 8192));
    let aspect = w as f32 / h as f32;
    let view_dir = -cam.dir();
    let floor_y = set.floor_at.unwrap_or(if scene.tris.is_empty() { 0.0 } else { scene.hi.y });
    let ctx = Ctx { scene, set, lights: lights(&set, view_dir), floor_y, reach: corner_reach(cam) };
    let n = (w * h) as usize;
    let mut acc = vec![[0f32; 4]; n];
    let mut albedo = vec![Vec3::ZERO; n];
    let mut normal = vec![Vec3::ZERO; n];
    let threads = std::thread::available_parallelism().map(|t| t.get()).unwrap_or(4).max(1);
    let passes = set.samples.max(1);
    let focus = set.focus.unwrap_or(cam.dist).max(1.0);
    let lens = set.aperture.clamp(0.0, 1.0) * cam.dist * 0.012;
    let mut prog = Progress { total: passes, device: format!("CPU ({threads} threads)"), ..Default::default() };
    let mut last_report = std::time::Instant::now();
    for pass in 0..passes {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let rows_per = (h as usize).div_ceil(threads * 4).max(1);
        let chunks: Vec<(usize, &mut [[f32; 4]], &mut [Vec3], &mut [Vec3])> = acc
            .chunks_mut(rows_per * w as usize)
            .zip(albedo.chunks_mut(rows_per * w as usize))
            .zip(normal.chunks_mut(rows_per * w as usize))
            .enumerate()
            .map(|(k, ((a, b), c))| (k * rows_per, a, b, c))
            .collect();
        let work = Mutex::new(chunks);
        std::thread::scope(|sc| {
            for _ in 0..threads {
                sc.spawn(|| loop {
                    let job = work.lock().unwrap().pop();
                    let Some((row0, a, al, nm)) = job else { break };
                    for (k, px) in a.iter_mut().enumerate() {
                        let idx = row0 * w as usize + k;
                        let (x, y) = ((idx % w as usize) as f32, (idx / w as usize) as f32);
                        let mut r = Rng((idx as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (pass as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03));
                        r.next();
                        let ndc = Vec2::new((x + r.next()) / w as f32 * 2.0 - 1.0, 1.0 - (y + r.next()) / h as f32 * 2.0);
                        let (mut o, mut d) = cam.ray(ndc, aspect);
                        if lens > 0.0 && !cam.ortho {
                            // Depth of field: a point on the lens, aimed at the focus plane.
                            let fp = o + d * (focus / d.dot(view_dir).max(1e-3));
                            let (t, b) = basis(view_dir);
                            let (ra, an) = (r.next().sqrt() * lens, r.next() * std::f32::consts::TAU);
                            o += t * ra * an.cos() + b * ra * an.sin();
                            d = (fp - o).normalize();
                        }
                        let (c, alpha, alb, nrm) = ctx.trace(o, d, &mut r);
                        let c = if c.is_finite() { c.min(Vec3::splat(40.0)) } else { Vec3::ZERO };
                        px[0] += c.x;
                        px[1] += c.y;
                        px[2] += c.z;
                        px[3] += alpha;
                        if pass == 0 {
                            al[k] = alb;
                            nm[k] = nrm;
                        }
                    }
                });
            }
        });
        prog.passes = pass + 1;
        prog.seconds = started.elapsed().as_secs_f32();
        if last_report.elapsed().as_millis() > if set.preview { 90 } else { 400 } || pass == 0 {
            prog.image = Some(finish(&acc, pass + 1, w, h, set.exposure, if set.preview && set.denoise { Some((&albedo, &normal)) } else { None }));
            if !report(&prog) {
                break;
            }
            last_report = std::time::Instant::now();
        }
    }
    let done = prog.passes.max(1);
    let img = finish(&acc, done, w, h, set.exposure, if set.denoise { Some((&albedo, &normal)) } else { None });
    prog.image = Some(img.clone());
    prog.done = true;
    prog.seconds = started.elapsed().as_secs_f32();
    report(&prog);
    img
}

/// The averaged passes as a picture, optionally denoised (an edge-aware blur guided by each
/// pixel's first surface colour and normal, so edges and colours stay sharp).
fn finish(acc: &[[f32; 4]], passes: u32, w: u32, h: u32, exposure: f32, guide: Option<(&[Vec3], &[Vec3])>) -> image::RgbaImage {
    let k = 1.0 / passes as f32;
    let mut col: Vec<[f32; 4]> = acc.iter().map(|p| [p[0] * k, p[1] * k, p[2] * k, p[3] * k]).collect();
    if let Some((alb, nrm)) = guide {
        let src = col.clone();
        let (wi, hi) = (w as i32, h as i32);
        let strength = (1.0 / (passes as f32).sqrt()).clamp(0.02, 1.0);
        let radius = if passes < 32 { 3 } else { 2 };
        for y in 0..hi {
            for x in 0..wi {
                let i = (y * wi + x) as usize;
                let (a0, n0, c0) = (alb[i], nrm[i], Vec3::new(src[i][0], src[i][1], src[i][2]));
                let mut sum = [0f32; 4];
                let mut wsum = 0.0;
                for dy in -radius..=radius {
                    for dx in -radius..=radius {
                        let (xx, yy) = (x + dx, y + dy);
                        if xx < 0 || yy < 0 || xx >= wi || yy >= hi {
                            continue;
                        }
                        let j = (yy * wi + xx) as usize;
                        let ws = (-((dx * dx + dy * dy) as f32) / 4.5).exp();
                        let wn = nrm[j].dot(n0).max(0.0).powi(16);
                        let wa = (-(alb[j] - a0).length_squared() * 80.0).exp();
                        let cj = Vec3::new(src[j][0], src[j][1], src[j][2]);
                        let wc = (-(cj - c0).length_squared() / (strength * (c0.length_squared() + 0.05))).exp();
                        let wt = ws * wn * wa * wc;
                        for c in 0..4 {
                            sum[c] += src[j][c] * wt;
                        }
                        wsum += wt;
                    }
                }
                if wsum > 0.0 {
                    col[i] = sum.map(|s| s / wsum);
                }
            }
        }
    }
    let mut img = image::RgbaImage::new(w, h);
    for (i, p) in img.pixels_mut().enumerate() {
        let c = col[i];
        let a = c[3].clamp(0.0, 1.0);
        p.0 = [to_srgb(c[0] * exposure), to_srgb(c[1] * exposure), to_srgb(c[2] * exposure), (a * 255.0 + 0.5) as u8];
    }
    img
}

/// A render running on its own thread (the window shows its progress).
pub struct Job {
    pub progress: Arc<Mutex<Progress>>,
    pub cancel: Arc<AtomicBool>,
    pub settings: Settings,
}

impl Job {
    pub fn start(scene: Arc<Scene>, cam: Camera, set: Settings, ctx: eframe::egui::Context) -> Job {
        let progress = Arc::new(Mutex::new(Progress { total: set.samples, ..Default::default() }));
        let cancel = Arc::new(AtomicBool::new(false));
        let (p, c) = (progress.clone(), cancel.clone());
        std::thread::spawn(move || {
            render_scene(&scene, &cam, set, &c, |pr| {
                let mut g = p.lock().unwrap();
                g.passes = pr.passes;
                g.total = pr.total;
                g.seconds = pr.seconds;
                g.done = pr.done;
                g.device = pr.device.clone();
                if let Some(i) = &pr.image {
                    g.image = Some(i.clone());
                }
                ctx.request_repaint();
                !c.load(Ordering::Relaxed)
            });
            p.lock().unwrap().done = true;
            ctx.request_repaint();
        });
        Job { progress, cancel, settings: set }
    }
}

/// Settings from a tool call's arguments (MCP render_view with photoreal).
pub fn settings_from(a: &serde_json::Value, w: u32, h: u32) -> Settings {
    let s = |k: &str| a.get(k).and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
    let samples = a.get("samples").and_then(|v| v.as_u64()).map(|v| v as u32).or_else(|| QUALITY.iter().find(|q| q.0.eq_ignore_ascii_case(&s("quality"))).map(|q| q.1)).unwrap_or(64);
    let lighting = match s("lighting").as_str() {
        "daylight" | "outdoor" | "sun" => Lighting::Daylight,
        "dark" => Lighting::Dark,
        "night" | "moon" => Lighting::Night,
        "sunset" => Lighting::Sunset,
        "cloudy" | "clouds" => Lighting::Cloudy,
        "black" | "absolute dark" | "absolute_dark" => Lighting::Black,
        _ => Lighting::Studio,
    };
    let background = match s("background").as_str() {
        "transparent" | "none" => Background::Transparent,
        "" | "environment" => Background::Environment,
        hex => {
            let h = hex.trim_start_matches('#');
            let c = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("ff"), 16).unwrap_or(255);
            Background::Colour([c(0), c(2), c(4)])
        }
    };
    Settings {
        width: w,
        height: h,
        samples: samples.clamp(1, 4096),
        lighting,
        background,
        floor: a.get("floor").and_then(|v| v.as_bool()).unwrap_or(true),
        aperture: a.get("depth_of_field").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
        denoise: a.get("denoise").and_then(|v| v.as_bool()).unwrap_or(true),
        exposure: a.get("exposure").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
        corners: a.get("ambient_occlusion").and_then(|v| v.as_f64()).map_or(CORNERS, |v| v.clamp(0.0, 1.0) as f32),
        gpu: a.get("gpu").and_then(|v| v.as_bool()).unwrap_or(true),
        gpu_index: a.get("gpu_index").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
        settle: a.get("fall_to_ground").and_then(|v| v.as_bool()).unwrap_or(false),
        cables_fall: a.get("cables_fall").and_then(|v| v.as_bool()).unwrap_or(false),
        ..Default::default()
    }
}

impl crate::editor::Editor {
    /// A photo-real picture of what the camera sees (hidden parts and later steps left out).
    pub fn photoreal(&mut self, set: Settings) -> (image::RgbaImage, String) {
        self.photoreal_in(set, &env::Surround::None)
    }

    /// These parts as the picture has them: where the model falls to, and its cables.
    pub fn fallen(&mut self, mut parts: Vec<Instance>, set: &Settings) -> Vec<Instance> {
        if set.settle {
            let ms = settle_each(&mut self.lib, &parts);
            parts.iter_mut().zip(ms).for_each(|(p, m)| p.m = m * p.m);
        }
        if set.cables_fall {
            self.let_cables_fall(&mut parts);
        }
        parts
    }

    /// `photoreal` inside surroundings (the showroom, or an OBJ file).
    pub fn photoreal_in(&mut self, set: Settings, surround: &env::Surround) -> (image::RgbaImage, String) {
        let insts = self.visible_instances();
        let insts = self.fallen(insts, &set);
        let cam = self.cam;
        let sf = |lo: Vec3, hi: Vec3| surround.build(lo, hi);
        let set = if *surround == env::Surround::None { set } else { Settings { floor: false, background: Background::Environment, ..set } };
        let sc = scene_with(&mut self.lib, &insts, &sf);
        let mut device = String::new();
        let img = render_scene(&sc, &cam, set, &AtomicBool::new(false), |p| {
            device = p.device.clone();
            true
        });
        (img, device)
    }
}

// ---------------------------------------------------------------- falling to the ground

/// Where a model comes to rest if it is let go above a floor: a transform that drops it onto
/// the floor (its lowest point stays at the floor's height) and tips it, over and over, about
/// the edge its centre of mass hangs past, until the centre is above what it stands on. Parts
/// count by their box: the centre of mass is their box centres weighted by box volume, the
/// points it can stand on are the box corners. LDraw axes: y points down.
pub fn settle(lib: &mut Library, insts: &[Instance]) -> glam::Mat4 {
    let mut pts: Vec<Vec3> = Vec::new();
    let (mut com, mut mass) = (Vec3::ZERO, 0.0f32);
    for i in insts {
        let b = lib.part(&i.name).body().transformed(&i.m);
        let v = (b.max - b.min).max(Vec3::splat(1.0));
        let w = v.x * v.y * v.z;
        com += b.center() * w;
        mass += w;
        pts.extend(b.corners());
    }
    if pts.is_empty() || mass <= 0.0 {
        return glam::Mat4::IDENTITY;
    }
    let com = com / mass;
    let floor = pts.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    let mut m = glam::Mat4::IDENTITY;
    let tf = |m: &glam::Mat4, p: Vec3| m.transform_point3(p);
    for _ in 0..12 {
        // Drop: the lowest point onto the floor.
        let low = pts.iter().map(|p| tf(&m, *p).y).fold(f32::MIN, f32::max);
        m = glam::Mat4::from_translation(Vec3::new(0.0, floor - low, 0.0)) * m;
        let c = tf(&m, com);
        let touch: Vec<Vec3> = pts.iter().map(|p| tf(&m, *p)).filter(|p| (p.y - floor).abs() < 0.5).collect();
        // The support polygon (convex hull of the touching points, seen from above).
        let hull = hull_xz(&touch);
        let inside = hull.len() >= 3 && (0..hull.len()).all(|k| {
            let (a, b) = (hull[k], hull[(k + 1) % hull.len()]);
            (b.x - a.x) * (c.z - a.z) - (b.z - a.z) * (c.x - a.x) >= -0.01
        });
        if inside {
            break;
        }
        // The pivot: the hull edge (or point) nearest the centre of mass, from above.
        let (pivot, axis) = if hull.len() == 1 {
            let out = Vec3::new(c.x - hull[0].x, 0.0, c.z - hull[0].z);
            (hull[0], Vec3::Y.cross(out).normalize_or(Vec3::X))
        } else {
            let mut best = (f32::MAX, hull[0], Vec3::X);
            for k in 0..hull.len() {
                let (a, b) = (hull[k], hull[(k + 1) % hull.len()]);
                let e = Vec3::new(b.x - a.x, 0.0, b.z - a.z);
                let t = ((Vec3::new(c.x - a.x, 0.0, c.z - a.z)).dot(e) / e.length_squared().max(1e-6)).clamp(0.0, 1.0);
                let q = a + e * t;
                let d = Vec3::new(c.x - q.x, 0.0, c.z - q.z).length();
                let outside = e.x * (c.z - a.z) - e.z * (c.x - a.x) < 0.0 || hull.len() == 2;
                if outside && d < best.0 {
                    best = (d, q, e.normalize_or(Vec3::X));
                }
            }
            (best.1, best.2)
        };
        // Turn about it the way that lowers the centre of mass, until another point lands.
        let rot = |ang: f32| glam::Mat4::from_translation(pivot) * glam::Mat4::from_axis_angle(axis, ang) * glam::Mat4::from_translation(-pivot);
        let dir = if tf(&rot(0.01), c).y > c.y { 1.0 } else { -1.0 };
        let lands = |ang: f32| pts.iter().any(|p| {
            let q = tf(&(rot(dir * ang) * m), *p);
            q.y > floor + 0.5
        });
        let (mut lo, mut hi) = (0.0f32, std::f32::consts::PI);
        let mut step = 0.0;
        while step < std::f32::consts::PI {
            step += 0.01;
            if lands(step) {
                hi = step;
                break;
            }
            lo = step;
        }
        for _ in 0..30 {
            let mid = (lo + hi) / 2.0;
            if lands(mid) { hi = mid } else { lo = mid }
        }
        m = rot(dir * lo) * m;
    }
    m
}

/// `settle` for every connected group of parts on its own (loose pieces fall by themselves),
/// all onto the same floor: the lowest point of the whole model. One transform per part.
pub fn settle_each(lib: &mut Library, insts: &[Instance]) -> Vec<glam::Mat4> {
    let (roots, _) = crate::ldraw::connectivity(lib, insts);
    let floor = insts.iter().flat_map(|i| lib.part(&i.name).body().transformed(&i.m).corners()).map(|p| p.y).fold(f32::MIN, f32::max);
    let mut out = vec![glam::Mat4::IDENTITY; insts.len()];
    let mut done: std::collections::HashSet<usize> = Default::default();
    for &r in &roots {
        if !done.insert(r) {
            continue;
        }
        let ids: Vec<usize> = (0..insts.len()).filter(|k| roots[*k] == r).collect();
        let group: Vec<Instance> = ids.iter().map(|k| insts[*k].clone()).collect();
        let m = settle(lib, &group);
        // `settle` lands the group on its own lowest point: lower it the rest of the way.
        let low = group.iter().flat_map(|i| lib.part(&i.name).body().transformed(&(m * i.m)).corners()).map(|p| p.y).fold(f32::MIN, f32::max);
        let m = glam::Mat4::from_translation(Vec3::new(0.0, floor - low, 0.0)) * m;
        for k in ids {
            out[k] = m;
        }
    }
    out
}

/// The convex hull of points seen from above (x, z), anticlockwise.
pub fn hull_xz(points: &[Vec3]) -> Vec<Vec3> {
    let mut p: Vec<Vec3> = points.to_vec();
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.z.total_cmp(&b.z)));
    p.dedup_by(|a, b| (a.x - b.x).abs() < 0.01 && (a.z - b.z).abs() < 0.01);
    if p.len() < 3 {
        return p;
    }
    let cross = |o: Vec3, a: Vec3, b: Vec3| (a.x - o.x) * (b.z - o.z) - (a.z - o.z) * (b.x - o.x);
    let mut h: Vec<Vec3> = Vec::new();
    for pass in 0..2 {
        let start = h.len();
        let it: Vec<Vec3> = if pass == 0 { p.clone() } else { p.iter().rev().copied().collect() };
        for q in it {
            while h.len() >= start + 2 && cross(h[h.len() - 2], h[h.len() - 1], q) <= 0.0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
    }
    h
}

// ---------------------------------------------------------------- the window

/// Image sizes offered (0 = the view's size).
pub const SIZES: [(&str, u32, u32); 5] = [("View size", 0, 0), ("1280 x 720", 1280, 720), ("1920 x 1080", 1920, 1080), ("2560 x 1440", 2560, 1440), ("3840 x 2160 (4K)", 3840, 2160)];

/// File > Render Image's Photo Realistic side: the chosen settings and the render going on.
#[derive(Default)]
pub struct PhotoUi {
    pub set: Settings,
    pub size: usize,
    pub job: Option<Job>,
    pub tex: Option<(u32, eframe::egui::TextureHandle)>,
    pub open: bool,
    pub custom_bg: [u8; 3],
    /// Animation: turntable or build steps, frames (turntable), frames a second, photo-real.
    pub anim_kind: Option<anim::AnimKind>,
    pub anim_frames: u32,
    pub anim_fps: u32,
    pub anim_quick: bool,
    /// Animation frame width (the shape follows the picture's) and samples per frame; 0 = the defaults (480, 16).
    pub anim_width: u32,
    pub anim_samples: u32,
    /// The render window (window.rs), and as it is in the other workspace: Build and Play each keep their own.
    pub ui: window::RenderUi,
    pub other: window::RenderUi,
}

impl crate::App {
    /// The Render tool's strip: opens the render window.
    pub fn photo_controls(&mut self, ui: &mut eframe::egui::Ui) {
        if ui.button(eframe::egui::RichText::new(crate::i18n::t("Render Image…")).strong()).on_hover_text("Photo-real render with a live preview and every setting").clicked() {
            self.open_render_window();
        }
    }

    pub fn start_photo(&mut self, ctx: &eframe::egui::Context) {
        let (sw, sh) = (SIZES[self.photo.size].1, SIZES[self.photo.size].2);
        let (w, h) = if sw == 0 { ((self.view_rect.width().max(64.0)) as u32, (self.view_rect.height().max(64.0)) as u32) } else { (sw, sh) };
        let mut set = self.photo.set;
        set.width = w;
        set.height = h;
        let insts = self.visible_instances();
        let sc = scene(&mut self.ed.lib, &insts);
        let cam = self.cam;
        self.photo.job = Some(Job::start(Arc::new(sc), cam, set, ctx.clone()));
        self.photo.tex = None;
        self.photo.open = true;
        self.status = format!("Rendering {w} x {h}, {} samples...", set.samples);
    }

    pub fn start_animation(&mut self, ctx: &eframe::egui::Context, path: std::path::PathBuf) {
        let (sw, sh) = (SIZES[self.photo.size].1, SIZES[self.photo.size].2);
        let (w, h) = if sw == 0 { ((self.view_rect.width().max(64.0)) as u32, (self.view_rect.height().max(64.0)) as u32) } else { (sw, sh) };
        let set = Settings { width: w, height: h, ..self.photo.set };
        let kind = self.photo.anim_kind.unwrap_or(anim::AnimKind::Turntable);
        let (count, fps) = (self.photo.anim_frames, self.photo.anim_fps);
        if self.photo.anim_quick {
            self.status = match self.ed.render_animation(kind, count, fps, false, set, &path, |_, _| true) {
                Ok((n, dir)) => format!("Saved {n} frames as {} and in {}", path.display(), dir.display()),
                Err(e) => format!("Animation failed: {e}"),
            };
            return;
        }
        let frames = self.ed.animation_frames(kind, count);
        let all: Vec<crate::ldraw::Instance> = frames.last().map(|f| f.insts.clone()).unwrap_or_default();
        let floor = scene(&mut self.ed.lib, &all).hi.y;
        // Turntable frames share one scene's parts; each is built once here (they need the library).
        let scenes: Vec<(Arc<Scene>, Camera)> = frames.into_iter().map(|f| (Arc::new(scene(&mut self.ed.lib, &f.insts)), f.cam)).collect();
        let n = scenes.len();
        let job = anim::start(scenes, Settings { floor_at: Some(floor), ..set }, fps, path, ctx.clone());
        job.progress.lock().unwrap().unit = "frames";
        self.photo.job = Some(job);
        self.photo.tex = None;
        self.photo.open = true;
        self.status = format!("Rendering a {n}-frame animation...");
    }

    /// The render window: the picture as it improves, passes and time, Stop and Save.
    pub fn photo_window(&mut self, ctx: &eframe::egui::Context) {
        use eframe::egui;
        if !self.photo.open {
            return;
        }
        let Some(job) = &self.photo.job else { return };
        let cancel = job.cancel.clone();
        let (passes, total, secs, done, img, device, unit) = {
            let g = job.progress.lock().unwrap();
            (g.passes, g.total, g.seconds, g.done, g.image.clone(), g.device.clone(), if g.unit.is_empty() { "samples" } else { g.unit })
        };
        let stamp = passes * 2 + done as u32;
        if let Some(img) = img.as_ref().filter(|_| self.photo.tex.as_ref().is_none_or(|t| t.0 != stamp)) {
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            self.photo.tex = Some((stamp, ctx.load_texture("photo", ci, egui::TextureOptions::LINEAR)));
        }
        let mut open = true;
        let mut stop = false;
        let mut save = false;
        egui::Window::new("Photo Realistic Render").open(&mut open).default_size([820.0, 560.0]).resizable(true).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if done {
                    ui.label(format!("Done: {passes} {unit} in {secs:.1} s"));
                } else {
                    ui.add(egui::ProgressBar::new(passes as f32 / total.max(1) as f32).desired_width(220.0).text(format!("{passes} / {total} {unit}, {secs:.0} s")));
                    stop = ui.button(crate::i18n::t("Stop")).on_hover_text("Keep the picture as it is now").clicked();
                }
                save = ui.add_enabled(img.is_some(), egui::Button::new(crate::i18n::t("Save PNG…"))).clicked();
                if !device.is_empty() {
                    ui.weak(format!("on the {device}"));
                }
            });
            if let Some((_, t)) = &self.photo.tex {
                let avail = ui.available_size();
                let s = t.size_vec2();
                let k = (avail.x / s.x).min(avail.y / s.y).min(1.0);
                // A checkerboard shows where the picture is see-through.
                let (r, _) = ui.allocate_exact_size(s * k, egui::Sense::hover());
                let cell = 10.0;
                for iy in 0..(r.height() / cell).ceil() as i32 {
                    for ix in 0..(r.width() / cell).ceil() as i32 {
                        let c = if (ix + iy) % 2 == 0 { egui::Color32::from_gray(200) } else { egui::Color32::from_gray(235) };
                        let cr = egui::Rect::from_min_size(r.min + egui::vec2(ix as f32 * cell, iy as f32 * cell), egui::vec2(cell, cell)).intersect(r);
                        ui.painter().rect_filled(cr, 0.0, c);
                    }
                }
                ui.painter().image(t.id(), r, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            }
        });
        if stop {
            cancel.store(true, Ordering::Relaxed);
        }
        if save {
            let ext = [".png", ".jpg", ".bmp"][self.photo.ui.format.min(2)].trim_start_matches('.');
            if let (Some(img), Some(p)) = (img, rfd::FileDialog::new().set_file_name(format!("{} render.{ext}", self.title)).add_filter(ext.to_uppercase(), &[ext]).save_file()) {
                // JPEG and BMP have no see-through: those parts go white.
                let saved = if ext == "png" {
                    img.save(&p)
                } else {
                    let mut rgb = image::RgbImage::new(img.width(), img.height());
                    for (x, y, px) in img.enumerate_pixels() {
                        let a = px[3] as f32 / 255.0;
                        let mix = |c: u8| (c as f32 * a + 255.0 * (1.0 - a)) as u8;
                        rgb.put_pixel(x, y, image::Rgb([mix(px[0]), mix(px[1]), mix(px[2])]));
                    }
                    rgb.save(&p)
                };
                self.status = match saved {
                    Ok(()) => format!("Saved {} x {} render to {}", img.width(), img.height(), p.display()),
                    Err(e) => format!("Could not save: {e}"),
                };
            }
        }
        if !open {
            cancel.store(true, Ordering::Relaxed);
            self.photo.open = false;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn materials_by_finish() {
        assert_eq!(material("Red", [180, 0, 0, 255]).kind, Kind::Plastic);
        assert_eq!(material("Trans-Clear", [252, 252, 252, 128]).kind, Kind::Glass);
        assert_eq!(material("Chrome Silver", [224, 224, 224, 255]).kind, Kind::Metal);
        assert_eq!(material("Rubber Black", [33, 33, 33, 255]).kind, Kind::Rubber);
        assert_eq!(material("Pearl Gold", [170, 127, 46, 255]).kind, Kind::Plastic);
        assert_eq!(material("Rubber Black", [33, 33, 33, 255]).f0, 0.0);
    }

    /// A long beam on one small brick at its end, held in the air: let go, it lands on the
    /// floor and tips over the brick's edge until it rests, its centre of mass over its feet.
    #[test]
    fn a_top_heavy_model_falls_over_and_rests() {
        let mut lib = Library::new(None);
        let brick = Instance { line: 0, step: 0, m: glam::Mat4::from_translation(Vec3::new(0.0, -100.0, 0.0)), color: 4, name: "3005.dat".into(), glow: None, glue: None };
        let plate = Instance { line: 1, step: 0, m: glam::Mat4::from_translation(Vec3::new(150.0, -124.0, 0.0)), color: 1, name: "3001.dat".into(), glow: None, glue: None };
        let wide = Instance { line: 2, step: 0, m: glam::Mat4::from_translation(Vec3::new(300.0, -148.0, 0.0)), color: 1, name: "3001.dat".into(), glow: None, glue: None };
        let insts = [brick, plate, wide];
        let m = settle(&mut lib, &insts);
        let corners: Vec<Vec3> = insts.iter().flat_map(|i| lib.part(&i.name).body().transformed(&(m * i.m)).corners()).collect();
        let low = corners.iter().map(|p| p.y).fold(f32::MIN, f32::max);
        let before = insts.iter().flat_map(|i| lib.part(&i.name).body().transformed(&i.m).corners()).map(|p| p.y).fold(f32::MIN, f32::max);
        assert!((low - before).abs() < 0.6, "it lands on the floor ({low} vs {before})");
        assert!(m.transform_vector3(Vec3::Y).y < 0.999, "it tipped over");
        // Resting: more than one point touches the floor.
        assert!(corners.iter().filter(|p| (p.y - low).abs() < 0.6).count() >= 3);
        // A model already standing on its own base stays as it is.
        let base = [Instance { line: 0, step: 0, m: glam::Mat4::IDENTITY, color: 4, name: "3001.dat".into(), glow: None, glue: None }];
        assert!(settle(&mut lib, &base).abs_diff_eq(glam::Mat4::IDENTITY, 1e-3));
    }

    /// The graphics card and the CPU draw the same picture (skipped without a card).
    #[test]
    fn gpu_matches_cpu() {
        let mut lib = Library::new(None);
        let inst = Instance { line: 0, step: 0, m: glam::Mat4::IDENTITY, color: 4, name: "3001.dat".into(), glow: None, glue: None };
        let sc = scene(&mut lib, &[inst]);
        let mut cam = Camera::default();
        cam.target = Vec3::new(0.0, -12.0, 0.0);
        cam.dist = 260.0;
        let set = Settings { width: 96, height: 64, samples: 32, denoise: false, ..Default::default() };
        let Ok((g, _)) = gpu::render(&sc, &cam, set, &AtomicBool::new(false), &mut |_| true) else { return };
        let c = render_scene(&sc, &cam, Settings { gpu: false, ..set }, &AtomicBool::new(false), |_| true);
        let mean = |img: &image::RgbaImage| img.pixels().map(|p| p.0[0] as f32 + p.0[1] as f32 + p.0[2] as f32).sum::<f32>() / (img.width() * img.height()) as f32;
        let (a, b) = (mean(&g), mean(&c));
        assert!((a - b).abs() < 12.0, "gpu {a} cpu {b}");
        let (pg, pc) = (g.get_pixel(48, 32).0, c.get_pixel(48, 32).0);
        assert!(pg[0] > pg[1] && pc[0] > pc[1], "{pg:?} {pc:?}");
        // The shadow on the floor is as deep before one colour, and where nothing is at all.
        for background in [Background::Colour([200, 120, 40]), Background::Transparent] {
            let set = Settings { background, floor: true, ..set };
            let (g, _) = gpu::render(&sc, &cam, set, &AtomicBool::new(false), &mut |_| true).unwrap();
            let c = render_scene(&sc, &cam, Settings { gpu: false, ..set }, &AtomicBool::new(false), |_| true);
            let square = |img: &image::RgbaImage, x: u32, y: u32| [0, 1, 2, 3].map(|k| (0..64).map(|i| img.get_pixel(x * 8 + i % 8, y * 8 + i / 8).0[k] as f32).sum::<f32>() / 64.0);
            let worst = (0..96).flat_map(|i| { let (a, b) = (square(&g, i % 12, i / 12), square(&c, i % 12, i / 12)); (0..4).map(move |k| (a[k] - b[k]).abs()) }).fold(0.0, f32::max);
            assert!(worst < 14.0, "{background:?}: {worst}");
            // (half dark: neither the brick nor the empty floor)
            let shade = |img: &image::RgbaImage| (0..96).filter(|i| (8.0..185.0).contains(&square(img, i % 12, i / 12)[3])).count();
            if background == Background::Transparent {
                assert!(shade(&g) > 2 && shade(&c) > 2, "no shadow to compare: {} {}", shade(&g), shade(&c));
            }
            println!("{background:?}: worst {worst}, {} squares of shadow", shade(&g));
        }
    }

    /// A brick beside a wall of bricks: from the side, and what of the picture is the open floor, and the corner.
    fn a_corner() -> (Scene, Camera, Settings) {
        let mut lib = Library::new(None);
        let at = |x: f32, y: f32| Instance { line: 0, step: 0, m: glam::Mat4::from_translation(Vec3::new(x, y, 0.0)), color: 72, name: "3001.dat".into(), glow: None, glue: None };
        // (and a clear one beside it, which darkens nothing)
        let clear = Instance { color: 47, m: glam::Mat4::from_translation(Vec3::new(110.0, -24.0, 0.0)), ..at(0.0, 0.0) };
        let sc = scene(&mut lib, &[at(0.0, -24.0), at(0.0, -48.0), at(0.0, -72.0), at(0.0, -96.0), clear]);
        let mut cam = Camera::default();
        (cam.target, cam.dist) = (Vec3::new(0.0, -10.0, -20.0), 420.0);
        let set = Settings { width: 96, height: 64, samples: 48, denoise: false, gpu: false, floor_at: Some(0.0), ..Default::default() };
        (sc, cam, set)
    }

    #[test]
    fn corners_are_darker_and_open_places_are_not() {
        let (sc, cam, set) = a_corner();
        let far = AtomicBool::new(false);
        let look = |corners: f32| render_scene(&sc, &cam, Settings { corners, ..set }, &far, |_| true);
        let (none, half, full) = (look(0.0), look(0.5), look(1.0));
        let sum = |img: &image::RgbaImage, x: u32, y: u32| (0..64).map(|i| img.get_pixel(x * 8 + i % 8, y * 8 + i / 8).0[..3].iter().map(|c| *c as f32).sum::<f32>() / 3.0).sum::<f32>() / 64.0;
        let gone = |img: &image::RgbaImage| (0..96).map(|i| sum(&none, i % 12, i / 12) - sum(img, i % 12, i / 12)).collect::<Vec<_>>();
        let (some, much) = (gone(&half), gone(&full));
        let most = |v: &[f32]| v.iter().copied().fold(0.0, f32::max);
        println!("half {:.1}, full {:.1}", most(&some), most(&much));
        assert!(most(&some) > 4.0 && most(&much) > 1.5 * most(&some), "{} {}", most(&some), most(&much));
        // (nowhere is it brighter, and most of the picture, where nothing is near, stays as it is)
        assert!(much.iter().all(|x| *x > -2.5), "{much:?}");
        assert!(much.iter().filter(|x| x.abs() < 2.5).count() > 48, "{much:?}");
    }

    #[test]
    fn the_graphics_card_darkens_corners_as_the_cpu_does() {
        let (sc, cam, set) = a_corner();
        let set = Settings { corners: 1.0, samples: 128, ..set };
        let Ok((g, _)) = gpu::render(&sc, &cam, set, &AtomicBool::new(false), &mut |_| true) else { return };
        let c = render_scene(&sc, &cam, set, &AtomicBool::new(false), |_| true);
        let square = |img: &image::RgbaImage, x: u32, y: u32| (0..64).map(|i| img.get_pixel(x * 8 + i % 8, y * 8 + i / 8).0[0] as f32).sum::<f32>() / 64.0;
        let worst = (0..96).map(|i| (square(&g, i % 12, i / 12) - square(&c, i % 12, i / 12)).abs()).fold(0.0, f32::max);
        println!("worst {worst}");
        assert!(worst < 8.0, "{worst}");
    }

    /// So it does with the ground of Play, which has a way of its own through its studs: a road and hills, near and far.
    #[test]
    fn the_graphics_card_shows_the_ground_of_play_as_the_cpu_does() {
        let mut ed = crate::play::tests::opened();
        for (what, far) in [("road", 260.0), ("road", 2500.0), ("hills", 300.0), ("hills", 3000.0)] {
            match what {
                "road" => drop(ed.floor(crate::play::floor::Do::Track(0))),
                _ => drop(ed.lay_playground(&serde_json::from_str(crate::play::land::OWN[0].3).unwrap())),
            }
            ed.play().see(if far > 1000.0 { "above" } else { "behind" }, Some(far)).unwrap();
            let cam = ed.play_camera(1.5);
            let sc = ed.play_scene(&cam, [96, 64]);
            assert!(sc.plates.is_some());
            let set = Settings { width: 96, height: 64, samples: 32, denoise: false, lighting: Lighting::Daylight, ..Default::default() };
            let (g, on) = match gpu::render(&sc, &cam, set, &AtomicBool::new(false), &mut |_| true) {
                Ok(x) => x,
                // (no card)
                Err(e) => return println!("{e}"),
            };
            let c = render_scene(&sc, &cam, Settings { gpu: false, ..set }, &AtomicBool::new(false), |_| true);
            // Square by square, each eight points wide.
            let square = |img: &image::RgbaImage, x: u32, y: u32| [0, 1, 2].map(|k| (0..64).map(|i| img.get_pixel(x * 8 + i % 8, y * 8 + i / 8).0[k] as f32).sum::<f32>() / 64.0);
            let off: Vec<f32> = (0..96).map(|i| (square(&g, i % 12, i / 12), square(&c, i % 12, i / 12))).map(|(a, b)| (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f32::max)).collect();
            let (mean, worst) = (off.iter().sum::<f32>() / 96.0, off.iter().copied().fold(0.0, f32::max));
            println!("{on}: {what} {far}: {mean:.2} {worst:.1}");
            assert!(mean < 3.0 && worst < 16.0, "{on}, {what} {far}: {mean} {worst}");
        }
    }

    /// Every sky of Play is the same on both, with its clouds.
    #[test]
    fn the_graphics_card_shows_the_skies_of_play_as_the_cpu_does() {
        let mut ed = crate::play::tests::opened();
        ed.floor(crate::play::floor::Do::Track(0)).unwrap();
        ed.play().see("behind", Some(260.0)).unwrap();
        let cam = Camera { pitch: 0.02, fov: 1.2, ..ed.play_camera(1.5) };
        let sc = ed.play_scene(&cam, [96, 64]);
        for lighting in [Lighting::Daylight, Lighting::Sunset, Lighting::Cloudy, Lighting::Night] {
            let set = crate::play::photo::outside(Settings { width: 96, height: 64, samples: 48, denoise: false, lighting, ..Default::default() });
            assert!(set.clouds > 0.0);
            let (g, on) = match gpu::render(&sc, &cam, set, &AtomicBool::new(false), &mut |_| true) {
                Ok(x) => x,
                Err(e) => return println!("{e}"),
            };
            let c = render_scene(&sc, &cam, Settings { gpu: false, ..set }, &AtomicBool::new(false), |_| true);
            let square = |img: &image::RgbaImage, x: u32, y: u32| [0, 1, 2].map(|k| (0..64).map(|i| img.get_pixel(x * 8 + i % 8, y * 8 + i / 8).0[k] as f32).sum::<f32>() / 64.0);
            let off: Vec<f32> = (0..96).map(|i| (square(&g, i % 12, i / 12), square(&c, i % 12, i / 12))).map(|(a, b)| (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f32::max)).collect();
            let (mean, worst) = (off.iter().sum::<f32>() / 96.0, off.iter().copied().fold(0.0, f32::max));
            println!("{on}: {lighting:?}: {mean:.2} {worst:.1}");
            assert!(mean < 4.0 && worst < 24.0, "{on}, {lighting:?}: {mean} {worst}");
        }
    }

    /// A square panel over the floor, facing down, that is one light; and a clear sheet to put between.
    fn panel_library() -> Library {
        let mut lib = Library::new(None);
        let square = |y: f32, h: f32| format!("4 16 -{h} {y} -{h} {h} {y} -{h} {h} {y} {h} -{h} {y} {h}\n");
        lib.put_virtual("panel.dat", format!("0 Panel\n0 !BC_LAMP all 255 0 0 40 Light\n{}", square(-20.0, 20.0)).into_bytes());
        lib.put_virtual("sheet.dat", format!("0 Sheet\n{}", square(-10.0, 60.0)).into_bytes());
        lib
    }

    /// A part whose light is on at `percent`, or that gives off light as a whole.
    fn shining(name: &str, color: u32, percent: Option<u8>, whole: Option<f32>) -> Instance {
        let lamps = percent.map(|percent| crate::lamp::Lit { name: "Light".into(), color: [255, 0, 0], percent, orig: None }).into_iter().collect();
        let glow = crate::lamp::Lights { whole: whole.map(|strength| crate::ldraw::Glow { color: [255, 0, 0], strength }), lamps };
        Instance { line: 0, step: 0, m: glam::Mat4::IDENTITY, color, name: name.into(), glow: Some(Arc::new(glow)), glue: None }
    }

    /// The red light a ray from `o` to `at` brings back over `n` tries, with no other light: the average,
    /// and how far a try is from it.
    fn tries(sc: &Scene, floor: bool, o: [f32; 3], at: [f32; 3], n: u32) -> (f32, f32) {
        let set = Settings { lighting: Lighting::Black, floor, gpu: false, ..Default::default() };
        let ctx = Ctx { scene: sc, set, lights: Vec::new(), floor_y: 0.0, reach: 24.0 };
        let (o, mut r) = (Vec3::from(o), Rng(0x9E37_79B9_7F4A_7C15));
        let (mut sum, mut squares) = (0.0f64, 0.0f64);
        for _ in 0..n {
            let v = ctx.trace(o, (Vec3::from(at) - o).normalize(), &mut r).0.x as f64;
            sum += v;
            squares += v * v;
        }
        let mean = sum / n as f64;
        (mean as f32, (squares / n as f64 - mean * mean).max(0.0).sqrt() as f32)
    }

    fn seen(sc: &Scene, floor: bool, o: [f32; 3], at: [f32; 3], n: u32) -> f32 {
        tries(sc, floor, o, at, n).0
    }

    /// Red as a direct colour: the part looks the same as a red light's plastic.
    const RED: u32 = 0x2FF_0000;

    #[test]
    fn a_lit_spot_keeps_its_colour_and_shines_on_what_is_around_it() {
        let mut lib = panel_library();
        let mut scenes = |percent, whole, sheet: bool| {
            let mut parts = vec![shining("panel.dat", RED, percent, whole)];
            if sheet {
                parts.push(Instance { color: 47, name: "sheet.dat".into(), glow: None, ..parts[0].clone() });
            }
            scene(&mut lib, &parts)
        };
        // Looked at, it is no brighter than a light of strength 6: at 40 it would burn out to white.
        let look = |sc: &Scene, y: f32, n: u32| seen(sc, false, [0.0, y, 0.0], [0.0, -20.0, 0.0], n);
        assert_eq!([Some(100), Some(50), None].map(|p| look(&scenes(p, None, false), -5.0, 1)), [1.5, 0.75, 0.0]);
        assert_eq!(look(&scenes(None, Some(40.0), false), -5.0, 1), 10.0);
        let through = look(&scenes(Some(100), None, true), -5.0, 4000);
        assert!(through > 1.2 && through < 1.5, "through a clear sheet {through}");
        // What is around it gets all of its strength, as from a whole part that gives off light.
        let floor = |sc: Scene| seen(&sc, true, [60.0, -5.0, 0.0], [0.0, 0.0, 0.0], 40_000);
        for sheet in [false, true] {
            let (lamp, whole) = (floor(scenes(Some(100), None, sheet)), floor(scenes(None, Some(40.0), sheet)));
            assert!(whole > 2.0 && (lamp / whole - 1.0).abs() < 0.03, "sheet {sheet}: {lamp} {whole}");
        }
    }

    /// Of many lights those near the picture's subject are aimed at most: it gets the same light, with less grain.
    #[test]
    fn lights_near_the_subject_are_aimed_at_most() {
        let mut lib = panel_library();
        lib.put_virtual("spot.dat", "0 Light\n0 !BC_LAMP all 255 0 0 40 Light\n4 16 -4 -60 -4 4 -60 -4 4 -60 4 -4 -60 4\n".into());
        let one = shining("spot.dat", RED, Some(100), None);
        let far = (1..60).map(|k| Instance { m: glam::Mat4::from_translation(Vec3::new(k as f32 * 3000.0, 0.0, 0.0)) * one.m, ..one.clone() });
        let all: Vec<Instance> = std::iter::once(one.clone()).chain(far).collect();
        let alike = scene(&mut lib, &all);
        let mut near = scene(&mut lib, &all);
        near.light_up(Vec3::ZERO, 100.0, 1.0);
        let at = |s: &Scene| tries(s, true, [60.0, -0.5, 0.0], [0.0, 0.0, 0.0], 400_000);
        let ((a, much), (b, little)) = (at(&alike), at(&near));
        assert!((a / b - 1.0).abs() < 0.06 && little < much / 3.0, "{a} {b}, grain {much} {little}");
    }

    /// The same scene with no faces to aim at finds its lights by chance, as before.
    #[test]
    fn aimed_rays_bring_the_same_light_with_less_grain() {
        let mut lib = panel_library();
        for (name, y, h) in [("spot.dat", -60, 4), ("near.dat", -1, 20)] {
            lib.put_virtual(name, format!("0 Light\n0 !BC_LAMP all 255 0 0 40 Light\n4 16 -{h} {y} -{h} {h} {y} -{h} {h} {y} {h} -{h} {y} {h}\n").into_bytes());
        }
        let mut both = |light: &str, sheet: Option<u32>| {
            let mut parts = vec![shining(light, RED, Some(100), None)];
            parts.extend(sheet.map(|color| Instance { color, name: "sheet.dat".into(), glow: None, ..parts[0].clone() }));
            let aimed = scene(&mut lib, &parts);
            let mut chance = scene(&mut lib, &parts);
            assert_eq!(aimed.lamps.len(), 2, "the light's two triangles");
            chance.lamps.clear();
            let at = |sc: &Scene, n: u32| tries(sc, true, [60.0, -0.5, 0.0], [0.0, 0.0, 0.0], n);
            (at(&aimed, 200_000), at(&chance, 2_000_000))
        };
        // Bare, and under a clear sheet; an LED of a stud's size three bricks up.
        for sheet in [None, Some(47)] {
            let ((a, grain), (c, by_chance)) = both("spot.dat", sheet);
            assert!(c > 0.03 && (a / c - 1.0).abs() < 0.03, "sheet {sheet:?}: {a} {c}");
            assert!(grain < by_chance / 3.0, "sheet {sheet:?}: grain {grain}, by chance {by_chance}");
        }
        // Nothing comes through a solid one.
        let ((a, _), (c, _)) = both("spot.dat", Some(71));
        assert!(a < 0.001 && c < 0.001, "{a} {c}");
        // Right beside a light almost every ray finds it anyway: aiming too is no gain there, and costs little.
        let ((a, grain), (c, by_chance)) = both("near.dat", None);
        assert!((a / c - 1.0).abs() < 0.03 && grain < by_chance * 1.25, "near: {a} {c}, grain {grain}, by chance {by_chance}");
    }

    #[test]
    fn a_lit_lens_is_solid_in_photos_and_the_rest_of_the_part_stays_as_it_was() {
        let mut lib = Library::new(None);
        let square = |c: u32, y: f32| format!("4 {c} -4 {y} -4 4 {y} -4 4 {y} 4 -4 {y} 4\n");
        let lines = "0 !BC_LAMP 47 255 0 0 4 Light\n0 !BC_LAMP round -2 -8.07 -2 2 -8.03 2 0 0 255 4 Dot\n";
        lib.put_virtual("lantern.dat", format!("0 Lantern\n{lines}{}{}", square(16, 0.0), square(47, -8.0)).into_bytes());
        // The base gives off the same red light, as part of the whole.
        let sc = scene(&mut lib, &[shining("lantern.dat", 71, Some(100), Some(4.0))]);
        let mats: Vec<Material> = [0.0, -8.0].map(|y| sc.tris.iter().find(|t| (t.v[0].y - y).abs() < 1.0).map(|t| sc.mats[t.mat as usize]).unwrap()).into();
        assert_eq!(sc.tris.len(), 4, "the round light is off");
        assert_eq!((mats[0].kind, mats[1].kind), (Kind::Plastic, Kind::Plastic));
        assert_eq!((mats[0].emit, mats[1].emit, mats[1].albedo), (Vec3::X, Vec3::X, Vec3::X));
        assert!(mats[0].albedo.y > 0.1, "the base keeps its grey");
        // Off again, the lens is clear glass that gives off nothing.
        let sc = scene(&mut lib, &[shining("lantern.dat", 71, None, None)]);
        assert!(sc.mats.iter().any(|m| m.kind == Kind::Glass) && sc.mats.iter().all(|m| m.emit == Vec3::ZERO));
    }

    #[test]
    fn the_graphics_card_shows_a_lit_spot_as_the_cpu_does() {
        let sc = scene(&mut panel_library(), &[shining("panel.dat", 71, Some(100), None)]);
        let cam = Camera { target: Vec3::new(0.0, -10.0, 0.0), pitch: 0.3, dist: 160.0, ..Default::default() };
        let set = Settings { width: 96, height: 64, samples: 128, denoise: false, lighting: Lighting::Black, floor_at: Some(0.0), exposure: 0.25, ..Default::default() };
        let Ok((g, _)) = gpu::render(&sc, &cam, set, &AtomicBool::new(false), &mut |_| true) else { return };
        let c = render_scene(&sc, &cam, Settings { gpu: false, ..set }, &AtomicBool::new(false), |_| true);
        let mean = |img: &image::RgbaImage| img.pixels().map(|p| p.0[0] as f32).sum::<f32>() / (img.width() * img.height()) as f32;
        let (a, b) = (mean(&g), mean(&c));
        assert!(b > 20.0 && (a - b).abs() < 2.0, "gpu {a} cpu {b}");
        // Both aim at it: the floor in front is as smooth in one as in the other.
        let grain = |img: &image::RgbaImage| (48..63).flat_map(|y| (20..76).map(move |x| (x, y))).map(|(x, y)| img.get_pixel(x, y).0[0].abs_diff(img.get_pixel(x + 1, y).0[0]) as f32).sum::<f32>() / (15.0 * 56.0);
        let (a, b) = (grain(&g), grain(&c));
        assert!((a / b - 1.0).abs() < 0.25, "grain: gpu {a} cpu {b}");
    }

    /// Every listed graphics card can be chosen and renders (skipped without a card); a number
    /// past the list falls back to the best card instead of failing.
    #[test]
    fn each_listed_graphics_card_renders() {
        let names = gpu::cards();
        let unique: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "each card is listed once: {names:?}");
        let mut lib = Library::new(None);
        let inst = Instance { line: 0, step: 0, m: glam::Mat4::IDENTITY, color: 4, name: "3001.dat".into(), glow: None, glue: None };
        let sc = scene(&mut lib, &[inst]);
        let mut cam = Camera::default();
        cam.target = Vec3::new(0.0, -12.0, 0.0);
        cam.dist = 260.0;
        for k in 0..=names.len() as u32 + 1 {
            let set = Settings { width: 48, height: 32, samples: 4, denoise: false, gpu_index: k, ..Default::default() };
            match gpu::render(&sc, &cam, set, &AtomicBool::new(false), &mut |_| true) {
                Ok((img, info)) => println!("card {k}: {info} {}x{}", img.width(), img.height()),
                Err(e) => assert!(names.is_empty() || k as usize > names.len() + 1 || e.contains("card") || e.contains("graphics"), "card {k}: {e}"),
            }
        }
    }

    /// A brick on the built-in library: lit pixels where it is, the floor's shadow beside it,
    /// and a see-through background where nothing is.
    #[test]
    fn renders_a_brick_with_shadow_and_alpha() {
        let mut lib = Library::new(None);
        let inst = Instance { line: 0, step: 0, m: glam::Mat4::IDENTITY, color: 4, name: "3001.dat".into(), glow: None, glue: None };
        let mut cam = Camera::default();
        cam.target = Vec3::new(0.0, -12.0, 0.0);
        cam.dist = 260.0;
        let set = Settings { width: 96, height: 64, samples: 8, background: Background::Transparent, denoise: false, ..Default::default() };
        let img = render(&mut lib, &[inst], &cam, set, &AtomicBool::new(false), |_| true);
        let centre = img.get_pixel(48, 32).0;
        assert_eq!(centre[3], 255);
        assert!(centre[0] > centre[1] && centre[0] > centre[2], "{centre:?}");
        assert_eq!(img.get_pixel(1, 1).0[3], 0, "the corner should be see-through");
    }
}
