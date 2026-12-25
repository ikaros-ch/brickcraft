//! Two sections of the right-hand bar (`sidebar`): the Color Palette (current colour, favourite
//! colours, colours in the model, and every colour when there is room) and the Step List (Studio
//! `StepList`, `StepList_StepItem`, `StepList_PartItem`, `StepListControlPanel`): a model chooser,
//! search, "show by step", the steps with their parts under them, click to go to a step, per-step and
//! per-part buttons, a right-click "Move to Step", dragging parts onto another step, and the
//! collapse / expand / hide / delete / new-step bar at the bottom.

use crate::{load_settings, rgba, save_settings, sidebar::line_of_text, App, Mode};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Vec2 as EVec2};
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
pub struct StepListState {
    /// Steps folded shut; the others show their parts.
    pub folded: HashSet<usize>,
    pub search: String,
    pub validator_tab: bool,
    /// The colour chooser: search text, and whether only the colours the selected part is made in are listed.
    pub colour_search: String,
    pub only_made: bool,
    /// The model and submodel, step and selected part last shown: another part or step is scrolled to.
    seen: (String, usize),
    seen_step: Option<usize>,
    seen_part: Option<usize>,
    /// How high the buttons under the list are (they wrap in a narrow bar).
    buttons: f32,
    /// Steps picked with Ctrl / Shift clicks (for Delete and Hide in the bottom bar).
    pub picked: HashSet<usize>,
}

impl StepListState {
    fn fold(&mut self, s: usize) {
        if !self.folded.remove(&s) {
            self.folded.insert(s);
        }
    }

    /// Step `s` was deleted: the ones after it are one lower now.
    fn step_gone(&mut self, s: usize) {
        self.picked.clear();
        self.folded = self.folded.iter().filter(|x| **x != s).map(|x| if *x > s { x - 1 } else { *x }).collect();
    }
}

/// The height of a step's row and of a part's under it.
const STEP_ROW: f32 = 20.0;
const PART_ROW: f32 = 18.0;

/// A part row being dragged onto a step.
#[derive(Clone, Copy)]
struct DragPart(usize);

#[derive(Clone, Copy)]
pub enum Glyph {
    Folded,
    Open,
    /// A window with an arrow out of it, or into it.
    Detach,
    Attach,
    Pencil,
    Trash,
    Eye,
    EyeOff,
}

/// Small line icons drawn with the painter (the bundled font has no symbols for these).
pub fn glyph(p: &egui::Painter, c: Pos2, g: Glyph, col: Color32) {
    let st = egui::Stroke::new(1.4, col);
    let at = |x: f32, y: f32| c + EVec2::new(x, y);
    match g {
        Glyph::Folded => {
            p.add(egui::Shape::convex_polygon(vec![at(-2.5, -4.5), at(3.5, 0.0), at(-2.5, 4.5)], col, egui::Stroke::NONE));
        }
        Glyph::Open => {
            p.add(egui::Shape::convex_polygon(vec![at(-4.5, -2.5), at(4.5, -2.5), at(0.0, 3.5)], col, egui::Stroke::NONE));
        }
        Glyph::Detach | Glyph::Attach => {
            p.line(vec![at(-0.5, -3.5), at(-5.0, -3.5), at(-5.0, 5.0), at(3.5, 5.0), at(3.5, 0.5)], st);
            p.line_segment([at(-1.0, 1.0), at(5.0, -5.0)], st);
            let tip = if matches!(g, Glyph::Detach) { [at(1.0, -5.0), at(5.0, -5.0), at(5.0, -1.0)] } else { [at(-1.0, -3.0), at(-1.0, 1.0), at(3.0, 1.0)] };
            p.line(tip.to_vec(), st);
        }
        Glyph::Pencil => {
            p.line_segment([at(-4.0, 4.0), at(3.0, -3.0)], egui::Stroke::new(3.0, col));
            p.line_segment([at(-5.0, 5.0), at(-4.0, 4.0)], st);
        }
        Glyph::Trash => {
            p.rect_stroke(Rect::from_min_max(at(-3.5, -2.5), at(3.5, 5.0)), 1.0, st, egui::StrokeKind::Middle);
            p.line_segment([at(-5.0, -3.5), at(5.0, -3.5)], st);
            p.line_segment([at(-1.5, -5.0), at(1.5, -5.0)], st);
        }
        Glyph::Eye | Glyph::EyeOff => {
            let top: Vec<Pos2> = (0..=10).map(|i| { let x = -6.0 + 1.2 * i as f32; at(x, -3.5 * (1.0 - (x / 6.0).powi(2))) }).collect();
            let bottom: Vec<Pos2> = top.iter().map(|q| Pos2::new(q.x, 2.0 * c.y - q.y)).collect();
            p.add(egui::Shape::line(top, st));
            p.add(egui::Shape::line(bottom, st));
            p.circle_filled(c, 1.8, col);
            if matches!(g, Glyph::EyeOff) {
                p.line_segment([at(-5.0, 5.0), at(5.0, -5.0)], st);
            }
        }
    }
}

