//! What a part tells when the mouse points at it: a tyre how well it grips on every ground, a motor how fast and strong
//! it is. While building it tells what the part can do by itself, in Play what it does right now.

use crate::i18n::{greek, t};
use crate::ldraw::Library;
use crate::look;
use crate::motion::drive::{self, Does, Tyre, Works};
use eframe::egui::{self, Pos2, Rect, Sense, Vec2};
use glam::DVec3;

/// A line of the card: what it is about, how much of the most that is (0 to 1), in numbers, and whether it counts now.
#[derive(Clone, PartialEq, Debug)]
pub struct Row {
    pub what: String,
    pub share: Option<f32>,
    pub value: String,
    pub now: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Card {
    pub title: String,
    pub rows: Vec<Row>,
    pub notes: Vec<String>,
}

/// The grounds that tyres are told for, with their numbers in `Tyre::grips`.
const GROUNDS: [(&str, usize); 5] = [("on a road", 2), ("on grass", 1), ("on sand and gravel", 3), ("in mud and water", 4), ("on ice", 5)];

/// A number as short as it can be: 1730, 40, 7.5, 0.63.
pub fn short(x: f64) -> String {
    let s = match x.abs() {
        a if a >= 19.95 => format!("{x:.0}"),
        a if a >= 0.995 => format!("{x:.1}"),
        _ => format!("{x:.2}"),
    };
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// `405 rpm`, `11 N cm` and `1.2 W`.
pub fn numbers(d: &Does) -> [String; 3] {
    [format!("{} {}", short(d.rpm), t("rpm")), format!("{} {}", short(d.ncm), t("N cm")), format!("{} {}", short(d.watts()), t("W"))]
}

fn plain(what: &str, value: String) -> Row {
    Row { what: t(what).to_string(), share: None, value, now: true }
}

/// What the three `numbers` are. (The power in watts has another word in Greek than the strength chosen in Play.)
fn names() -> [&'static str; 3] {
    [if greek() { "Ταχύτητα" } else { "Speed" }, if greek() { "Ροπή" } else { "Torque" }, if greek() { "Ισχύς" } else { "Power" }]
}

const FREE: &str = "Speed with nothing to turn, torque when it is held fast, and the most power it gives in between.";
const GUESS: &str = "Nobody has measured this motor yet: these numbers are a guess.";

/// What a motor or a tyre can do by itself; None for all other parts.
pub fn alone(lib: &mut Library, name: &str) -> Option<Card> {
    let title = crate::ldraw::shown_name(name, &lib.description(name));
    if let Some(x) = drive::tyre(lib, name) {
        let mut c = tyre(&x, None);
        c.title = title;
        c.notes.push(t("With the usual weight for its width. In Play, what it really carries counts.").to_string());
        return Some(c);
    }
    let all = motors(lib, name);
    if all.is_empty() {
        return None;
    }
    let mut c = Card { title, ..Card::default() };
    let several = all.len() > 1;
    for (what, d) in &all {
        if several {
            c.rows.push(Row { what: what.clone(), share: None, value: String::new(), now: true });
        }
        c.rows.extend(names().into_iter().zip(numbers(d)).map(|(n, v)| plain(n, v)));
    }
    c.notes.push(t(FREE).to_string());
    if all.iter().any(|d| !d.1.known) {
        c.notes.push(t(GUESS).to_string());
    }
    Some(c)
}

/// What each output of a motor does, those that do the same only once, and what tells them apart.
pub fn motors(lib: &mut Library, name: &str) -> Vec<(String, Does)> {
    let mut all: Vec<(String, Does)> = Vec::new();
    let outputs = crate::motion::outputs(lib, name);
    let many = outputs.len() > 1;
    for (k, (ring, strong)) in outputs.into_iter().enumerate() {
        let servo = ring.kind == crate::motion::Kind::Servo;
        let which = if many { format!("{} {}", t("Hole"), k + 1) } else { String::new() };
        let own = Does::of(name, strong, servo);
        let round = Does::of(name, strong, false);
        if servo && strong.is_some() && own != round {
            all.push((t("As a servo").to_string(), own));
            all.push((t("Where it drives wheels").to_string(), round));
        } else {
            all.push((which, own));
        }
    }
    all.extend(lib.own_wheels(name).0.iter().map(|w| (t("Each wheel").to_string(), Does { rpm: w.motor[0] as f64, ncm: w.motor[1] as f64, known: true })));
    let mut out: Vec<(String, Does)> = Vec::new();
    for x in all {
        if !out.iter().any(|o| o.1 == x.1) {
            out.push(x);
        }
    }
    out
}

/// A tyre; `on`: the ground that it stands on.
pub fn tyre(x: &Tyre, on: Option<usize>) -> Card {
    let mut c = Card { title: t("Tyre").to_string(), ..Card::default() };
    c.rows.push(plain("Tread", t(crate::motion::tread::kind(x.open)).to_string()));
    c.rows.push(plain("Width", format!("{:.0} mm", x.wide)));
    if x.load > 0.0 {
        c.rows.push(plain("Carries", format!("{:.0}{}", x.load, t(" g"))));
    }
    c.rows.push(Row { what: t("Grip").to_string(), share: None, value: String::new(), now: true });
    // (the plain floor is as good as a road)
    let on = on.map(|g| if g == 0 { 2 } else { g });
    c.rows.extend(GROUNDS.iter().map(|(what, g)| Row { what: t(what).to_string(), share: Some(x.grips[*g] as f32), value: format!("{:.2}", x.grips[*g]), now: on.is_none_or(|o| o == *g) }));
    if !x.width.is_empty() {
        c.notes.push(t(x.width).to_string());
    }
    c
}

/// How a motor runs, each number with the most it can be: `312 / 405 rpm`.
pub fn running(w: &Works) -> [(f32, String); 3] {
    let [rpm, ncm, watts] = numbers(&w.most);
    let all = [(w.rpm, w.most.rpm, rpm), (w.ncm, w.most.ncm, ncm), (drive::watts(w.rpm, w.ncm), w.most.watts(), watts)];
    all.map(|(now, most, text)| ((now / most.max(1e-9)) as f32, format!("{} / {text}", short(now))))
}

/// A motor that runs; `dead`: why it has no power.
pub fn motor(name: &str, w: &Works, dead: Option<&str>) -> Card {
    let mut c = Card { title: name.to_string(), ..Card::default() };
    c.rows.extend(names().into_iter().zip(running(w)).map(|(what, (share, value))| Row { what: what.to_string(), share: Some(share), value, now: true }));
    c.notes.push(match dead {
        Some(why) => format!("{}: {why}", t("No power")),
        None => t("What it does now, and the most it can do.").to_string(),
    });
    if !w.most.known {
        c.notes.push(t(GUESS).to_string());
    }
    c
}

/// What the mouse rests on while building: what that was found for (the place, the view and the model), and the card.
pub struct Rest(String, Option<Card>);

/// How long the mouse rests on a part before it tells anything (seconds).
const WAIT: f32 = 0.3;

impl crate::editor::Editor {
    /// The card of the part under the mouse, once that has rested there for a moment. (Which part it is takes a while to
    /// find in a large model, so not while it moves.)
    pub fn told_by_part(&mut self, ctx: &egui::Context, at: Pos2) -> Option<&Card> {
        let (since, down) = ctx.input(|i| (i.pointer.time_since_last_movement(), i.pointer.any_down()));
        if down || self.placing.is_some() || self.tools.tool == crate::tools::Tool::Motion {
            return None;
        }
        if since < WAIT {
            ctx.request_repaint_after(std::time::Duration::from_secs_f32(WAIT - since + 0.01));
            return None;
        }
        let key = format!("{at:?} {:?} {} {}", self.cam.view_proj(self.aspect()), greek(), self.model_key());
        if self.tools.rest.as_ref().is_none_or(|r| r.0 != key) {
            let (o, d) = self.ray_at(at);
            let card = self.seen_part(o, d).and_then(|k| {
                let i = self.instances[k].clone();
                alone(&mut self.lib, &i.name).or_else(|| self.tyre_on(&i).and_then(|n| alone(&mut self.lib, &n)))
            });
            self.tools.rest = Some(Rest(key, card));
        }
        self.tools.rest.as_ref()?.1.as_ref()
    }

    /// The card of a piece in the palette, worked out once while the mouse stays on it.
    pub fn told_by_piece(&mut self, name: &str) -> Option<&Card> {
        let key = format!("{name} {}", greek());
        if self.tools.rest.as_ref().is_none_or(|r| r.0 != key) {
            let card = alone(&mut self.lib, name);
            self.tools.rest = Some(Rest(key, card));
        }
        self.tools.rest.as_ref()?.1.as_ref()
    }

    /// The tyre that is on a rim.
    fn tyre_on(&mut self, rim: &crate::ldraw::Instance) -> Option<String> {
        if !crate::motion::is_wheel(&self.lib.description(&rim.name)) {
            return None;
        }
        let near: Vec<crate::ldraw::Instance> = self.instances.iter().filter(|i| i.m.w_axis.distance(rim.m.w_axis) < 80.0).cloned().collect();
        let lib = &mut self.lib;
        let mut mid = |i: &crate::ldraw::Instance| i.m.transform_point3(lib.part(&i.name).body().center());
        let at = mid(rim);
        let on: Vec<String> = near.iter().filter(|i| mid(i).distance(at) < 16.0).map(|i| i.name.clone()).collect();
        on.into_iter().find(|n| drive::tyre(lib, n).is_some())
    }

    /// What the car's part that a line from `from` along `way` meets first tells in Play; None when that is neither a
    /// tyre nor a motor, or something else is before it.
    pub fn told_in_play(&mut self, from: DVec3, way: DVec3) -> Option<Card> {
        let (p, lib) = (self.play.as_ref()?, &mut self.lib);
        let hits = p.players().into_iter().filter_map(|p| p.car.as_ref()?.part_at(lib, from, way).map(|h| (p, h)));
        let (p, (k, far)) = hits.min_by(|a, b| a.1.1.total_cmp(&b.1.1))?;
        let c = p.car.as_ref()?;
        if c.world.things.iter().filter(|x| !x.gone).filter_map(|x| x.hit(from, way)).any(|x| x < far) {
            return None;
        }
        if let Some((x, on)) = c.tyre_at(k, from + way * far) {
            return Some(tyre(&x, on));
        }
        let mut own = c.motors().iter().enumerate().filter(|m| m.1.part == k && !m.1.by_hand).map(|(n, m)| {
            let dead = p.dead.iter().find(|d| d.0 == n).map(|d| d.1.as_str());
            let name = p.controls.get(n).map_or_else(|| lib.description(&c.name_of(m.part)), |c| c.name.clone());
            motor(&name, &c.works(n), dead)
        });
        // (one with two outputs, or a robot with a motor in each wheel: one below the other)
        let mut card = own.next()?;
        for x in own {
            card.rows.push(Row { what: x.title, share: None, value: String::new(), now: true });
            card.rows.extend(x.rows);
            card.notes.extend(x.notes.into_iter().filter(|n| !card.notes.contains(n)).collect::<Vec<_>>());
        }
        Some(card)
    }
}

impl Card {
    /// In a small window beside the mouse.
    pub fn beside_mouse(&self, ctx: &egui::Context, layer: egui::LayerId) {
        egui::Tooltip::always_open(ctx.clone(), layer, egui::Id::new("what it does"), egui::PopupAnchor::Pointer).gap(16.0).show(|ui| self.show(ui));
    }

    pub fn show(&self, ui: &mut egui::Ui) {
        let tk = look::current(ui.ctx());
        ui.set_max_width(WIDE);
        ui.spacing_mut().item_spacing.y = 3.0;
        if !self.title.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(&self.title).strong().color(tk.text)).wrap());
        }
        // The bars are where every line has room for them, however long its words are.
        let font = egui::FontId::proportional(12.5);
        let long = |s: &str| ui.painter().layout_no_wrap(s.to_string(), font.clone(), tk.text).size().x;
        let most = |of: fn(&Row) -> &String| self.rows.iter().filter(|r| r.share.is_some()).map(|r| long(of(r))).fold(0.0, f32::max);
        let (from, to) = (most(|r| &r.what) + 10.0, WIDE - most(|r| &r.value) - 10.0);
        let from = from.max(to - BAR);
        for r in &self.rows {
            let (line, _) = ui.allocate_exact_size(Vec2::new(WIDE, 17.0), Sense::hover());
            let (p, font) = (ui.painter(), font.clone());
            let head = r.share.is_none() && r.value.is_empty();
            let (dim, text) = if r.now { (tk.text_dim, tk.text) } else { (tk.text_dim.gamma_multiply(0.7), tk.text_dim) };
            p.text(line.left_center(), egui::Align2::LEFT_CENTER, &r.what, font.clone(), if head { tk.text } else { dim });
            p.text(line.right_center(), egui::Align2::RIGHT_CENTER, &r.value, font, text);
            if let Some(s) = r.share {
                let bar = Rect::from_min_size(Pos2::new(line.left() + from, line.center().y - 3.0), Vec2::new((to - from).max(0.0), 6.0));
                p.rect_filled(bar, 3.0, tk.text_dim.gamma_multiply(0.25));
                let full = Rect::from_min_size(bar.min, Vec2::new(bar.width() * s.clamp(0.0, 1.0), 6.0));
                p.rect_filled(full, 3.0, if r.now { tk.accent } else { tk.accent.gamma_multiply(0.45) });
            }
        }
        for n in &self.notes {
            ui.add(egui::Label::new(egui::RichText::new(n).small().color(tk.text_dim)).wrap());
        }
    }
}

