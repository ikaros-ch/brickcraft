//! Flexible parts: cables, ribbed hoses, strings and rubber bands, bent between two points.
//! Each one is made as its own LDraw part (`bc-flex-<hash>.dat`, colour 16 so it takes the
//! colour it is placed in) and travels inside the model's .io like a Brick Creator part.
//! LDraw axes: y points down, so a sagging cable bends towards +y.

use glam::{Mat4, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexKind {
    /// A round electric cable (about 4 mm thick).
    Cable,
    /// A ribbed Technic hose.
    Hose,
    /// A thin string or thread.
    String,
    /// A rubber band or belt looped round two axles or pulleys.
    Band,
    /// A flat cable with an RJ11 plug on each end, run between two RJ11 sockets.
    Rj11,
}

/// How far a plug reaches into its socket and stands out of it (LDU).
const PLUG_IN: f32 = 24.0;
const PLUG_OUT: f32 = 6.0;

/// What every RJ11 cable's part file starts with. A palette may hold a straight one
/// (`bc-flex-rj11-cable.dat`): picking it starts the Flexible tool instead of placing it.
pub const RJ11_PREFIX: &str = "bc-flex-rj11-";

impl FlexKind {
    pub const ALL: [FlexKind; 5] = [FlexKind::Cable, FlexKind::Hose, FlexKind::String, FlexKind::Band, FlexKind::Rj11];

    pub fn label(self) -> &'static str {
        match self {
            FlexKind::Cable => "Cable",
            FlexKind::Hose => "Hose",
            FlexKind::String => "String",
            FlexKind::Band => "Rubber band",
            FlexKind::Rj11 => "RJ11 cable",
        }
    }

    /// The tube's radius (LDU).
    pub fn radius(self) -> f32 {
        match self {
            FlexKind::Cable => 5.0,
            FlexKind::Hose => 6.0,
            FlexKind::String => 1.2,
            FlexKind::Band => 1.6,
            FlexKind::Rj11 => 3.0,
        }
    }

    /// Whether it can run between these two connectors: an RJ11 cable needs two RJ11 sockets.
    pub fn check_ends(self, a: &crate::ldraw::Conn, b: &crate::ldraw::Conn) -> Result<(), String> {
        if self != FlexKind::Rj11 {
            return Ok(());
        }
        if !a.kind.rj11() || !b.kind.rj11() {
            return Err("An RJ11 cable runs between two RJ11 sockets".into());
        }
        if a.pos.distance(b.pos) < 1.0 {
            return Err("That is the socket the cable starts from; pick another one".into());
        }
        Ok(())
    }

    pub fn parse(s: &str) -> Option<FlexKind> {
        match s.to_lowercase().as_str() {
            "cable" | "wire" => Some(FlexKind::Cable),
            "hose" | "tube" => Some(FlexKind::Hose),
            "string" | "thread" | "rope" => Some(FlexKind::String),
            "band" | "rubber band" | "rubber_band" | "belt" => Some(FlexKind::Band),
            "rj11" | "rj11 cable" => Some(FlexKind::Rj11),
            _ => None,
        }
    }
}

/// What to bend: from `a` (leaving along `da`) to `b` (arriving against `db`), with `slack`
/// (0 = as straight as the ends allow, 1 = hangs well down). A band loops round `a` and `b`
/// (centres of the axles or pulleys, `da` their axis) with radii `ra` and `rb`.
#[derive(Clone, Copy, Debug)]
pub struct FlexSpec {
    pub kind: FlexKind,
    pub a: Vec3,
    pub da: Vec3,
    pub b: Vec3,
    pub db: Vec3,
    pub slack: f32,
    pub ra: f32,
    pub rb: f32,
}

