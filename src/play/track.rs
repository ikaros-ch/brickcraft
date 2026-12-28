//! The timed track: a kart track of LEGO plates and tiles, with a pit, and the clock for its laps. Its roads make
//! several layouts; those that the chosen one leaves out are closed with tyres. There is one track at most on the floor;
//! `floor.rs` keeps it in the model like everything else there, with the best times. What stands on it is in `circuit.rs`.

use super::floor::Item;
use super::sound::Ring;
use crate::i18n::t;
use crate::look;
use crate::motion::things::{Kerbs, Turf};
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Stroke, Vec2};
use glam::{DQuat, DVec2, DVec3, Vec3Swizzles};
use std::sync::{Arc, OnceLock};

/// The layouts, with what each does.
pub const LAYOUTS: [(&str, &str); 5] = [
    ("Full", "All the way round, through the bends."),
    ("Fast", "Straight down the escape road instead of the two bends beside it."),
    ("Outer", "Round the outside only."),
    ("Inner", "The long straight and the bends inside. The shortest."),
    ("Short", "Without the long straight and the bends inside."),
];

/// The roads as seen on a map (to the right, down), each through these points.
type Road = &'static [[f64; 2]];
const FIRST: Road = &[[351.1, 1157.1], [309.0, 1150.7], [242.5, 1142.0]];
const WEST: Road = &[[216.8, 1132.0], [207.8, 1108.4], [212.3, 1072.6], [221.3, 1017.5], [228.9, 992.3], [246.4, 975.6]];
const NORTH: Road = &[[272.6, 972.7], [304.4, 976.4], [336.5, 979.3], [360.9, 968.2], [373.8, 941.4], [390.5, 898.5], [422.8, 888.4], [473.2, 899.0]];
const TOP: Road = &[[560.9, 917.0], [600.1, 932.9]];
const BENDS: Road = &[[614.2, 951.1], [621.8, 968.3], [625.6, 991.9], [624.2, 1020.0], [613.4, 1069.6], [617.1, 1088.1], [633.6, 1102.7], [674.9, 1106.9], [699.5, 1116.7]];
const ESCAPE: Road = &[[615.7, 952.7], [632.7, 983.2], [645.2, 1008.1], [658.7, 1034.8], [674.6, 1066.1], [690.5, 1097.4], [702.4, 1120.7]];
const FAR: Road = &[[712.0, 1140.5], [715.2, 1164.9], [689.7, 1184.3], [650.3, 1179.2]];
const MIDDLE: Road = &[[603.9, 1155.4], [585.1, 1123.9], [574.2, 1080.7], [571.5, 1055.3], [578.7, 1016.9], [576.0, 993.3], [548.5, 968.1], [492.0, 946.9], [450.1, 942.7], [423.4, 962.6], [415.5, 979.6], [401.7, 1013.2], [387.9, 1026.2], [349.8, 1035.2], [290.4, 1033.6]];
const HOOK: Road = &[[271.1, 1040.3], [261.8, 1063.1], [269.5, 1087.7], [292.3, 1096.7]];
const INSIDE: Road = &[[335.5, 1102.0], [417.9, 1109.4], [442.0, 1095.9], [447.0, 1073.6], [444.1, 1042.3], [459.2, 1013.2], [488.9, 1003.4], [503.7, 1003.6], [518.0, 1010.2], [527.3, 1031.2], [531.0, 1087.1], [535.0, 1143.2], [525.5, 1164.4], [504.3, 1172.1]];
const HOME: Road = &[[464.0, 1170.3], [408.9, 1164.0]];
/// The link at the far end, and the turns over the two short roads by the pit.
const LINK: Road = &[[629.1, 1171.6], [605.2, 1166.5], [578.7, 1166.3], [552.2, 1168.4], [528.4, 1171.3], [504.3, 1172.1]];
const LOW_TURN: Road = &[[221.0, 1132.2], [213.3, 1115.8], [221.0, 1099.4], [243.5, 1092.5], [292.3, 1096.7]];
const HIGH_TURN: Road = &[[263.4, 1031.0], [240.9, 1025.2], [227.3, 1011.4], [228.1, 993.4], [246.4, 975.6]];
const HIGH_ROAD: Road = &[[290.4, 1033.6], [263.4, 1031.0], [230.8, 1026.0], [221.0, 1024.7]];
const LOW_ROAD: Road = &[[292.3, 1096.7], [260.8, 1092.5], [234.3, 1089.6], [209.9, 1089.6]];
const PIT: Road = &[[309.0, 1150.7], [268.7, 1148.9], [234.3, 1148.9], [207.8, 1152.4], [181.3, 1152.4], [165.4, 1147.6], [158.8, 1131.7], [161.4, 1102.6], [168.0, 1060.2], [174.6, 1017.8], [179.9, 988.6], [186.5, 970.1], [199.8, 959.5], [218.3, 958.7], [236.9, 963.5], [258.1, 970.1], [272.6, 972.7]];
const GATEWAY: Road = &[[97.5, 955.6], [141.5, 955.5], [181.2, 956.8], [207.7, 958.7]];
/// A small track for children beside the pit.
const SMALL: Road = &[[132.0, 1010.0], [145.0, 1006.0], [152.0, 1018.0], [144.0, 1035.0], [149.0, 1055.0], [150.0, 1078.0], [139.0, 1088.0], [129.0, 1078.0], [131.0, 1055.0], [135.0, 1035.0], [128.0, 1022.0]];

/// Where a lap of each layout starts: beside the garages of the pit. The two that don't pass there start where the pit
/// lane leaves the road, and where it comes back.
const START: [[f64; 2]; 5] = [[219.3, 1030.0], [219.3, 1030.0], [219.3, 1030.0], [285.0, 1147.5], [325.0, 978.6]];

/// How long one of these is (LDU) for the middle size, a tenth of a real track, and how much the sizes differ.
const UNIT: f64 = 110.0;
const SCALE: [f64; 3] = [0.4, 1.0, 1.5];
/// In the same measure: half the width of the track, how wide the kerbs are, how far apart the points of the line are,
/// how far behind the line a car begins, how far beside the track a gate still counts, and how far apart gates are.
pub const HALF: f64 = 8.8;
pub const KERB: f64 = 3.0;
const EVERY: f64 = 3.0;
const BACK: f64 = 9.0;
const BESIDE: f64 = 7.0;
const GATES: f64 = 82.0;
/// How far the plates reach beyond the roads.
const PLATE: f64 = 30.0;

pub fn unit(size: usize) -> f64 {
    UNIT * SCALE[size.min(2)]
}

/// The way to the right of a way.
pub fn right(way: DVec2) -> DVec2 {
    DVec2::new(way.y, -way.x)
}

/// A smooth line through these points, with one every `EVERY`.
fn smooth(p: &[DVec2], closed: bool) -> Vec<DVec2> {
    smoothed(p, closed, EVERY)
}

/// The same with a point every `step`.
pub fn smoothed(p: &[DVec2], closed: bool, step: f64) -> Vec<DVec2> {
    let n = p.len() as i64;
    let at = |i: i64| p[if closed { i.rem_euclid(n) } else { i.clamp(0, n - 1) } as usize];
    let mut fine: Vec<DVec2> = Vec::new();
    for k in 0..if closed { n } else { n - 1 } {
        let [a, b, c, d] = [-1, 0, 1, 2].map(|i| at(k + i));
        fine.extend((0..16).map(|s| s as f64 / 16.0).map(|s| (b * 2.0 + (c - a) * s + (a * 2.0 - b * 5.0 + c * 4.0 - d) * s * s + (b * 3.0 - a - c * 3.0 + d) * s * s * s) * 0.5));
    }
    fine.push(at(if closed { 0 } else { n - 1 }));
    let long: f64 = fine.windows(2).map(|w| w[0].distance(w[1])).sum();
    let count = (long / step).round().max(2.0) as usize;
    let (mut out, mut k, mut gone) = (Vec::new(), 0, 0.0);
    for i in 0..if closed { count } else { count + 1 } {
        let want = long * i as f64 / count as f64;
        while k + 2 < fine.len() && gone + fine[k].distance(fine[k + 1]) < want {
            gone += fine[k].distance(fine[k + 1]);
            k += 1;
        }
        let part = fine[k].distance(fine[k + 1]).max(1e-9);
        out.push(fine[k].lerp(fine[k + 1], ((want - gone) / part).clamp(0.0, 1.0)));
    }
    out
}

