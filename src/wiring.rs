//! What has power in a project that is realistic: a motor runs only when plugs and cables lead from it to a hub, a
//! battery box or a board that runs, and a board runs only with what belongs in its slot.

use crate::ldraw::{world_conns, Conn, ConnKind, Instance, Library};
use glam::Vec3;

/// How far a cable gives before it tears: this many times its length, and so much more (LDU).
const GIVES: (f32, f32) = (1.05, 8.0);

/// What gives power, by its name.
const BATTERIES: [&str; 13] = [
    "battery box", "battery storage unit", "mindstorms rcx", "mindstorms scout", "control centre", "control center", "buwizz", "circuit cubes battery", "circuit cubes ble battery", "transformer type",
    "solar panel", "rc receiver unit", "rc car base",
];

/// A cable that is plugged in at an end or both.
#[derive(Clone, Debug)]
pub struct Cable {
    pub part: usize,
    /// The part that each end is in, and where.
    pub ends: [Option<usize>; 2],
    pub at: [Vec3; 2],
    /// The line that it lies along.
    pub way: Vec<Vec3>,
}

impl Cable {
    /// Whether it is too short when its ends are `far` apart.
    pub fn tears(&self, far: f32) -> bool {
        let long = crate::flex::length(&self.way, false) + self.at[0].distance(self.way[0]) + self.at[1].distance(self.way[self.way.len() - 1]);
        far > long * GIVES.0 + GIVES.1
    }
}

/// Said of a motor that nothing is plugged into, and what to do about it.
const NO_CABLE: &str = "no cable leads from it to a hub, a battery box or a board.";
pub const LAY: &str = "To lay a cable: in Build, press Flexible, then click the mark on the motor and the one on the hub or board.";

/// Whether laying a cable helps against this.
pub fn wants_cable(why: &str) -> bool {
    why == crate::i18n::t(NO_CABLE)
}

/// Why a motor has no power.
#[derive(Clone, PartialEq, Debug)]
pub enum Lack {
    /// Nothing is plugged into it.
    Cable,
    /// What it is plugged into has no power itself.
    Hub,
    /// The slot of this board is empty, and what belongs there.
    Slot(usize, String),
    /// How this motor is plugged in isn't known; there is no battery at all.
    Battery,
}

