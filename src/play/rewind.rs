//! Holding R, or the upper button of a controller, takes the car back along the way it came, and all that it pushed
//! goes back with it. Once that is let go the car stands there on its wheels, whole, and drives on.

use super::*;
use crate::motion::things::Place;
use glam::Quat;
use std::collections::VecDeque;
use std::sync::Arc;

/// How long it has to be held for that (seconds). A shorter press puts the car on its wheels where it is.
const HOLD: f64 = 0.25;
/// How often it is kept where everything is, for how long, and of how many bodies altogether.
const EVERY: f64 = 1.0 / 30.0;
const LONG: f64 = 120.0;
const MOST: usize = 1_000_000;
/// It goes back faster and faster, at most so many times as fast as it was driven.
const FASTEST: f64 = 6.0;

type Spot = (Vec3, Quat);

fn spot(p: &Place) -> Spot {
    (p.0.as_vec3(), p.1.as_quat())
}

/// How far something has to move (LDU) or turn (degrees) to count, the car and the things: one that is stuck and shakes
/// on the spot doesn't have to go through all of that again.
const STIRS: [[f32; 2]; 2] = [[4.0, 3.0], [0.5, 0.5]];

/// Between two places, and whether they are as good as the same.
fn between(a: &Spot, b: &Spot, part: f32) -> Place {
    (a.0.lerp(b.0, part).as_dvec3(), a.1.slerp(b.1, part).as_dquat().normalize())
}

fn same(a: &Spot, b: &Spot, [far, turned]: [f32; 2]) -> bool {
    a.0.distance_squared(b.0) < far * far && a.1.dot(b.1).abs() > (turned.to_radians() / 2.0).cos()
}

struct Moment {
    /// The seconds driven until then, without those in which nothing moved.
    when: f64,
    /// Where each body of the car was; only the first one's place while parts of it were missing.
    car: Vec<Spot>,
    /// Where the loose things were, and how often they had been put somewhere by hand before.
    things: Arc<Vec<Spot>>,
    laid: u32,
    lap: track::Lap,
}

/// Where the car has been.
#[derive(Default)]
pub struct Trail {
    all: VecDeque<Moment>,
    /// How long ago the last of them was.
    due: f64,
    laid: u32,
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
        self.all.clear();
        (self.due, self.at) = (0.0, None);
    }

    /// While it goes back: how many seconds are left.
    pub fn left(&self) -> Option<f64> {
        Some(self.at? - self.all.front()?.when)
    }
}

impl Play {
    /// Keeps where everything is, `dt` seconds after it was last asked to.
    pub(super) fn remember(&mut self, dt: f64) {
        let Some(c) = &self.car else { return };
        let t = &mut self.trail;
        t.due += dt;
        if t.due < EVERY - 1e-6 {
            return;
        }
        let car: Vec<Spot> = match &self.whole {
            Some((whole, _)) => vec![spot(&c.stands_for(whole))],
            None => c.stand().iter().map(spot).collect(),
        };
        let last = t.all.back();
        let loose = &c.world.things[..c.world.things.len() - self.ground.fallen.len()];
        let lie = last.filter(|m| m.laid == t.laid && m.things.len() == loose.len() && m.things.iter().zip(loose).all(|(a, b)| same(a, &spot(&b.at), STIRS[1])));
        let lie = lie.map(|m| m.things.clone());
        // (a wheel that only spins doesn't count)
        let [far, turned] = STIRS[0];
        let stood = |m: &Moment| m.car.len() == car.len() && same(&m.car[0], &car[0], [far, turned]) && m.car.iter().zip(&car).all(|(a, b)| same(a, b, [far, 360.0]));
        if lie.is_some() && last.is_some_and(stood) {
            t.due = EVERY;
            return;
        }
        let when = last.map_or(0.0, |m| m.when + t.due.min(0.1));
        let things = lie.unwrap_or_else(|| Arc::new(loose.iter().map(|x| spot(&x.at)).collect()));
        let most = (MOST / car.len().max(1)).max(100);
        t.all.push_back(Moment { when, car, things, laid: t.laid, lap: self.race.lap() });
        while t.all.len() > most || t.all[0].when < when - LONG {
            t.all.pop_front();
        }
        t.due = 0.0;
    }

    /// The button has been held for `dt` seconds more, or isn't held. Whether the car goes back now.
    pub fn hold_back(&mut self, held: bool, dt: f64) -> bool {
        if !held {
            if self.trail.held.take().is_some() {
                self.let_go();
            }
            return false;
        }
        let long = self.trail.held.map_or(0.0, |h| h + dt);
        self.trail.held = Some(long);
        if long < HOLD {
            return false;
        }
        // (the clock of a track goes on: it isn't a way to a better time)
        if !self.paused {
            self.race.waits(dt);
        }
        self.go_back(dt * (1.0 + long - HOLD).min(FASTEST));
        true
    }

