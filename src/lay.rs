//! Where a flexible part runs: round the other parts when there is a clear way, through as few of them
//! as it can when there is none, or down onto the ground. A search over a grid (A*) finds the way, which
//! is then pulled straight and rounded off until it looks like a cable. The same parts give the same way
//! every time: a flexible part's file is named after its shape.

use crate::flex::{self, FlexKind, FlexSpec};
use crate::ldraw::{Aabb, Instance, Library, PartGeom};
use glam::{Mat4, Vec3};
use std::cmp::Reverse;
use std::collections::hash_map::{Entry, HashMap};
use std::collections::{BTreeSet, BinaryHeap};
use std::sync::Arc;

/// How far apart the points are that stand for a part's faces (LDU).
const SKIN: f32 = 2.0;
/// The room a cable leaves beside it where it goes round something.
const AIR: f32 = 1.5;
/// A cell of the search is at least this wide, and there are at most so many.
const CELL: f32 = 5.0;
const CELLS: f32 = 400_000.0;
/// Costs are whole numbers, this many to an LDU, so that they always add up the same.
const UNIT: f32 = 64.0;
/// What is in the way counts before any length or height.
const IN_THE_WAY: u64 = 1 << 40;

/// Points all over some faces, about `SKIN` apart.
pub fn skin(tris: &[([Vec3; 3], u32)]) -> Vec<Vec3> {
    let mut cubes: HashMap<[i32; 3], usize> = HashMap::new();
    let mut out: Vec<Vec3> = Vec::new();
    let steps = |l: f32| (l / (SKIN * 0.7)).ceil().max(1.0) as usize;
    for (t, _) in tris {
        // In rows from the corner across from the shortest side: a sliver takes few.
        let side = |k: usize| t[(k + 1) % 3].distance(t[(k + 2) % 3]);
        let k = if side(0) <= side(1) && side(0) <= side(2) { 0 } else if side(1) <= side(2) { 1 } else { 2 };
        let (top, a, b) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
        let rows = steps(top.distance(a).max(top.distance(b)));
        for i in 0..=rows {
            let (p, q) = (top.lerp(a, i as f32 / rows as f32), top.lerp(b, i as f32 / rows as f32));
            let n = steps(p.distance(q));
            for j in 0..=n {
                let x = p.lerp(q, j as f32 / n as f32);
                // Of those in one little cube only the one nearest to its middle stays.
                let cube = (x / SKIN).floor();
                let off = |x: Vec3| (x / SKIN - cube - Vec3::splat(0.5)).length_squared();
                match cubes.entry(cube.as_ivec3().to_array()) {
                    Entry::Occupied(e) if off(x) < off(out[*e.get()]) => out[*e.get()] = x,
                    Entry::Occupied(_) => {}
                    Entry::Vacant(e) => {
                        e.insert(out.len());
                        out.push(x);
                    }
                }
            }
        }
    }
    out
}

/// One of the parts a cable is laid among, and where it is.
pub struct Other {
    pub geom: Arc<PartGeom>,
    pub m: Mat4,
    /// It is a flexible part itself.
    pub flex: bool,
}

/// The way a flexible part takes.
pub struct Way {
    /// Its centre line, or nothing where it simply bends as it always did (`flex::centre_line`).
    pub line: Option<Vec<Vec3>>,
    /// The others it goes through, by their place in the list.
    pub through: Vec<usize>,
}

/// The faces round a cable, as points sorted into cubes so that the nearest is found at once.
struct Around {
    lo: Vec3,
    n: [i32; 3],
    /// Where the points of each cube start in `points`.
    first: Vec<u32>,
    points: Vec<(Vec3, u32)>,
}

const CUBE: f32 = 8.0;

impl Around {
    fn new<'a>(others: impl Iterator<Item = &'a Other>, room: &Aabb) -> Around {
        let size = ((room.max - room.min) / CUBE).ceil().max(Vec3::ONE);
        let n = size.as_ivec3().to_array();
        let mut found: Vec<(u32, Vec3, u32)> = Vec::new();
        for (who, o) in others.enumerate() {
            let b = o.geom.bbox().transformed(&o.m);
            if b.min.cmpgt(room.max).any() || b.max.cmplt(room.min).any() {
                continue;
            }
            for p in o.geom.skin() {
                let p = o.m.transform_point3(*p);
                let c = (p - room.min) / CUBE;
                if c.cmpge(Vec3::ZERO).all() && c.cmplt(size).all() {
                    let c = c.as_ivec3();
                    found.push(((c.x + n[0] * (c.y + n[1] * c.z)) as u32, p, who as u32));
                }
            }
        }
        let mut first = vec![0u32; (n[0] * n[1] * n[2]) as usize + 1];
        found.iter().for_each(|f| first[f.0 as usize + 1] += 1);
        (1..first.len()).for_each(|i| first[i] += first[i - 1]);
        let (mut next, mut points) = (first.clone(), vec![(Vec3::ZERO, 0); found.len()]);
        for (c, p, who) in found {
            points[next[c as usize] as usize] = (p, who);
            next[c as usize] += 1;
        }
        Around { lo: room.min, n, first, points }
    }

    /// Calls `f` for every point within `r` of `p`: how far away it is (squared), the point and whose it
    /// is. Heights count `tall` times: a flat cable that lies is less high than it is wide.
    fn each(&self, p: Vec3, r: f32, tall: f32, mut f: impl FnMut(f32, Vec3, u32)) {
        let reach = Vec3::new(r, r / tall, r);
        let a = ((p - reach - self.lo) / CUBE).floor().max(Vec3::ZERO).as_ivec3();
        let b = ((p + reach - self.lo) / CUBE).floor().as_ivec3().min(glam::IVec3::from(self.n) - 1);
        if a.cmpgt(b).any() {
            return;
        }
        for z in a.z..=b.z {
            for y in a.y..=b.y {
                // The cubes of one row lie one after the other.
                let row = self.n[0] * (y + self.n[1] * z);
                for (q, who) in &self.points[self.first[(row + a.x) as usize] as usize..self.first[(row + b.x + 1) as usize] as usize] {
                    let s = ((*q - p) * Vec3::new(1.0, tall, 1.0)).length_squared();
                    if s < r * r {
                        f(s, *q, *who);
                    }
                }
            }
        }
    }

    /// The nearest point within `r` of `p` on a part that counts, and how far away it is.
    fn near(&self, p: Vec3, r: f32, tall: f32, counts: impl Fn(u32) -> bool) -> Option<(f32, Vec3)> {
        let (mut best, mut least) = (None, r * r);
        self.each(p, r, tall, |s, q, who| {
            if s < least && counts(who) {
                (best, least) = (Some(q), s);
            }
        });
        best.map(|q| (least.sqrt(), q))
    }

    /// How far a cable goes straight on from `p` along `d` before it may bend: until it is clear of the
    /// part it is on, whose socket may lie deep inside.
    fn lead(&self, p: Vec3, d: Vec3, on: &[u32], want: f32) -> f32 {
        let least = want + 4.0;
        (0..30).map(|k| least + k as f32 * 2.0).find(|t| self.near(p + d * *t, want, 1.0, |w| on.contains(&w)).is_none()).unwrap_or(least)
    }
}

/// One end of a cable: where it starts, the ways it may leave, and the parts it is on.
struct End {
    at: Vec3,
    ways: Vec<Vec3>,
    on: Vec<u32>,
}

fn end(s: &FlexSpec, last: bool, others: &[Other]) -> End {
    let (p, d, to) = if last { (s.b, s.db, s.a) } else { (s.a, s.da, s.b) };
    let d = d.normalize_or((to - p).normalize_or(Vec3::X));
    let (mut on, mut out, mut through) = (Vec::new(), Vec::<Vec3>::new(), false);
    for (k, o) in others.iter().enumerate() {
        for c in o.geom.conns.iter().filter(|c| o.m.transform_point3(c.pos).distance_squared(p) < 0.25) {
            if on.last() != Some(&(k as u32)) {
                on.push(k as u32);
            }
            let axis = o.m.transform_vector3(c.axis).normalize_or_zero();
            through |= c.kind.axial();
            if axis.dot(d).abs() > 0.9 && !out.iter().any(|w| w.dot(axis) > 0.9) {
                out.push(axis);
            }
        }
    }
    if s.kind.plugged() {
        let sticks = s.kind.stands_out();
        return End { at: p + d * if last { sticks.1 } else { sticks.0 }, ways: vec![d], on };
    }
    // From a stud a hose only goes upwards, not down through its brick; along a hole or a pin both ways.
    // An end that is on nothing (its part was taken away) may also just lie there.
    if out.is_empty() {
        out = vec![d, -d, ((to - p) * Vec3::new(1.0, 0.0, 1.0)).normalize_or(d)];
    } else if through {
        out = vec![d, -d];
    }
    End { at: p, ways: out, on }
}

