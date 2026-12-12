//! A small built-in starter set of parts, written as LDraw text so it goes through the
//! same parser and snap-point derivation as the real LDraw library (which overrides it).

use crate::ldraw::{Aabb, PartGeom};
use glam::Vec3;
use std::fmt::Write;

#[derive(Clone, Copy)]
enum Kind {
    Brick,
    Plate,
    Tile,
}

const BASIC: &[(&str, &str, i32, i32, Kind)] = &[
    ("3005", "Brick 1 x 1", 1, 1, Kind::Brick),
    ("3004", "Brick 1 x 2", 1, 2, Kind::Brick),
    ("3622", "Brick 1 x 3", 1, 3, Kind::Brick),
    ("3010", "Brick 1 x 4", 1, 4, Kind::Brick),
    ("3009", "Brick 1 x 6", 1, 6, Kind::Brick),
    ("3008", "Brick 1 x 8", 1, 8, Kind::Brick),
    ("3003", "Brick 2 x 2", 2, 2, Kind::Brick),
    ("3002", "Brick 2 x 3", 2, 3, Kind::Brick),
    ("3001", "Brick 2 x 4", 2, 4, Kind::Brick),
    ("2456", "Brick 2 x 6", 2, 6, Kind::Brick),
    ("3007", "Brick 2 x 8", 2, 8, Kind::Brick),
    ("3024", "Plate 1 x 1", 1, 1, Kind::Plate),
    ("3023", "Plate 1 x 2", 1, 2, Kind::Plate),
    ("3623", "Plate 1 x 3", 1, 3, Kind::Plate),
    ("3710", "Plate 1 x 4", 1, 4, Kind::Plate),
    ("3666", "Plate 1 x 6", 1, 6, Kind::Plate),
    ("3460", "Plate 1 x 8", 1, 8, Kind::Plate),
    ("3022", "Plate 2 x 2", 2, 2, Kind::Plate),
    ("3021", "Plate 2 x 3", 2, 3, Kind::Plate),
    ("3020", "Plate 2 x 4", 2, 4, Kind::Plate),
    ("3795", "Plate 2 x 6", 2, 6, Kind::Plate),
    ("3034", "Plate 2 x 8", 2, 8, Kind::Plate),
    ("3031", "Plate 4 x 4", 4, 4, Kind::Plate),
    ("3032", "Plate 4 x 6", 4, 6, Kind::Plate),
    ("3035", "Plate 4 x 8", 4, 8, Kind::Plate),
    ("3958", "Plate 6 x 6", 6, 6, Kind::Plate),
    ("41539", "Plate 8 x 8", 8, 8, Kind::Plate),
    ("3070b", "Tile 1 x 1", 1, 1, Kind::Tile),
    ("3069b", "Tile 1 x 2", 1, 2, Kind::Tile),
    ("63864", "Tile 1 x 3", 1, 3, Kind::Tile),
    ("2431", "Tile 1 x 4", 1, 4, Kind::Tile),
    ("3068b", "Tile 2 x 2", 2, 2, Kind::Tile),
    ("87079", "Tile 2 x 4", 2, 4, Kind::Tile),
];

const TECHNIC: &[(&str, &str)] = &[
    ("3700", "Technic Brick 1 x 2 with Hole"),
    ("3701", "Technic Brick 1 x 4 with Holes"),
    ("32523", "Technic Beam 3 Thick"),
    ("3673", "Technic Pin"),
    ("3705", "Technic Axle 4"),
    ("3707", "Technic Axle 8"),
];

/// Every built-in part as (file name, description).
pub fn catalogue() -> Vec<(String, String)> {
    BASIC
        .iter()
        .map(|p| (format!("{}.dat", p.0), p.1.to_string()))
        .chain(TECHNIC.iter().map(|p| (format!("{}.dat", p.0), p.1.to_string())))
        .collect()
}

fn f(v: f32) -> String {
    crate::ldraw::fmt_num(v)
}

fn quad(s: &mut String, p: [[f32; 3]; 4]) {
    let _ = write!(s, "4 16");
    for v in p {
        let _ = write!(s, " {} {} {}", f(v[0]), f(v[1]), f(v[2]));
    }
    s.push('\n');
}

fn edge(s: &mut String, a: [f32; 3], b: [f32; 3]) {
    let _ = writeln!(s, "2 24 {} {} {} {} {} {}", f(a[0]), f(a[1]), f(a[2]), f(b[0]), f(b[1]), f(b[2]));
}