    /// Back to where it was so many seconds of driving ago, on its wheels.
    pub fn rewind(&mut self, seconds: f64) {
        self.go_back(seconds);
        self.let_go();
    }

    fn go_back(&mut self, by: f64) {
        if self.trail.at.is_none() {
            self.mend();
            self.trail.at = self.trail.all.back().map(|m| m.when);
        }
        let t = &mut self.trail;
        let (Some(at), Some(first), Some(c)) = (&mut t.at, t.all.front(), &mut self.car) else { return };
        *at = (*at - by.max(0.0)).max(first.when);
        let k = t.all.partition_point(|m| m.when <= *at).max(1);
        let a = &t.all[k - 1];
        let b = t.all.get(k).unwrap_or(a);
        let part = ((*at - a.when) / (b.when - a.when).max(1e-9)).clamp(0.0, 1.0) as f32;
        let mix = |a: &[Spot], b: &[Spot]| -> Vec<Place> {
            // (parts were missing in one of them)
            let b = if a.len() == b.len() { b } else { a };
            a.iter().zip(b).map(|(a, b)| between(a, b, part)).collect()
        };
        c.stand_as(&mix(&a.car, &b.car));
        if a.laid == t.laid {
            c.world.lie(&mix(&a.things, if b.laid == a.laid { &b.things } else { &a.things }));
        }
        self.race.back(&a.lap);
    }

    /// It stands where it is now, or where it has gone back to, and what came after that is forgotten.
    fn let_go(&mut self) {
        if let Some(at) = self.trail.at.take() {
            let k = self.trail.all.partition_point(|m| m.when <= at).max(1);
            self.trail.all.truncate(k);
            self.trail.due = 0.0;
            self.car.iter_mut().for_each(|c| c.world.stir());
        }
        self.upright();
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

    #[test]
    fn a_short_press_only_puts_it_on_its_wheels() {
        let mut ed = playing(robot());
        go(&mut ed, &ahead(), 1.5);
        let p = ed.play();
        let was = at(p);
        assert!(!p.hold_back(true, FRAME) && !p.hold_back(true, 0.1));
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
    fn standing_still_is_not_gone_through_again() {
        let mut ed = playing(model(40));
        go(&mut ed, &ahead(), 1.0);
        let long = |ed: &mut Editor| ed.play().trail.all.back().unwrap().when;
        go(&mut ed, &Wish { brake: true, ..Wish::default() }, 1.0);
        let was = long(&mut ed);
        go(&mut ed, &Wish { brake: true, ..Wish::default() }, 5.0);
        assert!(long(&mut ed) - was < 0.2, "{}", long(&mut ed) - was);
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
        assert!(p.lost.len() == 1 && p.whole.is_some() && p.trail.all.back().unwrap().car.len() == 1);
        // While it goes back it is whole, and so it stays.
        let (from, things) = (at(p), p.car.as_ref().unwrap().world.things.len());
        hold(p, 0.4);
        assert!(p.lost.is_empty() && p.whole.is_none() && at(p).distance(from) < 400.0, "{}", at(p).distance(from));
        assert!(p.car.as_ref().unwrap().world.things.len() == things - 1 && p.car.as_ref().unwrap().bodies() == bodies);
        hold(p, 5.0);
        p.hold_back(false, FRAME);
        assert!((at(p) - start).with_y(0.0).length() < 4.0 && p.car.as_ref().unwrap().stands(), "{} {start}", at(p));
        // And again, the same way.
        go(&mut ed, &ahead(), 3.0);
        assert_eq!(ed.play().lost.len(), 1);
    }

    #[test]
    fn going_back_on_a_track_costs_time_but_no_lap() {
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
        // A little: the lap goes on, and so does its clock.
        hold(p, 0.35);
        p.hold_back(false, FRAME);
        assert!(p.race.next == next && p.race.now().unwrap() > now + 0.05, "{:?} {now}", p.race.now());
        // To before the line: that lap was never begun, until the line is passed again.
        hold(p, 5.0);
        p.hold_back(false, FRAME);
        assert!(p.race.since.is_none() && p.race.says().is_none());
        for _ in 0..600 {
            ed.drive_on(FRAME, &ahead());
        }
        assert!(ed.play().race.since.is_some() && ed.play().race.laps.is_empty());
    }
}