/// Which of the others a cable along `line` cuts into. As long as it goes straight out of its socket the
/// part it is on doesn't count, nor do the plugs beside it.
fn cuts(s: &FlexSpec, line: &[Vec3], around: &Around, ends: &[End; 2], others: &[Other]) -> Vec<usize> {
    let (n, total, want) = (line.len(), flex::length(line, false), s.kind.half_wide() + AIR);
    let lead = |e: &End, d: Vec3| e.ways.iter().find(|w| w.dot(d.normalize_or_zero()) > 0.5).map_or(0.0, |w| around.lead(e.at, *w, &e.on, want));
    let leads = [lead(&ends[0], line[1] - line[0]), lead(&ends[1], line[n - 2] - line[n - 1])];
    // Not nearer than the points of the faces can tell.
    let touch = (s.kind.radius() - 0.3).max(2.2);
    let mut hit = BTreeSet::new();
    for path in flex::strands(s, line) {
        let mut t = 0.0;
        for (i, p) in path.iter().enumerate() {
            t += if i > 0 { line[i].distance(line[i - 1]) } else { 0.0 };
            let out = [t < leads[0], total - t < leads[1]];
            around.each(*p, touch, 1.0, |_, _, who| {
                let w = who as usize;
                // Those after the others are its own plugs.
                if w < others.len() && !(0..2).any(|e| out[e] && (others[w].flex || ends[e].on.contains(&who))) {
                    hit.insert(w);
                }
            });
        }
    }
    hit.into_iter().collect()
}

fn box_of(points: impl IntoIterator<Item = Vec3>, by: f32) -> Aabb {
    let mut b = Aabb::empty();
    points.into_iter().for_each(|p| b.add(p));
    Aabb { min: b.min - Vec3::splat(by), max: b.max + Vec3::splat(by) }
}

/// Which of the others a flexible part cuts into as it lies.
pub fn through(s: &FlexSpec, line: &[Vec3], others: &[Other]) -> Vec<usize> {
    if s.kind == FlexKind::Band || line.len() < 2 {
        return Vec::new();
    }
    // As far as it goes straight on out of a deep socket.
    let around = Around::new(others.iter(), &box_of(line.iter().copied(), 90.0));
    cuts(s, line, &around, &[end(s, false, others), end(s, true, others)], others)
}

/// Finds the way for `s` among the others. Its own plugs are in its way as well, once it is out of them.
pub fn lay(s: &FlexSpec, others: &[Other], plugs: &[Other], ground: f32) -> Way {
    if s.kind == FlexKind::Band {
        return Way { line: None, through: Vec::new() };
    }
    // Among nothing but cables no ground is known: then it is where the lower end is, not where they hang.
    let ground = if others.iter().all(|o| o.flex) { s.a.y.max(s.b.y) + s.kind.half_high() } else { ground };
    let ends = [end(s, false, others), end(s, true, others)];
    let bent = flex::centre_line(s);
    let corners = || bent.iter().copied().chain(ends.iter().map(|e| e.at));
    // What it goes through comes first, then that it doesn't wind about, then that it doesn't kink.
    let bend = (3.0 * s.kind.radius()).max(12.0);
    let mut best: Option<((usize, bool, u8), Way)> = None;
    // First where it would go anyway; if that isn't clear, in the whole model.
    for wide in [false, true] {
        let mut room = box_of(corners(), 60.0 + 0.15 * s.a.distance(s.b));
        if s.falls {
            room.max.y = ground;
            room.min.y = room.min.y.min(ground - 10.0);
        }
        if wide {
            let most = box_of(corners(), 400.0 + s.a.distance(s.b));
            for o in others {
                let b = o.geom.bbox().transformed(&o.m);
                room.min = room.min.min(b.min - Vec3::splat(40.0)).max(most.min);
                room.max = room.max.max(b.max + Vec3::splat(40.0)).min(most.max);
            }
        }
        let around = Around::new(others.iter().chain(plugs), &Aabb { min: room.min - Vec3::splat(40.0), max: room.max + Vec3::splat(40.0) });
        if !s.falls && !wide {
            let through = cuts(s, &bent, &around, &ends, others);
            if through.is_empty() {
                return Way { line: None, through };
            }
        }
        // Rounding off a corner can bring it too near again: then once more with more room beside it.
        for air in [AIR, 2.0 * AIR] {
            let mut search = Search::new(s, &around, room, ground, air);
            let route = search.route(&ends);
            // Smooth as it comes; if it kinks behind a plug, held to a wide bend there, as far as there is room.
            for (part, coarse) in [(0.0, true), (1.0, true), (1.0, false), (0.5, false), (0.0, false)] {
                let line = search.round_off(&route, part * bend, coarse);
                if !line.iter().all(|p| p.is_finite()) {
                    continue;
                }
                let through = cuts(s, &line, &around, &ends, others);
                let winds = flex::length(&line, false) > 1.05 * flex::length(&route.line, false) + 3.0 * bend;
                let rank = (through.len(), winds, ((0.75 - tightest(&line).0 / bend).max(0.0) * 100.0) as u8);
                if best.as_ref().is_none_or(|b| rank < b.0) {
                    best = Some((rank, Way { line: Some(line), through }));
                }
                if rank == (0, false, 0) {
                    break;
                }
            }
            if best.as_ref().is_some_and(|b| b.1.through.is_empty()) {
                return best.unwrap().1;
            }
            if !route.clear {
                break;
            }
        }
    }
    best.unwrap().1
}

/// What the flexible part `i` was asked to do, and the line it lies along.
pub fn laid(lib: &Library, i: &Instance) -> Option<(FlexSpec, Vec<Vec3>)> {
    flex::laid(&i.name, &String::from_utf8_lossy(&lib.read_file(&i.name)?), &i.m)
}

/// These parts as something for a cable to be laid among.
pub fn among(lib: &mut Library, parts: &[Instance]) -> Vec<Other> {
    parts.iter().map(|i| Other { geom: lib.part(&i.name), m: i.m, flex: flex::is_flex(&i.name) }).collect()
}

/// Finds the way for a flexible part among `others` and makes its file: its name, how long it is in studs, and
/// which of the others it goes through.
pub fn file(lib: &mut Library, spec: &FlexSpec, others: &[Instance], ground: f32) -> (String, f32, Vec<usize>) {
    let mut plugs = Vec::new();
    for (name, text, m) in flex::plug_parts(spec) {
        if let Some(text) = text.filter(|_| !lib.custom.contains_key(&name)) {
            lib.put_virtual(&name, text.as_bytes().to_vec());
        }
        plugs.push(Other { geom: lib.part(&name), m, flex: true });
    }
    let way = lay(spec, &among(lib, others), &plugs, ground);
    let (name, bytes, len) = flex::part_file_on(spec, way.line.as_deref(), ground);
    lib.custom.insert(name.clone(), bytes);
    (name, len, way.through)
}

/// Lays flexible parts of `all` anew, one after the other, each round those that lie there already.
/// `all` has them as they lie then; returns what each goes through.
pub fn each(lib: &mut Library, all: &mut [Instance], specs: &[(usize, FlexSpec)], ground: f32) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    for (n, (k, s)) in specs.iter().enumerate() {
        let there: Vec<usize> = (0..all.len()).filter(|i| !specs[n..].iter().any(|s| s.0 == *i)).collect();
        let others: Vec<Instance> = there.iter().map(|i| all[*i].clone()).collect();
        let (name, _, through) = file(lib, s, &others, ground);
        (all[*k].name, all[*k].m) = (name, Mat4::from_translation(s.a));
        out.push(through.into_iter().map(|i| there[i]).collect());
    }
    out
}

/// Flexible parts that were laid anew, ready to be put into the model.
pub struct Laid {
    pub cables: Vec<Cable>,
    pub n: usize,
    /// What they go through, as there was no clear way.
    pub through: Vec<Instance>,
}

pub struct Cable {
    pub line: usize,
    /// The part that is on the line until then.
    pub was: String,
    pub name: String,
    pub m: Mat4,
    pub bytes: Vec<u8>,
    pub shape: Arc<PartGeom>,
}

impl Laid {
    pub fn find(lib: &mut Library, mut all: Vec<Instance>, specs: &[(usize, FlexSpec)], ground: f32) -> Laid {
        let was: Vec<String> = specs.iter().map(|s| all[s.0].name.clone()).collect();
        let through = each(lib, &mut all, specs, ground);
        let cables = specs.iter().zip(was).filter_map(|((k, _), was)| {
            let i = &all[*k];
            Some(Cable { line: i.line, was, name: i.name.clone(), m: i.m, bytes: lib.read_file(&i.name)?, shape: lib.part(&i.name) })
        });
        Laid { cables: cables.collect(), n: specs.len(), through: through.iter().flatten().map(|k| all[*k].clone()).collect() }
    }
}

/// The radius of the tightest bend of a line, and where it is.
fn tightest(line: &[Vec3]) -> (f32, Vec3) {
    line.windows(3).map(|w| {
        let (a, b) = (w[1] - w[0], w[2] - w[1]);
        let turn = a.angle_between(b);
        (if turn < 1e-3 { f32::MAX } else { a.length().min(b.length()) / turn }, w[1])
    }).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap()
}