pub struct Wiring {
    pub cables: Vec<Cable>,
    /// What each part is plugged together with, by a number.
    of: Vec<usize>,
    runs: Vec<bool>,
    /// What belongs in its empty slot.
    empty: Vec<Option<String>>,
    /// Whether it has a plug, a socket or a wire, and whether something is plugged into it.
    sockets: Vec<bool>,
    plugged: Vec<bool>,
    /// What is in what: a part, its socket and where that is, and the part that is in it.
    links: Vec<(usize, &'static str, Vec3, usize)>,
}

fn ends(name: &str, what: &str) -> bool {
    name.ends_with(what)
}

impl Wiring {
    /// `gone`: cables that are torn.
    pub fn new(lib: &mut Library, inst: &[Instance], gone: &[usize]) -> Wiring {
        let n = inst.len();
        let conns: Vec<Vec<Conn>> = inst.iter().map(|i| world_conns(lib, i).into_iter().filter(|c| c.kind.mark().is_some()).collect()).collect();
        let all: Vec<(usize, Conn)> = conns.iter().enumerate().flat_map(|(k, c)| c.iter().map(move |c| (k, *c))).collect();
        let mut of: Vec<usize> = (0..n).collect();
        let mut plugged = vec![false; n];
        let mut join = |a: usize, b: usize| {
            let (x, y) = (root(&mut of, a), root(&mut of, b));
            of[x] = y;
            (plugged[a], plugged[b]) = (true, true);
        };
        let mut cables = Vec::new();
        let mut links = Vec::new();
        for (k, i) in inst.iter().enumerate() {
            if gone.contains(&k) || crate::flex::cable_kind(&i.name).is_none() {
                continue;
            }
            let Some((s, way)) = lib.read_file(&i.name).and_then(|b| crate::flex::laid(&i.name, &String::from_utf8_lossy(&b), &i.m)) else { continue };
            let into = |p: Vec3| {
                let fits = |c: &Conn| c.kind.mark().is_some_and(|m| s.kind.takes(m));
                all.iter().filter(|(o, c)| *o != k && fits(c)).map(|(o, c)| (*o, c.pos.distance(p))).filter(|x| x.1 < 2.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)
            };
            let socket = |p: Vec3, o: usize| all.iter().filter(|(a, c)| *a == o && c.pos.distance(p) < 2.0).filter_map(|(_, c)| Some((c.kind.mark()?, c.pos))).next();
            let c = Cable { part: k, ends: [into(s.a), into(s.b)], at: [s.a, s.b], way };
            c.ends.iter().flatten().for_each(|e| join(k, *e));
            for (e, p) in c.ends.iter().zip(c.at).filter_map(|(e, p)| Some(((*e)?, p))) {
                links.extend(socket(p, e).map(|(m, at)| (e, m, at, k)));
                links.push((k, "", p, e));
            }
            cables.push(c);
        }
        // What is pushed straight into something else: a board in its slot, or LEGO's own plug on a port.
        let lego = |a: &str, b: &str| ends(a, "Wire") && ends(b, "Port") && a.trim_end_matches("Wire") == b.trim_end_matches("Port");
        let mut filled: Vec<(usize, &'static str)> = Vec::new();
        for (n, (a, x)) in all.iter().enumerate().filter(|x| !gone.contains(&x.1.0)) {
            for (b, y) in all[n + 1..].iter().filter(|o| o.0 != *a && !gone.contains(&o.0) && o.1.pos.distance_squared(x.pos) < 36.0) {
                let (p, q) = (x.kind.mark().unwrap(), y.kind.mark().unwrap());
                if x.kind.mates(y.kind) && x.axis.dot(y.axis).abs() > 0.9 {
                    join(*a, *b);
                    filled.extend([(*a, p), (*b, q)]);
                    links.extend([(*a, p, x.pos, *b), (*b, q, y.pos, *a)]);
                } else if lego(p, q) || lego(q, p) {
                    join(*a, *b);
                }
            }
        }
        let (mut runs, mut empty) = (vec![false; n], vec![None; n]);
        for (k, i) in inst.iter().enumerate().filter(|x| !crate::flex::is_flex(&x.1.name)) {
            let marks: Vec<&str> = conns[k].iter().filter_map(|c| c.kind.mark()).collect();
            match lib.extra(&i.name, |x| x.power.is_some()).and_then(|x| x.power.as_ref()) {
                Some((slot, what)) => match slot.as_str() {
                    "yes" => runs[k] = true,
                    "no" => {}
                    _ if filled.contains(&(k, slot)) => runs[k] = true,
                    _ => empty[k] = Some(what.clone()),
                },
                // A hub or a battery box has ports and no wire of its own; what has both passes it on.
                None => {
                    let ports = marks.iter().any(|m| ["PoweredUpPort", "PowerFunctionsPort"].contains(m));
                    let board = conns[k].iter().any(|c| c.kind.keyed() && matches!(c.kind, ConnKind::Joint(_, 1)));
                    let wires = marks.iter().any(|m| ends(m, "Wire"));
                    runs[k] = !wires && (ports || board || marks.len() > 2) || !lib.own_wheels(&i.name).0.is_empty();
                }
            }
        }
        for k in 0..n {
            of[k] = root(&mut of, k);
        }
        // Batteries whose ports aren't known go by their names.
        for (k, i) in inst.iter().enumerate().filter(|x| !conns[x.0].iter().any(|c| c.kind.mark().is_some_and(|m| ends(m, "Wire")))) {
            let d = lib.description(&i.name).to_lowercase();
            runs[k] |= BATTERIES.iter().any(|w| d.contains(w)) && !["motor", " lid", "cover"].iter().any(|w| d.contains(w));
        }
        Wiring { cables, of, runs, empty, sockets: conns.iter().map(|c| !c.is_empty()).collect(), plugged, links }
    }

    /// What engine `k` lacks to run, in words, and whether that keeps even its starter still. What leads on through the
    /// engine itself doesn't count.
    pub fn starves(&self, lib: &mut Library, inst: &[Instance], k: usize) -> Vec<(String, bool)> {
        let Some(x) = lib.extra(&inst[k].name, |x| !x.needs.is_empty()) else { return vec![] };
        let conns = world_conns(lib, &inst[k]);
        let mut out: Vec<(String, bool)> = Vec::new();
        for [socket, what, words] in &x.needs {
            let mut leads = |at: Vec3| {
                let mut seen: Vec<usize> = self.links.iter().filter(|l| l.0 == k && l.1 == socket && l.2.distance(at) < 0.5).map(|l| l.3).collect();
                let mut n = 0;
                while let Some(b) = seen.get(n).copied() {
                    if what == "-" || ["power", "start"].contains(&what.as_str()) && self.runs[b] || lib.extra(&inst[b].name, |x| x.gives.as_ref() == Some(what)).is_some() {
                        return true;
                    }
                    let more: Vec<usize> = self.links.iter().filter(|l| l.0 == b && l.3 != k && !seen.contains(&l.3)).map(|l| l.3).collect();
                    seen.extend(more);
                    n += 1;
                }
                false
            };
            if conns.iter().filter(|c| c.kind.mark() == Some(socket.as_str())).any(|c| !leads(c.pos)) && !out.iter().any(|o| o.0 == *words) {
                out.push((words.clone(), what == "start"));
            }
        }
        out
    }

    /// Why part `k` has no power, if it has none.
    pub fn lacks(&self, k: usize) -> Option<Lack> {
        // (where nobody knows how one is plugged into the other, it is enough that both are there)
        let near = |o: &usize| !self.sockets[k] || self.of[*o] == self.of[k];
        let all = || (0..self.of.len()).filter(near);
        if all().any(|o| self.runs[o]) || (0..self.of.len()).any(|o| self.runs[o] && !self.sockets[o]) {
            return None;
        }
        if let Some((o, what)) = all().find_map(|o| Some((o, self.empty[o].clone()?))) {
            return Some(Lack::Slot(o, what));
        }
        Some(if !self.sockets[k] { Lack::Battery } else if self.plugged[k] { Lack::Hub } else { Lack::Cable })
    }

    /// The same in words, as it is said after the motor's name.
    pub fn why(&self, k: usize, called: &mut dyn FnMut(usize) -> String) -> Option<String> {
        use crate::i18n::t;
        Some(match self.lacks(k)? {
            Lack::Cable => t(NO_CABLE).to_string(),
            Lack::Hub => t("its cable leads to nothing that has power.").to_string(),
            Lack::Battery => t("there is no hub or battery box on the model.").to_string(),
            Lack::Slot(b, what) => format!("{} {}. {} {what}", t("nothing is in the slot of"), called(b), t("It needs:")),
        })
    }

    /// The cables that tear when the parts have moved like this.
    pub fn torn(&self, moved: impl Fn(usize, Vec3) -> Vec3) -> Vec<usize> {
        let tears = |c: &&Cable| matches!(c.ends, [Some(a), Some(b)] if a != b && c.tears(moved(a, c.at[0]).distance(moved(b, c.at[1]))));
        self.cables.iter().filter(tears).map(|c| c.part).collect()
    }
}

/// How far a place is from this line.
pub fn beside(way: &[Vec3], p: Vec3) -> f32 {
    let one = |w: &[Vec3]| {
        let d = w[1] - w[0];
        p.distance(w[0] + d * ((p - w[0]).dot(d) / d.length_squared().max(1e-6)).clamp(0.0, 1.0))
    };
    way.windows(2).map(one).fold(f32::MAX, f32::min)
}

fn root(of: &mut [usize], mut k: usize) -> usize {
    while of[k] != k {
        of[k] = of[of[k]];
        k = of[k];
    }
    k
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::editor::Editor;
    use crate::flex::FlexKind;
    use glam::{Mat4, Quat};

    pub fn editor() -> Editor {
        Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None))
    }

