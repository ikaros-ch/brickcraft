//! Holding R, or the upper button of a controller, takes the car back in time: along the way it came, as fast or as slowly
//! as it drove there, with all that it pushed and broke. What fell off flies back on. Once the button is let go the car
//! stands there on its wheels, whole, and drives on.

use super::floor::Fallen;
use super::*;
use crate::motion::machines::State;
use crate::motion::things::{Place, Thing};
use glam::Quat;
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

/// How long it has to be held for that (seconds). A shorter press puts the car on its wheels where it is.
const HOLD: f64 = 0.25;
/// How often it is kept where everything is, for how long, and of how many bodies altogether.
const EVERY: f64 = 1.0 / 30.0;
const LONG: f64 = 120.0;
const MOST: usize = 1_000_000;
/// Time goes back faster and faster, at most so many times as fast as it went by.
const FASTEST: f64 = 6.0;
/// Of the time that the car is stuck on the spot only so much is kept (seconds).
const STUCK: f64 = 1.0;

type Spot = (Vec3, Quat);

fn spot(p: &Place) -> Spot {
    (p.0.as_vec3(), p.1.as_quat())
}

/// How far something has to move (LDU) or turn (degrees) not to be on the same spot any more: the car, and the things.
const STIRS: [[f32; 2]; 2] = [[4.0, 3.0], [0.5, 0.5]];

/// Between two places, and whether they are as good as the same.
fn between(a: &Spot, b: &Spot, part: f32) -> Place {
    (a.0.lerp(b.0, part).as_dvec3(), a.1.slerp(b.1, part).as_dquat().normalize())
}

fn same(a: &Spot, b: &Spot, [far, turned]: [f32; 2]) -> bool {
    a.0.distance_squared(b.0) < far * far && a.1.dot(b.1).abs() > (turned.to_radians() / 2.0).cos()
}

/// How the things lay: where each was that can be pushed, which of them were broken, and what had come off them and the
/// car.
struct Lie {
    at: Vec<Spot>,
    gone: Vec<usize>,
    loose: Vec<u32>,
    /// How far each machine had got.
    machines: Vec<State>,
}

impl Lie {
    fn same(&self, o: &Lie) -> bool {
        self.gone == o.gone && self.loose == o.loose && self.machines == o.machines && self.at.len() == o.at.len() && self.at.iter().zip(&o.at).all(|(a, b)| same(a, b, STIRS[1]))
    }
}

struct Moment {
    /// The seconds driven until then.
    when: f64,
    /// Where each body of the car was, and which of its shapes it had (0: whole).
    car: Vec<Spot>,
    shape: u32,
    /// How the things lay, and how often they had been put somewhere by hand before.
    things: Arc<Lie>,
    laid: u32,
    lap: track::Lap,
}

/// The car without some of its parts.
struct Shape {
    id: u32,
    car: Car,
    controls: Vec<Control>,
    lost: Vec<usize>,
}

/// Where the car has been.
#[derive(Default)]
pub struct Trail {
    all: VecDeque<Moment>,
    /// How long ago the last of them was.
    due: f64,
    laid: u32,
    /// Where the car and the things have been for how long.
    spot: Option<(Vec<Spot>, Arc<Lie>)>,
    stuck: f64,
    /// The shapes it has had, which it has now, and all that has come off.
    shapes: Vec<Shape>,
    pub(super) shape: u32,
    loose: Vec<(Fallen, Thing)>,
    /// When there are more of those, what nothing goes back to any more is forgotten.
    most: usize,
    /// How long the button has been held, and which moment the car has gone back to.
    held: Option<f64>,
    at: Option<f64>,
}

impl Trail {
    /// The things on the floor are others now, or lie elsewhere: they no longer go back with the car.
    pub fn laid(&mut self) {
        self.laid += 1;
    }

    /// The car was put elsewhere: there is no way back.
    pub fn forget(&mut self) {
        *self = Trail { laid: self.laid, held: self.held, ..Trail::default() };
    }

    /// What came off lies there now, so that it can be found again.
    pub(super) fn fell(&mut self, f: &Fallen, t: &Thing) {
        self.loose.push((f.clone(), t.clone()));
    }

