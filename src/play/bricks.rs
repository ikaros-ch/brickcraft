//! What stands on Play's floor, built of real parts: the ramps and cones, and everything on the track. Each has a plain
//! shape besides, that it is as solid as, and that is drawn far away or when the parts library lacks a part.

use super::floor::{Item, Kind};
use super::land::{Made, Placed, Stuff};
use super::track::{self, on, plan, unit, Grid, HALF, KERB};
use crate::ldraw::{ColourTable, Instance, Library};
use crate::motion::things::Thing;
use crate::render::{Mesh, Mosaic, Vertex, ABOVE, LEFT, LIES, STUD};
use glam::{DVec2, DVec3, Mat4, Vec3};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------- shapes

/// A plain shape: its solids, and the faces and lines it is drawn with.
#[derive(Default)]
pub struct Shape {
    pub solids: Vec<Vec<DVec3>>,
    faces: Vec<(Vec<DVec3>, u32)>,
    lines: Vec<[DVec3; 2]>,
}

impl Shape {
    /// An outline without hollows (ahead, up), as wide as twice `half`.
    fn along(&mut self, outline: &[[f64; 2]], half: f64, colour: u32) {
        let at = |p: [f64; 2], x: f64| DVec3::new(x, -p[1], -p[0]);
        self.solids.push(outline.iter().flat_map(|p| [at(*p, -half), at(*p, half)]).collect());
        for x in [-half, half] {
            self.faces.push((outline.iter().map(|p| at(*p, x)).collect(), colour));
        }
        for (k, p) in outline.iter().enumerate() {
            let q = outline[(k + 1) % outline.len()];
            self.faces.push((vec![at(*p, -half), at(*p, half), at(q, half), at(q, -half)], colour));
            self.lines.extend([[at(*p, -half), at(q, -half)], [at(*p, half), at(q, half)], [at(*p, -half), at(*p, half)]]);
        }
    }

    /// A box between two corners (to the side, up, back).
    fn block(&mut self, low: [f64; 3], high: [f64; 3], colour: u32) {
        let c = |k: usize| DVec3::new([low, high][k & 1][0], -[low, high][k >> 1 & 1][1], [low, high][k >> 2 & 1][2]);
        for f in [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]] {
            self.faces.push((f.map(c).to_vec(), colour));
        }
        self.lines.extend([[0, 1], [2, 3], [4, 5], [6, 7], [0, 2], [1, 3], [4, 6], [5, 7], [0, 4], [1, 5], [2, 6], [3, 7]].map(|e| e.map(c)));
    }

    /// Something round between two heights, with its radius there.
    fn round(&mut self, low: [f64; 2], high: [f64; 2], n: usize, colour: u32) {
        let at = |[r, y]: [f64; 2], k: usize| {
            let (s, c) = (k as f64 / n as f64 * TAU).sin_cos();
            DVec3::new(r * c, -y, r * s)
        };
        self.faces.push(((0..n).map(|k| at(high, k)).collect(), colour));
        for k in 0..n {
            self.faces.push((vec![at(low, k), at(low, k + 1), at(high, k + 1), at(high, k)], colour));
            self.lines.extend([[at(low, k), at(low, k + 1)], [at(high, k), at(high, k + 1)]]);
        }
    }

    /// The same, solid.
    fn post(&mut self, low: [f64; 2], high: [f64; 2]) {
        let ring = |[r, y]: [f64; 2]| (0..12).map(move |k| (k as f64 * TAU / 12.0).sin_cos()).map(move |(s, c)| DVec3::new(r * c, -y, r * s));
        self.solids.push(ring(low).chain(ring(high)).collect());
    }

    /// A ball that lies on the floor, in slices of two colours.
    fn ball(&mut self, r: f64, colours: [u32; 2]) {
        const N: [usize; 2] = [24, 12];
        let at = |k: usize, i: usize| {
            let ((s, c), (up, side)) = ((k as f64 / N[0] as f64 * TAU).sin_cos(), (PI * (i as f64 / N[1] as f64 - 0.5)).sin_cos());
            DVec3::new(side * c, -1.0 - up, side * s) * r
        };
        for i in 0..N[1] {
            for k in 0..N[0] {
                self.faces.push((vec![at(k, i), at(k + 1, i), at(k + 1, i + 1), at(k, i + 1)], colours[k / 4 % 2]));
            }
        }
    }

    /// A piece of a kerb.
    fn slope(&mut self, s: &track::Slope, unit: f64) {
        let c = if s.red { 4 } else { 15 };
        let at = |p: DVec2, h: f64| DVec3::new(p.x * unit, -h, p.y * unit);
        let round = [(s.low[0], s.rise[0][0]), (s.low[1], s.rise[0][1]), (s.high[1], s.rise[1][1]), (s.high[0], s.rise[1][0])];
        let (top, foot) = (round.map(|(p, h)| at(p, h)), round.map(|(p, _)| at(p, 0.0)));
        self.faces.push((top.to_vec(), c));
        for k in 0..4 {
            let n = (k + 1) % 4;
            self.faces.push((vec![foot[k], foot[n], top[n], top[k]], c));
            self.lines.push([top[k], top[n]]);
        }
        self.lines.extend([[top[2], foot[2]], [top[3], foot[3]], [foot[2], foot[3]]]);
    }

    fn mesh(&self, colours: &ColourTable) -> Mesh {
        let of = |c: u32| colours.get(c).rgba.map(|x| x as f32 / 255.0);
        let mut m = Mesh::default();
        for (f, c) in &self.faces {
            let n = (f[1] - f[0]).cross(f[2] - f[0]).normalize_or_zero();
            for k in 1..f.len() - 1 {
                m.opaque.extend([f[0], f[k], f[k + 1]].map(|p| Vertex { pos: p.as_vec3().into(), nrm: n.as_vec3().into(), col: of(*c) }));
            }
        }
        m.lines = self.lines.iter().flatten().map(|p| Vertex { pos: p.as_vec3().into(), nrm: [0.0; 3], col: [0.05, 0.06, 0.08, 1.0] }).collect();
        m
    }
}

// ---------------------------------------------------------------- built of parts

/// Something built: its parts (colour, place, name) and its plain shape.
#[derive(Default)]
pub struct Kit {
    parts: Vec<(u32, Mat4, String)>,
    pub plain: Shape,
    /// Boxes that are full: what of the parts is deep in them can't be seen.
    full: Vec<[Vec3; 2]>,
    /// Lines along edges shorter than this are left out: so many so close together are only dark.
    shortest: f32,
}

/// How high a brick and a plate are.
const BRICK: f64 = 24.0;
const FLAT: f64 = 8.0;

impl Kit {
    /// A part whose own frame lies so far to the side, up and back, turned by so many quarters.
    fn part(&mut self, name: &str, colour: u32, [x, up, z]: [f64; 3], quarters: i32) {
        let m = Mat4::from_translation(Vec3::new(x as f32, -up as f32, z as f32)) * Mat4::from_rotation_y(quarters as f32 * std::f32::consts::FRAC_PI_2);
        self.parts.push((colour, m, name.to_string()));
    }

    /// The same upside down.
    fn over(&mut self, name: &str, colour: u32, [x, up, z]: [f64; 3]) {
        let m = Mat4::from_translation(Vec3::new(x as f32, -up as f32, z as f32)) * Mat4::from_rotation_x(std::f32::consts::PI);
        self.parts.push((colour, m, name.to_string()));
    }

    /// Its parts fill this box, which looks and is solid like that.
    fn fills(&mut self, low: [f64; 3], high: [f64; 3], colour: u32) {
        self.plain.block(low, high, colour);
        self.solid(low, high);
        self.hides(low, high);
    }

