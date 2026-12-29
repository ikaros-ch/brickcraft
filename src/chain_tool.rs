//! The Chain tool: every gear and every tread sprocket that a chain can run on is marked. Click two and the chain is
//! there; one more click takes another gear along, or leaves one out again. The links are ordinary parts.

use crate::chain::{LEVEL, Loop, Size, laid, link, loops};
use crate::i18n::t;
use crate::ldraw::{Instance, norm_name};
use crate::motion::{Ring, rings};
use crate::tools::Tool;
use eframe::egui::{self, Color32, Painter, Pos2, Stroke, Ui};
use glam::{Mat4, Vec3};
use std::collections::HashMap;
use std::f32::consts::TAU;

const FREE: Color32 = Color32::from_rgb(70, 185, 255);
const CHOSEN: Color32 = Color32::from_rgb(255, 190, 60);
const INSIDE: &str = "The chain goes round the outside: it would not touch that gear.";

/// A gear or a sprocket in the model that a chain can run on. The ring is in the world.
#[derive(Clone, Debug)]
pub struct Place {
    pub line: usize,
    name: String,
    m: Mat4,
    ring: Ring,
    size: Size,
}

impl Place {
    /// Whether one chain can run on both: the same sort, on parallel axles, side by side.
    fn fits(&self, o: &Place) -> bool {
        self.size == o.size && self.ring.axis.dot(o.ring.axis).abs() > 0.99 && (o.ring.at - self.ring.at).dot(self.ring.axis).abs() < 5.0
    }

    fn is(&self, name: &str, m: &Mat4) -> bool {
        self.name == name && self.m.abs_diff_eq(*m, 0.01)
    }

    fn part(&self) -> Instance {
        Instance { line: 0, step: 0, m: self.m, color: 0, name: self.name.clone(), glow: None, glue: None }
    }

    /// Its outline, a little outside of its teeth.
    fn outline(&self) -> impl Iterator<Item = Vec3> + '_ {
        let u = self.ring.axis.any_orthonormal_vector();
        let v = self.ring.axis.cross(u);
        (0..=48).map(move |k| k as f32 / 48.0 * TAU).map(move |a| self.ring.at + (u * a.cos() + v * a.sin()) * (self.ring.radius + 4.0))
    }
}

/// What the tool knows between two clicks.
#[derive(Default)]
pub struct State {
    /// The gears clicked (as they stand: their lines change when links come in), and the links that lie round them.
    on: Vec<(String, Mat4)>,
    links: Vec<usize>,
    /// The same gears on the other side, as of a tank.
    other: Vec<Place>,
    /// Which link: for gears, for sprockets.
    kind: [usize; 2],
    say: Option<&'static str>,
    edits: Option<u64>,
    seen: Option<((u64, usize, bool, usize), Vec<Place>)>,
    ahead: Option<((u64, usize, usize), Vec<Vec3>)>,
}

impl State {
    /// Nothing is clicked yet. (Which link was used last stays.)
    pub fn start(&mut self) {
        *self = State { kind: self.kind, ..State::default() };
    }
}

fn nth(s: Size) -> usize {
    (s == Size::Track) as usize
}

impl crate::editor::Editor {
    /// All that a chain can run on.
    fn chain_places(&mut self) -> Vec<Place> {
        let shown = self.visible_instances();
        let key = (self.edits, self.step, self.all_steps, shown.len());
        if let Some((_, p)) = self.tools.chain.seen.as_ref().filter(|s| s.0 == key) {
            return p.clone();
        }
        let mut known: HashMap<String, Vec<(Ring, Size)>> = HashMap::new();
        let mut out = Vec::new();
        for i in shown {
            // (what is in a submodel isn't there to choose: its line is that of the submodel)
            if self.doc.part(i.line).is_none_or(|p| norm_name(&p.name) != norm_name(&i.name)) {
                continue;
            }
            if !known.contains_key(&i.name) {
                let r = rings(&mut self.lib, &i.name).into_iter().filter_map(|r| Size::of(&r).map(|s| (r, s))).collect();
                known.insert(i.name.clone(), r);
            }
            for (r, size) in &known[&i.name] {
                let ring = Ring { at: i.m.transform_point3(r.at), axis: i.m.transform_vector3(r.axis).normalize_or_zero(), ..*r };
                out.push(Place { line: i.line, name: i.name.clone(), m: i.m, ring, size: *size });
            }
        }
        self.tools.chain.seen = Some((key, out.clone()));
        out
    }