/// A line with the way it goes at each point and how it bends there (1 by the radius; more than 0: to the right).
pub struct Lane {
    pub at: Vec<DVec2>,
    pub way: Vec<DVec2>,
    bend: Vec<f64>,
    closed: bool,
    /// Half as wide as it is.
    pub half: f64,
    pub is: Is,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Is {
    /// Part of a layout, closed when it isn't of this one.
    Track,
    Open,
    /// The children's.
    Small,
}

impl Lane {
    fn new(at: Vec<DVec2>, closed: bool, half: f64, is: Is) -> Lane {
        let n = at.len();
        let near = |i: usize, by: i64| if closed { (i as i64 + by).rem_euclid(n as i64) as usize } else { (i as i64 + by).clamp(0, n as i64 - 1) as usize };
        let way: Vec<DVec2> = (0..n).map(|i| (at[near(i, 1)] - at[near(i, -1)]).normalize_or(DVec2::Y)).collect();
        let sharp = |i: usize| (way[near(i, 1)] - way[near(i, -1)]).dot(right(way[i])) / (2.0 * EVERY);
        let bend = (0..n).map(|i| (-3..=3).map(|k| sharp(near(i, k))).sum::<f64>() / 7.0).collect();
        Lane { at, way, bend, closed, half, is }
    }

    /// So far to the right of the line at a point.
    pub fn beside(&self, i: usize, far: f64) -> DVec2 {
        self.at[i % self.at.len()] + right(self.way[i % self.at.len()]) * far
    }

    pub fn near(&self, p: DVec2) -> (usize, f64) {
        self.at.iter().map(|q| q.distance_squared(p)).enumerate().min_by(|a, b| a.1.total_cmp(&b.1)).map_or((0, f64::MAX), |x| (x.0, x.1.sqrt()))
    }

    /// Its pieces from one point to the next.
    pub fn steps(&self) -> usize {
        if self.closed { self.at.len() } else { self.at.len() - 1 }
    }
}

/// What lies on a stud of the floor.
pub mod on {
    pub const NOTHING: u8 = 0;
    pub const GRASS: u8 = 1;
    pub const ASPHALT: u8 = 2;
    pub const WHITE: u8 = 3;
    pub const RED: u8 = 4;
    pub const BLACK: u8 = 5;
    pub const GREEN: u8 = 6;
    pub const PIT: u8 = 7;
}

/// Everything for one layout, in the measure of the lines above, with the car's place at 0, looking along -z.
pub struct Plan {
    /// The way of the start on the map (to the right, up), and where 0 is there.
    first: DVec2,
    zero: DVec2,
    pub main: Lane,
    /// All other roads; some of them lie on the main one in places.
    pub others: Vec<Lane>,
    gates: Vec<usize>,
    pub walls: Vec<Wall>,
    kerbs: Vec<Kerb>,
    /// What is painted: its corners, with what, and only over this (0: over everything).
    areas: Vec<(Vec<DVec2>, u8, u8)>,
}

/// A kerb: its middle, and on which side of the lap it is (1: to the right).
struct Kerb {
    line: Vec<DVec2>,
    side: f64,
}

/// A sloping piece of a kerb: two corners at its low end and two at its high end, the one nearer to the road first, and
/// how high each is (LDU).
pub struct Slope {
    pub low: [DVec2; 2],
    pub high: [DVec2; 2],
    pub rise: [[f64; 2]; 2],
    pub red: bool,
}

impl Slope {
    /// The place so far from its low end and from the road (0 to 1), and how high it is there.
    fn at(&self, t: f64, u: f64) -> (DVec2, f64) {
        let mix = |x: f64, y: f64, t: f64| x + (y - x) * t;
        let place = self.low[0].lerp(self.low[1], u).lerp(self.high[0].lerp(self.high[1], u), t);
        (place, mix(mix(self.rise[0][0], self.rise[0][1], u), mix(self.rise[1][0], self.rise[1][1], u), t))
    }
}

/// How long one colour of a kerb is, and how high it gets on each size (LDU).
const STRIPE: f64 = 1.7;
const HIGH: [f64; 3] = [6.0, 10.0, 13.0];

/// A row of tyres, or of tyres with red and white blocks between them: points along it, `STEP` apart.
pub struct Wall {
    pub line: Vec<DVec2>,
    pub tyres: bool,
}

pub const STEP: f64 = 1.0;

impl Wall {
    /// The place so far along it.
    pub fn at(&self, far: f64) -> DVec2 {
        let k = (far / STEP).clamp(0.0, self.line.len() as f64 - 1.0);
        let i = (k as usize).min(self.line.len() - 2);
        self.line[i].lerp(self.line[i + 1], k - i as f64)
    }
}

/// Rows that stand there whatever the layout, but not across it.
const ROWS: [Road; 13] = [
    &[[206.7, 1001.3], [203.8, 1015.4], [196.4, 1044.8], [192.4, 1072.6], [189.0, 1089.1], [187.1, 1118.5], [186.6, 1143.1]],
    &[[210.4, 947.3], [228.4, 951.5], [254.6, 954.4], [287.2, 958.1], [313.7, 962.1], [344.2, 964.5], [350.8, 960.8], [358.2, 940.9], [366.7, 914.4], [372.5, 895.8], [380.4, 876.0]],
    &[[425.0, 869.3], [448.8, 879.4], [467.3, 883.9], [487.2, 888.4]],
    &[[611.8, 918.3], [626.1, 936.0], [635.4, 954.6], [644.6, 968.6], [660.8, 986.1], [676.2, 1010.5], [688.9, 1035.9], [695.8, 1052.3], [705.1, 1070.9], [713.3, 1086.0], [719.7, 1099.7], [728.1, 1123.6], [734.5, 1150.1], [737.7, 1179.2]],
    &[[552.2, 1036.2], [551.4, 1049.5], [553.5, 1075.9], [554.9, 1113.0], [557.3, 1132.4], [559.9, 1148.5], [562.0, 1176.6]],
    &[[198.8, 1165.4], [254.7, 1166.9]],
    &[[399.9, 1183.6], [495.3, 1195.7]],
    &[[232.1, 1024.4], [230.8, 1049.6], [231.6, 1077.4], [226.6, 1085.6], [227.6, 1115.0], [232.2, 1120.3], [273.2, 1125.1], [315.9, 1129.8]],
    &[[390.5, 950.1], [385.2, 964.7], [381.3, 979.3]],
    &[[421.0, 1008.4], [414.4, 1025.7], [406.5, 1038.9]],
    &[[586.6, 971.3], [590.6, 988.5], [596.4, 1009.7], [594.6, 1033.5]],
    &[[633.0, 1148.0], [645.0, 1147.5], [663.5, 1150.9], [682.1, 1153.3]],
    &[[366.8, 1141.2], [384.0, 1144.9]],
];
/// The corners of a striped place beside the road.
const CORNER: [[f64; 2]; 3] = [[226.8, 1055.4], [226.8, 1036.8], [244.3, 1037.9]];
/// Where the kerbs of the full lap begin and end, each beside the edge that it is on.
const KERBS: [[[f64; 2]; 2]; 27] = [
    [[238.2, 1131.2], [219.7, 1114.5]],
    [[196.4, 1103.1], [211.2, 1013.0]],
    [[235.6, 996.6], [260.7, 982.5]],
    [[329.6, 988.6], [368.0, 976.7]],
    [[391.8, 914.4], [411.7, 897.9]],
    [[417.0, 877.3], [485.9, 891.8]],
    [[590.6, 936.0], [615.8, 969.9]],
    [[623.2, 1078.6], [634.3, 1093.9]],
    [[631.7, 1113.0], [676.7, 1117.0]],
    [[701.9, 1128.9], [698.0, 1172.6]],
    [[711.2, 1191.1], [658.2, 1191.2]],
    [[615.8, 1158.1], [597.3, 1139.5]],
    [[581.3, 1068.0], [585.3, 1030.9]],
    [[570.7, 1007.1], [560.1, 983.2]],
    [[528.3, 946.1], [491.2, 936.9]],
    [[435.6, 959.4], [423.7, 983.3]],
    [[394.5, 1015.1], [373.3, 1023.5]],
    [[321.7, 1024.4], [283.3, 1022.5]],
    [[252.3, 1061.5], [252.3, 1081.3]],
    [[271.3, 1068.1], [300.5, 1088.0]],
    [[272.7, 1105.2], [405.2, 1119.7]],
    [[425.0, 1099.8], [438.3, 1086.6]],
    [[458.1, 1090.6], [455.5, 1046.8]],
    [[462.1, 1020.3], [519.1, 1028.3]],
    [[532.3, 1008.4], [543.7, 1118.3]],
    [[523.1, 1147.5], [509.8, 1162.1]],
    [[480.7, 1182.0], [406.5, 1176.7]],
];
/// Where trees stand: along the south and the east, by the entrance and in the north.
pub const TREES: [Road; 4] = [
    &[[212.0, 1172.0], [290.0, 1178.0], [385.0, 1192.0], [470.0, 1203.0], [560.0, 1202.0], [650.0, 1206.0], [735.0, 1203.0]],
    &[[753.0, 1190.0], [748.0, 1150.0], [733.0, 1100.0], [702.0, 1035.0], [670.0, 975.0], [638.0, 932.0]],
    &[[235.0, 942.0], [300.0, 947.0], [345.0, 952.0]],
    &[[500.0, 882.0], [560.0, 901.0], [605.0, 914.0]],
];
pub const LAMPS: [[f64; 2]; 3] = [[293.9, 1066.0], [471.4, 1046.8], [641.8, 1073.8]];

pub fn plan(layout: usize) -> &'static Plan {
    static PLANS: [OnceLock<Plan>; 5] = [const { OnceLock::new() }; 5];
    let n = layout.min(4);
    PLANS[n].get_or_init(|| Plan::new(n))
}

