//! The cars of a derby as they are built of bricks (`motion::rivals` tells how they drive): a body with a driver in it,
//! bonnet, engine and roof, and bumpers. That is also how they come apart, from the last to the first.

use super::bricks::{self, Kit};
use crate::motion::rivals::MOST;
use crate::motion::things::{Piece, Thing};
use glam::{DMat3, DVec2, DVec3, Mat4};
use std::ops::Range;

/// The two colours of each.
const PAINT: [[u32; 2]; MOST] = [[4, 15], [1, 14], [27, 0], [25, 0], [322, 15], [22, 14], [14, 4], [15, 1]];
/// How big its wheels are, how far they stand to the side, and before and behind the middle (LDU).
pub const RADIUS: f64 = 54.0;
const SIDE: f64 = 91.0;
const AXLE: f64 = 110.0;
const GRAMS: f64 = 240.0;

/// Where its wheels are in its frame: front ones first.
pub fn axles() -> [DVec3; 4] {
    [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].map(|(x, z)| DVec3::new(x * SIDE, -RADIUS, z * AXLE))
}

/// A wheel about its middle.
pub fn wheel() -> Kit {
    let mut k = Kit::default();
    rolls(&mut k, DVec3::ZERO);
    k
}

fn rolls(k: &mut Kit, at: DVec3) {
    let side = if at.x < 0.0 { 1.0 } else { -1.0f32 };
    let to = Mat4::from_translation(at.as_vec3()) * Mat4::from_rotation_y(side * std::f32::consts::FRAC_PI_2);
    k.together(|k| {
        k.lying("56145.dat", 71, to);
        k.lying("44309.dat", 0, to);
    });
    let (up, r) = (-at.y, RADIUS * 0.9);
    k.plain.block([at.x - 27.0, up - r, at.z - r], [at.x + 27.0, up + r, at.z + r], 0);
}

/// Car number `n` (from 0), or only these of its three groups of pieces: bumpers, what is on it, and all else; with its
/// wheels or without.
pub fn car(n: usize, which: Range<usize>, wheels: bool) -> Kit {
    let mut k = Kit::fine(3.0);
    let [own, other] = PAINT[n % MOST];
    if which.contains(&0) {
        // (as wide as its wheels, so that nothing gets caught in those)
        for (z, up, c, name, half) in [(-170.0, 48.0, 0, "6112.dat", 120.0), (-170.0, 72.0, 71, "3008.dat", 80.0), (170.0, 48.0, 0, "6112.dat", 120.0)] {
            k.part(name, c, [0.0, up + 24.0, z], 0);
            k.plain.block([-half, up, z - 10.0], [half, up + 24.0, z + 10.0], c);
        }
    }
    if which.contains(&1) {
        // The bonnet, with an engine that looks out of it, and its pipes.
        k.part("3032.dat", own, [0.0, 104.0, -120.0], 0);
        k.plain.block([-60.0, 96.0, -160.0], [60.0, 104.0, -80.0], own);
        k.part("3001.dat", 72, [0.0, 128.0, -120.0], 0);
        k.plain.block([-40.0, 104.0, -140.0], [40.0, 128.0, -100.0], 72);
        for x in [-30.0, -10.0, 10.0, 30.0] {
            k.part("3062b.dat", 71, [x, 152.0, -110.0], 0);
        }
        // The roof, with its number on it.
        k.together(|k| {
            k.part("3036.dat", own, [0.0, 176.0, 0.0], 1);
            let digit = bricks::letter(char::from(b'1' + (n % 9) as u8)).unwrap();
            for (row, line) in digit.iter().enumerate() {
                for stud in (0..5).filter(|s| line >> (4 - s) & 1 == 1) {
                    k.part("3024.dat", other, [40.0 - 20.0 * stud as f64, 184.0, -60.0 + 20.0 * row as f64], 0);
                }
            }
        });
        k.plain.block([-60.0, 168.0, -80.0], [60.0, 176.0, 80.0], own);
    }
    if which.contains(&2) {
        k.part("3027.dat", 72, [0.0, 48.0, 0.0], 1);
        for z in [-AXLE, AXLE] {
            k.part("3708.dat", 0, [0.0, RADIUS, z], 0);
        }
        for (r, c) in [(0, own), (1, other)] {
            let up = 48.0 + 24.0 * r as f64;
            for x in [-50.0, 50.0] {
                k.file([x, up, -160.0], 16, [8, 4][r], c);
            }
            for z in [-150.0, 150.0] {
                k.row([-40.0, up, z], 4, 4, c);
            }
            k.plain.block([-60.0, up, -160.0], [60.0, up + 24.0, 160.0], c);
        }
        // Bars along its sides, on bricks that reach out.
        for x in [-1.0, 1.0] {
            k.file([x * 110.0, 48.0, -50.0], 5, 3, 0);
            for z in [-40.0, 40.0] {
                k.part("3004.dat", 0, [x * 80.0, 72.0, z], 0);
            }
            let (a, b) = (x * 60.0, x * 120.0);
            k.plain.block([a.min(b), 48.0, -50.0], [a.max(b), 72.0, 50.0], 0);
        }
        k.part("3032.dat", own, [0.0, 104.0, 120.0], 0);
        for (x, z) in [(-50.0, -70.0), (50.0, -70.0), (-50.0, 70.0), (50.0, 70.0)] {
            k.part("14716.dat", own, [x, 168.0, z], 0);
            k.plain.block([x - 10.0, 96.0, z - 10.0], [x + 10.0, 168.0, z + 10.0], own);
        }
        k.fig([0.0, 48.0, 10.0], |s| bricks::hash(s + 40 * n as i64, 77));
        if wheels {
            axles().into_iter().for_each(|a| rolls(&mut k, a));
        }
    }
    k
}

