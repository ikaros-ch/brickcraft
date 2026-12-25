//! Where the underside of a part takes a stud, read from its shape alone: for the parts of LDraw's library
//! that Studio has no connection file for, always so on a computer without Studio.

use crate::ldraw::{Conn, ConnKind};
use glam::{Vec2, Vec3};

type Tris = [([Vec3; 3], u32)];

/// A place for a stud, and whether a round tube holds it all the way round.
type Place = (Conn, bool);

/// A stud is 6 in radius and 4 high.
const RADIUS: f32 = 6.0;
const HIGH: f32 = 4.0;
/// Walls this much closer leave no room for it, and walls this much further don't hold it.
const TIGHT: f32 = 0.7;
const LOOSE: f32 = 0.8;
/// The way round, in steps.
const STEPS: usize = 72;

/// The outline of the part cut through at height `y`, by squares of 10 so that what is near is found fast.
struct Cut {
    by_square: std::collections::HashMap<(i32, i32), Vec<[Vec2; 2]>>,
}

fn square(p: Vec2) -> (i32, i32) {
    ((p.x / 10.0).floor() as i32, (p.y / 10.0).floor() as i32)
}

impl Cut {
    fn at(tris: &Tris, y: f32) -> Cut {
        let mut by_square: std::collections::HashMap<(i32, i32), Vec<[Vec2; 2]>> = Default::default();
        for (t, _) in tris {
            let over = t.map(|p| p.y > y);
            if over[0] == over[1] && over[1] == over[2] {
                continue;
            }
            let mut ends = (0..3).filter(|k| over[*k] != over[(*k + 1) % 3]).map(|k| {
                let (p, q) = (t[k], t[(k + 1) % 3]);
                let at = p.lerp(q, (y - p.y) / (q.y - p.y));
                Vec2::new(at.x, at.z)
            });
            let (Some(a), Some(b)) = (ends.next(), ends.next()) else { continue };
            // (pieces short enough to be near only a square or two)
            let n = (a.distance(b) / 10.0).ceil().clamp(1.0, 200.0) as usize;
            for k in 0..n {
                let piece = [a.lerp(b, k as f32 / n as f32), a.lerp(b, (k + 1) as f32 / n as f32)];
                by_square.entry(square((piece[0] + piece[1]) / 2.0)).or_default().push(piece);
            }
        }
        Cut { by_square }
    }

    /// Whether a stud at `p` has room there and walls that keep it from moving any way.
    fn holds(&self, p: Vec2) -> bool {
        self.grip(p) > 0.0
    }

    /// How much of the way round walls hold a stud at `p`; 0 when it finds no room or could move.
    fn grip(&self, p: Vec2) -> f32 {
        let mut touched = [false; STEPS];
        let (x, y) = square(p);
        for [a, b] in (x - 2..=x + 2).flat_map(|i| (y - 2..=y + 2).map(move |k| (i, k))).filter_map(|s| self.by_square.get(&s)).flatten() {
            let n = (a.distance(*b) / 0.4).ceil().max(1.0) as usize;
            for k in 0..=n {
                let to = a.lerp(*b, k as f32 / n as f32) - p;
                let far = to.length();
                if far < RADIUS - TIGHT {
                    return 0.0;
                }
                if far < RADIUS + LOOSE {
                    let way = (to.y.atan2(to.x) / std::f32::consts::TAU).rem_euclid(1.0);
                    touched[(way * STEPS as f32) as usize % STEPS] = true;
                }
            }
        }
        // It would slip out through a gap of more than half the way round.
        let Some(first) = touched.iter().position(|t| *t) else { return 0.0 };
        let mut gap = 0;
        let kept = (1..=STEPS).all(|k| {
            gap = if touched[(first + k) % STEPS] { 0 } else { gap + 1 };
            gap <= STEPS / 2
        });
        if kept { touched.iter().filter(|t| **t).count() as f32 / STEPS as f32 } else { 0.0 }
    }
}