impl Plan {
    fn new(layout: usize) -> Plan {
        // (a map has its south at the bottom: that is -z here)
        let map = |p: &[f64; 2]| DVec2::new(p[0], -p[1]);
        let join = |roads: &[Road]| roads.concat().iter().map(map).collect::<Vec<_>>();
        let line = match layout {
            0 => join(&[FIRST, WEST, NORTH, TOP, BENDS, FAR, MIDDLE, HOOK, INSIDE, HOME]),
            1 => join(&[FIRST, WEST, NORTH, TOP, ESCAPE, FAR, MIDDLE, HOOK, INSIDE, HOME]),
            2 => join(&[FIRST, WEST, NORTH, TOP, BENDS, FAR, LINK, HOME]),
            3 => join(&[FIRST, LOW_TURN, INSIDE, HOME]),
            _ => join(&[&[[512.0, 907.4]], TOP, BENDS, FAR, MIDDLE, HIGH_TURN, NORTH]),
        };
        let mut line = smooth(&line, true);
        let begin = DVec2::new(START[layout][0], -START[layout][1]);
        let nearest = (0..line.len()).min_by(|a, b| line[*a].distance(begin).total_cmp(&line[*b].distance(begin)));
        line.rotate_left(nearest.unwrap_or(0));
        let start = Lane::new(line.clone(), true, HALF, Is::Track);
        // The car stands in the first place, left of the middle.
        let first = start.way[0];
        let zero = start.at[0] - first * BACK - right(first) * SIDE;
        let turned = |p: DVec2| DVec2::new(-(p - zero).dot(right(first)), -(p - zero).dot(first));
        let lane = |roads: &[Road], closed: bool, half: f64, is: Is| Lane::new(smooth(&join(roads), closed).into_iter().map(turned).collect(), closed, half, is);
        let main = Lane::new(line.into_iter().map(turned).collect(), true, HALF, Is::Track);
        let others = vec![
            lane(&[FIRST, WEST, NORTH, TOP, BENDS, FAR, MIDDLE, HOOK, INSIDE, HOME], true, HALF, Is::Track),
            lane(&[&TOP[1..], ESCAPE, &FAR[..1]], false, HALF, Is::Track),
            lane(&[&FAR[3..], LINK, &HOME[..1]], false, HALF, Is::Track),
            lane(&[&FIRST[2..], LOW_TURN], false, HALF * 0.9, Is::Track),
            lane(&[&MIDDLE[14..], HIGH_TURN], false, HALF * 0.9, Is::Track),
            lane(&[HIGH_ROAD], false, HALF * 0.9, Is::Track),
            lane(&[LOW_ROAD], false, HALF * 0.9, Is::Track),
            lane(&[PIT], false, 6.5, Is::Open),
            lane(&[GATEWAY], false, 7.0, Is::Open),
            lane(&[SMALL], true, 3.4, Is::Small),
        ];
        let n = main.at.len();
        let count = (n as f64 * EVERY / GATES).round() as usize;
        let gates = (0..count).map(|k| k * n / count).collect();
        let mut plan = Plan { first, zero, main, others, gates, walls: vec![], kerbs: vec![], areas: vec![] };
        plan.kerbs = KERBS.iter().map(|k| plan.kerb(k.map(|p| plan.from_map(p)))).collect();
        plan.walls = plan.tyres();
        plan.areas = plan.marks();
        plan
    }

    /// Where something on the map is here, and which way a way of the map goes here.
    pub fn from_map(&self, p: [f64; 2]) -> DVec2 {
        let p = DVec2::new(p[0], -p[1]) - self.zero;
        DVec2::new(-p.dot(right(self.first)), -p.dot(self.first))
    }

    pub fn way_from_map(&self, w: [f64; 2]) -> DVec2 {
        let w = DVec2::new(w[0], -w[1]);
        DVec2::new(-w.dot(right(self.first)), -w.dot(self.first))
    }

    /// How far a point is beyond the edge of any road.
    pub fn off(&self, p: DVec2) -> f64 {
        self.others.iter().chain([&self.main]).map(|l| l.near(p).1 - l.half).fold(f64::MAX, f64::min)
    }

    /// The middle of a kerb beside the full lap, from near one place to near another.
    fn kerb(&self, [a, b]: [DVec2; 2]) -> Kerb {
        let l = &self.others[0];
        let n = l.at.len();
        let (i, j) = (l.near(a).0, l.near(b).0);
        let side = (a - l.at[i]).dot(right(l.way[i])).signum();
        Kerb { line: (0..=(j + n - i) % n).map(|k| l.beside(i + k, side * (HALF + KERB / 2.0))).collect(), side }
    }

    /// The pieces that the kerbs are laid with, some at a time that are near each other: each colour rises the way it is
    /// driven and then drops, and begins level with the road.
    pub fn slopes(&self, size: usize) -> Vec<Vec<Slope>> {
        let across = (KERB * unit(size) / 80.0).round().max(3.0) as usize;
        let mut out = Vec::new();
        for k in &self.kerbs {
            let n = k.line.len();
            let way = |i: usize| (k.line[(i + 1).min(n - 1)] - k.line[i.saturating_sub(1)]).normalize_or(DVec2::Y);
            let mut gone = vec![0.0];
            k.line.windows(2).for_each(|w| gone.push(gone.last().unwrap() + w[0].distance(w[1])));
            // So far along it, and so far from the road (0 to 1).
            let at = |s: f64, u: f64| {
                let i = gone.partition_point(|g| *g <= s).clamp(1, n - 1);
                let t = (s - gone[i - 1]) / (gone[i] - gone[i - 1]).max(1e-9);
                k.line[i - 1].lerp(k.line[i], t) + right(way(i - 1).lerp(way(i), t).normalize_or(DVec2::Y)) * (k.side * (u - 0.5) * KERB)
            };
            let count = (gone[n - 1] / STRIPE) as usize;
            for some in (0..count).collect::<Vec<_>>().chunks(12) {
                let mut own = Vec::new();
                for &j in some {
                    let ends = [j as f64 * STRIPE, (j + 1) as f64 * STRIPE];
                    for c in 0..across {
                        let u = [c as f64 / across as f64, (c + 1) as f64 / across as f64];
                        let [low, high] = ends.map(|s| u.map(|u| at(s, u)));
                        let free = low.iter().chain(&high).all(|p| self.off(*p) > -0.35) && self.off((low[0] + high[1]) / 2.0) > 0.0;
                        if free {
                            let rise = [0.12, 1.0].map(|t| [if c == 0 { 0.4 } else { HIGH[size.min(2)] * t }, HIGH[size.min(2)] * t]);
                            own.push(Slope { low, high, rise, red: j % 2 == 0 });
                        }
                    }
                }
                if !own.is_empty() {
                    out.push(own);
                }
            }
        }
        out
    }