/// The centre line (a closed loop for a band: the last point joins the first).
pub fn centre_line(s: &FlexSpec) -> Vec<Vec3> {
    if s.kind == FlexKind::Band {
        return band_loop(s);
    }
    let d = s.b - s.a;
    let len = d.length().max(1.0);
    // The ends leave along their connector's axis, turned to face the other end.
    let face = |dir: Vec3, towards: Vec3| {
        let dir = dir.normalize_or_zero();
        if dir == Vec3::ZERO { towards.normalize_or(Vec3::X) } else if dir.dot(towards) < 0.0 { -dir } else { dir }
    };
    let (ta, tb) = (face(s.da, d), face(s.db, -d));
    let k = len * 0.4;
    let sag = Vec3::Y * s.slack.clamp(0.0, 2.0) * len * 0.5;
    let (p0, p1, p2, p3) = if s.kind == FlexKind::Rj11 {
        // A plug only leaves its socket outwards, wherever the other end is. The stiff flat
        // cable takes up slack in a wider bend, not by hanging through the module's foot.
        let (ta, tb) = (s.da.normalize_or(d), s.db.normalize_or(-d));
        let (a, b) = (s.a + ta * PLUG_OUT, s.b + tb * PLUG_OUT);
        let k = (a.distance(b) * (0.35 + s.slack.clamp(0.0, 2.0) * 0.5)).max(30.0);
        (a, a + ta * k, b + tb * k, b)
    } else {
        (s.a, s.a + ta * k + sag, s.b + tb * k + sag, s.b)
    };
    let n = ((len / 3.0) as usize).clamp(16, 400);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            p0 * u * u * u + p1 * 3.0 * u * u * t + p2 * 3.0 * u * t * t + p3 * t * t * t
        })
        .collect()
}

/// A belt round two circles in the plane across the axis `da`: the back of the first circle,
/// a straight run, the front of the second, and back.
fn band_loop(s: &FlexSpec) -> Vec<Vec3> {
    let n = s.da.normalize_or(Vec3::Z);
    let d = s.b - s.a;
    let d = d - n * d.dot(n);
    let l = d.length().max(1e-3);
    let u = d / l;
    let v = n.cross(u);
    let (r1, r2) = (s.ra.max(0.5), s.rb.max(0.5));
    let phi = ((r1 - r2) / l).clamp(-0.99, 0.99).asin();
    let alpha = phi.cos().atan2(phi.sin());
    let at = |c: Vec3, r: f32, ang: f32| c + (u * ang.cos() + v * ang.sin()) * r;
    let steps = |r: f32, sweep: f32| ((r * sweep / 2.0) as usize).clamp(8, 160);
    let mut out = Vec::new();
    // First circle: from alpha round the far side to 2π - alpha.
    let (s1, e1) = (alpha, std::f32::consts::TAU - alpha);
    let k1 = steps(r1, e1 - s1);
    out.extend((0..=k1).map(|i| at(s.a, r1, s1 + (e1 - s1) * i as f32 / k1 as f32)));
    // Second circle: from -alpha round the near side to alpha.
    let (s2, e2) = (-alpha, alpha);
    let k2 = steps(r2, e2 - s2);
    out.extend((0..=k2).map(|i| at(s.b, r2, s2 + (e2 - s2) * i as f32 / k2 as f32)));
    out
}

/// The loop's or line's length (LDU).
pub fn length(points: &[Vec3], closed: bool) -> f32 {
    let open: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    if closed && points.len() > 1 { open + points[0].distance(points[points.len() - 1]) } else { open }
}

