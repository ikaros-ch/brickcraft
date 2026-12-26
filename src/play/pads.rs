//! Game controllers: Xbox, DualShock, DualSense and others, by cable or Bluetooth, through Windows' own way (`gilrs`).

use super::keys::{Input, Kind, Now, PadIn, Stick, Way};
use eframe::egui;
use gilrs::{Axis, Button, EventType, GilrsBuilder, MappingSource};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How far a stick may be from its middle at rest.
const REST: f32 = 0.15;

/// One controller and what is pressed on it.
#[derive(Clone, Debug)]
pub struct Pad {
    pub id: usize,
    pub name: String,
    pub kind: Kind,
    buttons: HashMap<PadIn, f32>,
    /// Both sticks, to the right and up.
    sticks: [f32; 4],
    /// The axes of one that isn't known: where each was first seen, and is now.
    axes: HashMap<u16, [f32; 2]>,
}

/// What Windows calls the parts of a controller that isn't known: buttons, axes, and the ways of its little cross.
const AXES: u32 = 1;
const HATS: u32 = 2;

impl Pad {
    pub fn new(id: usize, name: &str, kind: Kind) -> Pad {
        Pad { id, name: name.to_string(), kind, buttons: HashMap::new(), sticks: [0.0; 4], axes: HashMap::new() }
    }

    /// Whose names its buttons have. `known`: its layout is known; `windows`: Windows itself knows it, as an Xbox one.
    pub fn kind(vendor: Option<u16>, product: Option<u16>, name: &str, windows: bool, known: bool) -> Kind {
        let n = name.to_lowercase();
        match (vendor, product) {
            (Some(0x054c), Some(0x0ce6 | 0x0df2)) => Kind::DualSense,
            _ if windows => Kind::Xbox,
            _ if !known => Kind::Unknown,
            (Some(0x054c), _) => Kind::DualShock,
            (Some(0x057e), _) => Kind::Nintendo,
            _ if n.contains("ps5") || n.contains("dualsense") => Kind::DualSense,
            _ if ["ps3", "ps4", "playstation", "dualshock"].iter().any(|w| n.contains(w)) => Kind::DualShock,
            _ if n.contains("xbox") => Kind::Xbox,
            _ => Kind::Other,
        }
    }

    /// A button is pressed that far. `code`: its number, for a controller that isn't known.
    fn button(&mut self, b: Button, code: u32, far: f32) {
        let cross = matches!(b, Button::DPadUp | Button::DPadDown | Button::DPadLeft | Button::DPadRight) && code >> 16 > HATS;
        if self.kind == Kind::Unknown && !cross {
            return match code >> 16 {
                // (a trigger comes as a button between 0 and 1)
                AXES => self.axis(Axis::Unknown, code, far * 2.0 - 1.0),
                0 => drop(self.buttons.insert(PadIn::Button(code as u16), far)),
                _ => {}
            };
        }
        let p = match b {
            Button::South => PadIn::South,
            Button::East => PadIn::East,
            Button::West => PadIn::West,
            Button::North => PadIn::North,
            Button::LeftTrigger => PadIn::L1,
            Button::RightTrigger => PadIn::R1,
            Button::LeftTrigger2 => PadIn::L2,
            Button::RightTrigger2 => PadIn::R2,
            Button::LeftThumb => PadIn::L3,
            Button::RightThumb => PadIn::R3,
            Button::Select => PadIn::Select,
            Button::Start => PadIn::Start,
            Button::Mode => PadIn::Guide,
            Button::DPadUp => PadIn::Up,
            Button::DPadDown => PadIn::Down,
            Button::DPadLeft => PadIn::Left,
            Button::DPadRight => PadIn::Right,
            _ => return,
        };
        self.buttons.insert(p, far);
    }