/// How it runs into things: all that is as low as its bumpers, as one block that pushes bricks out of its way, and its
/// cabin. Only its wheels touch the ground, or its roof. Its weight is low.
pub fn solid() -> Thing {
    let room = |[x, a, z]: [f64; 3], [y, b, w]: [f64; 3]| (0..8).map(|k| DVec3::new([x, y][k & 1], -[a, b][k >> 1 & 1], [z, w][k >> 2 & 1])).collect::<Vec<_>>();
    let hulls = [room([-120.0, 12.0, -180.0], [120.0, 96.0, 180.0]), room([-60.0, 96.0, -80.0], [60.0, 184.0, 80.0])];
    let mut points = room([-120.0, 60.0, -180.0], [120.0, 96.0, 180.0]);
    points.extend(&hulls[1]);
    for a in axles() {
        let round = (0..8).map(|k| DVec2::from_angle((k as f64 + 0.5) * std::f64::consts::FRAC_PI_4) * RADIUS / (std::f64::consts::PI / 8.0).cos());
        points.extend(round.flat_map(|p| [-27.0, 27.0].map(|x| a + DVec3::new(x, p.y, p.x))));
    }
    let (w, h, l) = (200.0f64, 90.0f64, 330.0f64);
    let turn = DMat3::from_diagonal(DVec3::new(h * h + l * l, w * w + l * l, w * w + h * h) * GRAMS / 12.0);
    let pieces = hulls.iter().filter_map(|h| Piece::around(h)).collect();
    Thing::of(pieces, points, &[(GRAMS, DVec3::NEG_Y * 44.0, turn)], false)
}

/// Where each of `count` begins in an arena that reaches so far, and how it is turned: all round but where yours comes
/// in, looking at the middle.
pub fn begin(count: usize, reach: f64) -> Vec<(DVec3, f64)> {
    let apart = (280.0 / count as f64).min(48.0).to_radians();
    (0..count)
        .map(|k| {
            let a = (k as f64 - (count as f64 - 1.0) / 2.0) * apart;
            (DVec3::new(a.sin(), 0.0, -a.cos()) * reach * 0.7, std::f64::consts::PI - a)
        })
        .collect()
}

/// How it looks from where its wheels have rolled to.
pub fn wheel_at(k: usize, turned: glam::DQuat) -> Mat4 {
    Mat4::from_rotation_translation(turned.as_quat(), axles()[k].as_vec3())
}

