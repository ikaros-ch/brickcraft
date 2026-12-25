//! Rods, bores and balls read from the round pieces a part is drawn with, for the parts of LDraw's library
//! that Studio has no connection file for: always so on a computer without Studio. LDraw draws a round wall
//! in one piece or in several (`3-8cyli`, `1-4cylo`...), so the pieces round one line are counted together.

use crate::ldraw::{Conn, ConnKind, PartGeom};
use glam::{Mat4, Vec3};

/// The radius of a bar, and of the two sizes of balls: a towball's, and that of the constraction figures.
const BAR: f32 = 4.0;
const TOWBALL: f32 = 8.0;
const BIG_BALL: f32 = 12.8;
/// Studio's numbers for the two sizes: the ball's. Its socket's is one lower.
const BALLS: [(f32, ConnKind); 2] = [(TOWBALL, ConnKind::Joint(1, 3)), (BIG_BALL, ConnKind::Joint(1, 5))];

/// One round piece: a cylinder's wall from `at` along `along`, or a sphere's (no `along`) round `at`.
#[derive(Clone, Copy, Debug)]
pub struct Round {
    at: Vec3,
    along: Option<Vec3>,
    radius: f32,
    /// How much of the way round it goes, or of the whole sphere.
    share: f32,
    /// Whether it is seen from inside, like the wall of a bore.
    inside: bool,
}

/// What the library piece `file` placed by `m` draws, when it is round.
pub fn of_piece(file: &str, m: &Mat4, inside: bool) -> Option<Round> {
    let base = file.rsplit('/').next().unwrap_or(file).trim_end_matches(".dat");
    let sides = [m.x_axis, m.y_axis, m.z_axis].map(|a| a.truncate());
    let [x, y, z] = sides.map(|a| a.length());
    // The ball of LDraw's Technic axle ends, cut for the cross in it.
    if base == "axlesphe" {
        return Some(Round { at: m.w_axis.truncate(), along: None, radius: BIG_BALL, share: 1.0, inside });
    }
    let kind = base.trim_start_matches(|c: char| c.is_ascii_digit() || c == '-');
    let (part, of) = base[..base.len() - kind.len()].split_once('-')?;
    let share = part.parse::<f32>().ok()? / of.parse::<f32>().ok().filter(|n| *n > 0.0)?;
    if (x - z).abs() > 0.1 || x < 0.1 {
        return None;
    }
    let along = match kind {
        "cyli" | "cylo" | "cylc" | "cylc2" | "cylc3" if y > 0.05 => Some(sides[1]),
        "sphe" | "sphc" if (x - y).abs() < 0.1 => None,
        _ => return None,
    };
    Some(Round { at: m.w_axis.truncate(), along, radius: x, share, inside })
}

/// The stretches where the walls of radius `radius` round one line go at least `share` of the way round.
fn stretches(rounds: &[Round], radius: f32, inside: bool, share: f32) -> Vec<Conn> {
    // The walls by the line they lie round: a point of it, its way, and from where to where with how much.
    type Line = (Vec3, Vec3, Vec<(f32, f32, f32)>);
    let mut lines: Vec<Line> = Vec::new();
    for r in rounds.iter().filter(|r| r.inside == inside && (r.radius - radius).abs() < 0.15) {
        let Some(along) = r.along else { continue };
        let axis = along.normalize();
        let on = |l: &Line| l.1.dot(axis).abs() > 0.999 && (r.at - l.0).cross(l.1).length() < 0.2;
        let n = lines.iter().position(on).unwrap_or_else(|| {
            lines.push((r.at, axis, Vec::new()));
            lines.len() - 1
        });
        let l = &mut lines[n];
        let [a, b] = [r.at, r.at + along].map(|p| (p - l.0).dot(l.1));
        l.2.push((a.min(b), a.max(b), r.share));
    }
    let mut out = Vec::new();
    for (at, axis, walls) in lines {
        let mut cuts: Vec<f32> = walls.iter().flat_map(|w| [w.0, w.1]).collect();
        cuts.sort_by(f32::total_cmp);
        let mut held: Option<(f32, f32)> = None;
        let mut close = |h: Option<(f32, f32)>| out.extend(h.map(|(a, b)| Conn { kind: ConnKind::Bar, pos: at + axis * a, axis, lo: 0.0, hi: b - a }));
        for c in cuts.windows(2).filter(|c| c[1] - c[0] > 0.02) {
            let mid = (c[0] + c[1]) / 2.0;
            let round: f32 = walls.iter().filter(|w| w.0 < mid && w.1 > mid).map(|w| w.2).sum();
            if round < share - 0.01 {
                continue;
            }
            // A groove or a ring in between doesn't end it.
            match &mut held {
                Some(h) if c[0] - h.1 < 1.5 => h.1 = c[1],
                _ => close(held.replace((c[0], c[1]))),
            }
        }
        close(held);
    }
    out
}