    fn solid(&mut self, low: [f64; 3], high: [f64; 3]) {
        let c = |k: usize| DVec3::new([low, high][k & 1][0], -[low, high][k >> 1 & 1][1], [low, high][k >> 2 & 1][2]);
        self.plain.solids.push((0..8).map(c).collect());
    }

    fn hides(&mut self, low: [f64; 3], high: [f64; 3]) {
        self.full.push([Vec3::new(low[0] as f32, -high[1] as f32, low[2] as f32), Vec3::new(high[0] as f32, -low[1] as f32, high[2] as f32)]);
    }

    /// A row of 1 wide bricks to the side from `x`, so many studs long, on the height `up`; the first one is at most
    /// `first` long, so that the joints of two rows are not over each other.
    fn row(&mut self, [mut x, up, z]: [f64; 3], mut studs: usize, first: usize, colour: u32) {
        const LONG: [(usize, &str); 6] = [(8, "3008.dat"), (6, "3009.dat"), (4, "3010.dat"), (3, "3622.dat"), (2, "3004.dat"), (1, "3005.dat")];
        let mut most = first;
        while studs > 0 {
            let (n, name) = *LONG.iter().find(|l| l.0 <= studs.min(most)).unwrap();
            self.part(name, colour, [x + n as f64 * 10.0, up + BRICK, z], 0);
            (x, studs, most) = (x + n as f64 * 20.0, studs - n, 8);
        }
    }

    /// The same the other way.
    fn file(&mut self, [x, up, z]: [f64; 3], studs: usize, first: usize, colour: u32) {
        let from = self.parts.len();
        self.row([0.0, up, 0.0], studs, first, colour);
        let to = Mat4::from_translation(Vec3::new(x as f32, 0.0, z as f32)) * Mat4::from_rotation_y(-std::f32::consts::FRAC_PI_2);
        self.parts[from..].iter_mut().for_each(|p| p.1 = to * p.1);
    }

    pub fn mesh(&self, lib: &mut Library) -> Mesh {
        let plain = self.plain.mesh(&lib.colours);
        if self.parts.is_empty() || self.parts.iter().any(|p| lib.part(&p.2).tris.is_empty()) {
            return plain;
        }
        let of = |(line, p): (usize, &(u32, Mat4, String))| Instance { line, step: 0, m: p.1, color: p.0, name: p.2.clone(), glow: None, glue: None };
        let parts: Vec<_> = self.parts.iter().enumerate().map(of).map(|i| (i, crate::render::Look::Lit)).collect();
        let mut m = crate::render::build_mesh(lib, &parts, true);
        let deep = |v: &[Vertex]| {
            let mid = v.iter().map(|v| Vec3::from(v.pos)).sum::<Vec3>() / v.len() as f32;
            self.full.iter().any(|[low, high]| (mid - *low).min(*high - mid).min_element() > 0.4)
        };
        let seen = |all: &[Vertex], n: usize| all.chunks(n).filter(|v| !deep(v)).flatten().copied().collect::<Vec<_>>();
        (m.opaque, m.lines) = (seen(&m.opaque, 3), seen(&m.lines, 2));
        m.lines = m.lines.chunks(2).filter(|l| Vec3::from(l[0].pos).distance(l[1].pos.into()) >= self.shortest).flatten().copied().collect();
        m.far = Some(Box::new(plain));
        m
    }
}

/// What the person can put on the floor: how it is built, what it weighs, and how big a ball it is.
pub fn kit(i: &Item) -> Option<(Kit, f64, Option<f64>)> {
    let mut k = Kit { shortest: if matches!(i.kind, Kind::Ramp | Kind::Stairs) { 4.0 } else { 0.0 }, ..Kit::default() };
    let (n, c) = (i.size, i.colour);
    let mut ball = None;
    let grams = match i.kind {
        Kind::Ramp => {
            // Slopes on slopes, and bricks behind them.
            let (high, wide) = ([2, 4, 6][n], [1, 2, 3][n]);
            let (long, half) = (120.0 * high as f64, 80.0 * wide as f64);
            k.plain.along(&[[-long / 2.0, 0.0], [long / 2.0, 0.0], [long / 2.0, high as f64 * BRICK]], half, c);
            for row in 0..high {
                let (up, z) = (row as f64 * BRICK, long / 2.0 - 120.0 * row as f64);
                for w in 0..wide {
                    let x = 160.0 * w as f64 - half + 80.0;
                    k.part("4515.dat", c, [x, up + BRICK, z - 60.0], 2);
                    (0..3 * (high - row - 1)).for_each(|b| k.part("3007.dat", c, [x, up + BRICK, z - 140.0 - 40.0 * b as f64], 0));
                }
                k.hides([-half, up, -long / 2.0], [half, up + BRICK, z - 120.0]);
            }
            100.0
        }
        Kind::Bumps => {
            let (half, apart) = ([80.0, 140.0, 240.0][n], [54.0, 120.0, 150.0][n]);
            // (as their tops go)
            let round: &[[f64; 2]] = [&[[10.0, 0.0], [10.0, 8.0]][..], &[[40.0, 0.0], [40.0, 7.5], [20.0, 14.6], [0.0, 16.0]], &[[40.0, 0.0], [40.0, 4.0], [20.0, 18.9], [0.0, 24.0]]][n];
            for b in 0..4 {
                let mid = (b as f64 - 1.5) * apart;
                let mut line: Vec<[f64; 2]> = round.iter().map(|p| [mid - p[0], p[1]]).collect();
                line.extend(round.iter().rev().filter(|p| p[0] > 0.0).map(|p| [mid + p[0], p[1]]));
                k.plain.along(&line, half, c);
                match n {
                    0 => k.part("4162.dat", c, [0.0, FLAT, -mid], 0),
                    _ => (0..(half / 10.0) as usize).for_each(|w| k.part(["", "93273.dat", "61678.dat"][n], c, [w as f64 * 20.0 + 10.0 - half, [0.0, 0.0, BRICK][n], -mid], 0)),
                }
            }
            100.0
        }
        Kind::Stairs => {
            // Plates, so many deep in a step.
            let (deep, name, across, long, half) = [(1, "3034.dat", 1, 40.0, 80.0), (2, "3027.dat", 1, 120.0, 160.0), (3, "3027.dat", 2, 120.0, 320.0)][n];
            for step in 0..3 {
                let count = [[6, 4, 2], [4, 3, 2], [6, 4, 2]][n][step];
                let (reach, up) = (count as f64 * long / 2.0, step as f64 * deep as f64 * FLAT);
                k.fills([-half, up, -reach], [half, up + deep as f64 * FLAT, reach], c);
                for (d, z, w) in (0..deep).flat_map(|d| (0..count).flat_map(move |z| (0..across).map(move |w| (d, z, w)))) {
                    let x = (w as f64 - (across - 1) as f64 / 2.0) * 320.0;
                    k.part(name, c, [x, up + (d + 1) as f64 * FLAT, long * (z as f64 + 0.5) - reach], 0);
                }
            }
            100.0
        }
        Kind::Wall => {
            let (half, rows) = ([80.0, 140.0, 240.0][n], [2, 4, 7][n]);
            k.fills([-half, 0.0, -10.0], [half, rows as f64 * BRICK, 10.0], c);
            (0..rows).for_each(|r| k.row([-half, r as f64 * BRICK, 0.0], (half / 10.0) as usize, [4, 2][r % 2], c));
            500.0
        }
        Kind::Cone => {
            let (foot, name, parts): (f64, &str, &[(&str, f64, f64, f64, bool)]) = match n {
                // (each with its height and its radius below and above)
                0 => (20.0, "3022.dat", &[("4032b.dat", 8.0, 20.0, 20.0, true), ("3942c.dat", 48.0, 20.0, 8.0, false)]),
                1 => (40.0, "3031.dat", &[("3943b.dat", 48.0, 40.0, 20.0, false), ("4032b.dat", 8.0, 20.0, 20.0, true), ("3942c.dat", 48.0, 20.0, 8.0, false)]),
                _ => (80.0, "41539.dat", &[("48310.dat", 144.0, 80.0, 40.0, false), ("60474.dat", 8.0, 40.0, 40.0, true), ("3943b.dat", 48.0, 40.0, 20.0, false)]),
            };
            k.part(name, c, [0.0, FLAT, 0.0], 0);
            k.plain.along(&[[-foot, 0.0], [foot, 0.0], [foot, FLAT], [-foot, FLAT]], foot, c);
            let mut up = FLAT;
            for (name, high, low, top, white) in parts {
                up += high;
                k.part(name, if *white { 15 } else { c }, [0.0, up, 0.0], 0);
                if *name == "48310.dat" {
                    k.part(name, c, [0.0, up, 0.0], 2);
                }
                k.plain.round([*low, up - high], [*top, up], 16, if *white { 15 } else { c });
            }
            k.plain.post([foot, FLAT], [parts.last().unwrap().3, up]);
            [2.0, 7.0, 40.0][n]
        }
        Kind::Ball => {
            let r = [20.6, 40.0, 65.0][n];
            k.plain.ball(r, [c, 15]);
            match n {
                0 => k.part("54821.dat", c, [0.0, r, 0.0], 0),
                1 => {
                    k.part("86500.dat", c, [0.0, r, 0.0], 0);
                    k.over("86500.dat", 15, [0.0, r, 0.0]);
                }
                _ => k.part("22119.dat", c, [0.0, r, 0.0], 0),
            }
            ball = Some(r);
            [2.0, 9.0, 40.0][n]
        }
        _ => return None,
    };
    Some((k, grams, ball))
}

