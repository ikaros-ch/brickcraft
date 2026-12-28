//! Where a tyre goes on a rim, worked out from their shapes: neither LDraw nor Studio lists it. A tyre is
//! drawn as its rim's negative, so both have one seat: the stretch the rim fills, with its middle, its
//! width, and how far from the axis the rim's edge lies at either end.

use crate::ldraw::{is_tyre, Conn, ConnKind, PartGeom};
use glam::{Quat, Vec2, Vec3};

/// A part is looked at every so many units along its axis, and in so many directions round it.
const STEP: f32 = 0.5;
const ROUND: usize = 24;
/// Seats fit when their edges are this much alike (7 %: a tyre is drawn a little tighter than its rim) and
/// their widths this near: a tyre for a 14 mm wide rim doesn't go on one of 20 mm.
const ALIKE: f32 = 0.07;
const WIDTH: f32 = 6.0;
/// What is narrower than this is an insert for a wheel.
const NARROWEST: f32 = 7.9;

/// A seat along a part's axis: its middle from the middle of the part, its width, and the radius of the rim's
/// edge at the end the axis comes from and at the end it leads to.
#[derive(Clone, Copy, Debug)]
struct Seat {
    mid: f32,
    width: f32,
    edge: [f32; 2],
}

/// Which ways round a tyre goes on a rim (the radii at either end and the width, in tenths): with the two
/// axes alike, and with them opposite. `None`: its size is another.
pub fn ways((a, w): ([u16; 2], u16), (b, v): ([u16; 2], u16)) -> Option<[bool; 2]> {
    let alike = |x: u16, y: u16| (f32::from(x) / f32::from(y)).ln().abs() <= ALIKE;
    let ways = [alike(a[0], b[0]) && alike(a[1], b[1]), alike(a[0], b[1]) && alike(a[1], b[0])];
    (f32::from(w.abs_diff(v)) <= WIDTH * 10.0 && ways != [false; 2]).then_some(ways)
}

/// The turn that brings a part onto another by their connections `x` and `y`, which then point at each other.
/// A tyre lies the way round that is nearer, or the only way it goes on.
pub fn turn(x: &Conn, y: &Conn) -> Quat {
    let (a, b) = (x.axis.normalize(), y.axis.normalize());
    let alike = match x.kind.tyre_ways(y.kind) {
        Some([true, true]) => a.dot(b) >= 0.0,
        Some([alike, _]) => alike,
        None => false,
    };
    Quat::from_rotation_arc(a, if alike { b } else { -b })
}

/// Studio lists some tyres and their rims by an axis across the wheel's: those joints get the wheel's own.
pub fn along(conns: &mut [Conn], seat: &Conn) {
    for c in conns.iter_mut().filter(|c| matches!(c.kind, ConnKind::Joint(4, _)) && c.pos.distance(seat.pos) < 5.0) {
        if c.axis.normalize().dot(seat.axis).abs() < 0.1 {
            c.axis = seat.axis;
        }
    }
}

/// The seat of a tyre, or of a wheel without its tyre, by the part's name and shape.
pub fn seat(name: &str, g: &PartGeom) -> Option<Conn> {
    let tyre = is_tyre(&g.desc);
    let known = known(name);
    if !tyre && !bare_wheel(&g.desc) && known.is_none() {
        return None;
    }
    let looks = (0..3).filter_map(|k| Some((k, Profile::new(g, k)?)));
    let (k, p) = looks.max_by(|a, b| if tyre { a.1.hole().total_cmp(&b.1.hole()) } else { a.1.roundness().total_cmp(&b.1.roundness()) })?;
    let s = match known {
        Some(s) => s,
        // (a wheel's axle hole is no tyre's inside)
        None if tyre => inside(&p.inner).filter(|_| p.hole() > 5.0)?,
        None => outside(&p.outer).filter(|s| s.width >= NARROWEST)?,
    };
    let tenths = |v: f32| (v * 10.0).round() as u16;
    let (edge, width) = (s.edge.map(tenths), tenths(s.width));
    let axis = Vec3::AXES[k];
    let kind = if tyre { ConnKind::Tyre(edge, width) } else { ConnKind::Rim(edge, width) };
    Some(Conn { kind, pos: g.bbox().center() + axis * s.mid, axis, lo: 0.0, hi: 0.0 })
}