    /// How high they are, for the wheels.
    fn felt(&self, size: usize) -> Kerbs {
        let u = unit(size) / 20.0;
        let (low, high) = self.extent();
        let low = (low * u).floor() - 1.0;
        let [wide, rows] = (high * u - low).ceil().to_array().map(|x| x as usize + 2);
        let mut cells = vec![0u16; wide * rows];
        for s in self.slopes(size).iter().flatten() {
            let n = |a: DVec2, b: DVec2| (a.distance(b) * u * 2.0).ceil().max(1.0) as usize;
            let (long, across) = (n(s.low[1], s.high[1]), n(s.low[0], s.low[1]));
            for i in 0..=long {
                for j in 0..=across {
                    let (p, h) = s.at(i as f64 / long as f64, j as f64 / across as f64);
                    let q = p * u - low;
                    let c = &mut cells[q.y as usize * wide + q.x as usize];
                    *c = (*c).max((h * 16.0) as u16);
                }
            }
        }
        Kerbs { low, wide, high: Arc::new(cells) }
    }

    fn tyres(&self) -> Vec<Wall> {
        let free = |p: &DVec2| self.main.near(*p).1 > HALF + KERB + 1.2;
        let mut out: Vec<Wall> = Vec::new();
        let add = |out: &mut Vec<Wall>, line: Vec<DVec2>, tyres: bool| {
            for run in line.chunk_by(|a, b| free(a) == free(b)).filter(|r| free(&r[0]) && r.len() > 4) {
                out.push(Wall { line: run.to_vec(), tyres });
            }
        };
        for row in ROWS {
            let p: Vec<DVec2> = row.iter().map(|p| self.from_map(*p)).collect();
            add(&mut out, spaced(&p, STEP), false);
        }
        // A ring round the foot of each mast.
        for l in LAMPS {
            let mid = self.from_map(l);
            out.push(Wall { line: (0..=18).map(|k| mid + DVec2::from_angle(k as f64 / 18.0 * std::f64::consts::TAU) * 3.0).collect(), tyres: true });
        }
        // Every road that this layout leaves out is closed where it leaves it.
        for l in self.others.iter().filter(|l| l.is == Is::Track) {
            let shut: Vec<bool> = l.at.iter().map(|p| self.main.near(*p).1 > HALF + l.half + 1.5).collect();
            let n = shut.len();
            for i in 0..n {
                let (before, after) = (if l.closed { shut[(i + n - 1) % n] } else { i > 0 && shut[i - 1] }, if l.closed { shut[(i + 1) % n] } else { i + 1 < n && shut[i + 1] });
                if !shut[i] || before == after || !before && i == 0 && !l.closed {
                    continue;
                }
                if out.iter().flat_map(|w| &w.line).any(|p| p.distance(l.at[i]) < 9.0) {
                    continue;
                }
                let ends = [l.beside(i, -l.half - 0.5), l.beside(i, l.half + 0.5)];
                add(&mut out, spaced(&ends, STEP), true);
            }
        }
        out
    }

    /// Everything that is painted on the roads and beside them.
    fn marks(&self) -> Vec<(Vec<DVec2>, u8, u8)> {
        let mut out: Vec<(Vec<DVec2>, u8, u8)> = Vec::new();
        let area = |a: [f64; 2], b: [f64; 2]| [[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]].map(|p| self.from_map(p)).to_vec();
        out.push((area([94.0, 936.0], [187.0, 1150.0]), on::PIT, on::GRASS));
        out.push((area([110.0, 985.0], [157.0, 1120.0]), on::GREEN, on::PIT));
        // Places for karts along the pit, whose lane doesn't run straight down.
        let lane = |y: f64| PIT.windows(2).filter(|w| w[0][1] > w[1][1]).find(|w| (w[1][1]..=w[0][1]).contains(&y) && w[0][0] < 175.0).map(|w| w[0][0] + (w[1][0] - w[0][0]) * (w[0][1] - y) / (w[0][1] - w[1][1]));
        for y in (0..=14).map(|k| 1000.0 + 8.0 * k as f64) {
            if let Some(x) = lane(y) {
                out.push((area([x + 7.4, y - 0.25], [x + 17.0, y + 0.25]), on::WHITE, on::PIT));
            }
        }
        // A striped corner where the road to the bends inside leaves.
        let corner = CORNER.map(|p| self.from_map(p));
        for k in 0..7 {
            let part = |x: f64| [corner[0].lerp(corner[1], x), corner[0].lerp(corner[2], x)];
            let ([a, b], [c, d]) = (part(k as f64 / 7.0), part((k + 1) as f64 / 7.0));
            out.push((vec![a, c, d, b], if k % 2 == 0 { on::RED } else { on::WHITE }, on::GRASS));
        }
        let mark = |out: &mut Vec<(Vec<DVec2>, u8, u8)>, i: usize, [ahead, side]: [f64; 2], [long, wide]: [f64; 2], c: u8| {
            let (at, way) = (self.main.at[i], self.main.way[i]);
            let p = |a: f64, r: f64| at + way * (ahead + a) + right(way) * (side + r);
            out.push((vec![p(-long, -wide), p(-long, wide), p(long, wide), p(long, -wide)], c, 0));
        };
        let n = self.main.at.len();
        // The start: a chequered line, and places to stand behind it, between lines along the track.
        for row in 0..3 {
            for k in 0..14 {
                let w = (HALF - 0.85) / 14.0;
                mark(&mut out, 0, [0.7 + 1.4 * row as f64, (2.0 * k as f64 - 13.0) * w], [0.7, w], if (row + k) % 2 == 0 { on::WHITE } else { on::BLACK });
            }
        }
        for k in 0..8 {
            let (ahead, side) = (SIDE_LINE - 7.0 * k as f64, if k % 2 == 0 { -SIDE } else { SIDE });
            mark(&mut out, 0, [ahead, side], [0.2, 2.2], on::WHITE);
        }
        // Those lines go on far behind, as long as it is straight; the one in the middle is broken.
        for (k, i) in (0..ROW).map(|k| (k, n - k - 2)).take_while(|(_, i)| self.main.way[*i].dot(self.main.way[0]) > 0.985) {
            [-SIDE - 2.2, -SIDE + 2.2, SIDE - 2.2, SIDE + 2.2].iter().for_each(|x| mark(&mut out, i, [0.0, *x], [EVERY / 2.0 + 0.1, 0.2], on::WHITE));
            if k % 2 == 0 {
                mark(&mut out, i, [0.0, 0.0], [EVERY / 2.0, 0.2], on::WHITE);
            }
        }
        out
    }