    /// The closed chains in the model, each with the lines of its links.
    fn chains(&mut self) -> Vec<(Loop, Vec<usize>)> {
        let mut shown = self.visible_instances();
        shown.retain(|i| self.doc.part(i.line).is_some_and(|p| norm_name(&p.name) == norm_name(&i.name)));
        loops(&shown).into_iter().map(|l| { let at = l.parts.iter().map(|k| shown[*k].line).collect(); (l, at) }).collect()
    }

    fn chosen_for_chain(&mut self) -> Vec<Place> {
        let all = self.chain_places();
        // (a part with two gears: the one that goes with the others)
        let mut out: Vec<Place> = Vec::new();
        for (name, m) in &self.tools.chain.on {
            let own = || all.iter().filter(|p| p.is(name, m));
            if let Some(p) = own().find(|p| out.first().is_none_or(|f| f.fits(p))).or(own().next()) {
                out.push(p.clone());
            }
        }
        out
    }

    /// Looks again at what lies round the chosen gears.
    fn look_at_chain(&mut self, on: Vec<Place>) {
        self.tools.chain.on = on.iter().map(|p| (p.name.clone(), p.m)).collect();
        let chains = self.chains();
        let has = |p: &Place| chains.iter().find(|c| c.0.runs_on(&p.ring).is_some());
        self.tools.chain.links = on.first().filter(|_| on.len() > 1).and_then(has).map(|c| c.1.clone()).unwrap_or_default();
        self.tools.chain.other.clear();
        if let Some(f) = on.first().filter(|_| !self.tools.chain.links.is_empty()) {
            let all = self.chain_places();
            let off = |p: &Place| (p.ring.at - f.ring.at).dot(f.ring.axis);
            let mut sides: Vec<f32> = all.iter().filter(|p| p.name == f.name && off(p).abs() > 10.0 && p.ring.at.distance(f.ring.at + f.ring.axis * off(p)) < 2.0).map(off).collect();
            sides.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
            for s in sides {
                let there = |c: &Place| all.iter().find(|p| p.size == c.size && p.ring.teeth == c.ring.teeth && p.ring.axis.dot(c.ring.axis).abs() > 0.99 && p.ring.at.distance(c.ring.at + f.ring.axis * s) < 2.0);
                let same: Vec<Place> = on.iter().filter_map(there).cloned().collect();
                if same.len() == on.len() && same.iter().all(|p| has(p).is_none()) {
                    self.tools.chain.other = same;
                    break;
                }
            }
        }
        self.tools.chain.edits = Some(self.edits);
    }

    /// After Undo, or when parts were moved or deleted: only what is still so.
    fn sync_chain(&mut self) {
        if self.tools.chain.edits == Some(self.edits) {
            return;
        }
        let mut on = self.chosen_for_chain();
        let all = self.chain_places();
        let chains = self.chains();
        match chains.iter().find(|c| on.iter().any(|p| c.0.runs_on(&p.ring).is_some())) {
            Some(c) => on = all.into_iter().filter(|p| c.0.runs_on(&p.ring).is_some()).collect(),
            None => on.truncate(1),
        }
        self.look_at_chain(on);
    }

    /// Takes these links out and lays one round these gears instead. False (and why) if none fits.
    fn lay_chain(&mut self, on: Vec<Place>, old: Vec<usize>, with: Option<&str>) -> bool {
        let size = on[0].size;
        let was = old.first().and_then(|l| self.doc.part(*l)).map(|p| (p.name.clone(), p.color));
        let step = old.first().and_then(|l| self.instances.iter().find(|i| i.line == *l)).map(|i| i.step);
        let kind = || size.links()[self.tools.chain.kind[nth(size)]].to_string() + ".dat";
        let name = with.map(String::from).or(was.as_ref().map(|w| w.0.clone())).unwrap_or_else(kind);
        let gears: Vec<Instance> = on.iter().map(Place::part).collect();
        let (name, at) = match laid(&mut self.lib, &gears, Some(&name)) {
            Ok(x) => x,
            Err(e) => {
                self.tools.chain.say = Some(e);
                return false;
            }
        };
        let new: Vec<Instance> = at.iter().map(|m| Instance { m: *m, name: name.clone(), ..on[0].part() }).collect();
        if !loops(&new).first().is_some_and(|l| on.iter().all(|p| l.runs_on(&p.ring).is_some())) {
            self.tools.chain.say = Some(INSIDE);
            return false;
        }
        self.put_links(old, vec![(name, was.map_or(0, |w| w.1), at)], step);
        // (so that it is seen as it is; a click on a link selects it)
        self.selection.clear();
        self.look_at_chain(on);
        true
    }