/// Whether a part is a wheel by its name, without a tyre on it or tread of its own.
/// Where the wheels go in a rubber tread.
pub fn in_tread(t: &'static crate::motion::engine::Loop) -> impl Iterator<Item = Conn> {
    let [edge, wide] = t.rims.unwrap_or_default().map(|v| (v * 10.0).round() as u16);
    let kind = ConnKind::Tyre([edge; 2], wide);
    t.wheels.iter().map(move |w| Conn { kind, pos: Vec3::new(w.x, w.y, (t.z[0] + t.z[1]) / 2.0), axis: Vec3::Z, lo: 0.0, hi: 0.0 })
}

fn bare_wheel(desc: &str) -> bool {
    let d = desc.trim_start_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let wheel = ["wheel ", "rim ", "technic wedge belt wheel"].iter().any(|n| d.starts_with(n)) && !d.starts_with("wheel cover");
    wheel && !d.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "tyre" | "tyres" | "tire" | "tires" | "tread" | "treads" | "hard" | "rubber" | "spikes"))
}

/// Seats the shape doesn't tell, measured on LDraw's ready-made wheels.
fn known(name: &str) -> Option<Seat> {
    let (mid, width, edge) = match name {
        // A tyre stretched over a larger rim.
        "2346" => (4.5, 18.0, [21.9, 21.9]),
        // Older libraries, Studio's too, draw this one wider than its rim.
        "32076" => (0.0, 35.0, [74.0, 74.0]),
        // Its rim is wider at one end, without a groove between.
        "2696" => (0.0, 32.0, [38.0, 32.0]),
        // Rims with a wider lip in front of the edge, and one whose edge goes on up.
        "37383" | "37383p01" | "68577" => (4.0, 104.0, [78.0, 78.0]),
        "32197" => (0.0, 74.0, [76.0, 76.0]),
        // The sprockets of one-piece treads, which grip them at their full width.
        "32007" | "32089" => (0.0, 50.0, [30.0, 30.0]),
        // A minifig's bicycle: both are only a few units wide.
        "4720" | "2807" => (0.0, 5.0, [18.0, 18.0]),
        // Train wheels: the tyre lies beside the flange.
        "867" => (-7.0, 12.0, [19.4, 19.4]),
        "245c01" => (-14.75, 14.0, [19.6, 17.7]),
        "244c01" => (-11.0, 14.0, [19.6, 17.7]),
        "458c01" => (0.0, 14.0, [19.6, 17.7]),
        _ => return None,
    };
    Some(Seat { mid, width, edge })
}

/// A part's radii from end to end along one of its axes: how near its faces come to the axis, and how far they
/// reach nearly all the way round (a stud on a wheel's side doesn't).
struct Profile {
    inner: Vec<f32>,
    outer: Vec<f32>,
    /// How far they reach at all.
    tip: Vec<f32>,
}

