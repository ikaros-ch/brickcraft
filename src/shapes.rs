//! Clips, bars, hinges and ball joints read from the LDraw library itself, for parts Studio has no
//! connection file for: always so on a computer without Studio. LDraw draws them with a few pieces of
//! its own (`clip6.dat`, `clh4.dat`...), whose notes and shapes say where the bar lies and what turns.
//! Positions are LDraw units in the piece's or part's own frame.

use crate::ldraw::{Conn, ConnKind, PartGeom};
use crate::meshsimplify::ray_tri;
use glam::{Mat4, Vec3};

/// The radius of a bar, and the least length of a round rod that counts as one: as long as a clip is wide.
pub const BAR: (f32, f32) = (4.0, 8.0);

/// The two sides of a click hinge: the double finger, and the single one that goes between.
const FINGERS: ConnKind = ConnKind::Joint(6, 26);
const FINGER: ConnKind = ConnKind::Joint(6, 27);
/// A towball and its socket (LDraw calls their pieces "Joint-8"), and the larger ones of figures that
/// are built like Technic. Studio's numbers.
const SOCKET_8: ConnKind = ConnKind::Joint(1, 2);
const BALL_8: ConnKind = ConnKind::Joint(1, 3);
const BIG_SOCKET: ConnKind = ConnKind::Joint(1, 4);
const BIG_BALL: ConnKind = ConnKind::Joint(1, 5);
/// The peg a small wheel turns on. Its hole is found by `rounds::hub`.
const WHEEL_PIN: ConnKind = ConnKind::Joint(6, 3);

type At = (ConnKind, [f32; 3], [f32; 3], f32);

const S: f32 = std::f32::consts::FRAC_1_SQRT_2;
const X: [f32; 3] = [1.0, 0.0, 0.0];
const Y: [f32; 3] = [0.0, 1.0, 0.0];
const Z: [f32; 3] = [0.0, 0.0, 1.0];

/// What one of LDraw's pieces connects with: kind, middle, axis and half its length.
fn piece(name: &str) -> Option<At> {
    let clip = |at, axis| Some((ConnKind::Clip, at, axis, 4.0));
    let joint = |kind, at| Some((kind, at, X, 0.0));
    match name {
        // Clips are drawn round the bar they hold (a wall of radius 4, 8 long).
        "clip1" | "clip5" | "clip7" | "clip12" | "clip13" | "clip15" | "clip16" => clip([0.0; 3], Y),
        "clip2" | "clip9" | "clip10" | "clip14" => clip([0.0, 0.0, -10.0], Y),
        "clip3" | "clip6" => clip([0.0, 2.0, 0.0], X),
        "clip8" | "clip11" => clip([0.0, -6.0, 0.0], Z),
        // Straight jaws, 8 apart (road signs).
        "clip4" => clip([0.0; 3], Y),
        // Click hinges turn 10 units off the side they stand on, or 7 over a plate's top.
        "clh1" | "clh3" | "clh6" | "clh6d" | "clh6u" | "clh15" => joint(FINGER, [0.0, 0.0, -10.0]),
        "clh2" | "clh9" | "clh12" | "clh13" => joint(FINGER, [0.0, -7.0, 0.0]),
        "clh8" => joint(FINGER, [0.0, 0.0, -7.0]),
        "clh4" | "clh7" | "clh10" | "clh11" => joint(FINGERS, [0.0, 0.0, 4.0]),
        "clh5" | "clh14" => joint(FINGERS, [0.0, 0.0, 10.0]),
        // A minifig's arm, right or left, plain or printed: the mouth of its sleeve.
        "3818s01" => Some((ConnKind::Joint(6, 8), [-5.0, 18.9, -9.9], [0.0, S, -S], 0.0)),
        // A wheel is 10 wide round its pin, between the pin's foot and the lip at 11.
        "wpin" | "wpin2" | "wpin2a" | "wpin3" | "wpin5a" | "wpin5aq" | "wpin5e" => Some((WHEEL_PIN, [0.0, -5.0, 0.0], [0.0, -1.0, 0.0], 0.0)),
        "wpin4" => Some((WHEEL_PIN, [0.0, -6.0, 0.0], [0.0, -1.0, 0.0], 0.0)),
        "90617s01" | "90617s02" | "45749s02" | "53585s01" | "98577s02" | "98577s03" => Some((BIG_BALL, [0.0; 3], Y, 0.0)),
        "90617s03" | "90617s04" | "90617s05" | "90640s02" | "90640s03" | "90640s04" | "90641s02" | "89650s01" | "89650s02" | "32475s01" | "41668s01" => Some((BIG_SOCKET, [0.0; 3], Y, 0.0)),
        "joint8ball" => Some((BALL_8, [0.0; 3], Z, 0.0)),
        "joint8socket1" | "joint8socket2" | "joint8socket3" => Some((SOCKET_8, [0.0; 3], Z, 0.0)),
        _ => None,
    }
}