#[cfg(test)]
mod tests {
    use crate::editor::Editor;
    use crate::motion::drive::tests::robot;
    use crate::motion::machines::Machine;
    use crate::play::Wish;
    use crate::play::tests::playing;
    use glam::DVec3;
    use serde_json::json;

    const FRAME: f64 = 1.0 / 60.0;

    fn derby(count: usize) -> Editor {
        let mut ed = playing(robot());
        // An arena with a wall that holds.
        let mut build = vec![json!({ "what": "rivals", "at": [0, 0], "count": count, "wide": 160 }), json!({ "what": "start", "at": [-60, 0] })];
        for k in 0..16 {
            let a = k as f64 * std::f64::consts::TAU / 16.0;
            build.push(json!({ "what": "block", "at": [84.0 * a.cos(), 84.0 * a.sin()], "turn": a.to_degrees(), "size": [4, 36], "high": 15, "firm": true }));
        }
        ed.lay_playground(&json!({ "ground": { "size": [240, 240], "high": 4, "paint": "dirt" }, "build": build })).unwrap();
        ed
    }

    fn arena(ed: &mut Editor) -> (Machine, Vec<(DVec3, DVec3, bool)>) {
        let w = &ed.play().car.as_ref().unwrap().world;
        let m = w.machines[0].clone();
        let all = m.parts.iter().map(|n| (w.things[*n].at.0, w.things[*n].v, w.things[*n].gone)).collect();
        (m, all)
    }

    #[test]
    fn rivals_wait_then_fight_and_fall_into_bricks() {
        let log = std::env::var("BC_DERBY").is_ok();
        let mut ed = derby(5);
        // Nobody moves before your car does.
        for _ in 0..60 {
            ed.drive_on(FRAME, &Wish::default());
        }
        let (m, was) = arena(&mut ed);
        assert_eq!((m.does(), m.left(), m.state.reads), ("waits for a car", 5, 5.0));
        assert!(was.iter().all(|r| r.1.length() < 20.0), "{was:?}");
        let radius = m.half.x;
        let (mut far, mut fastest, mut t, mut pieces) = (0.0f64, 0.0f64, 0.0, 0);
        while arena(&mut ed).0.left() > 1 && t < 150.0 {
            let w = if t < 1.5 { Wish { ahead: 1.0, ..Wish::default() } } else { Wish::default() };
            ed.drive_on(FRAME, &w);
            t += FRAME;
            let (m, all) = arena(&mut ed);
            for r in all.iter().filter(|r| !r.2) {
                far = far.max((r.0 - m.at).with_y(0.0).length());
                fastest = fastest.max(r.1.with_y(0.0).length());
                assert!(r.0.y > -600.0 && r.0.y < 50.0, "{t}: {:?}", r.0);
            }
            pieces = ed.play().ground.fallen.len();
            if log && (t / FRAME).round() as usize % 120 == 0 {
                let say = |k: usize| format!("{:.2}/{} {:4.0} {:4.0} v{:4.0}", m.state.minds[k].hurt, m.state.minds[k].lost, all[k].0.x / 20.0, all[k].0.z / 20.0, all[k].1.length());
                println!("{t:5.1} s, {} left, {pieces} pieces | {}", m.left(), (0..5).map(say).collect::<Vec<_>>().join(" | "));
            }
        }
        println!("{t:.0} s, {fastest:.0} LDU/s, {far:.0} of {radius:.0} from the middle, {pieces} pieces");
        assert!(t < 150.0 && t > 10.0, "{t}");
        assert!(far < radius * 1.25, "{far} of {radius}");
        assert!(fastest > 1200.0 && fastest < 9000.0, "{fastest}");
        assert!(pieces > 40, "{pieces}");
    }

    fn drive(ed: &mut Editor, ahead: f64, seconds: f64) {
        (0..(seconds / FRAME).round() as usize).for_each(|_| _ = ed.drive_on(FRAME, &Wish { ahead, ..Wish::default() }));
    }

