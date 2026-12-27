//! Two players: each has a car of their own in the same place, with their own keys, camera, lap clock and way back.
//!
//! `Play` is one player. When two play it also holds the other one (`mate`), and what both have in common, first of all the
//! things on the floor, is in the one that holds the other. `change_seats` turns that round, so that everything that can
//! be done with one player is done with the second in the same way.

use super::*;
use crate::render::Marks;

/// How much room is left between the cars when one is put beside the other.
const GAP: f64 = 40.0;
/// In how big steps that is found.
const STEP: f64 = 10.0;

/// The second car is the same, but what is most of one bright colour on it has another: so nobody mixes them up.
fn others(inst: &mut [crate::ldraw::Instance]) {
    const PLAIN: [u32; 11] = [0, 7, 8, 15, 16, 24, 71, 72, 151, 503, 47];
    const BLUES: [u32; 9] = [1, 9, 73, 89, 212, 272, 313, 321, 33];
    let mut count = std::collections::BTreeMap::<u32, usize>::new();
    inst.iter().filter(|i| !PLAIN.contains(&i.color)).for_each(|i| *count.entry(i.color).or_default() += 1);
    let Some(most) = count.iter().max_by_key(|c| c.1).map(|c| *c.0) else { return };
    let new = if BLUES.contains(&most) { 4 } else { 1 };
    inst.iter_mut().filter(|i| i.color == most).for_each(|i| i.color = new);
}

impl Play {
    /// A player without a car.
    pub(super) fn empty() -> Play {
        Play {
            key: String::new(),
            who: 0,
            mate: None,
            car: None,
            controls: vec![],
            drive: Drive::default(),
            ways: Default::default(),
            asks: None,
            quiet: None,
            before: Now::default(),
            open: None,
            pointed: None,
            teeth: Default::default(),
            trouble: vec![],
            needs_gear: false,
            drives: false,
            guessed: false,
            power: 1.0,
            flipped: false,
            paused: false,
            eye: Eye::Behind,
            show_middle: true,
            first: (DVec3::ZERO, DVec3::X),
            pedal: 0.0,
            wheel: 0.0,
            driven: false,
            going: false,
            rest: 0.0,
            turn: Vec2::ZERO,
            front: false,
            lift: 0.0,
            dist: 600.0,
            at: DVec3::ZERO,
            yaw: 0.0,
            face: None,
            held: DQuat::IDENTITY,
            sight: SIGHT,
            made: 1,
            ground: Default::default(),
            shown: None,
            far: None,
            glance: None,
            race: Default::default(),
            brittle: false,
            wires: None,
            wired: None,
            dead: vec![],
            sky: sky::Sky::Plain,
            web: None,
            whole: None,
            lost: vec![],
            fell: None,
            heard: None,
            trail: Default::default(),
            skids: Default::default(),
        }
    }

    /// Whether two play.
    pub fn two(&self) -> bool {
        self.mate.is_some()
    }

    /// Which of them this is: 0 or 1.
    pub fn who(&self) -> usize {
        self.who
    }

    /// The first player and the second, if there is one.
    pub fn players(&self) -> Vec<&Play> {
        let mut all: Vec<&Play> = std::iter::once(self).chain(self.mate.as_deref()).collect();
        all.sort_by_key(|p| p.who);
        all
    }

    /// The other player takes this one's place: what both have in common stays there.
    pub(super) fn change_seats(&mut self) {
        use std::mem::swap;
        let Some(mut o) = self.mate.take() else { return };
        swap(self, &mut *o);
        swap(&mut self.key, &mut o.key);
        swap(&mut self.trouble, &mut o.trouble);
        swap(&mut self.ground, &mut o.ground);
        swap(&mut self.guessed, &mut o.guessed);
        swap(&mut self.power, &mut o.power);
        swap(&mut self.paused, &mut o.paused);
        swap(&mut self.show_middle, &mut o.show_middle);
        swap(&mut self.brittle, &mut o.brittle);
        swap(&mut self.sky, &mut o.sky);
        if let (Some(a), Some(b)) = (&mut self.car, &mut o.car) {
            swap(&mut a.world, &mut b.world);
        }
        self.mate = Some(o);
    }