    fn axis(&mut self, a: Axis, code: u32, to: f32) {
        if self.kind == Kind::Unknown {
            let n = code as u16;
            match code >> 16 {
                // Nearly every one has its left stick first.
                AXES if n < 2 => self.sticks[n as usize] = to,
                AXES => self.axes.entry(n).or_insert([to; 2])[1] = to,
                HATS if n == 0 => self.cross([PadIn::Right, PadIn::Left], to),
                HATS if n == 1 => self.cross([PadIn::Up, PadIn::Down], if a == Axis::DPadY { to } else { -to }),
                _ => {}
            }
            return;
        }
        let k = match a {
            Axis::LeftStickX => 0,
            Axis::LeftStickY => 1,
            Axis::RightStickX => 2,
            Axis::RightStickY => 3,
            Axis::DPadX => return self.cross([PadIn::Right, PadIn::Left], to),
            Axis::DPadY => return self.cross([PadIn::Up, PadIn::Down], to),
            _ => return,
        };
        self.sticks[k] = to;
    }

    /// The little cross of some comes as a stick.
    fn cross(&mut self, [up, down]: [PadIn; 2], to: f32) {
        self.buttons.insert(up, to.max(0.0));
        self.buttons.insert(down, (-to).max(0.0));
    }

    /// Everything on it that is pressed, and how far.
    pub fn now(&self, out: &mut Now) {
        for (p, far) in self.buttons.iter().filter(|b| *b.1 > 0.02) {
            out.add(Input::Pad(*p), *far as f64);
        }
        for (s, [x, y]) in [([Stick::LeftX, Stick::LeftY], [self.sticks[0], self.sticks[1]]), ([Stick::RightX, Stick::RightY], [self.sticks[2], self.sticks[3]])] {
            let r = x.hypot(y);
            if r < REST {
                continue;
            }
            let k = (r.min(1.0) - REST) / (1.0 - REST) / r;
            let (x, y) = (x * k, y * k);
            for (s, own, side) in [(s[0], x, y), (s[1], y, x)] {
                // Pushed one way it is always a little off to the side too.
                let lean = 0.3 * side.abs();
                if own.abs() > lean {
                    out.add(Input::Pad(PadIn::Stick(s, own > 0.0)), ((own.abs() - lean) / (1.0 - lean)) as f64);
                }
            }
        }
        for (n, [first, now]) in &self.axes {
            if *first < -0.7 {
                out.add(Input::Pad(PadIn::Axis(*n, Way::Whole)), (now * 0.5 + 0.5) as f64);
            } else if now.abs() > REST {
                out.add(Input::Pad(PadIn::Axis(*n, if *now > 0.0 { Way::Plus } else { Way::Minus })), now.abs() as f64);
            }
        }
    }
}

