//! The machines of a land as they are built of bricks (`motion::machines` tells what they do): what moves, what stands
//! round it, and a board with numbers.

use super::bricks::{self, Kit};
use crate::motion::machines::{Kind, Machine};
use crate::motion::things::Thing;
use glam::{DQuat, DVec2, DVec3, Mat4, Vec3};

/// One of them on a land: how big (how many studs an arena reaches from its middle), how high it lifts (LDU) or how many
/// cars there are, where (studs), how it is turned, and how high it stands (LDU).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Site {
    pub kind: Kind,
    pub size: usize,
    pub high: f64,
    pub at: DVec2,
    pub yaw: f64,
    pub up: f64,
}

const HALF: [[f64; 2]; 3] = [[18.0, 22.0], [24.0, 30.0], [36.0, 44.0]];
/// The bricks that a cannon has.
const SHOTS: usize = 36;
/// How thick a plate with tiles on it is.
const SLAB: f64 = 16.0;

/// Half as wide and deep as the place where it works (studs).
pub fn half(kind: Kind, size: usize) -> DVec2 {
    match kind {
        Kind::Cannon => DVec2::splat([6.0, 6.0, 8.0][size]),
        Kind::Rivals => DVec2::splat(size as f64),
        Kind::Press => DVec2::new([20.0, 27.0, 38.0][size], [16.0, 22.0, 32.0][size]),
        _ => HALF[size].into(),
    }
}

/// How deep the ground is dug out there (plates).
pub fn pit(kind: Kind) -> f64 {
    match kind {
        Kind::Lift | Kind::Scales => 2.0,
        Kind::Shaker => 4.0,
        _ => 0.0,
    }
}

/// How far around its middle it reaches (studs).
pub fn reach(kind: Kind, size: usize) -> f64 {
    let h = half(kind, size);
    if kind == Kind::Rivals {
        return h.x + 8.0;
    }
    h.length() + if kind == Kind::Press { h.x } else { 12.0 }
}

/// Which colour a point of it has.
type Colour<'a> = &'a dyn Fn(usize, usize) -> u32;

/// Fills `wide` by `deep` studs with the largest of these parts, each of one colour, with their tops at `up`.
fn laid(k: &mut Kit, [wide, deep]: [usize; 2], list: &[([usize; 2], &str)], up: f64, colour: Colour) {
    let mut done = vec![false; wide * deep];
    for j in 0..deep {
        for i in 0..wide {
            if done[j * wide + i] {
                continue;
            }
            let c = colour(i, j);
            let fits = |[w, d]: [usize; 2]| i + w <= wide && j + d <= deep && (j..j + d).all(|j| (i..i + w).all(|i| !done[j * wide + i] && colour(i, j) == c));
            let all = list.iter().flat_map(|(s, n)| [(*s, *n, 0), ([s[1], s[0]], *n, 1)]);
            let Some(([w, d], name, turn)) = all.into_iter().find(|l| fits(l.0)) else { continue };
            k.part(name, c, [(i as f64 + w as f64 / 2.0 - wide as f64 / 2.0) * 20.0, up, (j as f64 + d as f64 / 2.0 - deep as f64 / 2.0) * 20.0], turn);
            (j..j + d).for_each(|j| done[j * wide + i..j * wide + i + w].fill(true));
        }
    }
}

/// A plate with tiles on it and a chequered edge.
fn slab(half: DVec2, edge: [u32; 2]) -> Kit {
    const PLATES: [([usize; 2], &str); 6] = [([16, 8], "92438.dat"), ([8, 8], "41539.dat"), ([12, 6], "3028.dat"), ([8, 4], "3035.dat"), ([4, 2], "3020.dat"), ([2, 2], "3022.dat")];
    const TILES: [([usize; 2], &str); 4] = [([6, 6], "10202.dat"), ([4, 4], "1751.dat"), ([4, 2], "87079.dat"), ([2, 2], "3068b.dat")];
    let size = (half * 2.0).as_usizevec2().to_array();
    let mut k = Kit::fine(6.0);
    laid(&mut k, size, &PLATES, 8.0, &|_, _| 72);
    let [w, d] = size;
    laid(&mut k, size, &TILES, SLAB, &|i, j| if i < 2 || j < 2 || i >= w - 2 || j >= d - 2 { edge[(i / 2 + j / 2) % 2] } else { 71 });
    let (low, high) = ([-half.x * 20.0, 0.0, -half.y * 20.0], [half.x * 20.0, SLAB, half.y * 20.0]);
    k.fills(low, high, edge[0]);
    k.plain.block([low[0] + 40.0, 1.0, low[2] + 40.0], [high[0] - 40.0, SLAB + 0.3, high[2] - 40.0], 71);
    k
}