// ---------------------------------------------------------------- what stands on the track

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Tyres,
    /// Red and white blocks between the tyres.
    Barrier,
    Gantry,
    Mast,
    Garage,
    Tree,
    Cypress,
    Pillar,
    Fence,
    Stone,
    Log,
    Bush,
}

impl What {
    /// Half as wide (along its own side) and deep as it is, in studs.
    pub fn half(self, size: usize) -> [f64; 2] {
        let size = size.min(2);
        match self {
            What::Tyres => [TYRES[size].0 / 20.0; 2],
            What::Barrier => [BLOCKS[size] / 40.0, 1.0],
            What::Gantry => [span(size) as f64 + 2.0, 1.0],
            What::Mast => [1.0, 1.0],
            What::Garage => [16.0, 8.0],
            What::Tree | What::Cypress | What::Pillar => [2.0, 2.0],
            What::Fence => [8.0, 0.4],
            What::Stone => [[1.0, 2.0], [2.0, 2.0], [4.0, 3.0]][size],
            What::Log => [LOGS[size].2 as f64 * 0.6, LOGS[size].1 / 20.0],
            What::Bush => [2.4, 2.4],
        }
    }
}

/// The round bricks that a log is made of, their radius and how many.
const LOGS: [(&str, f64, usize); 3] = [("3062b.dat", 10.0, 8), ("3941.dat", 20.0, 12), ("87081.dat", 40.0, 12)];

/// Those that stand on the track.
const ALL: [What; 9] = [What::Tyres, What::Barrier, What::Gantry, What::Mast, What::Garage, What::Tree, What::Cypress, What::Pillar, What::Fence];

/// One of them: where it is in the frame of the track (LDU), and how it is turned.
pub struct Stand {
    pub what: What,
    pub at: DVec2,
    pub yaw: f64,
}

/// The radius, the height and the number of tyres in a stack, for each size of the track.
const TYRES: [(f64, f64, usize); 3] = [(25.0, 28.0, 2), (54.0, 32.0, 3), (71.0, 64.0, 2)];
/// How long the blocks between two stacks are.
const BLOCKS: [f64; 3] = [240.0, 480.0, 480.0];

/// What letters are laid from, five across and seven high.
const LETTERS: [(char, [u8; 7]); 57] = [
    ('A', [14, 17, 17, 31, 17, 17, 17]),
    ('B', [30, 17, 17, 30, 17, 17, 30]),
    ('C', [15, 16, 16, 16, 16, 16, 15]),
    ('D', [30, 17, 17, 17, 17, 17, 30]),
    ('E', [31, 16, 16, 30, 16, 16, 31]),
    ('F', [31, 16, 16, 30, 16, 16, 16]),
    ('G', [15, 16, 16, 19, 17, 17, 15]),
    ('H', [17, 17, 17, 31, 17, 17, 17]),
    ('I', [14, 4, 4, 4, 4, 4, 14]),
    ('J', [7, 2, 2, 2, 2, 18, 12]),
    ('K', [17, 18, 20, 24, 20, 18, 17]),
    ('L', [16, 16, 16, 16, 16, 16, 31]),
    ('M', [17, 27, 21, 21, 17, 17, 17]),
    ('N', [17, 25, 21, 19, 17, 17, 17]),
    ('O', [14, 17, 17, 17, 17, 17, 14]),
    ('P', [30, 17, 17, 30, 16, 16, 16]),
    ('Q', [14, 17, 17, 17, 21, 18, 13]),
    ('R', [30, 17, 17, 30, 20, 18, 17]),
    ('S', [15, 16, 16, 14, 1, 1, 30]),
    ('T', [31, 4, 4, 4, 4, 4, 4]),
    ('U', [17, 17, 17, 17, 17, 17, 14]),
    ('V', [17, 17, 17, 17, 17, 10, 4]),
    ('W', [17, 17, 17, 21, 21, 21, 10]),
    ('X', [17, 17, 10, 4, 10, 17, 17]),
    ('Y', [17, 17, 10, 4, 4, 4, 4]),
    ('Z', [31, 1, 2, 4, 8, 16, 31]),
    ('0', [14, 17, 19, 21, 25, 17, 14]),
    ('1', [4, 12, 4, 4, 4, 4, 14]),
    ('2', [14, 17, 1, 2, 4, 8, 31]),
    ('3', [30, 1, 1, 14, 1, 1, 30]),
    ('4', [2, 6, 10, 18, 31, 2, 2]),
    ('5', [31, 16, 30, 1, 1, 17, 14]),
    ('6', [6, 8, 16, 30, 17, 17, 14]),
    ('7', [31, 1, 2, 4, 8, 8, 8]),
    ('8', [14, 17, 17, 14, 17, 17, 14]),
    ('9', [14, 17, 17, 15, 1, 2, 12]),
    ('Γ', [31, 16, 16, 16, 16, 16, 16]),
    ('Δ', [4, 4, 10, 10, 17, 17, 31]),
    ('Θ', [14, 17, 17, 31, 17, 17, 14]),
    ('Λ', [4, 4, 10, 10, 17, 17, 17]),
    ('Ξ', [31, 0, 0, 14, 0, 0, 31]),
    ('Π', [31, 17, 17, 17, 17, 17, 17]),
    ('Σ', [31, 16, 8, 4, 8, 16, 31]),
    ('Φ', [4, 14, 21, 21, 21, 14, 4]),
    ('Ψ', [21, 21, 21, 14, 4, 4, 4]),
    ('Ω', [14, 17, 17, 17, 17, 10, 27]),
    (' ', [0, 0, 0, 0, 0, 0, 0]),
    ('.', [0, 0, 0, 0, 0, 12, 12]),
    (',', [0, 0, 0, 0, 12, 4, 8]),
    ('!', [4, 4, 4, 4, 4, 0, 4]),
    ('?', [14, 17, 1, 2, 4, 0, 4]),
    ('-', [0, 0, 0, 31, 0, 0, 0]),
    ('+', [0, 4, 4, 31, 4, 4, 0]),
    (':', [0, 12, 12, 0, 12, 12, 0]),
    ('/', [1, 1, 2, 4, 8, 16, 16]),
    ('&', [12, 18, 20, 8, 21, 18, 13]),
    ('\'', [4, 4, 8, 0, 0, 0, 0]),
];

