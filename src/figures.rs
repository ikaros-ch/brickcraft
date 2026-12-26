//! How minifigs and mini-dolls go together, for the parts of LDraw's library that Studio has no connection
//! file for: always so on a computer without Studio. LDraw draws every torso, leg, arm or cape in one and
//! the same place: a torso's neck stands on the origin, hips hang from it, a cape lies round the neck of the
//! torso with the same origin. So the name tells what a part is, and its size where its joints are.

use crate::ldraw::{Conn, ConnKind, PartGeom};
use glam::Vec3;

const UP: Vec3 = Vec3::NEG_Y;

/// A torso's neck, at the shoulders, and the hole of what goes on it: a head, armour, air tanks.
pub const NECK: [ConnKind; 2] = [ConnKind::Joint(0, 11), ConnKind::Joint(0, 10)];

// Studio's numbers for the pairs, the upper or inner half first.
const TORSO_HIPS: [ConnKind; 2] = [ConnKind::Joint(4, 138), ConnKind::Joint(4, 139)];
const HIPS_LEG: [ConnKind; 2] = [ConnKind::Joint(6, 7), ConnKind::Joint(6, 6)];
const TORSO_ARM: [ConnKind; 2] = [ConnKind::Joint(6, 10), ConnKind::Joint(6, 11)];
const TORSO_CAPE: [ConnKind; 2] = [ConnKind::Joint(4, 3), ConnKind::Joint(4, 2)];
const HIPS_TAIL: [ConnKind; 2] = [ConnKind::Joint(4, 1011), ConnKind::Joint(4, 1010)];
const HEAD_BEARD: [ConnKind; 2] = [ConnKind::Joint(6, 290), ConnKind::Joint(6, 291)];
const DOLL_WAIST: [ConnKind; 2] = [ConnKind::Joint(4, 9), ConnKind::Joint(4, 8)];
const DOLL_ARM: [ConnKind; 2] = [ConnKind::Joint(6, -177), ConnKind::Joint(6, -178)];
const DOLL_LEGS: [ConnKind; 2] = [ConnKind::Joint(6, -176), ConnKind::Joint(6, -175)];
const DOLL_LEGS_THIN: [ConnKind; 2] = [ConnKind::Joint(6, -179), ConnKind::Joint(6, -180)];

/// Whether a part belongs to a figure, by its name: Studio lists other round holes like a head's.
pub fn is_one(name: &str) -> bool {
    let name = name.to_lowercase();
    ["mini", "head", "torso", "armo", "figure"].iter().any(|w| name.contains(w))
}

/// Whether a joint is one of a figure's arms, legs or hands: made for one side only.
pub fn limb(kind: ConnKind) -> bool {
    matches!(kind, ConnKind::Joint(6, 6..=11 | -180..=-175))
}

/// The neck joint that a stud or an anti-stud of the same part stands for. A neck ends in a stud, 8 above the
/// shoulders, that takes a brick; a head goes down to the shoulders.
pub fn neck(conns: &[Conn], c: &Conn) -> Option<Conn> {
    let at = |j: &&Conn| {
        let (up, d) = (j.axis.normalize_or_zero(), c.pos - j.pos);
        NECK.contains(&j.kind) && (d - up * d.dot(up)).length() < 1.0 && (-1.0..9.0).contains(&d.dot(up))
    };
    conns.iter().filter(|_| matches!(c.kind, ConnKind::Stud | ConnKind::AntiStud)).find(at).copied()
}

/// Whether a part with this description is a figure's head, and whether it is something of a figure at all.
pub fn is_head(desc: &str) -> bool {
    let name = desc.trim_start_matches(['~', '=', '_', ' ']);
    name == "Minifig Head" || ["Minifig Head ", "Minifig Baby Head", "Minifig Mechanical Head", "Minifig Skeleton Head", "Figure Friends Head"].iter().any(|w| name.starts_with(w))
}

pub fn is_figure(desc: &str) -> bool {
    let name = desc.trim_start_matches(['~', '=', '_', ' ']);
    name.starts_with("Minifig") || name.starts_with("Figure ")
}