    /// Does this with the first player and then with the second.
    pub(super) fn each(&mut self, mut f: impl FnMut(&mut Play)) {
        for who in 0..2 {
            if self.who == who {
                f(self);
            } else if self.mate.is_some() {
                self.change_seats();
                f(self);
                self.change_seats();
            }
        }
    }

    /// One or two players. The second has the same car, beside the first one.
    pub fn two_players(&mut self, two: bool) {
        if self.who == 1 {
            self.change_seats();
        }
        if two == self.two() || self.car.is_none() {
            return;
        }
        // (the way back of one is not that of two: then nobody takes the things back in time)
        self.trail.forget();
        if !two {
            let who = 1;
            self.sweep(|f| f.of.is_none() && f.who == who);
            self.mate = None;
            self.assign();
            self.made += 1;
            return;
        }
        // (with all the parts that it has in the model)
        let (car, controls) = self.whole.as_ref().map_or((self.car.as_ref(), &self.controls), |w| (Some(&w.0), &w.1));
        let mut car = car.unwrap().clone();
        car.world = Default::default();
        car.repaint(others);
        let mut controls = controls.clone();
        controls.iter_mut().for_each(|c| (c.to, c.on, c.goal, c.was) = (0.0, 0.0, None, [false; 2]));
        self.mate = Some(Box::new(Play {
            who: 1,
            car: Some(car),
            controls,
            drive: self.drive.clone(),
            teeth: self.teeth.clone(),
            needs_gear: self.needs_gear,
            drives: self.drives,
            flipped: self.flipped,
            eye: self.eye,
            far: self.far,
            face: self.face.clone(),
            skids: skids::Skids::second(),
            ..Play::empty()
        }));
        self.tell_mate();
        self.change_seats();
        self.beside();
        self.first = self.car.as_ref().map_or(self.first, |c| (c.weight().1, c.heading()));
        self.settle();
        self.change_seats();
    }

    /// The other player's car has the same settings as this one's: which key does what for whom is in both.
    pub fn tell_mate(&mut self) {
        let Some(m) = &mut self.mate else { return };
        m.drive = self.drive.clone();
        let whole = m.whole.iter_mut().flat_map(|w| w.1.iter_mut());
        for c in m.controls.iter_mut().chain(whole) {
            if let Some(n) = self.controls.iter().find(|n| (n.part, n.side) == (c.part, c.side)) {
                (c.own, c.line) = (n.own.clone(), n.line);
            }
        }
        self.each(Play::assign);
    }

    /// Whether something was chosen for this player that the other one's car doesn't know yet.
    pub(super) fn knows_more(&self) -> bool {
        let Some(m) = &self.mate else { return false };
        let alike = |c: &Control| m.controls.iter().find(|o| (o.part, o.side) == (c.part, c.side)).is_none_or(|o| o.own == c.own);
        m.drive != self.drive || !self.controls.iter().all(alike)
    }

    /// Whether either player has this key for something.
    pub(super) fn taken(&self, i: Input) -> bool {
        self.players().iter().any(|p| p.uses(i))
    }

    /// Whether a car stands in something on the floor.
    pub fn in_the_way(&self) -> bool {
        let Some(c) = &self.car else { return false };
        c.in_the_way() || self.mate.as_ref().and_then(|m| m.car.as_ref()).is_some_and(|o| o.in_the_way_of(&c.world))
    }

    /// What was to be heard of both, and of a lap clock.
    pub fn hear_all(&mut self) -> (Option<crate::motion::heard::Heard>, Option<sound::Ring>) {
        let take = |p: &mut Play| (p.heard.take(), p.race.ring.take());
        let (mut heard, ring) = take(self);
        let (other, second) = self.mate.as_mut().map_or((None, None), |m| take(m));
        match (&mut heard, other) {
            (Some(all), Some(h)) => all.beside(h),
            (all @ None, Some(h)) => *all = Some(h),
            _ => {}
        }
        (heard, ring.or(second))
    }