    /// The square of plates that everything fits on, in units.
    pub fn extent(&self) -> (DVec2, DVec2) {
        let all = self.others.iter().chain([&self.main]).flat_map(|l| &l.at);
        let (low, high) = all.fold((DVec2::MAX, DVec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        (low - PLATE - 8.0, high + PLATE + 8.0)
    }

    /// Whether it is in the pit, or so far beside it.
    fn in_pit(&self, p: DVec2, beside: f64) -> bool {
        let q = self.on_map(p);
        (94.0 - beside..187.0).contains(&q.x) && (936.0 - beside..1150.0 + beside).contains(&q.y)
    }

    /// Where a place of its own is on the map.
    fn on_map(&self, p: DVec2) -> DVec2 {
        let v = self.zero + self.first * -p.y + right(self.first) * -p.x;
        DVec2::new(v.x, -v.y)
    }

    /// Which of the big plates (`side` units, from `low`) are there: all near a road, and those between them.
    fn plates(&self, low: DVec2, side: f64, wide: usize, high: usize) -> Vec<bool> {
        let trees: Vec<DVec2> = TREES.iter().flat_map(|l| spaced(&l.iter().map(|p| self.from_map(*p)).collect::<Vec<_>>(), 4.0)).collect();
        let near = |p: DVec2| self.in_pit(p, 6.0 + side / 2.0) || self.off(p) < PLATE - HALF || trees.iter().any(|q| q.distance(p) < 4.0 + side * 0.75);
        let mut there: Vec<bool> = (0..wide * high).map(|k| near(low + (DVec2::new((k % wide) as f64, (k / wide) as f64) + 0.5) * side)).collect();
        let mut out = vec![false; wide * high];
        let mut next: Vec<usize> = (0..wide * high).filter(|k| k % wide == 0 || k % wide == wide - 1 || k / wide == 0 || k / wide == high - 1).collect();
        while let Some(k) = next.pop() {
            if there[k] || std::mem::replace(&mut out[k], true) {
                continue;
            }
            let (x, y) = (k % wide, k / wide);
            next.extend([(x > 0).then(|| k - 1), (x + 1 < wide).then(|| k + 1), (y > 0).then(|| k - wide), (y + 1 < high).then(|| k + wide)].into_iter().flatten());
        }
        there.iter_mut().zip(&out).for_each(|(t, o)| *t = !*o);
        there
    }

    /// What lies in each cell of these rows, and how worn it is (0 to 255).
    fn rows(&self, g: &Grid, rows: std::ops::Range<usize>) -> (Vec<u8>, Vec<u8>) {
        /// As far as this from a road it matters where it is.
        const REACH: f64 = 18.0;
        let (wide, count) = (g.wide, rows.len());
        // How far each cell is from the main line (to its right) and where along it, and how far beyond the edge of others.
        let mut to = vec![(f32::MAX, 0f32); wide * count];
        let mut over = vec![(f32::MAX, false); wide * count];
        let first = g.low + DVec2::new(0.5, 0.5 + rows.start as f64) * g.cell;
        for (l, lane) in std::iter::once(&self.main).chain(&self.others).enumerate() {
            for i in 0..lane.steps() {
                let (a, b) = (lane.at[i], lane.at[(i + 1) % lane.at.len()]);
                let (low, high) = ((a.min(b) - REACH - first) / g.cell, (a.max(b) + REACH - first) / g.cell);
                if high.y < 0.0 || high.x < 0.0 || low.y >= count as f64 {
                    continue;
                }
                let (along, long) = ((b - a).normalize_or(DVec2::X), a.distance(b).max(1e-9));
                let out = right(along);
                for y in low.y.max(0.0) as usize..=(high.y as usize).min(count - 1) {
                    for x in low.x.max(0.0) as usize..=(high.x as usize).min(wide - 1) {
                        let p = first + DVec2::new(x as f64, y as f64) * g.cell - a;
                        let part = p.dot(along).clamp(0.0, long);
                        let far = (p - along * part).length();
                        let k = y * wide + x;
                        if l == 0 {
                            if far < to[k].0.abs() as f64 {
                                to[k] = ((far * if p.dot(out) < 0.0 { -1.0 } else { 1.0 }) as f32, (i as f64 + part / long) as f32);
                            }
                        } else if ((far - lane.half) as f32) < over[k].0 {
                            over[k] = ((far - lane.half) as f32, lane.is == Is::Small);
                        }
                    }
                }
            }
        }
        let n = self.main.at.len();
        let bend = |i: usize| self.main.bend[i % n];
        // The way most drive, from the outside of a bend to its inside.
        let best: Vec<f32> = (0..n).map(|i| (0..13).map(|k| bend(i + n + k - 6)).sum::<f64>() / 13.0).map(|b| (b * 190.0).clamp(-5.5, 5.5) as f32).collect();
        let line = |far: f32, half: f32| (half - 0.8..half - 0.4).contains(&far);
        let (mut what, mut worn) = (vec![on::NOTHING; wide * count], vec![0u8; wide * count]);
        for y in 0..count {
            for x in 0..wide {
                let k = y * wide + x;
                let ((side, along), (beyond, small)) = (to[k], over[k]);
                let far = side.abs();
                let i = along as usize % n;
                what[k] = if far <= HALF as f32 {
                    let off = (side - best[i]).abs() / 4.2;
                    worn[k] = ((1.0 - off).max(0.0) * 255.0) as u8;
                    if line(far, HALF as f32) { on::WHITE } else { on::ASPHALT }
                } else if beyond <= 0.0 && small {
                    on::BLACK
                } else if beyond <= 0.0 {
                    if line(beyond, 0.0) { on::WHITE } else { on::ASPHALT }
                } else {
                    let p = g.low + DVec2::new(x as f64 + 0.5, (rows.start + y) as f64 + 0.5) * g.cell;
                    // (how trodden the grass is beside the track)
                    worn[k] = ((1.0 - (far.min(beyond + HALF as f32) - HALF as f32) / 8.0).clamp(0.0, 1.0) * 255.0) as u8;
                    let q = ((p - g.low) / g.plate).floor();
                    if g.plates[q.y as usize * g.across + q.x as usize] { on::GRASS } else { on::NOTHING }
                };
            }
        }
        // Kerbs, where no road is.
        for kerb in &self.kerbs {
            let mut gone = 0.0;
            let all = kerb.line.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>();
            let whole = 0.2..(all / STRIPE).floor() * STRIPE - 0.2;
            for w in kerb.line.windows(2) {
                let (long, along) = (w[0].distance(w[1]), (w[1] - w[0]).normalize_or(DVec2::X));
                let (low, high) = ((w[0].min(w[1]) - KERB - first) / g.cell, (w[0].max(w[1]) + KERB - first) / g.cell);
                if high.y >= 0.0 && high.x >= 0.0 && low.y < count as f64 {
                    for y in low.y.max(0.0) as usize..=(high.y as usize).min(count - 1) {
                        for x in low.x.max(0.0) as usize..=(high.x as usize).min(wide - 1) {
                            let p = first + DVec2::new(x as f64, y as f64) * g.cell - w[0];
                            let part = p.dot(along);
                            let k = y * wide + x;
                            if matches!(what[k], on::GRASS | on::NOTHING) && (-0.5..long + 0.5).contains(&part) && whole.contains(&(gone + part)) && p.dot(right(along)).abs() < KERB / 2.0 - 0.1 {
                                what[k] = if ((gone + part).max(0.0) / STRIPE) as usize % 2 == 0 { on::RED } else { on::WHITE };
                            }
                        }
                    }
                }
                gone += long;
            }
        }
        for (corners, c, only) in &self.areas {
            let (low, high) = corners.iter().fold((DVec2::MAX, DVec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
            let (low, high) = ((low - first) / g.cell, (high - first) / g.cell);
            if high.y < 0.0 || high.x < 0.0 || low.y >= count as f64 {
                continue;
            }
            // (all round it one way or the other)
            let m = corners.len();
            let turn = (0..m).map(|k| corners[k].perp_dot(corners[(k + 1) % m])).sum::<f64>().signum();
            for y in low.y.max(0.0) as usize..=(high.y.ceil() as usize).min(count - 1) {
                for x in low.x.max(0.0) as usize..=(high.x.ceil() as usize).min(wide - 1) {
                    let p = first + DVec2::new(x as f64, y as f64) * g.cell;
                    let k = y * wide + x;
                    if (*only == 0 || what[k] == *only) && (0..m).all(|j| (corners[(j + 1) % m] - corners[j]).perp_dot(p - corners[j]) * turn >= 0.0) {
                        what[k] = *c;
                    }
                }
            }
        }
        (what, worn)
    }

    /// All of it, worked out on as many processors as there are, so many rows at a time.
    pub fn raster<T: Send>(&self, g: &Grid, each: impl Fn(usize, usize, Vec<u8>, Vec<u8>) -> Vec<T> + Sync) -> Vec<T> {
        const ROWS: usize = 96;
        let next = std::sync::atomic::AtomicUsize::new(0);
        let parts = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()).min(16) {
                s.spawn(|| loop {
                    let from = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed) * ROWS;
                    if from >= g.high {
                        break;
                    }
                    let to = (from + ROWS).min(g.high);
                    let (what, worn) = self.rows(g, from..to);
                    let made = each(from, to, what, worn);
                    parts.lock().unwrap().push((from, made));
                });
            }
        });
        let mut parts = parts.into_inner().unwrap();
        parts.sort_by_key(|p| p.0);
        parts.into_iter().flat_map(|p| p.1).collect()
    }
}

/// How far beside the middle the places at the start are, and how far behind the line the first one ends.
const SIDE: f64 = 4.2;
const SIDE_LINE: f64 = -5.5;
/// How far the lines at the start go back, in points of the line.
const ROW: usize = 34;

/// Points along a line, evenly spaced.
pub fn spaced(p: &[DVec2], step: f64) -> Vec<DVec2> {
    let mut out = vec![p[0]];
    let mut left = step;
    for w in p.windows(2) {
        let long = w[0].distance(w[1]);
        let mut gone = 0.0;
        while long - gone >= left {
            gone += left;
            left = step;
            out.push(w[0].lerp(w[1], gone / long));
        }
        left -= long - gone;
    }
    out
}

/// The cells of a picture of the floor.
pub struct Grid {
    pub low: DVec2,
    /// How big a cell is (units), how many are in a row, and how many rows there are.
    pub cell: f64,
    pub wide: usize,
    pub high: usize,
    /// The big plates: their size, how many are in a row, and which are there.
    plate: f64,
    across: usize,
    plates: Vec<bool>,
}

