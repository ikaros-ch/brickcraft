//! The Play workspace: the model as something to drive about on an endless floor (`motion/drive.rs` is how it moves).
//! Its motors get keys by themselves, as a trial run shows what each is good for.

use crate::editor::Editor;
use crate::i18n::t;
use crate::look;
use crate::motion::drive::{AHEAD, Car, Job, Order, ROUND, TRIAL};
use crate::render::{self, Camera, Floor, Gpu, Look};
use crate::tools::Icon;
use crate::{App, Mode};
use eframe::egui::{self, Align2, Color32, FontId, Key, Pos2, Rect, Sense, Stroke, Vec2};
use glam::{DVec3, Vec3};

/// The workspace's name. (The Play of Movement and of the steps is another word in Greek.)
pub fn title() -> &'static str {
    if crate::i18n::greek() { "Παιχνίδι" } else { "Play" }
}

/// How strong the motors can be made (1: as the real ones).
pub const POWER: std::ops::RangeInclusive<f64> = 0.5..=5.0;
/// How fast a motor on each side turns the car, both together (degrees a second): a small one would spin like a top.
const SPIN: f64 = 160.0;
/// The keys of motors that neither drive nor steer: one way and the other.
const SPARE: [[Key; 2]; 5] = [[Key::I, Key::K], [Key::U, Key::J], [Key::O, Key::L], [Key::Y, Key::H], [Key::T, Key::G]];

/// Where the camera is while driving.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Eye {
    /// Behind the car, turning with it.
    Behind,
    /// It goes along but doesn't turn.
    Beside,
    Above,
}

