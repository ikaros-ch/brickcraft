//! Play's panel: why it doesn't drive, the keys of the car and of each motor, and its weight.

use super::keys::{Axis, Input, Kind, LetGo, Now, Own, Spot, SLOWEST, SPOTS, axis_name};
use super::{Ask, Play, Slot, draw_middle};
use crate::App;
use crate::i18n::t;
use crate::look;
use crate::motion::drive::{Car, Job};
use eframe::egui::{self, Align2, FontId, Pos2, Rect, Sense, Stroke, Vec2};

/// How wide the boxes of the keys and of a controller are, when there is one.
const BOXES: [f32; 2] = [54.0, 90.0];
/// How wide those of the keys are when there is none.
const ALONE: f32 = 86.0;

const CAR: [&str; 6] = ["Ahead", "Back", "Left", "Right", "Brake", "Clutch"];

/// What a controller is called in the panel.
fn called(kind: Kind, name: &str) -> String {
    match kind {
        Kind::Xbox => t("Xbox controller").to_string(),
        Kind::DualShock => "DualShock".to_string(),
        Kind::DualSense => "DualSense".to_string(),
        _ => name.to_string(),
    }
}

fn wrapped(ui: &mut egui::Ui, s: egui::RichText) {
    ui.add(egui::Label::new(s).wrap());
}

fn angle(at: f64) -> String {
    format!("{at:.0}°")
}

impl Play {
    fn slot_name(&self, s: Slot) -> String {
        match s {
            Slot::Car(k) => t(CAR[k]).to_string(),
            Slot::Motor(k, _) => self.controls[k].name.clone(),
            Slot::Spot(k, n) => format!("{} {}", self.controls[k].name, angle(self.controls[k].own.spots.get(n).map_or(0.0, |s| s.at))),
        }
    }

    /// That it is out of gear, and which keys (or buttons of the controller) change gear.
    pub(super) fn gear_note(&self, kind: Option<Kind>) -> String {
        let s = t("It is out of gear: no motor turns its wheels now.");
        let own = |k: Option<Kind>| -> Vec<String> {
            let c = self.controls.iter().filter(|c| c.shifts());
            c.flat_map(|c| &c.by).filter_map(|b| b.iter().find(|i| k.map_or(!i.pad(), |k| i.on(k)))).map(|i| i.name(k.unwrap_or(Kind::Xbox))).collect()
        };
        let mut all = own(None);
        kind.into_iter().for_each(|k| all.extend(own(Some(k))));
        if all.is_empty() { s.to_string() } else { format!("{s} {} {}.", t("Change gear with"), all.join(", ")) }
    }

    /// What drives it, in words, as long as nobody has.
    pub(super) fn how_to_drive(&self, kind: Option<Kind>) -> String {
        let steers = self.steers();
        let ways: &[usize] = if steers { &[0, 2, 1, 3] } else { &[0, 1] };
        let plain = super::Drive::default();
        let keys = |b: &[Input]| b.iter().filter(|i| !i.pad()).copied().collect::<Vec<_>>();
        let who = self.who();
        let mut s = if ways.iter().all(|k| keys(&self.drive.of(who)[*k]) == keys(&plain.of(who)[*k])) {
            t(match (self.two(), who, steers) {
                (true, 1, _) => "Drive with the arrows.",
                (true, _, true) => "Drive with W, A, S and D.",
                (true, _, false) => "Drive with W and S.",
                (false, _, true) => "Drive with W, A, S and D or the arrows.",
                _ => "Drive with W and S or the arrows.",
            })
            .to_string()
        } else {
            let own: Vec<String> = ways.iter().filter_map(|k| keys(&self.by(Slot::Car(*k))).first().map(|i| i.name(Kind::Xbox))).collect();
            if own.is_empty() { String::new() } else { format!("{} {}.", t("Drive with"), own.join(", ")) }
        };
        if let Some(k) = kind {
            let first = |w: usize| self.by(Slot::Car(w)).iter().find(|i| i.on(k)).map(|i| i.name(k));
            let own: Vec<String> = ways.iter().filter_map(|w| first(*w)).collect();
            if !own.is_empty() {
                s = format!("{s}\n{} {}.", t("On the controller:"), own.join(", ")).trim().to_string();
            }
        }
        s
    }