impl Grid {
    /// Whether a place (units) is on one of the plates.
    pub fn there(&self, p: DVec2) -> bool {
        let q = ((p - self.low) / self.plate).floor();
        q.min_element() >= 0.0 && (q.x as usize) < self.across && self.plates.get(q.y as usize * self.across + q.x as usize) == Some(&true)
    }

    /// Cells of so many studs.
    pub fn new(plan: &Plan, size: usize, studs: f64) -> Grid {
        let (cell, plate) = (20.0 * studs / unit(size), 640.0 / unit(size));
        let (low, high) = plan.extent();
        let low = (low / plate).floor() * plate;
        let plates = ((high - low) / plate).ceil().as_usizevec2();
        let k = (32.0 / studs).round() as usize;
        Grid { low, cell, wide: plates.x * k, high: plates.y * k, plate, across: plates.x, plates: plan.plates(low, plate, plates.x, plates.y) }
    }
}

// ---------------------------------------------------------------- where it lies

/// The track as it lies on the floor, or the lap of a land.
pub struct Course {
    /// The map that it was drawn from. A land is a map itself.
    plan: Option<&'static Plan>,
    line: Vec<DVec2>,
    others: Vec<Vec<DVec2>>,
    /// The middle and the way of each; the first is the start.
    gates: Vec<(DVec2, DVec2)>,
    /// What one of the map is here, half as wide as the road, and how far beside that a gate still counts (LDU).
    unit: f64,
    half: f64,
    beside: f64,
    zero: DVec2,
    back: DQuat,
    /// Where a car begins, and which way it looks there.
    pub start: (DVec3, DVec3),
    pub turf: Arc<Turf>,
}

impl Course {
    pub fn new(i: &Item) -> Course {
        let (plan, unit, q) = (plan(i.layout), unit(i.size), DQuat::from_rotation_y(i.turn.to_radians()));
        let zero = DVec3::new(i.at[0], 0.0, i.at[1]);
        let way = |w: DVec2| (q * DVec3::new(w.x, 0.0, w.y)).xz();
        let put = |p: DVec2| way(p * unit) + zero.xz();
        // (four studs a cell do for the wheels)
        let g = Grid::new(plan, i.size, 4.0);
        let cells = plan.raster(&g, |_, _, what, _| what.into_iter().map(|w| if w > on::GRASS { 2 } else { w }).collect());
        Course {
            plan: Some(plan),
            half: HALF * unit,
            beside: BESIDE * unit,
            line: plan.main.at.iter().map(|p| put(*p)).collect(),
            others: plan.others.iter().map(|l| l.at.iter().map(|p| put(*p)).collect()).collect(),
            gates: plan.gates.iter().map(|g| (put(plan.main.at[*g]), way(plan.main.way[*g]))).collect(),
            unit,
            zero: zero.xz(),
            back: q.inverse(),
            start: (zero, q * DVec3::NEG_Z),
            turf: Arc::new(Turf { at: zero, turn: q.inverse(), cell: unit * g.cell, low: g.low / g.cell, wide: g.wide, cells: Arc::new(cells), kerbs: plan.felt(i.size), top: crate::motion::things::KERB_HIGH }),
        }
    }

    /// The road of a land that is driven in laps, if it has one.
    pub fn of_land(i: &Item, m: &super::land::Made, turf: &Arc<Turf>, start: (DVec3, DVec3)) -> Option<Course> {
        let w = m.ways.iter().find(|w| w.lap)?;
        let (q, zero) = (DQuat::from_rotation_y(i.turn.to_radians()), DVec2::new(i.at[0], i.at[1]));
        let put = |p: DVec2| (q * DVec3::new(p.x, 0.0, p.y) * 20.0).xz() + zero;
        let line: Vec<DVec2> = w.at.iter().map(|p| put(*p)).collect();
        let n = line.len();
        let long: f64 = (0..n).map(|k| line[k].distance(line[(k + 1) % n])).sum();
        let half = w.half * 20.0;
        let count = ((long / (half * GATES / HALF)).round() as usize).clamp(4, n.min(60));
        let way = |k: usize| (line[(k + 1) % n] - line[(k + n - 1) % n]).normalize_or(DVec2::Y);
        let gates = (0..count).map(|k| k * n / count).map(|k| (line[k], way(k))).collect();
        let [a, b] = [m.grid.low, m.grid.low + DVec2::new(m.grid.wide as f64, m.grid.deep as f64)];
        let edge = [a, DVec2::new(b.x, a.y), b, DVec2::new(a.x, b.y), a].map(put).to_vec();
        let others = std::iter::once(edge).chain(m.ways.iter().filter(|w| !w.lap).map(|w| w.at.iter().map(|p| put(*p)).collect())).collect();
        Some(Course { plan: None, line, others, gates, unit: 20.0, half, beside: half * BESIDE / HALF, zero, back: q.inverse(), start, turf: turf.clone() })
    }

    /// Where a place is on the map (to the right, down).
    fn on_map(&self, p: DVec2) -> DVec2 {
        let d = p - self.zero;
        let d = self.back * DVec3::new(d.x, 0.0, d.y) / self.unit;
        self.plan.map_or(DVec2::new(-d.x, d.z), |p| p.on_map(d.xz()))
    }

    /// How long a lap is (metres).
    pub fn long(&self) -> f64 {
        let n = self.line.len();
        (0..n).map(|k| self.line[k].distance(self.line[(k + 1) % n])).sum::<f64>() / 2500.0
    }

    /// The way round: a point every so many of its own, from the start.
    pub fn way(&self, every: usize) -> impl Iterator<Item = DVec3> {
        self.line.iter().step_by(every).map(|p| DVec3::new(p.x, 0.0, p.y))
    }

    pub fn checks(&self) -> usize {
        self.gates.len() - 1
    }

    /// The two ends of a gate, on the floor.
    pub fn gate(&self, k: usize) -> [DVec3; 2] {
        let (mid, way) = self.gates[k % self.gates.len()];
        [-1.0, 1.0].map(|s| mid + right(way) * s * (self.half + self.beside)).map(|p| DVec3::new(p.x, 0.0, p.y))
    }

    /// Whether going from one place to another leads through a gate the right way, and after how much of the way.
    fn through(&self, k: usize, from: DVec2, to: DVec2) -> Option<f64> {
        let (mid, way) = self.gates[k];
        let (a, b) = ((from - mid).dot(way), (to - mid).dot(way));
        if a >= 0.0 || b < 0.0 {
            return None;
        }
        let part = a / (a - b);
        ((from.lerp(to, part) - mid).dot(right(way)).abs() < self.half + self.beside).then_some(part)
    }

    /// Whether something at `at` that goes `along` goes the wrong way round.
    fn wrong(&self, at: DVec2, along: DVec2) -> bool {
        let near = |l: &[DVec2]| l.iter().map(|q| q.distance_squared(at)).enumerate().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        let (k, far) = near(&self.line);
        let n = self.line.len();
        far.sqrt() < self.half && along.dot((self.line[(k + 1) % n] - self.line[k]).normalize_or_zero()) < -0.6
    }
}

// ---------------------------------------------------------------- the clock

/// What there is to say about the last moments.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Say {
    /// A lap took this long, and whether that is the best yet.
    Lap(f64, bool),
    /// The same for a lap in which the car went back in time.
    Again(f64),
    Missed,
    Wrong,
}

#[derive(Default, Debug)]
pub struct Race {
    /// How long this has gone on, and since when the lap runs.
    time: f64,
    pub since: Option<f64>,
    /// The gate that comes next, and whether a later one was passed before it.
    pub next: usize,
    pub missed: bool,
    pub laps: Vec<f64>,
    /// The most power the motors had in this lap.
    power: f64,
    was: Option<DVec2>,
    wrong: f64,
    said: Option<(Say, f64)>,
    /// What is to be heard of that.
    pub ring: Option<Ring>,
    /// The car went back in time in this lap.
    pub again: bool,
}

/// How far a lap had come at some moment.
#[derive(Clone, Copy)]
pub struct Lap {
    time: f64,
    since: Option<f64>,
    next: usize,
    missed: bool,
    laps: usize,
    power: f64,
}

impl Race {
    pub fn lap(&self) -> Lap {
        Lap { time: self.time, since: self.since, next: self.next, missed: self.missed, laps: self.laps.len(), power: self.power }
    }