impl Eye {
    pub const ALL: [(Eye, &'static str); 3] = [(Eye::Behind, "Behind the car"), (Eye::Beside, "From one side"), (Eye::Above, "From above")];
}

/// What the driver wants now: each -1 to 1, ahead and to the right, and for the motors with keys of their own.
#[derive(Clone, Default, Debug)]
pub struct Wish {
    pub ahead: f64,
    pub right: f64,
    pub brake: bool,
    pub other: Vec<(usize, f64)>,
}

/// One motor and what it does.
pub struct Control {
    /// Its part among all of the model.
    pub part: usize,
    pub name: String,
    pub job: Job,
    /// Its own keys, when it neither drives nor steers.
    pub keys: Option<[Key; 2]>,
    /// Where a servo with its own keys is told to go (radians from how it is built).
    to: f64,
}

pub struct Play {
    /// The model that it is made from.
    key: String,
    pub car: Option<Car>,
    pub controls: Vec<Control>,
    /// Why it can't drive, or what is not as it should be.
    pub trouble: Vec<String>,
    /// Whether anything makes it drive.
    pub drives: bool,
    /// The weights are guessed from the size of the parts.
    pub guessed: bool,
    pub power: f64,
    pub flipped: bool,
    pub paused: bool,
    pub eye: Eye,
    pub show_middle: bool,
    /// The middle of its weight and where it looks, at the start.
    first: (DVec3, DVec3),
    /// How far the pedal is down and the wheel turned: keys take a moment.
    pedal: f64,
    wheel: f64,
    /// Whether the driver has found the keys.
    driven: bool,
    /// How long nothing has moved.
    rest: f32,
    /// What the mouse has turned the camera by.
    turn: Vec2,
    dist: f32,
    /// Where the camera looks and which way.
    at: DVec3,
    yaw: f32,
    /// Counts the cars, so that a new one is sent to the graphics card.
    made: u64,
}

impl Play {
    /// Whether two motors turn it like a tank: one on each side.
    fn tank(&self) -> bool {
        // (which way each turns the car when it brings it ahead)
        let to = |side: f64| self.controls.iter().any(|c| matches!(c.job, Job::Drives { ahead, right } if right * ahead.signum() * side > ROUND));
        to(1.0) && to(-1.0) && !self.controls.iter().any(|c| matches!(c.job, Job::Steers { .. }))
    }

    pub fn steers(&self) -> bool {
        self.tank() || self.controls.iter().any(|c| matches!(c.job, Job::Steers { .. }))
    }

    /// What each motor is told.
    fn orders(&mut self, w: &Wish, dt: f64) -> Vec<Order> {
        let tank = self.tank();
        // How much of the motors goes into turning it.
        let fast = self.controls.iter().filter_map(|c| match c.job {
            Job::Drives { right, .. } => Some(right.abs() / TRIAL),
            _ => None,
        });
        let much = (SPIN / fast.sum::<f64>().max(1.0)).clamp(0.2, 1.0);
        let Some(car) = &self.car else { return vec![] };
        let motors = car.motors();
        let mut out = Vec::new();
        for (k, c) in self.controls.iter_mut().enumerate() {
            let m = &motors[k];
            out.push(match c.job {
                Job::Drives { ahead, right } => {
                    // (one that only turns the car round has no part in going ahead)
                    let go = if ahead.abs() > AHEAD { self.pedal * ahead.signum() } else { 0.0 };
                    let turn = if tank { much * self.wheel * right.signum() } else { 0.0 };
                    Order { to: (go + turn).clamp(-1.0, 1.0), hold: w.brake || tank && self.wheel != 0.0 }
                }
                Job::Steers { right, left } => {
                    let to = if self.wheel > 0.0 { right * self.wheel } else { left * -self.wheel };
                    // A motor that isn't a servo goes there and stops.
                    let run = ((to - m.angle) * 6.0).clamp(-1.0, 1.0);
                    if m.servo { Order { to, hold: true } } else { Order { to: if run.abs() < 0.05 { 0.0 } else { run }, hold: true } }
                }
                Job::Other => {
                    let x = w.other.iter().find(|o| o.0 == k).map_or(0.0, |o| o.1);
                    if m.servo {
                        let (low, high) = m.knows();
                        c.to = (c.to + x * 1.5 * dt).clamp((low - m.built).to_radians(), (high - m.built).to_radians());
                        Order { to: c.to, hold: true }
                    } else {
                        Order { to: x, hold: true }
                    }
                }
                Job::Nothing => Order::default(),
            });
        }
        out
    }

    /// Lets `dt` seconds pass. Whether anything still moves.
    pub fn run(&mut self, dt: f64, w: &Wish) -> bool {
        // Keys are all or nothing: the pedal and the wheel follow them in a moment.
        let near = |now: f64, to: f64, by: f64| now + (to - now).clamp(-by, by);
        self.pedal = near(self.pedal, if w.brake { 0.0 } else { w.ahead.clamp(-1.0, 1.0) }, dt * 5.0);
        self.wheel = near(self.wheel, w.right.clamp(-1.0, 1.0), dt * 5.0);
        let asked = self.pedal != 0.0 || self.wheel != 0.0 || w.other.iter().any(|o| o.1 != 0.0);
        self.driven |= asked;
        let orders = self.orders(w, dt);
        let Some(car) = &mut self.car else { return false };
        car.boost = self.power;
        if !asked && self.rest > 0.5 {
            return false;
        }
        car.run(dt, &orders);
        self.rest = if asked || car.moves() { 0.0 } else { self.rest + dt as f32 };
        true
    }

    /// Its front is the other end.
    pub fn flip(&mut self) {
        self.flipped = !self.flipped;
        self.turn_round();
    }

    fn turn_round(&mut self) {
        let Some(car) = &mut self.car else { return };
        car.ahead = -car.ahead;
        self.first.1 = -self.first.1;
        for c in &mut self.controls {
            match &mut c.job {
                Job::Drives { ahead, .. } => *ahead = -*ahead,
                Job::Steers { right, left } => std::mem::swap(right, left),
                _ => {}
            }
        }
    }

    /// Back on its wheels where it is.
    pub fn upright(&mut self) {
        self.again(|c| c.upright());
    }

    /// Back to where it began.
    pub fn restart(&mut self) {
        self.again(|c| c.put(DVec3::ZERO, 0.0));
        self.first = self.car.as_ref().map_or(self.first, |c| (c.weight().1, c.heading()));
    }

    fn again(&mut self, how: impl FnOnce(&mut Car)) {
        self.car.iter_mut().for_each(|c| c.boost = self.power);
        if let Some(c) = &mut self.car {
            how(c);
            c.settle();
        }
        self.controls.iter_mut().for_each(|c| c.to = 0.0);
        (self.pedal, self.wheel, self.rest) = (0.0, 0.0, 0.0);
    }

    /// How far it is from where it began: ahead and to the right (LDU), and how far it has turned (degrees).
    pub fn gone(&self) -> [f64; 3] {
        let Some(c) = &self.car else { return [0.0; 3] };
        let (way, now, d) = (self.first.1, c.heading(), c.weight().1 - self.first.0);
        let right = way.cross(DVec3::NEG_Y);
        [d.dot(way), d.dot(right), now.dot(right).atan2(now.dot(way)).to_degrees()]
    }

    /// The camera, a moment later.
    fn look(&mut self, dt: f32) -> Camera {
        let mut cam = Camera { fov: 40f32.to_radians(), dist: self.dist, ..Camera::default() };
        if let Some(car) = &self.car {
            let (mid, way) = (car.weight().1, car.heading());
            let to = DVec3::new(mid.x, mid.y.max(-400.0), mid.z);
            // (straight along with it, up and down more gently)
            self.at = DVec3::new(to.x, self.at.y + (to.y - self.at.y) * (dt as f64 * 6.0).min(1.0), to.z);
            if self.eye != Eye::Beside {
                let want = (-way.x).atan2(-way.z) as f32;
                let d = (want - self.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                self.yaw += d * (dt * 3.5).min(1.0);
            }
        }
        let (yaw, pitch) = match self.eye {
            Eye::Behind => (0.0, 0.42),
            Eye::Beside => (0.0, 0.42),
            Eye::Above => (0.0, 1.5),
        };
        cam.yaw = self.yaw + yaw + self.turn.x;
        cam.pitch = (pitch + self.turn.y).clamp(0.03, 1.55);
        cam
    }

    /// The camera at once where it belongs.
    fn settle(&mut self) {
        self.turn = Vec2::ZERO;
        if let Some(car) = &self.car {
            let way = car.heading();
            self.yaw = (-way.x).atan2(-way.z) as f32 + if self.eye == Eye::Beside { 0.9 } else { 0.0 };
            self.at = car.weight().1;
            self.dist = (car.size() as f32 * 4.6).clamp(150.0, 6000.0);
        }
    }

    /// The point that everything is drawn from: near the car, where the floor's pattern begins anew.
    fn base(&self) -> DVec3 {
        DVec3::new((self.at.x / 640.0).round() * 640.0, 0.0, (self.at.z / 640.0).round() * 640.0)
    }

    /// Where each piece is, and the floor as `cam` sees it (`cam` looks at the car).
    fn scene(&self, cam: &mut Camera, aspect: f32, dark: bool) -> (Vec<glam::Mat4>, Floor) {
        let base = self.base();
        cam.target = (self.at - base).as_vec3() + Vec3::Y * -8.0;
        let back = look::viewport_rgb(dark);
        let colour = if dark { [0.43, 0.46, 0.52] } else { [0.74, 0.76, 0.79] };
        let floor = Floor { view: cam.view_proj(aspect), eye: cam.eye(), colour, back, far: cam.dist * 14.0 + 4000.0 };
        (self.car.as_ref().map_or(vec![], |c| c.poses(base)), floor)
    }
}

impl Editor {
    /// The model to play with, made anew after an edit.
    pub fn play(&mut self) -> &mut Play {
        let key = self.model_key();
        if self.play.as_ref().is_none_or(|p| p.key != key) {
            self.make_play(key);
        }
        self.play.as_mut().unwrap()
    }

    fn make_play(&mut self, key: String) {
        let before = self.play.take();
        let weights = self.part_weights();
        let inst = self.instances.clone();
        let car = Car::new(&mut self.lib, &inst, &weights);
        let mut jobs = car.as_ref().map_or(vec![], |c| c.jobs());
        let drives = jobs.iter().any(|j| matches!(j, Job::Drives { .. })) && car.as_ref().is_some_and(|c| c.wheels() > c.loose_wheels || c.wheels() == 0);
        if !drives {
            // (what moves it a little without a wheel on an axle turns something else)
            jobs.iter_mut().filter(|j| matches!(j, Job::Drives { .. })).for_each(|j| *j = Job::Other);
        }
        let mut called = |k: usize| crate::ldraw::shown_name(&inst[k].name, &self.lib.description(&inst[k].name));
        let parts: Vec<usize> = car.iter().flat_map(|c| c.motors().iter().map(|m| c.parts[m.part])).collect();
        let which: Vec<Option<&str>> = car.iter().flat_map(|c| c.motors().iter().map(|m| m.which())).collect();
        let names: Vec<String> = parts.iter().zip(which).map(|(k, w)| (called(*k), w)).map(|(n, w)| w.map_or(n.clone(), |w| format!("{n} ({w})"))).collect();
        let mut spare = SPARE.into_iter();
        let controls: Vec<Control> = jobs
            .iter()
            .enumerate()
            .map(|(k, job)| {
                let alike = names.iter().filter(|n| **n == names[k]).count();
                let nth = names[..=k].iter().filter(|n| **n == names[k]).count();
                let name = if alike > 1 { format!("{} ({nth})", names[k]) } else { names[k].clone() };
                Control { part: parts[k], name, job: *job, keys: if *job == Job::Other { spare.next() } else { None }, to: 0.0 }
            })
            .collect();
        let mut trouble = Vec::new();
        if let Some(c) = &car {
            let loose = c.loose_wheels;
            if jobs.is_empty() {
                trouble.push(t("It has no motor. Add one and put the axle of a wheel in it.").to_string());
            }
            if c.wheels() == 0 {
                trouble.push(t("It has no wheels.").to_string());
            }
            if loose > 0 {
                trouble.push(format!("{} {loose}. {}", t("Wheels that are not on an axle:"), t("In Build, use Connect to push each onto its axle.")));
            }
            for (k, c) in controls.iter().enumerate().filter(|c| c.1.job == Job::Nothing) {
                let held = car.as_ref().is_some_and(|x| x.motors()[k].stalled);
                trouble.push(format!("{}: {}", c.name, if held { t("the parts on it hold it fast.") } else { t("nothing is in it that it could turn.") }));
            }
            if !drives && loose == 0 && c.wheels() > 0 && jobs.iter().any(|j| *j != Job::Nothing) {
                trouble.push(t("No motor turns a wheel that stands on the floor.").to_string());
            }
            let left = inst.len() - c.parts.len();
            if left > 0 {
                trouble.push(format!("{} {left}", t("Parts that stand apart from it and stay behind:")));
            }
        } else {
            trouble.push(t("There is nothing to drive yet. Build a car or open one.").to_string());
        }
        let made = before.as_ref().map_or(0, |b| b.made) + 1;
        let (power, eye, flipped, middle) = before.map_or((1.0, Eye::Behind, false, true), |b| (b.power, b.eye, b.flipped, b.show_middle));
        let mut p = Play {
            key,
            car,
            controls,
            trouble,
            drives,
            guessed: weights.source.is_none(),
            power,
            flipped,
            paused: false,
            eye,
            show_middle: middle,
            first: (DVec3::ZERO, DVec3::X),
            pedal: 0.0,
            wheel: 0.0,
            driven: false,
            rest: 0.0,
            turn: Vec2::ZERO,
            dist: 600.0,
            at: DVec3::ZERO,
            yaw: 0.0,
            made,
        };
        if flipped {
            p.turn_round();
        }
        p.restart();
        p.settle();
        self.play = Some(p);
    }

    /// A picture of the car as it is now, from the camera that follows it.
    pub fn play_picture(&mut self, size: [u32; 2]) -> Result<image::RgbaImage, String> {
        let p = self.play();
        p.settle();
        let mut cam = p.look(0.0);
        cam.yaw += 0.6;
        let (at, floor) = p.scene(&mut cam, size[0] as f32 / size[1] as f32, true);
        let meshes = self.play_meshes();
        match self.offscreen.get_or_insert_with(render::Headless::new) {
            Ok(h) => h.driven(&meshes, &at, &floor, size),
            Err(e) => Err(e.clone()),
        }
    }

    fn play_meshes(&mut self) -> Vec<render::Mesh> {
        let pieces = self.play().car.as_ref().map_or(vec![], |c| c.pieces());
        pieces.into_iter().map(|p| render::build_mesh(&mut self.lib, &p.into_iter().map(|i| (i, Look::Lit)).collect::<Vec<_>>(), true)).collect()
    }
}

// ---------------------------------------------------------------- the window

/// Play's picture on the graphics card, and which car is in it.
#[derive(Default)]
pub struct Stage {
    gpu: Option<Gpu>,
    made: u64,
}

fn key_names(k: [Key; 2]) -> String {
    format!("{} / {}", k[0].name(), k[1].name())
}

impl App {
    /// What the keys that are down ask for.
    fn play_wish(&mut self, ctx: &egui::Context) -> Wish {
        if ctx.egui_wants_keyboard_input() {
            return Wish::default();
        }
        let own: Vec<(usize, [Key; 2])> = self.play.iter().flat_map(|p| p.controls.iter().enumerate().filter_map(|(k, c)| Some((k, c.keys?)))).collect();
        ctx.input(|i| {
            if i.modifiers.command || i.modifiers.alt {
                return Wish::default();
            }
            let down = |k: &[Key]| k.iter().any(|k| i.key_down(*k)) as i32 as f64;
            Wish {
                ahead: down(&[Key::W, Key::ArrowUp]) - down(&[Key::S, Key::ArrowDown]),
                right: down(&[Key::D, Key::ArrowRight]) - down(&[Key::A, Key::ArrowLeft]),
                brake: i.key_down(Key::Space),
                other: own.iter().map(|(k, key)| (*k, down(&key[..1]) - down(&key[1..]))).collect(),
            }
        })
    }

    /// The keys that do something once.
    pub(crate) fn play_keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let hit = |k: Key| ctx.input(|i| i.key_pressed(k) && !i.modifiers.command && !i.modifiers.alt);
        let ctrl = |k: Key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, k));
        if ctrl(Key::S) {
            self.save(false);
        }
        if ctrl(Key::O) {
            self.open_dialog();
        }
        if hit(Key::R) {
            self.play().upright();
        }
        if hit(Key::Backspace) {
            let p = self.play();
            p.restart();
            p.settle();
        }
        if hit(Key::P) {
            let p = self.play();
            p.paused = !p.paused;
        }
        if hit(Key::C) {
            let p = self.play();
            let at = Eye::ALL.iter().position(|e| e.0 == p.eye).unwrap_or(0);
            p.eye = Eye::ALL[(at + 1) % 3].0;
            p.settle();
        }
        if hit(Key::F) {
            self.play().settle();
        }
        if hit(Key::Escape) {
            self.mode = Mode::Build;
            self.mesh_dirty = true;
        }
    }