/// The joints of parts drawn without a piece that tells: hinge plates, the 2 x 2 turntable, a minifig's
/// hand, and the large ball of a castor. Both halves of a pair point at each other. And the clips that
/// `clips` can't tell, measured on them: those drawn with flat faces only, and rings that are closed.
fn whole_part(name: &str) -> &'static [At] {
    const UP: [f32; 3] = [0.0, -1.0, 0.0];
    match name {
        "2429" => &[(ConnKind::Joint(6, 60), [0.0, 4.0, 0.0], UP, 0.0)],
        "2430" => &[(ConnKind::Joint(6, 61), [0.0, 4.0, 0.0], Y, 0.0)],
        "3680" => &[(ConnKind::Joint(6, 70), [0.0, 4.0, 0.0], UP, 0.0)],
        "3679" => &[(ConnKind::Joint(6, 71), [0.0, 4.0, 0.0], Y, 0.0)],
        // Panes and the boxes' doors: LDraw draws them where they sit in their frames.
        "60592" => &[(ConnKind::Joint(4, 182), [0.0, 24.0, -5.0], UP, 0.0)],
        "60601" => &[(ConnKind::Joint(4, 183), [0.0, 24.0, -5.0], UP, 0.0)],
        "60593" | "4035" => &[(ConnKind::Joint(4, 212), [0.0, 36.0, -5.0], UP, 0.0)],
        "60602" | "4036" => &[(ConnKind::Joint(4, 213), [0.0, 36.0, -5.0], UP, 0.0)],
        "4345a" | "4345b" => &[(ConnKind::Joint(6, 162), [0.0, 44.0, -26.0], X, 0.0)],
        "4346" => &[(ConnKind::Joint(6, 163), [0.0, 44.0, -26.0], X, 0.0)],
        // The end of the peg that stays outside the sleeve.
        "3820" => &[(ConnKind::Joint(6, 9), [0.0; 3], Z, 0.0)],
        // LDraw's assembled 39370c01 has the ball there.
        "39370" => &[(ConnKind::Joint(1, 22), [0.0, 46.0, 0.0], Y, 0.0)],
        "52629" => &[(ConnKind::Joint(1, 23), [0.0; 3], UP, 0.0)],
        "48729a" | "48729b" => &[(ConnKind::Clip, [0.0; 3], Z, 4.0)],
        "59230" => &[(ConnKind::Clip, [0.0; 3], X, 4.0), (ConnKind::Clip, [0.0, 40.0, 0.0], Z, 4.0)],
        "48457" => &[(ConnKind::Clip, [-10.0, -46.2, 0.0], X, 4.0), (ConnKind::Clip, [10.0, -46.2, 0.0], X, 4.0)],
        "30529" => &[(ConnKind::Clip, [0.0; 3], X, 4.0)],
        "4081a" => &[(ConnKind::Clip, [0.0, 2.0, -20.0], X, 6.0)],
        "4081b" => &[(ConnKind::Clip, [0.0, 2.0, -20.0], X, 8.0)],
        "93222" => &[(ConnKind::Clip, [0.0, -24.0, -16.0], X, 8.0)],
        // The hooks of a chain's link and the pegs that the next one's hooks go round.
        "3711" | "3711a" | "3711b" | "14696" | "3873" | "3249" => &[(ConnKind::Joint(6, 34), [0.0; 3], X, 0.0), (ConnKind::Joint(6, 35), [0.0, 0.0, 16.0], X, 0.0)],
        // Rubber feet for the treads of a track.
        "24375" => &[(ConnKind::Stud, [0.0, 6.0, 0.0], Y, 0.0)],
        "14149" => &[(ConnKind::Stud, [-20.0, 6.0, 0.0], Y, 0.0), (ConnKind::Stud, [20.0, 6.0, 0.0], Y, 0.0)],
        "273" => &[(ConnKind::Joint(6, 78), [0.0, 12.5, -10.0], X, 0.0), (ConnKind::Joint(6, 79), [0.0, 12.5, 10.0], X, 0.0)],
        // The driver of a wheel's hub: its ball with a peg on either side, the cup with a slot for them, and the ring
        // of the hub that turns in its bearing round the same point.
        "32494" => &[(ConnKind::Joint(6, 123), [0.0; 3], Y, 0.0)],
        "92906" => &[(ConnKind::Joint(6, 122), [0.0; 3], Y, 0.0)],
        "92909" => &[(ConnKind::Joint(6, 122), [0.0, 0.0, 30.0], X, 0.0), (ConnKind::Joint(6, 21), [0.0, 0.0, 30.0], Z, 0.0)],
        "11949" | "11950" => &[(ConnKind::Joint(6, 20), [0.0; 3], Z, 0.0)],
        "52730" => &[(ConnKind::Joint(6, 284), [0.0; 3], X, 0.0)],
        "52731" => &[(ConnKind::Joint(6, 285), [0.0; 3], X, 0.0)],
        _ => &[],
    }
}

