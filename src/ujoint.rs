//! Universal joints: two forks and the cross between them. Each fork turns on two opposite pegs of the cross, so that
//! a shaft goes on turning round a bend. The library has them whole and straight, and in their pieces: here is how the
//! pieces hold on to each other, how a whole one comes apart, and how one bends towards a shaft.

use crate::editor::Editor;
use crate::jointed::{jointed, number, CROSSES, FORKS};
use crate::ldraw::{world_conns, Conn, ConnKind, Instance, Library, Line, PartLine};
use glam::{Mat3, Mat4, Vec3};

/// A fork's bearings and a pair of the cross' pegs. (Stud.io has the same pair, but for one fork only.)
pub const FORK: ConnKind = ConnKind::Joint(6, 128);
pub const PEGS: ConnKind = ConnKind::Joint(6, 129);

/// How far a joint bends (radians): further the forks touch.
pub const MOST: f32 = std::f32::consts::FRAC_PI_4;
/// How far apart two shafts may pass and still be taken for meeting.
const MISS: f32 = 4.0;
/// How far a shaft has to go into a hole at least.
const GRIP: f32 = 3.0;

/// What piece `name` is held by, measured on LDraw's drawings.
pub fn conns(name: &str) -> Vec<Conn> {
    let n = number(name);
    let at = |kind, pos, axis| Conn { kind, pos, axis, lo: 0.0, hi: 0.0 };
    if CROSSES.contains(&n.as_str()) {
        vec![at(PEGS, Vec3::ZERO, Vec3::X), at(PEGS, Vec3::ZERO, Vec3::Y)]
    } else if FORKS.contains(&n.as_str()) {
        let middle = if n == "62520" { Vec3::ZERO } else { Vec3::new(0.0, 0.0, -30.0) };
        vec![at(FORK, middle, Vec3::X)]
    } else {
        vec![]
    }
}

/// Whether two joints that are in one place may be joined: a fork only goes on the pegs that are in line with it.
pub fn in_line(a: &Conn, b: &Conn) -> bool {
    !matches!(a.kind, FORK | PEGS) || a.axis.dot(b.axis).abs() > 0.99
}

/// A fork as it is placed: the line of its bearings, and which way its shaft goes.
#[derive(Clone, Copy, Debug)]
struct Fork {
    at: Vec3,
    pin: Vec3,
    out: Vec3,
}

fn fork(lib: &mut Library, i: &Instance) -> Option<Fork> {
    let all = world_conns(lib, i);
    let f = all.iter().find(|c| c.kind == FORK)?;
    let hole = all.iter().filter(|c| c.kind == ConnKind::AxleHole).map(|c| c.pos + c.axis * ((c.lo + c.hi) / 2.0) - f.pos).max_by(|a, b| a.length().total_cmp(&b.length()))?;
    Some(Fork { at: f.pos, pin: f.axis, out: hole.reject_from_normalized(f.axis).try_normalize()? })
}

fn cross(i: &Instance) -> bool {
    CROSSES.contains(&number(&i.name).as_str())
}

/// The whole joint around one of its forks: which of `all` are that fork, the cross and the other fork.
fn around(lib: &mut Library, all: &[Instance], one: usize) -> Option<[usize; 3]> {
    let f = fork(lib, &all[one])?;
    let c = (0..all.len()).find(|k| cross(&all[*k]) && world_conns(lib, &all[*k]).iter().any(|c| c.kind == PEGS && c.pos.distance(f.at) < 1.0))?;
    let other = (0..all.len()).find(|k| *k != one && fork(lib, &all[*k]).is_some_and(|o| o.at.distance(f.at) < 1.0))?;
    Some([one, c, other])
}