    /// It is that moment again. A lap in which that was done can't be the best one.
    pub fn back(&mut self, l: &Lap) {
        self.laps.truncate(l.laps);
        (self.time, self.again) = (l.time, l.since.is_some());
        self.said = self.said.filter(|s| s.1 <= l.time);
        (self.since, self.next, self.missed, self.power) = (l.since, l.next, l.missed, self.power.max(l.power));
        (self.was, self.wrong) = (None, 0.0);
    }

    /// How long the lap has taken by now.
    pub fn now(&self) -> Option<f64> {
        self.since.map(|s| self.time - s)
    }

    /// Nothing moved, but time goes on.
    pub fn waits(&mut self, dt: f64) {
        self.time += dt;
    }

    pub fn says(&self) -> Option<Say> {
        self.said.filter(|s| self.time - s.1 < 5.0).map(|s| s.0)
    }

    /// Not driving any more: the lap that was begun counts no longer.
    pub fn stop(&mut self) {
        *self = Race { laps: std::mem::take(&mut self.laps), time: self.time, ..Race::default() };
    }

    /// The car has come to `at` in `dt` seconds. The lap that it finished with that, if it did: its time and power.
    pub fn go(&mut self, c: &Course, at: DVec3, dt: f64, power: f64) -> Option<(f64, f64)> {
        let (from, to) = (self.was.replace(at.xz()).unwrap_or(at.xz()), at.xz());
        let begun = self.time;
        self.time += dt;
        self.power = self.power.max(power);
        let gone = (to - from).length();
        // (LDU a second)
        self.wrong = if gone > 60.0 * dt && c.wrong(to, (to - from) / gone) { self.wrong + dt } else { 0.0 };
        if self.wrong > 1.5 {
            self.said = Some((Say::Wrong, self.time - 4.0));
        }
        let mut done = None;
        if let Some(part) = c.through(0, from, to) {
            let when = begun + dt * part;
            match self.since {
                Some(s) if self.next == c.gates.len() => {
                    done = Some((when - s, self.power));
                    self.laps.push(when - s);
                }
                Some(_) if self.next > 1 => {
                    self.said = Some((Say::Missed, self.time));
                    self.ring = Some(Ring::Missed);
                }
                _ => self.ring = Some(Ring::Start),
            }
            (self.since, self.next, self.missed, self.power) = (Some(when), 1, false, power);
            self.again &= done.is_some();
        } else if self.since.is_some() {
            for k in 1..c.gates.len() {
                if c.through(k, from, to).is_none() {
                    continue;
                }
                if k == self.next {
                    (self.next, self.missed) = (k + 1, false);
                } else if k > self.next {
                    self.missed = true;
                }
            }
        }
        done
    }

    /// Says how long the lap was.
    pub fn tell(&mut self, seconds: f64, best: bool) {
        self.said = Some((if std::mem::take(&mut self.again) { Say::Again(seconds) } else { Say::Lap(seconds, best) }, self.time));
        self.ring = Some(if best { Ring::Best } else { Ring::Lap });
    }
}

/// Minutes, seconds and hundredths.
pub fn clock(seconds: f64) -> String {
    let all = (seconds.max(0.0) * 100.0).round() as u64;
    format!("{}:{:02}.{:02}", all / 6000, all / 100 % 60, all % 100)
}

impl Item {
    fn timed(&self, b: &[f64; 4], power: f64) -> bool {
        b[0] == self.layout as f64 && b[1] == self.size as f64 && (b[2] - power).abs() < 0.05
    }

    /// The best time on this layout as big as it is, with the motors as strong.
    pub fn best(&self, power: f64) -> Option<f64> {
        self.best.iter().find(|b| self.timed(b, power)).map(|b| b[3])
    }

    /// Keeps this time if it is the best. Whether it is.
    pub fn beaten(&mut self, power: f64, seconds: f64) -> bool {
        let power = (power * 10.0).round() / 10.0;
        // (as it is written)
        let seconds = (seconds * 100.0).round() / 100.0;
        if self.best(power).is_some_and(|b| b <= seconds) {
            return false;
        }
        let mut all = std::mem::take(&mut self.best);
        all.retain(|b| !self.timed(b, power));
        all.push([self.layout as f64, self.size as f64, power, seconds]);
        self.best = all;
        true
    }
}

// ---------------------------------------------------------------- in the window

/// A small map with the car on it, and the clock.
pub fn draw(painter: &egui::Painter, view: Rect, tk: &look::Tokens, c: &Course, race: &Race, best: Option<f64>, power: f64, cars: &[(DVec3, Color32)]) {
    let flat = |l: &[DVec2]| l.iter().map(|p| c.on_map(*p)).collect::<Vec<_>>();
    let line = flat(&c.line);
    // (all roads fit, whichever layout it is, but not the street and the small one)
    let others = &c.others[..if c.plan.is_some() { 8 } else { c.others.len() }];
    let (low, high) = line.iter().copied().chain(others.iter().flat_map(|l| flat(l))).fold((DVec2::MAX, DVec2::MIN), |(a, b), p| (a.min(p), b.max(p)));
    let k = 190.0 / (high.x - low.x).max((high.y - low.y) * 1.2);
    let map = Vec2::new(190.0, ((high.y - low.y) * k) as f32);
    let size = Vec2::new(214.0, map.y + 116.0);
    let r = Rect::from_min_size(view.right_bottom() - size - Vec2::splat(14.0), size);
    painter.rect_filled(r, 10.0, tk.panel.gamma_multiply(0.94));
    let on = |p: DVec2| {
        let d = (p - (low + high) / 2.0) * k;
        Pos2::new(r.center().x + d.x as f32, r.top() + 14.0 + map.y / 2.0 + d.y as f32)
    };
    for l in others {
        painter.add(egui::Shape::line(flat(l).into_iter().map(on).collect(), Stroke::new(2.0, tk.text_dim.gamma_multiply(0.45))));
    }
    painter.add(egui::Shape::closed_line(line.iter().map(|p| on(*p)).collect(), Stroke::new(4.5, tk.text_dim)));
    let across = |k: usize| {
        let ((mid, way), long) = (c.gates[k], (c.half + c.beside) * 1.08);
        [mid - right(way) * long, mid + right(way) * long].map(|p| on(c.on_map(p)))
    };
    painter.line_segment(across(0), Stroke::new(2.5, tk.text));
    if race.since.is_some() && race.next < c.gates.len() {
        painter.line_segment(across(race.next), Stroke::new(3.0, tk.accent));
    }
    for (car, colour) in cars {
        let at = on(c.on_map(car.xz()));
        painter.circle_filled(at, 6.0, Color32::BLACK);
        painter.circle_filled(at, 4.5, *colour);
    }
    let y = r.top() + map.y + 20.0;
    let lap = format!("{} {}", t("Lap"), race.laps.len() + 1);
    painter.text(Pos2::new(r.left() + 14.0, y + 17.0), egui::Align2::LEFT_CENTER, lap, FontId::proportional(14.0), tk.text_dim);
    painter.text(Pos2::new(r.right() - 14.0, y + 17.0), egui::Align2::RIGHT_CENTER, clock(race.now().unwrap_or(0.0)), FontId::proportional(28.0), tk.text);
    let named = if (power - 1.0).abs() < 0.05 { t("Best").to_string() } else { format!("{} ({power:.1}x)", t("Best")) };
    for (n, (name, x)) in [(t("Last").to_string(), race.laps.last().copied()), (named, best)].into_iter().enumerate() {
        let y = y + 46.0 + 20.0 * n as f32;
        painter.text(Pos2::new(r.left() + 14.0, y), egui::Align2::LEFT_CENTER, name, FontId::proportional(14.0), tk.text_dim);
        painter.text(Pos2::new(r.right() - 14.0, y), egui::Align2::RIGHT_CENTER, x.map_or("-".to_string(), clock), FontId::proportional(14.0), tk.text);
    }
}

#[cfg(test)]
mod tests {
    use super::super::floor::Kind;
    use super::*;

    fn track(layout: usize) -> Item {
        Item { layout, ..Item::new(Kind::Track, 1) }
    }

