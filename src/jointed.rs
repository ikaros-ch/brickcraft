//! Parts that move inside. A shock absorber or a universal joint is one part in the library, put together from
//! pieces: here is which of its pieces move against which, how far, and how hard the spring between them is.

use crate::ldraw::{Conn, Instance, Library, OwnWheel, OWN_PIECE};
use glam::{Mat4, Vec3};

/// A piece as the part's file names it, placed in the part (colour 16: that of the part).
#[derive(Clone, Debug)]
pub struct Piece {
    pub name: String,
    pub color: u32,
    pub m: Mat4,
}

/// How two groups of pieces move against each other: along a line through `at`, or about it.
#[derive(Clone, Debug)]
pub struct Within {
    pub groups: [usize; 2],
    pub at: Vec3,
    pub axis: Vec3,
    pub turns: bool,
    /// How far the second may go from where it is (LDU or radians); None: as far as it likes.
    pub range: Option<[f32; 2]>,
    /// How hard its spring pushes back when it is squeezed all the way (newtons; one that turns: at two studs from
    /// its line). 0: no spring.
    pub push: f32,
    /// How many times slower than a bare spring it gives way.
    pub slow: f32,
    /// A motor turns the second in the first: its turns a minute and its strength (newton centimetres).
    pub motor: Option<[f32; 2]>,
}

#[derive(Clone, Debug)]
pub struct Jointed {
    /// The pieces that move as one, group by group. The first is what glue and tyres hold on to.
    pub groups: Vec<Vec<Piece>>,
    pub within: Vec<Within>,
    /// Springs between the first two groups, drawn as long as they are at that moment, and the frame along whose y.
    pub coils: Vec<Piece>,
    pub base: Mat4,
}

/// Shock absorbers and the like, by the names of their pieces: those that stay, those that slide along the
/// first one's y, and how near and how far the first of the one is to the first of the other. LDraw's compressed and extended
/// versions say how far; for those with one version only it is measured from the shapes.
type Slider = (&'static [&'static str], &'static [&'static str], [f32; 2]);
const SLIDERS: &[Slider] = &[
    (&["4255"], &["4254"], [90.0, 110.0]),
    (&["2909"], &["2910"], [80.0, 120.0]),
    (&["32181c05", "32181c01", "32181c03"], &["32183c02", "32183c01"], [120.0, 180.0]),
    (&["48912", "48914", "48915", "u9013"], &["48913", "48917"], [170.0, 204.0]),
    (&["65143c01"], &["65141c01"], [55.0, 95.0]),
    (&["69633c01"], &["69635"], [270.0, 330.0]),
    (&["80022"], &["80021"], [140.0, 160.0]),
    (&["80433"], &["80432"], [96.0, 120.0]),
    (&["2484"], &["2485"], [10.0, 16.0]),
    (&["2605"], &["2606"], [27.0, 42.0]),
];

/// How hard each spring is, squeezed all the way (newtons). Nobody has published measured ones: these are the
/// makers' words (soft, normal, stiff, extra stiff) put in order.
const COILS: &[(&str, f32)] = &[
    ("41837", 3.0),
    ("90026", 3.0),
    ("70038", 5.0),
    ("71953", 8.0),
    ("90033", 8.0),
    ("22977", 12.0),
    ("u9409", 3.0),
    ("u9410", 5.0),
    ("41355", 8.0),
    ("u9411", 12.0),
    ("22020", 6.0),
    ("48918", 7.0),
    ("80028", 0.0),
    ("u9562", 7.0),
    ("u9335", 4.0),
    ("u9070", 1.0),
    ("70864", 3.0),
];
/// Those whose spring is out of sight inside a piece, and those that are slowed down by oil or air.
const HIDDEN: &[(&str, f32)] = &[("65143c01", 4.0), ("69633c01", 10.0)];
const DAMPED: &[&str] = &["32181c05", "32181c01", "32181c03"];