const WIDE: f32 = 290.0;
const BAR: f32 = 90.0;

#[cfg(test)]
mod tests {
    use super::*;

    /// How long the mouse waits for its card, in a model of one's own: `BC_MODEL=<file>`, with `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn how_long_pointing_takes() {
        let time = |f: &mut dyn FnMut()| {
            let t = std::time::Instant::now();
            f();
            t.elapsed().as_secs_f64() * 1000.0
        };
        let mut ed = crate::editor::Editor::headless();
        ed.load_file(std::path::Path::new(&std::env::var("BC_MODEL").unwrap())).unwrap();
        let mut names: Vec<String> = ed.instances.iter().map(|i| i.name.clone()).collect();
        (names.sort(), names.dedup());
        for n in names {
            let [first, again] = [0; 2].map(|_| time(&mut || drop(alone(&mut ed.lib, &n))));
            if let Some(c) = alone(&mut ed.lib, &n) {
                println!("{first:7.2} ms, again {again:6.2} ms  {}", c.title);
            }
        }
        let all: Vec<glam::Vec3> = ed.instances.iter().map(|i| i.m.w_axis.truncate()).collect();
        let from = all[0] + glam::Vec3::new(700.0, -500.0, 900.0);
        let seen = time(&mut || all.iter().for_each(|p| drop(ed.seen_part(from, (*p - from).normalize())))) / all.len() as f64;
        ed.play();
        let from = from.as_dvec3();
        let play = time(&mut || all.iter().for_each(|p| drop(ed.told_in_play(from, (p.as_dvec3() - from).normalize())))) / all.len() as f64;
        println!("{} parts: which one it is {seen:.2} ms, in Play with its card {play:.2} ms", all.len());
    }

    #[test]
    fn numbers_are_as_short_as_can_be() {
        assert_eq!([1730.4, 40.0, 19.97, 7.5, 11.04, 1.166, 0.996, 0.63, 0.5, 0.0].map(short), ["1730", "40", "20", "7.5", "11", "1.2", "1", "0.63", "0.5", "0"]);
        assert_eq!(numbers(&Does { rpm: 405.0, ncm: 11.0, known: true }), ["405 rpm", "11 N cm", "1.2 W"]);
    }

    #[test]
    fn a_motor_tells_what_it_can_do_and_a_brick_nothing() {
        let mut l = crate::motion::tests::kit();
        for (n, d) in [("58120", "Electric Power Functions Medium Motor"), ("m999", "Electric Motor Unknown"), ("brick", "Brick 2 x 4")] {
            let turns = if n == "brick" { "" } else { "0 !BC_CONN AxleHole 0 0 0 0 0 1 0 20\n" };
            l.put_virtual(&format!("{n}.dat"), format!("0 {d}\n3 16 0 0 0 1 0 0 0 1 0\n{turns}").into_bytes());
        }
        let c = alone(&mut l, "58120.dat").unwrap();
        assert_eq!(c.rows.iter().map(|r| r.value.as_str()).collect::<Vec<_>>(), ["405 rpm", "11 N cm", "1.2 W"]);
        assert_eq!(c.notes.len(), 1, "{c:?}");
        assert!(alone(&mut l, "brick.dat").is_none());
        // One that nobody measured says so.
        if let Some(c) = alone(&mut l, "m999.dat") {
            assert!(c.notes.iter().any(|n| n == GUESS), "{c:?}");
        }
    }

    #[test]
    fn a_running_motor_tells_what_it_does_now_and_at_most() {
        let most = Does { rpm: 400.0, ncm: 10.0, known: true };
        // Half as fast with half its torque is its best.
        let c = motor("Motor", &Works { rpm: 200.0, ncm: 5.0, most }, None);
        assert_eq!(c.rows.iter().map(|r| r.value.as_str()).collect::<Vec<_>>(), ["200 / 400 rpm", "5 / 10 N cm", "1 / 1 W"]);
        assert!((c.rows[2].share.unwrap() - 1.0).abs() < 1e-3 && (c.rows[0].share.unwrap() - 0.5).abs() < 1e-3);
        assert!(motor("Motor", &Works { rpm: 0.0, ncm: 0.0, most }, Some("no cable")).notes[0].ends_with("no cable"));
    }

    #[test]
    fn a_tyre_tells_every_ground_and_marks_the_one_it_is_on() {
        let x = Tyre { open: 0.9, wide: 15.9, load: 61.2, width: "", grips: [0.7, 0.63, 0.76, 0.78, 0.58, 0.17] };
        let c = tyre(&x, Some(3));
        let of = |now: bool| c.rows.iter().filter(|r| r.share.is_some() && r.now == now).map(|r| (r.what.clone(), r.value.clone())).collect::<Vec<_>>();
        assert_eq!(of(true), [("on sand and gravel".to_string(), "0.78".to_string())]);
        assert_eq!(of(false).len(), 4);
        assert!(tyre(&x, None).rows.iter().all(|r| r.now), "in the air none is marked");
        assert!(tyre(&x, Some(0)).rows.iter().any(|r| r.what == "on a road" && r.now), "the plain floor counts as a road");
    }
}