/// How many studs a point of the numbers has.
fn point(size: usize) -> usize {
    [1, 2, 2][size]
}

/// A place of the numbers: a digit, or nothing. It is read from behind (or from ahead).
fn number(n: Option<usize>, px: usize, ahead: bool) -> Kit {
    let mut k = Kit::fine(4.0);
    let points = n.and_then(|n| bricks::letter(char::from(b'0' + n as u8)));
    let (studs, rows) = (6 * px, 7 * px);
    let lit = |row: usize, stud: usize| points.is_some_and(|p| stud / px < 5 && p[6 - row / px] >> (4 - stud / px) & 1 == 1);
    let side = if ahead { -10.0 } else { 10.0 };
    for row in 0..rows {
        let up = row as f64 * 24.0;
        let mut from = 0;
        while from < studs {
            let on = lit(row, from);
            let to = (from..studs).find(|s| lit(row, *s) != on).unwrap_or(studs);
            let half = studs as f64 * 10.0;
            let x = if ahead { from as f64 * 20.0 - half } else { half - to as f64 * 20.0 };
            let first = k.count();
            k.row([x, up, side], to - from, [8, 4][row % 2], if on { 14 } else { 0 });
            let wide = (to - from) as f64 * 20.0;
            k.plain.face([[x, up], [x + wide, up], [x + wide, up + 24.0], [x, up + 24.0]].map(|p| DVec3::new(p[0], -p[1], side * 2.0)), if on { 14 } else { 0 });
            if on {
                k.glows(first, 1.6);
            }
            from = to;
        }
    }
    k
}

/// What one of the things of a machine is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    Moves,
    Stands,
    /// A brick that is shot.
    Shot,
    /// A car of a derby.
    Rival,
    /// The numbers, from the highest place on.
    Number(usize),
}

/// One of them: how it looks, where it is built (from the middle of the machine), and what it weighs.
pub struct Piece {
    pub kit: Kit,
    pub at: DVec3,
    /// How it is turned (radians).
    pub turn: f64,
    pub role: Role,
    pub thing: Thing,
}

fn of(kit: Kit, at: [f64; 3], role: Role, grams: f64) -> Piece {
    let thing = Thing::solid(&kit.plain.solids, grams, role != Role::Shot);
    Piece { kit, at: DVec3::new(at[0], -at[1], at[2]), turn: 0.0, role, thing }
}