impl App {

    fn set_favourite_colours(&self, list: &[u32]) {
        if self.shot.is_some() || self.selftest.is_some() {
            return;
        }
        let mut s = load_settings();
        s["favourite_colours"] = serde_json::json!(list);
        save_settings(&s);
    }

    pub fn swatch(&mut self, ui: &mut egui::Ui, code: u32, size: f32) -> egui::Response {
        let (r, resp) = ui.allocate_exact_size(EVec2::splat(size), Sense::click());
        self.paint_swatch(ui, r, code, &resp);
        resp.on_hover_text(format!("{} ({code})", self.lib.colours.name(code)))
    }

    /// COLOR PALETTE: the current colour with its chooser, Favorite Colors and Content Colors, and
    /// under them every colour when the section is made tall enough (`height`).
    pub fn colour_panel(&mut self, ui: &mut egui::Ui, height: f32) {
        let cur = self.cur_color;
        let name = self.lib.colours.name(cur);
        let mut chosen = None;
        let top = ui.cursor().top();
        ui.horizontal(|ui| {
            self.swatch(ui, cur, 20.0);
            let width = ui.available_width();
            // Clicks inside (the search box) keep it open; picking a colour closes it.
            egui::ComboBox::from_id_salt("colour-chooser").width(width - 8.0).selected_text(name).height(620.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, |ui| {
                ui.set_width((ui.ctx().content_rect().width() - 40.0).clamp(180.0, 500.0));
                chosen = self.colour_chooser(ui);
                if chosen.is_some() {
                    ui.close();
                }
            });
        });
        let mut favs = self.favourite_colours();
        let mut used: Vec<u32> = self.instances.iter().map(|i| i.color).collect::<HashSet<_>>().into_iter().collect();
        used.sort();
        // Side by side when there is room, under each other when not.
        let two = ui.available_width() > 430.0;
        let row = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = EVec2::splat(3.0);
                ui.spacing_mut().interact_size.y = 19.0;
                add(ui);
            });
        };
        let mut change = false;
        let mut remove = None;
        let mut favourites = |app: &mut App, ui: &mut egui::Ui| {
            row(ui, &mut |ui| {
                ui.add(egui::Label::new(egui::RichText::new(crate::i18n::t("Favorite Colors")).size(11.5).weak()).selectable(false));
                ui.add_space(3.0);
                for &c in &favs {
                    let r = app.swatch(ui, c, 18.0);
                    if r.clicked() {
                        chosen = Some(c);
                    }
                    app.bar.own_menu |= r.hovered();
                    r.context_menu(|ui| {
                        if ui.button(crate::i18n::t("Remove from favourites")).clicked() {
                            remove = Some(c);
                        }
                        app.detach_item(ui, crate::sidebar::Sec::Colours);
                    });
                }
                if ui.small_button("+").on_hover_text(crate::i18n::t("Add the current colour")).clicked() && !favs.contains(&cur) {
                    favs.push(cur);
                    change = true;
                }
            });
        };
        let mut picked = None;
        let mut content = |app: &mut App, ui: &mut egui::Ui| {
            row(ui, &mut |ui| {
                ui.add(egui::Label::new(egui::RichText::new(crate::i18n::t("Content Colors")).size(11.5).weak()).selectable(false));
                ui.add_space(3.0);
                for &c in &used {
                    if app.swatch(ui, c, 18.0).clicked() {
                        picked = Some(c);
                    }
                }
            });
        };
        if two {
            ui.columns(2, |ui| {
                favourites(self, &mut ui[0]);
                content(self, &mut ui[1]);
            });
        } else {
            favourites(self, ui);
            content(self, ui);
        }
        if let Some(c) = remove {
            favs.retain(|x| *x != c);
            change = true;
        }
        if change {
            self.set_favourite_colours(&favs);
        }
        if height - (ui.cursor().top() - top) > 110.0 {
            ui.separator();
            chosen = self.colour_chooser(ui).or(chosen);
        }
        if let Some(c) = chosen.or(picked) {
            self.set_selection_color(c);
        }
    }

    /// COLOR VALIDATOR: parts in colours LEGO doesn't make them in (Studio's element list),
    /// each with the colours it is made in; click a row to select those parts, a colour to
    /// repaint them (one undo step).
    fn colour_validator(&mut self, ui: &mut egui::Ui) {
        if !self.colour_avail().is_loaded() {
            ui.label(crate::i18n::t("The Color Validator reads which colours each part is made in from BrickLink Studio's data. Install Studio to use it."));
            return;
        }
        let (problems, unknown) = self.colour_problems();
        let bad: usize = problems.iter().map(|p| p.lines.len()).sum();
        if problems.is_empty() {
            ui.label(crate::i18n::t("Every part is made in its colour."));
        } else {
            ui.horizontal(|ui| {
                ui.label(format!("{bad} part{} in a colour {} not made in", if bad == 1 { "" } else { "s" }, if bad == 1 { "it is" } else { "they are" }));
                if ui.small_button(crate::i18n::t("Select all")).clicked() {
                    self.selection = problems.iter().flat_map(|p| p.lines.iter().copied()).collect();
                    self.mesh_dirty = true;
                }
            });
        }
        if unknown > 0 {
            ui.small(format!("{unknown} part{} not checked (custom parts, or parts Studio's list doesn't have).", if unknown == 1 { "" } else { "s" }));
        }
        let ctx = ui.ctx().clone();
        let text = ui.visuals().text_color();
        let accent = ui.visuals().selection.bg_fill;
        let mut pick: Option<Vec<usize>> = None;
        let mut paint: Option<(Vec<usize>, u32)> = None;
        egui::ScrollArea::vertical().id_salt("validator").min_scrolled_height(0.0).auto_shrink([false, false]).show(ui, |ui| {
            for p in &problems {
                let on = p.lines.iter().all(|l| self.selection.contains(l));
                let (row, resp) = ui.allocate_exact_size(EVec2::new(ui.available_width(), 34.0), Sense::click());
                if on || resp.hovered() {
                    ui.painter().rect_filled(row, 2.0, if on { accent.gamma_multiply(0.7) } else { ui.visuals().widgets.hovered.weak_bg_fill });
                }
                if let Some(t) = self.thumb(&ctx, &p.part, p.colour) {
                    ui.painter().image(t.id(), Rect::from_min_size(row.min + EVec2::new(2.0, 2.0), EVec2::splat(30.0)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
                let desc = self.lib.description(&p.part);
                line_of_text(ui, row.min + EVec2::new(40.0, 11.0), &desc, 12.5, text, row.width() - 44.0);
                ui.painter().text(row.min + EVec2::new(40.0, 19.0), egui::Align2::LEFT_TOP, format!("{}x  ·  {} is not made", p.lines.len(), self.lib.colours.name(p.colour)), egui::FontId::proportional(11.0), Color32::from_rgb(220, 120, 40));
                if resp.on_hover_text(format!("{desc}\n{}\nClick to select", p.part.trim_end_matches(".dat"))).clicked() {
                    pick = Some(p.lines.clone());
                }
                ui.horizontal(|ui| {
                    ui.add_space(40.0);
                    ui.spacing_mut().item_spacing.x = 3.0;
                    if p.suggestions.is_empty() {
                        ui.small("No colours listed");
                    }
                    for &c in &p.suggestions {
                        let (r, resp) = ui.allocate_exact_size(EVec2::splat(16.0), Sense::click());
                        ui.painter().rect_filled(r, 2.0, rgba(self.lib.colours.get(c)));
                        if resp.on_hover_text(format!("Change to {}", self.lib.colours.name(c))).clicked() {
                            paint = Some((p.lines.clone(), c));
                        }
                    }
                });
            }
        });
        if let Some(l) = pick {
            self.selection = l;
            self.mesh_dirty = true;
        }
        if let Some((lines, c)) = paint {
            let keep = self.cur_color;
            self.selection = lines;
            self.set_selection_color(c);
            self.cur_color = keep;
            self.status = format!("Changed to {}", self.lib.colours.name(c));
        }
    }

    /// The model chooser, search and the steps with their parts (or the Color Validator).
    pub fn step_list(&mut self, ui: &mut egui::Ui) {
        use crate::i18n::t;
        self.hud.steps_panel = true;
        if self.steplist.validator_tab {
            self.colour_validator(ui);
            return;
        }
        // Another model starts with every step open.
        let of = (format!("{:?} {}", self.path, self.title), self.model);
        if self.steplist.seen != of {
            self.steplist.seen = of;
            self.steplist.folded.clear();
            self.steplist.picked.clear();
            self.steplist.seen_step = None;
        }
        let subs: Vec<String> = self.doc.submodels().iter().enumerate().map(|(k, s)| if k == 0 || s.name.is_empty() { t("Main Model").to_string() } else { s.name.clone() }).collect();
        let mut pick = None;
        ui.horizontal(|ui| {
            // The model chooser only when there is something to choose.
            if subs.len() > 1 {
                let w = (ui.available_width() * 0.38).min(220.0);
                egui::ComboBox::from_id_salt("steplist-model").width(w).truncate().selected_text(subs.get(self.model).cloned().unwrap_or_default()).show_ui(ui, |ui| {
                    for (k, s) in subs.iter().enumerate() {
                        if ui.selectable_label(k == self.model, s).clicked() {
                            pick = Some(k);
                        }
                    }
                });
            }
            // The button first, from the right: the search box takes what is left.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let by_step = !self.all_steps;
                if ui.add(egui::Button::selectable(by_step, t("By step")).wrap_mode(egui::TextWrapMode::Extend)).on_hover_text(t("Show by step: the view shows the model only up to the current step")).clicked() {
                    self.all_steps = by_step;
                    self.mesh_dirty = true;
                }
                ui.add_sized([ui.available_width().max(40.0), 20.0], egui::TextEdit::singleline(&mut self.steplist.search).hint_text(t("Search...")));
            });
        });
        if let Some(k) = pick {
            self.model = k;
            self.selection.clear();
            self.refresh();
            self.step = self.step_count() - 1;
            self.fit_view();
        }

        let n = self.step_count();
        let q = self.steplist.search.to_lowercase();
        let mut per_step: Vec<Vec<(usize, String, u32, bool)>> = vec![Vec::new(); n.max(1)];
        // From the document, not the drawn instances, so hidden parts are listed too.
        for (line, step) in self.doc.parts_with_steps(&self.sm()) {
            if let Some(p) = self.doc.part(line) {
                per_step[step.min(n.max(1) - 1)].push((line, p.name.clone(), p.color, p.hidden));
            }
        }
        let sel: HashSet<usize> = self.selection.iter().copied().collect();
        // A step gone to elsewhere (the slider under the model), or a part clicked in the model, comes into sight.
        let (step, part) = ((!self.all_steps).then_some(self.step), (self.selection.len() == 1).then(|| self.selection[0]));
        let to_step = if std::mem::replace(&mut self.steplist.seen_step, step) != step { step } else { None };
        let to_part = if std::mem::replace(&mut self.steplist.seen_part, part) != part { part } else { None };
        let ctx = ui.ctx().clone();
        let accent = ui.visuals().selection.bg_fill;
        let text = ui.visuals().text_color();
        let mut actions: Vec<Box<dyn FnOnce(&mut App)>> = Vec::new();
        // Room for the buttons under the list.
        let height = (ui.available_height() - self.steplist.buttons.max(20.0) - 5.0).max(18.0);
        egui::ScrollArea::vertical().id_salt("steplist").max_height(height).min_scrolled_height(0.0).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let w = ui.available_width();
            // Parts side by side when the bar is wide enough for their names.
            let cols = ((w / 205.0) as usize).max(1);
            for s in 0..n {
                let parts = &per_step[s];
                let matches: Vec<&(usize, String, u32, bool)> = if q.is_empty() {
                    parts.iter().collect()
                } else {
                    parts.iter().filter(|(_, name, _, _)| name.to_lowercase().contains(&q) || self.lib.description(name).to_lowercase().contains(&q)).collect()
                };
                if !q.is_empty() && matches.is_empty() {
                    continue;
                }
                let open = !self.steplist.folded.contains(&s) || !q.is_empty();
                let rows = if open { matches.len().div_ceil(cols) } else { 0 };
                let (block, _) = ui.allocate_exact_size(EVec2::new(w, STEP_ROW + rows as f32 * PART_ROW), Sense::hover());
                let row = Rect::from_min_size(block.min, EVec2::new(w, STEP_ROW));
                let cell = |k: usize| Rect::from_min_size(Pos2::new(row.left() + (k % cols) as f32 * w / cols as f32, row.bottom() + (k / cols) as f32 * PART_ROW), EVec2::new(w / cols as f32, PART_ROW));
                if to_step == Some(s) {
                    ui.scroll_to_rect(row, None);
                }
                if let Some(k) = to_part.and_then(|l| matches.iter().position(|m| m.0 == l)) {
                    ui.scroll_to_rect(if open { cell(k) } else { row }, None);
                }
                // Out of sight: only its room is kept, so long lists stay quick.
                if !ui.is_rect_visible(block) {
                    continue;
                }
                let current = !self.all_steps && self.step == s || self.steplist.picked.contains(&s);
                // The step's row: fold arrow, title, part count; edit and trash buttons on hover.
                let resp = ui.interact(row, ui.scope_id().with(("step", s)), Sense::click());
                let hovered = resp.hovered() || resp.dnd_hover_payload::<DragPart>().is_some();
                if current || hovered {
                    ui.painter().rect_filled(row, 2.0, if current { accent } else { ui.visuals().widgets.hovered.weak_bg_fill });
                }
                let fg = if current { Color32::WHITE } else { text };
                glyph(ui.painter(), row.left_center() + EVec2::new(9.0, 0.0), if open { Glyph::Open } else { Glyph::Folded }, fg);
                let used = line_of_text(ui, row.left_center() + EVec2::new(19.0, 0.0), &format!("{} {}", t("Step"), s + 1), 12.5, fg, w - 80.0);
                line_of_text(ui, row.left_center() + EVec2::new(27.0 + used, 0.0), &if parts.len() == 1 { format!("1 {}", t("part")) } else { format!("{} {}", parts.len(), t("parts")) }, 11.0, fg.gamma_multiply(0.7), w - used - 80.0);
                let trash = Rect::from_center_size(Pos2::new(row.right() - 12.0, row.center().y), EVec2::splat(18.0));
                let edit = Rect::from_center_size(Pos2::new(row.right() - 32.0, row.center().y), EVec2::splat(18.0));
                if hovered || current {
                    glyph(ui.painter(), trash.center(), Glyph::Trash, fg);
                    glyph(ui.painter(), edit.center(), Glyph::Pencil, fg);
                }
                if let Some(p) = resp.dnd_release_payload::<DragPart>() {
                    let line = p.0;
                    let lines: Vec<usize> = if sel.contains(&line) { sel.iter().copied().collect() } else { vec![line] };
                    actions.push(Box::new(move |app: &mut App| {
                        let k = app.move_parts_to_step(&lines, s);
                        app.status = format!("Moved {k} part(s) to step {}", s + 1);
                    }));
                }
                let build_here = move |app: &mut App| {
                    app.step = s;
                    app.all_steps = false;
                    app.mode = Mode::Build;
                    app.mesh_dirty = true;
                    app.status = format!("New parts now go into step {}", s + 1);
                };
                let bin = move |app: &mut App| {
                    if app.delete_step(s) {
                        app.steplist.step_gone(s);
                        app.status = format!("Deleted step {}: its parts joined the step before", s + 1);
                    }
                };
                self.bar.own_menu |= resp.hovered();
                resp.context_menu(|ui| {
                    if ui.button(t("Build in this step")).clicked() {
                        actions.push(Box::new(build_here));
                    }
                    if ui.add_enabled(n > 1, egui::Button::new(t("Delete this step"))).on_hover_text(t("Its parts join the step before")).clicked() {
                        actions.push(Box::new(bin));
                    }
                    ui.separator();
                    self.detach_item(ui, crate::sidebar::Sec::Steps);
                });
                let resp = resp.on_hover_text(t("Click: go to this step (Ctrl / Shift: pick several)  ·  pencil: build in this step  ·  bin: delete the step (its parts join the step before)  ·  drop parts here to move them"));
                if resp.clicked() {
                    let pos = resp.interact_pointer_pos().unwrap_or_default();
                    let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
                    if trash.contains(pos) {
                        actions.push(Box::new(bin));
                    } else if edit.contains(pos) {
                        actions.push(Box::new(build_here));
                    } else if pos.x < row.left() + 18.0 {
                        self.steplist.fold(s);
                    } else if shift {
                        let (from, to) = (self.step.min(s), self.step.max(s));
                        self.steplist.picked.extend(from..=to);
                        actions.push(Box::new(move |app: &mut App| {
                            app.selection.clear();
                            for t in from..=to {
                                app.go_to_step(t, true);
                            }
                            app.step = s;
                        }));
                    } else if ctrl {
                        if !self.steplist.picked.remove(&s) {
                            self.steplist.picked.insert(s);
                        }
                        actions.push(Box::new(move |app: &mut App| app.go_to_step(s, true)));
                    } else {
                        self.steplist.picked.clear();
                        actions.push(Box::new(move |app: &mut App| app.go_to_step(s, false)));
                    }
                }
                if resp.double_clicked() {
                    self.steplist.fold(s);
                }
                if !open {
                    continue;
                }
                // The step's parts.
                for (k, m) in matches.iter().enumerate() {
                    let (line, name, color, hidden) = (m.0, &m.1, m.2, m.3);
                    let prow = cell(k);
                    if !ui.is_rect_visible(prow) {
                        continue;
                    }
                    let presp = ui.interact(prow, ui.scope_id().with(("step-part", line)), Sense::click_and_drag());
                    let on = sel.contains(&line);
                    if on || presp.hovered() {
                        ui.painter().rect_filled(prow, 2.0, if on { accent.gamma_multiply(0.7) } else { ui.visuals().widgets.hovered.weak_bg_fill });
                    }
                    if let Some(t) = self.thumb(&ctx, name, color) {
                        ui.painter().image(t.id(), Rect::from_min_size(prow.min + EVec2::new(18.0, 0.0), EVec2::splat(PART_ROW)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), if hidden { Color32::from_white_alpha(90) } else { Color32::WHITE });
                    }
                    let desc = self.lib.description(name);
                    let pc = if hidden { text.gamma_multiply(0.45) } else if on { Color32::WHITE } else { text };
                    let tools = presp.hovered() || on;
                    line_of_text(ui, prow.left_center() + EVec2::new(22.0 + PART_ROW, 0.0), &desc, 12.0, pc, prow.width() - PART_ROW - 26.0 - if tools { 42.0 } else { 0.0 });
                    let ptrash = Rect::from_center_size(Pos2::new(prow.right() - 12.0, prow.center().y), EVec2::splat(18.0));
                    let peye = Rect::from_center_size(Pos2::new(prow.right() - 32.0, prow.center().y), EVec2::splat(18.0));
                    if tools {
                        glyph(ui.painter(), ptrash.center(), Glyph::Trash, pc);
                        glyph(ui.painter(), peye.center(), if hidden { Glyph::EyeOff } else { Glyph::Eye }, pc);
                    }
                    presp.dnd_set_drag_payload(DragPart(line));
                    let presp = presp.on_hover_text(format!("{desc}\n{}  ·  {}\n{}", name.trim_end_matches(".dat"), self.lib.colours.name(color), t("Drag onto a step to move it  ·  right-click for more")));
                    self.bar.own_menu |= presp.hovered();
                    presp.context_menu(|ui| {
                        if ui.button(if hidden { t("Show") } else { t("Hide") }).clicked() {
                            actions.push(Box::new(move |app: &mut App| app.set_hidden(&[line], !hidden)));
                        }
                        ui.menu_button(t("Move to Step"), |ui| {
                            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                                for to in 0..n {
                                    if to != s && ui.button(format!("{} {}", t("Step"), to + 1)).clicked() {
                                        let lines: Vec<usize> = if sel.contains(&line) { sel.iter().copied().collect() } else { vec![line] };
                                        actions.push(Box::new(move |app: &mut App| {
                                            let k = app.move_parts_to_step(&lines, to);
                                            app.status = format!("Moved {k} part(s) to step {}", to + 1);
                                        }));
                                    }
                                }
                            });
                        });
                        ui.separator();
                        self.detach_item(ui, crate::sidebar::Sec::Steps);
                    });
                    if presp.clicked() {
                        let pos = presp.interact_pointer_pos().unwrap_or_default();
                        let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                        if ptrash.contains(pos) {
                            actions.push(Box::new(move |app: &mut App| {
                                app.selection = vec![line];
                                app.delete_selection();
                            }));
                        } else if peye.contains(pos) {
                            actions.push(Box::new(move |app: &mut App| app.set_hidden(&[line], !hidden)));
                        } else {
                            actions.push(Box::new(move |app: &mut App| {
                                if add {
                                    if let Some(k) = app.selection.iter().position(|x| *x == line) {
                                        app.selection.remove(k);
                                    } else {
                                        app.selection.push(line);
                                    }
                                } else {
                                    app.selection = vec![line];
                                }
                                app.mesh_dirty = true;
                            }));
                        }
                    }
                }
            }
        });
        // The bottom bar: collapse all, expand all, hide, delete, new step (wrapping to a
        // second row in a narrow panel rather than cutting its buttons short).
        let buttons = ui.horizontal_wrapped(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.spacing_mut().item_spacing = EVec2::splat(4.0);
            ui.spacing_mut().interact_size.y = 18.0;
            let all_folded = (0..n).all(|s| self.steplist.folded.contains(&s));
            if all_folded {
                if ui.small_button(crate::i18n::t("Expand all")).on_hover_text("Expand all steps").clicked() {
                    self.steplist.folded.clear();
                }
            } else if ui.small_button(crate::i18n::t("Collapse all")).on_hover_text("Collapse all steps").clicked() {
                self.steplist.folded = (0..n).collect();
            }
            if ui.add_enabled(!self.selection.is_empty(), egui::Button::new(crate::i18n::t("Hide")).small()).on_hover_text("Hide the selected parts").clicked() {
                let sel = self.selection.clone();
                actions.push(Box::new(move |app: &mut App| app.set_hidden(&sel, true)));
            }
            let picked: Vec<usize> = if self.steplist.picked.is_empty() { vec![self.step] } else { self.steplist.picked.iter().copied().collect() };
            if ui.add_enabled(n > 1 && !self.all_steps, egui::Button::new(crate::i18n::t("Delete")).small()).on_hover_text("Delete the current (or picked) steps; their parts join the step before").clicked() {
                let mut picked = picked.clone();
                picked.sort_unstable_by(|a, b| b.cmp(a));
                actions.push(Box::new(move |app: &mut App| {
                    for s in picked {
                        if app.delete_step(s) {
                            app.steplist.step_gone(s);
                        }
                    }
                }));
            }
            if ui.small_button(crate::i18n::t("+ Step")).on_hover_text("Add a new step at the end; new parts go into it").clicked() {
                actions.push(Box::new(|app: &mut App| app.new_step()));
            }
        });
        self.steplist.buttons = buttons.response.rect.height();
        for a in actions {
            a(self);
        }
    }
}