/// Universal joints: the ends (a fork about their own x) and the cross between them.
pub const FORKS: &[&str] = &["62520", "3712", "575"];
pub const CROSSES: &[&str] = &["62519", "3326", "3326a", "3326b"];

/// The axle housing that turns against a spring in its frame, about its own y.
const SPRUNG_AXLE: (&str, &[&str], &str) = ("984", &["985", "986", "u9013"], "987");

/// The number of a piece's file: without its ending and Stud.io's leading underscore.
pub fn number(name: &str) -> String {
    name.rsplit(['/', '\\']).next().unwrap_or(name).to_lowercase().trim_end_matches(".dat").trim_start_matches('_').to_string()
}

/// What moves inside part `name`, or None when it is all one piece.
pub fn jointed(lib: &mut Library, name: &str) -> Option<Jointed> {
    let (name, there) = lib.moved_to(name);
    let mut own = jointed_now(lib, &name)?;
    if there != Mat4::IDENTITY {
        own.groups.iter_mut().flatten().chain(&mut own.coils).for_each(|p| p.m = there * p.m);
        for w in &mut own.within {
            (w.at, w.axis) = (there.transform_point3(w.at), there.transform_vector3(w.axis).normalize_or(w.axis));
        }
        own.base = there * own.base;
    }
    Some(own)
}

fn jointed_now(lib: &mut Library, name: &str) -> Option<Jointed> {
    let wheels = lib.own_wheels(name).0;
    if !wheels.is_empty() {
        let group = |k: usize| vec![Piece { name: format!("{OWN_PIECE}{k}/{name}"), color: 16, m: Mat4::IDENTITY }];
        let within = |(k, w): (usize, &OwnWheel)| Within { groups: [0, k + 1], at: w.at, axis: w.axis, turns: true, range: None, push: 0.0, slow: 1.0, motor: Some(w.motor) };
        return Some(Jointed { groups: (0..=wheels.len()).map(group).collect(), within: wheels.iter().enumerate().map(within).collect(), coils: vec![], base: Mat4::IDENTITY });
    }
    let refs = lib.pieces(name);
    if !(2..=14).contains(&refs.len()) {
        return None;
    }
    let all: Vec<(String, Piece)> = refs.into_iter().map(|p| (number(&p.name), p)).collect();
    let of = |names: &[&str]| -> Vec<Piece> { all.iter().filter(|x| names.contains(&x.0.as_str())).map(|x| x.1.clone()).collect() };
    let first = |names: &[&str]| all.iter().find(|x| names.contains(&x.0.as_str()));
    for (stays, slides, [near, far]) in SLIDERS {
        let (Some(a), Some(b)) = (first(stays), first(slides)) else { continue };
        let from = a.1.m.w_axis.truncate();
        let axis = a.1.m.y_axis.truncate().normalize_or(Vec3::Y);
        let now = (b.1.m.w_axis.truncate() - from).dot(axis);
        let coils: Vec<Piece> = all.iter().filter(|x| !stays.contains(&x.0.as_str()) && !slides.contains(&x.0.as_str())).map(|x| x.1.clone()).collect();
        let hard = |k: &str| COILS.iter().chain(HIDDEN).find(|c| k == c.0 || k.strip_prefix(c.0).is_some_and(|r| r.starts_with(['-', 'c']))).map(|c| c.1);
        let push = all.iter().filter_map(|x| hard(&x.0)).sum();
        let slow = if stays.iter().any(|s| DAMPED.contains(s)) { 4.0 } else { 1.0 };
        // (a hundredth of a unit to spare, for how files round)
        let range = Some([(near - now).min(0.0), (far - now).max(0.0)]);
        return Some(Jointed { groups: vec![of(stays), of(slides)], within: vec![Within { groups: [0, 1], at: from, axis, turns: false, range, push, slow, motor: None }], coils, base: a.1.m });
    }
    let ends: Vec<Piece> = of(FORKS);
    if let (2, Some((_, cross))) = (ends.len(), first(CROSSES)) {
        let at = cross.m.w_axis.truncate();
        let within = (0..2).map(|k| Within { groups: [k, 2], at, axis: ends[k].m.x_axis.truncate().normalize(), turns: true, range: None, push: 0.0, slow: 1.0, motor: None }).collect();
        return Some(Jointed { groups: ends.into_iter().map(|e| vec![e]).chain([vec![cross.clone()]]).collect(), within, coils: vec![], base: Mat4::IDENTITY });
    }
    let (turns, frame, spring) = SPRUNG_AXLE;
    let (_, axle) = first(&[turns])?;
    let mut still = of(frame);
    if still.is_empty() {
        return None;
    }
    still.extend(of(&[spring]));
    let within = vec![Within { groups: [0, 1], at: axle.m.w_axis.truncate(), axis: Vec3::Y, turns: true, range: Some([-1.0, 1.0]), push: 3.0, slow: 1.0, motor: None }];
    Some(Jointed { groups: vec![still, vec![axle.clone()]], within, coils: vec![], base: Mat4::IDENTITY })
}

