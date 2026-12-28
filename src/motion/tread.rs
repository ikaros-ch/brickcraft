//! What a tyre's tread does: how much of its ring is grooves is measured on its shape. A smooth tyre lays more rubber on
//! a road; blocks with room between them dig into what is soft. And what its width does: a wide tyre that carries little
//! stays on top of sand and mud, a narrow one under a heavy car cuts into it.

use crate::ldraw::PartGeom;
use glam::Vec3;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// How open a tread is: 0 where all of it touches the road, `OPEN` and more where wide gaps lie between its blocks.
const OPEN: f32 = 0.55;
/// What lies this much under the blocks (LDU) doesn't touch the road.
const DEEP: f32 = 1.0;
/// It is looked at every so many units along its axis, and in so many directions.
const STEP: f32 = 0.75;
const ROUND: usize = 720;

/// How far (LDU) rubber gives way on what is hard, and a tyre sinks into what is soft: what lies no deeper touches.
const GIVES: f32 = 1.5;
const SINKS: f32 = 6.0;
/// What an ordinary tyre of an ordinary car carries (grams) for each square LDU of its width by its radius.
const USUAL: f64 = 0.025;
/// How much that counts on each ground: with ten times as much to carry it grips worse by a factor of 10 to the power of
/// this. And at most that much worse and better.
const PRESSED: [f64; 6] = [0.05, 0.12, 0.05, 0.22, 0.28, 0.05];
const LIMITS: (f64, f64) = (0.55, 1.15);

/// How much better or worse than a tyre between the two a smooth one grips, and an open one: on nothing or a road, on
/// grass, on a road, on loose ground, on what is wet, on ice (see `things::GRIPS`).
const SMOOTH: [f64; 6] = [1.15, 0.7, 1.15, 0.75, 0.6, 0.85];
const BLOCKS: [f64; 6] = [0.85, 1.35, 0.85, 1.3, 1.5, 1.15];

/// How well a tyre with a tread so `open` (0 to 1) grips on a ground, beside one between the two.
pub fn grips(open: f64, on: u8) -> f64 {
    let k = (on as usize).min(5);
    if open < 0.5 { SMOOTH[k] + (1.0 - SMOOTH[k]) * open * 2.0 } else { 1.0 + (BLOCKS[k] - 1.0) * (open * 2.0 - 1.0) }
}

/// How well a tyre of this radius grips that treads `wide` (on what is hard, and on what is soft) and carries `load` grams,
/// beside one that is as wide as usual for that.
pub fn bears(wide: [f64; 2], radius: f64, load: f64, on: u8) -> f64 {
    let k = (on as usize).min(5);
    let wide = wide[matches!(k, 1 | 3 | 4) as usize].max(1.0);
    (load.max(2.0) / (wide * radius.max(1.0)) / USUAL).powf(-PRESSED[k]).clamp(LIMITS.0, LIMITS.1)
}

/// Whether it is narrow for what it carries (so that it digs into what is soft), or wide.
pub fn width(wide: [f64; 2], radius: f64, load: f64) -> &'static str {
    match bears(wide, radius, load, 3) {
        b if b < 0.9 => "narrow for this weight: they dig into sand and mud",
        b if b > 1.1 => "wide for this weight: they stay on top of sand and mud",
        _ => "",
    }
}

/// What such a tyre is, in a word or two.
pub fn kind(open: f64) -> &'static str {
    match open {
        o if o < 0.35 => "for the road",
        o if o < 0.65 => "all-round",
        _ => "off-road",
    }
}

/// How open the tread of tyre `name` is, 0 to 1, with its axis at `mid` along `axis`, and how wide it treads (LDU) on what
/// is hard and on what is soft.
pub fn open(g: &PartGeom, name: &str, (mid, axis): (Vec3, Vec3)) -> (f64, [f64; 2]) {
    // (a car is made anew whenever something comes off it)
    type Seen = HashMap<(String, usize), (f64, [f64; 2])>;
    static SEEN: LazyLock<Mutex<Seen>> = LazyLock::new(Default::default);
    let key = (name.to_string(), g.tris.len());
    if let Some(x) = SEEN.lock().unwrap().get(&key) {
        return *x;
    }
    let (gaps, wide) = gaps(g, mid, axis);
    let x = ((gaps / OPEN).min(1.0) as f64, wide.map(|w| w as f64));
    SEEN.lock().unwrap().insert(key, x);
    x
}