    /// Starts the tool with this part, if a chain can run on it.
    pub fn chain_from(&mut self, line: usize) {
        self.set_tool(Tool::Chain);
        if let Some(p) = self.chain_places().into_iter().find(|p| p.line == line) {
            self.chain_choose(p);
        }
    }

    /// The gear whose dot is here. The dots lie over everything, so a gear within its chain can be clicked too.
    fn chain_dot_at(&mut self, pos: Pos2, near: f32) -> Option<Place> {
        let all = self.chain_places();
        let far = |p: &Place| self.to_screen(p.ring.at).map(|s| s.0.distance(pos)).filter(|d| *d < near);
        all.iter().filter_map(|p| far(p).map(|f| (f, p))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|p| p.1.clone())
    }

    /// What is under the mouse: the part itself, or a gear whose ring is there (behind a beam, say).
    fn chain_place_at(&mut self, pos: Pos2) -> Option<Place> {
        if let Some(p) = self.chain_dot_at(pos, 8.0) {
            return Some(p);
        }
        let (o, d) = self.ray_at(pos);
        let all = self.chain_places();
        let chosen = self.chosen_for_chain();
        let best = |a: &&(f32, &Place)| (!chosen.first().is_none_or(|c| c.fits(a.1)), a.0);
        if let Some((l, _, _)) = self.pick(o, d) {
            let own: Vec<(f32, &Place)> = all.iter().filter(|p| p.line == l).map(|p| (0.0, p)).collect();
            if let Some(p) = own.iter().min_by(|a, b| best(a).partial_cmp(&best(b)).unwrap()) {
                return Some(p.1.clone());
            }
        }
        let through = |p: &Place| {
            let slope = p.ring.axis.dot(d);
            let far = (p.ring.at - o).dot(p.ring.axis) / slope;
            (slope.abs() > 0.05 && far > 0.0 && (o + d * far).distance(p.ring.at) < p.ring.radius + 6.0).then_some(far)
        };
        if let Some(p) = all.iter().filter_map(|p| through(p).map(|f| (f, p))).min_by(|a, b| a.0.total_cmp(&b.0)) {
            return Some(p.1.clone());
        }
        // (seen from the side a ring is only a line)
        self.chain_dot_at(pos, 14.0)
    }

    /// A click with the Chain tool.
    pub fn chain_click(&mut self, pos: Pos2) {
        self.sync_chain();
        self.tools.chain.say = None;
        // A link: the chain that it is in.
        let (o, d) = self.ray_at(pos);
        if self.chain_dot_at(pos, 8.0).is_none()
            && let Some((l, _, _)) = self.pick(o, d)
            && self.doc.part(l).is_some_and(|p| link(&p.name).is_some())
            && let Some((c, lines)) = self.chains().into_iter().find(|c| c.1.contains(&l))
        {
            let on = self.chain_places().into_iter().filter(|p| c.runs_on(&p.ring).is_some()).collect();
            self.look_at_chain(on);
            self.tools.chain.links = lines.clone();
            self.selection = lines;
            self.mesh_dirty = true;
            return;
        }
        if let Some(p) = self.chain_place_at(pos) {
            self.chain_choose(p);
        }
    }