impl Profile {
    /// `None` where the part isn't as high as it is wide, seen along that axis.
    fn new(g: &PartGeom, k: usize) -> Option<Profile> {
        let b = g.bbox();
        let (size, mid, u, v) = (b.max - b.min, b.center(), (k + 1) % 3, (k + 2) % 3);
        let half = (size[k] / 2.0 / STEP) as usize;
        if half < 2 || (size[u] - size[v]).abs() > 0.15 * size[u].max(size[v]) {
            return None;
        }
        let n = 2 * half;
        let first = STEP / 2.0 - half as f32 * STEP;
        let mut inner = vec![f32::MAX; n];
        let mut reach = vec![[0.0f32; ROUND]; n];
        for (t, _) in &g.tris {
            let t = t.map(|p| p - mid);
            let (lo, hi) = (t[0][k].min(t[1][k]).min(t[2][k]), t[0][k].max(t[1][k]).max(t[2][k]));
            let from = ((lo - first) / STEP).ceil().max(0.0) as usize;
            let to = ((hi - first) / STEP).floor().min(n as f32 - 1.0);
            for i in from..(to + 1.0).max(0.0) as usize {
                // Where the plane there cuts the triangle.
                let at = first + i as f32 * STEP;
                let mut cut = [(0, 1), (1, 2), (2, 0)].into_iter().filter(|&(a, b)| (t[a][k] > at) != (t[b][k] > at)).map(|(a, b)| {
                    let p = t[a].lerp(t[b], (at - t[a][k]) / (t[b][k] - t[a][k]));
                    Vec2::new(p[u], p[v])
                });
                let (Some(p), Some(q)) = (cut.next(), cut.next()) else { continue };
                for s in 0..=8 {
                    let p = p.lerp(q, s as f32 / 8.0);
                    let way = (p.to_angle() / std::f32::consts::TAU).rem_euclid(1.0) * ROUND as f32;
                    let far = &mut reach[i][way as usize % ROUND];
                    *far = far.max(p.length());
                    inner[i] = inner[i].min(p.length());
                }
            }
        }
        for r in &mut reach {
            r.sort_by(f32::total_cmp);
        }
        Some(Profile { inner, outer: reach.iter().map(|r| r[ROUND / 6]).collect(), tip: reach.iter().map(|r| r[ROUND - 1]).collect() })
    }

    fn hole(&self) -> f32 {
        least(&self.inner)
    }

    /// How round it is where it is widest: 1 for a circle, a little more where nothing stands out past it.
    fn roundness(&self) -> f32 {
        let (i, far) = self.outer.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or_default();
        let most = self.tip.iter().copied().fold(0.0, f32::max);
        far / self.tip.get(i).copied().unwrap_or(1.0).max(1e-3) + if far >= 0.97 * most { 0.02 } else { 0.0 }
    }
}

fn least(v: &[f32]) -> f32 {
    v.iter().copied().fold(f32::MAX, f32::min)
}

/// Where step `i` of `n` lies, from the middle of the part.
fn at(i: usize, n: usize) -> f32 {
    (i as f32 - (n - 1) as f32 / 2.0) * STEP
}

/// A tyre's seat, by how near its faces come to the axis.
fn inside(r: &[f32]) -> Option<Seat> {
    let n = r.len();
    let seat = |a: usize, b: usize, width: f32, edge: [f32; 2]| Seat { mid: (at(a, n) + at(b, n)) / 2.0, width, edge };
    // Most are hollow, between two beads that lie in the rim's grooves, each beside the rim's edge.
    if let Some((a, b)) = hollow(r).filter(|(a, b)| 4 * (b - a + 1) >= n) {
        // From the hollow outward: past the bead, the edge, as far as that goes.
        let side = |v: Vec<f32>| {
            let bead = least(&v);
            let mut k = v.iter().position(|x| *x <= 1.03 * bead).unwrap_or(0);
            k += v[k..].iter().take_while(|x| **x <= 1.03 * bead).count();
            let edge = v[(k + 1).min(v.len() - 1)];
            (edge, k + v[k..].iter().take_while(|x| **x <= 1.03 * edge).count())
        };
        let (left, right) = (side(r[..a].iter().rev().copied().collect()), side(r[b + 1..].to_vec()));
        // Some flare outside the rim, but every rim is 12 to 20 wider than its tyre's hollow.
        return Some(seat(a - left.1, b + right.1, (b - a + 1) as f32 * STEP + 16.0, [left.0, right.0]));
    }
    // Others have a rib in the rim's groove, and lie on it beside that.
    let hole = least(r);
    let near = |x: &f32| *x <= 1.03 * hole;
    let (a, b) = (r.iter().position(near)?, r.iter().rposition(near)?);
    let middle = |v: &[f32]| {
        let mut v = v.to_vec();
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(hole)
    };
    let edge = middle(&r[..a]).min(middle(&r[b + 1..]));
    let on = |x: &f32| *x <= 1.03 * edge;
    let (a, b) = (r.iter().position(on)?, r.iter().rposition(on)?);
    Some(seat(a, b, (b - a + 1) as f32 * STEP, [edge; 2]))
}