/// Every place of the studs' grid (multiples of 10 from the part's origin) where a stud goes in from below:
/// it finds room, is held, and the walls that hold it end where the stud begins.
pub fn below(tris: &Tris) -> Vec<Conn> {
    // The heights at which something ends flat: rims, tubes, plates.
    let mut flat: std::collections::BTreeMap<i32, f32> = Default::default();
    for (t, _) in tris {
        let n = (t[1] - t[0]).cross(t[2] - t[0]);
        if n.y.abs() > 0.999 * n.length() {
            *flat.entry((t[0].y * 4.0).round() as i32).or_default() += n.length() / 2.0;
        }
    }
    let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
    for p in tris.iter().flat_map(|t| t.0) {
        (lo, hi) = (lo.min(p), hi.max(p));
    }
    let mut out: Vec<Place> = Vec::new();
    for y in flat.into_iter().filter(|f| f.1 > 1.0).map(|f| f.0 as f32 / 4.0) {
        let cuts = [y - 1.0, y - HIGH + 1.0].map(|h| Cut::at(tris, h));
        if cuts.iter().any(|c| c.by_square.is_empty()) {
            continue;
        }
        let under = Cut::at(tris, y + 0.6);
        for x in (lo.x / 10.0).floor() as i32..=(hi.x / 10.0).ceil() as i32 {
            for z in (lo.z / 10.0).floor() as i32..=(hi.z / 10.0).ceil() as i32 {
                let p = Vec2::new(x as f32, z as f32) * 10.0;
                if cuts.iter().all(|c| c.holds(p)) && !under.holds(p) && room(tris, Vec3::new(p.x, y, p.y)) {
                    out.push((Conn { kind: ConnKind::AntiStud, pos: Vec3::new(p.x, y, p.y), axis: Vec3::Y, lo: 0.0, hi: 0.0 }, cuts[0].grip(p) > 0.9));
                }
            }
        }
    }
    on_grid(out)
}

/// The middles of round tubes, where a stud would fit too, but half a stud off all others: `all` without them.
fn on_grid(all: Vec<Place>) -> Vec<Conn> {
    let beside = |p: &Place| all.iter().any(|q| !q.1 && (q.0.pos.y - p.0.pos.y).abs() < 0.1 && ((q.0.pos - p.0.pos).abs() - Vec3::new(10.0, 0.0, 10.0)).length() < 0.5);
    all.iter().filter(|p| !p.1 || !beside(p)).map(|p| p.0).collect()
}