/// The points of a letter. The Greek ones that look like Latin ones share theirs, with or without an accent.
fn letter(c: char) -> Option<&'static [u8; 7]> {
    const ALIKE: [(&str, char); 17] = [
        ("ΑΆ", 'A'), ("Β", 'B'), ("ΕΈ", 'E'), ("Ζ", 'Z'), ("ΗΉ", 'H'), ("ΙΊΪ", 'I'), ("Κ", 'K'), ("Μ", 'M'), ("Ν", 'N'), ("ΟΌ", 'O'), ("Ρ", 'P'), ("Τ", 'T'), ("ΥΎΫ", 'Y'), ("Χ", 'X'), ("ΏΩ", 'Ω'), ("Σς", 'Σ'), ("_", '-'),
    ];
    let c = ALIKE.iter().find(|a| a.0.contains(c)).map_or(c, |a| a.1);
    LETTERS.iter().find(|l| l.0 == c).map(|l| &l.1)
}

pub fn has_letter(c: char) -> bool {
    letter(c).is_some()
}

/// How many studs a point of the letters has, and how wide the board is (studs): between the towers of a gate, or as
/// wide as the text needs.
fn board_of(text: &str, point: usize, gate: Option<usize>) -> (usize, usize) {
    let across = |p: usize| (text.chars().count() * 6 - 1) * p;
    match gate {
        None => (point, across(point) + 4 * point),
        Some(w) => {
            let p = (1..=point).rev().find(|p| across(*p) + 2 <= w + 4).unwrap_or(1);
            (p, (w + 4).max(across(p) + 2))
        }
    }
}

pub fn sign_studs(text: &str, point: usize) -> usize {
    board_of(text, point, None).1
}