/// The longest stretch that is deeper than what lies on both sides of it.
fn hollow(r: &[f32]) -> Option<(usize, usize)> {
    let deep = |i: usize| r[i] > 1.1 * least(&r[..=i]).max(least(&r[i..]));
    let mut best: Option<(usize, usize)> = None;
    let mut i = 0;
    while i < r.len() {
        let long = (i..r.len()).take_while(|k| deep(*k)).count();
        if long > 0 && best.is_none_or(|(a, b)| long > b - a + 1) {
            best = Some((i, i + long - 1));
        }
        i += long + 1;
    }
    best
}

/// A rim's seat, by how far it reaches all round: from its first edge on one side to that on the other.
fn outside(r: &[f32]) -> Option<Seat> {
    let most = r.iter().copied().fold(0.0, f32::max);
    // From the end inward to where it falls off again (a larger edge may come behind the groove there; a
    // hub's lip falls off less before the rim comes).
    let side = |v: Vec<f32>| {
        let from = v.iter().position(|x| *x >= 0.55 * most)?;
        let mut edge = v[from];
        for x in &v[from..] {
            if *x < 0.95 * edge {
                break;
            }
            edge = edge.max(*x);
        }
        Some((edge, v.iter().position(|x| *x >= 0.97 * edge)?))
    };
    let (left, right) = (side(r.to_vec())?, side(r.iter().rev().copied().collect())?);
    let (a, b) = (left.1, (r.len() - 1).checked_sub(right.1).filter(|b| *b > left.1)?);
    Some(Seat { mid: (at(a, r.len()) + at(b, r.len())) / 2.0, width: (b - a + 1) as f32 * STEP, edge: [left.0, right.0] })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Editor;
    use crate::ldraw::{connectivity, world_conns, Document, Library};
    use glam::Mat4;
    use std::f32::consts::{FRAC_PI_2, TAU};

    /// A part turned about z: its outline from point to point, (along the axis, away from it).
    fn turned(desc: &str, outline: &[(f32, f32)]) -> Vec<u8> {
        let mut s = format!("0 {desc}\n");
        for w in outline.windows(2) {
            for k in 0..32 {
                let at = |(z, r): (f32, f32), k: usize| {
                    let p = Vec2::from_angle(TAU * k as f32 / 32.0) * r;
                    format!("{} {} {z}", p.x, p.y)
                };
                s += &format!("4 16 {} {} {} {}\n", at(w[0], k), at(w[0], k + 1), at(w[1], k + 1), at(w[1], k));
            }
        }
        s.into_bytes()
    }

    /// Outlines like LEGO's: a 20 mm wide rim and its tyre, one of 14 mm and a tyre that stands out to one
    /// side, and a rim with a larger edge at the back.
    fn library() -> Library {
        let mut l = Library::new(None);
        let rim = [(-25.0, 0.0), (-25.0, 38.0), (-17.0, 38.0), (-17.0, 34.0), (17.0, 34.0), (17.0, 38.0), (25.0, 38.0), (25.0, 0.0)];
        let tyre = [(-28.0, 54.0), (-28.0, 40.0), (-25.0, 38.0), (-17.0, 38.0), (-17.0, 34.0), (-15.0, 34.0), (-15.0, 47.0), (15.0, 47.0), (15.0, 34.0), (17.0, 34.0), (17.0, 38.0), (25.0, 38.0), (28.0, 40.0), (28.0, 54.0), (-28.0, 54.0)];
        let small = [(-17.0, 0.0), (-17.0, 21.0), (-5.0, 21.0), (-5.0, 12.0), (5.0, 12.0), (5.0, 21.0), (17.0, 21.0), (17.0, 0.0)];
        let offset = [(-22.5, 40.0), (-22.5, 27.0), (-11.5, 21.0), (2.0, 21.0), (2.0, 19.0), (9.0, 19.0), (9.0, 21.0), (22.5, 21.0), (22.5, 40.0), (-22.5, 40.0)];
        let stepped = [(-29.0, 0.0), (-29.0, 27.0), (-25.0, 27.0), (-25.0, 23.0), (-21.0, 23.0), (-21.0, 38.0), (-19.0, 38.0), (-19.0, 23.0), (17.0, 23.0), (19.0, 38.0), (21.0, 38.0), (21.0, 32.0), (25.0, 32.0), (25.0, 36.0), (29.0, 36.0), (29.0, 0.0)];
        let one_way = [(-33.0, 50.0), (-33.0, 31.0), (-29.0, 27.0), (-25.0, 27.0), (-25.0, 23.0), (-23.0, 23.0), (-23.0, 45.0), (23.0, 45.0), (23.0, 32.0), (25.0, 32.0), (25.0, 36.0), (29.0, 36.0), (33.0, 38.0), (33.0, 50.0), (-33.0, 50.0)];
        let hubbed = [(-17.0, 0.0), (-17.0, 21.0), (-5.0, 21.0), (-5.0, 12.0), (5.0, 12.0), (5.0, 21.0), (17.0, 21.0), (17.0, 14.2), (17.7, 14.2), (17.7, 14.7), (18.2, 14.7), (18.2, 14.0), (20.0, 10.0), (20.0, 0.0)];
        let narrow = [(-3.0, 0.0), (-3.0, 21.0), (3.0, 21.0), (3.0, 0.0)];
        for (n, d, o) in [
            ("rim", "Wheel Rim 20 x 30", &rim[..]),
            ("tyre", "Tyre 22/ 30 x 30", &tyre),
            ("small", "Wheel Rim 14 x 18 with Axlehole", &small),
            ("hubbed", "Wheel Rim 14 x 18 with Holes on Both Sides", &hubbed),
            ("solid", "Wheel 14 x 21 Solid Rubber with Axlehole", &small),
            ("offset", "Tyre 18/ 56 x 17 Off-Road with Offset Centre", &offset),
            ("stepped", "Wheel Rim 23 x 22 Offroad", &stepped),
            ("oneway", "Tyre 26/ 36 x 22 Off Road", &one_way),
            ("ready", "Wheel Rim 20 x 30 with Tyre 22/ 30 x 30", &rim),
            ("cover", "Wheel Cover 5 Spoke for Wheel 20 x 30", &rim),
            ("insert", "Wheel Rim 14 x 18 Front with 5 Spokes", &narrow),
        ] {
            // (a rim's hub has a hollow stud to the front)
            let hub = if n == "rim" { "0 !BC_CONN Stud 0 0 -8 0 0 -1\n0 !BC_CONN AxleHole 0 0 -8 0 0 1 0 16\n" } else { "" };
            l.put_virtual(&format!("{n}.dat"), [turned(d, o), hub.into()].concat());
        }
        l
    }

    fn seat_of(l: &mut Library, n: &str) -> Option<Conn> {
        l.part(&format!("{n}.dat")).conns.iter().find(|c| c.kind.rolls()).copied()
    }

    #[test]
    fn a_tyres_inside_is_its_rims_outside() {
        let mut l = library();
        let mut at = |n: &str| seat_of(&mut l, n).unwrap_or_else(|| panic!("{n} has no seat"));
        let (rim, tyre, small, offset, stepped, one_way) = (at("rim"), at("tyre"), at("small"), at("offset"), at("stepped"), at("oneway"));
        for (n, c, z) in [("rim", rim, 0.0), ("tyre", tyre, 0.0), ("small", small, 0.0), ("offset", offset, 5.5), ("stepped", stepped, 0.0), ("oneway", one_way, 0.0)] {
            assert!(c.pos.distance(Vec3::Z * z) < 0.8 && c.axis.z.abs() > 0.99, "{n}: {c:?}");
        }
        let rims = [rim, small, stepped];
        for (n, t, on) in [("tyre", tyre, 0), ("offset", offset, 1), ("oneway", one_way, 2)] {
            for (k, r) in rims.iter().enumerate() {
                assert_eq!((t.kind.mates(r.kind), r.kind.mates(t.kind)), (k == on, k == on), "{n} on rim {k}: {:?} {:?}", t.kind, r.kind);
            }
            assert!(!t.kind.mates(t.kind) && !rims[on].kind.mates(rims[on].kind));
        }
        assert_eq!(tyre.kind.tyre_ways(rim.kind), Some([true, true]));
        assert_eq!(one_way.kind.tyre_ways(stepped.kind), Some([true, false]), "{:?} {:?}", one_way.kind, stepped.kind);
        for n in ["ready", "cover", "insert", "solid"] {
            assert!(seat_of(&mut l, n).is_none(), "{n}");
        }
    }

    /// A hub that stands out beside the rim, with a lip of its own, isn't the rim's edge.
    #[test]
    fn a_hub_is_no_edge() {
        let mut l = library();
        let mut at = |n: &str| seat_of(&mut l, n).unwrap_or_else(|| panic!("{n} has no seat"));
        let (small, hubbed, offset) = (at("small"), at("hubbed"), at("offset"));
        assert_eq!(hubbed.kind, small.kind);
        assert!(hubbed.pos.length() < 0.8 && hubbed.kind.mates(offset.kind), "{hubbed:?}");
    }

    /// The tyres for 18 mm wheels are drawn 6.5 % tighter than some of their rims; the next size is 9 % off.
    #[test]
    fn a_tyre_is_drawn_tighter_than_its_rim() {
        assert_eq!(ways(([206, 206], 190), ([220, 220], 200)), Some([true, true]));
        assert_eq!(ways(([200, 200], 190), ([220, 220], 200)), None);
    }

    /// Studio lists some tyres and rims by an axis across the wheel's own. By that they would go together
    /// askew.
    #[test]
    fn studios_own_joint_lies_along_the_axle() {
        let at = |kind, pos, axis| Conn { kind, pos, axis, lo: 0.0, hi: 0.0 };
        let rim = at(ConnKind::Rim([780, 780], 1040), Vec3::ZERO, Vec3::Z);
        let mut c = [at(ConnKind::Joint(4, 222), Vec3::ZERO, -Vec3::Y), at(ConnKind::Joint(4, 9), Vec3::X * 40.0, Vec3::Y), at(ConnKind::Joint(4, 100), Vec3::ZERO, -Vec3::Z), at(ConnKind::Stud, Vec3::ZERO, -Vec3::Y)];
        along(&mut c, &rim);
        assert_eq!(c.map(|c| c.axis), [Vec3::Z, Vec3::Y, -Vec3::Z, -Vec3::Y]);
    }

    /// Dragged near its rim or joined with Connect a tyre goes on however it is held, by the smaller turn;
    /// not on a rim of another size, nor on one that has its tyre.
    #[test]
    fn a_tyre_goes_on_its_rim_however_it_is_held() {
        for (tyre, rim, one_way) in [("tyre.dat", "rim.dat", false), ("offset.dat", "small.dat", false), ("oneway.dat", "stepped.dat", true)] {
            let mut ed = Editor::new(library(), None, crate::creator::Creator::new(None, None));
            let own = seat_of(&mut ed.lib, tyre.trim_end_matches(".dat")).expect(tyre);
            for tilt in [0.0, 0.7] {
                ed.set_doc(Document::new_empty("Untitled"), None, None, "Untitled".into());
                let bm = Mat4::from_translation(Vec3::new(30.0, -90.0, 10.0)) * Mat4::from_rotation_y(0.4) * Mat4::from_rotation_x(tilt);
                let on = ed.add_part(rim, bm, 15);
                let inst = ed.instances.iter().find(|i| i.line == on).cloned().unwrap();
                let seat = world_conns(&mut ed.lib, &inst).into_iter().find(|c| c.kind.rolls()).expect(rim);
                ed.cam.target = seat.pos;
                let at = ed.to_screen(seat.pos).unwrap().0;
                for k in 0..12 {
                    let rot = Mat4::from_rotation_z(FRAC_PI_2 * (k / 4) as f32) * Mat4::from_rotation_y(FRAC_PI_2 * (k % 4) as f32 + 0.2);
                    let check = |m: Mat4, how: &str| {
                        let (p, d) = (m.transform_point3(own.pos), m.transform_vector3(own.axis));
                        assert!(p.distance(seat.pos) < 0.01, "{how} {tyre} {k}: {p} not at {}", seat.pos);
                        assert!(d.dot(seat.axis).abs() > 0.999, "{how} {tyre} {k}: lies along {d}");
                        assert!(!one_way || d.dot(seat.axis) > 0.0, "{how} {tyre} {k}: wrong way round");
                        assert!(one_way || d.dot(rot.transform_vector3(own.axis)) > -0.001, "{how} {tyre} {k}: turned right over");
                    };
                    check(ed.snap(tyre, rot, at, None, &[]).unwrap(), "dragged");
                    let line = ed.add_part(tyre, Mat4::from_translation(Vec3::new(500.0, -40.0, 0.0)) * rot, 15);
                    let mine = ed.instances.iter().find(|i| i.line == line).cloned().unwrap();
                    let a = world_conns(&mut ed.lib, &mine).into_iter().find(|c| c.kind.rolls()).unwrap();
                    assert!(ed.join_connectors((line, a), (on, seat)));
                    check(ed.doc.part(line).unwrap().m, "joined");
                    // Now the two hold together, and the rim has no room for another.
                    let inst = ed.instances.clone();
                    let (roots, found) = connectivity(&mut ed.lib, &inst);
                    let said = crate::ldraw::analyse(&mut ed.lib, &inst);
                    assert!(said.is_empty(), "{tyre}: {:?}", said.iter().map(|w| &w.text).collect::<Vec<_>>());
                    assert!(roots[0] == roots[1] && found.pinned.contains(&(0, 1)) && found.links[&(0, 1)].len() == 1, "{tyre}: {roots:?} {:?}", found.links);
                    assert!(ed.snap(tyre, rot, at, None, &[]).is_none_or(|m| m.transform_point3(own.pos).distance(seat.pos) > 1.0), "{tyre}: a second one on {rim}");
                    ed.doc.lines.pop();
                    ed.changed();
                    assert_eq!(ed.instances.len(), 1);
                }
                let other = if tyre == "tyre.dat" { "offset.dat" } else { "tyre.dat" };
                let o = seat_of(&mut ed.lib, other.trim_end_matches(".dat")).unwrap();
                assert!(ed.snap(other, Mat4::IDENTITY, at, None, &[]).is_none_or(|m| m.transform_point3(o.pos).distance(seat.pos) > 1.0), "{other} on {rim}");
            }
        }
    }

    /// The marks lie round the rim, clear of the axle hole's, and show that a tyre is on it.
    #[test]
    fn a_rim_is_marked_all_round() {
        let mut l = library();
        let at = |n: &str, x: f32| crate::ldraw::Instance { line: x as usize, color: 16, name: format!("{n}.dat"), m: Mat4::from_translation(Vec3::X * x), step: 0, glow: None, glue: None };
        let spots = crate::spots::of_model(&mut l, &[at("rim", 0.0), at("tyre", 0.0), at("rim", 200.0)]);
        let of = |p: usize| spots.iter().filter(move |s| s.part == p && s.conn.kind.rolls());
        for p in 0..3 {
            assert_eq!(of(p).count(), 4, "part {p}");
            assert!(of(p).all(|s| s.used == (p < 2) && s.at.distance(s.conn.pos) > 37.0 && s.out.z.abs() < 0.01), "part {p}: {:?}", of(p).collect::<Vec<_>>());
        }
        let names = [0, 1].map(|p| crate::spots::name(of(p).next().unwrap().conn.kind));
        assert_eq!(names, ["Rim", "Tyre"]);
    }
}