    /// A box with the key of `slot`: on the keyboard and the mouse, or on a controller of that kind. A click asks for another.
    fn key_box(&mut self, ui: &mut egui::Ui, tk: &look::Tokens, slot: Slot, kind: Option<Kind>, width: f32, now: &Now) {
        let own: Vec<Input> = self.by(slot).iter().filter(|i| kind.map_or(!i.pad(), |k| i.on(k))).copied().collect();
        let named = |i: &Input| i.name(kind.unwrap_or(Kind::Xbox));
        let asks = self.asks.as_ref().is_some_and(|a| a.slot == slot);
        // Who else listens to it.
        let also: Vec<String> = self.slots().into_iter().filter(|s| *s != slot && self.by(*s).iter().any(|i| own.contains(i))).map(|s| self.slot_name(s)).collect();
        let (r, resp) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click());
        let far = now.of(&own) as f32;
        let fill = if asks { tk.accent_soft } else if resp.hovered() { tk.hover } else { tk.panel_header };
        let edge = if asks || far > 0.0 { tk.accent } else if also.is_empty() { tk.border } else { tk.warning };
        let p = ui.painter();
        p.rect_filled(r, 5.0, fill);
        if far > 0.0 && !asks {
            // How far it is pressed.
            p.rect_filled(Rect::from_min_size(r.min, Vec2::new(r.width() * far, r.height())), 5.0, tk.accent.gamma_multiply(0.45));
        }
        p.rect_stroke(r, 5.0, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        let text = if asks { "...".to_string() } else { own.first().map_or("-".into(), named) };
        // A long name is written smaller.
        let size = [13.0, 11.5, 10.0].into_iter().find(|s| crate::ribbon::text_width(ui, &text, *s) <= r.width() - 6.0).unwrap_or(10.0);
        let mut job = egui::text::LayoutJob::simple_singleline(text, FontId::proportional(size), if own.is_empty() && !asks { tk.text_dim } else { tk.text });
        job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 5.0);
        let g = ui.fonts_mut(|f| f.layout_job(job));
        p.galley(r.center() - g.size() / 2.0, g, tk.text);
        let mut tip = if own.is_empty() { String::new() } else { format!("{}. ", own.iter().map(named).collect::<Vec<_>>().join(", ")) };
        if !also.is_empty() {
            tip += &format!("{} {}. ", t("The same key also does this:"), also.join(", "));
        }
        tip += t("Click to choose another.");
        if resp.on_hover_text(tip).clicked() {
            self.asks = if asks { None } else { Some(Ask { slot, held: now.clone() }) };
        }
    }

    /// One line of the panel: what is done, and the keys that do it.
    fn key_row(&mut self, ui: &mut egui::Ui, tk: &look::Tokens, what: &str, slot: Slot, kind: Option<Kind>, now: &Now) {
        ui.horizontal(|ui| {
            let keys = if kind.is_some() { BOXES[0] } else { ALONE };
            let boxes = keys + kind.map_or(0.0, |_| BOXES[1] + ui.spacing().item_spacing.x);
            let w = ui.available_width() - boxes - ui.spacing().item_spacing.x;
            ui.allocate_ui_with_layout(Vec2::new(w.max(40.0), 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_min_width(w.max(40.0));
                ui.add(egui::Label::new(egui::RichText::new(t(what)).color(tk.text)).truncate());
            });
            self.key_box(ui, tk, slot, None, keys, now);
            if kind.is_some() {
                self.key_box(ui, tk, slot, kind, BOXES[1], now);
            }
        });
    }

    /// Which stick or trigger pushes these two by degrees, and how far it is pushed now.
    fn axis_row(&mut self, ui: &mut egui::Ui, tk: &look::Tokens, what: &str, pair: [Slot; 2], (kind, all): (Kind, &[Axis]), now: &Now) {
        let is = self.axis(pair, kind);
        let mut to = is;
        let named = |a: Option<Axis>| a.map_or(t("None").to_string(), |a| axis_name(a, kind));
        let also: Vec<String> = (is.iter().flat_map(|a| [Some(a.0), a.1]).flatten())
            .flat_map(|i| self.slots().into_iter().filter(|s| !pair.contains(s) && self.by(*s).contains(&i)).map(|s| self.slot_name(s)).collect::<Vec<_>>())
            .collect();
        ui.horizontal(|ui| {
            let wide = BOXES[0] + BOXES[1] + ui.spacing().item_spacing.x;
            let w = (ui.available_width() - wide - ui.spacing().item_spacing.x).max(40.0);
            ui.allocate_ui_with_layout(Vec2::new(w, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_min_width(w);
                ui.add(egui::Label::new(egui::RichText::new(t(what)).color(tk.text)).truncate());
            });
            let name = egui::RichText::new(named(is)).color(if !also.is_empty() { tk.warning } else if is.is_some() { tk.text } else { tk.text_dim });
            let r = egui::ComboBox::from_id_salt(format!("axis {pair:?}")).selected_text(name).width(wide).truncate().show_ui(ui, |ui| {
                ui.selectable_value(&mut to, None, named(None));
                for a in all {
                    ui.selectable_value(&mut to, Some(*a), named(Some(*a)));
                }
            });
            let mut tip = t("The farther you push it, the more it does.").to_string();
            if !also.is_empty() {
                tip = format!("{} {}. {tip}", t("The same key also does this:"), also.join(", "));
            }
            if let Some((one, other)) = is {
                // How far it is pushed, from the middle where it has two ways.
                let r = r.response.rect;
                let far = (now.of(&[one]) - other.map_or(0.0, |o| now.of(&[o]))) as f32;
                let (from, half) = if other.is_some() { (r.center().x, r.width() / 2.0) } else { (r.left(), r.width()) };
                let bar = Rect::from_two_pos(Pos2::new(from, r.bottom() - 3.0), Pos2::new(from + far * (half - 3.0), r.bottom()));
                ui.painter().rect_filled(bar, 1.0, tk.accent);
            }
            r.response.on_hover_text(tip);
        });
        if to != is {
            self.set_axis(pair, to, kind);
        }
    }

    /// What can be chosen for one motor.
    fn motor_choices(&mut self, ui: &mut egui::Ui, tk: &look::Tokens, k: usize, kind: Option<Kind>, axes: (Kind, &[Axis]), now: &Now) {
        let Some(m) = self.car.as_ref().and_then(|c| c.motors().get(k)).cloned() else { return };
        let (servo, good) = (m.servo, self.controls[k].good);
        if matches!(good, Job::Drives { .. } | Job::Steers { .. }) {
            let mut own = self.controls[k].own.own;
            if ui.checkbox(&mut own, t("Keys of its own")).on_hover_text(t("It no longer drives or steers the car, but turns with keys of its own.")).changed() {
                self.controls[k].own.own = own;
                self.assign();
            }
        }
        let other = self.controls[k].job() == Job::Other;
        if other {
            self.motor_keys(ui, tk, k, kind, axes, now);
            if self.controls[k].shifts() {
                wrapped(ui, egui::RichText::new(t("It changes gear: each press goes one gear on.")).small().color(tk.text_dim));
            }
            self.spot_choices(ui, tk, k, &m, kind, now);
        }
        // (a servo either stands where the stick does or turns as fast as it says)
        let sets = servo && self.axis([Slot::Motor(k, 0), Slot::Motor(k, 1)], axes.0).is_some();
        let reach = self.controls[k].reach(&m);
        let own = &mut self.controls[k].own;
        let line = |ui: &mut egui::Ui, what: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(t(what)).color(tk.text_dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| add(ui));
            });
        };
        let steers = !other && matches!(good, Job::Steers { .. });
        line(ui, if steers { "How far it steers" } else { "Speed" }, &mut |ui| {
            let mut x = own.speed * 100.0;
            ui.spacing_mut().slider_width = 90.0;
            if ui.add(egui::Slider::new(&mut x, SLOWEST * 100.0..=100.0).step_by(5.0).fixed_decimals(0).suffix(" %")).changed() {
                own.speed = x / 100.0;
            }
        });
        if !other {
            return;
        }
        line(ui, if sets { "The stick sets" } else { "When let go" }, &mut |ui| {
            let all: &[(LetGo, &str)] = if sets {
                &[(LetGo::Back, "where it stands"), (LetGo::Stays, "how fast it turns")]
            } else if servo {
                &[(LetGo::Stays, "It stays there"), (LetGo::Back, "It goes back"), (LetGo::GoesOn, "It goes on to the end")]
            } else {
                &[(LetGo::Stays, "It stops"), (LetGo::GoesOn, "It runs on")]
            };
            let named = all.iter().find(|a| a.0 == own.let_go).unwrap_or(&all[0]).1;
            egui::ComboBox::from_id_salt(("let-go", k)).selected_text(t(named)).width(130.0).show_ui(ui, |ui| {
                for (l, name) in all {
                    ui.selectable_value(&mut own.let_go, *l, t(name));
                }
            });
        });
        if own.let_go == LetGo::GoesOn {
            wrapped(ui, egui::RichText::new(t("Press the key once, and once more to stop or to go back.")).small().color(tk.text_dim));
        }
        if servo {
            let (low, high) = m.knows();
            line(ui, "Turns from", &mut |ui| {
                let [mut from, mut to] = reach;
                fn drag(x: &mut f64, range: std::ops::RangeInclusive<f64>) -> egui::DragValue<'_> {
                    egui::DragValue::new(x).range(range).speed(1.0).fixed_decimals(0).suffix("°")
                }
                // (laid out from the right)
                if ui.add(drag(&mut to, from..=high)).changed() {
                    own.to = Some(to.round());
                }
                ui.label(egui::RichText::new(t("to")).color(tk.text_dim));
                if ui.add(drag(&mut from, low..=to)).changed() {
                    own.from = Some(from.round());
                }
            });
        }
        ui.checkbox(&mut own.turned, t("Turn it the other way round"));
    }

    fn motor_keys(&mut self, ui: &mut egui::Ui, tk: &look::Tokens, k: usize, kind: Option<Kind>, axes: (Kind, &[Axis]), now: &Now) {
        self.key_row(ui, tk, "One way", Slot::Motor(k, 0), kind, now);
        self.key_row(ui, tk, "Other way", Slot::Motor(k, 1), kind, now);
        self.axis_row(ui, tk, "Stick, trigger", [Slot::Motor(k, 0), Slot::Motor(k, 1)], axes, now);
    }

    /// The angles that it goes to at a press, each with its keys, and a button for one more.
    fn spot_choices(&mut self, ui: &mut egui::Ui, tk: &look::Tokens, k: usize, m: &crate::motion::Motor, kind: Option<Kind>, now: &Now) {
        let (low, high) = m.knows();
        let mut gone = None;
        for n in 0..self.controls[k].own.spots.len() {
            ui.horizontal(|ui| {
                let c = &mut self.controls[k];
                ui.label(egui::RichText::new(t("Go to")).color(tk.text));
                let mut at = c.own.spots[n].at;
                if ui.add(egui::DragValue::new(&mut at).range(low..=high).speed(1.0).fixed_decimals(0).suffix("°")).on_hover_text(t("Drag it, or click and type. The motor shows it at once.")).changed() {
                    c.own.spots[n].at = at.round();
                    c.turn_to(at.round());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("×").on_hover_text(t("Remove")).clicked() {
                        gone = Some(n);
                    }
                    if kind.is_some() {
                        self.key_box(ui, tk, Slot::Spot(k, n), kind, BOXES[1], now);
                    }
                    self.key_box(ui, tk, Slot::Spot(k, n), None, if kind.is_some() { BOXES[0] } else { ALONE }, now);
                });
            });
        }
        if let Some(n) = gone {
            self.asks = None;
            self.controls[k].own.spots.remove(n);
            self.assign();
            self.assign();
        }
        let count = self.controls[k].own.spots.len();
        if count < SPOTS && ui.button(t("+ Key for an angle")).on_hover_text(t("One press turns it to exactly that angle. It begins with where it stands now: then press the key.")).clicked() {
            let at = (m.built + m.angle.to_degrees()).clamp(low, high).round();
            self.controls[k].own.spots.push(Spot { at, by: vec![], second: vec![] });
            self.assign();
            self.asks = Some(Ask { slot: Slot::Spot(k, count), held: now.clone() });
        }
    }

    fn controls_panel(&mut self, ui: &mut egui::Ui, tk: &look::Tokens, pad: Option<(Kind, String)>, (all, (kept, unsure)): (&[Axis], (bool, bool)), now: &Now) {
        let kind = pad.as_ref().map(|p| p.0);
        let axes = (kind.unwrap_or(Kind::Xbox), all);
        match &pad {
            Some(_) => {}
            None if unsure => wrapped(ui, egui::RichText::new(t("Press something on the second controller, and it is this player's.")).small().color(tk.text_dim)),
            None if kept => wrapped(ui, egui::RichText::new(t("A controller is connected, but another program (HidHide or DS4Windows) hides it from BrickCraft.")).small().color(tk.warning)),
            None => wrapped(ui, egui::RichText::new(t("A controller works too: connect it by cable or Bluetooth.")).small().color(tk.text_dim)),
        }
        for s in self.slots().into_iter().filter(|s| matches!(s, Slot::Car(_))) {
            let Slot::Car(k) = s else { continue };
            self.key_row(ui, tk, CAR[k], s, kind, now);
        }
        if self.goes() {
            ui.add_space(2.0);
            ui.label(egui::RichText::new(t("With a stick, a trigger or the mouse:")).small().color(tk.text_dim));
            self.axis_row(ui, tk, "Ahead, back", [Slot::Car(0), Slot::Car(1)], axes, now);
        }
        if self.steers() {
            self.axis_row(ui, tk, "Right, left", [Slot::Car(3), Slot::Car(2)], axes, now);
        }
        if self.drives && !self.goes() {
            wrapped(ui, egui::RichText::new(t("All of its motors have keys of their own.")).color(tk.text_dim));
        } else if self.drives && !self.steers() {
            wrapped(ui, egui::RichText::new(t("No motor steers it, so it only goes straight.")).color(tk.text_dim));
        }
        ui.add_space(4.0);
        ui.label(egui::RichText::new(t("Motors")).strong().size(14.0).color(tk.text));
        self.pointed = None;
        for k in 0..self.controls.len() {
            if self.controls[k].good == Job::Nothing {
                continue;
            }
            let c = &self.controls[k];
            let gear = self.gear(k).filter(|_| c.job() == Job::Other);
            let does = match c.job() {
                Job::Drives { .. } => "drives",
                Job::Steers { .. } => "steers",
                _ => "",
            };
            let (name, open) = (c.name.clone(), self.open == Some(k));
            let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
            let p = ui.painter();
            if resp.hovered() || open {
                p.rect_filled(r, 5.0, if resp.hovered() { tk.hover } else { tk.panel_header });
            }
            let at = r.left_center() + Vec2::new(9.0, 0.0);
            let tip = if open { [Vec2::new(-4.0, -2.5), Vec2::new(4.0, -2.5), Vec2::new(0.0, 3.5)] } else { [Vec2::new(-2.5, -4.0), Vec2::new(3.5, 0.0), Vec2::new(-2.5, 4.0)] };
            p.add(egui::Shape::convex_polygon(tip.map(|v| at + v).to_vec(), tk.text_dim, Stroke::NONE));
            let right = p.text(r.right_center() - Vec2::new(6.0, 0.0), Align2::RIGHT_CENTER, gear.as_deref().unwrap_or(t(does)), FontId::proportional(12.0), tk.text_dim);
            // A long name is cut short before its number or its side, which tell it from the others.
            let (name, last) = match name.rfind(" (") {
                Some(at) if name.ends_with(')') => name.split_at(at),
                _ => (name.as_str(), ""),
            };
            let last = ui.painter().layout_no_wrap(last.to_string(), FontId::proportional(13.0), tk.text);
            let mut job = egui::text::LayoutJob::simple_singleline(name.to_string(), FontId::proportional(13.0), tk.text);
            job.wrap = egui::text::TextWrapping::truncate_at_width(right.left() - r.left() - 26.0 - last.size().x);
            let g = ui.fonts_mut(|f| f.layout_job(job));
            let at = Pos2::new(r.left() + 20.0, r.center().y - g.size().y / 2.0);
            let end = at + Vec2::new(g.size().x, 0.0);
            ui.painter().galley(at, g, tk.text);
            ui.painter().galley(end, last, tk.text);
            if resp.hovered() || open {
                self.pointed = Some(k);
            }
            if resp.on_hover_text(t("Its keys, how fast it turns and which way")).clicked() {
                self.open = if open { None } else { Some(k) };
            }
            if open {
                ui.indent(("motor", k), |ui| self.motor_choices(ui, tk, k, kind, axes, now));
            } else if self.controls[k].job() == Job::Other {
                ui.indent(("keys", k), |ui| {
                    self.motor_keys(ui, tk, k, kind, axes, now);
                    for n in 0..self.controls[k].own.spots.len() {
                        let what = format!("{} {}", t("Go to"), angle(self.controls[k].own.spots[n].at));
                        self.key_row(ui, tk, &what, Slot::Spot(k, n), kind, now);
                    }
                });
            }
        }
        let plain = super::Drive::default();
        let changed = self.drive.by != plain.by || self.drive.second != plain.second || self.controls.iter().any(|c| c.own != Own::default());
        if changed && ui.button(t("As they were at first")).on_hover_text(t("Gives all motors the keys and settings they had at first.")).clicked() {
            (self.drive.by, self.drive.second) = (plain.by, plain.second);
            self.controls.iter_mut().for_each(|c| c.own = Own::default());
            self.assign();
        }
    }
}

