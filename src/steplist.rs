//! The right-hand panel laid out like the original's: the Color Palette (current colour,
//! favourite colours, colours in the model) and the Step List (Studio `StepList`,
//! `StepList_StepItem`, `StepList_PartItem`, `StepListControlPanel`): a model chooser, search,
//! "show by step", steps that fold open to their parts, click to go to a step, per-step and
//! per-part buttons, a right-click "Move to Step", dragging parts onto another step, and the
//! collapse / expand / hide / delete / new-step bar at the bottom.

use crate::{load_settings, rgba, save_settings, App, Mode};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Vec2 as EVec2};
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
pub struct StepListState {
    pub expanded: HashSet<usize>,
    pub search: String,
    pub validator_tab: bool,
    /// The colour chooser: search text, the colour group picked on its left, and whether
    /// colours the selected part isn't made in are listed (dimmed).
    pub colour_search: String,
    pub colour_group: Option<i32>,
    pub hide_unavailable: bool,
    /// Steps picked with Ctrl / Shift clicks (for Delete and Hide in the bottom bar).
    pub picked: HashSet<usize>,
}

/// A part row being dragged onto a step.
#[derive(Clone, Copy)]
struct DragPart(usize);

#[derive(Clone, Copy)]
enum Glyph {
    Folded,
    Open,
    Pencil,
    Trash,
    Eye,
    EyeOff,
}