    #[test]
    fn every_layout_goes_round_on_its_roads() {
        for n in 0..LAYOUTS.len() {
            let p = plan(n);
            let main = &p.main;
            assert!((main.at[0] - DVec2::new(-SIDE, -BACK)).length() < 1e-6 && (main.way[0] - DVec2::NEG_Y).length() < 1e-6, "{n}: {:?}", main.at[0]);
            // It turns to the right all in all, as on the map, and no bend is too tight for its width.
            assert!((main.bend.iter().sum::<f64>() * EVERY - std::f64::consts::TAU).abs() < 0.1, "{n}");
            assert!(main.bend.iter().all(|b| b.abs() < 1.0 / 14.0), "{n}: {:?}", main.bend.iter().fold(0.0f64, |a, b| a.max(b.abs())));
            // All of it lies on roads that are there whatever the layout.
            for at in &main.at {
                assert!(p.others.iter().any(|l| l.near(*at).1 < 5.0), "{n}: {at}");
            }
            for w in p.walls.iter().flat_map(|w| &w.line) {
                assert!(main.near(*w).1 > HALF + KERB + 1.0, "{n}: tyres stand in the way at {w}");
            }
            // No other way round is open: every road that is left out has tyres across it.
            for l in p.others.iter().filter(|l| l.is == Is::Track) {
                let shut: Vec<DVec2> = l.at.iter().filter(|q| main.near(**q).1 > HALF + l.half + 1.5).copied().collect();
                assert!(shut.len() < 3 || shut.iter().any(|q| p.walls.iter().flat_map(|w| &w.line).any(|w| w.distance(*q) < 9.0)), "{n}: a road is open near {}", shut[0]);
            }
        }
    }

    /// Each lap starts beside the pit, on a straight as long as the places behind the line need, and the road there
    /// is this layout's own.
    #[test]
    fn a_lap_starts_beside_the_pit() {
        for (layout, (name, _)) in LAYOUTS.iter().enumerate() {
            let p = plan(layout);
            let n = p.main.at.len();
            let pit = p.others.iter().find(|l| l.is == Is::Open).unwrap();
            let far = pit.near(p.main.at[0]).1;
            assert!(far < 56.0, "{name}: the pit lane is {far} away");
            let places = ((-SIDE_LINE + 7.0 * 7.0 + 2.0) / EVERY) as usize;
            let bend = (0..places).map(|k| p.main.way[n - 1 - k].dot(p.main.way[0])).fold(1.0, f64::min);
            assert!(bend > 0.94, "{name}: a bend among the places, {bend}");
            // The way it is driven: up past the garages, along the long straight, away from the pit.
            let way = p.way_from_map([0.0, -1.0]);
            assert!(layout > 2 || way.dot(p.main.way[0]) > 0.95, "{name}");
        }
    }

    #[test]
    fn what_lies_where() {
        let c = Course::new(&Item { turn: 90.0, at: [300.0, -80.0], ..track(0) });
        let at = |p: DVec2| c.turf.on(DVec3::new(p.x, 0.0, p.y));
        assert!(c.line.iter().all(|p| at(*p) == 2) && at(c.start.0.xz()) == 2 && at(DVec2::splat(5e5)) == 0);
        assert_eq!(at(c.start.0.xz() - right(c.start.1.xz()) * 72.0 * 20.0), 1);
        // On the map it is where it was drawn from.
        let start = c.on_map(c.line[0]);
        assert!((start - DVec2::from(START[0])).length() < 2.0, "{start}");
        assert!((90.0..115.0).contains(&c.long()), "{}", c.long());
    }

    /// The kerbs rise the way it is driven, drop at the end of each colour and are level with the road beside it; no
    /// road is shut off by one.
    #[test]
    fn kerbs_shake_a_car_and_let_it_go_on() {
        use crate::motion::drive::{tests::model, Car, Order};
        for size in 0..3 {
            let c = Course::new(&Item { size, ..track(0) });
            let (u, slopes) = (unit(size), c.plan.unwrap().slopes(size));
            let high = |p: DVec2| c.turf.rise(DVec3::new(p.x * u, 0.0, p.y * u)).map_or(0.0, |r| r.0);
            assert!(slopes.iter().flatten().count() > 300 && c.line.iter().all(|p| c.turf.rise(DVec3::new(p.x, 0.0, p.y)).is_none()));
            let s = slopes.iter().max_by_key(|s| s.len()).unwrap();
            let s = &s[s.len() / 2];
            let (first, last) = (high(s.at(0.25, 0.5).0), high(s.at(0.75, 0.5).0));
            assert!(first > 1.0 && last > first + 0.6 && last <= HIGH[size], "{size}: {first} {last}");
        }
        let c = Course::new(&track(0));
        let u = unit(1);
        let (lib, parts, weights) = &mut model(40);
        let slopes = c.plan.unwrap().slopes(1);
        // Along it either way, and across it from the grass.
        for turn in [0.0, 180.0f64, 90.0] {
            let some = slopes.iter().max_by_key(|s| s.len()).unwrap();
            let s = &some[some.len() / 2];
            let (mid, way) = (s.at(0.5, 0.0).0 * u, (s.high[0] - s.low[0]).normalize());
            let mut car = Car::new(lib, parts, weights).unwrap();
            car.world.turf = Some(c.turf.clone());
            let yaw = way.x.atan2(way.y) - car.ahead.x.atan2(car.ahead.z) + turn.to_radians();
            car.put(DVec3::new(mid.x, 0.0, mid.y), yaw);
            car.settle();
            let rest = car.weight().1;
            let mut heights = vec![];
            for _ in 0..240 {
                car.run(1.0 / 60.0, &[Order { to: 1.0, hold: false }]);
                heights.push(-car.weight().1.y);
            }
            let (low, top) = heights.iter().fold((f64::MAX, f64::MIN), |(a, b), h| (a.min(*h), b.max(*h)));
            let gone = car.weight().1.xz().distance(rest.xz());
            assert!(top - low > 2.0 && top - low < HIGH[1] + 6.0 && gone > 1200.0 && car.stands(), "{turn}: {low} {top} {gone}");
        }
    }

    #[test]
    fn a_lap_counts_when_every_gate_was_passed_in_turn() {
        let c = Course::new(&track(0));
        let n = c.line.len();
        let all = |r: &mut Race, from: usize, to: usize, skip: std::ops::Range<usize>| {
            let mut done = vec![];
            for k in (from..to).filter(|k| !skip.contains(&(k % n))) {
                done.extend(r.go(&c, DVec3::new(c.line[k % n].x, 0.0, c.line[k % n].y), 0.1, 1.0));
            }
            done
        };
        let mut r = Race::default();
        // From behind the line, twice round.
        let done = all(&mut r, n - 6, 3 * n + 4, 0..0);
        assert_eq!((done.len(), r.laps.len(), r.says()), (2, 2, None));
        // (the clock rings when it starts, and at the end of a lap as good as that was)
        assert_eq!(r.ring.take(), Some(Ring::Start));
        r.tell(20.0, false);
        assert_eq!(r.ring.take(), Some(Ring::Lap));
        r.tell(19.0, true);
        assert_eq!(r.ring.take(), Some(Ring::Best));
        assert!(done.iter().all(|d| (d.0 - n as f64 * 0.1).abs() < 0.02 && d.1 == 1.0), "{done:?}");
        // Straight across the grass past some gates it doesn't count, and that is said.
        let mut r = Race::default();
        let far = plan(0).gates[4]..plan(0).gates[9];
        assert!(all(&mut r, n - 6, 2 * n - 5, far.clone()).is_empty() && r.missed && (4..9).contains(&r.next), "{r:?}");
        assert!(all(&mut r, 2 * n - 5, 2 * n + 5, 0..0).is_empty() && r.says() == Some(Say::Missed) && r.next == 1 && !r.missed);
        assert_eq!(r.ring, Some(Ring::Missed));
        // The wrong way round.
        let mut r = Race::default();
        (0..60).for_each(|k| drop(r.go(&c, DVec3::new(c.line[200 - k].x, 0.0, c.line[200 - k].y), 0.1, 1.0)));
        assert_eq!((r.says(), r.since), (Some(Say::Wrong), None));
        assert_eq!((clock(65.432), clock(0.0), clock(59.999)), ("1:05.43".into(), "0:00.00".into(), "1:00.00".into()));
    }

    #[test]
    fn the_best_time_is_kept_for_each_layout_size_and_power() {
        let mut i = track(1);
        assert!(i.beaten(1.0, 60.0) && !i.beaten(1.0, 61.0) && i.beaten(1.0, 59.123) && i.beaten(3.0, 20.0));
        assert_eq!((i.best(1.0), i.best(3.0), i.best(2.0)), (Some(59.12), Some(20.0), None));
        i.size = 2;
        assert!(i.best(1.0).is_none() && i.beaten(1.0, 90.0) && i.best.len() == 3);
        i.layout = 2;
        assert!(i.best(1.0).is_none());
    }
}