/// The tube round the centre line as triangles, with frames carried along the line so it
/// doesn't twist. A hose gets ribs (a ring every 4 LDU); open ends are capped.
pub fn tube(s: &FlexSpec) -> Vec<[Vec3; 3]> {
    let pts = centre_line(s);
    let closed = s.kind == FlexKind::Band;
    let sides = match s.kind {
        FlexKind::String | FlexKind::Band => 6,
        FlexKind::Cable | FlexKind::Rj11 => 10,
        FlexKind::Hose => 12,
    };
    let r0 = s.kind.radius();
    let m = pts.len();
    if m < 2 {
        return Vec::new();
    }
    let tangent = |i: usize| -> Vec3 {
        let (p, q) = if closed { (pts[(i + m - 1) % m], pts[(i + 1) % m]) } else { (pts[i.saturating_sub(1)], pts[(i + 1).min(m - 1)]) };
        (q - p).normalize_or(Vec3::X)
    };
    let flat = s.kind == FlexKind::Rj11;
    let mut normal = tangent(0).any_orthonormal_vector();
    if flat {
        normal = tangent(0).cross(Vec3::Y).normalize_or(normal);
    }
    let mut along = 0.0f32;
    let mut rings: Vec<Vec<Vec3>> = Vec::with_capacity(m);
    for i in 0..m {
        let t = tangent(i);
        normal = (normal - t * normal.dot(t)).normalize_or(t.any_orthonormal_vector());
        let bin = t.cross(normal);
        if i > 0 {
            along += pts[i].distance(pts[i - 1]);
        }
        let r = if s.kind == FlexKind::Hose { r0 * (1.0 + 0.1 * (along / 4.0 * std::f32::consts::TAU).cos()) } else { r0 };
        rings.push((0..sides).map(|k| {
            let a = k as f32 / sides as f32 * std::f32::consts::TAU;
            // A flat cable is twice as wide as it is thick.
            pts[i] + (normal * a.cos() * if flat { 2.0 } else { 1.0 } + bin * a.sin()) * r
        }).collect());
    }
    let mut tris = Vec::new();
    let segs = if closed { m } else { m - 1 };
    for i in 0..segs {
        let (ra, rb) = (&rings[i], &rings[(i + 1) % m]);
        for k in 0..sides {
            let k2 = (k + 1) % sides;
            tris.push([ra[k], rb[k], rb[k2]]);
            tris.push([ra[k], rb[k2], ra[k2]]);
        }
    }
    if !closed {
        for (ring, c) in [(&rings[0], pts[0]), (&rings[m - 1], pts[m - 1])] {
            for k in 0..sides {
                tris.push([c, ring[(k + 1) % sides], ring[k]]);
            }
        }
    }
    tris
}

/// The faces of an RJ11 cable's two plugs, each with its latch on top.
// ponytail: a connection has no roll, so a plug stands upright whatever way its module is
// rolled about the socket's axis; give Conn an up direction if that ever shows.
fn plugs(s: &FlexSpec) -> Vec<[Vec3; 4]> {
    let mut out = Vec::new();
    for (p, d) in [(s.a, s.da), (s.b, s.db)] {
        let d = d.normalize_or(Vec3::X);
        let side = d.cross(Vec3::Y).normalize_or(d.any_orthonormal_vector());
        let up = d.cross(side);
        for (w, lo, hi, back) in [(9.5, -9.5, 9.5, PLUG_IN), (4.0, 9.5, 14.0, PLUG_IN - 4.0)] {
            let at = |x: f32, y: f32, z: f32| p + side * x + up * y + d * z;
            let c = [at(-w, lo, -back), at(w, lo, -back), at(w, hi, -back), at(-w, hi, -back), at(-w, lo, PLUG_OUT), at(w, lo, PLUG_OUT), at(w, hi, PLUG_OUT), at(-w, hi, PLUG_OUT)];
            out.extend([[0, 1, 2, 3], [4, 7, 6, 5], [0, 4, 5, 1], [3, 2, 6, 7], [0, 3, 7, 4], [1, 5, 6, 2]].map(|f| f.map(|i: usize| c[i])));
        }
    }
    out
}