/// The points of a line at even steps along it.
fn even(line: &[Vec3], step: f32) -> Vec<Vec3> {
    let total = flex::length(line, false);
    let n = ((total / step) as usize).clamp(16, 400);
    let (mut out, mut i, mut gone) = (Vec::with_capacity(n + 1), 0, 0.0);
    for k in 0..n {
        let t = total * k as f32 / n as f32;
        while i + 2 < line.len() && gone + line[i].distance(line[i + 1]) < t {
            gone += line[i].distance(line[i + 1]);
            i += 1;
        }
        out.push(line[i].lerp(line[i + 1], ((t - gone) / line[i].distance(line[i + 1]).max(1e-6)).clamp(0.0, 1.0)));
    }
    out.push(line[line.len() - 1]);
    out
}

/// A place where a cable may start to bend, the way out of the socket there, and how far that was.
type Out = (Vec3, Vec3, f32);

/// Where a search goes to.
enum To<'a> {
    /// One of these.
    Ends(&'a [Out]),
    /// Down, on the side of a place: onto whatever is below, or to the ground if it costs no more than this.
    Down(Vec3, Option<u64>),
}

/// What it found: which of the starts and of the ends, and the cells. Nothing is in the way if it costs less
/// than `IN_THE_WAY`.
struct Found {
    from: usize,
    to: usize,
    cells: Vec<usize>,
    cost: u64,
}

/// A line in straight stretches from end to end.
struct Route {
    line: Vec<Vec3>,
    /// How far it goes straight out of its sockets.
    leads: [f32; 2],
    /// Where it surely lies on something (the middle of its longest stretch there, 0 to 1 along the line),
    /// and at what height.
    down: Option<(f32, f32)>,
    /// Nothing is in its way.
    clear: bool,
}

/// One look for a way: the cells, and what a cable costs in each.
struct Search<'a> {
    around: &'a Around,
    lo: Vec3,
    n: [usize; 3],
    cell: f32,
    /// The room it needs on each side, and how far beyond that being near something still costs.
    want: f32,
    beside: f32,
    /// How many times wider than high it lies.
    tall: f32,
    /// The lowest its middle can be, and what every LDU above that costs: the higher, the steeper it hangs.
    floor: f32,
    high: f32,
    falls: bool,
    /// What each cell costs and how far it is from the nearest part, once it was asked for.
    cost: Vec<u32>,
    off: Vec<f32>,
}

/// A cell that something is in.
const TAKEN: u32 = u32::MAX;