/// Where a towball sits in the parts that have a socket for one and are not drawn with a piece that tells:
/// measured on LDraw's drawings, as the place where a ball of 8 fits and is held from every side.
fn towball_seats(name: &str) -> &'static [[f32; 3]] {
    match name {
        "2738" | "32195a" | "32195b" => &[[0.0, 0.0, -60.0]],
        "2739a" | "4514" | "32005" => &[[0.0; 3], [0.0, 0.0, 100.0]],
        "2851" | "2901" => &[[0.0; 3]],
        "3183a" | "3183b" => &[[0.0, 4.0, -22.0]],
        "3491" => &[[-52.0, 12.5, 0.0]],
        "3613" => &[[0.0, 0.0, -24.0]],
        "3730" => &[[0.0, 4.0, -33.0]],
        "3779" => &[[20.0, -12.0, 0.0]],
        "4844b" => &[[0.0, -148.0, 0.0]],
        "5294" | "57515" => &[[0.0, 0.0, -100.0]],
        "5996" => &[[0.0; 3], [0.0, 0.0, 140.0]],
        "5997" => &[[0.0, 0.0, -40.0]],
        "6075" => &[[0.0, -3.0, 50.0]],
        "6571" => &[[0.0, -20.0, 0.0], [0.0, 20.0, 0.0]],
        "6610" => &[[0.0; 3], [0.0, 0.0, 60.0]],
        "15459" | "31794" => &[[0.0, 0.0, -80.0]],
        "23922" => &[[0.0, -28.0, 20.0]],
        "30396" | "51482" => &[[0.0, 0.0, 10.0]],
        "32293" => &[[0.0; 3], [0.0, 0.0, 160.0]],
        _ => &[],
    }
}

/// Doors, shutters and panes and the frames they turn in, with the number of their joint: upright, and
/// halfway up the door. Measured on the round knobs and sockets LDraw draws, or on the opening's height.
fn upright_hinges(name: &str) -> (i16, &'static [[f32; 3]]) {
    match name {
        "60596" => (96, &[[-32.0, 70.0, 5.0], [32.0, 70.0, 5.0]]),
        "30179" => (96, &[[-32.0, 70.0, -6.0], [-32.0, 70.0, 6.0], [32.0, 70.0, -6.0], [32.0, 70.0, 6.0]]),
        "60599" => (96, &[[-32.0, 70.0, -15.0], [32.0, 70.0, -15.0]]),
        "28327" => (96, &[[29.6, 70.0, 15.6], [-15.6, 70.0, -29.6]]),
        "60616a" | "60616b" | "60621" | "60623" | "60797c01" => (97, &[[0.0, 70.0, 0.0]]),
        "30178c01" | "30178c02" | "30178c03" | "30178c04" | "30178c05" => (97, &[[0.0, 66.0, 0.0]]),
        "3853" | "2443" => (64, &[[-34.0, 34.0, -4.0], [-34.0, 34.0, 4.0], [34.0, 34.0, -4.0], [34.0, 34.0, 4.0]]),
        "6556" => (64, &[[-34.0, 34.0, 6.0], [34.0, 34.0, 6.0]]),
        "3854" | "2529" | "6546" => (65, &[[0.0, 30.0, 0.0]]),
        "3856" => (65, &[[0.0, 34.0, 0.0]]),
        "60594" => (1040, &[[-32.0, 34.0, 5.0], [32.0, 34.0, 5.0]]),
        "60607" | "60608" | "60614" => (1041, &[[0.0, 30.0, 0.0]]),
        "40242" => (54, &[[-50.0, 96.0, 13.0], [50.0, 96.0, 13.0]]),
        "3644" => (55, &[[0.0, 72.0, 0.0]]),
        "3581" => (54, &[[0.0, 24.0, -12.0]]),
        "3582" => (55, &[[0.0, 24.0, 0.0]]),
        "4130" => (152, &[[-28.0, 60.0, -14.0], [28.0, 60.0, -14.0]]),
        "4131" => (153, &[[0.0, 52.0, 0.0]]),
        "4132" => (154, &[[-28.0, 36.0, -14.0], [28.0, 36.0, -14.0]]),
        "4133" => (155, &[[0.0, 27.0, 0.0]]),
        "4532" | "92410" => (170, &[[-24.0, 22.0, -17.0], [24.0, 22.0, -17.0]]),
        "4533" => (171, &[[0.0, 18.0, 0.0]]),
        _ => (0, &[]),
    }
}