pub(crate) fn box_text(s: &mut String, x0: f32, x1: f32, y0: f32, y1: f32, z0: f32, z1: f32) {
    quad(s, [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]]);
    quad(s, [[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]]);
    quad(s, [[x0, y0, z0], [x0, y1, z0], [x1, y1, z0], [x1, y0, z0]]);
    quad(s, [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]]);
    quad(s, [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]]);
    quad(s, [[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]]);
    for (a, b) in [
        ([x0, y0, z0], [x1, y0, z0]), ([x1, y0, z0], [x1, y0, z1]), ([x1, y0, z1], [x0, y0, z1]), ([x0, y0, z1], [x0, y0, z0]),
        ([x0, y1, z0], [x1, y1, z0]), ([x1, y1, z0], [x1, y1, z1]), ([x1, y1, z1], [x0, y1, z1]), ([x0, y1, z1], [x0, y1, z0]),
        ([x0, y0, z0], [x0, y1, z0]), ([x1, y0, z0], [x1, y1, z0]), ([x1, y0, z1], [x1, y1, z1]), ([x0, y0, z1], [x0, y1, z1]),
    ] {
        edge(s, a, b);
    }
}

/// Cylinder around the Y axis from y0 to y1, optionally capped at y1.
pub(crate) fn cyl_text(s: &mut String, r: f32, y0: f32, y1: f32, segs: usize, cap: bool) {
    let pt = |i: usize, y: f32| {
        let a = i as f32 / segs as f32 * std::f32::consts::TAU;
        [r * a.cos(), y, r * a.sin()]
    };
    for i in 0..segs {
        let (a0, a1, b1, b0) = (pt(i, y0), pt(i + 1, y0), pt(i + 1, y1), pt(i, y1));
        quad(s, [a0, a1, b1, b0]);
        if cap {
            let _ = writeln!(s, "3 16 0 {} 0 {} {} {} {} {} {}", f(y1), f(b1[0]), f(b1[1]), f(b1[2]), f(b0[0]), f(b0[1]), f(b0[2]));
        }
        edge(s, a0, a1);
        edge(s, b0, b1);
    }
}

pub(crate) fn reference(s: &mut String, pos: [f32; 3], rows: [f32; 9], name: &str) {
    let _ = writeln!(
        s,
        "1 16 {} {} {} {} {} {} {} {} {} {} {} {} {}",
        f(pos[0]), f(pos[1]), f(pos[2]),
        f(rows[0]), f(rows[1]), f(rows[2]), f(rows[3]), f(rows[4]), f(rows[5]), f(rows[6]), f(rows[7]), f(rows[8]),
        name
    );
}

pub(crate) const ID: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
// Hole primitives start on a face and run inward along +Y (their point is on the face);
// pin and axle primitives run along -Y from their point, as in the LDraw library.
pub(crate) const INTO_FROM_POS_Z: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -1.0, 0.0];
pub(crate) const INTO_FROM_NEG_Z: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 1.0, 0.0];
const INTO_FROM_POS_Y: [f32; 9] = [1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, -1.0];
const PIN_TO_NEG_X: [f32; 9] = [0.0, 1.0, 0.0, 0.0, 0.0, -1.0, -1.0, 0.0, 0.0];
const PIN_TO_POS_X: [f32; 9] = [0.0, -1.0, 0.0, 0.0, 0.0, -1.0, 1.0, 0.0, 0.0];

pub(crate) fn header(s: &mut String, desc: &str, name: &str) {
    let _ = writeln!(s, "0 {desc}\n0 Name: {name}\n0 Author: built-in starter set\n0 BFC NOCERTIFY");
}

/// Brick/plate body with studs on top and stud3/stud4 tube markers underneath.
fn brick(s: &mut String, nz: i32, nx: i32, h: f32, studs: bool) {
    let (w, d) = (nx as f32 * 20.0, nz as f32 * 20.0);
    box_text(s, -w / 2.0, w / 2.0, 0.0, h, -d / 2.0, d / 2.0);
    if studs {
        for i in 0..nx {
            for k in 0..nz {
                reference(s, [-w / 2.0 + 10.0 + 20.0 * i as f32, 0.0, -d / 2.0 + 10.0 + 20.0 * k as f32], ID, "stud.dat");
            }
        }
    }
    if nx >= 2 && nz >= 2 {
        for i in 1..nx {
            for k in 1..nz {
                reference(s, [-w / 2.0 + 20.0 * i as f32, h, -d / 2.0 + 20.0 * k as f32], ID, "stud4.dat");
            }
        }
    } else if nx.max(nz) >= 2 {
        for i in 1..nx.max(nz) {
            let t = -(nx.max(nz) as f32) * 10.0 + 20.0 * i as f32;
            let p = if nx >= nz { [t, h, 0.0] } else { [0.0, h, t] };
            reference(s, p, ID, "stud3.dat");
        }
    }
}

