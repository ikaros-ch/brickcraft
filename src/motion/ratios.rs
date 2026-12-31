//! Gear Ratios: which gears turn each other, how fast and which way, told from the same teeth, axles, chains and
//! differentials as in Movement. Nothing has to be held by a frame for it, and nothing is driven.

use super::drive::Does;
use super::*;

/// One gear in a gear report: where it is, its train, and how fast and which way it turns
/// for one turn of its train's driver (negative = the other way round).
#[derive(Clone, Debug)]
pub struct GearNode {
    pub line: usize,
    pub name: String,
    /// (a worm counts as one tooth)
    pub teeth: u32,
    pub worm: bool,
    pub radius: f32,
    pub centre: Vec3,
    pub axis: Vec3,
    pub train: usize,
    pub speed: f32,
    pub driver: bool,
    /// The gear on a differential's case: the axles in it turn as fast as it does together.
    pub differential: bool,
    /// One of the small gears in a differential.
    pub inside: bool,
    /// How many times the torque of its train's driver it has at most (0: it stands still between two others).
    pub times: f32,
}

/// The model's gear trains: gears that mesh, share an axle or a chain or are joined by a differential turn
/// together; each train is driven by the gear on a motor's axle (else by one at its beginning).
#[derive(Clone, Debug, Default)]
pub struct GearReport {
    pub gears: Vec<GearNode>,
    /// Meshing pairs (indices into `gears`).
    pub meshes: Vec<(usize, usize)>,
    /// Pairs on one chain, next to each other (indices into `gears`).
    pub chained: Vec<(usize, usize)>,
    /// Gears on one axle (indices into `gears`).
    pub shared: Vec<(usize, usize)>,
    /// Per train: its driver (index into `gears`) and whether a motor drives it.
    pub trains: Vec<(usize, bool)>,
    /// Per train: the motors that drive it (their lines), and what they do together at its driver.
    pub power: Vec<Option<(Vec<usize>, Does)>>,
    /// The gear of each train that turns with a wheel (of several the slowest).
    pub wheels: Vec<Option<usize>>,
}

impl GearNode {
    /// Its teeth, as short as can be.
    pub fn label(&self) -> String {
        if self.worm { "Worm".into() } else { format!("{}T", self.teeth) }
    }
}

impl GearReport {
    /// How fast gear `k` turns with nothing to push, and the torque it has at most, if a motor drives it. (As if nothing
    /// were lost to friction.)
    pub fn does(&self, k: usize) -> Option<Does> {
        let (g, (_, d)) = (&self.gears[k], self.power.get(self.gears[k].train)?.as_ref()?);
        (g.times > 0.0).then(|| Does { rpm: d.rpm * g.speed.abs() as f64, ncm: d.ncm * g.times as f64, ..*d })
    }

    /// What the motors of a train put in, and what comes out at the wheels or else at its last gear, in words. Nothing without a motor.
    pub fn told(&self, train: usize) -> Vec<String> {
        use crate::i18n::t;
        let Some(Some((of, d))) = self.power.get(train) else { return vec![] };
        let line = |what: String, d: &Does| {
            let [rpm, ncm, watts] = crate::point::numbers(d);
            (format!("{what}: {rpm}, {ncm}"), watts)
        };
        let who = if of.len() > 1 { format!("{} {}", of.len(), t("motors together")) } else { t("Motor").to_string() };
        let (first, watts) = line(who, d);
        let guess = if d.known { "" } else { t(" (a guess)") };
        let mut out = vec![format!("{first}, {watts}{guess}")];
        let end = self.wheels[train].or(self.output(train));
        if let Some((k, d)) = end.and_then(|k| Some((k, self.does(k)?))) {
            // (behind a differential a gear inside it turns with the wheel, and another one on the other side)
            let place = match self.wheels[train] {
                Some(_) if self.gears[k].inside => t("At each wheel").to_string(),
                Some(_) => t("At the wheels").to_string(),
                None => format!("{} {}", t("Comes out at"), self.gears[k].label()),
            };
            out.push(line(place, &d).0);
        }
        out
    }

    /// A train's slowest or fastest gear, for its overall ratio.
    pub fn output(&self, train: usize) -> Option<usize> {
        let (d, _) = *self.trains.get(train)?;
        let ids = (0..self.gears.len()).filter(|k| self.gears[*k].train == train && *k != d && !self.gears[*k].inside);
        ids.max_by(|a, b| (self.gears[*a].speed.abs() - 1.0).abs().total_cmp(&(self.gears[*b].speed.abs() - 1.0).abs()))
    }
}