impl crate::editor::Editor {
    fn favourite_colours(&self) -> Vec<u32> {
        load_settings().get("favourite_colours").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_u64().map(|c| c as u32)).collect()).unwrap_or_default()
    }

    /// Moves parts to step `target` (0-based). One undo step.
    pub fn move_parts_to_step(&mut self, lines: &[usize], target: usize) -> usize {
        let sm = self.sm();
        let steps: BTreeMap<usize, usize> = self.doc.parts_with_steps(&sm).into_iter().collect();
        let sel = lines.iter().copied().filter(|l| steps.get(l).is_some_and(|s| *s != target)).map(|l| (l, target)).collect();
        self.move_parts(sel)
    }

    /// Goes to step `s`: the view shows the model up to it and its parts are selected.
    pub fn go_to_step(&mut self, s: usize, add: bool) {
        self.step = s;
        self.all_steps = false;
        let sm = self.sm();
        let parts: Vec<usize> = self.doc.parts_with_steps(&sm).into_iter().filter(|p| p.1 == s).map(|p| p.0).collect();
        if add {
            for p in parts {
                if !self.selection.contains(&p) {
                    self.selection.push(p);
                }
            }
        } else {
            self.selection = parts;
        }
        self.mesh_dirty = true;
    }
}


impl crate::editor::Editor {
    /// Deletes step `s`: its parts join the step before it (the first step's join the next).
    pub fn delete_step(&mut self, s: usize) -> bool {
        let lines = self.step_lines();
        let k = if s > 0 { lines.get(s - 1) } else { lines.first() };
        let Some(&line) = k else { return false };
        self.push_undo();
        self.doc.lines.remove(line);
        self.selection.clear();
        self.changed();
        self.step = self.step.min(self.step_count().saturating_sub(1));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::StepListState;

    #[test]
    fn folded_steps_stay_folded_when_one_is_deleted() {
        let mut s = StepListState::default();
        for k in [1, 3, 5] {
            s.fold(k);
        }
        s.step_gone(3);
        let mut f: Vec<usize> = s.folded.iter().copied().collect();
        f.sort();
        assert_eq!(f, [1, 4]);
        s.fold(4);
        assert!(!s.folded.contains(&4) && s.folded.contains(&1));
    }
}
