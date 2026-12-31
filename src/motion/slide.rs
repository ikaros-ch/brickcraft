//! Racks that slide between beams, as in a steering: nothing goes through them, but parts on either side leave them only
//! the way along.

use super::{goes_along, goes_round, rings, Kind};
use crate::ldraw::{Aabb, Instance, Library};
use glam::Vec3;

/// A rack in its slide.
pub struct Slide {
    pub rack: usize,
    /// The biggest of the parts beside it.
    pub guide: usize,
    /// All that are beside it, and the gears on it.
    pub beside: Vec<usize>,
    /// Everything that lies along it, also pins: it slides past them.
    pub near: Vec<usize>,
    pub at: Vec3,
    pub axis: Vec3,
}

/// How far a side of the rack may be from a part that guides it, or in it (LDU).
const PLAY: f32 = 4.0;

/// The racks of a model that parts hold on three sides or all four, two of them opposite each other.
pub fn find(lib: &mut Library, inst: &[Instance]) -> Vec<Slide> {
    let racks: Vec<usize> = (0..inst.len()).filter(|k| lib.description(&inst[*k].name).contains("Gear Rack")).collect();
    let mut out = vec![];
    for rack in racks {
        let i = &inst[rack];
        let Some(teeth) = rings(lib, &i.name).into_iter().find(|r| r.kind == Kind::Rack) else { continue };
        let along = (0..3).max_by(|a, b| teeth.axis[*a].abs().total_cmp(&teeth.axis[*b].abs())).unwrap();
        let own = lib.part(&i.name).body();
        let back = i.m.inverse();
        // (which part, how big it is, and on which side: 0 and 1 are opposite each other, and so are 2 and 3)
        let mut sides: Vec<(usize, f32, usize)> = vec![];
        let mut gears: Vec<usize> = vec![];
        let mut near: Vec<usize> = vec![];
        for (k, o) in inst.iter().enumerate().filter(|x| x.0 != rack) {
            let m = back * o.m;
            if m.w_axis.truncate().distance(own.center()) > 600.0 {
                continue;
            }
            let b: Aabb = lib.part(&o.name).body().transformed(&m);
            let shared = |e: usize| own.max[e].min(b.max[e]) - own.min[e].max(b.min[e]);
            if (0..3).any(|e| shared(e) < -PLAY) {
                continue;
            }
            if shared(along) >= PLAY {
                near.push(k);
            }
            let d = lib.description(&o.name);
            if d.contains("Gear") {
                gears.push(k);
                continue;
            }
            let square = [m.x_axis, m.y_axis, m.z_axis].iter().all(|a| a.truncate().abs().max_element() > 0.99);
            if !square || goes_round(&d) || goes_along(&d) || shared(along) < PLAY {
                continue;
            }
            let across = [(along + 1) % 3, (along + 2) % 3];
            for (n, e) in across.into_iter().enumerate() {
                if shared(across[1 - n]) < PLAY {
                    continue;
                }
                for (far, gap) in [b.min[e] - own.max[e], own.min[e] - b.max[e]].into_iter().enumerate() {
                    if gap.abs() <= PLAY {
                        sides.push((k, (b.max - b.min).element_product(), n * 2 + far));
                    }
                }
            }
        }
        let on = |s: usize| sides.iter().any(|x| x.2 == s);
        if (0..4).filter(|s| on(*s)).count() < 3 {
            continue;
        }
        let guide = sides.iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))).unwrap().0;
        let mut beside: Vec<usize> = sides.iter().map(|x| x.0).chain(gears).collect();
        beside.sort_unstable();
        beside.dedup();
        out.push(Slide { rack, guide, beside, near, at: i.m.transform_point3(own.center()), axis: i.m.transform_vector3(teeth.axis).normalize_or_zero() });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::tests::{at, kit, run, solid};
    use super::super::Mechanism;
    use super::*;
    use glam::Mat4;

    /// A motor with a gear on a rack that lies between beams of the frame; `open`: without the ones that hold it down.
    fn slide(open: bool) -> (Library, Vec<Instance>) {
        let mut l = kit();
        let mut put = |n: &str, t: String| l.put_virtual(&format!("{n}.dat"), format!("0 {t}").into_bytes());
        put("3743", format!("Technic Gear Rack  1 x  4\n{}0 !BC_CONN PinHole 30 0 0 0 0 1 -10 10\n", solid([-40, -6, -10], [40, 6, 10])));
        put("g8", format!("Technic Gear  8 Tooth\n{}0 !BC_CONN AxleHole 0 0 -8 0 0 1 0 16\n", solid([-8, -8, -8], [8, 8, 8])));
        put("beam", format!("Beam\n{}", solid([-20, -10, -10], [20, 10, 10])));
        put("peg", format!("Technic Pin\\n{}", solid([-10, -4, -4], [10, 4, 4])));
        put("wall", format!("Wall\n{}0 !BC_CONN AntiStud 0 0 10 0 0 1\n0 !BC_CONN PinHole 0 0 -10 0 0 1 0 20\n", solid([-60, -60, -10], [60, 60, 10])));
        let glue = Some(std::sync::Arc::new(vec![7u64]));
        let by = |n: &str, x: f32, y: f32, z: f32| Instance { glue: glue.clone(), ..at(n, x, y, z, 0.0) };
        let y = 14.0;
        let mut i = vec![by("wall", 0.0, 0.0, 0.0), at("motor", 0.0, 0.0, 0.0, 0.0), at("axle", 0.0, 0.0, -10.0, 0.0), at("g8", 0.0, 0.0, -22.0, 0.0), at("3743", 0.0, y, -22.0, 0.0)];
        i.push(by("beam", 0.0, y + 18.0, -22.0));
        if !open {
            i.extend([by("beam", 0.0, y, -44.0), by("beam", -32.0, y - 18.0, -22.0), by("peg", 20.0, y + 3.0, -10.0)]);
        }
        (l, i)
    }

    #[test]
    fn a_rack_between_beams_slides_along() {
        let (mut l, i) = slide(true);
        assert!(find(&mut l, &i).is_empty());
        let (mut l, i) = slide(false);
        let s = find(&mut l, &i);
        assert!(s.len() == 1 && s[0].rack == 4 && s[0].guide == 0 && s[0].beside.contains(&3), "{:?}", s.iter().map(|s| (s.rack, s.guide, s.beside.clone())).collect::<Vec<_>>());
        let mut m = Mechanism::new(&mut l, &i, &[]).unwrap();
        m.set_restrict(true);
        m.motors[0].speed = 10.0;
        run(&mut m, 0.5);
        let by = m.placed(4, &i[4].m) * i[4].m.inverse();
        let gone = by.w_axis.truncate();
        assert!(gone.x.abs() > 4.0 && gone.y.abs() < 0.1 && gone.z.abs() < 0.1 && by.x_axis.x > 0.9999, "{gone} {}", m.about(&mut l, &i));
        assert!(!m.motors[0].stalled && by.y_axis.y > 0.9999 && Mat4::IDENTITY != by);
        assert_eq!(crate::ldraw::connectivity(&mut l, &i).0.iter().collect::<std::collections::HashSet<_>>().len(), 1, "all of it hangs together");
    }
}