/// Small line icons drawn with the painter (the bundled font has no symbols for these).
fn glyph(p: &egui::Painter, c: Pos2, g: Glyph, col: Color32) {
    let st = egui::Stroke::new(1.4, col);
    let at = |x: f32, y: f32| c + EVec2::new(x, y);
    match g {
        Glyph::Folded => {
            p.add(egui::Shape::convex_polygon(vec![at(-2.5, -4.5), at(3.5, 0.0), at(-2.5, 4.5)], col, egui::Stroke::NONE));
        }
        Glyph::Open => {
            p.add(egui::Shape::convex_polygon(vec![at(-4.5, -2.5), at(4.5, -2.5), at(0.0, 3.5)], col, egui::Stroke::NONE));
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

/// Colour families for the colour chooser, from the LDraw colour names and alpha.
fn family(name: &str, alpha: u8) -> &'static str {
    let n = name.to_lowercase();
    if alpha < 255 || n.starts_with("trans") {
        "Transparent"
    } else if ["chrome", "metal", "pearl", "gold", "silver", "copper", "speckle", "glitter", "rubber", "glow", "opal", "satin"].iter().any(|k| n.contains(k)) {
        "Special"
    } else {
        "Solid"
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
        let col = self.lib.colours.get(code);
        ui.painter().rect_filled(r, 2.0, rgba(col));
        if col.rgba[3] < 255 {
            // Transparent colours get a diagonal, as in the original's swatches.
            ui.painter().line_segment([r.left_bottom(), r.right_top()], egui::Stroke::new(1.0, Color32::from_white_alpha(120)));
        }
        if code == self.cur_color {
            ui.painter().rect_stroke(r, 2.0, egui::Stroke::new(2.0, Color32::from_rgb(255, 140, 25)), egui::StrokeKind::Outside);
        }
        let name = self.lib.colours.name(code);
        resp.on_hover_text(format!("{name} ({code})"))
    }

    /// COLOR PALETTE: paint bucket and eyedropper, the current colour's chooser, Favorite
    /// Colors and Content Colors.
    pub fn colour_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.strong(crate::i18n::t("COLOR PALETTE"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                use crate::tools::Tool;
                let t = self.tools.tool;
                if ui.selectable_label(t == Tool::Eyedrop, crate::i18n::t("Eyedropper")).on_hover_text("Eyedropper: click a part to take its colour").clicked() {
                    self.set_tool(if t == Tool::Eyedrop { Tool::Select } else { Tool::Eyedrop });
                }
                if ui.selectable_label(t == Tool::Paint, crate::i18n::t("Paint")).on_hover_text("Paint bucket: click parts to give them the current colour").clicked() {
                    self.set_tool(if t == Tool::Paint { Tool::Select } else { Tool::Paint });
                }
            });
        });
        let cur = self.cur_color;
        let name = self.lib.colours.name(cur);
        let mut chosen = None;
        ui.horizontal(|ui| {
        self.swatch(ui, cur, 20.0);
        let width = ui.available_width();
        // Studio's colour chooser: a search box, colour groups down the left (All first), the
        // colours by category on the right, and colours the selected part isn't made in
        // dimmed (or hidden with "Color not available" off).
        let parts: Vec<String> = match &self.placing {
            Some(p) => vec![p.clone()],
            None => {
                let mut v: Vec<String> = self.selected_parts().iter().filter_map(|l| self.doc.part(*l).map(|p| p.name.clone())).collect();
                v.sort();
                v.dedup();
                v
            }
        };
        let made = self.made_in(&parts);
        let info = self.colour_avail();
        // Clicks inside (the search box, the colour groups) keep it open; picking a colour closes it.
        egui::ComboBox::from_id_salt("colour-chooser").width(width - 8.0).selected_text(name).height(440.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, |ui| {
            ui.set_min_width(320.0);
            ui.add(egui::TextEdit::singleline(&mut self.steplist.colour_search).hint_text(crate::i18n::t("Search colours")).desired_width(300.0));
            let q = self.steplist.colour_search.to_lowercase();
            let palette = self.lib.colours.palette();
            // Colour groups, each shown by its most colourful member; neutrals first.
            let mut groups: BTreeMap<i32, Vec<u32>> = BTreeMap::new();
            for &code in &palette {
                if let Some((_, g)) = info.colour_info.get(&code) {
                    groups.entry(*g).or_default().push(code);
                }
            }
            let hsv = |c: u32| egui::ecolor::Hsva::from(rgba(self.lib.colours.get(c)));
            let mut order: Vec<(i32, u32)> = groups.iter().map(|(g, list)| (*g, *list.iter().max_by(|a, b| (hsv(**a).s * hsv(**a).v).total_cmp(&(hsv(**b).s * hsv(**b).v))).unwrap())).collect();
            order.sort_by(|a, b| (a.0 != -1).cmp(&(b.0 != -1)).then(hsv(a.1).h.total_cmp(&hsv(b.1).h)));
            ui.horizontal_top(|ui| {
                // The colour-group column only while browsing: during a search it doesn't follow
                // the matches and only confuses.
                if q.is_empty() { ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    if ui.selectable_label(self.steplist.colour_group.is_none(), "All").clicked() {
                        self.steplist.colour_group = None;
                    }
                    for (g, rep) in &order {
                        let (r, resp) = ui.allocate_exact_size(EVec2::new(34.0, 20.0), Sense::click());
                        ui.painter().rect_filled(r, 2.0, rgba(self.lib.colours.get(*rep)));
                        if self.steplist.colour_group == Some(*g) {
                            ui.painter().rect_stroke(r, 2.0, egui::Stroke::new(2.0, Color32::from_rgb(255, 140, 25)), egui::StrokeKind::Outside);
                        }
                        if resp.on_hover_text("Show this colour group").clicked() {
                            self.steplist.colour_group = Some(*g);
                        }
                    }
                }); }
                ui.vertical(|ui| {
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        let mut cats: BTreeMap<(u8, String), Vec<u32>> = BTreeMap::new();
                        for &code in &palette {
                            let n = self.lib.colours.name(code);
                            let entry = info.colour_info.get(&code);
                            if !q.is_empty() && !n.to_lowercase().contains(&q) && !code.to_string().starts_with(&q) {
                                continue;
                            }
                            if q.is_empty() && self.steplist.colour_group.is_some() && entry.map(|e| e.1) != self.steplist.colour_group {
                                continue;
                            }
                            let unavailable = made.as_ref().is_some_and(|m| !m.contains(&code));
                            if unavailable && self.steplist.hide_unavailable {
                                continue;
                            }
                            let cat = entry.map(|e| e.0.clone()).unwrap_or_else(|| format!("{} Colors", family(&n, self.lib.colours.get(code).rgba[3])));
                            let rank = match cat.as_str() {
                                "Solid Colors" => 0,
                                "Transparent Colors" => 1,
                                _ => 2,
                            };
                            cats.entry((rank, cat)).or_default().push(code);
                        }
                        if cats.is_empty() {
                            ui.label(crate::i18n::t("No colours match."));
                        }
                        for ((_, cat), mut list) in cats {
                            ui.label(egui::RichText::new(cat).strong());
                            list.sort_by_key(|c| self.lib.colours.name(*c));
                            for code in list {
                                let unavailable = made.as_ref().is_some_and(|m| !m.contains(&code));
                                ui.horizontal(|ui| {
                                    let r = self.swatch(ui, code, 14.0);
                                    let n = self.lib.colours.name(code);
                                    let label = if unavailable { egui::RichText::new(format!("{n}  (not made)")).weak() } else { egui::RichText::new(n) };
                                    if r.clicked() || ui.selectable_label(code == cur, label).clicked() {
                                        chosen = Some(code);
                                        // The next search starts empty, not "lime" + "orange".
                                        self.steplist.colour_search.clear();
                                        ui.close();
                                    }
                                });
                            }
                        }
                    });
                });
            });
            if made.is_some() {
                let mut show = !self.steplist.hide_unavailable;
                if ui.checkbox(&mut show, crate::i18n::t("Color not available")).on_hover_text("Also list the colours the selected part isn't made in (dimmed)").changed() {
                    self.steplist.hide_unavailable = !show;
                }
            }
        });
        });
        if let Some(c) = chosen {
            self.set_selection_color(c);
        }
        egui::CollapsingHeader::new(crate::i18n::t("Favorite Colors")).default_open(true).show(ui, |ui| {
            let mut favs = self.favourite_colours();
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = EVec2::splat(3.0);
                let mut remove = None;
                for &c in &favs {
                    let r = self.swatch(ui, c, 18.0);
                    if r.clicked() {
                        self.set_selection_color(c);
                    }
                    r.context_menu(|ui| {
                        if ui.button(crate::i18n::t("Remove from favourites")).clicked() {
                            remove = Some(c);
                        }
                    });
                }
                if let Some(c) = remove {
                    favs.retain(|x| *x != c);
                    changed = true;
                }
                if ui.small_button("+").on_hover_text("Add the current colour").clicked() && !favs.contains(&self.cur_color) {
                    favs.push(self.cur_color);
                    changed = true;
                }
            });
            if changed {
                self.set_favourite_colours(&favs);
            }
        });
        egui::CollapsingHeader::new(crate::i18n::t("Content Colors")).default_open(true).show(ui, |ui| {
            let mut used: Vec<u32> = self.instances.iter().map(|i| i.color).collect::<HashSet<_>>().into_iter().collect();
            used.sort();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = EVec2::splat(3.0);
                for c in used {
                    if self.swatch(ui, c, 18.0).clicked() {
                        self.set_selection_color(c);
                    }
                }
            });
        });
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
        // From the window's height: the side panel scrolls, so what is left below has no end.
        let height = (ui.ctx().content_rect().height() * 0.33).max(160.0);
        egui::ScrollArea::vertical().id_salt("validator").max_height(height).auto_shrink([false, false]).show(ui, |ui| {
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
                let room = ((row.width() - 44.0) / 6.5).max(8.0) as usize;
                let short: String = if desc.chars().count() > room { desc.chars().take(room - 1).collect::<String>() + "…" } else { desc.clone() };
                ui.painter().text(row.min + EVec2::new(40.0, 4.0), egui::Align2::LEFT_TOP, short, egui::FontId::proportional(12.5), text);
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

    /// STEP LIST / COLOR VALIDATOR tabs, the model chooser, search and the steps.
    pub fn step_list(&mut self, ui: &mut egui::Ui) {
        self.hud.steps_panel = true;
        if self.shot.is_some() && self.frames < 2 {
            // Screenshots show the first step folded open, so its part rows are in the picture.
            self.steplist.expanded.insert(0);
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.steplist.validator_tab, false, egui::RichText::new(crate::i18n::t("STEP LIST")).strong());
            ui.selectable_value(&mut self.steplist.validator_tab, true, egui::RichText::new(crate::i18n::t("COLOR VALIDATOR")).strong())
                .on_hover_text("Parts in colours LEGO doesn't make them in, with colours they are made in");
        });
        // Model chooser.
        let subs = self.doc.submodels();
        let cur = subs.get(self.model).map(|s| if s.name.is_empty() || self.model == 0 { crate::i18n::t("Main Model").to_string() } else { s.name.clone() }).unwrap_or_else(|| crate::i18n::t("Main Model").into());
        let mut pick = None;
        egui::ComboBox::from_id_salt("steplist-model").width(ui.available_width() - 8.0).selected_text(cur).show_ui(ui, |ui| {
            for (k, s) in subs.iter().enumerate() {
                let label = if k == 0 { crate::i18n::t("Main Model").to_string() } else { s.name.clone() };
                if ui.selectable_label(k == self.model, label).clicked() {
                    pick = Some(k);
                }
            }
        });
        if let Some(k) = pick {
            self.model = k;
            self.selection.clear();
            self.refresh();
            self.step = self.step_count() - 1;
            self.fit_view();
        }
        if self.steplist.validator_tab {
            self.colour_validator(ui);
            return;
        }
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 70.0).max(60.0);
            ui.add_sized([w, 20.0], egui::TextEdit::singleline(&mut self.steplist.search).hint_text(crate::i18n::t("Search...")));
            let by_step = !self.all_steps;
            if ui.selectable_label(by_step, crate::i18n::t("By step")).on_hover_text("Show by step: the view shows the model only up to the current step").clicked() {
                self.all_steps = by_step;
                self.mesh_dirty = true;
            }
        });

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
        let ctx = ui.ctx().clone();
        let accent = ui.visuals().selection.bg_fill;
        let text = ui.visuals().text_color();
        let mut actions: Vec<Box<dyn FnOnce(&mut App)>> = Vec::new();
        // From the window's height: the side panel scrolls, so what is left below has no end.
        let height = (ui.ctx().content_rect().height() * 0.33).max(160.0);
        egui::ScrollArea::vertical().id_salt("steplist").max_height(height).auto_shrink([false, false]).show(ui, |ui| {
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
                let open = self.steplist.expanded.contains(&s) || !q.is_empty();
                let current = !self.all_steps && self.step == s || self.steplist.picked.contains(&s);
                // The step's row: fold arrow, title, part count; edit and trash buttons on hover.
                let (row, resp) = ui.allocate_exact_size(EVec2::new(ui.available_width(), 22.0), Sense::click());
                let hovered = resp.hovered() || resp.dnd_hover_payload::<DragPart>().is_some();
                if current || hovered {
                    ui.painter().rect_filled(row, 2.0, if current { accent } else { ui.visuals().widgets.hovered.weak_bg_fill });
                }
                let fg = if current { Color32::WHITE } else { text };
                glyph(ui.painter(), row.left_center() + EVec2::new(11.0, 0.0), if open { Glyph::Open } else { Glyph::Folded }, fg);
                ui.painter().text(row.left_center() + EVec2::new(24.0, 0.0), egui::Align2::LEFT_CENTER, format!("{} {}", crate::i18n::t("Step"), s + 1), egui::FontId::proportional(13.5), fg);
                ui.painter().text(row.left_center() + EVec2::new(84.0, 0.0), egui::Align2::LEFT_CENTER, format!("{} part{}", parts.len(), if parts.len() == 1 { "" } else { "s" }), egui::FontId::proportional(11.0), fg.gamma_multiply(0.7));
                let trash = Rect::from_center_size(Pos2::new(row.right() - 14.0, row.center().y), EVec2::splat(18.0));
                let edit = Rect::from_center_size(Pos2::new(row.right() - 36.0, row.center().y), EVec2::splat(18.0));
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
                let resp = resp.on_hover_text("Click: go to this step (Ctrl / Shift: pick several)  ·  pencil: build in this step  ·  bin: delete the step (its parts join the step before)  ·  drop parts here to move them");
                if resp.clicked() {
                    let pos = resp.interact_pointer_pos().unwrap_or_default();
                    let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
                    if trash.contains(pos) {
                        actions.push(Box::new(move |app: &mut App| {
                            app.steplist.expanded.clear();
                            app.steplist.picked.clear();
                            if app.delete_step(s) {
                                app.status = format!("Deleted step {}: its parts joined the step before", s + 1);
                            }
                        }));
                    } else if edit.contains(pos) {
                        actions.push(Box::new(move |app: &mut App| {
                            app.step = s;
                            app.all_steps = false;
                            app.mode = Mode::Build;
                            app.mesh_dirty = true;
                            app.status = format!("New parts now go into step {}", s + 1);
                        }));
                    } else if pos.x < row.left() + 20.0 {
                        if !self.steplist.expanded.remove(&s) {
                            self.steplist.expanded.insert(s);
                        }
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
                    if !self.steplist.expanded.remove(&s) {
                        self.steplist.expanded.insert(s);
                    }
                }
                if !open {
                    continue;
                }
                // The step's parts.
                for m in &matches {
                    let (line, name, color, hidden) = (m.0, &m.1, m.2, m.3);
                    let (prow, presp) = ui.allocate_exact_size(EVec2::new(ui.available_width(), 22.0), Sense::click_and_drag());
                    let on = sel.contains(&line);
                    if on || presp.hovered() {
                        ui.painter().rect_filled(prow, 2.0, if on { accent.gamma_multiply(0.7) } else { ui.visuals().widgets.hovered.weak_bg_fill });
                    }
                    if let Some(t) = self.thumb(&ctx, name, color) {
                        ui.painter().image(t.id(), Rect::from_min_size(prow.min + EVec2::new(22.0, 1.0), EVec2::splat(20.0)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), if hidden { Color32::from_white_alpha(90) } else { Color32::WHITE });
                    }
                    let desc = self.lib.description(name);
                    let short: String = if desc.chars().count() > 28 { desc.chars().take(27).collect::<String>() + "…" } else { desc };
                    let pc = if hidden { text.gamma_multiply(0.45) } else if on { Color32::WHITE } else { text };
                    ui.painter().text(prow.left_center() + EVec2::new(48.0, 0.0), egui::Align2::LEFT_CENTER, short, egui::FontId::proportional(12.0), pc);
                    let ptrash = Rect::from_center_size(Pos2::new(prow.right() - 14.0, prow.center().y), EVec2::splat(18.0));
                    let peye = Rect::from_center_size(Pos2::new(prow.right() - 36.0, prow.center().y), EVec2::splat(18.0));
                    if presp.hovered() || on {
                        glyph(ui.painter(), ptrash.center(), Glyph::Trash, pc);
                        glyph(ui.painter(), peye.center(), if hidden { Glyph::EyeOff } else { Glyph::Eye }, pc);
                    }
                    presp.dnd_set_drag_payload(DragPart(line));
                    let presp = presp.on_hover_text(format!("{}  ·  {}\nDrag onto a step to move it  ·  right-click for more", name.trim_end_matches(".dat"), self.lib.colours.name(color)));
                    presp.context_menu(|ui| {
                        if ui.button(if hidden { "Show" } else { "Hide" }).clicked() {
                            actions.push(Box::new(move |app: &mut App| app.set_hidden(&[line], !hidden)));
                        }
                        ui.menu_button(crate::i18n::t("Move to Step"), |ui| {
                            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                                for t in 0..n {
                                    if t != s && ui.button(format!("{} {}", crate::i18n::t("Step"), t + 1)).clicked() {
                                        let lines: Vec<usize> = if sel.contains(&line) { sel.iter().copied().collect() } else { vec![line] };
                                        actions.push(Box::new(move |app: &mut App| {
                                            let k = app.move_parts_to_step(&lines, t);
                                            app.status = format!("Moved {k} part(s) to step {}", t + 1);
                                        }));
                                    }
                                }
                            });
                        });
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
        ui.horizontal_wrapped(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            if ui.small_button(crate::i18n::t("Collapse all")).on_hover_text("Collapse all steps").clicked() {
                self.steplist.expanded.clear();
            }
            if ui.small_button(crate::i18n::t("Expand all")).on_hover_text("Expand all steps").clicked() {
                self.steplist.expanded = (0..n).collect();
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
                        app.delete_step(s);
                        app.steplist.expanded.clear();
                        app.steplist.picked.clear();
                    }
                }));
            }
            if ui.small_button(crate::i18n::t("+ Step")).on_hover_text("Add a new step at the end; new parts go into it").clicked() {
                actions.push(Box::new(|app: &mut App| app.new_step()));
            }
        });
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
    use super::family;

    #[test]
    fn colour_families() {
        assert_eq!(family("Trans-Clear", 128), "Transparent");
        assert_eq!(family("Pearl Gold", 255), "Special");
        assert_eq!(family("Red", 255), "Solid");
    }
}