/// Whether nothing is in the way of a stud that comes up to `p`, nor over it.
fn room(tris: &Tris, p: Vec3) -> bool {
    // A hair off the middle, where faces often meet.
    let (x, z) = (p.x + 0.13, p.z + 0.07);
    !tris.iter().any(|(t, _)| {
        let at = |a: Vec3, b: Vec3| (b.x - a.x) * (z - a.z) - (b.z - a.z) * (x - a.x);
        let s = [at(t[1], t[2]), at(t[2], t[0]), at(t[0], t[1])];
        let area = s[0] + s[1] + s[2];
        if area.abs() < 1e-4 || !(s.iter().all(|v| *v >= 0.0) || s.iter().all(|v| *v <= 0.0)) {
            return false;
        }
        let y = (t[0].y * s[0] + t[1].y * s[1] + t[2].y * s[2]) / area;
        y > p.y - HIGH + 0.3 && y < p.y + 2.0 * HIGH
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An upright wall along the points `line`, from `top` down to `rim`, and what closes it at its rim.
    fn wall(line: &[Vec2], thick: f32, top: f32, rim: f32) -> Vec<([Vec3; 3], u32)> {
        let mut out = Vec::new();
        let mut face = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| out.extend([([a, b, c], 16), ([a, c, d], 16)]);
        for w in line.windows(2) {
            let off = (w[1] - w[0]).perp().normalize() * thick;
            let v = |p: Vec2, y: f32| Vec3::new(p.x, y, p.y);
            for (p, q) in [(w[0], w[1]), (w[0] + off, w[1] + off)] {
                face(v(p, top), v(q, top), v(q, rim), v(p, rim));
            }
            face(v(w[0], rim), v(w[1], rim), v(w[1] + off, rim), v(w[0] + off, rim));
        }
        out
    }

    fn ring(at: Vec2, r: f32, from: f32, share: f32) -> Vec<Vec2> {
        (0..=24).map(|k| at + Vec2::from_angle((from + share * k as f32 / 24.0) * std::f32::consts::TAU) * r).collect()
    }

    fn roof(y: f32) -> Vec<([Vec3; 3], u32)> {
        let p = [[-50.0, -50.0], [50.0, -50.0], [50.0, 50.0], [-50.0, 50.0]].map(|p| Vec3::new(p[0], y, p[1]));
        vec![([p[0], p[1], p[2]], 16), ([p[0], p[2], p[3]], 16)]
    }

    fn found(tris: &[([Vec3; 3], u32)]) -> Vec<[f32; 3]> {
        below(tris).iter().map(|c| c.pos.to_array()).collect()
    }

    /// The hollow under a 2 x 2: walls 16 from the middle and a tube there.
    fn two_by_two(top: f32, rim: f32) -> Vec<([Vec3; 3], u32)> {
        let c = [[-16.0, -16.0], [16.0, -16.0], [16.0, 16.0], [-16.0, 16.0], [-16.0, -16.0]].map(Vec2::from);
        [wall(&c, -4.0, top, rim), wall(&ring(Vec2::ZERO, 8.0, 0.0, 1.0), 2.0, top, rim)].concat()
    }

    /// Four studs go under a 2 x 2 whatever its outline is above: a tree, a bracket, a part with an arm.
    #[test]
    fn studs_go_where_walls_and_tubes_hold_them() {
        let four = [[-10.0, 8.0, -10.0], [-10.0, 8.0, 10.0], [10.0, 8.0, -10.0], [10.0, 8.0, 10.0]];
        let base = two_by_two(4.0, 8.0);
        assert_eq!(found(&[base.clone(), roof(4.0)].concat()), four);
        // The walls go on up to a roof that is higher (a brick).
        assert_eq!(found(&[two_by_two(-12.0, 8.0), roof(-12.0)].concat()), four);
        // Without the tube nothing holds them in the corners.
        assert!(found(&[base[..24].to_vec(), roof(4.0)].concat()).is_empty());
    }

    /// No stud goes where there is no room for it, where it is held on one side only, or into a peg.
    #[test]
    fn studs_need_room_and_hold() {
        // Too shallow.
        assert!(found(&[two_by_two(6.0, 8.0), roof(6.0)].concat()).is_empty());
        // Something below that keeps it from getting there.
        assert!(found(&[two_by_two(4.0, 8.0), roof(4.0), roof(12.0)].concat()).is_empty());
        // Half a ring lets it out; a whole one, or most of one, doesn't.
        let round = |share: f32| [wall(&ring(Vec2::ZERO, 6.0, 0.1, share), -2.0, 0.0, 4.0), roof(0.0)].concat();
        assert!(found(&round(0.4)).is_empty());
        assert_eq!(found(&round(1.0)), [[0.0, 4.0, 0.0]]);
        assert_eq!(found(&round(0.7)), [[0.0, 4.0, 0.0]]);
        // A round peg of a stud's size is closed at its end.
        let end: Vec<([Vec3; 3], u32)> = ring(Vec2::ZERO, 6.0, 0.0, 1.0).windows(2).map(|w| ([Vec3::new(0.0, 4.0, 0.0), Vec3::new(w[0].x, 4.0, w[0].y), Vec3::new(w[1].x, 4.0, w[1].y)], 16)).collect();
        assert!(found(&[wall(&ring(Vec2::ZERO, 6.0, 0.0, 1.0), 0.0, -4.0, 4.0), end].concat()).is_empty());
    }
}