/// The rods that clips and hands hold, and the bores a bar goes into.
pub fn bars(g: &PartGeom, rounds: &[Round]) -> Vec<Conn> {
    let mut out: Vec<Conn> = stretches(rounds, BAR, false, 0.6).into_iter().filter(|c| c.hi > 5.9).collect();
    for c in stretches(rounds, BAR, true, 0.9).into_iter().filter(|c| c.hi > 3.4) {
        // It opens at one end at least, and nothing is in it.
        let mid = c.pos + c.axis * (c.hi / 2.0) + c.axis.any_orthonormal_vector() * 0.3;
        let free = |d: Vec3| g.face_at(mid, d).map_or(f32::MAX, |f| f.0) > c.hi / 2.0 + 8.0;
        if free(c.axis) || free(-c.axis) {
            out.push(Conn { kind: ConnKind::Clip, ..c });
        }
    }
    out
}

/// The hole of a small wheel that turns on a wheel pin: 10 long, open where the pin goes in and wider at
/// its other end, where the pin's lip springs out. The joint lies in its middle and points in.
pub fn hub(g: &PartGeom, rounds: &[Round]) -> Vec<Conn> {
    if !g.desc.contains("Wheel") {
        return vec![];
    }
    // (some have notches that make room for the lip on its way)
    let holes = stretches(rounds, BAR, true, 0.45).into_iter().filter(|c| (9.4..10.6).contains(&c.hi));
    let to_joint = |c: Conn| {
        let mid = c.pos + c.axis * (c.hi / 2.0);
        // How far the part goes on beyond either end, beside the hole.
        let beyond = |d: Vec3| g.tris.iter().flat_map(|t| t.0).filter(|p| (*p - mid).cross(d).length() < 8.0).map(|p| (p - mid).dot(d)).fold(0.0, f32::max);
        let axis = if beyond(c.axis) > beyond(-c.axis) { c.axis } else { -c.axis };
        Conn { kind: ConnKind::Joint(6, 2), pos: mid, axis, lo: 0.0, hi: 0.0 }
    };
    holes.map(to_joint).collect()
}