fn build(what: What, size: usize) -> Kit {
    let shortest = match what {
        What::Tyres | What::Tree | What::Cypress | What::Bush => f32::MAX,
        What::Garage => 4.0,
        _ => 0.0,
    };
    let mut k = Kit { shortest, ..Kit::default() };
    match what {
        What::Tyres => {
            let ((r, high, n), up) = (TYRES[size], |j: usize| TYRES[size].1 * j as f64);
            let (name, mid) = [("6015.dat", 0.0), ("2696.dat", -8.0), ("55976.dat", 0.0)][size];
            for j in 0..n {
                let m = Mat4::from_translation(Vec3::Y * -(up(j) + high / 2.0) as f32) * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2) * Mat4::from_translation(Vec3::Z * -mid as f32);
                k.parts.push((0, m, name.to_string()));
                k.plain.round([r * 0.93, up(j)], [r * 0.93, up(j + 1) - 3.0], 12, 0);
            }
            k.plain.post([r, 0.0], [r, up(n)]);
        }
        What::Barrier => {
            let half = BLOCKS[size] / 2.0;
            let (block, wide, plate) = [("3001.dat", 80.0, "3795.dat"), ("3007.dat", 160.0, "2445.dat"), ("3007.dat", 160.0, "2445.dat")][size];
            let rows = [1, 2, 3][size];
            [-1.0, 1.0].iter().for_each(|s| k.part(plate, 0, [s * half / 2.0, FLAT, 0.0], 0));
            k.plain.block([-half, 0.0, -20.0], [half, FLAT, 20.0], 0);
            for b in 0..3 {
                let (x, c) = (wide * (b as f64 - 1.0), [4, 15, 4][b]);
                (0..rows).for_each(|r| k.part(block, c, [x, FLAT + BRICK * (r + 1) as f64, 0.0], 0));
                k.plain.block([x - wide / 2.0, FLAT, -20.0], [x + wide / 2.0, FLAT + BRICK * rows as f64, 20.0], c);
            }
            k.solid([-half, 0.0, -20.0], [half, FLAT + BRICK * rows as f64, 20.0]);
            k.hides([-half, 0.0, -20.0], [half, FLAT + BRICK * rows as f64, 20.0]);
        }
        What::Gantry => gantry(&mut k, size),
        What::Mast => {
            let n = [2, 4, 5][size];
            for j in 0..n {
                k.part("95347.dat", 71, [0.0, 240.0 * (j + 1) as f64, 0.0], 0);
            }
            let top = 240.0 * n as f64;
            k.plain.block([-20.0, 0.0, -20.0], [20.0, top, 20.0], 71);
            k.solid([-20.0, 0.0, -20.0], [20.0, top, 20.0]);
            // Lamps on both sides of a beam on top.
            k.part("3034.dat", 71, [0.0, top + FLAT, 0.0], 0);
            k.plain.block([-80.0, top, -20.0], [80.0, top + FLAT, 20.0], 71);
            for x in [-60.0, -20.0, 20.0, 60.0] {
                k.part("3003.dat", 0, [x, top + FLAT + BRICK, 0.0], 0);
                for (side, z) in [(1.0, 20.0), (-1.0, -20.0)] {
                    let m = Mat4::from_translation(Vec3::new(x as f32, -(top + FLAT + 12.0) as f32, z)) * Mat4::from_rotation_x(side * std::f32::consts::FRAC_PI_2) * Mat4::from_translation(Vec3::Y * -8.0);
                    k.parts.push((15, m, "4740.dat".to_string()));
                }
            }
            k.plain.block([-80.0, top + FLAT, -26.0], [80.0, top + FLAT + BRICK, 26.0], 15);
        }
        What::Garage => {
            // Open in front, 32 studs wide and 16 deep, with a red roof.
            const ROWS: usize = 7;
            let top = ROWS as f64 * BRICK;
            for r in 0..ROWS {
                let up = r as f64 * BRICK;
                let c = if r == 2 { 4 } else { 15 };
                k.row([-320.0, up, 150.0], 32, [8, 4][r % 2], c);
                for x in [-310.0, 310.0] {
                    for (n, z) in (0..4).map(|n| (n, -120.0 + 80.0 * n as f64 - if n == 3 { 10.0 } else { 0.0 })) {
                        // (the back wall ends the last one)
                        let (name, z) = if n == 3 { ("3622.dat", 110.0) } else { ("3010.dat", z) };
                        k.part(name, c, [x, up + BRICK, z], 1);
                    }
                }
                k.part("3003.dat", c, [0.0, up + BRICK, -140.0], 0);
            }
            k.fills([-320.0, 0.0, 140.0], [320.0, top, 160.0], 15);
            k.fills([-320.0, 0.0, -160.0], [-300.0, top, 140.0], 15);
            k.fills([300.0, 0.0, -160.0], [320.0, top, 140.0], 15);
            k.fills([-20.0, 0.0, -160.0], [20.0, top, -120.0], 15);
            for x in [-160.0, 160.0] {
                k.part("91405.dat", 4, [x, top + FLAT, 0.0], 0);
            }
            k.fills([-320.0, top, -160.0], [320.0, top + FLAT, 160.0], 4);
        }
        What::Tree | What::Cypress => {
            let (name, high, r) = if what == What::Tree { ("3470.dat", 144.0, 43.0) } else { ("3778.dat", 280.0, 46.0) };
            // (its foot is a plate)
            k.part("3031.dat", 28, [0.0, FLAT, 0.0], 0);
            k.part(name, 2, [0.0, FLAT + 8.0, 0.0], 0);
            let c = 2;
            if what == What::Tree {
                k.plain.round([8.0, 0.0], [8.0, 40.0], 5, 70);
                k.plain.round([r * 0.7, 36.0], [r, 80.0], 7, c);
                k.plain.round([r, 80.0], [r * 0.4, high], 7, c);
            } else {
                k.plain.round([r, 16.0], [4.0, high], 7, c);
            }
            k.plain.post([20.0, 0.0], [20.0, high * 0.8]);
        }
        What::Pillar => {
            // White, with a red band all round and a white ball on top.
            const ROWS: usize = 12;
            for r in 0..ROWS {
                let c = if (3..10).contains(&r) { 4 } else { 15 };
                for s in [-1.0, 1.0] {
                    let at = if r % 2 == 0 { [0.0, s * 20.0] } else { [s * 20.0, 0.0] };
                    k.part("3001.dat", c, [at[0], BRICK * (r + 1) as f64, at[1]], (r % 2) as i32);
                }
            }
            let top = ROWS as f64 * BRICK;
            for (low, high, c) in [(0, 3, 15), (3, 10, 4), (10, ROWS, 15)] {
                k.plain.block([-40.0, low as f64 * BRICK, -40.0], [40.0, high as f64 * BRICK, 40.0], c);
            }
            k.solid([-40.0, 0.0, -40.0], [40.0, top, 40.0]);
            k.hides([-40.0, 0.0, -40.0], [40.0, top, 40.0]);
            k.part("86500.dat", 15, [0.0, top + 40.0, 0.0], 0);
            k.over("86500.dat", 15, [0.0, top + 40.0, 0.0]);
            k.plain.round([30.0, top], [40.0, top + 40.0], 10, 15);
            k.plain.round([40.0, top + 40.0], [16.0, top + 78.0], 10, 15);
        }
        What::Fence => {
            for j in 0..4 {
                k.part("3185.dat", 0, [80.0 * j as f64 - 120.0, 48.0, 0.0], 0);
            }
            for up in [4.0, 36.0] {
                k.plain.block([-160.0, up, -4.0], [160.0, up + 8.0, 4.0], 0);
            }
            k.solid([-160.0, 0.0, -8.0], [160.0, 48.0, 8.0]);
        }
        What::Stone => {
            // Slopes back to back, on bricks when it is bigger.
            let ridge = |k: &mut Kit, c: u32, up: f64, x: f64| {
                k.part("3039.dat", c, [x, up + BRICK, -10.0], 0);
                k.part("3039.dat", c, [x, up + BRICK, 10.0], 2);
            };
            let roof = |up: f64| [[-40.0, up], [40.0, up], [40.0, up + 4.0], [20.0, up + BRICK], [-20.0, up + BRICK], [-40.0, up + 4.0]];
            match size {
                0 => {
                    ridge(&mut k, 72, 0.0, 0.0);
                    k.plain.along(&roof(0.0), 20.0, 72);
                }
                1 => {
                    [-20.0, 20.0].iter().for_each(|z| k.part("3001.dat", 72, [0.0, BRICK, *z], 0));
                    [(-20.0, 71), (20.0, 72)].iter().for_each(|(x, c)| ridge(&mut k, *c, BRICK, *x));
                    k.fills([-40.0, 0.0, -40.0], [40.0, BRICK, 40.0], 72);
                    k.plain.along(&roof(BRICK), 40.0, 72);
                }
                _ => {
                    // (tall rocks with their backs together, and a low one at each side)
                    k.part("47847.dat", 72, [0.0, 144.0, -20.0], 0);
                    k.part("47847.dat", 72, [0.0, 144.0, 20.0], 2);
                    k.plain.along(&[[-36.0, 0.0], [36.0, 0.0], [26.0, 90.0], [16.0, 144.0], [-16.0, 144.0], [-26.0, 90.0]], 34.0, 72);
                    for s in [-1.0, 1.0] {
                        ridge(&mut k, 71, 0.0, s * 60.0);
                        let top = roof(0.0).map(|p| DVec3::new(s * 60.0, -p[1], p[0]));
                        k.plain.solids.push(top.iter().flat_map(|p| [*p - DVec3::X * 20.0, *p + DVec3::X * 20.0]).collect());
                    }
                }
            }
        }
        What::Log => {
            let (name, r, n) = LOGS[size.min(2)];
            let half = n as f64 * 12.0;
            for j in 0..n {
                // (its studs point to one side)
                let x = -half + 24.0 * j as f64;
                let m = Mat4::from_translation(Vec3::new((x + 24.0) as f32, -r as f32, 0.0)) * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2);
                k.parts.push((if j % 5 == 3 { 28 } else { 70 }, m, name.to_string()));
            }
            const SIDES: usize = 12;
            let at = |x: f64, a: usize| {
                let (s, c) = ((a as f64 + 0.5) / SIDES as f64 * TAU).sin_cos();
                DVec3::new(x, -r + r * c, r * s)
            };
            for x in [-half, half] {
                k.plain.faces.push(((0..SIDES).map(|a| at(x, a)).collect(), 28));
            }
            (0..SIDES).for_each(|a| k.plain.faces.push((vec![at(-half, a), at(half, a), at(half, a + 1), at(-half, a + 1)], 70)));
            k.plain.solids.push((0..SIDES).flat_map(|a| [at(-half, a), at(half, a)]).collect());
        }
        What::Bush => {
            k.part("6255.dat", 2, [0.0, 16.0, 0.0], 0);
            k.plain.round([8.0, 0.0], [36.0, 34.0], 7, 2);
            k.plain.post([10.0, 0.0], [10.0, 24.0]);
        }
    }
    k
}

/// What an AI assistant or a land of BrickCraft says is built there; a single part has no plain shape.
fn built(s: &Stuff) -> Kit {
    match s {
        Stuff::What(w, size) => build(*w, *size),
        Stuff::Block { size, rows, colours, top } => block(*size, *rows, colours, *top),
        Stuff::Sign { text, point, colour, back, wide } => {
            let mut k = Kit::default();
            let (p, studs) = board_of(text, *point, *wide);
            let mut foot = 0.0;
            if wide.is_some() {
                // (a driver who stands on a car must fit under it)
                let towers = [2, 2, 3, 4][p.min(3)] + usize::from(studs > 90);
                foot = 240.0 * towers as f64;
                posts(&mut k, studs as f64 * 10.0 - 40.0, towers, towers > 2);
            }
            board(&mut k, text, [p, p], studs, foot, [*colour, *back]);
            k
        }
        Stuff::Part { name, colour } => Kit { parts: vec![(*colour, Mat4::IDENTITY, name.clone())], ..Kit::default() },
    }
}