fn placed((kind, at, axis, half): At, m: &Mat4) -> Conn {
    Conn { kind, pos: m.transform_point3(Vec3::from(at)), axis: m.transform_vector3(Vec3::from(axis)).normalize_or_zero(), lo: -half, hi: half }
}

fn base(file: &str) -> &str {
    file.rsplit('/').next().unwrap_or(file).trim_end_matches(".dat")
}

/// The connection of the library piece `file`, placed by `m`.
pub fn of_piece(file: &str, m: &Mat4) -> Option<Conn> {
    piece(base(file)).map(|p| placed(p, m))
}

/// The connections of the part `file`, placed by `m`, that none of its pieces tell of.
pub fn of_part(file: &str, m: Mat4) -> impl Iterator<Item = Conn> {
    let name = file.trim_end_matches(".dat");
    let seats = towball_seats(name).iter().map(|at| (SOCKET_8, *at, [0.0, -1.0, 0.0], 0.0));
    let (number, turns) = upright_hinges(name);
    let turns = turns.iter().map(move |at| (ConnKind::Joint(6, number), *at, [0.0, -1.0, 0.0], 0.0));
    whole_part(name).iter().copied().chain(seats).chain(turns).map(move |p| placed(p, &m))
}

/// A wall of a bar's radius that goes only part of the way round, seen from inside, as the library piece
/// `file` placed by `m` draws one: where a clip may be.
pub fn round_wall(file: &str, m: &Mat4) -> Option<Conn> {
    let (part, of) = base(file).split_once("cyl").filter(|n| ["i", "o", "c"].contains(&n.1))?.0.split_once('-')?;
    let along = m.y_axis.truncate();
    let round = [m.x_axis, m.z_axis].iter().all(|a| (a.truncate().length() - BAR.0).abs() < 0.1);
    (part != of && round && along.length() > 0.1).then(|| Conn { kind: ConnKind::Clip, pos: m.w_axis.truncate(), axis: along.normalize(), lo: 0.0, hi: along.length() })
}

/// The clips that the round walls of `g` make: where a bar finds room, is held over more than half of its
/// way round and has an opening to go in by.
pub fn clips(g: &PartGeom, walls: &[Conn]) -> Vec<Conn> {
    // Clips are 8 to 10 wide and a minifig's hand 11. The sockets of hinges, chain links and rails are
    // narrower, grooves are longer.
    const WIDE: std::ops::Range<f32> = 7.5..11.5;
    // The walls that lie round one line, as stretches along it.
    let mut lines: Vec<(Conn, Vec<(f32, f32)>)> = Vec::new();
    for w in walls {
        let on = |l: &Conn| l.axis.dot(w.axis).abs() > 0.999 && (w.pos - l.pos).cross(l.axis).length() < 0.2;
        let n = lines.iter().position(|(l, _)| on(l)).unwrap_or_else(|| {
            lines.push((*w, Vec::new()));
            lines.len() - 1
        });
        let l = lines[n].0;
        let [a, b] = [w.lo, w.hi].map(|t| (w.pos + w.axis * t - l.pos).dot(l.axis));
        lines[n].1.push((a.min(b), a.max(b)));
    }
    let mut out = Vec::new();
    for (l, mut spans) in lines {
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut joined: Vec<(f32, f32)> = Vec::new();
        for s in spans {
            match joined.last_mut().filter(|j| s.0 < j.1 + 0.5) {
                Some(j) => j.1 = j.1.max(s.1),
                None => joined.push(s),
            }
        }
        for (a, b) in joined.into_iter().filter(|j| WIDE.contains(&(j.1 - j.0))) {
            let (pos, half) = (l.pos + l.axis * ((a + b) / 2.0), (b - a) / 2.0);
            let holds = [-0.7, 0.0, 0.7].iter().filter(|t| grips(g, pos + l.axis * (half * **t), l.axis)).count();
            if holds >= 2 {
                out.push(Conn { pos, lo: -half, hi: half, ..l });
            }
        }
    }
    out
}