    /// The seconds driven until now.
    pub(super) fn now(&self) -> f64 {
        self.all.back().map_or(0.0, |m| m.when) + self.due
    }

    /// Whether the button for it is held.
    pub(super) fn holds(&self) -> bool {
        self.held.is_some()
    }

    /// The shape that the car has once it loses parts the next time.
    pub(super) fn next_shape(&self) -> u32 {
        self.shapes.last().map_or(1, |s| s.id + 1)
    }

    /// While it goes back: how many seconds are left.
    pub fn left(&self) -> Option<f64> {
        Some((self.at? - self.all.front()?.when).max(0.0))
    }
}

impl Play {
    /// The car has lost parts: it has another shape from now on.
    pub(super) fn reshaped(&mut self) {
        let Some(c) = &self.car else { return };
        let id = self.trail.next_shape();
        let mut car = c.clone();
        car.world = Default::default();
        self.trail.shapes.push(Shape { id, car, controls: self.controls.clone(), lost: self.lost.clone() });
        self.trail.shape = id;
    }

    /// Keeps where everything is, `dt` seconds after it was last asked to.
    pub(super) fn remember(&mut self, dt: f64) {
        let Some(c) = &self.car else { return };
        let t = &mut self.trail;
        t.due += dt;
        if t.due < EVERY - 1e-6 {
            return;
        }
        let car: Vec<Spot> = c.stand().iter().map(spot).collect();
        let w = &c.world.things;
        // (when two play the things stay as they lie, whoever goes back)
        let (alone, laid) = if self.mate.is_none() { (true, t.laid) } else { (false, u32::MAX) };
        let lie = || Lie { at: w.iter().filter(|x| !x.fixed).map(|x| spot(&x.at)).collect(), gone: (0..w.len()).filter(|k| w[*k].gone).collect(), loose: self.ground.fallen.iter().map(|f| f.id).collect(), machines: c.world.machines.iter().map(|m| m.state).collect() };
        let lie = if alone { lie() } else { Lie { at: vec![], gone: vec![], loose: vec![], machines: vec![] } };
        let last = t.all.back();
        let lie = last.filter(|m| m.laid == laid && m.things.same(&lie)).map_or_else(|| Arc::new(lie), |m| m.things.clone());
        // (a wheel that only spins is on the spot too)
        let [far, turned] = STIRS[0];
        let on = |(was, things): &(Vec<Spot>, Arc<Lie>)| was.len() == car.len() && same(&was[0], &car[0], [far, turned]) && was.iter().zip(&car).all(|(a, b)| same(a, b, [far, 360.0])) && (Arc::ptr_eq(things, &lie) || things.same(&lie));
        if t.spot.as_ref().is_some_and(on) {
            t.stuck += t.due;
            if t.stuck > STUCK {
                t.due = 0.0;
                return;
            }
        } else {
            (t.spot, t.stuck) = (Some((car.clone(), lie.clone())), 0.0);
        }
        let when = last.map_or(0.0, |m| m.when + t.due);
        let most = (MOST / (car.len() + lie.at.len()).max(1)).max(100);
        t.all.push_back(Moment { when, car, shape: t.shape, things: lie, laid, lap: self.race.lap() });
        while t.all.len() > most || t.all[0].when < when - LONG {
            t.all.pop_front();
        }
        t.due = 0.0;
        if t.loose.len() > t.most.max(600) || t.shapes.len() > 40 {
            let (all, now) = (&t.all, t.shape);
            let used: HashSet<u32> = all.iter().flat_map(|m| &m.things.loose).copied().collect();
            t.loose.retain(|l| used.contains(&l.0.id));
            t.shapes.retain(|s| s.id == now || all.iter().any(|m| m.shape == s.id));
            t.most = t.loose.len() * 2;
        }
    }

    /// The button has been held for `dt` seconds more, or isn't held. Whether time stands still or goes back now.
    pub fn hold_back(&mut self, held: bool, dt: f64) -> bool {
        if !held {
            if self.trail.held.take().is_some() {
                self.let_go();
            }
            return false;
        }
        let long = self.trail.held.map_or(0.0, |h| h + dt);
        self.trail.held = Some(long);
        if long >= HOLD {
            self.go_back(dt * (1.0 + long - HOLD).min(FASTEST));
        }
        true
    }