impl Jointed {
    /// Whether it is a robot: its pieces are wheels that turn in it.
    pub fn driven(&self) -> bool {
        self.within.iter().any(|w| w.motor.is_some())
    }

    /// The group each connection belongs to: the one with a piece whose surface is nearest to it.
    pub fn owners(&self, lib: &mut Library, conns: &[Conn]) -> Vec<usize> {
        if self.driven() {
            return vec![0; conns.len()];
        }
        let points: Vec<Vec<Vec3>> = self
            .groups
            .iter()
            .map(|g| g.iter().flat_map(|p| lib.part(&p.name).tris.iter().flat_map(|t| t.0).map(|v| p.m.transform_point3(v)).collect::<Vec<_>>()).collect())
            .collect();
        let far = |p: Vec3, g: usize| points[g].iter().map(|v| v.distance_squared(p)).fold(f32::MAX, f32::min);
        conns
            .iter()
            .map(|c| {
                let p = c.pos + c.axis * ((c.lo + c.hi) / 2.0);
                (0..points.len()).map(|g| (far(p, g), g)).min_by(|a, b| a.0.total_cmp(&b.0)).map_or(0, |x| x.1)
            })
            .collect()
    }

    /// The part's pieces to be drawn, when each group has moved by `by` (in the world) and the second has slid by
    /// `slid` against the first.
    pub fn drawn(&self, i: &Instance, by: &[Mat4], slid: f32, long: &[[f32; 2]]) -> Vec<Instance> {
        let put = |p: &Piece, m: Mat4| Instance { m, color: if p.color == 16 { i.color } else { p.color }, name: p.name.clone(), ..i.clone() };
        let mut out: Vec<Instance> = self.groups.iter().zip(by).flat_map(|(g, by)| g.iter().map(|p| put(p, *by * i.m * p.m))).collect();
        for (p, [top, end]) in self.coils.iter().zip(long) {
            // Its far end goes along with what slides.
            let k = ((end - top + slid) / (end - top)).max(0.05);
            let squeeze = Mat4::from_translation(Vec3::Y * *top) * Mat4::from_scale(Vec3::new(1.0, k, 1.0)) * Mat4::from_translation(Vec3::Y * -*top);
            out.push(put(p, by[0] * i.m * self.base * squeeze * self.base.inverse() * p.m));
        }
        out
    }

    /// Where each coil begins and ends along that y.
    pub fn coil_ends(&self, lib: &mut Library) -> Vec<[f32; 2]> {
        self.coils
            .iter()
            .map(|p| {
                let b = lib.part(&p.name).body().transformed(&(self.base.inverse() * p.m));
                [b.min.y, b.max.y]
            })
            .collect()
    }
}