/// The part file for a flexible part placed at `s.a` (its points are relative to it): its
/// name, its bytes and its length in studs.
pub fn part_file(s: &FlexSpec) -> (String, Vec<u8>, f32) {
    let closed = s.kind == FlexKind::Band;
    let len = length(&centre_line(s), closed) / 20.0;
    let mut body = String::new();
    for t in tube(s) {
        let q = t.map(|p| p - s.a);
        body.push_str(&format!(
            "3 16 {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} {:.3}\n",
            q[0].x, q[0].y, q[0].z, q[1].x, q[1].y, q[1].z, q[2].x, q[2].y, q[2].z
        ));
    }
    let rj11 = s.kind == FlexKind::Rj11;
    if rj11 {
        // How it was bent, so it can be bent again when a module it plugs into moves.
        let (b, da, db) = (s.b - s.a, s.da, s.db);
        body.push_str(&format!("0 !BC_RJ11 {} {} {} {} {} {} {} {} {} {}\n", s.slack, da.x, da.y, da.z, b.x, b.y, b.z, db.x, db.y, db.z));
        for q in plugs(s) {
            let q = q.map(|p| p - s.a);
            // 47: clear plastic, whatever colour the cable is.
            body.push_str(&format!(
                "4 47 {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} {:.3}\n",
                q[0].x, q[0].y, q[0].z, q[1].x, q[1].y, q[1].z, q[2].x, q[2].y, q[2].z, q[3].x, q[3].y, q[3].z
            ));
        }
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in body.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    let name = format!("{}{h:016x}.dat", if rj11 { RJ11_PREFIX } else { "bc-flex-" });
    let desc = format!("Flexible {} {:.1} Studs", s.kind.label(), len);
    let text = format!("0 {desc}\n0 Name: {name}\n0 Author: BrickCraft\n0 !LDRAW_ORG Unofficial_Part\n0 BFC NOCERTIFY\n\n{body}");
    (name, text.into_bytes(), len)
}

/// Whether a part file is a flexible part BrickCraft made.
pub fn is_flex(name: &str) -> bool {
    name.to_lowercase().starts_with("bc-flex-")
}

/// Whether a part file is an RJ11 cable (the palette's straight one too).
pub fn is_rj11(name: &str) -> bool {
    name.to_lowercase().starts_with(RJ11_PREFIX)
}

/// How an RJ11 cable's part file was bent, placed by `m`.
pub fn rj11_spec(text: &str, m: &Mat4) -> Option<FlexSpec> {
    let line = text.lines().find_map(|l| l.trim().strip_prefix("0 !BC_RJ11 "))?;
    let f: Vec<f32> = line.split_whitespace().map(|v| v.parse().ok()).collect::<Option<_>>()?;
    let [slack, ax, ay, az, bx, by, bz, cx, cy, cz] = f[..] else { return None };
    let dir = |x, y, z| m.transform_vector3(Vec3::new(x, y, z)).normalize_or_zero();
    Some(FlexSpec {
        kind: FlexKind::Rj11,
        a: m.transform_point3(Vec3::ZERO),
        da: dir(ax, ay, az),
        b: m.transform_point3(Vec3::new(bx, by, bz)),
        db: dir(cx, cy, cz),
        slack,
        ra: 0.0,
        rb: 0.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(kind: FlexKind, slack: f32) -> FlexSpec {
        FlexSpec { kind, a: Vec3::ZERO, da: Vec3::X, b: Vec3::new(200.0, 0.0, 0.0), db: -Vec3::X, slack, ra: 10.0, rb: 20.0 }
    }

    #[test]
    fn a_cable_runs_from_end_to_end_and_sags_with_slack() {
        let tight = centre_line(&spec(FlexKind::Cable, 0.0));
        assert!(tight[0].distance(Vec3::ZERO) < 1e-3 && tight.last().unwrap().distance(Vec3::new(200.0, 0.0, 0.0)) < 1e-3);
        let low = |p: &[Vec3]| p.iter().map(|q| q.y).fold(f32::MIN, f32::max);
        assert!(low(&tight) < 1.0, "no slack, no sag");
        let loose = centre_line(&spec(FlexKind::Cable, 0.6));
        assert!(low(&loose) > 30.0, "slack hangs down (y down): {}", low(&loose));
        assert!(length(&loose, false) > length(&tight, false));
    }

    #[test]
    fn an_rj11_cable_leaves_its_sockets_outwards_and_remembers_its_bend() {
        // The far end lies behind the first socket: the cable still comes out of its mouth.
        let s = FlexSpec { da: -Vec3::X, db: Vec3::Z, ..spec(FlexKind::Rj11, 0.25) };
        let p = centre_line(&s);
        assert!((p[1] - p[0]).normalize().dot(-Vec3::X) > 0.9);
        let n = p.len();
        assert!((p[n - 2] - p[n - 1]).normalize().dot(Vec3::Z) > 0.9);
        let (name, bytes, _) = part_file(&s);
        assert!(is_flex(&name) && is_rj11(&name) && !is_rj11("bc-flex-0123.dat"));
        let t = rj11_spec(&String::from_utf8(bytes).unwrap(), &Mat4::from_translation(Vec3::splat(5.0))).unwrap();
        assert!(t.a.distance(Vec3::splat(5.0)) < 1e-3 && t.b.distance(s.b + Vec3::splat(5.0)) < 1e-3);
        assert!(t.da.distance(s.da) < 1e-3 && t.db.distance(s.db) < 1e-3 && t.slack == s.slack);
    }

    #[test]
    fn a_plugged_cable_follows_its_module_and_undo_brings_it_back() {
        use crate::ldraw::{world_conns, Conn, Library};
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.lib.put_virtual("led.dat", b"0 led\n0 !BC_CONN Rj11 0 -26 60 0 0 1\n4 16 -30 0 -60 30 0 -60 30 0 60 -30 0 60\n".to_vec());
        ed.add_part("led.dat", Mat4::IDENTITY, 15);
        ed.add_part("led.dat", Mat4::from_translation(Vec3::new(300.0, 0.0, 0.0)), 15);
        let socks = |ed: &mut crate::editor::Editor| -> Vec<(usize, Conn)> {
            let inst: Vec<_> = ed.instances.iter().filter(|i| !is_flex(&i.name)).cloned().collect();
            inst.iter().flat_map(|i| world_conns(&mut ed.lib, i).into_iter().map(|c| (i.line, c))).collect()
        };
        let c = socks(&mut ed);
        assert_eq!(c.len(), 2);
        let s = FlexSpec { kind: FlexKind::Rj11, a: c[0].1.pos, da: c[0].1.axis, b: c[1].1.pos, db: c[1].1.axis, slack: 0.25, ra: 0.0, rb: 0.0 };
        assert!(FlexKind::Rj11.check_ends(&c[0].1, &c[1].1).is_ok() && FlexKind::Rj11.check_ends(&c[0].1, &c[0].1).is_err());
        let cable = ed.add_flexible(&s, 0);
        let bend = |ed: &crate::editor::Editor| {
            let p = ed.doc.part(cable).unwrap();
            (p.name.clone(), rj11_spec(&String::from_utf8(ed.lib.read_file(&p.name).unwrap()).unwrap(), &p.m).unwrap())
        };
        let before = bend(&ed).0;
        // Turned and moved: the plug follows the socket's place and direction.
        ed.push_undo();
        ed.doc.part_mut(c[1].0).unwrap().m = Mat4::from_translation(Vec3::new(400.0, -48.0, 80.0)) * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2);
        ed.changed();
        let to = socks(&mut ed)[1].1;
        let (name, now) = bend(&ed);
        assert!(name != before && now.a.distance(s.a) < 1e-2);
        assert!(now.b.distance(to.pos) < 1e-2 && now.db.distance(to.axis) < 1e-3);
        ed.undo();
        assert_eq!(bend(&ed).0, before);
        // A cable the person pulled away stays where it was put.
        ed.push_undo();
        ed.doc.part_mut(cable).unwrap().m.w_axis.x += 50.0;
        ed.changed();
        ed.push_undo();
        ed.doc.part_mut(c[1].0).unwrap().m.w_axis.x += 50.0;
        ed.changed();
        assert_eq!(bend(&ed).0, before);
    }

    #[test]
    fn a_band_loops_round_both_pulleys() {
        let s = FlexSpec { da: Vec3::Z, ..spec(FlexKind::Band, 0.0) };
        let p = centre_line(&s);
        // Every point lies on one of the circles or the straight runs between them.
        assert!(p.iter().all(|q| q.z.abs() < 1e-3));
        let near_a = p.iter().filter(|q| (q.distance(s.a) - 10.0).abs() < 0.1).count();
        let near_b = p.iter().filter(|q| (q.distance(s.b) - 20.0).abs() < 0.1).count();
        assert!(near_a > 5 && near_b > 5);
        // Two straight runs (about 200 each) plus the arcs.
        let l = length(&p, true);
        assert!(l > 400.0 && l < 520.0, "{l}");
    }

    #[test]
    fn the_part_file_is_ldraw_and_named_by_its_shape() {
        let (name, bytes, len) = part_file(&spec(FlexKind::Hose, 0.3));
        let text = String::from_utf8(bytes).unwrap();
        assert!(is_flex(&name) && text.starts_with("0 Flexible Hose"));
        assert!(text.lines().filter(|l| l.starts_with("3 16 ")).count() > 100);
        assert!(len > 10.0);
        assert_eq!(part_file(&spec(FlexKind::Hose, 0.3)).0, name, "the same shape gets the same name");
        assert_ne!(part_file(&spec(FlexKind::Hose, 0.5)).0, name);
    }
}