    /// Puts a part called so on the model, with these lines in its file, and says which one it is.
    pub fn put(ed: &mut Editor, name: &str, desc: &str, lines: &str, at: Vec3) -> usize {
        ed.lib.put_virtual(&format!("{name}.dat"), format!("0 {desc}\n{lines}\n{}", crate::motion::tests::solid([-10, -10, -10], [10, 10, 10])).into_bytes());
        ed.add_part(&format!("{name}.dat"), Mat4::from_translation(at), 4)
    }

    fn end(ed: &mut Editor, line: usize, mark: &str) -> Conn {
        let i = ed.instances.iter().find(|i| i.line == line).unwrap().clone();
        world_conns(&mut ed.lib, &i).into_iter().find(|c| c.kind.mark() == Some(mark)).unwrap_or_else(|| panic!("{} has no {mark}", i.name))
    }

    pub fn cable(ed: &mut Editor, kind: &str, from: (usize, &str), to: (usize, &str)) -> usize {
        laid(ed, kind, from, to, 0.25)
    }

    fn laid(ed: &mut Editor, kind: &str, from: (usize, &str), to: (usize, &str), slack: f32) -> usize {
        let (a, b) = (end(ed, from.0, from.1), end(ed, to.0, to.1));
        let s = ed.flex_spec(FlexKind::parse(kind).unwrap(), (from.0, a), (to.0, b), slack).unwrap();
        ed.add_flexible(&s, 0)
    }

