//! Glue: parts that stay together where nothing joins them. Glued parts move, turn and snap as one
//! piece and count as connected; in every other way each stays a part of its own (its colour, its step,
//! deleting it). Which parts belong together is a number on each, good within its model or submodel and
//! saved as a line before the part, which other programs read as a comment.

use crate::i18n::t;
use crate::ldraw::{Document, Instance, Line, PartLine};
use crate::tools::Tool;
use eframe::egui::{Color32, Painter, Pos2, Stroke, Ui};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

const META: &str = "0 !BRICKCRAFT GLUE ";
const GLUE: Color32 = Color32::from_rgb(255, 190, 60);

pub fn meta(n: u32) -> String {
    format!("{META}{n}")
}

/// Only what `meta` writes: any other line stays as it is in the file.
pub fn parse(raw: &str) -> Option<u32> {
    raw.strip_prefix(META)?.parse().ok().filter(|n| *n > 0 && meta(*n) == raw)
}

/// The glue of the parts at one place in a model with submodels: every copy of a submodel has its own.
pub fn within(place: u64, line: usize) -> u64 {
    key(place, line as u64, false)
}

fn key(place: u64, n: u64, glue: bool) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (place, n, glue).hash(&mut h);
    h.finish()
}

/// What an instance is glued by: all that the submodels round it are (`above`), and its own.
pub fn held(above: &Option<Arc<Vec<u64>>>, place: u64, own: Option<u32>) -> Option<Arc<Vec<u64>>> {
    match own {
        None => above.clone(),
        Some(n) => Some(Arc::new(above.iter().flat_map(|a| a.iter().copied()).chain([key(place, n as u64, true)]).collect())),
    }
}

/// Which instances glue holds together, as pairs (the lower number first) that chain each piece. A cable
/// holds nothing.
pub fn pairs(inst: &[Instance]) -> Vec<(usize, usize)> {
    let mut last: HashMap<u64, usize> = HashMap::new();
    let mut out = Vec::new();
    for (k, i) in inst.iter().enumerate().filter(|(_, i)| i.glue.is_some() && !crate::flex::is_flex(&i.name)) {
        out.extend(i.glue.iter().flat_map(|g| g.iter()).filter_map(|g| last.insert(*g, k)).map(|before| (before, k)));
    }
    out
}

impl Document {
    /// These parts, and all that is glued to them.
    pub fn mates(&self, lines: &[usize]) -> Vec<usize> {
        let glue = |l: usize| self.part(l).and_then(|p| p.glue);
        let mut out = lines.to_vec();
        if lines.iter().any(|l| glue(*l).is_some()) {
            let given: HashSet<usize> = lines.iter().copied().collect();
            for sm in self.submodels() {
                let of: HashSet<u32> = lines.iter().filter(|l| (sm.start..sm.end).contains(*l)).filter_map(|l| glue(*l)).collect();
                out.extend((sm.start..sm.end).filter(|l| !given.contains(l) && glue(*l).is_some_and(|g| of.contains(&g))));
            }
        }
        out
    }

    fn free_glue(&self) -> u32 {
        self.lines.iter().filter_map(|l| if let Line::Part(p) = l { p.glue } else { None }).max().unwrap_or(0) + 1
    }

    /// Not an edit of the part's own line, which stays as it was in the file.
    fn set_glue(&mut self, line: usize, glue: Option<u32>) {
        if let Some(Line::Part(p)) = self.lines.get_mut(line) {
            p.glue = glue;
        }
    }

    /// Glues these parts, and what is glued to them already, into one piece. False when they are one.
    pub fn glue(&mut self, lines: &[usize]) -> bool {
        let all: Vec<usize> = self.mates(lines).into_iter().filter(|l| self.part(*l).is_some()).collect();
        let had: Vec<Option<u32>> = all.iter().map(|l| self.part(*l).unwrap().glue).collect();
        if all.len() < 2 || had[0].is_some() && had.iter().all(|g| *g == had[0]) {
            return false;
        }
        let n = had.iter().flatten().min().copied().unwrap_or_else(|| self.free_glue());
        all.iter().for_each(|l| self.set_glue(*l, Some(n)));
        true
    }