/// The balls of joints: at least half a sphere of a ball's size, seen from outside.
pub fn balls(rounds: &[Round]) -> Vec<Conn> {
    let mut out = Vec::new();
    for (radius, kind) in BALLS {
        let mut seen: Vec<(Vec3, f32)> = Vec::new();
        for r in rounds.iter().filter(|r| r.along.is_none() && !r.inside && (r.radius - radius).abs() < 0.3) {
            match seen.iter_mut().find(|s| s.0.distance(r.at) < 0.3) {
                Some(s) => s.1 += r.share,
                None => seen.push((r.at, r.share)),
            }
        }
        out.extend(seen.iter().filter(|s| s.1 > 0.49).map(|s| Conn { kind, pos: s.0, axis: Vec3::NEG_Y, lo: 0.0, hi: 0.0 }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::tests::{block, part};

    /// A round wall of radius `r` along z from `at`, `long` long, turned by `turn` quarters; from outside or inside.
    fn wall(piece: &str, r: f32, at: [f32; 3], long: f32, turn: f32, inside: bool) -> String {
        let (s, c) = (turn * std::f32::consts::FRAC_PI_2).sin_cos();
        let [x, y, z] = at;
        let line = format!("1 16 {x} {y} {z} {} 0 {} {} 0 {} 0 {long} 0 {piece}.dat\n", r * c, -r * s, r * s, r * c);
        if inside { "0 BFC INVERTNEXT\n".to_string() + &line } else { line }
    }

    fn of(name: &str, body: String, pieces: &[&str], kind: ConnKind) -> Vec<Conn> {
        part(name, &("0 BFC CERTIFY CCW\n".to_string() + &body), pieces).conns.iter().filter(|c| c.kind == kind).copied().collect()
    }

    #[test]
    fn a_round_rod_is_a_bar_however_many_pieces_draw_it() {
        let halves = |long: f32| wall("2-4cyli", 4.0, [0.0; 3], long, 0.0, false) + &wall("2-4cyli", 4.0, [0.0; 3], long, 2.0, false);
        let bars = of("rod", halves(20.0), &["2-4cyli"], ConnKind::Bar);
        assert_eq!(bars.len(), 1);
        assert!((bars[0].hi - bars[0].lo - 20.0).abs() < 0.1, "{bars:?}");
        // A short one is a knob, and a quarter of one a rounded edge.
        assert!(of("knob", halves(4.0), &["2-4cyli"], ConnKind::Bar).is_empty());
        assert!(of("edge", wall("1-4cyli", 4.0, [0.0; 3], 20.0, 0.0, false), &["1-4cyli"], ConnKind::Bar).is_empty());
    }

    #[test]
    fn a_bar_goes_into_a_bore_that_is_open() {
        let bore = wall("4-4cyli", 4.0, [0.0; 3], 12.0, 0.0, true);
        assert_eq!(of("bore", bore.clone(), &["4-4cyli"], ConnKind::Clip).len(), 1);
        let lid = |z: f32| block([-6.0, -6.0, z], [6.0, 6.0, z + 1.0]);
        assert_eq!(of("deep", bore.clone() + &lid(12.0), &["4-4cyli"], ConnKind::Clip).len(), 1);
        assert!(of("shut", bore + &lid(12.0) + &lid(-1.0), &["4-4cyli"], ConnKind::Clip).is_empty());
    }

    #[test]
    fn a_ball_is_half_a_sphere_at_least() {
        let eighth = |r: f32, x: f32, y: f32, z: f32| format!("1 16 0 0 0 {} 0 0 0 {} 0 0 0 {} 1-8sphe.dat\n", r * x, r * y, r * z);
        let ball = |r: f32| [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)].map(|(x, y)| eighth(r, x, y, 1.0) + &eighth(r, x, y, -1.0)).concat();
        assert_eq!(of("ball", ball(8.0), &["1-8sphe"], ConnKind::Joint(1, 3)).len(), 1);
        assert_eq!(of("large", ball(12.8), &["1-8sphe"], ConnKind::Joint(1, 5)).len(), 1);
        assert!(of("corner", eighth(8.0, 1.0, 1.0, 1.0) + &eighth(8.0, 1.0, 1.0, -1.0), &["1-8sphe"], ConnKind::Joint(1, 3)).is_empty());
    }

    /// The hole is open at z 8 and its other end is inside the wheel: the pin comes from there.
    #[test]
    fn a_small_wheel_has_a_hole_for_a_wheel_pin() {
        let hole = wall("4-4cyli", 4.0, [0.0, 0.0, -2.0], 10.0, 0.0, true) + &wall("4-4cyli", 6.0, [0.0, 0.0, -8.0], 6.0, 0.0, true);
        let hubs = of("Wheel", hole.clone(), &["4-4cyli"], ConnKind::Joint(6, 2));
        assert_eq!(hubs.len(), 1);
        assert!(hubs[0].pos.distance(Vec3::new(0.0, 0.0, 3.0)) < 0.1 && hubs[0].axis.z < -0.99, "{hubs:?}");
        assert!(of("Sleeve", hole, &["4-4cyli"], ConnKind::Joint(6, 2)).is_empty());
    }
}