    /// Back to where it was so many seconds of driving ago, on its wheels.
    pub fn rewind(&mut self, seconds: f64) {
        self.go_back(seconds);
        self.let_go();
    }

    fn go_back(&mut self, by: f64) {
        let t = &mut self.trail;
        let (Some(first), Some(last)) = (t.all.front(), t.all.back()) else { return };
        let at = (t.at.unwrap_or(last.when + t.due) - by.max(0.0)).max(first.when);
        t.at = Some(at);
        let k = t.all.partition_point(|m| m.when <= at).max(1);
        let a = &t.all[k - 1];
        let b = t.all.get(k).unwrap_or(a);
        let part = ((at - a.when) / (b.when - a.when).max(1e-9)).clamp(0.0, 1.0) as f32;
        let mix = |a: &[Spot], b: &[Spot]| -> Vec<Place> { a.iter().zip(b).map(|(a, b)| between(a, b, part)).collect() };
        // (nothing is between a car with all its parts and one without some)
        let car = mix(&a.car, if b.shape == a.shape { &b.car } else { &a.car });
        let alike = b.laid == a.laid && (&b.things.gone, &b.things.loose) == (&a.things.gone, &a.things.loose);
        let things = (a.laid == t.laid).then(|| (a.things.clone(), mix(&a.things.at, if alike { &b.things.at } else { &a.things.at })));
        let (shape, lap) = (a.shape, a.lap);
        self.shape_as(shape);
        if let Some((l, at)) = things {
            self.lie_as(&l, &at);
        }
        self.car.iter_mut().for_each(|c| c.stand_as(&car));
        self.count_up();
        self.race.back(&lap);
        self.skids.back(at);
    }

    /// Gives the car the shape that it had.
    fn shape_as(&mut self, id: u32) {
        if id == self.trail.shape {
            return;
        }
        let Some(s) = self.trail.shapes.iter().find(|s| s.id == id) else { return self.mend() };
        let (mut car, mut controls, lost) = (s.car.clone(), s.controls.clone(), s.lost.clone());
        let Some(now) = self.car.take() else { return };
        car.world = now.world.clone();
        let before = std::mem::take(&mut self.controls);
        keep_keys(&before, &mut controls);
        self.whole.get_or_insert((now, before));
        (self.car, self.controls, self.lost, self.web) = (Some(car), controls, lost, None);
        (self.open, self.pointed, self.asks) = (None, None, None);
        self.trail.shape = id;
        if self.mate.is_some() {
            // (what has come off since then is on it again)
            let who = self.who;
            self.sweep(|f| f.of.is_none() && f.who == who && f.shape > id);
        }
        self.made += 1;
    }

    /// Lays everything as it lay.
    fn lie_as(&mut self, l: &Lie, at: &[Place]) {
        let Some(c) = &mut self.car else { return };
        let (g, w) = (&mut self.ground, &mut c.world);
        if g.fallen.iter().map(|f| f.id).ne(l.loose.iter().copied()) {
            let own = |f: &[Fallen]| f.iter().filter(|f| f.own()).map(|f| f.id).collect::<Vec<_>>();
            let was = own(&g.fallen);
            w.things.truncate(w.things.len() - g.fallen.len());
            let found = l.loose.iter().filter_map(|id| self.trail.loose.iter().find(|x| x.0.id == *id)).cloned();
            let (fallen, things): (Vec<Fallen>, Vec<Thing>) = found.unzip();
            w.things.extend(things);
            g.fallen = fallen;
            // (only what is drawn in a way of its own has to be sent to the graphics card)
            self.made += u64::from(own(&g.fallen) != was);
        }
        for (k, t) in w.things.iter_mut().enumerate() {
            t.gone = l.gone.contains(&k);
        }
        w.lie(at);
        w.machines_as(&l.machines);
    }