/// Turns fork `f` so that its shaft goes along `to`, and the cross `m` with it, when the other fork's bearings lie along
/// `held`: how the fork moves, and where the cross comes.
fn aimed(f: &Fork, m: Mat4, held: Vec3, to: Vec3) -> (Mat4, Mat4) {
    let pin = held.cross(to).normalize_or(f.pin);
    let pin = if pin.dot(f.pin) < 0.0 { -pin } else { pin };
    let frame = |p: Vec3, o: Vec3| Mat3::from_cols(p, o, p.cross(o));
    let turn = Mat4::from_mat3(frame(pin, to) * frame(f.pin, f.out).transpose());
    let like = |v: Vec3, as_it_was: Vec3| if v.dot(as_it_was) < 0.0 { -v } else { v };
    let (x, y) = (m.x_axis.truncate(), m.y_axis.truncate());
    let (x, y) = if x.normalize().dot(held).abs() > y.normalize().dot(held).abs() { (like(held, x), like(pin, y)) } else { (like(pin, x), like(held, y)) };
    let crossed = Mat4::from_translation(m.w_axis.truncate()) * Mat4::from_mat3(Mat3::from_cols(x, y, x.cross(y)));
    (Mat4::from_translation(f.at) * turn * Mat4::from_translation(-f.at), crossed)
}

/// What the Hinge tool needs to bend a joint by one of its forks.
#[derive(Clone, Debug)]
pub struct Bend {
    fork: Fork,
    /// The line of the cross, and where it is.
    pub cross: usize,
    m: Mat4,
    /// The other fork: the line of its bearings, and straight on from it.
    held: Vec3,
    ahead: Vec3,
}

impl Bend {
    /// Where it bends.
    pub fn at(&self) -> Vec3 {
        self.fork.at
    }

    /// How the fork moves when it is turned by `r`, as far as the joint bends, and where the cross comes.
    pub fn turned(&self, r: Mat4) -> (Mat4, Mat4) {
        let to = r.transform_vector3(self.fork.out).normalize();
        let over = self.ahead.angle_between(to);
        let to = if over <= MOST { to } else { Mat4::from_axis_angle(self.ahead.cross(to).normalize_or(self.held), MOST).transform_vector3(self.ahead) };
        aimed(&self.fork, self.m, self.held, to)
    }
}

/// How a fork of `mine` bends on the cross of `rest`, if the other fork is there as well.
pub fn bend_of(lib: &mut Library, mine: &[Instance], rest: &[Instance]) -> Option<Bend> {
    for i in mine {
        let Some(f) = fork(lib, i) else { continue };
        let all: Vec<Instance> = std::iter::once(i).chain(rest).cloned().collect();
        let Some([_, c, other]) = around(lib, &all, 0) else { continue };
        let o = fork(lib, &all[other])?;
        return Some(Bend { fork: f, cross: all[c].line, m: all[c].m, held: o.pin, ahead: -o.out });
    }
    None
}

/// Whether it is a whole joint, in one piece.
pub fn whole(lib: &mut Library, name: &str) -> bool {
    !lib.part(name).conns.iter().any(|c| matches!(c.kind, FORK | PEGS)) && pieces(lib, name).is_some()
}

fn pieces(lib: &mut Library, name: &str) -> Option<Vec<crate::jointed::Piece>> {
    let j = jointed(lib, name)?;
    let all: Vec<_> = j.groups.into_iter().flatten().collect();
    (all.len() == 3 && all.iter().any(|p| CROSSES.contains(&number(&p.name).as_str()))).then_some(all)
}