    pub(crate) fn play_ribbon(&mut self, ui: &mut egui::Ui, tk: &look::Tokens) {
        use crate::ribbon::{big_button, small_button, text_width};
        let p = self.play();
        App::group_box(ui, "Drive", tk, |ui| {
            let (icon, label) = if p.paused { (Icon::Motion, "Go on") } else { (Icon::Pause, "Pause") };
            if big_button(ui, icon, &t(label), p.paused, true, &t("Stop the time, or let it go on (P)")).clicked() {
                p.paused = !p.paused;
            }
            if big_button(ui, Icon::Upright, &t("On its wheels"), false, true, &t("Put the car back on its wheels where it is (R)")).clicked() {
                p.upright();
            }
            if big_button(ui, Icon::Home, &t("To the start"), false, true, &t("Put the car back where it began (Backspace)")).clicked() {
                p.restart();
                p.settle();
            }
            if big_button(ui, Icon::Flip, &t("Turn round"), p.flipped, true, &t("When the other end of the car is its front: turns the controls round")).clicked() {
                p.flip();
            }
        });
        App::group_rule(ui, tk);
        App::group_box(ui, "Motors", tk, |ui| {
            ui.vertical(|ui| {
                ui.set_width(190.0);
                ui.add_space(6.0);
                ui.label(egui::RichText::new(t("Power")).size(12.0).color(tk.text));
                ui.spacing_mut().slider_width = 120.0;
                ui.add(egui::Slider::new(&mut p.power, POWER).step_by(0.1).fixed_decimals(1).suffix("x"))
                    .on_hover_text(t("1x: as fast and strong as the real motors. More makes them stronger and faster."));
            });
        });
        App::group_rule(ui, tk);
        App::group_box(ui, "Camera", tk, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let w = Eye::ALL.iter().map(|e| text_width(ui, &t(e.1), 12.0)).fold(80.0, f32::max) + 18.0;
                for (eye, name) in Eye::ALL {
                    let r = small_button(ui, &t(name), w, true, &t("C: the next one. Right-drag turns it, the wheel zooms."));
                    if p.eye == eye {
                        ui.painter().rect_stroke(r.rect.shrink(1.0), 5.0, Stroke::new(1.0, tk.accent), egui::StrokeKind::Inside);
                    }
                    if r.clicked() {
                        p.eye = eye;
                        p.settle();
                    }
                }
            });
        });
    }

    pub(crate) fn play_bar(&mut self, ui: &mut egui::Ui) {
        let tk = look::current(ui.ctx());
        let grams = self.play().car.as_ref().map(|c| c.weight().0);
        egui::Panel::bottom("play-bar")
            .frame(egui::Frame::NONE.fill(tk.toolbar).stroke(Stroke::new(1.0, tk.border)).inner_margin(egui::Margin::symmetric(10, 6)))
            .show_separator_line(false)
            .show(ui, |ui| {
                self.hud.status_bar = true;
                ui.horizontal(|ui| {
                    let keys = [("Space", "brake"), ("R", "on its wheels"), ("Backspace", "to the start"), ("C", "camera"), ("P", "pause"), ("Esc", "back to Build")];
                    for (k, what) in keys {
                        ui.label(egui::RichText::new(k).strong().color(tk.text));
                        ui.label(egui::RichText::new(t(what)).color(tk.text_dim));
                        ui.add_space(6.0);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut text = format!("{} {}", self.instances.len(), t("parts"));
                        if let Some(g) = grams {
                            text += &format!(", {g:.0}{}", t(" g"));
                        }
                        ui.label(egui::RichText::new(text).color(tk.text_dim));
                    });
                });
            });
    }

    pub(crate) fn play_side(&mut self, ui: &mut egui::Ui) {
        let tk = look::current(ui.ctx());
        let p = self.play();
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let head = |ui: &mut egui::Ui, s: &str| {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(t(s)).strong().size(14.0).color(tk.text));
            };
            if !p.trouble.is_empty() {
                head(ui, if p.drives { "Good to know" } else { "Why it doesn't drive" });
                for s in &p.trouble {
                    ui.horizontal_top(|ui| {
                        ui.colored_label(if p.drives { tk.text_dim } else { tk.warning }, "•");
                        ui.add(egui::Label::new(egui::RichText::new(s).color(tk.text)).wrap());
                    });
                }
            }
            if !p.controls.is_empty() {
                head(ui, "Controls");
                let steers = p.steers();
                let row = |ui: &mut egui::Ui, keys: &str, what: &str, who: &str| {
                    ui.horizontal_top(|ui| {
                        let g = ui.painter().layout_no_wrap(keys.to_string(), FontId::proportional(13.0), tk.text);
                        let (r, _) = ui.allocate_exact_size(Vec2::new(62.0, 22.0), Sense::hover());
                        ui.painter().rect_filled(r, 5.0, tk.panel_header);
                        ui.painter().rect_stroke(r, 5.0, Stroke::new(1.0, tk.border), egui::StrokeKind::Inside);
                        ui.painter().galley(r.center() - g.size() / 2.0, g, tk.text);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.label(egui::RichText::new(t(what)).color(tk.text));
                            if !who.is_empty() {
                                ui.add(egui::Label::new(egui::RichText::new(who).small().color(tk.text_dim)).wrap());
                            }
                        });
                    });
                };
                let named = |on: &dyn Fn(&Job) -> bool| p.controls.iter().filter(|c| on(&c.job)).map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ");
                if p.drives {
                    row(ui, "W / S", "Ahead and back", &named(&|j| matches!(j, Job::Drives { .. })));
                }
                if steers {
                    let who = named(&|j| matches!(j, Job::Steers { .. }));
                    let who = if who.is_empty() { t("One side faster than the other, like a tank").to_string() } else { who };
                    row(ui, "A / D", "Left and right", &who);
                } else if p.drives {
                    ui.add(egui::Label::new(egui::RichText::new(t("No motor steers it, so it only goes straight.")).color(tk.text_dim)).wrap());
                }
                for c in p.controls.iter().filter(|c| c.job == Job::Other) {
                    if let Some(k) = c.keys {
                        row(ui, &key_names(k), "One way and the other", &c.name);
                    }
                }
            }
            if let Some(car) = &p.car {
                head(ui, "Weight");
                draw_feet(ui, car, &tk);
                let [front, rear, body] = car.balance();
                let all = (front + rear + body).max(1.0);
                let line = |ui: &mut egui::Ui, what: &str, g: f64| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(t(what)).color(tk.text_dim));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(format!("{:.0} %   {g:.0}{}", 100.0 * g / all, t(" g"))).color(tk.text));
                        });
                    });
                };
                if rear > 0.5 && front > 0.5 {
                    line(ui, "On the front wheels", front);
                    line(ui, "On the rear wheels", rear);
                } else if front + rear > 0.5 {
                    line(ui, "On the wheels", front + rear);
                }
                if body > 0.01 * all {
                    line(ui, "On parts that drag on the floor", body);
                }
                ui.checkbox(&mut p.show_middle, t("Show the middle of the weight")).on_hover_text(t("A black and white mark in the car. The higher it is, the sooner the car tips over."));
                if p.guessed {
                    ui.add(egui::Label::new(egui::RichText::new(t("Without Stud.io the weights are worked out from the size of the parts.")).small().color(tk.text_dim)).wrap());
                }
            }
        });
    }

    /// The car on the endless floor.
    pub(crate) fn play_view(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        self.view_rect = rect;
        self.hud.viewport = true;
        let ctx = ui.ctx().clone();
        let tk = look::current(&ctx);
        let dark = self.dark;
        let wish = self.play_wish(&ctx);
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        let scroll = if resp.hovered() { ui.input(|i| i.smooth_scroll_delta.y) } else { 0.0 };
        if resp.clicked() || resp.drag_started() {
            // (a number typed above no longer takes the keys)
            ctx.memory_mut(|m| m.focused().into_iter().for_each(|f| m.surrender_focus(f)));
        }
        let p = self.play();
        if resp.dragged_by(egui::PointerButton::Secondary) {
            p.turn += resp.drag_delta() * crate::ORBIT_RAD_PER_PX;
            p.turn.y = p.turn.y.clamp(-1.5, 1.5);
        }
        p.dist = (p.dist * (1.0 - scroll * crate::ZOOM_PER_SCROLL)).clamp(60.0, 12000.0);
        let goes = !p.paused && p.run(dt as f64, &wish);
        let (yaw, high) = (p.yaw, p.at.y);
        let mut cam = p.look(dt);
        if goes || (p.yaw - yaw).abs() > 1e-4 || (p.at.y - high).abs() > 0.01 {
            ctx.request_repaint();
        }
        let aspect = rect.width() / rect.height().max(1.0);
        let (at, floor) = p.scene(&mut cam, aspect, dark);
        let made = p.made;
        if let Some(rs) = frame.wgpu_render_state() {
            if self.stage.made != made {
                let meshes = self.play_meshes();
                self.stage.gpu.get_or_insert_with(|| Gpu::new(rs)).upload_pieces(&rs.device, &meshes);
                self.stage.made = made;
            }
            let ppp = ctx.pixels_per_point();
            let size = [(rect.width() * ppp).round() as u32, (rect.height() * ppp).round() as u32];
            let id = self.stage.gpu.get_or_insert_with(|| Gpu::new(rs)).render_driven(rs, size, &at, &floor);
            ui.painter().image(id, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        let painter = ui.painter_at(rect);
        let p = self.play();
        let Some(car) = &p.car else {
            painter.text(rect.center(), Align2::CENTER_CENTER, t("There is nothing to drive yet. Build a car or open one."), FontId::proportional(18.0), tk.text);
            return;
        };
        if p.show_middle {
            let q = floor.view.project_point3((car.weight().1 - p.base()).as_vec3());
            let c = Pos2::new(rect.left() + (q.x + 1.0) / 2.0 * rect.width(), rect.top() + (1.0 - q.y) / 2.0 * rect.height());
            draw_middle(&painter, c, 9.0);
        }
        // How fast it goes.
        let v = car.speed().abs();
        let big = painter.layout_no_wrap(format!("{v:.2}"), FontId::proportional(36.0), tk.text);
        let small = painter.layout_no_wrap(format!("{}\n{:.1} {}", t("m/s"), v * 3.6, t("km/h")), FontId::proportional(13.0), tk.text);
        // (as wide for any speed)
        let r = Rect::from_min_size(rect.left_bottom() + Vec2::new(14.0, -66.0), Vec2::new(112.0 + small.size().x, 52.0));
        painter.rect_filled(r, 10.0, tk.panel.gamma_multiply(0.94));
        painter.galley(Pos2::new(r.left() + 92.0 - big.size().x, r.center().y - big.size().y / 2.0), big, tk.text);
        painter.galley(Pos2::new(r.left() + 100.0, r.center().y - small.size().y / 2.0), small, tk.text);
        let say = if p.paused {
            Some(t("Paused. Press P to go on."))
        } else if !car.stands() {
            Some(t("Press R to put it back on its wheels."))
        } else if !p.drives {
            Some(t("It can't drive yet: see on the right what is missing."))
        } else if !p.driven {
            Some(if p.steers() { t("Drive with W, A, S and D or the arrows.") } else { t("Drive with W and S or the arrows.") })
        } else {
            None
        };
        if let Some(s) = say {
            let g = painter.layout_no_wrap(s.to_string(), FontId::proportional(15.0), tk.text);
            let r = Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 34.0), g.size() + Vec2::new(28.0, 14.0));
            painter.rect_filled(r, 10.0, tk.panel.gamma_multiply(0.94));
            painter.galley(r.center() - g.size() / 2.0, g, tk.text);
        }
    }
}