impl App {
    pub(crate) fn play_side(&mut self, ui: &mut egui::Ui) {
        // (all that it shows and changes is of the player who was chosen there)
        let shows = self.stage.shows;
        self.take_seat(shows);
        self.player_side(ui);
        let p = self.play();
        if p.knows_more() {
            p.tell_mate();
        }
        self.take_seat(0);
    }

    fn player_side(&mut self, ui: &mut egui::Ui) {
        let tk = look::current(ui.ctx());
        let who = self.play().who();
        let pad = self.pad_of(who);
        let kept = self.pads.as_ref().is_some_and(|p| p.kept());
        let axes = super::keys::axes(pad.as_ref().map_or(Kind::Xbox, |p| p.kind), &pad.as_ref().map_or(vec![], |p| p.numbered()));
        let own = pad.clone();
        let pad = pad.map(|p| (p.kind, p.name));
        // (one that may only be the other's copy is found once it does something of its own)
        let kept = (kept, who == 1 && self.pads.as_ref().is_some_and(|p| p.unsure()));
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            // (beside the bar that comes up when it is longer than the window)
            ui.set_max_width(ui.available_width() - 6.0);
            let head = |ui: &mut egui::Ui, s: &str| {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(t(s)).strong().size(14.0).color(tk.text));
            };
            let g = &self.play().ground;
            if g.count() > 0 || g.picked.is_some() || g.under().is_some() {
                head(ui, "On the floor");
                self.floor_panel(ui, &tk);
            }
            if self.play().two() {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    for (k, name) in ["Player 1", "Player 2"].into_iter().enumerate() {
                        if ui.selectable_label(who == k, egui::RichText::new(t(name)).strong().size(14.0)).on_hover_text(t("Whose car, keys and controller are shown here")).clicked() {
                            self.stage.shows = k;
                        }
                    }
                });
                if who == 1 {
                    let name = self.play().guest().map_or(t("the same as player 1's").to_string(), |o| o.name.clone());
                    let name = if name.chars().count() > 26 { name.chars().take(25).chain(['…']).collect() } else { name };
                    let label = format!("{} {name}", t("Car:"));
                    let r = crate::ribbon::small_menu_button(ui, &label, crate::ribbon::text_width(ui, &label, 12.0) + 32.0, &t("Which car player 2 drives"));
                    let (open, mut chosen) = (self.path.clone(), None);
                    let p = self.play();
                    egui::Popup::menu(&r).show(|ui| chosen = super::two::choices(ui, &tk, p, open.as_deref()));
                    if let Some(c) = chosen {
                        self.take_seat(0);
                        return self.choose_second(c);
                    }
                }
            }
            let p = self.play();
            let notes = p.notes();
            if !notes.is_empty() {
                head(ui, if p.drives { "Good to know" } else { "Why it doesn't drive" });
                for s in &notes {
                    ui.horizontal_top(|ui| {
                        ui.colored_label(if p.drives { tk.text_dim } else { tk.warning }, "•");
                        ui.add(egui::Label::new(egui::RichText::new(s).color(tk.text)).wrap());
                    });
                }
            }
            if !p.starves.is_empty() {
                head(ui, "Why the engine doesn't start");
                for why in &p.starves {
                    ui.horizontal_top(|ui| {
                        ui.colored_label(tk.warning, "•");
                        ui.add(egui::Label::new(egui::RichText::new(why).color(tk.text)).wrap());
                    });
                }
                wrapped(ui, egui::RichText::new(t("To lay a cable or a hose: in Build, press Flexible, then click its two ends.")).color(tk.text_dim));
            }
            if !p.dead.is_empty() {
                head(ui, "No power");
                for (k, why) in &p.dead {
                    ui.horizontal_top(|ui| {
                        ui.colored_label(tk.warning, "•");
                        ui.add(egui::Label::new(egui::RichText::new(format!("{}: {why}", p.controls[*k].name)).color(tk.text)).wrap());
                    });
                }
                if p.dead.iter().any(|d| crate::wiring::wants_cable(&d.1)) {
                    wrapped(ui, egui::RichText::new(t(crate::wiring::LAY)).color(tk.text_dim));
                }
            }
            if !p.drives && p.other.is_none() && ui.button(t("Try the example car")).clicked() {
                return self.go_to(&ui.ctx().clone(), crate::Next::Car);
            }
            let p = self.play();
            if p.controls.iter().any(|c| c.good != Job::Nothing) {
                head(ui, "Controls");
                let two = self.play().two();
                if let Some(p) = &mut self.pads {
                    pad_choices(ui, &tk, p, own);
                    if two && !p.all().is_empty() && ui.button(t("Swap the controllers")).on_hover_text(t("The first controller is for player 1 and the second for player 2. This changes that round.")).clicked() {
                        p.swap();
                    }
                }
                let p = self.play();
                let now = p.before.clone();
                p.controls_panel(ui, &tk, pad, (&axes, kept), &now);
            }
            let p = self.play();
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
                    line(ui, "On parts that drag", body);
                }
                for tyre in car.tyres() {
                    let [_, grass, road, loose, wet, ice] = tyre.grips;
                    let row = ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(t("Tyres")).color(tk.text_dim));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(format!("{}, {:.0} mm", t(crate::motion::tread::kind(tyre.open)), tyre.wide)).color(tk.text));
                        });
                    });
                    let grips = [("on a road", road), ("on grass", grass), ("on sand and gravel", loose), ("in mud and water", wet), ("on ice", ice)];
                    let list = grips.map(|(on, g)| format!("{} {g:.2}", t(on))).join("\n");
                    let tip = t("How well they grip now, by their tread, their width and the weight on them. Smooth tyres are best on a road, tyres with deep grooves off it. On soft ground wide tyres hold better.");
                    let width = if tyre.width.is_empty() { String::new() } else { format!("\n{}", t(tyre.width)) };
                    row.response.on_hover_text(format!("{tip}\n{list}{width}"));
                }
                ui.checkbox(&mut p.show_middle, t("Show the middle of the weight")).on_hover_text(t("A black and white mark in the car. The higher it is, the sooner the car tips over."));
                if p.guessed {
                    ui.add(egui::Label::new(egui::RichText::new(t("Without Stud.io the weights are worked out from the size of the parts.")).small().color(tk.text_dim)).wrap());
                }
            }
        });
        // A box or a slider just clicked doesn't take the keys that drive.
        let ctx = ui.ctx();
        if !ctx.text_edit_focused() {
            ctx.memory_mut(|m| m.focused().into_iter().for_each(|f| m.surrender_focus(f)));
        }
    }
}