/// Where fork `i` goes on the cross `on` (or the cross `i` on the fork `on`), on the pegs that are free and away from the
/// fork that is there.
pub fn seat(lib: &mut Library, i: &Instance, on: &Instance, all: &[Instance]) -> Option<Mat4> {
    let frame = |p: Vec3, o: Vec3| Mat3::from_cols(p, o, p.cross(o));
    let put = |from: Mat3, at: Vec3, to: Mat3, there: Vec3| Mat4::from_translation(there) * Mat4::from_mat3(to * from.transpose()) * Mat4::from_translation(-at);
    if cross(on) {
        let f = fork(lib, i)?;
        let pegs: Vec<Conn> = world_conns(lib, on).into_iter().filter(|c| c.kind == PEGS).collect();
        let at = pegs.first()?.pos;
        let there: Vec<Fork> = all.iter().filter(|k| k.line != i.line).filter_map(|k| fork(lib, k)).filter(|o| o.at.distance(at) < 1.0).collect();
        if there.len() > 1 {
            return None;
        }
        let other = there.first();
        let (pin, out) = match other {
            Some(o) => (pegs.iter().map(|c| c.axis).min_by(|a, b| a.dot(o.pin).abs().total_cmp(&b.dot(o.pin).abs()))?, -o.out),
            // As it is held, as nearly as that goes.
            None => {
                let pin = pegs.iter().map(|c| c.axis).max_by(|a, b| a.dot(f.pin).abs().total_cmp(&b.dot(f.pin).abs()))?;
                let z = on.m.z_axis.truncate().normalize();
                (pin, if z.dot(f.out) < 0.0 { -z } else { z })
            }
        };
        let out = out.reject_from_normalized(pin).try_normalize()?;
        let pin = if pin.dot(f.pin) < 0.0 { -pin } else { pin };
        return Some(put(frame(f.pin, f.out), f.at, frame(pin, out), at));
    }
    let f = fork(lib, on)?;
    if !cross(i) {
        return None;
    }
    let (x, z) = (i.m.x_axis.truncate().normalize(), i.m.z_axis.truncate().normalize());
    Some(put(frame(x, z), i.m.w_axis.truncate(), frame(f.pin, f.out), f.at))
}

impl Editor {
    /// Takes a whole joint apart: its two forks and its cross, which stay together as connected parts. The lines they are on.
    pub fn split_joint(&mut self, line: usize) -> Option<[usize; 3]> {
        let p = self.doc.part(line)?.clone();
        let all = pieces(&mut self.lib, &p.name)?;
        self.push_undo();
        self.doc.lines.remove(line);
        for (k, piece) in all.iter().enumerate() {
            let color = if piece.color == 16 { p.color } else { piece.color };
            // (what it was glued to holds the first fork: the rest is to move)
            let glue = if k == 0 { p.glue } else { None };
            self.doc.lines.insert(line + k, Line::Part(PartLine { name: piece.name.clone(), color, m: p.m * piece.m, orig: None, glue, ..p.clone() }));
        }
        self.selection = vec![line, line + 1, line + 2];
        self.changed();
        // (forks first, then the cross)
        Some([line, line + 2, line + 1])
    }

    /// The selected whole joint, if it is just that.
    pub fn selected_joint(&mut self) -> Option<usize> {
        let [one] = self.selection[..] else { return None };
        let name = self.doc.part(one)?.name.clone();
        whole(&mut self.lib, &name).then_some(one)
    }