/// How fast the second of two rings that mesh turns about its axis for each turn of the first.
fn rate(a: &Ring, b: &Ring) -> Option<f32> {
    let at = [a.at.as_dvec3(), b.at.as_dvec3()];
    let axes = [a.axis.as_dvec3(), b.axis.as_dvec3()];
    let [x, y] = rims([a.kind, b.kind], [(DVec3::ZERO, axes[0], a.radius as f64), (DVec3::ZERO, axes[1], b.radius as f64)], at)?;
    let way = -axes[0].dot(x.1) * axes[1].dot(y.1);
    (way != 0.0).then(|| way.signum() as f32 * a.teeth / b.teeth)
}

pub fn gear_report(lib: &mut Library, inst: &[Instance]) -> GearReport {
    let (mut teeth, mut out): (Vec<(usize, Ring)>, Vec<(usize, usize, Ring)>) = Default::default();
    for (p, i) in inst.iter().enumerate() {
        for r in rings(lib, &i.name) {
            let axis = i.m.transform_vector3(r.axis).normalize_or_zero();
            // Gears side by side are told to turn the same way or not as seen from one side.
            let axis = if axis.max_element() < -axis.min_element() { -axis } else { axis };
            let r = Ring { at: i.m.transform_point3(r.at), axis, ..r };
            if r.drives() {
                out.push((out.len(), p, r));
            } else if r.kind != Kind::Rack {
                teeth.push((p, r));
            }
        }
    }
    if teeth.is_empty() {
        return GearReport::default();
    }
    let mut links = links(lib, inst, &[], &out);
    let (cases, _) = differentials(lib, inst, &teeth, &mut links);
    // What turns as one.
    let mut of: Vec<usize> = (0..inst.len()).collect();
    let rings = shift::find(lib, inst);
    let held = rings.iter().flat_map(|f| f.held().map(|g| [f.ring, g]));
    for [a, b] in links.iter().filter(|l| matches!(l.how, How::Fast | How::Splined | How::Slips | How::Bends)).map(|l| l.parts).chain(held) {
        let (a, b) = (root(&mut of, a), root(&mut of, b));
        of[a] = b;
    }
    let body: Vec<usize> = (0..inst.len()).map(|k| root(&mut of, k)).collect();
    let driven: HashSet<usize> = links.iter().filter(|l| matches!(l.how, How::Driven(_))).map(|l| body[l.parts[1]]).collect();
    let inside: HashSet<usize> = cases.iter().flat_map(|c| c.within.iter().copied()).collect();
    let between: HashSet<usize> = cases.iter().flat_map(|c| c.between.iter().copied()).collect();

    let n = teeth.len();
    let mut r = GearReport::default();
    // Who turns whom, how fast for one turn of its own, and how much of its torque that gets.
    let mut next: Vec<Vec<(usize, f32, f32)>> = vec![Vec::new(); n];
    let mut split = |a: usize, b: usize, k: f32, gets: f32| {
        let back = |x: f32| if x == 0.0 { 0.0 } else { 1.0 / x };
        next[a].push((b, k, gets));
        next[b].push((a, back(k), back(gets)));
    };
    let mut join = |a: usize, b: usize, k: f32| split(a, b, k, 1.0 / k.abs());
    let alike = |a: &Ring, b: &Ring| a.axis.dot(b.axis).signum();
    for a in 0..n {
        for b in a + 1..n {
            let ((p, x), (q, y)) = (&teeth[a], &teeth[b]);
            if body[*p] == body[*q] {
                if on_line(x.at, x.axis, y.at, y.axis) {
                    join(a, b, alike(x, y));
                    if p != q {
                        r.shared.push((a, b));
                    }
                }
            } else if !between.contains(p) && !between.contains(q) && meet(x, y) {
                if let Some(k) = rate(x, y) {
                    join(a, b, k);
                    r.meshes.push((a, b));
                }
            }
        }
    }
    for run in chain::loops(inst) {
        let on: Vec<(usize, f32)> = teeth.iter().enumerate().filter_map(|(k, (_, t))| Some((k, run.runs_on(t)? * t.axis.dot(run.axis).signum()))).collect();
        for w in on.windows(2) {
            join(w[0].0, w[1].0, w[0].1 / w[1].1);
            r.chained.push((w[0].0, w[1].0));
        }
    }
    // Straight on, what is on either side of a differential turns as fast as its case; the gears between stand still in it.
    let mut crowns: HashSet<usize> = HashSet::new();
    for c in &cases {
        let on = |p: usize| (0..n).find(|k| body[teeth[*k].0] == body[p] && on_line(teeth[*k].1.at, teeth[*k].1.axis, c.at, c.axis));
        let Some(crown) = on(c.case) else { continue };
        crowns.insert(crown);
        for side in c.sides.iter().filter_map(|p| on(*p)).filter(|k| *k != crown) {
            // (either side gets half of what turns the case)
            split(crown, side, alike(&teeth[crown].1, &teeth[side].1), 0.5);
        }
        for k in (0..n).filter(|k| c.between.contains(&teeth[*k].0)) {
            split(crown, k, 0.0, 0.0);
        }
    }

    for (k, (p, t)) in teeth.iter().enumerate() {
        r.gears.push(GearNode {
            line: inst[*p].line,
            name: lib.description(&inst[*p].name),
            teeth: t.teeth.round() as u32,
            worm: t.kind == Kind::Worm,
            radius: t.radius,
            centre: t.at,
            axis: t.axis,
            train: usize::MAX,
            speed: 0.0,
            driver: false,
            differential: crowns.contains(&k),
            inside: inside.contains(p),
            times: 0.0,
        });
    }
    let on_motor = |k: usize| driven.contains(&body[teeth[k].0]);
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|k| (!on_motor(*k), r.gears[*k].inside, r.gears[*k].differential, r.gears[*k].line));
    for start in order {
        if r.gears[start].train != usize::MAX {
            continue;
        }
        let t = r.trains.len();
        r.trains.push((start, on_motor(start)));
        (r.gears[start].train, r.gears[start].speed, r.gears[start].driver, r.gears[start].times) = (t, 1.0, true, 1.0);
        let mut todo = vec![start];
        while let Some(a) = todo.pop() {
            for &(b, k, gets) in &next[a] {
                if r.gears[b].train == usize::MAX {
                    (r.gears[b].train, r.gears[b].speed, r.gears[b].times) = (t, r.gears[a].speed * k, r.gears[a].times * gets);
                    todo.push(b);
                }
            }
        }
    }
    // What the motors of each train do together. (Not those on the other side of a differential from its driver: they only
    // hold against it there.)
    let rolls: HashSet<usize> = (0..inst.len()).filter(|p| is_wheel(&lib.description(&inst[*p].name))).map(|p| body[p]).collect();
    let with_wheel: Vec<usize> = (0..n).filter(|k| r.gears[*k].speed != 0.0 && rolls.contains(&body[teeth[*k].0])).collect();
    let slow = |k: &&usize| r.gears[**k].speed.abs();
    r.wheels = (0..r.trains.len()).map(|t| with_wheel.iter().filter(|k| r.gears[**k].train == t).min_by(|a, b| slow(a).total_cmp(&slow(b))).copied()).collect();
    let mut strong: Vec<Vec<(usize, Does, f64)>> = vec![Vec::new(); r.trains.len()];
    for l in &links {
        let How::Driven(m) = l.how else { continue };
        let (_, part, ring) = &out[m];
        let of = out[..m].iter().filter(|o| o.1 == *part).count();
        let on = (0..n).filter(|k| body[teeth[*k].0] == body[l.parts[1]] && r.gears[*k].times > 0.0);
        let Some(g) = on.min_by_key(|k| r.gears[*k].line).map(|k| &r.gears[k]).filter(|g| (g.times * g.speed.abs() - 1.0).abs() < 1e-3) else { continue };
        let i = &inst[*part];
        let told = outputs(lib, &i.name).get(of).and_then(|o| o.1);
        // (a servo that turns wheels stands for the motor of the same shape)
        let servo = ring.kind == Kind::Servo && r.wheels[g.train].is_none();
        if !strong[g.train].iter().any(|s| s.0 == m) {
            strong[g.train].push((m, Does::of(&i.name, told, servo), g.speed.abs() as f64));
        }
    }
    r.power = strong.iter().map(|all| {
        let lines = all.iter().map(|s| inst[out[s.0].1].line).collect();
        Some((lines, Does::together(&all.iter().map(|s| (s.1, s.2)).collect::<Vec<_>>())?))
    }).collect();
    r
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;

    fn speeds(l: &mut Library, i: &[Instance]) -> (GearReport, Vec<f32>) {
        let r = gear_report(l, i);
        let s = r.gears.iter().map(|g| g.speed).collect();
        (r, s)
    }

    /// Gears as in the owner's picture: a 14-tooth bevel gear across the 22-tooth one that closes a differential.
    #[test]
    fn bevel_gears_and_a_differential_have_ratios() {
        let (mut l, mut i) = open_case();
        let numbered = |i: &[Instance]| i.iter().enumerate().map(|(line, i)| Instance { line, ..i.clone() }).collect::<Vec<_>>();
        let r = gear_report(&mut l, &i[..2]);
        assert_eq!((r.gears.len(), r.trains.len()), (1, 1), "a bevel gear alone counts too: {r:?}");
        // On either half axle a gear further out, with one beside it on the left.
        let line = |n: &str, z: f32| at(n, 0.0, 0.0, z, 0.0);
        i.extend([line("g8", 90.0), line("g24", -90.0), at("g8", 40.0, 0.0, -90.0, 0.0)]);
        let i = numbered(&i);
        let (r, s) = speeds(&mut l, &i);
        let of = |name: &str| r.gears.iter().zip(&s).filter(|g| i[g.0.line].name == format!("{name}.dat")).map(|g| *g.1).collect::<Vec<_>>();
        assert_eq!(r.trains.len(), 1, "all in one train: {r:#?}");
        assert!(r.gears[r.trains[0].0].teeth == 14, "the gear outside drives, not the one on the case: {r:#?}");
        let case = of("69761")[0];
        assert!((case.abs() - 14.0 / 22.0).abs() < 1e-3, "{case}");
        assert!((of("g24")[0] - case).abs() < 1e-3 && (of("g8")[0] - case).abs() < 1e-3 && (of("g8")[1] + 3.0 * case).abs() < 1e-3, "both half axles turn as the case does, and turn what they mesh with: {r:#?}");
        let small: Vec<&GearNode> = r.gears.iter().filter(|g| g.inside).collect();
        assert!(small.len() == 5 && small.iter().filter(|g| g.speed == 0.0).count() == 3, "{small:#?}");
        assert!(r.output(0).is_some_and(|k| r.gears[k].teeth == 8 && r.gears[k].speed.abs() > 1.9), "{:?}", r.output(0));
        assert_eq!(r.meshes.len(), 2, "the gears inside are not told of one by one: {:?}", r.meshes);
    }

    /// How fast each gear turns, and which way, whatever way round it was put on its axle.
    #[test]
    fn pairs_of_gears_have_ratios() {
        let mut l = kit();
        l.put_virtual("4716.dat", b"0 Technic Worm Gear 2L\n0 !BC_CONN AxleHole 0 0 -20 0 0 1 0 40\n".to_vec());
        // Side by side; one the other way round; a worm across a gear; two at a right angle.
        let across = |n: &str, x: f32, y: f32, z: f32| Instance { m: Mat4::from_translation(Vec3::new(x, y, z)) * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2), ..at(n, 0.0, 0.0, 0.0, 0.0) };
        let over = |n: &str, x: f32, y: f32, z: f32| Instance { m: Mat4::from_translation(Vec3::new(x, y, z)) * Mat4::from_rotation_y(std::f32::consts::PI), ..at(n, 0.0, 0.0, 0.0, 0.0) };
        let pairs: [(&str, Instance, Instance, f32); 4] = [
            ("8 and 24", at("g8", 0.0, 0.0, 0.0, 0.0), at("g24", 40.0, 0.0, 0.0, 0.0), -1.0 / 3.0),
            ("the other way round", at("g8", 0.0, 0.0, 0.0, 0.0), over("g24", 40.0, 0.0, 0.0), -1.0 / 3.0),
            ("bevels across", at("b12", 0.0, 0.0, 0.0, 0.0), across("b12", 15.0, 0.0, 15.0), -1.0),
            ("a worm", across("4716", 0.0, 40.0, 0.0), at("g24", 0.0, 0.0, 0.0, 0.0), 1.0 / 24.0),
        ];
        for (name, a, b, want) in pairs {
            let (r, s) = speeds(&mut l, &[a, b]);
            assert_eq!((r.gears.len(), r.trains.len(), r.meshes.len()), (2, 1, 1), "{name}: {r:#?}");
            assert!((s[1].abs() - want.abs()).abs() < 1e-3, "{name}: {s:?}");
            if name != "bevels across" && name != "a worm" {
                assert!(s[1] < 0.0, "{name}: gears side by side turn against each other: {s:?}");
            }
        }
    }

    /// A motor's torque behind gears: as many times more as they are slower, half of it on either side of a differential,
    /// and that of two motors on one train together.
    #[test]
    fn gears_tell_the_torque_of_their_motors() {
        let (mut l, i) = chained();
        let r = gear_report(&mut l, &i);
        let own = r.does(r.trains[0].0).unwrap();
        let slow = r.does(1).unwrap();
        assert!(own.ncm > 0.0 && (slow.ncm / own.ncm - 3.0).abs() < 1e-3 && (own.rpm / slow.rpm - 3.0).abs() < 1e-3, "{own:?} {slow:?}");
        assert!((own.watts() - slow.watts()).abs() < 1e-6, "gears give no power");
        assert_eq!(r.power[0].as_ref().unwrap().0.len(), 1);
        // (no wheel: what comes out at the last gear is told; with one, what the wheel gets)
        assert!(r.wheels[0].is_none() && r.told(0)[1].starts_with("Comes out at"), "{:?}", r.told(0));
        let mut rolling = i.clone();
        let on = i[5].m; // the large gear
        l.put_virtual("rim.dat", b"0 Wheel Rim 20 x 30\n3 16 0 0 0 1 0 0 0 1 0\n0 !BC_CONN AxleHole 0 0 -10 0 0 1 0 20\n".to_vec());
        rolling.push(Instance { m: on * Mat4::from_translation(Vec3::new(0.0, 0.0, 20.0)), name: "rim.dat".into(), line: 99, ..i[0].clone() });
        let w = gear_report(&mut l, &rolling);
        assert!(w.wheels[0] == Some(1) && w.told(0)[1].starts_with("At the wheels"), "{:?} {:?}", w.wheels, w.told(0));
        // No motor: nothing is told.
        let (mut l, i) = open_case();
        let r = gear_report(&mut l, &i);
        assert!(r.power.iter().all(|p| p.is_none()) && (0..r.gears.len()).all(|k| r.does(k).is_none()));
        // Behind the case each side has as much speed and half the torque; what stands still between them has none.
        let case = r.gears.iter().find(|g| g.differential).unwrap();
        let sides: Vec<&GearNode> = r.gears.iter().filter(|g| g.inside && g.speed != 0.0).collect();
        assert!(!sides.is_empty() && sides.iter().all(|g| (g.times / case.times - 0.5).abs() < 1e-3), "{r:#?}");
        assert!(r.gears.iter().filter(|g| g.speed == 0.0).all(|g| g.times == 0.0));
        // Two alike on one axle: twice the torque, no faster. One behind a gear three times as fast gives three times its own.
        let d = Does { rpm: 300.0, ncm: 10.0, known: true };
        let two = Does::together(&[(d, 1.0), (d, 1.0)]).unwrap();
        assert!((two.rpm - 300.0).abs() < 1e-9 && (two.ncm - 20.0).abs() < 1e-9);
        let geared = Does::together(&[(d, 3.0)]).unwrap();
        assert!((geared.rpm - 100.0).abs() < 1e-9 && (geared.ncm - 30.0).abs() < 1e-9);
        // A slow one beside a fast one: between the two.
        let mixed = Does::together(&[(d, 1.0), (Does { rpm: 100.0, ..d }, 1.0)]).unwrap();
        assert!((mixed.rpm - 150.0).abs() < 1e-9 && Does::together(&[]).is_none());
    }

    /// The gears on a chain, and a gear loose on an axle.
    #[test]
    fn chains_and_loose_gears_have_ratios() {
        let (mut l, i) = chained();
        let (r, s) = speeds(&mut l, &i);
        assert_eq!((r.gears.len(), r.trains.len(), r.chained.len()), (2, 1, 1), "{r:#?}");
        assert!(r.trains[0].1 && (s[1] - 8.0 / 24.0).abs() < 1e-3, "a motor drives the small one, the big one turns the same way: {s:?}");
        let mut l = kit();
        l.put_virtual("loose.dat", b"0 Technic Gear 16 Tooth\n3 16 -20 -20 -10 20 -20 -10 0 20 10\n0 !BC_CONN PinHole 0 0 -10 0 0 1 0 20\n".to_vec());
        let i = [at("axle", 0.0, 0.0, 0.0, 0.0), at("g8", 0.0, 0.0, 20.0, 0.0), at("g24", 0.0, 0.0, -20.0, 0.0), at("loose", 0.0, 0.0, 0.0, 0.0)];
        let (r, s) = speeds(&mut l, &i);
        assert!(r.trains.len() == 2 && r.shared == [(0, 1)] && s[..2] == [1.0, 1.0], "a gear with a round hole doesn't turn with the axle: {r:#?}");
    }
}