    #[test]
    fn a_fight_goes_back_in_time_and_goes_on() {
        let mut ed = derby(4);
        let looks = |ed: &mut Editor| arena(ed).0.state.minds.map(|m| m.lost);
        let (whole, (_, start)) = (looks(&mut ed), arena(&mut ed));
        drive(&mut ed, 1.0, 1.0);
        // Until the first pieces come off one.
        for _ in 0..120 {
            if !ed.play().ground.fallen.is_empty() {
                break;
            }
            drive(&mut ed, 0.0, 0.5);
        }
        drive(&mut ed, 0.0, 1.0);
        let (m, _) = arena(&mut ed);
        assert!(m.state.minds.iter().any(|x| x.lost > 0) && looks(&mut ed) != whole);
        let p = ed.play();
        for _ in 0..60 * 120 {
            p.hold_back(true, FRAME);
        }
        p.hold_back(false, FRAME);
        let (m, now) = arena(&mut ed);
        assert!(m.state.minds.iter().all(|x| x.lost == 0 && x.hurt < 0.01), "{:?}", m.state.minds);
        assert!(looks(&mut ed) == whole && ed.play().ground.fallen.is_empty());
        assert!(now.iter().zip(&start).all(|(a, b)| a.0.distance(b.0) < 20.0 && !a.2), "{now:?} {start:?}");
        // And they fight again.
        drive(&mut ed, 1.0, 1.0);
        drive(&mut ed, 0.0, 4.0);
        let (m, now) = arena(&mut ed);
        assert!(m.does() == "fight" && now.iter().zip(&start).any(|(a, b)| a.0.distance(b.0) > 300.0));
    }

    #[test]
    fn when_all_are_out_the_next_round_begins() {
        let mut ed = derby(2);
        let start = arena(&mut ed).1;
        drive(&mut ed, 1.0, 1.0);
        for m in &mut ed.play().car.as_mut().unwrap().world.machines[0].state.minds {
            m.hurt = 1.0;
        }
        drive(&mut ed, 0.0, 0.5);
        let (m, all) = arena(&mut ed);
        assert!(m.does().starts_with("are all out") && m.state.reads == 0.0 && all.iter().all(|r| r.2));
        let bricks = ed.play().ground.fallen.len();
        assert_eq!(bricks, m.groups.iter().flatten().map(|g| g.len()).sum::<usize>(), "all that they were built of");
        drive(&mut ed, 0.0, 9.0);
        let (m, all) = arena(&mut ed);
        assert!(m.left() == 2 && all.iter().all(|r| !r.2), "{}", m.does());
        assert!(all.iter().zip(&start).all(|(a, b)| a.0.distance(b.0) < 900.0));
    }

    #[test]
    fn they_are_in_the_photo_and_on_the_map() {
        let mut ed = derby(3);
        let cam = ed.play_camera(1.6);
        let with = ed.play_scene(&cam, [320, 200]).triangles();
        for m in &mut ed.play().car.as_mut().unwrap().world.machines[0].state.minds {
            m.hurt = 0.5;
        }
        drive(&mut ed, 1.0, 1.0);
        let (m, _) = arena(&mut ed);
        assert!(m.state.minds[..3].iter().all(|x| x.lost == 1));
        assert!(with > 1000, "{with}");
        assert!(ed.play_scene(&cam, [320, 200]).triangles() > 1000);
        // The car can be put before them.
        let k = ed.play().car.as_ref().unwrap().world.machines.iter().position(|m| m.kind.word() == "rivals").unwrap();
        assert!(ed.play().visit(k).is_some());
    }

    /// How long a second of a derby takes to work out (with --nocapture).
    #[test]
    #[ignore]
    fn how_long_a_derby_takes() {
        let mut ed = playing(robot());
        ed.lay_playground(&serde_json::from_str(include_str!("../../assets/derby.json")).unwrap()).unwrap();
        for s in 0..60 {
            let now = std::time::Instant::now();
            for _ in 0..60 {
                ed.drive_on(FRAME, &if s < 3 { Wish { ahead: 1.0, ..Wish::default() } } else { Wish::default() });
            }
            print!("{:.0} ", now.elapsed().as_secs_f64() * 1e3);
        }
        println!("ms");
    }
}