/// Whether a bar through `p` along `axis` is held there.
fn grips(g: &PartGeom, p: Vec3, axis: Vec3) -> bool {
    const RAYS: usize = 48;
    // As far as an opening must lead out.
    const OUT: f32 = 8.0;
    let (u, v) = axis.any_orthonormal_pair();
    let reach = |t: &[Vec3; 3]| [(axis, 0.0), (u, OUT), (v, OUT)].iter().all(|(d, far)| t.iter().any(|q| (*q - p).dot(*d) >= -far) && t.iter().any(|q| (*q - p).dot(*d) <= *far));
    let near: Vec<&[Vec3; 3]> = g.tris.iter().map(|t| &t.0).filter(|t| reach(t)).collect();
    let free: Vec<f32> = (0..RAYS)
        .map(|k| {
            let (s, c) = ((k as f32 + 0.3) * std::f32::consts::TAU / RAYS as f32).sin_cos();
            near.iter().filter_map(|t| ray_tri(p, u * c + v * s, t)).filter(|d| *d > 0.0).fold(f32::MAX, f32::min)
        })
        .collect();
    let wall = |k: usize| free[k % RAYS] < BAR.0 + 0.5;
    if free.iter().any(|d| *d < BAR.0 - 0.5) || (0..RAYS).filter(|k| wall(*k)).count() <= RAYS / 2 {
        return false;
    }
    // An eighth of the way round leads out.
    (0..RAYS).any(|k| (k..k + RAYS / 8).all(|n| free[n % RAYS] > OUT))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::ldraw::{bodies_cross, Library};
    use glam::Vec2;
    use std::sync::Arc;

    /// The part `body` draws, from a parts library of its own: nothing Studio knows, on any computer.
    /// Its title is `name`, or "Test" and `name` when that is a small word.
    pub fn part(name: &str, body: &str, pieces: &[&str]) -> Arc<PartGeom> {
        let dir = std::env::temp_dir().join(format!("brickcraft-shapes-{}-{}", name.replace(' ', "-"), std::process::id()));
        for d in ["parts", "p"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let file = format!("zz-{}.dat", name.to_lowercase().replace(' ', "-"));
        let title = if name.starts_with(char::is_uppercase) { name.to_string() } else { format!("Test {name}") };
        std::fs::write(dir.join("parts").join(&file), format!("0 {title}\n{body}")).unwrap();
        for p in pieces {
            let drawn = arc(p).unwrap_or("0 Piece\n4 16 -1 0 -1 1 0 -1 1 0 1 -1 0 1\n".into());
            let at = if p.starts_with("48729") { "parts" } else { "p" };
            std::fs::write(dir.join(at).join(format!("{p}.dat")), drawn).unwrap();
        }
        let g = Library::new(Some(dir.clone())).part(&file);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!g.missing);
        g
    }

    /// LDraw's round walls, `5-8cyli` being five eighths of one: radius 1, from y 0 to 1, drawn from +x to +z.
    fn arc(name: &str) -> Option<String> {
        let (n, of) = name.strip_suffix("cyli")?.split_once('-')?;
        let share = n.parse::<f32>().ok()? / of.parse::<f32>().ok()?;
        let at = |k: f32| Vec2::from_angle(k * std::f32::consts::TAU / 16.0);
        let steps = (0..(share * 16.0) as i32).map(|k| (at(k as f32), at(k as f32 + 1.0)));
        Some("0 Arc\n0 BFC CERTIFY CCW\n".to_string() + &steps.map(|(p, q)| format!("4 16 {} 1 {} {} 1 {} {} 0 {} {} 0 {}\n", q.x, q.y, p.x, p.y, p.x, p.y, q.x, q.y)).collect::<String>())
    }

    /// The six sides of a box.
    pub fn block(a: [f32; 3], b: [f32; 3]) -> String {
        let p = |x: usize, y: usize, z: usize| format!("{} {} {}", [a, b][x][0], [a, b][y][1], [a, b][z][2]);
        let side = |c: [(usize, usize, usize); 4]| format!("4 16 {}\n", c.map(|(x, y, z)| p(x, y, z)).join(" "));
        [
            [(0, 0, 0), (1, 0, 0), (1, 0, 1), (0, 0, 1)],
            [(0, 1, 0), (1, 1, 0), (1, 1, 1), (0, 1, 1)],
            [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)],
            [(0, 0, 1), (1, 0, 1), (1, 1, 1), (0, 1, 1)],
            [(0, 0, 0), (0, 0, 1), (0, 1, 1), (0, 1, 0)],
            [(1, 0, 0), (1, 0, 1), (1, 1, 1), (1, 1, 0)],
        ]
        .map(side)
        .concat()
    }

    /// The open boxes a tile of `w` x 20 is: its outside down to 7, a groove round the bottom, and the
    /// hollow underneath, which starts at `roof`.
    fn tile(w: f32, roof: f32) -> String {
        let (x, i) = (w / 2.0, w / 2.0 - 4.0);
        let walls = |x: f32, z: f32, y0: f32, y1: f32| {
            let c = [[-x, -z], [x, -z], [x, z], [-x, z]];
            (0..4).map(|k| (c[k], c[(k + 1) % 4])).map(|(p, q)| format!("4 16 {} {y0} {} {} {y0} {} {} {y1} {} {} {y1} {}\n", p[0], p[1], q[0], q[1], q[0], q[1], p[0], p[1])).collect::<String>()
        };
        let flat = |x: f32, z: f32, y: f32| format!("4 16 {} {y} {} {x} {y} {} {x} {y} {z} {} {y} {z}\n", -x, -z, -z, -x);
        walls(x, 10.0, 0.0, 7.0) + &walls(x - 1.0, 9.0, 7.0, 8.0) + &walls(i, 6.0, roof, 8.0) + &flat(x, 10.0, 0.0) + &flat(i, 6.0, roof)
    }

    fn at(g: &PartGeom, kind: ConnKind) -> Vec<Vec3> {
        g.conns.iter().filter(|c| c.kind == kind).map(|c| c.pos).collect()
    }

    /// A tile's groove doesn't make it too narrow for its studs, and a 1 x 1 has no tube that tells.
    #[test]
    fn grooved_tiles_take_studs() {
        let one = part("tile1", &tile(20.0, 4.0), &[]);
        assert_eq!(at(&one, ConnKind::AntiStud), [Vec3::new(0.0, 8.0, 0.0)]);
        // The 1 x 2 has a post between its two places.
        let two = part("tile2", &(tile(40.0, 4.0) + "1 16 0 8 0 1 0 0 0 -1 0 0 0 1 stud3.dat\n"), &["stud3"]);
        assert_eq!(at(&two, ConnKind::AntiStud), [Vec3::new(-10.0, 8.0, 0.0), Vec3::new(10.0, 8.0, 0.0)]);
        // No room for a stud: a hollow only 2 deep, and a solid block.
        assert!(at(&part("shallow", &tile(20.0, 6.0), &[]), ConnKind::AntiStud).is_empty());
        assert!(at(&part("solid", &block([-10.0, 0.0, -10.0], [10.0, 8.0, 10.0]), &[]), ConnKind::AntiStud).is_empty());
    }

    /// LDraw's pieces tell where a clip holds its bar and where hinges and balls turn, however they lie.
    #[test]
    fn pieces_tell_what_connects() {
        let body = "1 16 0 0 -20 1 0 0 0 1 0 0 0 1 clip6.dat\n1 16 30 2 0 0 0 -1 0 1 0 1 0 0 clh6.dat\n1 16 0 50 0 1 0 0 0 1 0 0 0 1 joint8ball.dat\n";
        let g = part("pieces", &(block([-10.0, 0.0, -10.0], [10.0, 8.0, 10.0]) + body), &["clip6", "clh6", "joint8ball"]);
        assert_eq!(at(&g, ConnKind::Clip), [Vec3::new(0.0, 2.0, -20.0)]);
        assert_eq!(at(&g, FINGER), [Vec3::new(40.0, 2.0, 0.0)]);
        assert_eq!(at(&g, BALL_8), [Vec3::new(0.0, 50.0, 0.0)]);
        let hinge = g.conns.iter().find(|c| c.kind == FINGER).unwrap();
        assert!(hinge.axis.z.abs() > 0.99, "{hinge:?}");
        assert!(BALL_8.mates(SOCKET_8) && FINGER.mates(FINGERS) && !FINGER.mates(FINGER));
    }

    /// Both halves of a pair point at each other, or the Connect tool would turn one inside the other.
    #[test]
    fn pairs_point_at_each_other() {
        for (a, b) in [("2429", "2430"), ("3680", "3679"), ("39370", "52629")] {
            let [a, b] = [a, b].map(|p| of_part(p, Mat4::IDENTITY).next().unwrap());
            assert!(a.kind.mates(b.kind) && a.axis.dot(b.axis) < -0.99, "{a:?} {b:?}");
        }
    }

    /// Bricks in line: pushed into each other they collide, touching or barely in they don't.
    #[test]
    fn bricks_in_line_collide() {
        let all = (Vec3::splat(-500.0), Vec3::splat(500.0));
        let brick = part("block", &block([-40.0, 0.0, -20.0], [40.0, 24.0, 20.0]), &[]);
        let hit = |g: &PartGeom, x: f32, y: f32, z: f32| {
            // Also when the two stand turned in the model.
            let turned = Mat4::from_rotation_y(0.6);
            let [a, b] = [Mat4::IDENTITY, turned].map(|m| bodies_cross(&brick, &m, g, &(m * Mat4::from_translation(Vec3::new(x, y, z))), all.0, all.1));
            assert_eq!(a, b, "turned, it is judged otherwise: {x} {y} {z}");
            a
        };
        for (x, y, z) in [(76.0, 0.0, 0.0), (0.0, 20.0, 0.0), (0.0, 0.0, 36.0), (40.0, 0.0, 0.0), (0.0, 0.0, 0.0), (40.0, 12.0, 0.0)] {
            assert!(hit(&brick, x, y, z), "{x} {y} {z}");
        }
        for (x, y, z) in [(80.0, 0.0, 0.0), (77.0, 0.0, 0.0), (0.0, 24.0, 0.0), (0.0, 21.0, 0.0), (0.0, 0.0, 40.0), (80.0, 24.0, 0.0)] {
            assert!(!hit(&brick, x, y, z), "{x} {y} {z}");
        }
    }

    /// What fills an opening lies on its walls all round and doesn't collide: a motor in a frame, a post
    /// in a hollow stud.
    #[test]
    fn a_tight_fit_does_not_collide() {
        let all = (Vec3::splat(-500.0), Vec3::splat(500.0));
        let post = part("post", &block([-10.0, -20.0, -10.0], [10.0, 28.0, 10.0]), &[]);
        // A frame 60 x 60 round an opening of 20 x 20.
        let bars = [([-30.0, -30.0], [30.0, -10.0]), ([-30.0, 10.0], [30.0, 30.0]), ([-30.0, -10.0], [-10.0, 10.0]), ([10.0, -10.0], [30.0, 10.0])];
        let frame = part("frame", &bars.map(|(a, b)| block([a[0], 0.0, a[1]], [b[0], 8.0, b[1]])).concat(), &[]);
        let hit = |x: f32| bodies_cross(&frame, &Mat4::IDENTITY, &post, &Mat4::from_translation(Vec3::X * x), all.0, all.1);
        assert!(!hit(0.0));
        assert!(hit(8.0), "pushed into the frame");
        // A beam in the recess beside a hub that is wide above and narrow below.
        let hub = part("hub", &(block([-80.0, -48.0, -110.0], [80.0, 0.0, 10.0]) + &block([-80.0, 0.0, -90.0], [80.0, 24.0, -10.0])), &[]);
        let beam = part("beam", &block([-160.0, 0.0, -10.0], [160.0, 24.0, 10.0]), &[]);
        assert!(!bodies_cross(&beam, &Mat4::IDENTITY, &hub, &Mat4::IDENTITY, all.0, all.1));
        assert!(!bodies_cross(&hub, &Mat4::IDENTITY, &beam, &Mat4::IDENTITY, all.0, all.1));
    }

    /// A clip drawn with no piece of its own: a round wall that holds a bar over more than half of it and
    /// leaves a way in.
    #[test]
    fn a_round_wall_with_an_opening_is_a_clip() {
        // `turned` about the bar, from y -4 to 4 round it.
        let wall = |inward: bool, piece: &str, radius: f32, turned: f32| {
            let (c, s) = ((turned.to_radians()).cos() * radius, (turned.to_radians()).sin() * radius);
            format!("{}1 16 20 -4 0 {c} 0 {} 0 8 0 {s} 0 {c} {piece}.dat\n", if inward { "0 BFC INVERTNEXT\n" } else { "" }, -s)
        };
        let made = |name: &str, body: String| {
            let g = part(name, &format!("0 BFC CERTIFY CCW\n{}{body}", block([-10.0, 0.0, -10.0], [10.0, 8.0, 10.0])), &["1-4cyli", "5-8cyli", "5-16cyli", "2-4cyli", "clip5"]);
            g.conns.iter().filter(|c| c.kind == ConnKind::Clip).copied().collect::<Vec<_>>()
        };
        let piece = "1 16 20 0 0 1 0 0 0 1 0 0 0 1 clip5.dat\n".to_string();
        for (name, body) in [("whole", wall(true, "5-8cyli", 4.0, 0.0)), ("known already", piece + &wall(true, "5-8cyli", 4.0, 0.0)), ("halves", wall(true, "5-16cyli", 4.0, 0.0) + &wall(true, "5-16cyli", 4.0, 112.5))] {
            let c = made(name, body);
            assert_eq!(c.len(), 1, "{name}: {c:?}");
            assert!(c[0].pos.distance(Vec3::new(20.0, 0.0, 0.0)) < 0.01 && c[0].axis.y.abs() > 0.99, "{name}: {c:?}");
            assert_eq!((c[0].lo, c[0].hi), (-4.0, 4.0), "{name}");
        }
        for (name, body) in [
            ("the outside of a rod", wall(false, "5-8cyli", 4.0, 0.0)),
            ("a rounded corner", wall(true, "1-4cyli", 4.0, 0.0)),
            ("half round, which holds nothing", wall(true, "2-4cyli", 4.0, 0.0)),
            ("too wide for a bar", wall(true, "5-8cyli", 6.0, 0.0)),
            ("short like a hinge's socket", wall(true, "5-8cyli", 4.0, 0.0).replace(" 0 8 0 ", " 0 4 0 ")),
            ("long like a groove", wall(true, "5-8cyli", 4.0, 0.0).replace(" 0 8 0 ", " 0 14 0 ")),
            ("no way in", wall(true, "5-8cyli", 4.0, 0.0) + &block([25.0, -4.0, -8.0], [26.0, 4.0, 0.0]) + &block([18.0, -4.0, -8.0], [26.0, 4.0, -5.0])),
            ("something in it", wall(true, "5-8cyli", 4.0, 0.0) + &block([19.0, -4.0, -1.0], [21.0, 4.0, 1.0])),
        ] {
            let c = made(&name.replace([' ', ','], ""), body);
            assert!(c.is_empty(), "{name}: {c:?}");
        }
    }

    /// Every kind of door, window or lid in the list has a frame that takes it, and the other way round.
    #[test]
    fn doors_and_frames_go_together() {
        let numbers = ["60596", "30179", "60599", "28327", "3853", "6556", "60594", "40242", "3581", "4130", "4132", "4532"];
        let doors = ["60616a", "30178c01", "60623", "60797c01", "3854", "2529", "3856", "60608", "3644", "3582", "4131", "4133", "4533"];
        let goes = |a: &str, b: &str| ConnKind::Joint(6, upright_hinges(a).0).mates(ConnKind::Joint(6, upright_hinges(b).0));
        for frame in numbers {
            assert!(doors.iter().any(|d| goes(frame, d)), "{frame}");
        }
        for door in doors {
            assert!(numbers.iter().any(|f| goes(f, door)), "{door}");
        }
        assert!(!goes("60596", "3854"), "a window's shutter is no door");
    }

    /// Parts LDraw keeps under a second number (55529 is 48729a, 4289538 is 48729, which is 48729a) connect
    /// as the one they stand for.
    #[test]
    fn another_name_for_a_part_connects_alike() {
        let g = part("alias", "1 16 0 0 0 1 0 0 0 1 0 0 0 1 48729a.dat\n", &["48729a"]);
        assert_eq!(at(&g, ConnKind::Clip), [Vec3::ZERO]);
        let dir = std::env::temp_dir().join(format!("brickcraft-alias2-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        for (name, of) in [("second", "0 !CATEGORY Obsolete\n0 !KEYWORDS old\n1 0 0 5 0 1 0 0 0 1 0 0 0 1 first.dat"), ("first", "1 16 0 0 7 1 0 0 0 1 0 0 0 1 48729a.dat"), ("48729a", "4 16 -1 0 -1 1 0 -1 1 0 1 -1 0 1"), ("52629", "1 16 0 0 0 24 0 0 0 24 0 0 0 24 48729a.dat")] {
            std::fs::write(dir.join("parts").join(format!("{name}.dat")), format!("0 {name}\n{of}\n")).unwrap();
        }
        let g = Library::new(Some(dir.clone())).part("second.dat");
        assert_eq!(at(&g, ConnKind::Clip), [Vec3::new(0.0, 5.0, 7.0)]);
        // A part known by its own number is that, even if it is drawn as one piece (a ball).
        let g = Library::new(Some(dir.clone())).part("52629.dat");
        assert_eq!(at(&g, ConnKind::Joint(1, 23)), [Vec3::ZERO]);
        assert!(at(&g, ConnKind::Clip).is_empty());
        std::fs::remove_dir_all(&dir).ok();
        // Only where it is all there is: elsewhere the pieces may be joined already.
        let g = part("made-of", &("1 16 0 0 0 1 0 0 0 1 0 0 0 1 48729a.dat\n".to_string() + &block([-10.0, 30.0, -10.0], [10.0, 38.0, 10.0])), &["48729a"]);
        assert!(at(&g, ConnKind::Clip).is_empty());
    }
}