    fn lacks(ed: &mut Editor, line: usize) -> Option<Lack> {
        let k = ed.instances.iter().position(|i| i.line == line).unwrap();
        let inst = ed.instances.clone();
        Wiring::new(&mut ed.lib, &inst, &[]).lacks(k)
    }

    const PORT: &str = "0 !BC_CONN PowerFunctionsPort 0 -9 0 1 0 0";
    const WIRE: &str = "0 !BC_CONN PowerFunctionsWire 0 0 10 0 0 1";

    #[test]
    fn a_motor_needs_a_cable_to_a_battery() {
        let mut ed = editor();
        let motor = put(&mut ed, "m", "Test Motor", WIRE, Vec3::ZERO);
        assert_eq!(lacks(&mut ed, motor), Some(Lack::Cable));
        // Through a receiver, which has no power itself.
        let receiver = put(&mut ed, "r", "Test Receiver", &format!("{PORT}\n{WIRE}"), Vec3::X * 200.0);
        cable(&mut ed, "power functions", (motor, "PowerFunctionsWire"), (receiver, "PowerFunctionsPort"));
        assert_eq!(lacks(&mut ed, motor), Some(Lack::Hub));
        let battery = put(&mut ed, "b", "Test Battery", PORT, Vec3::X * 400.0);
        assert_eq!(lacks(&mut ed, motor), Some(Lack::Hub), "it isn't plugged in yet");
        let second = cable(&mut ed, "power functions", (receiver, "PowerFunctionsWire"), (battery, "PowerFunctionsPort"));
        assert_eq!((lacks(&mut ed, motor), lacks(&mut ed, battery)), (None, None));
        // A cable that isn't there any more leads nowhere.
        ed.selection = vec![second];
        ed.delete_selection();
        assert_eq!(lacks(&mut ed, motor), Some(Lack::Hub));
        // Nobody knows the plug of this one.
        let old = put(&mut ed, "o", "Old Motor", "", Vec3::Z * 300.0);
        assert_eq!(lacks(&mut ed, old), None);
        let mut ed = editor();
        let old = put(&mut ed, "o", "Old Motor", "", Vec3::Z * 300.0);
        assert_eq!(lacks(&mut ed, old), Some(Lack::Battery));
        let motor = put(&mut ed, "m", "Test Motor", WIRE, Vec3::ZERO);
        put(&mut ed, "lid", "Electric 9V Battery Box Lid", "", Vec3::Z * 500.0);
        assert_eq!((lacks(&mut ed, old), lacks(&mut ed, motor)), (Some(Lack::Battery), Some(Lack::Cable)));
        put(&mut ed, "nine", "Electric 9V Battery Box", "", Vec3::Z * 600.0);
        assert_eq!((lacks(&mut ed, old), lacks(&mut ed, motor)), (None, None));
    }

    /// What an engine needs is found through what is plugged in between, but not through the engine itself.
    #[test]
    fn an_engine_needs_what_its_bundle_says() {
        let mut ed = editor();
        let engine = put(&mut ed, "e", "Test Wired Engine", &format!("{WIRE}\n0 !BC_CONN TestCrankShaft 0 0 0 0 0 1"), Vec3::ZERO);
        let starves = |ed: &mut Editor| {
            let (inst, k) = (ed.instances.clone(), ed.instances.iter().position(|i| i.line == engine).unwrap());
            Wiring::new(&mut ed.lib, &inst, &[]).starves(&mut ed.lib, &inst, k).into_iter().map(|x| x.0).collect::<Vec<_>>()
        };
        let all = ["Its wire needs a battery.", "Its wire needs a tank."];
        assert_eq!(starves(&mut ed), all);
        let receiver = put(&mut ed, "r", "Test Receiver", &format!("{PORT}\n{WIRE}"), Vec3::X * 200.0);
        cable(&mut ed, "power functions", (engine, "PowerFunctionsWire"), (receiver, "PowerFunctionsPort"));
        assert_eq!(starves(&mut ed), all);
        let battery = put(&mut ed, "b", "Test Battery", PORT, Vec3::X * 400.0);
        let second = cable(&mut ed, "power functions", (receiver, "PowerFunctionsWire"), (battery, "PowerFunctionsPort"));
        assert_eq!(starves(&mut ed), all[1..]);
        ed.selection = vec![second];
        ed.delete_selection();
        let tank = put(&mut ed, "t", "Test Tank", PORT, Vec3::X * 600.0);
        cable(&mut ed, "power functions", (receiver, "PowerFunctionsWire"), (tank, "PowerFunctionsPort"));
        assert_eq!(starves(&mut ed), all[..1]);
    }