    /// How far the other car is from where this one began: ahead and to the right (LDU), and which way it looks (degrees).
    pub fn other_gone(&self) -> Option<[f64; 3]> {
        let c = self.mate.as_ref()?.car.as_ref()?;
        let (way, now, d) = (self.first.1, c.heading(), c.weight().1 - self.first.0);
        let right = way.cross(DVec3::NEG_Y);
        Some([d.dot(way), d.dot(right), now.dot(right).atan2(now.dot(way)).to_degrees()])
    }

    /// How far the cars are from each other.
    pub fn apart(&self) -> Option<f64> {
        Some(self.car.as_ref()?.weight().1.distance(self.mate.as_ref()?.car.as_ref()?.weight().1))
    }

    /// Puts this car beside the other one, looking the same way.
    pub(super) fn beside(&mut self) {
        let Some(way) = self.mate.as_ref().and_then(|m| m.car.as_ref()).map(|c| c.heading()) else { return };
        self.room_beside(way, &[]);
    }

    /// If this car stands in the other one now, it goes beside it.
    pub(super) fn make_room(&mut self, gears: &[(usize, f64)]) {
        let (Some(c), Some(o)) = (&self.car, self.mate.as_ref().and_then(|m| m.car.as_ref())) else { return };
        if c.in_each_other(o) {
            self.room_beside(c.heading(), gears);
        }
    }

    fn room_beside(&mut self, looks: DVec3, gears: &[(usize, f64)]) {
        let Some(o) = self.mate.as_ref().and_then(|m| m.car.as_ref()).cloned() else { return };
        let (mid, way) = (o.weight().1, o.heading());
        let right = way.cross(DVec3::NEG_Y);
        let lay = |c: &mut Car, by: DVec3| c.put_with(mid + by, looks.x.atan2(looks.z) - c.ahead.x.atan2(c.ahead.z), gears);
        let put = |p: &mut Play, by: DVec3| p.again(|c| lay(c, by));
        // How far it must be moved that way until it is clear of the other car, wheels and all.
        put(self, DVec3::ZERO);
        let Some(c) = &self.car else { return };
        let (mut c, stood) = (c.clone(), c.stand());
        let mut far = |way: DVec3| {
            let clear = |k: &i32| {
                c.stand_as(&stood.iter().map(|p| (p.0 + way * STEP * *k as f64, p.1)).collect::<Vec<_>>());
                !c.in_each_other(&o)
            };
            STEP * (1..200).find(clear).unwrap_or(200) as f64 + GAP
        };
        let spots = [(right, far(right)), (-right, far(-right)), (-way, far(-way)), (way, far(way))];
        let spots = |k: f64| spots.map(|(w, d)| w * d * k);
        for by in (1..=5).flat_map(|k| spots(k as f64)) {
            // (looked at before it sinks onto its wheels: after that it would stand on top of what is in the way)
            lay(&mut c, by);
            if c.in_the_way() || c.in_each_other(&o) {
                continue;
            }
            put(self, by);
            if self.car.as_ref().is_some_and(|c| !c.in_the_way() && !c.in_each_other(&o)) {
                return;
            }
        }
        put(self, spots(1.0)[0]);
    }

    /// Changes whenever a car has other pieces.
    pub(super) fn made_all(&self) -> u64 {
        self.players().iter().fold(0, |a, p| a.wrapping_mul(1 << 24).wrapping_add(p.made))
    }

    /// The marks of all tyres.
    pub(super) fn lots(&self) -> impl Iterator<Item = &Marks> {
        self.players().into_iter().flat_map(|p| p.skids.lots())
    }
}

impl Editor {
    /// The other player is the one that `play` gives, until this is called again.
    pub fn change_seats(&mut self) {
        self.play.iter_mut().for_each(|p| p.change_seats());
    }

    /// The first (0) or the second player (1), if there are two, is the one that `play` gives from now on.
    pub fn take_seat(&mut self, who: usize) {
        self.play.iter_mut().filter(|p| p.who != who).for_each(|p| p.change_seats());
    }
}

#[cfg(test)]
mod tests {
    use super::super::floor::{Do, Item, Kind as Sort};
    use super::super::tests::{opened, playing};
    use super::*;
    use crate::motion::drive::tests::{model, robot, tank};