/// The sign for the middle of the weight: a disc in four quarters.
fn draw_middle(p: &egui::Painter, c: Pos2, r: f32) {
    p.circle_filled(c, r + 1.5, Color32::BLACK);
    p.circle_filled(c, r, Color32::WHITE);
    for from in [0.0f32, std::f32::consts::PI] {
        let mut pts = vec![c];
        pts.extend((0..=8).map(|k| from + std::f32::consts::FRAC_PI_2 * k as f32 / 8.0).map(|a| c + Vec2::new(a.cos(), a.sin()) * r));
        p.add(egui::Shape::convex_polygon(pts, Color32::BLACK, Stroke::NONE));
    }
}

/// The car from above: its wheels with what each carries, and the middle of its weight.
fn draw_feet(ui: &mut egui::Ui, car: &Car, tk: &look::Tokens) {
    let feet = car.feet();
    if feet.is_empty() {
        return;
    }
    let reach = |k: usize, own: usize| feet.iter().map(|f| f[k].abs() + f[own]).fold(40.0, f64::max) as f32;
    let (long, wide) = (reach(0, 2), reach(1, 3));
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 170.0), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 8.0, tk.panel_header);
    let k = ((r.height() - 34.0) / 2.0 / long).min((r.width() - 90.0) / 2.0 / wide);
    let c = r.center() + Vec2::new(0.0, 5.0);
    p.text(Pos2::new(c.x, r.top() + 9.0), Align2::CENTER_CENTER, t("Front"), FontId::proportional(10.5), tk.text_dim);
    let most = feet.iter().map(|f| f[4]).fold(1.0, f64::max);
    for f in &feet {
        let at = c + Vec2::new(f[1] as f32, -f[0] as f32) * k;
        let w = Rect::from_center_size(at, Vec2::new((2.0 * f[3] as f32 * k).max(7.0), 2.0 * f[2] as f32 * k));
        p.rect_filled(w, 3.0, tk.accent.gamma_multiply(0.15 + 0.85 * (f[4] / most) as f32));
        p.rect_stroke(w, 3.0, Stroke::new(1.0, tk.border), egui::StrokeKind::Inside);
        let (x, side) = if f[1] < 0.0 { (w.left() - 5.0, Align2::RIGHT_CENTER) } else { (w.right() + 5.0, Align2::LEFT_CENTER) };
        p.text(Pos2::new(x, at.y), side, format!("{:.0}{}", f[4], t(" g")), FontId::proportional(11.5), tk.text);
    }
    draw_middle(&p, c, 6.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::motion::drive::tests::{model, robot};

    fn playing((lib, parts, weights): (crate::ldraw::Library, Vec<crate::ldraw::Instance>, crate::clutch::Weights)) -> Editor {
        let mut ed = Editor::headless();
        (ed.lib, ed.instances) = (lib, parts);
        ed.clutch_weights = Some(std::sync::Arc::new(weights));
        ed
    }

    /// Drives for that long; how far it went the way it looked, how far to the right and how far it turned (degrees).
    fn drive(p: &mut Play, w: &Wish, seconds: f64) -> [f64; 3] {
        let c = p.car.as_ref().unwrap();
        let (from, way) = (c.weight().1, c.heading());
        for _ in 0..(seconds * 60.0) as i32 {
            p.run(1.0 / 60.0, w);
        }
        let c = p.car.as_ref().unwrap();
        let (gone, now, right) = (c.weight().1 - from, c.heading(), way.cross(DVec3::NEG_Y));
        [gone.dot(way), gone.dot(right), now.dot(right).atan2(now.dot(way)).to_degrees()]
    }

    #[test]
    fn a_car_goes_where_the_keys_say() {
        let mut ed = playing(model(40));
        let p = ed.play();
        assert!(p.drives && !p.steers() && p.trouble.is_empty(), "{:?}", p.trouble);
        let go = Wish { ahead: 1.0, ..Wish::default() };
        let [ahead, side, _] = drive(p, &go, 2.0);
        assert!(ahead > 800.0 && side.abs() < 20.0, "{ahead} {side}");
        // Its other end as the front: the same key goes the other way.
        let was = p.car.as_ref().unwrap().heading();
        p.restart();
        p.flip();
        assert!(drive(p, &go, 2.0)[0] > 800.0);
        assert!(p.car.as_ref().unwrap().heading().dot(was) < -0.9);
        // Brakes stop it, and once it rests nothing is worked out any more.
        drive(p, &Wish { brake: true, ..Wish::default() }, 1.5);
        assert!(p.car.as_ref().unwrap().speed().abs() < 0.001 && !p.run(0.02, &Wish::default()));
        // More power, more speed.
        p.restart();
        p.power = 2.0;
        assert!(drive(p, &go, 2.0)[0] > 1500.0);
    }

    #[test]
    fn a_motor_on_each_side_steers_like_a_tank() {
        let mut ed = playing(robot());
        let p = ed.play();
        assert!(p.drives && p.steers(), "{:?}", p.controls.iter().map(|c| c.job).collect::<Vec<_>>());
        let [ahead, _, turned] = drive(p, &Wish { ahead: 1.0, ..Wish::default() }, 1.5);
        assert!(ahead > 400.0 && turned.abs() < 5.0, "{ahead} {turned}");
        // The way it is told, on the spot, ahead and back alike, and not like a top.
        for (right, ahead) in [(1.0, 0.0), (-1.0, 0.0), (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0)] {
            p.restart();
            let [_, _, turned] = drive(p, &Wish { right, ahead, ..Wish::default() }, 0.6);
            assert!((12.0..110.0).contains(&(turned * right)), "{right} {ahead}: {turned}");
        }
        // It stands on the floor at once, with all of its weight.
        p.restart();
        let c = p.car.as_ref().unwrap();
        assert!((c.balance().iter().sum::<f64>() - c.weight().0).abs() < 0.05 * c.weight().0, "{:?} of {}", c.balance(), c.weight().0);
    }

    #[test]
    fn it_says_what_is_missing() {
        let mut m = model(40);
        // Without its motor.
        m.1.remove(1);
        let mut ed = playing(m);
        assert!(!ed.play().drives && ed.play().trouble[0].contains("no motor"), "{:?}", ed.play().trouble);
        // A wheel beside its axle, and a part that stands somewhere else.
        let mut m = model(40);
        m.1[3].m.w_axis.y += 6.0;
        let mut far = m.1[0].clone();
        far.m.w_axis.x += 900.0;
        m.1.push(far);
        let mut ed = playing(m);
        let p = ed.play();
        assert!(p.trouble.iter().any(|s| s.contains("not on an axle: 1.")) && p.trouble.iter().any(|s| s.ends_with("behind: 1")), "{:?}", p.trouble);
        // None on an axle: whatever the motor does, it doesn't drive.
        let mut m = model(40);
        m.1.iter_mut().filter(|i| i.name.starts_with("wheel")).for_each(|i| i.m.w_axis.y += 6.0);
        let mut ed = playing(m);
        assert!(!ed.play().drives && ed.play().trouble.iter().any(|s| s.contains("axle: 4")), "{:?}", ed.play().trouble);
        // Nothing at all.
        ed.instances.clear();
        ed.edits += 1;
        assert!(ed.play().car.is_none() && ed.play().trouble.len() == 1);
    }

    #[test]
    fn the_camera_follows_behind() {
        let mut ed = playing(model(40));
        let p = ed.play();
        drive(p, &Wish { ahead: 1.0, ..Wish::default() }, 2.0);
        for _ in 0..200 {
            p.look(0.02);
        }
        let mut cam = p.look(0.02);
        let (_, floor) = p.scene(&mut cam, 1.5, true);
        let c = p.car.as_ref().unwrap();
        // It looks the way the car goes, and has it in the middle of the picture.
        assert!(-cam.dir().dot(c.heading().as_vec3()) > 0.8);
        let q = floor.view.project_point3((c.weight().1 - p.base()).as_vec3());
        assert!(q.x.abs() < 0.05 && q.y.abs() < 0.2, "{q}");
    }
}