    /// A board of the test bundle, a servo on a cable, and the micro:bit in the board's slot or not.
    #[test]
    fn a_board_runs_with_what_belongs_in_its_slot() {
        let mut ed = editor();
        let board = put(&mut ed, "board", "哪吒扩展板V1", "", Vec3::ZERO);
        let servo = put(&mut ed, "servo", "单个舵机模型", "", Vec3::X * 300.0);
        cable(&mut ed, "servo", (servo, "ServoWire"), (board, "ThreePin"));
        assert!(matches!(lacks(&mut ed, servo), Some(Lack::Slot(0, what)) if what.contains("micro:bit")), "{:?}", lacks(&mut ed, servo));
        let bit = put(&mut ed, "bit", "microbit", "", Vec3::Y * -400.0);
        assert!(lacks(&mut ed, servo).is_some(), "it is only beside it");
        let (edge, slot) = (end(&mut ed, bit, "Edge"), end(&mut ed, board, "EdgeSlot"));
        let turn = Quat::from_rotation_arc(edge.axis, slot.axis);
        let m = Mat4::from_translation(slot.pos) * Mat4::from_quat(turn) * Mat4::from_translation(-edge.pos);
        let was = ed.doc.part(bit).unwrap().m;
        ed.doc.part_mut(bit).unwrap().m = m * was;
        ed.refresh();
        assert_eq!(lacks(&mut ed, servo), None);
    }

    #[test]
    fn a_cable_tears_when_its_ends_go_too_far() {
        let mut ed = editor();
        let motor = put(&mut ed, "m", "Test Motor", WIRE, Vec3::ZERO);
        let battery = put(&mut ed, "b", "Test Battery", PORT, Vec3::X * 200.0);
        cable(&mut ed, "power functions", (motor, "PowerFunctionsWire"), (battery, "PowerFunctionsPort"));
        let inst = ed.instances.clone();
        let w = Wiring::new(&mut ed.lib, &inst, &[]);
        let c = &w.cables[0];
        assert!(w.cables.len() == 1 && c.ends == [Some(0), Some(1)], "{c:?}");
        let by = |x: f32| w.torn(|k, p| p + Vec3::X * if k == 1 { x } else { 0.0 });
        assert_eq!((by(0.0), by(5.0), by(-150.0), by(200.0)), (vec![], vec![], vec![], vec![c.part]));
    }

    /// The test car with a motor that has a wire, and a battery that stands on it, held by one stud.
    fn car(plugged: bool) -> Editor {
        let (mut lib, mut parts, mut weights) = crate::motion::drive::tests::model(40);
        let text = |lib: &Library, n: &str, more: &str| [lib.own_file(n).unwrap(), format!("\n{more}\n").into_bytes()].concat();
        let (motor, battery) = (text(&lib, "motor.dat", "0 !BC_CONN PowerFunctionsWire 0 -50 0 0 -1 0"), text(&lib, "mast.dat", "0 !BC_CONN PowerFunctionsPort 10 -80 0 1 0 0"));
        lib.put_virtual("wired.dat", motor);
        lib.put_virtual("battery.dat", battery);
        weights.by_part.extend([("wired", 40.0), ("battery", 60.0)].map(|(n, g)| (crate::splittable::norm(&format!("{n}.dat")), g)));
        parts.iter_mut().filter(|i| i.name == "motor.dat").for_each(|i| i.name = "wired.dat".into());
        parts.push(crate::motion::tests::at("battery", 0.0, -40.0, 0.0, 0.0));
        let mut ed = editor();
        ed.lib = lib;
        ed.clutch_weights = Some(std::sync::Arc::new(weights));
        let lines: Vec<usize> = parts.iter().map(|i| ed.add_part(&i.name, i.m, 4)).collect();
        if plugged {
            cable(&mut ed, "power functions", (lines[1], "PowerFunctionsWire"), (*lines.last().unwrap(), "PowerFunctionsPort"));
        }
        ed
    }