pub fn part_text(name: &str) -> Option<String> {
    let base = name.strip_suffix(".dat")?;
    let mut s = String::new();
    match base {
        "stud" => {
            header(&mut s, "Stud", "stud.dat");
            cyl_text(&mut s, 6.0, 0.0, -4.0, 16, true);
        }
        "stud3" | "stud4" => {
            header(&mut s, "Stud Tube", name);
            let r = if base == "stud4" { 8.0 } else { 4.0 };
            cyl_text(&mut s, r, 0.0, -1.0, 8, false);
        }
        "peghole" => {
            header(&mut s, "Peg Hole", "peghole.dat");
            cyl_text(&mut s, 6.2, 0.0, 10.0, 16, false);
        }
        "connect" => {
            header(&mut s, "Technic Pin 1.0 Connector", "connect.dat");
            cyl_text(&mut s, 5.8, 0.0, -20.0, 16, true);
        }
        "axle" => {
            header(&mut s, "Technic Axle Segment", "axle.dat");
            // Like LDraw's own axle.dat: a 1 LDU cross section from y 0 to 1, stretched by parts.
            box_text(&mut s, -6.0, 6.0, 0.0, 1.0, -2.0, 2.0);
            box_text(&mut s, -2.0, 2.0, 0.0, 1.0, -6.0, 6.0);
        }
        _ => {
            if let Some(p) = BASIC.iter().find(|p| p.0.eq_ignore_ascii_case(base)) {
                header(&mut s, p.1, name);
                match p.4 {
                    Kind::Brick => brick(&mut s, p.2, p.3, 24.0, true),
                    Kind::Plate => brick(&mut s, p.2, p.3, 8.0, true),
                    Kind::Tile => brick(&mut s, p.2, p.3, 8.0, false),
                }
            } else if let Some(p) = TECHNIC.iter().find(|p| p.0 == base) {
                header(&mut s, p.1, name);
                match base {
                    "3700" | "3701" => {
                        let n = if base == "3700" { 2 } else { 4 };
                        brick(&mut s, 1, n, 24.0, true);
                        for i in 0..n - 1 {
                            let x = -(n as f32 - 2.0) * 10.0 + 20.0 * i as f32;
                            reference(&mut s, [x, 10.0, 10.0], INTO_FROM_POS_Z, "peghole.dat");
                            reference(&mut s, [x, 10.0, -10.0], INTO_FROM_NEG_Z, "peghole.dat");
                        }
                    }
                    "32523" => {
                        box_text(&mut s, -10.0, 10.0, -10.0, 10.0, -30.0, 30.0);
                        for z in [-20.0, 0.0, 20.0] {
                            reference(&mut s, [0.0, -10.0, z], ID, "peghole.dat");
                            reference(&mut s, [0.0, 10.0, z], INTO_FROM_POS_Y, "peghole.dat");
                        }
                    }
                    "3673" => {
                        reference(&mut s, [0.0, 0.0, 0.0], PIN_TO_NEG_X, "connect.dat");
                        reference(&mut s, [0.0, 0.0, 0.0], PIN_TO_POS_X, "connect.dat");
                    }
                    _ => {
                        // Axle 4 or 8 along X, one stretched axle.dat from end to end as LDraw's 3705 does.
                        let h = if base == "3707" { 80.0 } else { 40.0 };
                        reference(&mut s, [h, 0.0, 0.0], [0.0, -2.0 * h, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0], "axle.dat");
                    }
                }
            } else {
                return None;
            }
        }
    }
    Some(s)
}

/// Placeholder box for parts that aren't in any library.
pub fn box_tris(b: Aabb, g: &mut PartGeom) {
    let mut s = String::new();
    box_text(&mut s, b.min.x, b.max.x, b.min.y, b.max.y, b.min.z, b.max.z);
    for c in weldr::parse_raw(s.as_bytes()).unwrap_or_default() {
        match c {
            weldr::Command::Quad(q) => {
                let v = q.vertices.map(|p| crate::ldraw::v3(&p));
                g.tris.push(([v[0], v[1], v[2]], 16));
                g.tris.push(([v[0], v[2], v[3]], 16));
            }
            weldr::Command::Line(l) => g.edges.push(l.vertices.map(|p| crate::ldraw::v3(&p))),
            _ => {}
        }
    }
    let _ = Vec3::ZERO;
}

/// A small example house in four steps.
pub fn demo_model() -> String {
    let r0 = "1 0 0 0 1 0 0 0 1";
    let r90 = "0 0 1 0 1 0 -1 0 0";
    let line = |c: u32, x: i32, y: i32, z: i32, rot: &str, part: &str| format!("1 {c} {x} {y} {z} {rot} {part}\n");
    let mut s = String::from("0 Example House\n0 Name: Example House.ldr\n0 Author: BrickCraft\n");
    s += &line(2, 0, 0, 0, r0, "41539.dat");
    s += "0 STEP\n";
    for (x, z) in [(-40, -40), (40, -40), (-40, 40), (40, 40)] {
        s += &line(4, x, -24, z, r0, "3001.dat");
    }
    s += &line(1, 0, -24, 0, r0, "3003.dat");
    s += "0 STEP\n";
    s += &line(14, -60, -48, 0, r90, "3001.dat");
    s += &line(14, 60, -48, 0, r90, "3001.dat");
    s += &line(15, 0, -32, 0, r0, "3068b.dat");
    s += "0 STEP\n";
    s += &line(72, 0, -56, -40, r0, "3034.dat");
    s += &line(72, 0, -56, 40, r0, "3034.dat");
    s += "0 STEP\n";
    s
}