/// A block of bricks: a ring of them, and on top what covers it.
fn block([wide, deep]: [usize; 2], rows: usize, colours: &[u32], top: Option<u32>) -> Kit {
    let mut k = Kit { shortest: 4.0, ..Kit::default() };
    let (x, z) = (wide as f64 * 10.0, deep as f64 * 10.0);
    let high = rows as f64 * BRICK;
    // (what is too big for that is as smooth as its plain shape)
    let many = (wide + deep) / 3 * rows + wide * deep / 5 > 2500;
    for r in 0..rows {
        let (c, up) = (colours[r % colours.len()], r as f64 * BRICK);
        k.plain.block([-x, up, -z], [x, up + BRICK, z], c);
        if many {
            continue;
        }
        let first = [8, 4][r % 2];
        // The corners belong to one side and then to the other.
        let own = r % 2 == 0;
        let (a, b) = if deep == 1 { (0, 0) } else if wide == 1 { (1, 0) } else if own { (0, 1) } else { (1, 0) };
        if wide > 1 || deep == 1 {
            for z in if deep > 1 { vec![-z + 10.0, z - 10.0] } else { vec![0.0] } {
                k.row([-x + a as f64 * 20.0, up, z], wide - 2 * a, first, c);
            }
        }
        if deep > 1 {
            for x in if wide > 1 { vec![-x + 10.0, x - 10.0] } else { vec![0.0] } {
                k.file([x, up, -z + b as f64 * 20.0], deep - 2 * b, first, c);
            }
        }
    }
    if !many {
        const TILES: [([usize; 2], &str); 5] = [([4, 2], "87079.dat"), ([2, 2], "3068b.dat"), ([2, 1], "3069b.dat"), ([1, 2], "3069b.dat"), ([1, 1], "3070b.dat")];
        const BRICKS: [([usize; 2], &str); 5] = [([4, 2], "3001.dat"), ([2, 2], "3003.dat"), ([2, 1], "3004.dat"), ([1, 2], "3004.dat"), ([1, 1], "3005.dat")];
        // Tiles over all of it, or bricks in the hollow of the last row.
        let (in_from, list, up, c) = match top {
            Some(c) => (0, &TILES, high + FLAT, c),
            None => (1, &BRICKS, high, colours[(rows - 1) % colours.len()]),
        };
        let mut done = vec![false; wide * deep];
        for j in in_from..deep.saturating_sub(in_from) {
            for i in in_from..wide.saturating_sub(in_from) {
                let free = |[w, d]: [usize; 2]| i + w <= wide - in_from && j + d <= deep - in_from && (j..j + d).all(|j| (i..i + w).all(|i| !done[j * wide + i]));
                let Some(([w, d], name)) = list.iter().find(|l| free(l.0)) else { continue };
                k.part(name, c, [-x + (i as f64 + *w as f64 / 2.0) * 20.0, up, -z + (j as f64 + *d as f64 / 2.0) * 20.0], (*w < *d) as i32);
                (j..j + d).for_each(|j| done[j * wide + i..j * wide + i + w].fill(true));
            }
        }
    }
    let high = match top {
        Some(c) => {
            k.plain.block([-x, high, -z], [x, high + FLAT, z], c);
            high + FLAT
        }
        None => high,
    };
    k.solid([-x, 0.0, -z], [x, high, z]);
    k.hides([-x, 0.0, -z], [x, high, z]);
    k
}

/// How far from the middle of the track the towers of the gantry are, in studs for this size.
fn span(size: usize) -> usize {
    ((HALF + KERB + 2.2) * unit(size) / 20.0).ceil() as usize
}

/// Two towers with a wall of bricks between them that has the name on both sides.
fn gantry(k: &mut Kit, size: usize) {
    let towers = [1, 2, 3][size];
    posts(k, span(size) as f64 * 20.0, towers, size > 0);
    board(k, "BRICKCRAFT", [[1, 1], [2, 2], [3, 3]][size], 2 * span(size) + 4, 240.0 * towers as f64, [14, 0]);
}

/// The two towers, each `far` from the middle and so many parts high.
fn posts(k: &mut Kit, far: f64, towers: usize, thick: bool) {
    let foot = 240.0 * towers as f64;
    for s in [-1.0, 1.0] {
        for z in if thick { vec![-40.0, 0.0, 40.0] } else { vec![0.0] } {
            (0..towers).for_each(|j| k.part("95347.dat", 71, [s * (far + 20.0), foot - 240.0 * j as f64, z], 0));
        }
        let deep = if thick { 60.0 } else { 20.0 };
        let (a, b) = if s < 0.0 { (-far - 40.0, -far) } else { (far, far + 40.0) };
        k.plain.block([a, 0.0, -deep], [b, foot, deep], 71);
        k.solid([a, 0.0, -deep], [b, foot, deep]);
    }
}

/// A wall of bricks with letters on both sides, `foot` over the ground. A point of them is so many studs wide and bricks high.
fn board(k: &mut Kit, text: &str, [px, tall]: [usize; 2], studs: usize, foot: f64, [front, back]: [u32; 2]) {
    // The picture, row by row from below: a border, the letters with one row round them, a border.
    let word: Vec<&[u8; 7]> = text.chars().filter_map(letter).collect();
    let across = (word.len() * 6).saturating_sub(1) * px;
    let rows = 9 * tall + 2;
    let start = studs.saturating_sub(across) / 2;
    let colour = |row: usize, stud: usize| -> u32 {
        if row == 0 || row == rows - 1 {
            // (chequered along the edges)
            return if stud / (2 * px) % 2 == 0 { 15 } else { 4 };
        }
        let line = (row - 1) / tall;
        if !(1..8).contains(&line) || stud < start || stud >= start + across {
            return back;
        }
        let p = (stud - start) / px;
        if p % 6 < 5 && word[p / 6][7 - line] >> (4 - p % 6) & 1 == 1 { front } else { back }
    };
    let half = studs as f64 * 10.0;
    for row in 0..rows {
        let up = foot + row as f64 * BRICK;
        let mut from = 0;
        while from < studs {
            let c = colour(row, from);
            let to = (from..studs).find(|s| colour(row, *s) != c).unwrap_or(studs);
            // (the driver, who looks along -z, has his right at -x; the other side reads the other way round)
            for (z, x) in [(10.0, half - to as f64 * 20.0), (-10.0, from as f64 * 20.0 - half)] {
                k.row([x, up, z], to - from, [8, 4][row % 2], c);
                let face = [[x, up], [x + (to - from) as f64 * 20.0, up], [x + (to - from) as f64 * 20.0, up + BRICK], [x, up + BRICK]];
                k.plain.faces.push((face.map(|p| DVec3::new(p[0], -p[1], z * 2.0)).to_vec(), c));
            }
            from = to;
        }
    }
    let top = foot + rows as f64 * BRICK;
    k.plain.block([-half, foot, -19.0], [half, top, 19.0], back);
    k.hides([-half, foot, -20.0], [half, top, 20.0]);
    k.solid([-half, foot, -20.0], [half, top, 20.0]);
}

/// A number from 0 to 1 that is always the same for the same place.
pub(super) fn hash(x: i64, y: i64) -> f64 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h = (h ^ h >> 29).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    ((h ^ h >> 32) & 0xffff) as f64 / 65535.0
}