/// The joints of the figure part `g`, by its name and its size.
pub fn joints(g: &PartGeom) -> Vec<Conn> {
    let Some(b) = g.body else { return vec![] };
    let mut out = Vec::new();
    let mut add = |kind: ConnKind, pos: Vec3, axis: Vec3| out.push(Conn { kind, pos, axis, lo: 0.0, hi: 0.0 });
    let v = Vec3::new;
    let near = |a: f32, b: f32, by: f32| (a - b).abs() <= by;
    let has = |w: &str| g.desc.contains(w);
    let name = g.desc.trim_start_matches(['~', '=', '_', ' ']);
    let is = |start: &str| name.starts_with(start);
    if is("Minifig Torso") && near(b.min.y, -13.0, 2.0) {
        // The neck a head is pushed on, and the ledges beside it that carry a cape or air tanks.
        add(ConnKind::Stud, v(0.0, -8.0, 0.0), UP);
        add(NECK[0], Vec3::ZERO, UP);
        for side in [-1.0, 1.0] {
            add(TORSO_CAPE[0], v(7.5 * side, 0.0, 0.0), UP);
        }
        // (arms that are drawn with it reach further out, and lower than a short torso)
        let arms = has("Arm") || b.max.x > 24.0;
        for side in [-1.0, 1.0] {
            if !arms {
                // An arm lies along the torso's slanting side: LDraw's figures all have it at 15.552, 9, turned so.
                let slant = v(-0.985 * side, 0.17, 0.0);
                add(TORSO_ARM[0], v(15.552 * side, 9.0, 0.0) + slant, slant);
            }
            let end = if arms && !has("Long") { 32.0 } else { b.max.y };
            if near(end, 32.0, 2.5) || near(end, 48.0, 1.0) {
                add(TORSO_HIPS[0], v(12.5 * side, end, 0.0), UP);
            }
        }
    } else if is("Minifig Hips") && near(b.min.y, -11.0, 1.0) {
        add(HIPS_TAIL[0], Vec3::ZERO, UP);
        for side in [-1.0, 1.0] {
            add(TORSO_HIPS[1], v(12.5 * side, 0.0, 0.0), UP);
            // Without legs of their own they are 21 high below the torso.
            if b.max.y < 22.0 {
                add(HIPS_LEG[0], v(4.0 * side, 12.0, 0.0), Vec3::X * side);
            }
        }
    } else if is("Minifig Leg ") && near(b.min.y, -8.8, 1.0) {
        let side = b.center().x.signum();
        add(HIPS_LEG[1], v(4.0 * side, 0.0, 0.0), Vec3::X * side);
        // A foot as long as a stud is wide stands on one.
        if near(b.max.y, 28.0, 0.5) && near(b.max.z - b.min.z, 20.0, 1.0) {
            add(ConnKind::AntiStud, v(10.0 * side, b.max.y, b.center().z), Vec3::Y);
        }
    } else if is("Minifig Arm ") && near(b.max.x.min(-b.min.x), 7.0, 0.6) {
        // The shoulder's end is 7 from the origin, the hand further out on the other side.
        let side = if b.max.x > -b.min.x { -1.0 } else { 1.0 };
        add(TORSO_ARM[1], v(side, 0.0, 0.0), Vec3::X * side);
    } else if is("Minifig Tail") || is("Minifig Skirt") || is("Minifig Utility Belt") {
        add(HIPS_TAIL[1], Vec3::ZERO, UP);
    } else if is("Minifig Head ") && g.conns.iter().any(|c| c.kind == ConnKind::PinHole && c.axis.y.abs() > 0.99 && c.covers(v(0.0, 22.0, 0.0), UP)) {
        add(HEAD_BEARD[0], v(0.0, 22.5, 0.0), UP);
        add(NECK[1], v(0.0, 24.0, 0.0), UP);
    } else if ["Minifig Beard", "Minifig Moustache", "Minifig Bandana", "Minifig Hair Beard"].iter().any(|w| is(w)) {
        // It hangs round the neck, under the head: a head stands 24 above the torso.
        add(HEAD_BEARD[1], v(0.0, -1.5, 0.0), UP);
    } else if is("Minifig") || is("Figure ") && !is("Figure Friends") {
        // Whatever has a hole for the neck that is open above lies on the shoulders.
        let hole = |c: &Conn| c.kind == ConnKind::AntiStud && c.pos.length() < 4.1 && c.pos.y.abs() > c.pos.length() - 0.1 || c.kind == ConnKind::PinHole && c.covers(Vec3::ZERO, UP);
        if g.conns.iter().any(hole) && g.face_at(v(0.13, 1.0, 0.07), UP).is_none() {
            add(NECK[1], Vec3::ZERO, UP);
            for side in [-1.0, 1.0] {
                add(TORSO_CAPE[1], v(7.5 * side, 0.0, 0.0), UP);
            }
        }
    } else if is("Figure Friends") {
        let female = b.max.x < 12.0;
        if has("Torso") {
            // The socket at the waist is 4.3 deep; a torso with arms is drawn round it instead of its shoulders.
            if has("Arm") || has("Limb") || b.max.x > 20.0 {
                add(DOLL_WAIST[0], v(0.0, 0.7, 3.0), UP);
            } else {
                add(DOLL_WAIST[0], v(0.0, b.max.y - 4.3, -0.8), UP);
                for side in [-1.0, 1.0] {
                    add(DOLL_ARM[0], v(if female { 10.0 } else { 11.5 } * side, 0.0, 0.0), Vec3::X * -side);
                }
            }
        } else if has(" Arm") {
            let side = if b.max.x > -b.min.x { -1.0 } else { 1.0 };
            add(DOLL_ARM[1], v(side, 0.0, 0.0), Vec3::X * side);
        } else if has("Hips") || has("Skirt Long") {
            // The peg at the waist: 4.3 from its top.
            let top: Vec<Vec3> = g.tris.iter().flat_map(|t| t.0).filter(|p| p.y < b.min.y + 0.3).collect();
            let z = top.iter().map(|p| p.z).sum::<f32>() / top.len().max(1) as f32;
            add(DOLL_WAIST[1], v(0.0, b.min.y + 4.3, z), UP);
            if b.max.y > 5.0 {
                add(if has("Thin") { DOLL_LEGS_THIN } else { DOLL_LEGS }[0], Vec3::ZERO, Vec3::X);
            }
        } else if has("Legs") {
            let (pair, y) = if has("Thin") { (DOLL_LEGS_THIN, -46.4) } else { (DOLL_LEGS, -47.5) };
            add(pair[1], v(0.0, y, 2.7), Vec3::X);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::tests::{block, part};

    /// Where `b` lies when its joint of one half of `pair` is on `a`'s of the other half, on the side `side`.
    fn put(a: &PartGeom, b: &PartGeom, pair: [ConnKind; 2], side: f32) -> Vec3 {
        let at = |g: &PartGeom, kind: ConnKind| g.conns.iter().find(|c| c.kind == kind && c.pos.x * side >= 0.0).unwrap_or_else(|| panic!("{kind:?} {}", g.desc)).pos;
        at(a, pair[0]) - at(b, pair[1])
    }

    /// Boxes as large as LDraw's parts, with their names. Hips hang 32 below a torso's origin and legs 12
    /// below theirs, as LDraw's own minifigs are put together.
    #[test]
    fn a_minifig_goes_together() {
        let torso = part("Minifig Torso", &block([-19.0, -12.0, -10.0], [19.0, 32.0, 10.0]), &[]);
        let hips = part("Minifig Hips", &block([-18.0, -11.0, -10.0], [18.0, 20.8, 10.0]), &[]);
        let leg = part("Minifig Leg Right", &block([-19.2, -8.8, -11.2], [-1.2, 28.0, 8.8]), &[]);
        let arm = part("Minifig Arm Right", &block([-10.1, -6.5, -13.4], [7.0, 22.4, 6.5]), &[]);
        assert_eq!(put(&torso, &hips, TORSO_HIPS, 1.0), Vec3::new(0.0, 32.0, 0.0));
        assert_eq!(put(&hips, &leg, HIPS_LEG, -1.0), Vec3::new(0.0, 12.0, 0.0));
        // It stands on a stud, in the middle of its foot. A pointed one doesn't.
        let foot = |g: &PartGeom| g.conns.iter().filter(|c| c.kind == ConnKind::AntiStud && c.axis.y > 0.9).map(|c| c.pos).collect::<Vec<_>>();
        assert!(matches!(foot(&leg)[..], [p] if p.distance(Vec3::new(-10.0, 28.0, -1.2)) < 0.01), "{:?}", foot(&leg));
        let peg = part("Minifig Leg Wooden", &block([1.2, -8.8, -6.0], [15.0, 28.0, 6.0]), &[]);
        assert!(foot(&peg).is_empty());
        // The arm's joint lies 1 from its origin, along the joint.
        let shoulder = |g: &PartGeom, kind: ConnKind| *g.conns.iter().find(|c| c.kind == kind && c.axis.x > 0.0).unwrap();
        let (on, of) = (shoulder(&torso, TORSO_ARM[0]), shoulder(&arm, TORSO_ARM[1]));
        assert_eq!((of.pos, of.axis), (Vec3::X, Vec3::X));
        assert!((on.pos - on.axis).distance(Vec3::new(-15.552, 9.0, 0.0)) < 0.1);
        assert!(torso.conns.iter().any(|c| c.kind == ConnKind::Stud && c.pos.y == -8.0));
        let beard = part("Minifig Beard Short", &block([-13.0, -14.0, -14.0], [13.0, 10.0, 9.0]), &[]);
        assert!(beard.conns.iter().any(|c| c.kind == HEAD_BEARD[1]));
        // The stud on top of the neck stands for the neck, the one on a head doesn't.
        let stud = |y: f32| Conn { kind: ConnKind::Stud, pos: Vec3::Y * y, axis: UP, lo: 0.0, hi: 0.0 };
        assert_eq!(neck(&torso.conns, &stud(-8.0)).map(|c| c.pos), Some(Vec3::ZERO));
        assert!(neck(&torso.conns, &stud(-32.0)).is_none());
        assert!([HIPS_LEG, TORSO_ARM, DOLL_ARM, DOLL_LEGS, DOLL_LEGS_THIN].iter().flatten().all(|k| limb(*k)) && !limb(HEAD_BEARD[0]));
        for p in [NECK, TORSO_HIPS, HIPS_LEG, TORSO_ARM, TORSO_CAPE, HIPS_TAIL, HEAD_BEARD, DOLL_WAIST, DOLL_ARM, DOLL_LEGS, DOLL_LEGS_THIN] {
            assert!(p[0].mates(p[1]), "{p:?}");
        }
    }
}