    fn chain_choose(&mut self, p: Place) {
        self.mesh_dirty = true;
        let mut on = self.chosen_for_chain();
        let old = self.tools.chain.links.clone();
        if let Some(k) = on.iter().position(|o| o.line == p.line) {
            on.remove(k);
            if on.len() > 1 {
                self.lay_chain(on, old, None);
            } else {
                if !old.is_empty() {
                    self.put_links(old, vec![], None);
                }
                self.choose_only(on);
            }
            return;
        }
        // One with a chain already: that one goes on from here, with the gear clicked before if there is one.
        if let Some((c, lines)) = self.chains().into_iter().find(|c| c.0.runs_on(&p.ring).is_some()) {
            let mut those: Vec<Place> = self.chain_places().into_iter().filter(|q| c.runs_on(&q.ring).is_some()).collect();
            if old.is_empty() && on.len() == 1 && on[0].fits(&p) {
                those.push(on.remove(0));
                self.lay_chain(those, lines, None);
            } else {
                self.look_at_chain(those);
                self.selection = lines;
            }
            return;
        }
        if on.first().is_some_and(|f| f.fits(&p)) {
            on.push(p);
            self.lay_chain(on, old, None);
        } else {
            if on.len() == 1 {
                self.tools.chain.say = Some(LEVEL);
            }
            self.choose_only(vec![p]);
        }
    }

    fn choose_only(&mut self, on: Vec<Place>) {
        self.selection = on.iter().map(|p| p.line).collect();
        self.look_at_chain(on);
    }

    /// The same chain round the same gears on the other side.
    pub fn chain_other_side(&mut self) -> bool {
        self.sync_chain();
        let on = std::mem::take(&mut self.tools.chain.other);
        let with = self.tools.chain.links.first().and_then(|l| self.doc.part(*l)).map(|p| p.name.clone());
        !on.is_empty() && self.lay_chain(on, vec![], with.as_deref())
    }

    /// The tool's row under the ribbon.
    pub fn chain_controls(&mut self, ui: &mut Ui) {
        self.sync_chain();
        let (all, on) = (self.chain_places(), self.chosen_for_chain());
        let links = self.tools.chain.links.clone();
        let next = |s: &Self| all.iter().any(|p| on[0].fits(p) && p.line != on[0].line && s.tools.chain.say.is_none());
        if let Some(e) = self.tools.chain.say {
            ui.colored_label(ui.visuals().warn_fg_color, t(e));
        }
        if !links.is_empty() {
            ui.label(format!("{} {}.", t("Links in the chain:"), links.len()));
            ui.label(t("Click one more gear to take it along, or click the dot of one of these to leave it out."));
        } else if all.is_empty() {
            ui.label(t("Put gears or tread sprockets in the model first: they are marked here then."));
        } else if on.is_empty() {
            ui.label(t("Click a gear or a tread sprocket."));
        } else if next(self) {
            ui.label(t("Now click the next one: the chain is laid round both."));
        } else if self.tools.chain.say.is_none() {
            ui.label(t("Nothing stands in line with it: a chain needs two gears on parallel axles, side by side."));
        }
        if let Some(size) = on.first().map(|p| p.size) {
            let names = size.links();
            let now = links.first().and_then(|l| self.doc.part(*l)).map(|p| norm_name(&p.name)).and_then(|n| names.iter().position(|k| n == format!("{k}.dat")));
            let now = now.unwrap_or(self.tools.chain.kind[nth(size)]);
            let mut pick = now;
            let words: Vec<String> = names.iter().map(|n| self.lib.part(&format!("{n}.dat")).desc.trim_start_matches("Technic ").to_string()).collect();
            egui::ComboBox::from_id_salt("chain-link").selected_text(&words[now]).width(180.0).show_ui(ui, |ui| {
                for (k, w) in words.iter().enumerate() {
                    ui.selectable_value(&mut pick, k, w);
                }
            });
            if pick != now {
                self.tools.chain.kind[nth(size)] = pick;
                if !links.is_empty() {
                    self.lay_chain(on.clone(), links.clone(), Some(&format!("{}.dat", names[pick])));
                }
            }
        }
        if !self.tools.chain.other.is_empty() && ui.button(t("Other side too")).on_hover_text(t("Lays the same chain round the same gears on the other side")).clicked() {
            self.chain_other_side();
        }
        if !links.is_empty() {
            if ui.button(t("Next chain")).on_hover_text(t("Leaves this one as it is, and starts another")).clicked() {
                self.choose_only(vec![]);
            }
            if ui.button(t("Remove chain")).clicked() {
                self.put_links(links, vec![], None);
                self.choose_only(vec![]);
            }
        }
    }