    /// Takes these parts out of their glue. Returns how many had any.
    pub fn unglue(&mut self, lines: &[usize]) -> usize {
        let had: Vec<usize> = lines.iter().copied().filter(|l| self.part(*l).is_some_and(|p| p.glue.is_some())).collect();
        had.iter().for_each(|l| self.set_glue(*l, None));
        had.len()
    }

    /// The last part of a piece, when the others were deleted or taken out, is glued to nothing.
    pub fn drop_lone_glue(&mut self) {
        for sm in self.submodels() {
            let mut held: HashMap<u32, Vec<usize>> = HashMap::new();
            (sm.start..sm.end).for_each(|l| held.entry(self.part(l).and_then(|p| p.glue).unwrap_or(0)).or_default().push(l));
            held.into_iter().filter(|(g, v)| *g > 0 && v.len() == 1).for_each(|(_, v)| self.set_glue(v[0], None));
        }
    }

    /// Copies of parts are glued to each other as the parts were, and not to the parts themselves.
    pub fn glue_copies(&self, copies: &mut [PartLine]) {
        let free = self.free_glue();
        let mut many: BTreeMap<u32, usize> = BTreeMap::new();
        copies.iter().filter_map(|p| p.glue).for_each(|g| *many.entry(g).or_default() += 1);
        let new: HashMap<u32, u32> = many.iter().filter(|x| *x.1 > 1).zip(free..).map(|(x, n)| (*x.0, n)).collect();
        copies.iter_mut().for_each(|p| p.glue = p.glue.and_then(|g| new.get(&g).copied()));
    }
}

impl crate::editor::Editor {
    /// The lines that move with the selection.
    pub fn moving(&self) -> Vec<usize> {
        self.doc.mates(&self.selection).into_iter().filter(|l| self.doc.part(*l).is_some()).collect()
    }

    /// Whether anything in the selection is glued.
    pub fn selection_glued(&self) -> bool {
        self.selection.iter().any(|l| self.doc.part(*l).is_some_and(|p| p.glue.is_some()))
    }

    /// One undo step, unless they are one piece already.
    pub fn glue_lines(&mut self, lines: &[usize]) -> bool {
        let before = self.doc.clone();
        let glued = self.doc.glue(lines);
        self.status = t(if glued { "Glued. They move as one piece now." } else { "They are glued together already." }).into();
        if glued {
            self.push_undo_doc(before);
            self.changed();
        }
        glued
    }

    pub fn unglue_lines(&mut self, lines: &[usize]) -> usize {
        let before = self.doc.clone();
        let n = self.doc.unglue(lines);
        self.status = t(if n > 0 { "Unglued." } else { "That isn't glued." }).into();
        if n > 0 {
            self.push_undo_doc(before);
            self.changed();
        }
        n
    }

    /// The Glue tool's row under the ribbon.
    pub fn glue_controls(&mut self, ui: &mut Ui) {
        if self.first_to_glue().is_some() {
            ui.label(t("Now click the part to glue it to."));
            if ui.button(t("Cancel")).clicked() {
                self.tools.glue_first = None;
            }
        } else {
            ui.label(t("Click two parts to glue them together."));
            let lines = self.selection.clone();
            if lines.len() > 1 && ui.button(t("Glue Together")).clicked() {
                self.glue_lines(&lines);
            }
        }
        self.unglue_button(ui);
    }

    /// Shown when something selected is glued.
    pub fn unglue_button(&mut self, ui: &mut Ui) {
        if self.selection_glued() && ui.button(t("Unglue")).on_hover_text(t("The selected parts move on their own again")).clicked() {
            let lines = self.selection.clone();
            self.unglue_lines(&lines);
        }
    }

    /// The part clicked first, unless something else was selected since.
    fn first_to_glue(&self) -> Option<usize> {
        self.tools.glue_first.filter(|l| self.selection == [*l])
    }