/// The controllers that are connected, watched in the background while Play is open.
pub struct Pads {
    all: Arc<Mutex<Vec<Pad>>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Pads {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Pads {
    pub fn watch(ctx: egui::Context) -> Pads {
        let p = Pads { all: Default::default(), stop: Default::default() };
        let (all, stop) = (p.all.clone(), p.stop.clone());
        let _ = std::thread::Builder::new().name("controllers".into()).spawn(move || watch(&ctx, &all, &stop));
        p
    }

    /// One that isn't there, for pictures and tests: `dualsense r2=1 lx-=0.5`.
    pub fn pretend(&self, spec: &str) {
        let mut words = spec.split_whitespace();
        let (name, kind) = match words.next() {
            Some("xbox") => ("Xbox Controller", Kind::Xbox),
            Some("dualshock") => ("PS4 Controller", Kind::DualShock),
            Some("dualsense") => ("PS5 Controller", Kind::DualSense),
            _ => ("USB Gamepad", Kind::Unknown),
        };
        let mut p = Pad::new(usize::MAX, name, kind);
        for (what, far) in words.filter_map(|w| w.rsplit_once('=')) {
            let far = far.parse().unwrap_or(1.0);
            match Input::parse(&format!("pad:{what}")) {
                Some(Input::Pad(PadIn::Stick(s, up))) => p.sticks[s as usize] = if up { far } else { -far },
                Some(Input::Pad(b)) => drop(p.buttons.insert(b, far)),
                _ => {}
            }
        }
        *self.all.lock().unwrap() = vec![p];
    }

    pub fn all(&self) -> Vec<Pad> {
        self.all.lock().map(|a| a.clone()).unwrap_or_default()
    }
}

fn watch(ctx: &egui::Context, all: &Mutex<Vec<Pad>>, stop: &AtomicBool) {
    let Ok(mut g) = GilrsBuilder::new().build() else { return };
    let named = |g: &gilrs::Gilrs, id: gilrs::GamepadId| {
        let p = g.gamepad(id);
        let source = p.mapping_source();
        // (Windows gives those it knows itself no number of their own)
        let windows = p.uuid() == [0; 16];
        let kind = Pad::kind(p.vendor_id(), p.product_id(), p.name(), windows, windows || source == MappingSource::SdlMappings);
        let name = if kind == Kind::Unknown || windows { p.os_name() } else { p.name() };
        Pad::new(id.into(), name, kind)
    };
    let there: Vec<Pad> = g.gamepads().map(|(id, _)| id).collect::<Vec<_>>().into_iter().map(|id| named(&g, id)).collect();
    if !there.is_empty() {
        all.lock().unwrap().extend(there);
        ctx.request_repaint();
    }
    while !stop.load(Ordering::Relaxed) {
        let since = Instant::now();
        let Some(ev) = g.next_event_blocking(Some(Duration::from_millis(100))) else {
            // (it comes back at once when it can't wait any more)
            if since.elapsed() < Duration::from_millis(20) {
                std::thread::sleep(Duration::from_millis(80));
            }
            continue;
        };
        let id: usize = ev.id.into();
        let mut all = all.lock().unwrap();
        if ev.event == EventType::Disconnected {
            all.retain(|p| p.id != id);
        } else {
            if !all.iter().any(|p| p.id == id) {
                all.push(named(&g, ev.id));
            }
            let p = all.iter_mut().find(|p| p.id == id).unwrap();
            match ev.event {
                EventType::ButtonChanged(b, far, code) => p.button(b, code.into_u32(), far),
                EventType::AxisChanged(a, to, code) => p.axis(a, code.into_u32(), to),
                _ => {}
            }
        }
        drop(all);
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now(p: &Pad) -> Now {
        let mut n = Now::default();
        p.now(&mut n);
        n
    }

    fn far(p: &Pad, what: &str) -> f64 {
        now(p).of(&[Input::parse(what).unwrap()])
    }

    #[test]
    fn each_controller_is_told_by_who_made_it() {
        let k = |v: u16, p: u16, name: &str, windows: bool, known: bool| Pad::kind(Some(v), Some(p), name, windows, known);
        assert_eq!(k(0x045e, 0x0b12, "Xbox Wireless Controller", true, true), Kind::Xbox);
        assert_eq!(k(0x054c, 0x09cc, "PS4 Controller", false, true), Kind::DualShock);
        assert_eq!(k(0x054c, 0x05c4, "PS4 Controller", false, true), Kind::DualShock);
        assert_eq!(k(0x054c, 0x0ce6, "PS5 Controller", false, true), Kind::DualSense);
        assert_eq!(k(0x054c, 0x0df2, "PS5 Controller", false, true), Kind::DualSense);
        assert_eq!(k(0x057e, 0x2009, "Nintendo Switch Pro Controller", false, true), Kind::Nintendo);
        assert_eq!(k(0x0f0d, 0x0055, "Hori PS4 Fightstick", false, true), Kind::DualShock);
        assert_eq!(k(0x046d, 0xc216, "Logitech Dual Action", false, true), Kind::Other);
        assert_eq!(k(0x0079, 0x0006, "USB Gamepad", false, false), Kind::Unknown);
    }

    #[test]
    fn sticks_rest_in_the_middle_and_go_all_the_way() {
        let mut p = Pad::new(0, "PS5 Controller", Kind::DualSense);
        // Worn sticks are never quite in the middle.
        p.axis(Axis::LeftStickX, 0, 0.08);
        p.axis(Axis::LeftStickY, 0, -0.06);
        assert!(now(&p).0.is_empty());
        p.axis(Axis::LeftStickX, 0, -1.0);
        assert!((far(&p, "pad:lx-") - 1.0).abs() < 0.03 && far(&p, "pad:lx+") == 0.0 && far(&p, "pad:ly+") == 0.0);
        // Half way is half as much, and a little to the side is nothing.
        p.axis(Axis::LeftStickX, 0, -0.55);
        p.axis(Axis::LeftStickY, 0, 0.1);
        assert!((0.35..0.6).contains(&far(&p, "pad:lx-")) && far(&p, "pad:ly+") == 0.0, "{:?}", now(&p));
        // Both ways at once.
        p.axis(Axis::LeftStickX, 0, 0.7);
        p.axis(Axis::LeftStickY, 0, 0.7);
        assert!(far(&p, "pad:lx+") > 0.5 && far(&p, "pad:ly+") > 0.5);
        p.button(Button::RightTrigger2, 0, 0.4);
        p.button(Button::South, 0, 1.0);
        assert!((far(&p, "pad:r2") - 0.4).abs() < 0.001 && far(&p, "pad:south") == 1.0);
        p.button(Button::South, 0, 0.0);
        assert_eq!(far(&p, "pad:south"), 0.0);
    }

    #[test]
    fn one_that_is_not_known_has_numbers_and_its_first_stick() {
        let mut p = Pad::new(0, "USB Gamepad", Kind::Unknown);
        let axis = |n: u32| AXES << 16 | n;
        // Whatever the library guesses its buttons to be.
        p.button(Button::South, 1, 1.0);
        assert!(far(&p, "pad:b1") == 1.0 && far(&p, "pad:south") == 0.0);
        // A trigger that rests at its lower end.
        p.axis(Axis::Unknown, axis(4), -0.99);
        assert!(far(&p, "pad:a4*") < 0.02 && now(&p).new_since(&Now::default()) == Some(Input::Pad(PadIn::Button(1))));
        let before = now(&p);
        p.button(Button::RightTrigger2, axis(4), 0.9);
        assert!((far(&p, "pad:a4*") - 0.9).abs() < 0.01 && now(&p).new_since(&before) == Input::parse("pad:a4*"));
        // A stick that rests in the middle: the left one drives without being asked for.
        p.axis(Axis::RightStickX, axis(2), 0.02);
        p.axis(Axis::RightStickX, axis(2), -1.0);
        assert!(far(&p, "pad:a2-") > 0.9 && far(&p, "pad:a2+") == 0.0 && far(&p, "pad:rx-") == 0.0);
        p.axis(Axis::LeftStickY, axis(1), 1.0);
        assert!(far(&p, "pad:ly+") > 0.9);
        // The cross.
        p.axis(Axis::Unknown, HATS << 16, 1.0);
        assert!(far(&p, "pad:right") == 1.0 && far(&p, "pad:left") == 0.0);
        p.axis(Axis::DPadY, HATS << 16 | 1, 1.0);
        assert!(far(&p, "pad:up") == 1.0 && far(&p, "pad:down") == 0.0);
        p.button(Button::DPadUp, u32::MAX - 3, 0.0);
        p.button(Button::DPadDown, u32::MAX - 1, 1.0);
        assert!(far(&p, "pad:up") == 0.0 && far(&p, "pad:down") == 1.0);
    }

    /// Without any controller too, it neither fails nor holds anything up.
    #[test]
    fn watching_starts_and_stops() {
        let p = Pads::watch(egui::Context::default());
        std::thread::sleep(Duration::from_millis(400));
        drop(p.all());
        p.pretend("dualsense r2=1 lx-=0.5");
        let all = p.all();
        assert!(all.len() == 1 && all[0].kind == Kind::DualSense && far(&all[0], "pad:r2") == 1.0 && far(&all[0], "pad:lx-") > 0.3);
    }
}