    /// While the tool is on: a ring round all that a chain can run on, and the way it would take.
    pub fn draw_chain(&mut self, p: &Painter, mouse: Option<Pos2>) {
        self.sync_chain();
        let on = self.chosen_for_chain();
        let under = mouse.and_then(|m| self.chain_place_at(m));
        for g in self.chain_places() {
            let chosen = on.iter().any(|o| o.line == g.line);
            let hit = under.as_ref().is_some_and(|u| u.line == g.line);
            let fits = on.first().is_none_or(|f| f.fits(&g));
            let (col, wide) = if chosen { (CHOSEN, 3.0) } else { (FREE.gamma_multiply(if fits || hit { 1.0 } else { 0.3 }), 2.0) };
            let pts: Vec<Pos2> = g.outline().filter_map(|v| self.to_screen(v).map(|s| s.0)).collect();
            if fits || hit || chosen {
                p.add(egui::Shape::line(pts.clone(), Stroke::new(wide + 4.0, Color32::BLACK.gamma_multiply(0.35))));
            }
            p.add(egui::Shape::line(pts, Stroke::new(if hit { wide + 1.5 } else { wide }, col)));
            if let Some((c, _)) = self.to_screen(g.ring.at) {
                p.circle(c, if hit || chosen { 6.0 } else { 4.5 }, col, Stroke::new(1.5, Color32::BLACK.gamma_multiply(0.6)));
            }
        }
        let Some(u) = under.filter(|u| on.first().is_some_and(|f| f.fits(u)) && !on.iter().any(|o| o.line == u.line)) else { return };
        let key = (self.edits, u.line, on.len());
        if self.tools.chain.ahead.as_ref().is_none_or(|a| a.0 != key) {
            let gears: Vec<Instance> = on.iter().chain([&u]).map(Place::part).collect();
            let at = laid(&mut self.lib, &gears, Some(&format!("{}.dat", u.size.links()[0]))).map(|x| x.1.iter().map(|m| m.w_axis.truncate()).collect());
            self.tools.chain.ahead = Some((key, at.unwrap_or_default()));
        }
        let way: Vec<Pos2> = self.tools.chain.ahead.iter().flat_map(|a| &a.1).filter_map(|v| self.to_screen(*v).map(|s| s.0)).collect();
        if way.len() > 2 {
            p.add(egui::Shape::closed_line(way, Stroke::new(3.0, CHOSEN.gamma_multiply(0.8))));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Editor;

    /// Three gears of 24 teeth in a row, two more beside the first two, and one across.
    fn model() -> (Editor, Vec<usize>) {
        let mut ed = Editor::headless();
        ed.lib = crate::chain::tests::parts();
        let put = |x: f32, y: f32, z: f32| Mat4::from_translation(Vec3::new(x, y, z));
        let at = [put(0.0, 0.0, 0.0), put(200.0, 0.0, 0.0), put(100.0, -150.0, 0.0), put(0.0, 0.0, 100.0), put(200.0, 0.0, 100.0), put(400.0, 0.0, 0.0) * Mat4::from_rotation_y(TAU / 4.0)];
        let lines = at.map(|m| ed.add_part("gear24.dat", m, 7)).to_vec();
        ed.set_tool(Tool::Chain);
        (ed, lines)
    }

    /// Clicks on the gear that stands there.
    fn click(ed: &mut Editor, at: [f32; 3]) {
        ed.sync_chain();
        ed.tools.chain.say = None;
        let p = ed.chain_places().into_iter().find(|p| p.ring.at.distance(Vec3::from(at)) < 0.1).unwrap();
        ed.chain_choose(p);
    }

    fn links(ed: &Editor) -> usize {
        ed.instances.iter().filter(|i| link(&i.name).is_some()).count()
    }

    #[test]
    fn two_clicks_lay_a_chain() {
        let (mut ed, _) = model();
        let steps = ed.undo.len();
        assert_eq!(ed.chain_places().len(), 6);
        click(&mut ed, [0.0; 3]);
        assert_eq!((links(&ed), ed.undo.len()), (0, steps));
        click(&mut ed, [200.0, 0.0, 0.0]);
        let two = links(&ed);
        assert!((36..41).contains(&two) && ed.selection.is_empty() && ed.undo.len() == steps + 1, "{two}");
        // One more is taken along, in place of the first chain; clicked again it is left out.
        click(&mut ed, [100.0, -150.0, 0.0]);
        let three = links(&ed);
        assert!(three > two + 4 && ed.chains().len() == 1 && ed.undo.len() == steps + 2, "{three}");
        click(&mut ed, [100.0, -150.0, 0.0]);
        assert_eq!((links(&ed), ed.chains().len()), (two, 1));
        // Undo brings it back, and the tool knows.
        ed.undo();
        ed.sync_chain();
        assert_eq!((links(&ed), ed.chosen_for_chain().len(), ed.tools.chain.links.len()), (three, 3, three));
        ed.undo();
        ed.undo();
        ed.sync_chain();
        assert_eq!((links(&ed), ed.chosen_for_chain().len()), (0, 1));
    }

    #[test]
    fn the_other_side_gets_the_same() {
        let (mut ed, _) = model();
        click(&mut ed, [0.0; 3]);
        assert!(!ed.chain_other_side());
        click(&mut ed, [200.0, 0.0, 0.0]);
        let one = links(&ed);
        assert!(ed.chain_other_side() && !ed.chain_other_side(), "once");
        assert_eq!((links(&ed), ed.chains().len()), (one * 2, 2));
        // A click on a link selects its chain.
        let link = ed.chains()[1].1[3];
        let at = ed.doc.part(link).unwrap().m.w_axis.truncate();
        ed.view_rect = egui::Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(900.0, 700.0));
        ed.cam.target = at;
        ed.escape();
        ed.set_tool(Tool::Chain);
        ed.chain_click(Pos2::new(450.0, 350.0));
        assert_eq!((ed.selection.len(), ed.tools.chain.links.len(), ed.chosen_for_chain().len()), (one, one, 2));
        // The dot of a gear within its chain is the gear.
        let gear = ed.chosen_for_chain()[0].ring.at;
        let dot = ed.to_screen(gear).unwrap().0;
        ed.chain_click(dot);
        assert_eq!((links(&ed), ed.chosen_for_chain().len()), (one, 1), "only the other chain is left");
    }

    #[test]
    fn what_does_not_fit_starts_again() {
        let (mut ed, lines) = model();
        click(&mut ed, [0.0; 3]);
        click(&mut ed, [400.0, 0.0, 0.0]);
        assert_eq!((links(&ed), ed.tools.chain.say, ed.selection.clone()), (0, Some(LEVEL), vec![lines[5]]));
        // From one gear on; then that one alone has no chain any more.
        ed.chain_from(lines[0]);
        click(&mut ed, [200.0, 0.0, 0.0]);
        assert!(links(&ed) > 0);
        click(&mut ed, [0.0; 3]);
        assert_eq!((links(&ed), ed.chosen_for_chain().len()), (0, 1));
        // A gear is clicked first, then one that has a chain: it takes that gear along.
        click(&mut ed, [0.0; 3]);
        ed.choose_only(vec![]);
        click(&mut ed, [100.0, -150.0, 0.0]);
        click(&mut ed, [200.0, 0.0, 0.0]);
        assert_eq!((ed.chains().len(), ed.chosen_for_chain().len()), (1, 3));
    }

    /// One in the middle that it would not touch is not taken, and the chain stays as it was.
    #[test]
    fn a_gear_inside_is_not_touched() {
        let (mut ed, _) = model();
        for (x, y) in [(0.0, 300.0), (200.0, 300.0)] {
            ed.add_part("gear24.dat", Mat4::from_translation(Vec3::new(x, y, 0.0)), 7);
        }
        ed.add_part("gear8.dat", Mat4::from_translation(Vec3::new(100.0, 150.0, 0.0)), 7);
        for at in [[0.0, 0.0, 0.0], [200.0, 0.0, 0.0], [0.0, 300.0, 0.0], [200.0, 300.0, 0.0]] {
            click(&mut ed, at);
        }
        let n = links(&ed);
        click(&mut ed, [100.0, 150.0, 0.0]);
        assert_eq!((links(&ed), ed.tools.chain.say, ed.chosen_for_chain().len()), (n, Some(INSIDE), 4));
    }
}