    /// Glue `line` to the part that is clicked next.
    pub fn glue_from(&mut self, line: usize) {
        self.set_tool(Tool::Glue);
        self.selection = vec![line];
        self.tools.glue_first = Some(line);
    }

    /// A click with the Glue tool. True when it glued two parts.
    pub fn glue_click(&mut self, pos: Pos2) -> bool {
        let (o, d) = self.ray_at(pos);
        let Some((line, _, _)) = self.pick(o, d) else { return false };
        self.mesh_dirty = true;
        match self.first_to_glue() {
            Some(first) if first != line => {
                self.tools.glue_first = None;
                self.selection = vec![first, line];
                self.glue_lines(&[first, line])
            }
            _ => {
                self.selection = vec![line];
                self.tools.glue_first = Some(line);
                false
            }
        }
    }

    /// While the Glue tool is on: a line through the parts of each glued piece.
    pub fn draw_glue(&mut self, p: &Painter) {
        let mut pieces: BTreeMap<u32, Vec<Pos2>> = BTreeMap::new();
        let mut seen = HashSet::new();
        for i in self.visible_instances() {
            let Some(g) = self.doc.part(i.line).and_then(|p| p.glue) else { continue };
            if seen.insert(i.line) {
                let c = i.m.transform_point3(self.lib.part(&i.name).body().center());
                pieces.entry(g).or_default().extend(self.to_screen(c).map(|c| c.0));
            }
        }
        for at in pieces.into_values().filter(|v| v.len() > 1) {
            for w in at.windows(2) {
                p.line_segment([w[0], w[1]], Stroke::new(5.0, Color32::BLACK.gamma_multiply(0.45)));
                p.line_segment([w[0], w[1]], Stroke::new(2.5, GLUE));
            }
            for c in at {
                p.circle(c, 5.0, GLUE, Stroke::new(1.5, Color32::BLACK.gamma_multiply(0.6)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Editor;
    use glam::{Mat4, Vec3};

    fn at(x: f32, y: f32, z: f32) -> Mat4 {
        Mat4::from_translation(Vec3::new(x, y, z))
    }

    fn block(ed: &mut Editor) {
        ed.lib.put_virtual("block.dat", b"0 Block\n4 16 -10 0 -10 10 0 -10 10 0 10 -10 0 10\n4 16 -10 24 -10 10 24 -10 10 24 10 -10 24 10\n4 16 -10 0 -10 10 0 -10 10 24 -10 -10 24 -10\n".to_vec());
    }

    /// Three blocks far from each other.
    fn three() -> (Editor, [usize; 3]) {
        let mut ed = Editor::headless();
        block(&mut ed);
        let l = [at(0.0, 0.0, 0.0), at(200.0, -40.0, 60.0) * Mat4::from_rotation_y(0.4), at(-300.0, 0.0, 0.0)].map(|m| ed.add_part("block.dat", m, 4));
        (ed, l)
    }

    fn m(ed: &Editor, l: usize) -> Mat4 {
        ed.doc.part(l).unwrap().m
    }

    /// How part `b` lies seen from part `a`.
    fn seen(ed: &Editor, a: usize, b: usize) -> Mat4 {
        m(ed, a).inverse() * m(ed, b)
    }

    #[test]
    fn glued_parts_move_and_turn_as_one() {
        let (mut ed, [a, b, c]) = three();
        let (was, other) = (seen(&ed, a, b), m(&ed, c));
        assert!(ed.glue_lines(&[a, b]) && !ed.glue_lines(&[b, a]), "once is enough");
        let steps = ed.undo.len();
        for one in [a, b] {
            ed.selection = vec![one];
            let before = m(&ed, one);
            ed.transform_selection(at(40.0, -24.0, 0.0));
            assert_eq!(m(&ed, one), at(40.0, -24.0, 0.0) * before);
            assert!(seen(&ed, a, b).abs_diff_eq(was, 1e-3));
            ed.rotate_selection(Vec3::Y, std::f32::consts::FRAC_PI_2);
            assert!(!m(&ed, one).abs_diff_eq(before, 0.5) && seen(&ed, a, b).abs_diff_eq(was, 1e-3));
            // With the handles.
            ed.start_axis_drag(0, Pos2::ZERO);
            assert_eq!(ed.tools.handle_drag.take().unwrap().starts.len(), 2);
            ed.start_ring_drag(1, Pos2::ZERO);
            assert_eq!(ed.tools.ring_drag.take().unwrap().starts.len(), 2);
        }
        assert_eq!((ed.undo.len(), m(&ed, c)), (steps + 4, other), "each is one undo step, and what isn't glued stays");
        // A third part joins the whole piece; then one is taken out again.
        assert!(ed.glue_lines(&[c, b]));
        ed.selection = vec![a];
        assert_eq!(ed.moving().len(), 3);
        assert_eq!(ed.unglue_lines(&[b]), 1);
        assert_eq!({ let mut v = ed.moving(); v.sort_unstable(); v }, { let mut v = vec![a, c]; v.sort_unstable(); v });
        assert_eq!((ed.unglue_lines(&[a]), ed.unglue_lines(&[c])), (1, 0), "the last of a piece has none left");
        ed.undo();
        ed.selection = vec![a];
        assert_eq!(ed.moving().len(), 2);
    }

    #[test]
    fn a_glued_part_keeps_its_own_colour_and_life() {
        let (mut ed, [a, b, _]) = three();
        ed.glue_lines(&[a, b]);
        ed.selection = vec![a];
        ed.set_selection_color(14);
        assert_eq!((ed.doc.part(a).unwrap().color, ed.doc.part(b).unwrap().color), (14, 4));
        let n = ed.instances.len();
        ed.selection = vec![a];
        ed.delete_selection();
        assert_eq!(ed.instances.len(), n - 1);
        ed.selection = vec![ed.instances[0].line];
        assert!(!ed.selection_glued() && !String::from_utf8(ed.doc.serialize()).unwrap().contains("GLUE"), "nothing is left to be glued to");
    }

    #[test]
    fn what_is_glued_is_connected_but_still_overlaps() {
        let (mut ed, [a, b, c]) = three();
        let said = |ed: &mut Editor, kind: &str| crate::ldraw::analyse(&mut ed.lib, &ed.instances.clone()).iter().filter(|w| w.kind == kind).count();
        assert_eq!(said(&mut ed, "Not connected"), 2);
        ed.glue_lines(&[a, b]);
        assert_eq!(said(&mut ed, "Not connected"), 1);
        ed.glue_lines(&[b, c]);
        assert_eq!((said(&mut ed, "Not connected"), said(&mut ed, "Collision")), (0, 0));
        assert_eq!(ed.run_stability(), 0);
        ed.run_clutch_test();
        assert_eq!(ed.tools.tipping.as_ref().unwrap().len(), 1, "one structure");
        let d = ed.add_part("block.dat", at(5.0, 4.0, 0.0), 4);
        ed.glue_lines(&[a, d]);
        assert_eq!((said(&mut ed, "Not connected"), said(&mut ed, "Collision")), (0, 1));
    }

    #[test]
    fn glue_is_saved_and_leaves_other_lines_alone() {
        let (mut ed, [a, b, _]) = three();
        ed.glue_lines(&[a, b]);
        ed.set_glow(&[(b, Some(crate::ldraw::Glow { color: [1, 2, 3], strength: 4.0 }))]);
        let text = ed.doc.serialize();
        assert_eq!(String::from_utf8_lossy(&text).matches("0 !BRICKCRAFT GLUE 1\r\n").count(), 2);
        let back = Document::parse(&text);
        assert_eq!((back.mates(&[a]), back.serialize() == text), (vec![a, b], true));
        assert!(back.part(b).unwrap().glow.is_some());
        // Nothing of a file changes by opening and saving it, whatever such lines it has.
        for t in [
            "0 !BRICKCRAFT GLUE x\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3005.dat\n",
            "0 !BRICKCRAFT GLUE 01\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3005.dat\n",
            "0 !BRICKCRAFT GLUE 1\n0 STEP\n0 !BRICKCRAFT GLUE 2\n",
            "0 !BRICKCRAFT GLUE 1\n0 !BRICKCRAFT GLUE 2\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3005.dat\n",
            "0 !BRICKCRAFT LIGHT 1 2 3 4\n0 !BRICKCRAFT GLUE 2\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3005.dat\n",
            "0 !BRICKCRAFT GLUE 2\n0 !BRICKCRAFT LIGHT 1 2 3 4\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3005.dat\n",
            "0 !BRICKCRAFT GLUE 2\n0 !BRICKCRAFT LIGHT 1 2 3 4\n0 STEP",
        ] {
            assert_eq!(String::from_utf8(Document::parse(t.as_bytes()).serialize()).unwrap(), t);
        }
    }

    #[test]
    fn copies_are_glued_to_each_other_only() {
        let (mut ed, [a, b, _]) = three();
        ed.glue_lines(&[a, b]);
        ed.selection = vec![a, b];
        ed.clone_selected();
        let copies = ed.selection.clone();
        assert_eq!((ed.doc.mates(&[copies[0]]).len(), ed.doc.mates(&[a])), (2, vec![a, b]));
        ed.selection = vec![a];
        ed.clone_selected();
        assert_eq!(ed.doc.mates(&ed.selection), ed.selection, "a copy of one of them is free");
        let step = ed.doc.part(ed.selection[0]).unwrap().glue;
        assert_eq!(step, None);
    }

    /// The submodel stays glued to what its parts were, and each copy of it has its own glue.
    #[test]
    fn glue_goes_into_a_submodel_and_out_again() {
        let (mut ed, l) = three();
        ed.glue_lines(&l);
        let c = m(&ed, l[2]);
        ed.selection = vec![l[0], l[1]];
        let sub = ed.create_submodel("Sub.ldr").unwrap();
        assert_eq!(ed.moving().len(), 2, "with the third block");
        assert_eq!(pairs(&ed.instances).len(), 3, "two inside, and both to the third");
        ed.unglue_lines(&[sub]);
        assert_eq!(pairs(&ed.instances).len(), 1);
        ed.selection = vec![sub];
        ed.clone_selected();
        assert_eq!(pairs(&ed.instances).len(), 2, "two copies, each glued in itself");
        ed.release_submodel();
        let out = ed.selection.clone();
        assert_eq!((out.len(), ed.doc.mates(&out[..1]).len()), (2, 2));
        assert!(ed.instances.iter().any(|i| i.m == c));
    }

    #[test]
    fn two_clicks_glue_two_parts() {
        let (mut ed, [a, b, c]) = three();
        ed.view_rect = eframe::egui::Rect::from_min_size(Pos2::ZERO, eframe::egui::vec2(900.0, 700.0));
        ed.fit_view();
        let on = |ed: &Editor, l: usize| ed.to_screen(m(ed, l).transform_point3(Vec3::Y * 12.0)).unwrap().0;
        ed.set_tool(Tool::Glue);
        assert!(!ed.glue_click(Pos2::new(2.0, 2.0)) && ed.tools.glue_first.is_none(), "nothing there");
        let (p, q, r) = (on(&ed, a), on(&ed, b), on(&ed, c));
        assert!(!ed.glue_click(p) && ed.tools.glue_first == Some(a) && ed.selection == [a]);
        assert!(!ed.glue_click(p) && ed.tools.glue_first == Some(a), "the same part again");
        assert!(ed.glue_click(q) && ed.tools.glue_first.is_none());
        assert_eq!(ed.doc.mates(&[a]), [a, b]);
        assert!(!ed.glue_click(q) && !ed.glue_click(p), "one piece already");
        // Another selection, or Undo, in between: the next click is the first one again.
        assert!(!ed.glue_click(r));
        ed.undo();
        assert!(!ed.glue_click(p) && ed.tools.glue_first == Some(a));
        assert_eq!(ed.doc.mates(&[a]), [a]);
        ed.escape();
        assert!(ed.tools.tool == Tool::Select && ed.tools.glue_first.is_none());
    }
}