/// Everything that stands on the track, whichever way round it is driven.
pub fn stands(layout: usize, size: usize) -> Vec<Stand> {
    let (p, u) = (plan(layout), unit(size));
    let yaw = |way: DVec2| f64::atan2(-way.y, way.x);
    let mut out = Vec::new();
    let mut add = |what: What, at: DVec2, yaw: f64| out.push(Stand { what, at: at * u, yaw });
    let (tyre, block) = (TYRES[size].0 * 2.0 / u, BLOCKS[size] / u);
    for w in &p.walls {
        let long: f64 = w.line.windows(2).map(|a| a[0].distance(a[1])).sum();
        let mut at = 0.0;
        while at + tyre <= long + 0.3 * tyre {
            add(What::Tyres, w.at(at + tyre / 2.0), hash(at as i64, 7) * TAU);
            at += tyre;
            if !w.tyres && at + block + tyre <= long {
                let (a, b) = (w.at(at), w.at(at + block));
                add(What::Barrier, (a + b) / 2.0, yaw(b - a));
                at += block;
            }
        }
    }
    let (at, way) = (p.main.at[0], p.main.way[0]);
    add(What::Gantry, at, yaw(way) - FRAC_PI_2);
    for l in track::LAMPS {
        add(What::Mast, p.from_map(l), yaw(way));
    }
    let map = |x: f64, y: f64| p.from_map([x, y]);
    // Garages along the pit, open towards it.
    let down = p.way_from_map([0.0, 1.0]);
    let wide = 640.0 / u;
    let count = (62.0 / wide) as usize;
    for n in 0..count {
        add(What::Garage, map(102.0, 1020.0 + (n as f64 - (count - 1) as f64 / 2.0) * wide), yaw(-down));
    }
    // The gate, and a fence along the street up to the garages and beyond them.
    [-1.0, 1.0].iter().for_each(|s| add(What::Pillar, map(98.0, 957.0 + s * 9.5), yaw(down)));
    let (long, post) = (320.0 / u, 40.0 / u);
    for (from, to) in [(947.5 - post, 936.0), (966.5 + post, 987.0), (1150.0, 1053.0)] {
        let way = f64::signum(to - from);
        for n in 0..((to - from).abs() / long) as usize {
            add(What::Fence, map(98.0, from + way * (n as f64 + 0.5) * long), yaw(down));
        }
    }
    for (row, line) in track::TREES.iter().enumerate() {
        let line: Vec<DVec2> = line.iter().map(|q| p.from_map(*q)).collect();
        for (n, q) in track::spaced(&line, 2.6).into_iter().enumerate() {
            let (n, row) = (n as i64, row as i64);
            let q = q + (DVec2::new(hash(n, row), hash(n, row + 9)) - 0.5) * 7.0;
            if p.off(q) > 4.5 && p.walls.iter().flat_map(|w| &w.line).all(|w| w.distance(q) > 1.6 + 60.0 / u) && hash(n, row + 20) > 0.2 {
                add(if hash(n, row + 30) < 0.4 { What::Cypress } else { What::Tree }, q, hash(n, row + 40) * TAU);
            }
        }
    }
    out
}

/// What of the track is solid, in its frame.
pub fn solids(layout: usize, size: usize) -> Vec<Thing> {
    let kits = ALL.map(|w| build(w, size));
    let one = |s: Stand| {
        let (q, at) = (glam::DQuat::from_rotation_y(s.yaw), DVec3::new(s.at.x, 0.0, s.at.y));
        let hulls: Vec<Vec<DVec3>> = kits[s.what as usize].plain.solids.iter().map(|h| h.iter().map(|p| q * *p + at).collect()).collect();
        Thing::solid(&hulls, 1000.0, true)
    };
    stands(layout, size).into_iter().map(one).collect()
}

/// Which ground it is.
#[derive(Clone)]
pub enum Of {
    Track(usize, usize),
    Land(Arc<Made>),
}