    /// It stands where it is now, or where it has gone back to, and what came after that is forgotten.
    fn let_go(&mut self) {
        if let Some(at) = self.trail.at.take() {
            let t = &mut self.trail;
            let k = t.all.partition_point(|m| m.when <= at).max(1);
            t.all.truncate(k);
            (t.due, t.spot, t.stuck) = (0.0, None, 0.0);
            self.car.iter_mut().for_each(|c| c.world.stir());
        }
        self.upright();
    }
}

/// The same motors have the keys that they have now.
pub(super) fn keep_keys(now: &[Control], then: &mut [Control]) {
    for c in then {
        if let Some(n) = now.iter().find(|n| (n.part, n.side) == (c.part, c.side)) {
            (c.own, c.by, c.spots, c.line) = (n.own.clone(), n.by.clone(), n.spots.clone(), n.line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{opened, playing};
    use super::*;
    use crate::motion::drive::tests::{model, robot};
    use crate::play::floor::{Do, Item, Kind as Sort, Owner};

    const FRAME: f64 = 1.0 / 60.0;

    fn at(p: &Play) -> DVec3 {
        p.car.as_ref().unwrap().weight().1
    }

    fn go(ed: &mut Editor, w: &Wish, seconds: f64) {
        (0..(seconds / FRAME).round() as usize).for_each(|_| _ = ed.drive_on(FRAME, w));
    }

    fn hold(p: &mut Play, seconds: f64) {
        (0..(seconds / FRAME).round() as usize).for_each(|_| _ = p.hold_back(true, FRAME));
    }

    fn ahead() -> Wish {
        Wish { ahead: 1.0, ..Wish::default() }
    }

    #[test]
    fn held_it_goes_back_the_way_it_came_and_stands_there() {
        let mut ed = playing(robot());
        let start = at(ed.play());
        // Ahead, round a bend and ahead again: where it was all the time.
        let mut way = vec![start];
        for (w, n) in [(ahead(), 60), (Wish { right: 1.0, ..Wish::default() }, 30), (ahead(), 90)] {
            for _ in 0..n {
                ed.drive_on(FRAME, &w);
                way.push(at(ed.play()));
            }
        }
        let p = ed.play();
        let end = at(p);
        assert!(end.distance(start) > 300.0, "{}", end.distance(start));
        // (how far from the line that it drove along)
        let near = |p: DVec3| {
            let to = |w: &[DVec3]| w[0].lerp(w[1], ((p - w[0]).dot(w[1] - w[0]) / (w[1] - w[0]).length_squared().max(1e-9)).clamp(0.0, 1.0)).distance(p);
            way.windows(2).map(to).fold(f64::MAX, f64::min)
        };
        let (mut far, mut last) = (0.0f64, end);
        for _ in 0..75 {
            p.hold_back(true, FRAME);
            (far, last) = (far.max(near(at(p))), at(p));
        }
        assert!(far < 0.5, "it leaves the way it came: {far}");
        assert!(end.distance(last) > 100.0 && start.distance(last) > 20.0, "{} {}", end.distance(last), start.distance(last));
        // Let go it stands there.
        assert!(!p.hold_back(false, FRAME));
        let c = p.car.as_ref().unwrap();
        let level = |a: DVec3, b: DVec3| (a - b).with_y(0.0).length();
        assert!(level(at(p), last) < 4.0 && c.stands() && c.speed().abs() < 0.01, "{} {}", level(at(p), last), c.speed());
        // Once more goes back farther, to where it began and no farther.
        hold(p, 6.0);
        assert!(p.trail.left() == Some(0.0) && level(at(p), start) < 4.0, "{}", level(at(p), start));
        p.hold_back(false, FRAME);
        go(&mut ed, &ahead(), 1.0);
        assert!(at(ed.play()).distance(start) > 100.0, "it drives on from there");
    }

    /// Drives along, and tells how far off (seconds, LDU) the car is after it was held for so long from where it was then.
    fn off(ed: &mut Editor, drive: &[(Wish, f64)], held: f64) -> f64 {
        let mut way = vec![at(ed.play())];
        for (w, seconds) in drive {
            for _ in 0..(seconds / FRAME).round() as usize {
                ed.drive_on(FRAME, w);
                way.push(at(ed.play()));
            }
        }
        // (faster and faster after a moment, as is said above)
        let mut back = 0.0;
        for k in 1..=(held / FRAME).round() as usize {
            let long = (k - 1) as f64 * FRAME;
            back += if long < HOLD { 0.0 } else { FRAME * (1.0 + long - HOLD).min(FASTEST) };
            ed.play().hold_back(true, FRAME);
        }
        let then = way[((way.len() - 1) as f64 - back / FRAME).round().max(0.0) as usize];
        at(ed.play()).distance(then)
    }

    #[test]
    fn it_goes_back_as_long_as_it_took() {
        // As fast as it can go, then so slowly that it hardly moves (a stud a second), and fast again.
        let gentle = |ahead: f64| Wish { ahead, ..Wish::default() };
        for (seconds, held) in [(1.0, 1.0), (4.0, 1.2), (4.0, 2.5), (9.0, 3.0)] {
            let mut ed = playing(model(40));
            let far = off(&mut ed, &[(gentle(1.0), 1.0), (gentle(0.05), seconds), (gentle(1.0), 0.5)], held);
            assert!(far < 25.0, "after {seconds} s, held for {held} s: {far}");
        }
        // Time stands still at once, before it goes back.
        let mut ed = playing(model(40));
        assert!(off(&mut ed, &[(ahead(), 2.0)], 0.2) < 0.01);
    }

    #[test]
    fn a_short_press_only_puts_it_on_its_wheels() {
        let mut ed = playing(robot());
        go(&mut ed, &ahead(), 1.5);
        let p = ed.play();
        let was = at(p);
        assert!(p.hold_back(true, FRAME) && p.hold_back(true, 0.1));
        p.hold_back(false, FRAME);
        assert!((at(p) - was).with_y(0.0).length() < 4.0 && p.car.as_ref().unwrap().speed().abs() < 0.01);
        // Nothing driven yet, or put back to the start: there is nothing to go back to.
        p.restart();
        let was = at(p);
        hold(p, 1.0);
        p.hold_back(false, FRAME);
        assert!((at(p) - was).length() < 4.0 && p.trail.left().is_none());
    }

    #[test]
    fn a_long_time_on_one_spot_is_gone_through_quickly() {
        let mut ed = playing(model(40));
        go(&mut ed, &ahead(), 1.0);
        let long = |ed: &mut Editor| ed.play().trail.all.back().unwrap().when;
        go(&mut ed, &Wish { brake: true, ..Wish::default() }, 1.0);
        let was = long(&mut ed);
        go(&mut ed, &Wish { brake: true, ..Wish::default() }, 5.0);
        assert!(long(&mut ed) - was < STUCK + 0.1, "{}", long(&mut ed) - was);
        // Nor is more kept than for so long.
        for m in &mut ed.play().trail.all {
            m.when -= LONG;
        }
        go(&mut ed, &ahead(), 0.2);
        let t = &ed.play().trail.all;
        assert!(t.back().unwrap().when - t[0].when <= LONG && t.len() < 100, "{}", t.len());
    }

    #[test]
    fn what_it_pushed_goes_back_too_unless_it_was_moved_by_hand() {
        let mut ed = opened();
        let at = ed.play().spot(200.0, 0.0, 0.0).0;
        ed.floor(Do::Put(Box::new(Item { at, ..Item::new(Sort::Cone, 0) }))).unwrap();
        let cone = |ed: &mut Editor| ed.play().middle(Owner::Item(0));
        let was = cone(&mut ed);
        go(&mut ed, &ahead(), 3.0);
        let pushed = cone(&mut ed);
        assert!((pushed[0] - was[0]).hypot(pushed[1] - was[1]) > 20.0, "{pushed:?} {was:?}");
        let p = ed.play();
        hold(p, 5.0);
        p.hold_back(false, FRAME);
        let back = cone(&mut ed);
        assert!((back[0] - was[0]).hypot(back[1] - was[1]) < 2.0, "{back:?} {was:?}");
        // Where a hand has put it, it stays.
        go(&mut ed, &ahead(), 1.0);
        let p = ed.play();
        let aside = p.spot(100.0, 600.0, 0.0).0;
        assert!(p.move_to(Owner::Item(0), aside));
        let put = p.middle(Owner::Item(0));
        hold(p, 5.0);
        p.hold_back(false, FRAME);
        let now = cone(&mut ed);
        assert!((now[0] - put[0]).hypot(now[1] - put[1]) < 2.0, "{now:?} {put:?}");
    }

    #[test]
    fn a_crash_is_undone() {
        let (lib, mut parts, weights) = model(40);
        parts.push(crate::motion::tests::at("mast", 0.0, -40.0, 0.0, 0.0));
        let mut ed = playing((lib, parts, weights));
        let start = at(ed.play());
        ed.floor(Do::Add(Sort::Wall)).unwrap();
        let p = ed.play();
        p.move_to(p.ground.picked.unwrap(), p.spot(700.0, 0.0, 0.0).0);
        (p.power, p.brittle) = (5.0, true);
        let bodies = p.car.as_ref().unwrap().bodies();
        go(&mut ed, &ahead(), 3.0);
        let p = ed.play();
        assert!(p.lost.len() == 1 && p.whole.is_some());
        // The mast flies back to where it broke off, and then it is on the car again.
        let mast = |p: &Play| p.car.as_ref().unwrap().world.things.last().unwrap().at.0;
        let (lies, things) = (mast(p), p.car.as_ref().unwrap().world.things.len());
        let mut near = f64::MAX;
        for _ in 0..600 {
            p.hold_back(true, FRAME);
            if p.lost.is_empty() {
                break;
            }
            near = mast(p).distance(at(p));
        }
        assert!(lies.distance(at(p)) > near + 60.0 && near < 140.0, "{lies} {near}");
        assert!(p.lost.is_empty() && p.whole.is_none());
        assert!(p.car.as_ref().unwrap().world.things.len() == things - 1 && p.car.as_ref().unwrap().bodies() == bodies);
        hold(p, 5.0);
        p.hold_back(false, FRAME);
        assert!((at(p) - start).with_y(0.0).length() < 4.0 && p.car.as_ref().unwrap().stands(), "{} {start}", at(p));
        // And again, the same way.
        go(&mut ed, &ahead(), 3.0);
        assert_eq!(ed.play().lost.len(), 1);
        // Put together by hand in between, it is broken again for as long as it was then. Let go it is whole.
        let p = ed.play();
        p.upright();
        assert!(p.lost.is_empty());
        go(&mut ed, &Wish { ahead: -1.0, ..Wish::default() }, 1.0);
        let p = ed.play();
        let broken = (0..300).any(|_| {
            p.hold_back(true, FRAME);
            p.lost.len() == 1
        });
        p.hold_back(false, FRAME);
        assert!(broken && p.lost.is_empty() && p.whole.is_none() && p.car.as_ref().unwrap().stands());
        assert!(p.car.as_ref().unwrap().world.things.len() == things - 1 && p.ground.fallen.is_empty());
    }

    #[test]
    fn the_clock_of_a_track_goes_back_too() {
        let mut ed = opened();
        ed.floor(Do::Track(0)).unwrap();
        ed.play().power = 2.0;
        for _ in 0..600 {
            ed.drive_on(FRAME, &ahead());
            if ed.play().race.since.is_some() {
                break;
            }
        }
        go(&mut ed, &ahead(), 0.5);
        let p = ed.play();
        let (now, next) = (p.race.now().expect("it is past the line"), p.race.next);
        // A little: the lap goes on from there, but it can't be the best one any more.
        hold(p, 0.45);
        p.hold_back(false, FRAME);
        let back = now - p.race.now().unwrap();
        assert!(p.race.next == next && p.race.again && (0.1..0.3).contains(&back), "{back}");
        // To before the line: that lap was never begun, until the line is passed again.
        hold(p, 5.0);
        p.hold_back(false, FRAME);
        assert!(p.race.since.is_none() && p.race.says().is_none() && !p.race.again);
        for _ in 0..600 {
            ed.drive_on(FRAME, &ahead());
        }
        assert!(ed.play().race.since.is_some() && ed.play().race.laps.is_empty());
    }
}
