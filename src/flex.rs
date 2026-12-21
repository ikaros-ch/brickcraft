//! Flexible parts: cables, ribbed hoses, strings and rubber bands, bent between two points.
//! Each one is made as its own LDraw part (`bc-flex-<hash>.dat`, colour 16 so it takes the
//! colour it is placed in) and travels inside the model's .io like a Brick Creator part.
//! LDraw axes: y points down, so a sagging cable bends towards +y.

use glam::Vec3;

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
}

impl FlexKind {
    pub const ALL: [FlexKind; 4] = [FlexKind::Cable, FlexKind::Hose, FlexKind::String, FlexKind::Band];

    pub fn label(self) -> &'static str {
        match self {
            FlexKind::Cable => "Cable",
            FlexKind::Hose => "Hose",
            FlexKind::String => "String",
            FlexKind::Band => "Rubber band",
        }
    }

    /// The tube's radius (LDU).
    pub fn radius(self) -> f32 {
        match self {
            FlexKind::Cable => 5.0,
            FlexKind::Hose => 6.0,
            FlexKind::String => 1.2,
            FlexKind::Band => 1.6,
        }
    }

    pub fn parse(s: &str) -> Option<FlexKind> {
        match s.to_lowercase().as_str() {
            "cable" | "wire" => Some(FlexKind::Cable),
            "hose" | "tube" => Some(FlexKind::Hose),
            "string" | "thread" | "rope" => Some(FlexKind::String),
            "band" | "rubber band" | "rubber_band" | "belt" => Some(FlexKind::Band),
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
    let (p0, p1, p2, p3) = (s.a, s.a + ta * k + sag, s.b + tb * k + sag, s.b);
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
        FlexKind::Cable => 10,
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
    let mut normal = tangent(0).any_orthonormal_vector();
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
            pts[i] + (normal * a.cos() + bin * a.sin()) * r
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
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in body.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    let name = format!("bc-flex-{h:016x}.dat");
    let desc = format!("Flexible {} {:.1} Studs", s.kind.label(), len);
    let text = format!("0 {desc}\n0 Name: {name}\n0 Author: BrickCraft\n0 !LDRAW_ORG Unofficial_Part\n0 BFC NOCERTIFY\n\n{body}");
    (name, text.into_bytes(), len)
}

/// Whether a part file is a flexible part BrickCraft made.
pub fn is_flex(name: &str) -> bool {
    name.to_lowercase().starts_with("bc-flex-")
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