    const FRAME: f64 = 1.0 / 60.0;

    fn two(m: (crate::ldraw::Library, Vec<crate::ldraw::Instance>, crate::clutch::Weights)) -> Editor {
        let mut ed = playing(m);
        ed.play().two_players(true);
        ed
    }

    fn at(ed: &mut Editor) -> [DVec3; 2] {
        let v: Vec<DVec3> = ed.play().players().iter().map(|p| p.car.as_ref().unwrap().weight().1).collect();
        [v[0], v[1]]
    }

    fn go(ed: &mut Editor, w: [&Wish; 2], seconds: f64) {
        (0..(seconds / FRAME).round() as usize).for_each(|_| _ = ed.drive_both(FRAME, w));
    }

    fn ahead() -> Wish {
        Wish { ahead: 1.0, ..Wish::default() }
    }

    fn pressed(what: &str) -> Now {
        let mut n = Now::default();
        keys::list(what).into_iter().for_each(|i| n.add(i, 1.0));
        n
    }

    #[test]
    fn the_second_car_stands_beside_the_first() {
        for m in [model(40), robot(), tank()] {
            let mut ed = two(m);
            let p = ed.play();
            assert!(p.two() && p.who() == 0 && !p.in_the_way());
            assert!(!p.car.as_ref().unwrap().in_each_other(p.mate.as_ref().unwrap().car.as_ref().unwrap()));
            let (far, size) = (p.apart().unwrap(), p.car.as_ref().unwrap().size());
            assert!(far > 40.0 && far < size * 2.0 + 60.0, "{far} {size}");
            let ways: Vec<DVec3> = p.players().iter().map(|p| p.car.as_ref().unwrap().heading()).collect();
            assert!(ways[0].dot(ways[1]) > 0.99);
        }
    }

    /// A low thing where the second car would go: it stands beside that, not on top of it.
    #[test]
    fn the_second_car_is_not_put_onto_something() {
        for (sort, ahead) in [(Sort::Pallet, 0.0), (Sort::Brick, 0.0), (Sort::Brick, 30.0), (Sort::Bumps, 0.0)] {
            let mut ed = playing(robot());
            let p = ed.play();
            let alone = p.car.as_ref().unwrap().weight().1.y;
            let (at, turn) = p.spot(ahead, p.car.as_ref().unwrap().size() * 2.0, 0.0);
            ed.floor(Do::Put(Box::new(Item { at, turn, ..Item::new(sort, 0) }))).unwrap();
            ed.play().two_players(true);
            let p = ed.play();
            let o = p.mate.as_ref().unwrap().car.as_ref().unwrap();
            assert!((o.weight().1.y - alone).abs() < 1.0 && o.stands() && !o.in_the_way_of(&p.car.as_ref().unwrap().world), "{sort:?} {ahead} {alone} {}", o.weight().1);
        }
    }

    #[test]
    fn each_drives_with_their_own_keys() {
        let mut ed = two(robot());
        let start = at(&mut ed);
        let wishes = |ed: &mut Editor, n: &Now| {
            let one = ed.play().wish(n);
            ed.change_seats();
            let other = ed.play().wish(n);
            ed.change_seats();
            [one, other]
        };
        let [a, b] = wishes(&mut ed, &pressed("key:W"));
        assert_eq!((a.ahead, b.ahead), (1.0, 0.0));
        go(&mut ed, [&a, &b], 1.0);
        let now = at(&mut ed);
        assert!(now[0].distance(start[0]) > 50.0 && now[1].distance(start[1]) < 2.0, "{start:?} {now:?}");
        let [a, b] = wishes(&mut ed, &pressed("key:ArrowUp,key:ArrowRight"));
        assert_eq!([a.ahead, a.right, b.ahead, b.right], [0.0, 0.0, 1.0, 1.0]);
        go(&mut ed, [&a, &b], 1.0);
        assert!(at(&mut ed)[1].distance(start[1]) > 10.0);
        // Alone again the arrows are for the first one too.
        ed.play().two_players(false);
        assert!(!ed.play().two());
        assert_eq!(ed.play().wish(&pressed("key:ArrowUp")).ahead, 1.0);
    }