/// How far a steering wheel is turned, and whether the controller shakes.
fn pad_choices(ui: &mut egui::Ui, tk: &look::Tokens, pads: &mut super::pads::Pads, pad: Option<super::pads::Pad>) {
    let Some(pad) = pad else { return };
    let was = pads.set.clone();
    let id = egui::Id::new("pad-choices");
    wrapped(ui, egui::RichText::new(format!("{} {}", t("Connected:"), called(pad.kind, &pad.name))).color(tk.accent));
    if pad.kind.numbers() {
        let tip = if pad.kind == Kind::Wheel { "For the buttons and the pedals, click a box and press what you want there." } else { "BrickCraft doesn't know this controller: click a box and press what you want there." };
        wrapped(ui, egui::RichText::new(t(tip)).small().color(tk.text_dim));
    }
    if let Some(made) = pad.wheel {
        let line = |ui: &mut egui::Ui, what: &str, tip: &str, x: &mut f32, range: std::ops::RangeInclusive<f32>| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(t(what)).color(tk.text)).on_hover_text(t(tip));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(egui::DragValue::new(x).range(range).speed(1.0).fixed_decimals(0).suffix("°")).on_hover_text(t(tip)).changed()
                })
                .inner
            })
            .inner
        };
        let set = &mut pads.set;
        let mut whole = set.whole.unwrap_or(made);
        line(ui, "Full steering at", "How far you turn the wheel to each side until the car steers all the way. Less: you turn it less.", &mut set.lock, super::pads::LOCKS);
        if line(ui, "The wheel turns in all", "How far your wheel turns from one end to the other. Change this if you set something else in the wheel's own program.", &mut whole, super::pads::WHOLE) {
            set.whole = Some(whole).filter(|w| *w != made);
        }
    }
    if pad.shakes.is_some() {
        ui.checkbox(&mut pads.set.rumble, t("Rumble")).on_hover_text(t("The controller or the wheel shakes when the car crashes or comes down hard."));
    }
    // (kept once the mouse lets go)
    let changed = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) || was != pads.set;
    let done = changed && !ui.input(|i| i.pointer.any_down());
    if done {
        pads.save();
    }
    ui.data_mut(|d| d.insert_temp(id, changed && !done));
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