impl<'a> Search<'a> {
    fn new(s: &FlexSpec, around: &'a Around, room: Aabb, ground: f32, air: f32) -> Search<'a> {
        let (slack, wide, half) = (s.slack.clamp(0.0, 1.0), s.kind.half_wide(), s.kind.half_high());
        let low = s.a.y.max(s.b.y);
        // Nothing goes below the ground, but an end may be there.
        let floor = if s.falls { ground - half } else { (ground - half).max(low) };
        let size = room.max - room.min;
        let cell = CELL.max((size.x * size.y * size.z / CELLS).cbrt());
        // The grid starts at the cable's own end, so a model that is moved keeps its cables' shapes.
        let below = |v: f32, lo: f32| v - ((v - lo) / cell).ceil().max(0.0) * cell;
        let top = if s.falls { floor } else { s.a.y + ((room.max.y.min(floor) - s.a.y) / cell).floor() * cell };
        let lo = Vec3::new(below(s.a.x, room.min.x), below(top, room.min.y), below(s.a.z, room.min.z));
        let n = (((Vec3::new(room.max.x, top, room.max.z) - lo) / cell).round() + 1.0).max(Vec3::ONE);
        let across = ((s.b - s.a) * Vec3::new(1.0, 0.0, 1.0)).length();
        let cells = n.x as usize * n.y as usize * n.z as usize;
        Search {
            around,
            lo,
            n: [n.x as usize, n.y as usize, n.z as usize],
            cell,
            want: wide + air,
            beside: if s.falls { 8.0 } else { 6.0 + 24.0 * slack },
            tall: if s.falls { wide / half } else { 1.0 },
            floor,
            high: if s.falls { 1.0 / (45.0 - 35.0 * slack).min(0.12 * across).max(4.0) } else { 0.0 },
            falls: s.falls,
            cost: vec![0; cells],
            off: vec![0.0; cells],
        }
    }

    fn cell(&self, p: Vec3) -> usize {
        let q = ((p - self.lo) / self.cell).round().max(Vec3::ZERO);
        let k = |v: f32, n: usize| (v as usize).min(n - 1);
        k(q.x, self.n[0]) + self.n[0] * (k(q.y, self.n[1]) + self.n[1] * k(q.z, self.n[2]))
    }

    fn place(&self, i: usize) -> [usize; 3] {
        [i % self.n[0], i / self.n[0] % self.n[1], i / self.n[0] / self.n[1]]
    }

    fn middle(&self, i: usize) -> Vec3 {
        let [x, y, z] = self.place(i);
        self.lo + Vec3::new(x as f32, y as f32, z as f32) * self.cell
    }

    /// What it costs to come down from a height to the ground with nothing in between, over the way along it.
    fn drop(&self, y: f32) -> f32 {
        if !self.falls {
            return 0.0;
        }
        let u = 1.0 + (self.floor - y).max(0.0) * self.high;
        (u * (u * u - 1.0).sqrt() - u.acosh()) * 0.5 / self.high
    }

    /// The height at which something comes to lie that is let go a little over it.
    fn level(&self, p: Vec3) -> f32 {
        let blocked = |y: f32| y > self.floor || self.around.near(Vec3::new(p.x, y, p.z), self.want, self.tall, |_| true).is_some();
        (1..=20).map(|k| p.y + 0.5 * k as f32).find(|y| blocked(*y)).map_or(p.y, |y| y - 0.5)
    }

    fn taken(&mut self, i: usize) -> bool {
        self.price(i, 0.0);
        self.cost[i] == TAKEN
    }

    /// What `length` LDU cost in cell `i`.
    fn price(&mut self, i: usize, length: f32) -> u64 {
        if self.cost[i] == 0 {
            let p = self.middle(i);
            let off = self.around.near(p, self.want + self.beside, self.tall, |_| true).map_or(f32::MAX, |n| n.0);
            let up = self.high * (self.floor - p.y).max(0.0);
            let beside = (1.0 - (off - self.want) / self.beside).max(0.0);
            self.off[i] = off;
            self.cost[i] = if off < self.want { TAKEN } else { ((1.0 + up + beside) * UNIT) as u32 };
        }
        let l = (length * UNIT) as u64;
        match self.cost[i] {
            TAKEN => l * (IN_THE_WAY + UNIT as u64),
            c => l * c as u64,
        }
    }

    /// The cheapest line in straight stretches from end to end.
    fn route(&mut self, ends: &[End; 2]) -> Route {
        // Where it may start to bend at each end, how it comes there, and how far that is.
        let leads = [0, 1].map(|e: usize| ends[e].ways.iter().map(|w| {
            let l = self.around.lead(ends[e].at, *w, &ends[e].on, self.want);
            (ends[e].at + *w * l, *w, l)
        }).collect::<Vec<_>>());
        let (found, rests) = match self.over_ground(&leads) {
            Some((f, r)) => (f, Some(r)),
            None => (self.way(&leads[0], To::Ends(&leads[1])), None),
        };
        let (a, b) = (leads[0][found.from], leads[1][found.to]);
        let mut points: Vec<Vec3> = found.cells.iter().map(|i| self.middle(*i)).collect();
        points[0] = a.0;
        *points.last_mut().unwrap() = b.0;
        let mut line = vec![ends[0].at];
        line.extend(self.straighten(&points, rests.unwrap_or([0; 2])));
        line.push(ends[1].at);
        line.dedup_by(|a, b| a.distance(*b) < 0.01);
        let far: Vec<f32> = (0..line.len()).map(|k| flex::length(&line[..=k], false)).collect();
        let down = rests.map(|r| {
            let [from, to] = r.map(|k| line.iter().position(|p| *p == points[k]).unwrap_or(0));
            let level = (from..to).filter(|k| (line[*k].y - line[k + 1].y).abs() < 0.5 * self.cell);
            let k = level.max_by(|i, j| (far[i + 1] - far[*i]).total_cmp(&(far[j + 1] - far[*j])));
            let (p, at, l) = k.map_or((line[from], far[from], 0.0), |k| (line[k].midpoint(line[k + 1]), far[k], far[k + 1] - far[k]));
            ((at + 0.5 * l) / far[far.len() - 1], self.level(p))
        });
        Route { line, leads: [a.2, b.2], down, clear: found.cost < IN_THE_WAY }
    }

    /// The way of one that falls: down from each end, and along what it comes to lie on in between. Also
    /// where in the cells that begins and ends. Nothing if there is no clear way like that.
    fn over_ground(&mut self, leads: &[Vec<Out>; 2]) -> Option<(Found, [usize; 2])> {
        if !self.falls {
            return None;
        }
        let mut one = self.down(&leads[0], leads[1][0].0)?;
        let from = self.middle(*one.cells.last()?);
        let two = self.down(&leads[1], from)?;
        let to = self.middle(*two.cells.last()?);
        let along = self.way(&[(from, Vec3::ZERO, 0.0)], To::Ends(&[(to, Vec3::ZERO, 0.0)]));
        if along.cost >= IN_THE_WAY {
            return None;
        }
        let first = one.cells.len() - 1;
        one.cells.extend(&along.cells[1..]);
        let last = one.cells.len() - 1;
        one.cells.extend(two.cells.iter().rev().skip(1));
        Some((Found { to: two.from, ..one }, [first, last]))
    }

    /// The way down from one end: to the ground, or onto what is below when that is a long way round. The
    /// higher it would lie, the longer.
    fn down(&mut self, starts: &[Out], side: Vec3) -> Option<Found> {
        let rest = self.way(starts, To::Down(side, None));
        let high = self.drop(self.middle(*rest.cells.last()?).y);
        if high > 0.0 {
            let ground = self.way(starts, To::Down(side, Some(rest.cost + (3.0 * high * UNIT * UNIT) as u64)));
            if ground.cost < IN_THE_WAY {
                return Some(ground);
            }
        }
        (rest.cost < IN_THE_WAY).then_some(rest)
    }

    /// The cheapest way over the cells from one of `starts`.
    fn way(&mut self, starts: &[Out], to: To) -> Found {
        let (goals, down) = match to {
            To::Ends(goals) => (goals, None),
            To::Down(side, most) => (&[][..], Some((side, most))),
        };
        let dirs: Vec<([i32; 3], Vec3, f32, f32)> = (0..27).filter(|k| *k != 13).map(|k| [k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1]).map(|d| {
            let v = Vec3::new(d[0] as f32, d[1] as f32, d[2] as f32);
            (d, v.normalize(), v.length() * self.cell, (v * Vec3::new(1.0, self.tall, 1.0)).length() * self.cell * 0.5)
        }).collect();
        // A thin string could slip through a wall between two cells.
        let thin = self.want < 0.87 * self.cell + SKIN;
        let least = |l: &[Out]| l.iter().map(|s| s.2).fold(f32::MAX, f32::min);
        // A long way straight out (down through its own part) is no bargain; nor is a sharp turn.
        let extra = |l: f32, least: f32| ((l - least) * 4.0 * UNIT * UNIT) as u64;
        let turn = |a: Vec3, b: Vec3| ((1.0 - a.dot(b)).max(0.0) * 5.0 * UNIT * UNIT) as u64;
        let (least_a, least_b) = (least(starts), least(goals));
        let ends: Vec<usize> = goals.iter().map(|g| self.cell(g.0)).collect();
        // What is still to come at the least: the way there, and what the heights on it cost over that with
        // nothing in between. A bit more finds nearly the best way much sooner.
        let flat = if self.falls { Vec3::new(1.0, 0.0, 1.0) } else { Vec3::ONE };
        let left = |s: &Self, p: Vec3| {
            let l = match down {
                Some((side, _)) => ((p - side) * flat).length() + s.drop(p.y),
                None => goals.iter().map(|g| ((p - g.0) * flat).length() + (s.drop(p.y) - s.drop(g.0.y)).abs()).fold(f32::MAX, f32::min),
            };
            (l * 1.3 * UNIT) as u64 * UNIT as u64
        };
        // What it cost to come here (0: not here yet), from which cell and which way.
        let (mut spent, mut back) = (vec![0u64; self.cost.len()], vec![(0u32, 0u8); self.cost.len()]);
        let mut open = BinaryHeap::new();
        for (k, s) in starts.iter().enumerate() {
            let (i, c) = (self.cell(s.0), 1 + extra(s.2, least_a));
            self.price(i, 0.0);
            if spent[i] == 0 || c < spent[i] {
                (spent[i], back[i]) = (c, (i as u32, 26 + k as u8));
                open.push(Reverse((c + left(self, self.middle(i)), i)));
            }
        }
        let mut looked = 0;
        let mut best: Option<(u64, usize, usize)> = None;
        while let Some(Reverse((f, i))) = open.pop() {
            if best.is_some_and(|b| f >= b.0) {
                break;
            }
            let (here, c) = (self.middle(i), spent[i]);
            if f > c + left(self, here) {
                continue;
            }
            let at = self.place(i);
            looked += 1;
            if let Some((_, most)) = down {
                if at[1] + 1 == self.n[1] || most.is_none() && self.taken(i + self.n[0]) {
                    best = Some((f, i, 0));
                    break;
                }
                // Too far round, or not to be found.
                if most.is_some_and(|m| f > m || looked > 30_000) {
                    break;
                }
            }
            let came = back[i].1 as usize;
            let came = if came < 26 { dirs[came].1 } else { starts[came - 26].1 };
            for (k, g) in goals.iter().enumerate().filter(|(k, _)| ends[*k] == i) {
                let sum = c + extra(g.2, least_b) + turn(came, -g.1);
                if best.is_none_or(|b| sum < b.0) {
                    best = Some((sum, i, k));
                }
            }
            for (k, (d, v, l, half)) in dirs.iter().enumerate() {
                let to = [0, 1, 2].map(|a| at[a] as i32 + d[a]);
                if (0..3).any(|a| to[a] < 0 || to[a] >= self.n[a] as i32) {
                    continue;
                }
                let j = to[0] as usize + self.n[0] * (to[1] as usize + self.n[1] * to[2] as usize);
                let mut next = c + turn(came, *v) + self.price(j, *l);
                if spent[j] != 0 && next >= spent[j] {
                    continue;
                }
                let p = here + *v * *l;
                if thin && self.cost[j] != TAKEN && self.off[i].max(self.off[j]) < self.want + *half && self.around.near(here.midpoint(p), self.want, self.tall, |_| true).is_some() {
                    next += (*l * UNIT) as u64 * IN_THE_WAY;
                    if spent[j] != 0 && next >= spent[j] {
                        continue;
                    }
                }
                (spent[j], back[j]) = (next, (i as u32, k as u8));
                // (reckoned from its middle as when its turn comes: from `p` it can be a hair more, and it would be left out)
                open.push(Reverse((next + left(self, self.middle(j)), j)));
            }
        }
        let Some((cost, mut i, to)) = best else { return Found { from: 0, to: 0, cells: Vec::new(), cost: u64::MAX } };
        let mut cells = vec![i];
        while back[i].1 < 26 {
            i = back[i].0 as usize;
            cells.push(i);
        }
        cells.reverse();
        Found { from: back[i].1 as usize - 26, to, cells, cost }
    }

    /// Straight stretches in place of the cells' zigzag wherever they cost no more, but by way of the two
    /// points where it comes to lie and leaves again.
    fn straighten(&mut self, points: &[Vec3], rests: [usize; 2]) -> Vec<Vec3> {
        let corner = (6.0 * UNIT * UNIT) as u64;
        let (mut best, mut from) = (vec![(0u64, 0usize); points.len()], 0);
        for j in 1..points.len() {
            best[j].0 = u64::MAX;
            for i in j.saturating_sub(90).max(from)..j {
                let (a, b) = (points[i], points[j]);
                let n = (a.distance(b) / (self.cell * 0.5)).ceil().max(1.0);
                let l = a.distance(b) / n;
                let mut c = best[i].0 + corner;
                for k in 0..n as usize {
                    c += self.price(self.cell(a.lerp(b, (k as f32 + 0.5) / n)), l);
                    if c >= best[j].0 {
                        break;
                    }
                }
                if c < best[j].0 {
                    best[j] = (c, i);
                }
            }
            if rests.contains(&j) {
                from = j;
            }
        }
        let (mut out, mut i) = (vec![points[points.len() - 1]], points.len() - 1);
        while i > 0 {
            i = best[i].1;
            out.push(points[i]);
        }
        out.reverse();
        out
    }

    /// Rounds the corners off the way a stiff cable does, coarse first and then finer, and keeps it clear
    /// of what is beside it. `bend` is the radius of the tightest bend it may make.
    fn round_off(&self, route: &Route, bend: f32, coarse: bool) -> Vec<Vec3> {
        let near = |p: Vec3| self.around.near(p, self.want, self.tall, |_| true);
        let mut line = route.line.clone();
        for (step, times) in [(16.0, 40), (8.0, 60), (4.0, 40), (3.0, 25)] {
            if step > 8.0 && !coarse {
                continue;
            }
            line = even(&line, step);
            let (n, h) = (line.len(), flex::length(&line, false) / (line.len() - 1) as f32);
            let [a, b] = route.leads.map(|l| ((l / h) as usize).max(1));
            let b = n - 1 - b;
            // Straight out of both sockets, however long the pieces are.
            for (end, next, i) in [(0, 1, 1..a + 1), (route.line.len() - 1, route.line.len() - 2, b..n - 1)] {
                let (p, d) = (route.line[end], (route.line[next] - route.line[end]).normalize_or_zero() * h);
                i.for_each(|i| line[i] = p + d * if end == 0 { i } else { n - 1 - i } as f32);
            }
            for round in 0..times {
                for k in a + 1..b {
                    // To and fro, so that it leans to neither end.
                    let i = if round % 2 == 0 { k } else { a + b - k };
                    let p = line[i];
                    let straight = (line[i - 1] + line[i + 1]) * (2.0 / 3.0) - (line[i - 2] + line[i + 2]) / 6.0;
                    let mut q = p + (straight - p) * 0.6;
                    if self.falls {
                        // Its weight, as far as that bends it: a stretch that hangs straight down stays as it is.
                        // It counts less the shorter the pieces are.
                        let along = (line[i + 1] - line[i - 1]).normalize_or_zero();
                        q += (Vec3::Y - along * along.y) * (0.2 * (step / 8.0f32).powi(4).min(1.0));
                    }
                    // Within half a turn behind a plug no sharper from the piece before it than it may: it
                    // kinked there.
                    let (before, last) = if round % 2 == 0 { (line[i - 2], line[i - 1]) } else { (line[i + 2], line[i + 1]) };
                    let (from, to) = ((last - before).normalize_or_zero(), q - last);
                    let most = to.length() / bend;
                    if (k - a) as f32 * h < 3.2 * bend && from.angle_between(to) > most {
                        let aside = (to - from * to.dot(from)).normalize_or(from.any_orthonormal_vector());
                        q = last + (from * most.cos() + aside * most.sin()) * to.length();
                    }
                    q.y = q.y.min(self.floor.max(p.y));
                    if let Some((d, x)) = near(q) {
                        let was = near(p).map_or(self.want, |n| n.0);
                        // Where there is no clear way it goes straight through.
                        if route.clear || was > self.want - 3.0 {
                            let off = ((q - x) * Vec3::new(1.0, self.tall, 1.0)).normalize_or(-Vec3::Y);
                            q += off * Vec3::new(1.0, 1.0 / self.tall, 1.0) * (self.want - d);
                            q.y = q.y.min(self.floor.max(p.y));
                            if near(q).map_or(self.want, |n| n.0) + 0.01 < was {
                                continue;
                            }
                        }
                    }
                    line[i] = q;
                }
            }
            // Rounding off lifted it a little: the whole curve goes down onto what it lies on.
            if let Some((t, level)) = route.down.filter(|_| a + 1 < b) {
                let k = ((t * (n - 1) as f32).round() as usize).clamp(a + 1, b - 1);
                let gap = level - line[k].y;
                for i in a + 1..b {
                    let t = if i < k { (i - a) as f32 / (k - a) as f32 } else { (b - i) as f32 / (b - k) as f32 };
                    line[i].y = (line[i].y + gap * t * t * (3.0 - 2.0 * t)).min(level.max(line[i].y));
                }
            }
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Editor;
    use crate::ldraw::{Conn, Library};

    /// How far a point is from a face, worked out exactly: the tests don't trust the points of `skin`.
    fn from_face(p: Vec3, t: &[Vec3; 3]) -> f32 {
        let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
        if n != Vec3::ZERO && (0..3).all(|e| (t[(e + 1) % 3] - t[e]).cross(p - t[e]).dot(n) >= 0.0) {
            return (p - t[0]).dot(n).abs();
        }
        (0..3).map(|e| {
            let (a, b) = (t[e], t[(e + 1) % 3]);
            p.distance(a.lerp(b, ((p - a).dot(b - a) / (b - a).length_squared().max(1e-9)).clamp(0.0, 1.0)))
        }).fold(f32::MAX, f32::min)
    }

    fn from_part(p: Vec3, g: &PartGeom, m: &Mat4) -> f32 {
        let p = m.inverse().transform_point3(p);
        g.tris.iter().map(|t| from_face(p, &t.0)).fold(f32::MAX, f32::min)
    }

    fn block(x: f32, y: f32, z: f32) -> String {
        let q = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| format!("4 16 {}\n", [a, b, c, d].concat().iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" "));
        let mut out = String::new();
        for s in [-1.0, 1.0] {
            out += &q([s * x, -y, -z], [s * x, y, -z], [s * x, y, z], [s * x, -y, z]);
            out += &q([-x, s * y, -z], [x, s * y, -z], [x, s * y, z], [-x, s * y, z]);
            out += &q([-x, -y, s * z], [x, -y, s * z], [x, y, s * z], [-x, y, s * z]);
        }
        out
    }

    /// Two modules 300 apart that look at each other, each with an RJ11 socket 40 above the ground, and
    /// whatever `more` puts between them.
    fn model(more: &[(&str, String, Vec3)]) -> (Editor, usize, usize) {
        let mut ed = Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.lib.put_virtual("module.dat", format!("0 module\n0 !BC_CONN Rj11 20 0 0 1 0 0\n{}", block(20.0, 40.0, 30.0)).into_bytes());
        for (name, body, _) in more {
            ed.lib.put_virtual(name, format!("0 {name}\n{body}").into_bytes());
        }
        let one = ed.add_part("module.dat", Mat4::from_translation(Vec3::new(-170.0, -40.0, 0.0)), 15);
        let two = ed.add_part("module.dat", Mat4::from_translation(Vec3::new(170.0, -40.0, 0.0)) * Mat4::from_rotation_y(std::f32::consts::PI), 15);
        for (name, _, at) in more {
            ed.add_part(name, Mat4::from_translation(*at), 15);
        }
        (ed, one, two)
    }

    fn socket(ed: &mut Editor, line: usize) -> (usize, Conn) {
        let i = ed.instances.iter().find(|i| i.line == line).cloned().unwrap();
        (line, crate::ldraw::world_conns(&mut ed.lib, &i)[0])
    }

    /// Lays an RJ11 cable between the two modules: its line in the model and how it lies.
    fn run(ed: &mut Editor, one: usize, two: usize, falls: bool) -> (usize, FlexSpec, Vec<Vec3>) {
        let (a, b) = (socket(ed, one), socket(ed, two));
        let s = ed.flex_spec(FlexKind::parse("rj11").unwrap(), a, b, 0.25).unwrap();
        let line = ed.add_flexible(&FlexSpec { falls, ..s }, 0);
        let (s, way) = lies(ed, line);
        (line, s, way)
    }

    fn lies(ed: &Editor, line: usize) -> (FlexSpec, Vec<Vec3>) {
        let p = ed.doc.part(line).unwrap();
        flex::laid(&p.name, &String::from_utf8(ed.lib.read_file(&p.name).unwrap()).unwrap(), &p.m).unwrap()
    }

    /// Cables ran straight through whatever stood between their sockets.
    #[test]
    fn a_cable_goes_round_a_wall_between_its_sockets() {
        let wall = ("wall.dat", block(10.0, 60.0, 80.0), Vec3::new(0.0, -60.0, 0.0));
        let (mut ed, one, two) = model(&[wall]);
        let (line, s, way) = run(&mut ed, one, two, false);
        assert!(!s.falls && ed.in_the_way(line).is_empty(), "{}", ed.status);
        let (g, m) = (ed.lib.part("wall.dat"), Mat4::from_translation(Vec3::new(0.0, -60.0, 0.0)));
        let near = way.iter().map(|p| from_part(*p, &g, &m)).fold(f32::MAX, f32::min);
        assert!(near >= s.kind.half_wide(), "{near} from the wall");
        // It still leaves both sockets straight and bends like a cable.
        let n = way.len();
        assert!(way[0].distance(Vec3::new(-142.0, -40.0, 0.0)) < 0.01 && way[n - 1].distance(Vec3::new(142.0, -40.0, 0.0)) < 0.01, "{} {}", way[0], way[n - 1]);
        assert!((way[1] - way[0]).normalize().x > 0.999 && (way[n - 2] - way[n - 1]).normalize().x < -0.999);
        assert!(tightest(&way).0 > 3.0 * s.kind.radius(), "a bend of {:?} in {way:.0?}", tightest(&way));
        assert!(way.iter().all(|p| p.y < 0.0 - s.kind.half_high() + 0.01), "it stays above the ground");
        // The same again gives the same.
        let name = ed.doc.part(line).unwrap().name.clone();
        ed.undo();
        let again = run(&mut ed, one, two, false).0;
        assert_eq!(ed.doc.part(again).unwrap().name, name);
    }

    /// The window stood still for up to 0.2 s after a part with a cable on it was let go.
    #[test]
    fn the_window_goes_on_while_a_cable_finds_its_way() {
        let wall = || ("wall.dat", block(10.0, 60.0, 80.0), Vec3::new(0.0, -60.0, 0.0));
        let build = || {
            let (mut ed, one, two) = model(&[wall()]);
            let line = run(&mut ed, one, two, false).0;
            (ed, line, two)
        };
        let shift = |ed: &mut Editor, two: usize, z: f32| {
            ed.push_undo();
            ed.doc.part_mut(two).unwrap().m.w_axis.z += z;
            ed.changed();
        };
        let at = |ed: &Editor, line: usize| (ed.doc.part(line).unwrap().name.clone(), ed.doc.part(line).unwrap().m);
        let (mut waits, line, two) = build();
        let first = at(&waits, line);
        shift(&mut waits, two, 60.0);
        let want = at(&waits, line);
        assert!(want != first && waits.tools.laying.is_none(), "without a window it is laid at once");

        let (mut ed, ..) = build();
        ed.tools.lay_aside = true;
        shift(&mut ed, two, 60.0);
        assert_eq!(at(&ed, line), first, "the cable comes later");
        let edits = ed.edits;
        while ed.tools.laying.is_some() {
            ed.take_laid(false);
        }
        assert!(at(&ed, line) == want && ed.edits > edits && ed.instances.iter().any(|i| i.name == want.0), "it lies as it does when one waits for it");
        assert_eq!(ed.lib.read_file(&want.0), waits.lib.read_file(&want.0));
        // One step back takes both back, and what is done meanwhile waits for the cable.
        ed.undo();
        assert_eq!((at(&ed, line), ed.undo.len()), (first.clone(), waits.undo.len() - 1));
        shift(&mut ed, two, 60.0);
        ed.undo();
        assert!(ed.tools.laying.is_none() && at(&ed, line) == first);
        ed.redo();
        assert_eq!(at(&ed, line), want, "the step has the cable's new way in it");
        shift(&mut ed, two, -60.0);
        shift(&mut ed, two, 60.0);
        ed.take_laid(true);
        assert_eq!(at(&ed, line), want);
        // Another model: the way isn't wanted any more.
        shift(&mut ed, two, 20.0);
        ed.set_doc(crate::ldraw::Document::new_empty("Untitled"), None, None, "Untitled".into());
        assert!(ed.tools.laying.is_none());
    }

    /// With nothing in between a cable is what it always was, to the byte.
    #[test]
    fn a_cable_with_a_clear_way_stays_as_it_was() {
        let (mut ed, one, two) = model(&[("far.dat", block(10.0, 60.0, 80.0), Vec3::new(0.0, -60.0, 300.0))]);
        let (line, s, way) = run(&mut ed, one, two, false);
        let (name, bytes, _) = flex::part_file(&s);
        assert_eq!(ed.doc.part(line).unwrap().name, name);
        assert!(ed.lib.read_file(&name).unwrap() == bytes && !String::from_utf8(bytes).unwrap().contains("!BC_LAID"));
        assert!(way.iter().zip(flex::centre_line(&s)).all(|(p, q)| p.distance(q) < 0.01));
    }

    /// A place that was reached a hair dearer than reckoned was thrown away, and now and then the end with it: then
    /// there was no way at all, and BrickCraft fell over.
    #[test]
    fn there_is_always_a_way() {
        let kind = FlexKind::parse("rj11").unwrap();
        let mut none = vec![];
        for k in 0..6000 {
            let f = |m: f32| (k as f32 * m).sin();
            let a = Vec3::new(f(1.37), f(2.11), f(0.73)) * 170.0;
            let b = a + Vec3::new(f(3.31), f(1.93), f(2.57)) * 45.0;
            let s = FlexSpec { kind, a, da: Vec3::X, b, db: Vec3::X, slack: 0.1, ra: 0.0, rb: 0.0, ua: Vec3::Y, ub: Vec3::Y, falls: false };
            let room = box_of([a, b].into_iter(), 25.0);
            let around = Around::new(std::iter::empty(), &room);
            let mut search = Search::new(&s, &around, room, 400.0, AIR);
            // (as in a large model: cells whose middles are no even numbers)
            search.cell = 5.909_459;
            let way = search.way(&[(a, Vec3::X, 0.0)], To::Ends(&[(b, Vec3::X, 0.0)]));
            none.extend(way.cells.is_empty().then_some(k));
        }
        assert!(none.is_empty(), "{} of 6000 found none: {none:?}", none.len());
    }

    /// In a picture the cables can fall while the model keeps its own.
    #[test]
    fn cables_fall_in_a_picture_only() {
        let (mut ed, one, two) = model(&[]);
        let (line, before, _) = run(&mut ed, one, two, false);
        let parts = ed.visible_instances();
        let k = parts.iter().position(|i| i.line == line).unwrap();
        let mut shown = |cables_fall| {
            let got = ed.fallen(parts.clone(), &crate::pathtrace::Settings { cables_fall, ..Default::default() });
            assert!(got.iter().zip(&parts).enumerate().all(|(n, (a, b))| n == k || a.name == b.name && a.m == b.m), "only the cable is another one");
            let (s, way) = ed.laid(&got[k]).unwrap();
            assert!(s.a.distance(before.a) < 0.01 && s.b.distance(before.b) < 0.01, "still connected");
            (s, way.iter().map(|p| p.y).fold(f32::MIN, f32::max))
        };
        let ((up, high), (down, low)) = (shown(false), shown(true));
        assert!(!up.falls && high < -20.0, "it hung at {high} before");
        assert!(down.falls && (low + down.kind.half_high()).abs() < 0.3, "its lowest point is at {low}");
        assert!(ed.visible_instances().iter().zip(&parts).all(|(a, b)| a.name == b.name), "the model has its own cable still");
    }

    /// A socket shut in on all sides: the cable still comes, and what it goes through is named.
    #[test]
    fn a_shut_in_socket_says_what_is_in_the_way() {
        let (mut ed, one, two) = model(&[("shell.dat", block(60.0, 80.0, 80.0), Vec3::new(170.0, -40.0, 0.0))]);
        let shell = ed.instances.iter().find(|i| i.name == "shell.dat").unwrap().line;
        let (line, _, way) = run(&mut ed, one, two, false);
        assert_eq!(ed.in_the_way(line), [shell], "{}", ed.status);
        assert!(way[way.len() - 1].distance(Vec3::new(142.0, -40.0, 0.0)) < 0.01);
        assert!(ed.status.contains(crate::i18n::t("no clear way")), "{}", ed.status);
    }

    /// It hangs down from both plugs and lies on the ground between them, not over it and not in it.
    #[test]
    fn a_falling_cable_lies_on_the_ground() {
        let post = ("post.dat", block(15.0, 50.0, 15.0), Vec3::new(0.0, -50.0, 0.0));
        let (mut ed, one, two) = model(&[post]);
        let (line, s, way) = run(&mut ed, one, two, true);
        assert!(s.falls && ed.in_the_way(line).is_empty(), "{}", ed.status);
        let n = way.len();
        assert!(way[0].distance(Vec3::new(-142.0, -40.0, 0.0)) < 0.01 && way[n - 1].distance(Vec3::new(142.0, -40.0, 0.0)) < 0.01);
        let lying = way.iter().filter(|p| (p.y + s.kind.half_high()).abs() < 0.05).count();
        assert!(lying > n / 3 && way.iter().all(|p| p.y < 0.05 - s.kind.half_high()), "{lying} of {n} on the ground");
        assert!(tightest(&way).0 > 3.0 * s.kind.radius(), "a bend of {:?} in {way:.0?}", tightest(&way));
        // The part itself touches the ground and doesn't go under it: it lies flat.
        let p = ed.doc.part(line).unwrap().clone();
        let low = ed.lib.part(&p.name).bbox().transformed(&p.m).max.y;
        // (It is drawn with ten corners, none of them right at the bottom.)
        assert!(low < 0.01 && low > -0.3, "its lowest point is at {low}");
        // Round the post, with room beside it.
        let (g, m) = (ed.lib.part("post.dat"), Mat4::from_translation(Vec3::new(0.0, -50.0, 0.0)));
        let near = way.iter().map(|p| from_part(*p, &g, &m)).fold(f32::MAX, f32::min);
        assert!(near >= s.kind.half_wide(), "{near} from the post");
    }

    /// Between two ends high up and close together it only sagged a little and stayed in the air.
    #[test]
    fn a_falling_cable_comes_down_from_high_ends() {
        let (mut ed, ..) = model(&[("post.dat", block(10.0, 100.0, 10.0), Vec3::new(500.0, -100.0, 0.0))]);
        let two = [-90.0, 90.0].map(|x| ed.add_part("module.dat", at(x, -240.0, 600.0) * Mat4::from_rotation_y(if x > 0.0 { std::f32::consts::PI } else { 0.0 }), 15));
        for slack in [0.0, 0.25, 1.0] {
            let (a, b) = (socket(&mut ed, two[0]), socket(&mut ed, two[1]));
            let s = ed.flex_spec(FlexKind::parse("rj11").unwrap(), a, b, slack).unwrap();
            let line = ed.add_flexible(&FlexSpec { falls: true, ..s }, 0);
            let (_, way) = lies(&ed, line);
            let lying = way.iter().filter(|p| (p.y + s.kind.half_high()).abs() < 0.3).count();
            assert!(lying >= 3 && ed.in_the_way(line).is_empty(), "slack {slack}: {lying} on the ground, the lowest at {}", way.iter().map(|p| p.y).fold(f32::MIN, f32::max));
            assert!(flex::length(&way, false) < 900.0 && tightest(&way).0 > 3.0 * s.kind.radius(), "slack {slack}: {:.0} long, a bend of {:?}", flex::length(&way, false), tightest(&way));
            ed.undo();
        }
    }

    /// On a baseplate or a table the ground is out of reach: it lies on that, not in it and not over it.
    #[test]
    fn a_falling_cable_rests_on_what_is_below() {
        let (mut ed, ..) = model(&[("base.dat", block(500.0, 4.0, 500.0), Vec3::new(0.0, 4.0, 3000.0))]);
        for (x, y, lift) in [(170.0, -40.0, "low"), (90.0, -240.0, "high")] {
            let two = [-x, x].map(|x: f32| ed.add_part("module.dat", at(x, y, 3000.0) * Mat4::from_rotation_y(if x > 0.0 { std::f32::consts::PI } else { 0.0 }), 15));
            let (line, s, way) = run(&mut ed, two[0], two[1], true);
            // The underside of the cable over the base, whose top is at 0.
            let under = way.iter().map(|p| p.y + s.kind.half_high()).collect::<Vec<_>>();
            let lying = under.iter().filter(|y| (-2.0..=0.0).contains(*y)).count();
            assert!(under.iter().all(|y| *y <= 0.0) && ed.in_the_way(line).is_empty(), "{lift}: {}", ed.status);
            assert!(lying > 5, "{lift}: {lying} of {} on the base, the lowest {:?} over it", way.len(), under.iter().copied().fold(f32::MIN, f32::max));
            for _ in 0..3 {
                ed.undo();
            }
        }
    }

    /// A hose bends the way a cable does: round the wall, and off a stud upwards, not down through its brick.
    #[test]
    fn a_hose_and_a_string_go_round_too() {
        for (kind, falls) in [(FlexKind::Hose, false), (FlexKind::String, false), (FlexKind::Cable, true), (FlexKind::String, true)] {
            let wall = ("wall.dat", block(10.0, 90.0, 80.0), Vec3::new(0.0, -90.0, 0.0));
            let (mut ed, ..) = model(&[wall]);
            ed.lib.put_virtual("brick.dat", format!("0 brick\n0 !BC_CONN Stud 0 -12 0 0 -1 0\n{}", block(20.0, 12.0, 20.0)).into_bytes());
            let on = [-80.0, 80.0].map(|x| ed.add_part("brick.dat", Mat4::from_translation(Vec3::new(x, if x < 0.0 { -100.0 } else { -12.0 }, 0.0)), 4));
            let (a, b) = (socket(&mut ed, on[0]), socket(&mut ed, on[1]));
            let s = ed.flex_spec(kind, a, b, 0.25).unwrap();
            let line = ed.add_flexible(&FlexSpec { falls, ..s }, 4);
            assert!(ed.in_the_way(line).is_empty(), "{kind:?}: {}", ed.status);
            let (t, way) = lies(&ed, line);
            assert!((t.kind, t.falls) == (kind, falls) && t.a.distance(s.a) < 0.01 && t.b.distance(s.b) < 0.01);
            assert!((way[1] - way[0]).normalize().y < -0.9 && (way[way.len() - 2] - way[way.len() - 1]).normalize().y < -0.9, "{kind:?}");
            for i in ed.instances.clone().iter().filter(|i| i.line != line) {
                let g = ed.lib.part(&i.name);
                let near = way[4..way.len() - 4].iter().map(|p| from_part(*p, &g, &i.m)).fold(f32::MAX, f32::min);
                assert!(near >= kind.radius(), "{kind:?}: {near} from {}", i.name);
            }
        }
    }

    /// What was asked for and how the cable lies come back from the file; the lines older versions read
    /// are still there.
    #[test]
    fn how_a_cable_was_laid_comes_back() {
        let (mut ed, one, two) = model(&[("wall.dat", block(10.0, 60.0, 80.0), Vec3::new(0.0, -60.0, 0.0))]);
        for falls in [false, true] {
            let (line, s, way) = run(&mut ed, one, two, falls);
            let p = ed.doc.part(line).unwrap().clone();
            let text = String::from_utf8(ed.lib.read_file(&p.name).unwrap()).unwrap();
            let old = flex::cable_spec(&p.name, &text, &p.m).unwrap();
            assert!(old.a.distance(s.a) < 1e-3 && old.b.distance(s.b) < 1e-3 && old.slack == 0.25);
            let numbers = text.lines().find_map(|l| l.strip_prefix("0 !BC_CABLE ")).unwrap().split_whitespace().count();
            assert_eq!(numbers, 16, "older versions take no other number");
            assert!(text.lines().all(|l| l.len() < 250), "some programs cut long lines");
            assert_eq!(s.falls, falls);
            // The wires are drawn along the line that comes back.
            let g = ed.lib.part(&p.name);
            let mid = way[way.len() / 2];
            let near = g.tris.iter().flat_map(|t| t.0).map(|v| p.m.transform_point3(v).distance(mid)).fold(f32::MAX, f32::min);
            assert!((s.kind.radius() - 0.3..s.kind.half_wide() + 2.0).contains(&near), "{near}");
            ed.undo();
        }
    }

    fn at(x: f32, y: f32, z: f32) -> Mat4 {
        Mat4::from_translation(Vec3::new(x, y, z))
    }

    fn name(ed: &Editor, line: usize) -> String {
        ed.doc.part(line).unwrap().name.clone()
    }

    /// A part put, or moved, into a cable moves it aside within the same undo step, and it goes back when
    /// the part goes away again. A cable elsewhere stays exactly as it was.
    #[test]
    fn a_part_put_into_a_cable_moves_it_aside() {
        let (mut ed, one, two) = model(&[("wall.dat", block(10.0, 60.0, 80.0), Vec3::new(0.0, -60.0, 900.0))]);
        let wall = ed.instances.iter().find(|i| i.name == "wall.dat").unwrap().line;
        let pair = [-170.0, 170.0].map(|x| ed.add_part("module.dat", at(x, -40.0, 400.0) * Mat4::from_rotation_y(if x > 0.0 { std::f32::consts::PI } else { 0.0 }), 15));
        let (near, far) = (run(&mut ed, one, two, false).0, run(&mut ed, pair[0], pair[1], false).0);
        let (before, elsewhere) = (name(&ed, near), name(&ed, far));
        let steps = ed.undo.len();
        let second = ed.add_part("wall.dat", at(0.0, -60.0, 0.0), 15);
        let aside = name(&ed, near);
        assert!(aside != before && name(&ed, far) == elsewhere && ed.undo.len() == steps + 1);
        assert!(ed.in_the_way(near).is_empty());
        ed.undo();
        assert_eq!((name(&ed, near), ed.undo.len()), (before.clone(), steps));
        ed.redo();
        assert_eq!(name(&ed, near), aside);
        ed.selection = vec![second];
        ed.delete_selection();
        assert_eq!((name(&ed, near), name(&ed, far)), (before.clone(), elsewhere));
        // The other wall is moved into the way.
        ed.selection = vec![wall];
        ed.transform_selection(at(0.0, 0.0, -100.0));
        assert_eq!(name(&ed, near), before, "it is still far away");
        ed.selection = vec![wall];
        ed.transform_selection(at(0.0, 0.0, -800.0));
        assert_eq!(name(&ed, near), aside, "the same wall at the same place");
        ed.undo();
        assert_eq!(name(&ed, near), before);
    }

    /// A falling cable keeps falling when a module it is plugged into moves, when the model stands on
    /// something lower, and after it was saved and opened.
    #[test]
    fn a_falling_cable_goes_on_falling() {
        let (mut ed, one, two) = model(&[]);
        let line = run(&mut ed, one, two, true).0;
        let low = |ed: &mut Editor| {
            let p = ed.doc.part(line).unwrap().clone();
            ed.lib.part(&p.name).bbox().transformed(&p.m).max.y
        };
        let on = |low: f32, ground: f32| low < ground + 0.01 && low > ground - 0.3;
        assert!(on(low(&mut ed), 0.0));
        ed.selection = vec![two];
        ed.transform_selection(at(40.0, 0.0, 90.0));
        let (s, way) = lies(&ed, line);
        assert!(s.falls && way[way.len() - 1].distance(Vec3::new(182.0, -40.0, 90.0)) < 0.01 && on(low(&mut ed), 0.0), "{s:?}");
        // A foot 30 lower than the rest: the ground is there now.
        ed.lib.put_virtual("foot.dat", format!("0 foot\n{}", block(10.0, 15.0, 10.0)).into_bytes());
        ed.add_part("foot.dat", at(-170.0, 15.0, 0.0), 15);
        assert!(on(low(&mut ed), 30.0), "it lies at {}", low(&mut ed));
        // With the foot hidden the workplane is higher, but the foot still stands where it did.
        let lying = name(&ed, line);
        let parts: Vec<usize> = ed.instances.iter().map(|i| i.line).filter(|l| *l != line).collect();
        let foot = parts[parts.len() - 1];
        ed.set_hidden(&[foot], true);
        let far = ed.add_part("foot.dat", at(0.0, -15.0, 900.0), 15);
        assert_eq!(name(&ed, line), lying, "nothing touched it");
        // With nothing but the cable shown it took its own lowest point for the ground.
        ed.set_hidden(&[&parts[..], &[far]].concat(), true);
        ed.lay_again(&[line], None, Some(false));
        ed.lay_again(&[line], None, Some(true));
        assert!(on(low(&mut ed), 30.0), "it lies at {}", low(&mut ed));
        ed.show_all();
        let file = std::env::temp_dir().join(format!("bc-falling-{}.ldr", std::process::id()));
        ed.save_to(&file).unwrap();
        let mut back = Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        for n in ["module.dat", "foot.dat"] {
            back.lib.put_virtual(n, ed.lib.read_file(n).unwrap());
        }
        back.load_file(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        for n in ["module.dat", "foot.dat"] {
            back.lib.put_virtual(n, ed.lib.read_file(n).unwrap());
        }
        back.refresh();
        let there = back.instances.iter().find(|i| flex::is_flex(&i.name)).unwrap().line;
        assert_eq!((name(&back, there), lies(&back, there).0.falls), (name(&ed, line), true));
        let module = back.instances.iter().rev().find(|i| i.name == "module.dat").unwrap().line;
        back.selection = vec![module];
        back.transform_selection(at(0.0, 0.0, 50.0));
        let (s, way) = lies(&back, there);
        assert!(s.falls && way.iter().map(|p| p.y).fold(f32::MIN, f32::max) > 26.9, "{s:?}");
    }

    /// Cables of older models are laid again with one button, and one undo brings them all back. Then and
    /// back gives the same cable as before.
    #[test]
    fn lay_again_switches_cables_in_one_step() {
        let (mut ed, one, two) = model(&[("wall.dat", block(10.0, 60.0, 80.0), Vec3::new(0.0, -60.0, 0.0))]);
        let pair = [-170.0, 170.0].map(|x| ed.add_part("module.dat", at(x, -40.0, 400.0) * Mat4::from_rotation_y(if x > 0.0 { std::f32::consts::PI } else { 0.0 }), 15));
        // The way an older version put it there: straight through the wall.
        let (a, b) = (socket(&mut ed, one), socket(&mut ed, two));
        let s = ed.flex_spec(FlexKind::parse("rj11").unwrap(), a, b, 0.25).unwrap();
        let (file, bytes, _) = flex::part_file(&s);
        ed.lib.custom.insert(file.clone(), bytes);
        let near = ed.add_part(&file, Mat4::from_translation(s.a), 0);
        let far = run(&mut ed, pair[0], pair[1], false).0;
        let wall = ed.instances.iter().find(|i| i.name == "wall.dat").unwrap().line;
        assert_eq!(ed.in_the_way(near), [wall]);
        let (names, steps) = ([name(&ed, near), name(&ed, far)], ed.undo.len());
        // Nothing flexible is selected: all of them.
        assert_eq!(ed.lay_again(&[wall], Some(0.25), Some(false)), [near, far]);
        assert!(ed.in_the_way(near).is_empty() && name(&ed, far) == names[1] && ed.undo.len() == steps + 1);
        let round = name(&ed, near);
        ed.lay_again(&[], Some(0.25), Some(true));
        assert!([near, far].iter().all(|l| lies(&ed, *l).0.falls) && ed.undo.len() == steps + 2);
        ed.lay_again(&[near], None, Some(false));
        assert!(name(&ed, near) == round && lies(&ed, far).0.falls, "only the selected one, and as it was");
        ed.lay_again(&[near], None, Some(false));
        assert_eq!(ed.undo.len(), steps + 3, "nothing changed, nothing to undo");
        for _ in 0..3 {
            ed.undo();
        }
        assert_eq!([name(&ed, near), name(&ed, far)], names);
    }

    /// Only cables with plugs went along when what they are connected to moved; a hose stayed behind.
    #[test]
    fn a_hose_follows_its_brick() {
        let (mut ed, ..) = model(&[]);
        ed.lib.put_virtual("brick.dat", format!("0 brick\n0 !BC_CONN Stud 0 -12 0 0 -1 0\n{}", block(20.0, 12.0, 20.0)).into_bytes());
        for (kind, falls, z) in [(FlexKind::Hose, false, 200.0), (FlexKind::String, true, 400.0)] {
            let on = [-80.0, 80.0].map(|x| ed.add_part("brick.dat", at(x, -12.0, z), 4));
            let (a, b) = (socket(&mut ed, on[0]), socket(&mut ed, on[1]));
            let s = ed.flex_spec(kind, a, b, 0.25).unwrap();
            let line = ed.add_flexible(&FlexSpec { falls, ..s }, 4);
            let before = name(&ed, line);
            ed.selection = vec![on[1]];
            ed.transform_selection(at(60.0, -48.0, 0.0));
            let (t, way) = lies(&ed, line);
            let end = Vec3::new(140.0, -72.0, z);
            assert!(t.falls == falls && t.b.distance(end) < 0.01 && way[way.len() - 1].distance(end) < 0.01 && t.a.distance(s.a) < 0.01, "{kind:?}: {t:?}");
            ed.undo();
            assert_eq!(name(&ed, line), before);
        }
    }

    /// For every cable in the models of a folder: how many parts it cuts into, worked out exactly from their
    /// faces, before and after it is laid again, and how long that took. The new models go into `laid` there.
    /// `BC_MODELS=<folder>`, then this test with `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn cables_in_models() {
        let folder = std::path::PathBuf::from(std::env::var("BC_MODELS").unwrap());
        std::fs::create_dir_all(folder.join("laid")).unwrap();
        let mut files: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "io")).collect();
        files.sort();
        // The parts some strand of the cable is really inside of, but for the first bit out of its own.
        let cut = |ed: &mut Editor, line: usize| -> Vec<String> {
            let (s, way) = lies(ed, line);
            let (r, n) = (s.kind.radius(), way.len());
            let ends = [s.a, s.b];
            let strands = flex::strands(&s, &way);
            let mut out = Vec::new();
            for i in ed.instances.clone().iter().filter(|i| i.line != line) {
                let g = ed.lib.part(&i.name);
                let own = g.conns.iter().map(|c| i.m.transform_point3(c.pos)).any(|c| ends.iter().any(|e| e.distance(c) < 0.5));
                let b = g.bbox().transformed(&i.m);
                let back = i.m.inverse();
                let hit = strands.iter().any(|p| p.windows(2).enumerate().any(|(k, w)| {
                    let gone = (flex::length(&way[..=k], false), flex::length(&way[k..], false));
                    if gone.0.min(gone.1) < if own || flex::is_flex(&i.name) { 25.0 } else { 0.0 } || k + 1 >= n {
                        return false;
                    }
                    (0..3).map(|t| w[0].lerp(w[1], t as f32 / 3.0)).filter(|p| p.cmpge(b.min - r).all() && p.cmple(b.max + r).all()).any(|p| {
                        let p = back.transform_point3(p);
                        g.tris.iter().any(|t| from_face(p, &t.0) < r - 0.5)
                    })
                }));
                if hit {
                    out.push(ed.lib.description(&i.name));
                }
            }
            out
        };
        for file in files {
            for falls in [false, true] {
                let mut ed = Editor::new(Library::new(crate::ldraw::find_ldraw_dir(None, true)), None, crate::creator::Creator::new(None, None));
                ed.load_file(&file).unwrap();
                println!("{} ({} parts), {}", file.file_name().unwrap().to_string_lossy(), ed.instances.len(), if falls { "falling" } else { "a clear way" });
                let all = ed.instances.clone();
                for k in ed.flexible(&all) {
                    let line = all[k].line;
                    let (name, was) = (ed.lib.description(&all[k].name), cut(&mut ed, line));
                    let start = std::time::Instant::now();
                    ed.lay_again(&[line], None, Some(falls));
                    let first = start.elapsed();
                    let (now, told) = (cut(&mut ed, line), ed.in_the_way(line).len());
                    let (s, way) = lies(&ed, line);
                    let others: Vec<_> = ed.instances.iter().filter(|i| i.line != line).cloned().collect();
                    let ground = ed.cable_ground();
                    let start = std::time::Instant::now();
                    ed.lay(&s, &others, ground);
                    println!("  {name}: cut {} before, {} now ({told} told){}; {:.0} LDU, lowest {:.1}, tightest bend {:.0} at {:.0}; {} ms, again {} ms", was.len(), now.len(), if now.is_empty() { String::new() } else { format!(" {now:?}") }, flex::length(&way, false), way.iter().map(|p| p.y).fold(f32::MIN, f32::max), tightest(&way).0, tightest(&way).1, first.as_millis(), start.elapsed().as_millis());
                }
                let to = folder.join("laid").join(format!("{}-{}.io", file.file_stem().unwrap().to_string_lossy().replace(' ', "-"), if falls { "falls" } else { "clear" }));
                ed.save_to(&to).unwrap();
            }
        }
    }
}