/// Everything that a machine is built of, and what it is.
pub fn built(s: &Site) -> (Vec<Piece>, Machine) {
    let half = half(s.kind, s.size);
    let (hx, hz) = (half.x * 20.0, half.y * 20.0);
    let mut out = Vec::new();
    let mut m = Machine::new(s.kind, half * 20.0, 0.0, 0.0);
    // Its board stands ahead of it, high enough to drive out under it.
    let (mut board, mut foot, mut ahead) = (-(hz + 160.0), [240.0, 480.0, 480.0][s.class()], false);
    match s.kind {
        Kind::Lift => {
            m.high = s.high;
            out.push(of(slab(half, [14, 0]), [0.0, -SLAB, 0.0], Role::Moves, 500.0));
            let n = ((s.high + 100.0) / 240.0).ceil() as usize;
            let top = n as f64 * 240.0;
            let mut k = Kit::fine(8.0);
            let (x, z) = (hx + 30.0, hz - 40.0);
            for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                for j in 0..n {
                    k.part("95347.dat", [4, 15][j % 2], [sx * x, top - 240.0 * j as f64, sz * z], 0);
                }
                for j in 0..n {
                    k.plain.block([sx * x - 20.0, 240.0 * j as f64, sz * z - 20.0], [sx * x + 20.0, 240.0 * (j + 1) as f64, sz * z + 20.0], [4, 15][(n - 1 - j) % 2]);
                }
                k.solid([sx * x - 20.0, 0.0, sz * z - 20.0], [sx * x + 20.0, top, sz * z + 20.0]);
            }
            for sx in [-1.0, 1.0] {
                // (beams from one tower to the other, and one over both)
                for up in (4..n).step_by(4).map(|j| j as f64 * 240.0) {
                    k.file([sx * x, up - 24.0, -z + 20.0], ((2.0 * z - 40.0) / 20.0) as usize, 8, 71);
                    k.plain.block([sx * x - 10.0, up - 24.0, -z + 20.0], [sx * x + 10.0, up, z - 20.0], 71);
                }
                k.file([sx * x, top, -z - 20.0], ((2.0 * z + 40.0) / 20.0) as usize, 8, 14);
                k.plain.block([sx * x - 10.0, top, -z - 20.0], [sx * x + 10.0, top + 24.0, z + 20.0], 14);
            }
            out.push(of(k, [0.0; 3], Role::Stands, 5000.0));
        }
        Kind::Scales => out.push(of(slab(half, [15, 1]), [0.0, -SLAB, 0.0], Role::Moves, 500.0)),
        Kind::Shaker => {
            for (z, x) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
                out.push(of(slab(half / 2.0, [25, 15]), [x * hx / 2.0, -SLAB, z * hz / 2.0], Role::Moves, 500.0));
            }
        }
        Kind::Press => {
            m.force = [30.0, 60.0, 120.0][s.size];
            let rows = [5, 7, 9][s.size];
            let deep = half.y as usize * 2;
            let rods = |k: &mut Kit, way: f64| {
                // The rods that push it, one over the other near each end.
                let (long, up) = (half.x as usize + 4, (rows / 2) as f64 * 24.0);
                for z in [-hz * 0.6, hz * 0.6] {
                    for u in [up, up + 24.0] {
                        let x = if way > 0.0 { -40.0 - long as f64 * 20.0 } else { 0.0 };
                        k.row([x + 20.0 * way, u, z], long, 8, 72);
                    }
                    let (a, b) = (way * -20.0, way * (-20.0 - long as f64 * 20.0));
                    k.plain.block([a.min(b), up, z - 10.0], [a.max(b), up + 48.0, z + 10.0], 72);
                }
            };
            for way in [1.0, -1.0] {
                let mut k = bricks::block([2, deep], rows, &[14, 0], Some(72), 0.0);
                rods(&mut k, way);
                out.push(of(k, [-way * (hx + 20.0), 1.0, 0.0], Role::Moves, 500.0));
            }
            for way in [1.0, -1.0] {
                out.push(of(bricks::block([6, deep], rows + 1, &[4, 4, 320], Some(72), 0.0), [-way * (hx + 160.0), 0.0, 0.0], Role::Stands, 2000.0));
            }
        }
        Kind::Rivals => {
            // (how each looks depends on what it has lost)
            out.extend(super::rivals::begin(s.high as usize, hx).into_iter().map(|(at, turn)| Piece { kit: Kit::default(), at, turn, role: Role::Rival, thing: super::rivals::solid() }));
        }
        Kind::Cannon => {
            // (it looks ahead; the board is behind it and is read from ahead)
            (board, foot, ahead) = (hz + 340.0, 240.0, true);
            let half = half.x as usize;
            out.push(of(bricks::block([half * 2 - 2, half * 2 - 2], 1, &[72], Some(71), 0.0), [0.0; 3], Role::Stands, 100.0));
            let mut k = bricks::block([6, 6], 3, &[4, 320, 4], Some(4), 0.0);
            let (up, out_to) = (36.0, 200.0);
            for j in 0..6 {
                // (round bricks one after another, lying)
                let to = Mat4::from_translation(Vec3::new(0.0, -up as f32, -(60.0 + 24.0 * (j + 1) as f32))) * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
                k.lying("3941.dat", if j == 5 { 4 } else { 0 }, to);
            }
            k.plain.block([-18.0, up - 18.0, -out_to - 4.0], [18.0, up + 18.0, -60.0], 0);
            k.solid([-18.0, up - 18.0, -out_to - 4.0], [18.0, up + 18.0, -60.0]);
            out.push(of(k, [0.0, 32.0, 0.0], Role::Moves, 100.0));
            m.high = 32.0 + up;
            for n in 0..SHOTS {
                let mut k = Kit::default();
                let c = [4, 14, 1, 2, 25][n % 5];
                k.part("3001.dat", c, [0.0, 24.0, 0.0], 0);
                k.fills([-39.6, 0.0, -19.6], [39.6, 24.0, 19.6], c);
                let (row, x, z) = (n / 9, n % 3, n / 3 % 3);
                out.push(of(k, [(x as f64 - 1.0) * 81.0, 24.05 * row as f64, hz + 60.0 + z as f64 * 41.0], Role::Shot, 2.32));
            }
        }
    }
    // The board: what it is about, and four numbers under it.
    let px = point(s.class());
    let text = ["DROP CM", "HITS", "GRAMS", "NEWTONS", "SHAKES %", "RIVALS"][s.kind as usize];
    let digits = 24 * px;
    let studs = (text.chars().count() * 6 + 3).max(digits + 2).next_multiple_of(2);
    let high = 7 * px + 2;
    let mut k = Kit::fine(4.0);
    let towers = (foot / 240.0) as usize;
    bricks::posts(&mut k, studs as f64 * 10.0 - 40.0, towers, false);
    let (w, back) = (studs as f64 * 10.0, if ahead { 10.0 } else { -10.0 });
    for row in 0..high {
        k.row([-w, foot + row as f64 * 24.0, back], studs, [8, 4][row % 2], 0);
        // (round the numbers)
        let edge = row == 0 || row == high - 1;
        let sides = if edge { vec![(-w, studs)] } else { vec![(-w, (studs - digits) / 2), (digits as f64 * 10.0, (studs - digits) / 2)] };
        for (x, n) in sides {
            k.row([x, foot + row as f64 * 24.0, -back], n, 8, 0);
        }
    }
    let top = foot + high as f64 * 24.0;
    k.plain.block([-w, foot, back.min(0.0) * 2.0], [w, top, back.max(0.0) * 2.0], 0);
    k.solid([-w, foot, -20.0], [w, top, 20.0]);
    bricks::board(&mut k, text, [1, 1], studs, top, [15, [4, 1, 1, 4, 25, 4][s.kind as usize]], 0.8);
    out.push(of(k, [0.0, 0.0, board], Role::Stands, 1000.0));
    let way = if ahead { -1.0 } else { 1.0 };
    for n in 0..4 {
        let mut k = number(None, px, ahead);
        k.solid([-60.0 * px as f64, 0.0, -20.0], [60.0 * px as f64, 168.0 * px as f64, 20.0]);
        out.push(of(k, [way * (1.5 - n as f64) * 120.0 * px as f64, foot + 24.0, board], Role::Number(n), 50.0));
    }
    (out, m)
}