impl PartialEq for Of {
    fn eq(&self, o: &Of) -> bool {
        match (self, o) {
            (Of::Track(a, b), Of::Track(c, d)) => (a, b) == (c, d),
            (Of::Land(a), Of::Land(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// What of a land is solid, in its frame.
pub fn land_solids(lib: &mut Library, weights: &crate::clutch::Weights, m: &Made) -> Vec<Thing> {
    let kits: Vec<Kit> = m.stuff.iter().map(built).collect();
    let one = |p: &Placed| {
        let (q, at) = (glam::DQuat::from_rotation_y(p.yaw), DVec3::new(p.at.x * 20.0, -p.up, p.at.y * 20.0));
        if let Stuff::Part { name, colour } = &m.stuff[p.of] {
            let i = Instance { line: 0, step: 0, m: pose(p) * part_place(lib, name), color: *colour, name: name.clone(), glow: None, glue: None };
            return crate::motion::drive::thing(lib, &[i], weights, true);
        }
        let hulls: Vec<Vec<DVec3>> = kits[p.of].plain.solids.iter().map(|h| h.iter().map(|p| q * *p + at).collect()).collect();
        Thing::solid(&hulls, 1000.0, true)
    };
    m.placed.iter().map(one).collect()
}

fn pose(p: &Placed) -> Mat4 {
    Mat4::from_translation(Vec3::new(p.at.x as f32 * 20.0, -p.up as f32, p.at.y as f32 * 20.0)) * Mat4::from_rotation_y(p.yaw as f32)
}

/// A single part stands with its middle where it was put.
fn part_place(lib: &mut Library, name: &str) -> Mat4 {
    let b = lib.part(name).body();
    Mat4::from_translation(-Vec3::new((b.min.x + b.max.x) / 2.0, b.max.y, (b.min.z + b.max.z) / 2.0))
}

/// How a land looks.
pub fn land_scenery(lib: &mut Library, m: &Arc<Made>) -> Scenery {
    let colours = &lib.colours;
    let ground = Mesh { hills: Some(Arc::new(m.hills(|c| colours.get(c).rgba))), ..Mesh::default() };
    let mut meshes = vec![ground];
    for s in &m.stuff {
        let mut k = built(s);
        if let Stuff::Part { name, .. } = s {
            k.parts[0].1 = part_place(lib, name);
        }
        meshes.push(k.mesh(lib));
    }
    let low = Mat4::from_translation(Vec3::new(m.grid.low.x as f32 * 20.0, 0.0, m.grid.low.y as f32 * 20.0));
    Scenery { of: Of::Land(m.clone()), meshes, at: std::iter::once((0, low)).chain(m.placed.iter().map(|p| (1 + p.of, pose(p)))).collect() }
}

/// How the track looks: what is on it, each once, and where each is in its frame; the first is its ground.
pub struct Scenery {
    pub of: Of,
    pub meshes: Vec<Mesh>,
    pub at: Vec<(usize, Mat4)>,
}

pub fn scenery(lib: &mut Library, layout: usize, size: usize) -> Scenery {
    let ground = Mesh { mosaic: Some(ground(&lib.colours, layout, size)), ..Mesh::default() };
    let mut meshes: Vec<Mesh> = std::iter::once(ground).chain(ALL.map(|w| build(w, size).mesh(lib))).collect();
    let mut kerbs = Vec::new();
    for some in plan(layout).slopes(size) {
        let mut s = Shape::default();
        some.iter().for_each(|x| s.slope(x, unit(size)));
        kerbs.push((meshes.len(), Mat4::IDENTITY));
        meshes.push(s.mesh(&lib.colours));
    }
    let place = |s: Stand| (1 + s.what as usize, Mat4::from_translation(Vec3::new(s.at.x as f32, 0.0, s.at.y as f32)) * Mat4::from_rotation_y(s.yaw as f32));
    Scenery { of: Of::Track(layout, size), meshes, at: std::iter::once((0, Mat4::IDENTITY)).chain(kerbs).chain(stands(layout, size).into_iter().map(place)).collect() }
}

// ---------------------------------------------------------------- what it is laid with

/// Slow changes over the ground, from 0 to 1, about once in `wide` studs.
pub(super) fn cloud(x: i64, y: i64, wide: f64) -> f64 {
    let (x, y) = (x as f64 / wide, y as f64 / wide);
    let (a, b) = (x.floor(), y.floor());
    let soft = |t: f64| t * t * (3.0 - 2.0 * t);
    let (s, t) = (soft(x - a), soft(y - b));
    let h = |i: f64, j: f64| hash((a + i) as i64 + 1000, (b + j) as i64 + 1000);
    (h(0.0, 0.0) * (1.0 - s) + h(1.0, 0.0) * s) * (1.0 - t) + (h(0.0, 1.0) * (1.0 - s) + h(1.0, 1.0) * s) * t
}

/// The plates and tiles of the ground, one cell for each stud. (The last one is kept: they are many.)
fn ground(colours: &ColourTable, layout: usize, size: usize) -> Arc<Mosaic> {
    static LAST: Mutex<Option<((usize, usize), Arc<Mosaic>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, m)) = last.as_ref().filter(|l| l.0 == (layout, size)) {
        return m.clone();
    }
    *last = None;
    let p = plan(layout);
    let g = Grid::new(p, size, 1.0);
    let rgb = |c: u32| colours.get(c).rgba;
    let table: Vec<[u8; 4]> = [71, 72, 8, 15, 4, 0, 2, 19, 28, 330, 84].map(rgb).to_vec();
    let cells = p.raster(&g, |from, _, what, worn| tiles(&table, g.wide, from, &what, &worn));
    let u = unit(size);
    let m = Arc::new(Mosaic { low: (g.low * u).as_vec2().into(), wide: g.wide as u32, cells });
    *last = Some(((layout, size), m.clone()));
    m
}

/// Lays some rows of the ground: plates of the sizes there are on the grass, and tiles where it is driven.
fn tiles(table: &[[u8; 4]], wide: usize, from: usize, what: &[u8], worn: &[u8]) -> Vec<[u8; 4]> {
    // (to the side, down)
    const ROAD: [[usize; 2]; 11] = [[6, 6], [6, 2], [2, 6], [4, 4], [4, 2], [2, 4], [2, 2], [4, 1], [1, 4], [2, 1], [1, 2]];
    const PLATES: [usize; 5] = [16, 8, 4, 2, 1];
    let high = what.len() / wide;
    let mut out = vec![[0u8; 4]; what.len()];
    let mut done = vec![false; what.len()];
    // Which of its colours the grass has, the same for four studs each way: dry, with some green left.
    let grass = |x: usize, y: usize| {
        let (x, y) = ((x / 4) as i64, ((from + y) / 4) as i64);
        let trodden = worn[(y as usize * 4).saturating_sub(from) * wide + x as usize * 4] as f64 / 255.0;
        let n = cloud(x, y, 14.0) * 0.6 + cloud(x + 500, y, 5.0) * 0.4 + (hash(x, y) - 0.5) * 0.16;
        if n > 0.66 { 9 } else if n < 0.36 + 0.15 * trodden { 7 } else if n < 0.41 && trodden > 0.5 { 10 } else { 8 }
    };
    for y in 0..high {
        for x in 0..wide {
            let k = y * wide + x;
            if done[k] || what[k] == on::NOTHING {
                continue;
            }
            let is = what[k];
            let studs = matches!(is, on::GRASS | on::GREEN);
            let own = if is == on::GRASS { grass(x, y) } else { 0 };
            let fits = |w: usize, h: usize| {
                x + w <= wide && y + h <= high && (0..h).all(|j| (0..w).all(|i| !done[k + j * wide + i] && what[k + j * wide + i] == is)) && (is != on::GRASS || (0..h).step_by(4).all(|j| (0..w).step_by(4).all(|i| grass(x + i, y + j) == own)))
            };
            let [w, h] = if studs {
                let n = PLATES.into_iter().find(|n| x % n == 0 && (from + y) % n == 0 && fits(*n, *n)).unwrap_or(1);
                [n, n]
            } else {
                ROAD.into_iter().find(|s| fits(s[0], s[1])).unwrap_or([1, 1])
            };
            let chance = hash(x as i64, (from + y) as i64);
            let dark = worn[k + h / 2 * wide + w / 2] as f64 / 255.0;
            let c = match is {
                on::GRASS => own,
                on::ASPHALT => if dark + (chance - 0.5) * 0.7 > 0.55 { 2 } else { 1 },
                on::WHITE => 3,
                on::RED => 4,
                on::BLACK => 5,
                on::GREEN => 6,
                _ => 0,
            };
            // (no two pieces are quite the same)
            let shade = 0.955 + 0.09 * hash(x as i64 + 77, (from + y) as i64);
            let rgb = [0, 1, 2].map(|i| (table[c][i] as f64 * shade).min(255.0) as u8);
            for j in 0..h {
                for i in 0..w {
                    let bits = LIES | if studs { STUD } else { 0 } | if i == 0 { LEFT } else { 0 } | if j == 0 { ABOVE } else { 0 };
                    out[k + j * wide + i] = [rgb[0], rgb[1], rgb[2], bits];
                    done[k + j * wide + i] = true;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_stands_beside_the_track() {
        for (layout, size) in [(0, 0), (0, 1), (0, 2), (1, 1), (2, 1), (3, 0), (4, 2)] {
            let (p, u) = (plan(layout), unit(size));
            let all = stands(layout, size);
            assert!(ALL.iter().all(|w| all.iter().any(|s| s.what == *w)), "{layout} {size}");
            assert!((100..1500).contains(&all.len()), "{layout} {size}: {}", all.len());
            for (n, t) in solids(layout, size).iter().enumerate().filter(|t| all[t.0].what != What::Gantry) {
                for q in t.points() {
                    let far = p.main.near(DVec2::new(q.x, q.z) / u).1;
                    assert!(far > HALF + 0.5, "{layout} {size}: {:?} at {:?} is {far} from the middle", all[n].what, all[n].at / u);
                }
            }
        }
    }

    #[test]
    fn a_car_fits_under_the_gantry() {
        for size in 0..3 {
            let k = build(What::Gantry, size);
            let [left, right, beam] = &k.plain.solids[..] else { panic!() };
            let free = right.iter().map(|p| p.x).fold(f64::MAX, f64::min) - left.iter().map(|p| p.x).fold(f64::MIN, f64::max);
            assert!(free > 2.0 * (HALF + KERB) * unit(size), "{size}: {free}");
            assert!(beam.iter().all(|p| p.y < -230.0));
            // The name is there, twice: as many yellow studs as its letters have points.
            let points: u32 = "BRICKCRAFT".chars().map(|c| letter(c).unwrap().iter().map(|r| r.count_ones()).sum::<u32>()).sum();
            let studs = |n: &str| [("3008.dat", 8), ("3009.dat", 6), ("3010.dat", 4), ("3622.dat", 3), ("3004.dat", 2), ("3005.dat", 1)].iter().find(|x| x.0 == n).unwrap().1;
            let yellow: u32 = k.parts.iter().filter(|p| p.0 == 14).map(|p| studs(&p.2)).sum();
            assert_eq!(yellow, 2 * points * [1, 4, 9][size]);
        }
    }

    #[test]
    fn the_ground_is_laid_without_gaps_or_overlaps() {
        let p = plan(3);
        let g = Grid::new(p, 0, 1.0);
        let table: Vec<[u8; 4]> = (0..11).map(|k| [k as u8 * 20 + 10; 4]).collect();
        let (mut covered, mut road) = (0, 0);
        let cells = p.raster(&g, |from, _, what, worn| {
            let out = tiles(&table, g.wide, from, &what, &worn);
            assert!(out.iter().zip(&what).all(|(c, w)| (c[3] & LIES != 0) == (*w != on::NOTHING) && (c[3] & STUD != 0) == matches!(*w, on::GRASS | on::GREEN)));
            out
        });
        for c in &cells {
            covered += (c[3] & LIES != 0) as usize;
            road += (c[3] & LIES != 0 && c[3] & STUD == 0) as usize;
        }
        assert!(cells.len() == g.wide * g.high && covered > cells.len() / 2 && road > covered / 8, "{} {covered} {road}", cells.len());
    }
}