    #[test]
    fn seats_change_and_change_back() {
        let mut ed = two(robot());
        ed.floor(Do::Add(Sort::Cone)).unwrap();
        let was = at(&mut ed);
        ed.change_seats();
        let p = ed.play();
        assert_eq!((p.who(), p.ground.items.len(), p.car.as_ref().unwrap().world.things.len()), (1, 1, 1));
        assert_eq!(at(&mut ed), was);
        ed.change_seats();
        assert_eq!((ed.play().who(), at(&mut ed)), (0, was));
    }

    #[test]
    fn both_push_the_same_things_and_each_other() {
        let mut ed = two(model(40));
        ed.play().power = 3.0;
        // A ball before the second car.
        let c = ed.play().mate.as_ref().unwrap().car.as_ref().unwrap();
        let before = c.weight().1 + c.heading() * (c.size() + 60.0);
        ed.floor(Do::Put(Box::new(Item { at: [before.x, before.z], ..Item::new(Sort::Ball, 1) }))).unwrap();
        let ball = |ed: &mut Editor| ed.play().car.as_ref().unwrap().world.things[0].at.0;
        let was = ball(&mut ed);
        go(&mut ed, [&Wish::default(), &ahead()], 3.0);
        assert!(ball(&mut ed).distance(was) > 30.0);
        assert!(at(&mut ed)[0].distance(at(&mut ed)[1]) > 60.0);
        // It stands across the way of the first one now.
        let p = ed.play();
        p.restart();
        let (mid, way, size) = { let c = p.car.as_ref().unwrap(); (c.weight().1, c.heading(), c.size()) };
        p.change_seats();
        p.again(|c| c.put(mid + way * (size * 2.0 + 30.0), 0.9));
        p.change_seats();
        let from = at(&mut ed);
        go(&mut ed, [&ahead(), &Wish::default()], 3.0);
        assert!(at(&mut ed)[1].distance(from[1]) > 10.0, "{from:?} {:?}", at(&mut ed));
        let p = ed.play();
        assert!(!p.car.as_ref().unwrap().in_each_other(p.mate.as_ref().unwrap().car.as_ref().unwrap()));
    }

    #[test]
    fn one_goes_back_in_time_and_the_other_drives_on() {
        let mut ed = two(robot());
        let start = at(&mut ed);
        go(&mut ed, [&ahead(), &ahead()], 2.0);
        let far = at(&mut ed);
        for _ in 0..90 {
            ed.play().hold_back(true, FRAME);
            ed.drive_both(FRAME, [&Wish::default(), &ahead()]);
        }
        ed.play().hold_back(false, FRAME);
        let now = at(&mut ed);
        assert!(now[0].distance(start[0]) < far[0].distance(start[0]) * 0.8, "{now:?}");
        assert!(now[1].distance(start[1]) > far[1].distance(start[1]) + 30.0, "{now:?}");
    }

    #[test]
    fn who_goes_back_into_the_other_car_stands_beside_it() {
        let mut ed = two(robot());
        let start = at(&mut ed);
        go(&mut ed, [&ahead(), &Wish::default()], 2.0);
        // The second one stands now where the first began.
        ed.change_seats();
        ed.play().again(|c| c.put(start[0], 0.0));
        ed.change_seats();
        ed.play().rewind(10.0);
        let p = ed.play();
        assert!(!p.car.as_ref().unwrap().in_each_other(p.mate.as_ref().unwrap().car.as_ref().unwrap()));
        assert!(at(&mut ed)[0].distance(start[0]) < 400.0);
    }