    fn go(ed: &mut Editor, seconds: f64) -> f64 {
        let w = crate::play::Wish { ahead: 1.0, ..Default::default() };
        (0..(seconds * 60.0) as i32).for_each(|_| drop(ed.drive_on(1.0 / 60.0, &w)));
        ed.play().gone()[0]
    }

    #[test]
    fn a_realistic_car_drives_only_with_power() {
        let mut ed = car(false);
        assert!(!ed.play().drive.real && ed.play().dead.is_empty() && go(&mut ed, 1.0) > 200.0);
        ed.play().restart();
        ed.play().make_real(true);
        let p = ed.play();
        assert!(p.brittle && p.powerless() && p.dead.len() == 1 && p.dead[0].1.contains("cable"), "{:?}", p.dead);
        assert!(go(&mut ed, 1.0).abs() < 2.0);
        // It is kept in the model, and Movement goes by it too.
        ed.keep_controls();
        assert!(ed.realistic() && String::from_utf8(ed.doc.serialize()).unwrap().contains("realistic"));
        assert!(ed.motion().dead[0].is_some());
        ed.motion().playing = true;
        (0..30).for_each(|_| drop(ed.run_motion(1.0 / 30.0)));
        assert!(ed.motion().mech.as_ref().unwrap().motors[0].angle.abs() < 0.01);
        ed.set_realistic(false);
        assert!(!ed.realistic() && !String::from_utf8(ed.doc.serialize()).unwrap().contains("realistic") && ed.motion().dead[0].is_none());
        (0..30).for_each(|_| drop(ed.run_motion(1.0 / 30.0)));
        assert!(ed.motion().mech.as_ref().unwrap().motors[0].angle.abs() > 1.0);
        // With its cable it goes as any other.
        let mut ed = car(true);
        ed.set_realistic(true);
        assert!(ed.play().brittle && ed.play().dead.is_empty(), "{:?}", ed.play().dead);
        assert!(go(&mut ed, 1.0) > 200.0);
    }

    #[test]
    fn what_loses_its_battery_in_a_crash_stops() {
        let mut ed = car(true);
        ed.floor(crate::play::floor::Do::Add(crate::play::floor::Kind::Wall)).unwrap();
        let p = ed.play();
        p.move_to(p.ground.picked.unwrap(), p.spot(700.0, 0.0, 0.0).0);
        p.make_real(true);
        p.power = 5.0;
        go(&mut ed, 3.0);
        let p = ed.play();
        let n = p.car.as_ref().unwrap().parts.len();
        assert!(p.lost.len() == 2 && p.powerless() && p.dead[0].1.contains("no cable"), "{:?} {:?}", p.lost, p.dead);
        // Put together again it has power.
        p.upright();
        let p = ed.play();
        assert!(p.lost.is_empty() && !p.powerless() && p.car.as_ref().unwrap().parts.len() == n + 2);
    }

    /// A cable to a wheel of all things: it tears as soon as the car drives, and the motor's own one doesn't.
    #[test]
    fn a_cable_that_a_wheel_pulls_tears_in_play() {
        let mut ed = car(true);
        let wheel = ed.instances.iter().find(|i| i.name == "wheel.dat" && i.m.w_axis.x > 0.0).unwrap().clone();
        let odd = [ed.lib.own_file("wheel.dat").unwrap(), b"\n0 !BC_CONN PowerFunctionsWire -20 -30 0 -0.7 -0.7 0\n".to_vec()].concat();
        ed.lib.put_virtual("odd.dat", odd);
        ed.doc.part_mut(wheel.line).unwrap().name = "odd.dat".into();
        ed.refresh();
        let battery = ed.instances.iter().find(|i| i.name == "battery.dat").unwrap().line;
        laid(&mut ed, "power functions", (wheel.line, "PowerFunctionsWire"), (battery, "PowerFunctionsPort"), 0.0);
        assert!(go(&mut ed, 1.0) > 100.0 && ed.play().lost.is_empty(), "nothing tears in a project that isn't realistic");
        ed.play().restart();
        ed.play().make_real(true);
        ed.play().brittle = false;
        go(&mut ed, 1.5);
        let last = ed.instances.len() - 1;
        let p = ed.play();
        assert!(p.lost == [last] && p.dead.is_empty() && p.gone()[0] > 200.0, "{:?} {:?} {:?}", p.lost, p.dead, p.gone());
        p.upright();
        assert!(ed.play().lost.is_empty());
    }