/// The share of its tread that doesn't touch the road, and how wide it treads on what is hard and on what is soft.
fn gaps(g: &PartGeom, mid: Vec3, axis: Vec3) -> (f32, [f32; 2]) {
    let (u, v) = axis.any_orthonormal_pair();
    let half = g.tris.iter().flat_map(|t| t.0).map(|p| (p - mid).dot(axis).abs()).fold(0.0, f32::max);
    let n = (2.0 * half / STEP) as usize;
    if n < 3 {
        return (0.0, [2.0 * half; 2]);
    }
    // How far it reaches at each place.
    let first = STEP / 2.0 - n as f32 * STEP / 2.0;
    let mut far = vec![[0.0f32; ROUND]; n];
    for (t, _) in &g.tris {
        let t = t.map(|p| Vec3::new((p - mid).dot(u), (p - mid).dot(v), (p - mid).dot(axis)));
        let (lo, hi) = (t[0].z.min(t[1].z).min(t[2].z), t[0].z.max(t[1].z).max(t[2].z));
        let from = ((lo - first) / STEP).ceil().max(0.0) as usize;
        let to = (((hi - first) / STEP).floor() + 1.0).clamp(0.0, n as f32) as usize;
        for (i, row) in far.iter_mut().enumerate().take(to).skip(from) {
            // Where the plane there cuts the triangle.
            let at = first + i as f32 * STEP;
            let mut cut = [(0, 1), (1, 2), (2, 0)].into_iter().filter(|&(a, b)| (t[a].z > at) != (t[b].z > at)).map(|(a, b)| t[a].lerp(t[b], (at - t[a].z) / (t[b].z - t[a].z)).truncate());
            let (Some(p), Some(q)) = (cut.next(), cut.next()) else { continue };
            // (all the directions between the two)
            let (a, b) = (p.to_angle(), q.to_angle());
            let turn = (b - a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            let steps = (turn.abs() / std::f32::consts::TAU * ROUND as f32).ceil() as usize + 1;
            for s in 0..=steps {
                let p = p.lerp(q, s as f32 / steps as f32);
                let way = ((p.to_angle() / std::f32::consts::TAU).rem_euclid(1.0) * ROUND as f32) as usize % ROUND;
                row[way] = row[way].max(p.length());
            }
        }
    }
    // The blocks' height at each place along it. A groove that runs all the way round lies under what is on both sides of it.
    let tip: Vec<f32> = far.iter().map(|r| r.iter().copied().fold(0.0, f32::max)).collect();
    let most = tip.iter().copied().fold(0.0, f32::max);
    let near = (10.0 / STEP) as usize;
    let top = |i: usize| {
        let side = |r: std::ops::RangeInclusive<usize>| tip[r].iter().copied().fold(0.0, f32::max);
        side(i.saturating_sub(near)..=i).min(side(i..=(i + near).min(n - 1)))
    };
    let (mut all, mut gaps) = (0.0f32, 0.0f32);
    for (i, r) in far.iter().enumerate() {
        let top = top(i);
        // (its shoulders don't touch a level road)
        if top > most - (0.06 * most).max(2.0) {
            all += 1.0;
            gaps += r.iter().filter(|x| **x < top - DEEP).count() as f32 / ROUND as f32;
        }
    }
    let wide = |deep: f32| tip.iter().filter(|x| **x > most - deep).count() as f32 * STEP;
    (gaps / all.max(1.0), [wide(GIVES), wide(SINKS)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ldraw::Library;

    /// A tyre 40 across and 20 wide with so many blocks round it, each `share` of the way to the next, and 3 high.
    fn tyre(blocks: usize, share: f32) -> PartGeom {
        let mut g = PartGeom::default();
        let n = blocks.max(1) * 24;
        let at = |k: usize, r: f32, z: f32| {
            let (s, c) = (k as f32 / n as f32 * std::f32::consts::TAU).sin_cos();
            Vec3::new(c * r, s * r, z)
        };
        for k in 0..n {
            let r = if blocks == 0 || ((k % 24) as f32) < share * 24.0 { 20.0 } else { 17.0 };
            g.tris.push(([at(k, r, -10.0), at(k + 1, r, -10.0), at(k + 1, r, 10.0)], 16));
            g.tris.push(([at(k, r, -10.0), at(k + 1, r, 10.0), at(k, r, 10.0)], 16));
        }
        g
    }

    #[test]
    fn the_room_between_the_blocks_tells_how_open_a_tread_is() {
        let of = |blocks, share| gaps(&tyre(blocks, share), Vec3::ZERO, Vec3::Z).0;
        assert_eq!(of(0, 1.0), 0.0);
        assert!((of(16, 0.75) - 0.25).abs() < 0.05 && (of(16, 0.5) - 0.5).abs() < 0.05, "{} {}", of(16, 0.75), of(16, 0.5));
    }

    #[test]
    fn smooth_tyres_grip_better_on_a_road_and_open_ones_off_it() {
        for on in 0..6 {
            let (a, b, c) = (grips(0.0, on), grips(0.5, on), grips(1.0, on));
            assert!(if on == 0 || on == 2 { a > b && b > c } else { a < b && b < c }, "{on}: {a} {b} {c}");
        }
        assert_eq!([0.0, 0.5, 1.0].map(kind), ["for the road", "all-round", "off-road"]);
    }

    #[test]
    fn width_counts_most_where_it_is_soft_and_with_a_heavy_car() {
        // (as wide as usual for 50 g)
        let usual = 50.0 / (40.0 * USUAL);
        let of = |wide: f64, load: f64, on: u8| bears([wide; 2], 40.0, load, on);
        for on in 0..6 {
            assert!((of(usual, 50.0, on) - 1.0).abs() < 1e-9);
            assert!(of(usual / 3.0, 50.0, on) < 1.0 && of(usual * 1.5, 50.0, on) > 1.0, "{on}");
            assert!(of(usual, 150.0, on) < 1.0, "{on}: heavier");
        }
        // A third as wide: hardly any worse on a road, a good deal worse on sand and in mud.
        let third = [2, 1, 3, 4].map(|on| of(usual / 3.0, 50.0, on));
        assert!(third[0] > 0.93 && third[0] > third[1] && third[1] > third[2] && third[2] > third[3] && third[2] < 0.82, "{third:?}");
        // The heavier the car the harder a tyre can push all the same, and nothing gets out of hand.
        for on in 0..6 {
            let push = |load: f64| load * of(usual, load, on);
            assert!((1..60).all(|k| push(k as f64 * 20.0) > push((k - 1) as f64 * 20.0)), "{on}");
            assert!(of(0.0, 5000.0, on) >= LIMITS.0 && of(500.0, 0.0, on) <= LIMITS.1);
        }
        assert_eq!([usual / 3.0, usual, usual * 2.0].map(|w| width([w; 2], 40.0, 50.0).split(' ').next().unwrap().to_string()), ["narrow", "", "wide"]);
    }

    /// A round tyre touches a road with its ridge, and sand with most of it.
    #[test]
    fn a_tyre_treads_wider_where_it_sinks_in() {
        let mut g = PartGeom::default();
        let at = |k: usize, z: f32| {
            let (s, c) = (k as f32 / 48.0 * std::f32::consts::TAU).sin_cos();
            // (30 at the middle, 20 at its sides 14 off it)
            let r = 30.0 - 10.0 * (z / 14.0).powi(2);
            Vec3::new(c * r, s * r, z)
        };
        for k in 0..48 {
            for i in -14..14 {
                let (a, b) = (i as f32, i as f32 + 1.0);
                g.tris.push(([at(k, a), at(k + 1, a), at(k + 1, b)], 16));
                g.tris.push(([at(k, a), at(k + 1, b), at(k, b)], 16));
            }
        }
        let [hard, soft] = gaps(&g, Vec3::ZERO, Vec3::Z).1;
        // (1.5 below the ridge at 5.4 to each side, 6 below it at 10.8)
        assert!((hard - 10.8).abs() < 1.6 && (soft - 21.7).abs() < 1.6, "{hard} {soft}");
        let [hard, soft] = gaps(&tyre(16, 0.5), Vec3::ZERO, Vec3::Z).1;
        assert!((hard - 20.0).abs() < 1.6 && (soft - 20.0).abs() < 1.6, "{hard} {soft}");
    }

    /// All of the library's tyres, from smooth to open (BC_TYRES=1, or some part numbers with commas between them; with --nocapture).
    #[test]
    fn tyres_by_their_tread() {
        let (Ok(dir), Ok(some)) = (std::env::var("LDRAWDIR"), std::env::var("BC_TYRES")) else { return };
        let mut lib = Library::new(Some(std::path::PathBuf::from(&dir)));
        let mut all: Vec<(f32, [f32; 4], String, String)> = vec![];
        let mut names: Vec<String> = std::fs::read_dir(std::path::Path::new(&dir).join("parts")).unwrap().filter_map(|e| e.ok()?.file_name().into_string().ok()).collect();
        names.sort();
        names.retain(|n| some == "1" || some.split(',').any(|s| n.strip_suffix(".dat") == Some(s)));
        for n in names {
            let first = std::fs::read(std::path::Path::new(&dir).join("parts").join(&n)).map(|b| String::from_utf8_lossy(&b[..b.len().min(90)]).lines().next().unwrap_or("").to_string()).unwrap_or_default();
            if !first.contains("Tyre") {
                continue;
            }
            let (g, d) = (lib.part(&n), lib.description(&n));
            if let Some((mid, axis, radius, half)) = super::super::drive::round(&g) {
                let (gaps, wide) = gaps(&g, mid, axis);
                all.push((gaps, [radius, half * 2.0, wide[0], wide[1]], n, d));
            }
        }
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all.iter().for_each(|a| println!("{:.2} radius {:.0} stands {:.0} hard {:.0} soft {:.0} {} {}", a.0, a.1[0], a.1[1], a.1[2], a.1[3], a.2.trim_end_matches(".dat"), a.3));
    }
}