    #[test]
    fn each_has_a_lap_clock_and_starts_on_the_track() {
        let mut ed = two(robot());
        ed.floor(Do::Track(0)).unwrap();
        let p = ed.play();
        assert!(p.two() && !p.in_the_way());
        let d = p.apart().unwrap();
        assert!(d < p.car.as_ref().unwrap().size() * 2.0 + 60.0, "{d}");
        // (beside each other, so that nobody has a shorter way)
        let c = p.car.as_ref().unwrap();
        assert!((p.mate.as_ref().unwrap().car.as_ref().unwrap().weight().1 - c.weight().1).dot(c.heading()).abs() < 10.0);
        go(&mut ed, [&Wish::default(), &ahead()], 6.0);
        let clocks: Vec<bool> = ed.play().players().iter().map(|p| p.race.since.is_some()).collect();
        assert_eq!(clocks, [false, true]);
        // Back to the start is for both.
        ed.play().restart();
        assert!(ed.play().players().iter().all(|p| p.race.since.is_none()));
        assert!((ed.play().apart().unwrap() - d).abs() < 5.0);
    }

    #[test]
    fn what_breaks_off_one_car_stays_off_until_that_one_is_mended() {
        let (lib, mut parts, weights) = model(40);
        parts.push(crate::motion::tests::at("mast", 0.0, -40.0, 0.0, 0.0));
        let mut ed = two((lib, parts, weights));
        ed.play().brittle = true;
        let loose = |ed: &mut Editor| ed.play().ground.fallen.len();
        let hit = |ed: &mut Editor| {
            // (it falls on its side from high up)
            ed.play().rest = 0.0;
            let c = ed.play().car.as_mut().unwrap();
            let (mid, q) = (c.weight().1, DQuat::from_rotation_z(1.5));
            c.stand_as(&c.stand().iter().map(|p| (mid + q * (p.0 - mid) - DVec3::Y * 4000.0, q * p.1)).collect::<Vec<_>>());
        };
        let wait = |ed: &mut Editor| go(ed, [&Wish::default(), &Wish::default()], 2.5);
        hit(&mut ed);
        wait(&mut ed);
        let one = loose(&mut ed);
        assert!(one > 0 && !ed.play().lost.is_empty() && ed.play().mate.as_ref().unwrap().lost.is_empty());
        ed.change_seats();
        hit(&mut ed);
        ed.change_seats();
        wait(&mut ed);
        let both = loose(&mut ed);
        assert!(both > one, "{one} {both}");
        ed.play().upright();
        assert_eq!(loose(&mut ed), both - one);
        assert_eq!(ed.play().car.as_ref().unwrap().world.things.len(), both - one);
        assert!(ed.play().lost.is_empty() && !ed.play().mate.as_ref().unwrap().lost.is_empty());
        ed.play().two_players(false);
        assert_eq!((loose(&mut ed), ed.play().car.as_ref().unwrap().world.things.len()), (0, 0));
    }

    /// Keys that the second player chose are in the model, and both cars listen to what was chosen.
    #[test]
    fn the_model_keeps_the_keys_of_both() {
        let mut ed = opened();
        ed.play().two_players(true);
        ed.change_seats();
        let p = ed.play();
        p.give(Slot::Car(0), keys::list("key:Home")[0], Kind::Xbox);
        assert!(p.knows_more());
        p.tell_mate();
        ed.change_seats();
        ed.keep_controls();
        let sm = ed.sm();
        assert!(ed.doc.drive(&sm).second[0].contains(&keys::list("key:Home")[0]));
        assert_eq!(ed.doc.drive(&sm).by, Drive::default().by);
        assert!(ed.play().two());
        assert_eq!(ed.play().wish(&pressed("key:Home")).ahead, 0.0);
        ed.change_seats();
        assert_eq!(ed.play().wish(&pressed("key:Home")).ahead, 1.0);
        ed.change_seats();
        // Another model, or the same after a change, is for two as well.
        ed.play = None;
        assert!(!ed.play().two());
    }

    #[test]
    fn a_playground_has_room_for_both() {
        for n in 0..crate::play::land::OWN.len() {
            let mut ed = two(robot());
            ed.floor(Do::Put(Box::new(Item { layout: n, ..Item::new(Sort::Land, 1) }))).unwrap();
            let p = ed.play();
            assert!(p.two() && !p.in_the_way(), "{n}");
            assert!(!p.car.as_ref().unwrap().in_each_other(p.mate.as_ref().unwrap().car.as_ref().unwrap()), "{n}");
        }
    }
}
