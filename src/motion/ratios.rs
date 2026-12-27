//! Gear Ratios: which gears turn each other, how fast and which way, told from the same teeth, axles, chains and
//! differentials as in Movement. Nothing has to be held by a frame for it, and nothing is driven.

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
}

impl GearNode {
    /// Its teeth, as short as can be.
    pub fn label(&self) -> String {
        if self.worm { "Worm".into() } else { format!("{}T", self.teeth) }
    }
}

impl GearReport {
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
    for [a, b] in links.iter().filter(|l| matches!(l.how, How::Fast | How::Splined)).map(|l| l.parts).chain(held) {
        let (a, b) = (root(&mut of, a), root(&mut of, b));
        of[a] = b;
    }
    let body: Vec<usize> = (0..inst.len()).map(|k| root(&mut of, k)).collect();
    let driven: HashSet<usize> = links.iter().filter(|l| matches!(l.how, How::Driven(_))).map(|l| body[l.parts[1]]).collect();
    let inside: HashSet<usize> = cases.iter().flat_map(|c| c.within.iter().copied()).collect();
    let between: HashSet<usize> = cases.iter().flat_map(|c| c.between.iter().copied()).collect();

    let n = teeth.len();
    let mut r = GearReport::default();
    // Who turns whom, and how fast for one turn of its own.
    let mut next: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n];
    let mut join = |a: usize, b: usize, k: f32| {
        next[a].push((b, k));
        next[b].push((a, if k == 0.0 { 0.0 } else { 1.0 / k }));
    };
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
            join(crown, side, alike(&teeth[crown].1, &teeth[side].1));
        }
        for k in (0..n).filter(|k| c.between.contains(&teeth[*k].0)) {
            join(crown, k, 0.0);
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
        (r.gears[start].train, r.gears[start].speed, r.gears[start].driver) = (t, 1.0, true);
        let mut todo = vec![start];
        while let Some(a) = todo.pop() {
            for &(b, k) in &next[a] {
                if r.gears[b].train == usize::MAX {
                    (r.gears[b].train, r.gears[b].speed) = (t, r.gears[a].speed * k);
                    todo.push(b);
                }
            }
        }
    }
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
