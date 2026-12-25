//! Clips, bars, hinges and ball joints read from the LDraw library itself, for parts Studio has no
//! connection file for: always so on a computer without Studio. LDraw draws them with a few pieces of
//! its own (`clip6.dat`, `clh4.dat`...), whose notes and shapes say where the bar lies and what turns.
//! Positions are LDraw units in the piece's or part's own frame.

use crate::ldraw::{Conn, ConnKind};
use glam::{Mat4, Vec3};

/// The radius of a bar, and the least length of a round rod that counts as one: as long as a clip is wide.
pub const BAR: (f32, f32) = (4.0, 8.0);

/// The two sides of a click hinge: the double finger, and the single one that goes between.
const FINGERS: ConnKind = ConnKind::Joint(6, 26);
const FINGER: ConnKind = ConnKind::Joint(6, 27);
/// A ball of 8 units (its pieces are called "Joint-8") and its socket. Numbers of BrickCraft's own.
const SOCKET_8: ConnKind = ConnKind::Joint(1, 900);
const BALL_8: ConnKind = ConnKind::Joint(1, 901);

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
        // Click hinges turn 10 units off the side they stand on, or 7 over a plate's top.
        "clh1" | "clh3" | "clh6" | "clh6d" | "clh6u" | "clh15" => joint(FINGER, [0.0, 0.0, -10.0]),
        "clh2" | "clh9" | "clh12" | "clh13" => joint(FINGER, [0.0, -7.0, 0.0]),
        "clh8" => joint(FINGER, [0.0, 0.0, -7.0]),
        "clh4" | "clh7" | "clh10" | "clh11" => joint(FINGERS, [0.0, 0.0, 4.0]),
        "clh5" | "clh14" => joint(FINGERS, [0.0, 0.0, 10.0]),
        // A minifig's arm, right or left, plain or printed: the mouth of its sleeve.
        "3818s01" => Some((ConnKind::Joint(6, 8), [-5.0, 18.9, -9.9], [0.0, S, -S], 0.0)),
        "joint8ball" => Some((BALL_8, [0.0; 3], Z, 0.0)),
        "joint8socket1" | "joint8socket2" | "joint8socket3" => Some((SOCKET_8, [0.0; 3], Z, 0.0)),
        _ => None,
    }
}

/// The joints of parts drawn without a piece that tells: hinge plates, the 2 x 2 turntable, a minifig's
/// hand, and the large ball of a castor. Both halves of a pair point at each other.
fn whole_part(name: &str) -> &'static [At] {
    const UP: [f32; 3] = [0.0, -1.0, 0.0];
    match name {
        "2429" => &[(ConnKind::Joint(6, 60), [0.0, 4.0, 0.0], UP, 0.0)],
        "2430" => &[(ConnKind::Joint(6, 61), [0.0, 4.0, 0.0], Y, 0.0)],
        "3680" => &[(ConnKind::Joint(6, 70), [0.0, 4.0, 0.0], UP, 0.0)],
        "3679" => &[(ConnKind::Joint(6, 71), [0.0, 4.0, 0.0], Y, 0.0)],
        // The end of the peg that stays outside the sleeve.
        "3820" => &[(ConnKind::Joint(6, 9), [0.0; 3], Z, 0.0)],
        // LDraw's assembled 39370c01 has the ball there.
        "39370" => &[(ConnKind::Joint(1, 22), [0.0, 46.0, 0.0], Y, 0.0)],
        "52629" => &[(ConnKind::Joint(1, 23), [0.0; 3], UP, 0.0)],
        _ => &[],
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

/// The connections of the part `file` that none of its pieces tell of.
pub fn of_part(file: &str) -> impl Iterator<Item = Conn> {
    whole_part(file.trim_end_matches(".dat")).iter().map(|p| placed(*p, &Mat4::IDENTITY))
}

/// A round rod drawn by a full cylinder placed by `m`, when it is one that clips hold.
pub fn rod(m: &Mat4) -> Option<Conn> {
    let along = m.y_axis.truncate();
    let round = [m.x_axis, m.z_axis].iter().all(|a| (a.truncate().length() - BAR.0).abs() < 0.1);
    (round && along.length() >= BAR.1).then(|| Conn { kind: ConnKind::Bar, pos: m.w_axis.truncate(), axis: along.normalize(), lo: 0.0, hi: along.length() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ldraw::{bodies_cross, Library, PartGeom};
    use std::sync::Arc;

    /// The part `body` draws, from a parts library of its own: nothing Studio knows, on any computer.
    fn part(name: &str, body: &str, pieces: &[&str]) -> Arc<PartGeom> {
        let dir = std::env::temp_dir().join(format!("brickcraft-shapes-{name}-{}", std::process::id()));
        for d in ["parts", "p"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let file = format!("zz-{name}.dat");
        std::fs::write(dir.join("parts").join(&file), format!("0 Test {name}\n{body}")).unwrap();
        for p in pieces {
            std::fs::write(dir.join("p").join(format!("{p}.dat")), "0 Piece\n4 16 -1 0 -1 1 0 -1 1 0 1 -1 0 1\n").unwrap();
        }
        let g = Library::new(Some(dir.clone())).part(&file);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!g.missing);
        g
    }

    /// The six sides of a box.
    fn block(a: [f32; 3], b: [f32; 3]) -> String {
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
            let (a, b) = (of_part(a).next().unwrap(), of_part(b).next().unwrap());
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
}