/// How each of the ten digits looks, and nothing.
pub fn numbers(size: usize, ahead: bool) -> Vec<Kit> {
    (0..10).map(Some).chain([None]).map(|n| number(n, point(size), ahead)).collect()
}

/// Which of `numbers` each of the four places shows.
pub fn shown(x: f64) -> [usize; 4] {
    let x = x.round().clamp(0.0, 9999.0) as usize;
    std::array::from_fn(|k| {
        let by = [1000, 100, 10, 1][k];
        if x < by && k < 3 { 10 } else { x / by % 10 }
    })
}

/// A machine that stands on a floor: what it is, which of the laid things are its numbers, and which mesh is a 0.
#[derive(Clone)]
pub struct Installed {
    /// Its things are counted from its first one.
    pub machine: Machine,
    pub first: usize,
    pub numbers: [usize; 4],
    pub digits: usize,
    /// How each car of a derby looks, whole and with less and less on it, and how their wheels look.
    pub rivals: Vec<[usize; 3]>,
    pub wheel: usize,
}

impl Site {
    /// Small, medium or large: how big its board is.
    pub fn class(&self) -> usize {
        if self.kind == Kind::Rivals { usize::from(self.size > 80) + usize::from(self.size > 160) } else { self.size }
    }

    /// Where it stands in the frame of the land, and how it is turned.
    pub fn place(&self) -> (DVec3, DQuat) {
        (DVec3::new(self.at.x * 20.0, -self.up, self.at.y * 20.0), DQuat::from_rotation_y(self.yaw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Editor;
    use crate::motion::drive::tests::robot;
    use crate::play::tests::playing;
    use crate::play::Wish;
    use serde_json::json;

    const FRAME: f64 = 1.0 / 60.0;

    /// A car that stands on a machine (or before it).
    fn on(what: serde_json::Value, start: [f64; 2]) -> Editor {
        let mut ed = playing(robot());
        ed.lay_playground(&json!({ "ground": { "size": [300, 300], "high": 6, "paint": "concrete" }, "build": [what, { "what": "start", "at": start }] })).unwrap();
        ed
    }

    /// Lets time pass until the board shows something that `done` likes; how long that took.
    fn wait(ed: &mut Editor, most: f64, mut done: impl FnMut(&crate::play::Play, &Machine) -> bool) -> f64 {
        let mut t = 0.0;
        while t < most {
            ed.drive_on(FRAME, &Wish::default());
            t += FRAME;
            let p = ed.play();
            if done(p, &p.car.as_ref().unwrap().world.machines[0]) {
                return t;
            }
        }
        panic!("not in {most} s: {:?}", ed.play().car.as_ref().unwrap().world.machines[0].state);
    }

    fn high(p: &crate::play::Play) -> f64 {
        -p.car.as_ref().unwrap().weight().1.y
    }

    #[test]
    fn the_scales_show_what_the_car_weighs() {
        let mut ed = on(json!({ "what": "scales", "at": [0, 0] }), [0.0, 0.0]);
        let grams = ed.play().car.as_ref().unwrap().weight().0;
        wait(&mut ed, 6.0, |_, m| (m.state.reads - grams).abs() < grams * 0.01);
        // It stays so, also when everything has come to rest.
        for _ in 0..180 {
            ed.drive_on(FRAME, &Wish::default());
        }
        let p = ed.play();
        let reads = p.car.as_ref().unwrap().world.machines[0].state.reads;
        assert!((reads - grams).abs() < grams * 0.02, "{reads} g, not {grams}");
        // The board says it in numbers.
        let g = &p.ground.machines[0];
        let said: Vec<usize> = g.numbers.iter().map(|n| p.ground.look_of(*n) - g.digits).collect();
        assert_eq!(said, shown(reads));
        assert_eq!(shown(207.4), [10, 2, 0, 7]);
        assert_eq!(shown(0.0), [10, 10, 10, 0]);
    }

    #[test]
    fn the_lift_takes_it_up_and_lets_it_fall() {
        let mut ed = on(json!({ "what": "lift", "at": [0, 0], "high": 200 }), [0.0, 0.0]);
        let from = high(ed.play());
        wait(&mut ed, 12.0, |_, m| m.does() == "is at the top");
        let top = high(ed.play()) - from;
        assert!((top - 1600.0).abs() < 30.0, "{top}");
        wait(&mut ed, 4.0, |_, m| m.does() == "falls away");
        // It falls as fast as anything does, and with nothing under it.
        let mut fell = 0.0;
        let took = wait(&mut ed, 3.0, |p, _| {
            fell = f64::max(fell, p.car.as_ref().unwrap().speed_down());
            high(p) - from < 40.0
        });
        let free = (2.0f64 * 1600.0 / 24525.0).sqrt();
        assert!((took - free).abs() < 0.06, "{took:.3} s instead of {free:.3}");
        assert!(fell > (2.0f64 * 24525.0 * 1600.0).sqrt() * 0.93, "{fell}");
        assert!((ed.play().car.as_ref().unwrap().world.machines[0].state.reads - 64.0).abs() < 0.1);
    }

    #[test]
    fn the_lift_comes_down_again_when_the_car_drives_off() {
        let mut ed = on(json!({ "what": "lift", "at": [0, 0], "high": 60, "scale": 0 }), [0.0, 0.0]);
        wait(&mut ed, 12.0, |_, m| m.does() == "is at the top");
        for _ in 0..240 {
            ed.drive_on(FRAME, &Wish { ahead: 1.0, ..Wish::default() });
        }
        wait(&mut ed, 12.0, |_, m| m.does() == "waits for a car" && m.state.now[0] == 0.0);
    }

    #[test]
    fn the_cannon_hits_a_car_that_it_sees() {
        let mut ed = on(json!({ "what": "cannon", "at": [0, 0], "turn": 180 }), [-60.0, 8.0]);
        let was = ed.play().car.as_ref().unwrap().weight().1;
        wait(&mut ed, 6.0, |_, m| m.state.reads >= 10.0);
        let p = ed.play();
        let now = p.car.as_ref().unwrap().weight().1;
        // (the car looks at it: it is pushed back)
        assert!((now - was).z > 3.0, "{}", now - was);
        assert!(p.car.as_ref().unwrap().world.things.iter().all(|t| t.at.0.is_finite() && t.at.0.length() < 1e5));
        // It is left alone where it isn't seen.
        let mut ed = on(json!({ "what": "cannon", "at": [0, 0] }), [-60.0, 8.0]);
        for _ in 0..240 {
            ed.drive_on(FRAME, &Wish::default());
        }
        assert_eq!(ed.play().car.as_ref().unwrap().world.machines[0].state.reads, 0.0);
    }

    #[test]
    fn the_walls_press_as_hard_as_they_say_and_let_go() {
        let mut ed = on(json!({ "what": "press", "at": [0, 0] }), [0.0, 0.0]);
        ed.play().brittle = false;
        let mut most = 0.0f64;
        wait(&mut ed, 20.0, |p, m| {
            most = most.max(p.car.as_ref().unwrap().fastest());
            m.does() == "opens"
        });
        let reads = ed.play().car.as_ref().unwrap().world.machines[0].state.reads;
        assert!((48.0..66.0).contains(&reads), "{reads} N");
        // Nothing jumps about between them.
        assert!(most < 2000.0, "{most}");
        wait(&mut ed, 6.0, |_, m| m.does() == "waits until the car leaves");
    }

    #[test]
    fn the_plates_shake_it_and_come_to_rest() {
        let mut ed = on(json!({ "what": "shaker", "at": [0, 0] }), [0.0, 0.0]);
        wait(&mut ed, 4.0, |_, m| m.does() == "shakes all of it");
        let (mut low, mut top) = (f64::MAX, f64::MIN);
        wait(&mut ed, 8.0, |p, m| {
            (low, top) = (low.min(high(p)), top.max(high(p)));
            m.does() == "shakes left against right"
        });
        assert!(top - low > SHAKE * 1.7, "{}", top - low);
        wait(&mut ed, 12.0, |_, m| m.does() == "waits until the car leaves");
        // (a car without springs moves as the plates do)
        let m = &ed.play().car.as_ref().unwrap().world.machines[0];
        assert!((70.0..160.0).contains(&m.state.reads) && m.state.now == [0.0; 4], "{:?}", m.state);
    }
    const SHAKE: f64 = crate::motion::machines::SHAKES;

    #[test]
    fn rewind_brings_the_lift_back_too() {
        let mut ed = on(json!({ "what": "lift", "at": [0, 0], "high": 200 }), [0.0, 0.0]);
        wait(&mut ed, 12.0, |_, m| m.state.now[0] > 1200.0);
        ed.play().rewind(1.0);
        let p = ed.play();
        let m = &p.car.as_ref().unwrap().world.machines[0];
        let (up, car) = (m.state.now[0], high(p));
        assert!((100.0..1000.0).contains(&up), "{up}");
        assert!((car - up).abs() < 120.0, "the car is at {car}, the lift at {up}");
        // And from there on it goes up as before.
        wait(&mut ed, 12.0, |_, m| m.does() == "is at the top");
    }

    #[test]
    fn a_whole_stress_test_is_laid() {
        let mut ed = playing(robot());
        let n = crate::play::land::own("stress-test").unwrap();
        ed.floor(crate::play::floor::Do::Put(Box::new(crate::play::floor::Item { layout: n, ..crate::play::floor::Item::new(crate::play::floor::Kind::Land, 1) }))).unwrap();
        let made = ed.play().ground.land.clone().unwrap();
        assert_eq!(made.machines.len(), 5);
        assert!(!ed.play().car.as_ref().unwrap().in_the_way());
        let r = made.report();
        assert_eq!(r["look_at_this"], json!([]), "{r}");
    }
}