    /// A motor turns an arm. Its power comes over a receiver on that arm, whose own cable leads to a battery that stands.
    #[test]
    fn a_cable_that_an_arm_pulls_too_far_tears() {
        let (mut lib, mut parts) = crate::motion::tests::arm_between_posts();
        let with = |lib: &Library, n: &str, more: &str| [lib.own_file(n).unwrap(), format!("\n{more}\n").into_bytes()].concat();
        let (motor, arm) = (with(&lib, "servo.dat", "0 !BC_CONN PowerFunctionsWire 0 -20 30 0 -1 0"), with(&lib, "arm.dat", "0 !BC_CONN PowerFunctionsPort 10 -10 0 0 -1 0\n0 !BC_CONN PowerFunctionsWire 80 0 0 1 0 0"));
        lib.put_virtual("wired.dat", motor);
        lib.put_virtual("radio.dat", arm);
        parts.truncate(3);
        (parts[0].name, parts[2].name) = ("wired.dat".into(), "radio.dat".into());
        let mut ed = editor();
        ed.lib = lib;
        let lines: Vec<usize> = parts.iter().map(|i| ed.add_part(&i.name, i.m, 4)).collect();
        let battery = put(&mut ed, "b", "Test Battery", PORT, Vec3::new(130.0, 0.0, -20.0));
        cable(&mut ed, "power functions", (lines[0], "PowerFunctionsWire"), (lines[2], "PowerFunctionsPort"));
        cable(&mut ed, "power functions", (lines[2], "PowerFunctionsWire"), (battery, "PowerFunctionsPort"));
        ed.set_realistic(true);
        let swing = |ed: &mut Editor, to: f64| {
            let m = ed.motion();
            assert_eq!(m.dead, [None]);
            let x = &mut m.mech.as_mut().unwrap().motors[0];
            (x.servo, x.from, x.to, x.speed) = (true, -to, to, 30.0);
            m.playing = true;
            (0..240).for_each(|_| drop(ed.run_motion(1.0 / 60.0)));
            ed.motion().dead[0].clone()
        };
        assert_eq!(swing(&mut ed, 5.0), None);
        ed.reset_motion();
        let why = swing(&mut ed, 120.0);
        assert!(why.as_ref().is_some_and(|w| w.contains("nothing that has power")) && ed.status.contains("tore"), "{why:?} {}", ed.status);
        let at = |ed: &mut Editor| ed.motion().mech.as_ref().unwrap().motors[0].angle;
        let was = at(&mut ed);
        (0..60).for_each(|_| drop(ed.run_motion(1.0 / 60.0)));
        assert!((at(&mut ed) - was).abs() < 0.01 && was.abs() > 0.1);
        ed.reset_motion();
        assert_eq!(ed.motion().dead, [None]);
    }

    /// Which of the real parts give power: `BC_LIST` is a file with a part's file name first on each line.
    #[test]
    #[ignore]
    fn which_parts_give_power() {
        let mut lib = Library::new(crate::ldraw::find_ldraw_dir(None, std::env::var("BC_STUDIO").is_ok()));
        for l in std::fs::read_to_string(std::env::var("BC_LIST").unwrap()).unwrap().lines() {
            let name = l.split_whitespace().next().unwrap_or("").to_string();
            let i = Instance { line: 0, step: 0, m: Mat4::IDENTITY, color: 0, name: name.clone(), glow: None, glue: None };
            let w = Wiring::new(&mut lib, std::slice::from_ref(&i), &[]);
            let marks: Vec<_> = world_conns(&mut lib, &i).iter().filter_map(|c| c.kind.mark()).collect();
            println!("{} {name} | {} | {marks:?}", if w.runs[0] { "ON " } else { "off" }, lib.description(&name));
        }
    }
}