    /// Bends a joint so that its end `x` takes the axle `y`, when a shaft holds its other end; a whole one comes apart for
    /// that. It slides along the shaft that holds it to where the two lines meet. None: not such a case.
    pub fn bend_joint(&mut self, (line, x): (usize, &Conn), (onto, y): (usize, &Conn)) -> Option<Result<(), &'static str>> {
        if x.kind != ConnKind::AxleHole || y.kind != ConnKind::Axle {
            return None;
        }
        let name = self.doc.part(line)?.name.clone();
        let m = self.doc.part(line)?.m;
        let all: Vec<Instance> = self.instances.clone();
        // Its three pieces as they are now: the end that was picked, the cross, and the other end.
        let split = whole(&mut self.lib, &name);
        let (three, lines): (Vec<Instance>, Vec<usize>) = if split {
            let found = pieces(&mut self.lib, &name)?;
            let like = all.iter().find(|i| i.line == line)?.clone();
            let mut v: Vec<(Instance, usize)> = found.into_iter().enumerate().map(|(k, p)| (Instance { m: m * p.m, name: p.name, ..like.clone() }, line + k)).collect();
            let away = |lib: &mut Library, i: &Instance| fork(lib, i).map_or(f32::MAX, |f| -(x.pos + x.axis * ((x.lo + x.hi) / 2.0) - f.at).dot(f.out));
            if away(&mut self.lib, &v[0].0) > away(&mut self.lib, &v[1].0) {
                v.swap(0, 1);
            }
            v.swap(1, 2);
            v.into_iter().unzip()
        } else {
            let one = all.iter().position(|i| i.line == line)?;
            let k = around(&mut self.lib, &all, one)?;
            (k.iter().map(|k| all[*k].clone()).collect(), k.iter().map(|k| all[*k].line).collect())
        };
        let (f, h) = (fork(&mut self.lib, &three[0])?, fork(&mut self.lib, &three[2])?);
        let rest: Vec<&Instance> = all.iter().filter(|i| i.line != line && (split || !lines.contains(&i.line))).collect();
        let shafts: Vec<Conn> = rest.iter().filter(|i| i.line != onto).flat_map(|i| world_conns(&mut self.lib, i)).filter(|c| c.kind == ConnKind::Axle).collect();
        let target: Vec<Conn> = rest.iter().filter(|i| i.line == onto).flat_map(|i| world_conns(&mut self.lib, i)).filter(|c| c.kind == ConnKind::Axle).collect();
        // How far one of `shafts` goes into the holes of a fork.
        let mut grip = |i: &Instance, shafts: &[Conn]| -> f32 {
            let holes: Vec<Conn> = world_conns(&mut self.lib, i).into_iter().filter(|c| c.kind == ConnKind::AxleHole).collect();
            let into = |h: &Conn, s: &Conn| {
                let ((a0, a1), (b0, b1)) = (h.span_along(h.axis), s.span_along(h.axis));
                if s.joins_axially(h) { a1.min(b1) - a0.max(b0) } else { 0.0 }
            };
            holes.iter().flat_map(|h| shafts.iter().map(move |s| into(h, s))).fold(0.0, f32::max)
        };
        if grip(&three[2], &shafts) <= 0.0 {
            return None;
        }
        let (along, d) = (h.out, y.axis.normalize());
        let middle = y.pos + d * ((y.lo + y.hi) / 2.0);
        // Where the two lines come nearest to each other.
        let (w, b) = (f.at - middle, along.dot(d));
        let slide = if 1.0 - b * b < 1e-3 { 0.0 } else { (b * w.dot(d) - w.dot(along)) / (1.0 - b * b) };
        let at = f.at + along * slide;
        let to = if (middle - at).dot(d) < 0.0 { -d } else { d };
        // Two shafts that pass each other by a little: then it points at the middle of the next one.
        let to = (middle - at).try_normalize().filter(|t| t.dot(to) > 0.996).unwrap_or(to);
        if (at - middle).reject_from_normalized(d).length() > MISS {
            return Some(Err("The two shafts don't meet: move one until their lines cross."));
        }
        // (straight on it moves as any other part does)
        if (-h.out).angle_between(to) < 0.02 {
            return None;
        }
        if (-h.out).angle_between(to) > MOST + 0.01 {
            return Some(Err("A joint bends 45° at most."));
        }
        let (turn, crossed) = aimed(&f, three[1].m, h.pin, to);
        let go = Mat4::from_translation(along * slide);
        let new = [go * turn * three[0].m, go * crossed, go * three[2].m];
        let put = |k: usize| Instance { m: new[k], ..three[k].clone() };
        if grip(&put(2), &shafts) < GRIP || grip(&put(0), &target) < GRIP {
            return Some(Err("The joint doesn't reach both shafts: take a longer axle."));
        }
        if split {
            self.split_joint(line)?;
        } else {
            self.push_undo();
        }
        for (l, m) in lines.iter().zip(new) {
            if let Some(p) = self.doc.part_mut(*l) {
                (p.m, p.orig) = (m, None);
            }
        }
        self.selection = vec![lines[0]];
        self.changed();
        Some(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ldraw::connectivity;
    use crate::motion::tests::solid;

    fn kit() -> Editor {
        let mut ed = Editor::headless();
        let mut put = |n: &str, t: String| ed.lib.put_virtual(&format!("{n}.dat"), format!("0 {t}").into_bytes());
        put("62520", "Technic Universal Joint 3L End\n3 16 9 0 0 5 5 10 5 -5 30\n0 !BC_CONN AxleHole 0 0 10 0 0 1 0 20\n".into());
        put("62519", "Technic Universal Joint 3L Centre\n3 16 1 0 0 0 1 0 0 0 1\n".into());
        put("61903", "Technic Universal Joint 3L (Complete)\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 62520.dat\n1 16 0 0 0 0 1 0 1 0 0 0 0 -1 62520.dat\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 62519.dat\n0 !BC_CONN AxleHole 0 0 10 0 0 1 0 20\n0 !BC_CONN AxleHole 0 0 -10 0 0 -1 0 20\n".into());
        put("rod", format!("Rod\n{}0 !BC_CONN Axle 0 0 0 0 0 1 -30 30\n", solid([-2, -2, -30], [2, 2, 30])));
        ed
    }

    fn one_piece(ed: &mut Editor) -> bool {
        let r = connectivity(&mut ed.lib, &ed.instances.clone()).0;
        r.iter().all(|x| *x == r[0])
    }

    fn hole(ed: &mut Editor, line: usize, toward: Vec3) -> Conn {
        let i = ed.instances.iter().find(|i| i.line == line).unwrap().clone();
        let mid = |c: &Conn| c.pos + c.axis * ((c.lo + c.hi) / 2.0);
        world_conns(&mut ed.lib, &i).into_iter().filter(|c| c.kind == ConnKind::AxleHole).min_by(|a, b| mid(a).distance(toward).total_cmp(&mid(b).distance(toward))).unwrap()
    }

    fn axle(ed: &mut Editor, line: usize) -> Conn {
        let i = ed.instances.iter().find(|i| i.line == line).unwrap().clone();
        world_conns(&mut ed.lib, &i)[0]
    }

    #[test]
    fn the_halves_go_on_the_cross() {
        let mut ed = kit();
        let a = ed.add_part("62520.dat", Mat4::IDENTITY, 4);
        let c = ed.add_part("62519.dat", Mat4::from_translation(Vec3::new(100.0, 40.0, 0.0)), 4);
        let b = ed.add_part("62520.dat", Mat4::from_translation(Vec3::new(-90.0, 0.0, 60.0)), 4);
        let end = |ed: &mut Editor, l: usize, k: usize| {
            let i = ed.instances.iter().find(|i| i.line == l).unwrap().clone();
            world_conns(&mut ed.lib, &i).into_iter().filter(|c| matches!(c.kind, FORK | PEGS)).nth(k).unwrap()
        };
        let (x, y) = (end(&mut ed, c, 0), end(&mut ed, a, 0));
        assert!(ed.join_connectors((c, x), (a, y)));
        // Whichever pair of pegs is clicked: the other half takes the free one, on the other side.
        let (x, y) = (end(&mut ed, b, 0), end(&mut ed, c, 0));
        assert!(ed.join_connectors((b, x), (c, y)));
        assert!(one_piece(&mut ed));
        let all = ed.instances.clone();
        let (f, g) = (fork(&mut ed.lib, &all[0]).unwrap(), fork(&mut ed.lib, &all[2]).unwrap());
        assert!(f.out.dot(g.out) < -0.999 && f.pin.dot(g.pin).abs() < 0.001 && f.at.distance(g.at) < 0.01, "{f:?} {g:?}");
    }

    #[test]
    fn a_joint_on_a_shaft_bends_to_the_next_one() {
        for (deg, beside, fits) in [(0.0, 0.0, true), (20.0, 0.0, true), (-40.0, 0.0, true), (20.0, 3.0, true), (20.0, 9.0, false), (60.0, 0.0, false)] {
            let mut ed = kit();
            let held = ed.add_part("rod.dat", Mat4::from_translation(Vec3::new(0.0, 0.0, 42.0)), 4);
            let joint = ed.add_part("61903.dat", Mat4::from_translation(Vec3::new(0.0, 0.0, 4.0)), 7);
            // A shaft that leaves from a point 4 further along.
            let on = Mat4::from_translation(Vec3::X * beside) * Mat4::from_rotation_x(f32::to_radians(deg)) * Mat4::from_translation(Vec3::new(0.0, 0.0, -41.0));
            let next = ed.add_part("rod.dat", on, 4);
            let (x, y) = (hole(&mut ed, joint, Vec3::new(0.0, 0.0, -40.0)), axle(&mut ed, next));
            assert_eq!(ed.join_connectors((joint, x), (next, y)), fits, "{deg}");
            if !fits {
                assert!(ed.tools.joint_says.is_some() && ed.instances.len() == 3);
                continue;
            }
            if deg == 0.0 {
                assert_eq!(ed.instances.len(), 3, "straight on it stays whole");
                continue;
            }
            assert_eq!(ed.instances.len(), 5);
            assert!(one_piece(&mut ed), "{deg}");
            let all = ed.instances.clone();
            let forks: Vec<Fork> = all.iter().filter_map(|i| fork(&mut ed.lib, i)).collect();
            assert_eq!(forks.len(), 2);
            assert!(forks[0].at.length() < 0.05 && (180.0 - forks[0].out.angle_between(forks[1].out).to_degrees() - f32::abs(deg)).abs() < 0.6 && forks[0].pin.dot(forks[1].pin).abs() < 0.001, "{deg}: {forks:?}");
            assert!(ed.instances[0].line == held);
            ed.undo();
            assert_eq!(ed.instances.len(), 3, "one step back");
        }
    }

    #[test]
    fn two_clicks_bend_a_joint() {
        let mut ed = kit();
        ed.add_part("rod.dat", Mat4::from_translation(Vec3::new(0.0, 0.0, 42.0)), 4);
        let joint = ed.add_part("61903.dat", Mat4::IDENTITY, 7);
        let next = ed.add_part("rod.dat", Mat4::from_rotation_x(0.4) * Mat4::from_translation(Vec3::new(0.0, 0.0, -43.0)), 4);
        ed.set_tool(crate::tools::Tool::Connect);
        ed.cam.target = Vec3::new(0.0, 0.0, -30.0);
        let mark = |ed: &mut Editor, line: usize, near: Vec3, kind: ConnKind| {
            let s = ed.tool_spots().into_iter().filter(|s| s.0.line == line && s.0.conn.kind == kind).min_by(|a, b| a.0.at.distance(near).total_cmp(&b.0.at.distance(near))).unwrap().0;
            ed.to_screen(s.at).unwrap().0
        };
        let p = mark(&mut ed, joint, Vec3::new(0.0, 0.0, -40.0), ConnKind::AxleHole);
        assert!(!ed.connect_click(p) && ed.tools.connect_first.is_some_and(|f| f.0 == joint), "{}", ed.status);
        let p = mark(&mut ed, next, Vec3::ZERO, ConnKind::Axle);
        assert!(ed.connect_click(p), "{}", ed.status);
        assert!(ed.instances.len() == 5 && one_piece(&mut ed), "{}", ed.status);
    }

    #[test]
    fn hinge_bends_half_a_joint_and_the_cross_follows() {
        let mut ed = kit();
        ed.add_part("rod.dat", Mat4::from_translation(Vec3::new(0.0, 0.0, 40.0)), 4);
        let joint = ed.add_part("61903.dat", Mat4::IDENTITY, 7);
        ed.selection = vec![joint];
        let l = ed.selected_joint().unwrap();
        let [one, cross, other] = ed.split_joint(l).unwrap();
        assert!(one_piece(&mut ed));
        assert!(ed.selected_joint().is_none());
        let out = |ed: &mut Editor, l: usize| {
            let i = ed.instances.iter().find(|i| i.line == l).unwrap().clone();
            fork(&mut ed.lib, &i).unwrap()
        };
        let free = if out(&mut ed, one).out.z < 0.0 { one } else { other };
        let before = ed.doc.part(cross).unwrap().m;
        for axis in [0, 1] {
            ed.selection = vec![free];
            ed.tools.axis = axis;
            ed.hinge(30.0);
            assert!(one_piece(&mut ed), "about {axis}");
            assert!((out(&mut ed, free).out.angle_between(Vec3::NEG_Z).to_degrees() - 30.0).abs() < 0.1);
            ed.undo();
            assert!(out(&mut ed, free).out.z < -0.999 && ed.doc.part(cross).unwrap().m.abs_diff_eq(before, 1e-4), "one step back");
        }
        // No further than it goes.
        ed.selection = vec![free];
        ed.hinge(90.0);
        assert!((out(&mut ed, free).out.angle_between(Vec3::NEG_Z).to_degrees() - 45.0).abs() < 0.1 && one_piece(&mut ed));
    }
}
