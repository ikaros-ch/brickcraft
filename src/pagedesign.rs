//! The Instruction Maker's page designer (the window side): the pages on the left (Navigator),
//! the page in the middle with boxes to drag and size, the selection on the right (Inspector).
//! The page is the same picture PNG export writes, and every change goes through
//! `Editor::layout`, the same path MCP's page tools use.

use crate::export::{page_image, PicCache};
use crate::ins::{self, ItemKind, SlotKind};
use crate::App;
use eframe::egui::{self, Color32, Key, Pos2, Rect, Sense, Vec2 as EVec2};

#[derive(Clone, Debug, PartialEq)]
pub enum Sel {
    Box { slot: usize, which: &'static str },
    Item(String),
}

#[derive(Default)]
pub struct PageDesign {
    pub page: usize,
    pub sel: Option<Sel>,
    /// What is being dragged: its box when the drag began (mm), whether it is a resize, and how
    /// far the pointer has gone (points; added up each frame, since the press point is gone by
    /// the time the button is released).
    drag: Option<(Sel, [f32; 4], bool, EVec2)>,
    tex: Option<(String, egui::TextureHandle)>,
    cache: PicCache,
    cache_key: String,
    pub new_text: String,
    pub new_template: String,
    /// What the Inspector is editing for a text item: (id, text, size, bold).
    text_edit: Option<(String, String, f32, bool)>,
    /// Drawn at least once (self-test).
    pub shown: bool,
    /// Insert > Size Guide: the parts it can show on this page, each with its tick.
    pub size_dialog: Option<Vec<(String, u32, String, bool)>>,
    /// The right panel's Format / Global Style tab when nothing is selected.
    pub global_tab: bool,
    /// A step picture being turned with the right mouse button: its slot, its view when the
    /// drag began, how far the pointer has gone.
    turn: Option<(usize, ins::StepView, EVec2)>,
    /// A step view being changed with a slider (applied when the mouse is let go).
    pending_view: Option<(usize, ins::StepView)>,
}

const WHICH: [&str; 4] = ["picture", "callout", "parts", "number"];

impl App {
    fn model_key(&self) -> String {
        format!("{}/{}/{}/{}", self.ed.undo.len(), self.ed.redo.len(), self.ed.doc.lines.len(), self.ed.title)
    }

    /// Every box on the current page with its place (mm), bottom to top.
    fn page_boxes(&self) -> Vec<(Sel, [f32; 4])> {
        let pages = self.ed.pages();
        let Some(page) = pages.get(self.pd.page) else { return Vec::new() };
        let steps = ins::flat_steps(&self.ed.doc);
        let mut out = Vec::new();
        for (si, s) in page.slots.iter().enumerate() {
            if let SlotKind::Step(Some(k)) = s.kind {
                let b = ins::step_boxes(s, &steps[k]);
                for (w, r) in WHICH.iter().zip([b.picture, b.callout, b.parts, b.number]) {
                    if let Some(r) = r {
                        out.push((Sel::Box { slot: si, which: w }, r));
                    }
                }
            }
        }
        for it in &page.items {
            out.push((Sel::Item(it.id.clone()), it.rect));
        }
        out
    }

    fn apply(&mut self, r: Result<(), String>) {
        if let Err(e) = r {
            self.ed.status = e;
        }
    }

    fn place(&mut self, sel: &Sel, r: [f32; 4]) {
        let p = self.pd.page;
        let r = match sel {
            Sel::Box { slot, which } => {
                let (slot, which) = (*slot, *which);
                self.ed.layout(|ins, n| ins.set_box(n, p, slot, which, r))
            }
            Sel::Item(id) => {
                let id = id.clone();
                self.ed.layout(|ins, n| ins.move_item(n, p, &id, r, None))
            }
        };
        self.apply(r);
    }

    /// The page in the middle of the window.
    pub fn page_designer(&mut self, ui: &mut egui::Ui) {
        self.pd.shown = true;
        self.page_top_bar(ui);
        self.size_guide_dialog(ui.ctx());
        let avail = ui.available_rect_before_wrap();
        ui.painter().rect_filled(avail, 0.0, if self.dark { Color32::from_gray(38) } else { Color32::from_gray(200) });
        let setup = self.ed.ins.setup();
        let pages = self.ed.pages();
        if pages.is_empty() {
            return;
        }
        self.pd.page = self.pd.page.min(pages.len() - 1);
        let scale = ((avail.width() - 40.0) / setup.w).min((avail.height() - 40.0) / setup.h).max(0.2);
        let pr = Rect::from_center_size(avail.center(), EVec2::new(setup.w * scale, setup.h * scale));
        let ppp = ui.ctx().pixels_per_point();
        let px_w = ((pr.width() * ppp / 64.0).ceil() * 64.0).min(2400.0);
        let dpi = px_w / setup.w * 25.4;
        let mk = self.model_key();
        if self.pd.cache_key != mk {
            self.pd.cache = PicCache::default();
            self.pd.cache_key = mk.clone();
        }
        let key = format!("{}/{px_w}/{}/{mk}", self.pd.page, self.ed.ins.rev);
        if self.pd.tex.as_ref().is_none_or(|t| t.0 != key) {
            let ed = &mut self.ed;
            if let Some(img) = page_image(&mut ed.lib, &ed.doc, &ed.ins, &ed.title, self.pd.page, dpi, &mut self.pd.cache) {
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                let tex = ui.ctx().load_texture("page", ci, egui::TextureOptions::LINEAR);
                self.pd.tex = Some((key, tex));
            }
        }
        ui.painter().rect_filled(pr.translate(EVec2::splat(4.0)), 0.0, Color32::from_black_alpha(70));
        if let Some((_, t)) = &self.pd.tex {
            ui.painter().image(t.id(), pr, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        let to_s = |r: [f32; 4]| Rect::from_min_size(pr.min + EVec2::new(r[0] * scale, r[1] * scale), EVec2::new(r[2] * scale, r[3] * scale));
        let boxes = self.page_boxes();
        let resp = ui.interact(pr, ui.scope_id().with("page"), Sense::click_and_drag());
        let pointer = resp.hover_pos();
        let hovered = pointer.and_then(|p| boxes.iter().rev().find(|(_, r)| to_s(*r).contains(p)).map(|b| b.0.clone()));
        let accent = Color32::from_rgb(255, 140, 25);
        let handle = |r: Rect| Rect::from_center_size(r.right_bottom(), EVec2::splat(10.0));
        // Margins and slots, faintly.
        let content = setup.content();
        ui.painter().rect_stroke(to_s(content), 0.0, egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 160, 220, 90)), egui::StrokeKind::Inside);
        for s in &pages[self.pd.page].slots {
            ui.painter().rect_stroke(to_s(s.rect), 0.0, egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 160, 220, 60)), egui::StrokeKind::Inside);
        }
        for (sel, r) in &boxes {
            let on = self.pd.sel.as_ref() == Some(sel);
            if on || hovered.as_ref() == Some(sel) {
                let rr = to_s(*r);
                ui.painter().rect_stroke(rr, 0.0, egui::Stroke::new(if on { 2.0 } else { 1.0 }, if on { accent } else { accent.gamma_multiply(0.6) }), egui::StrokeKind::Outside);
                if on {
                    ui.painter().rect_filled(handle(rr), 1.0, accent);
                }
            }
        }
        // Right-drag on a step's picture turns the model in it; the wheel over it zooms.
        let picture_at = |p: Pos2| boxes.iter().rev().find(|(s, r)| matches!(s, Sel::Box { which: "picture", .. }) && to_s(*r).contains(p)).and_then(|(s, _)| if let Sel::Box { slot, .. } = s { Some(*slot) } else { None });
        let page_now = self.pd.page;
        let view_of = |slot: usize| pages[page_now].slots.get(slot).and_then(|s| s.view).unwrap_or_default();
        if resp.drag_started_by(egui::PointerButton::Secondary) {
            if let Some(slot) = resp.interact_pointer_pos().and_then(picture_at) {
                self.pd.turn = Some((slot, view_of(slot), EVec2::ZERO));
            }
        }
        if let Some(t) = self.pd.turn.as_mut() {
            t.2 += resp.drag_delta();
            let v = ins::StepView { yaw: t.1.yaw + t.2.x * 0.4, pitch: (t.1.pitch + t.2.y * 0.4).clamp(-89.0, 89.0), zoom: t.1.zoom };
            let label = format!("turn {:.0}°, tilt {:.0}° (let go to apply)", v.yaw, v.pitch);
            if let Some(p) = pointer {
                ui.painter().text(p + EVec2::new(14.0, 14.0), egui::Align2::LEFT_TOP, label, egui::FontId::proportional(13.0), accent);
            }
            if !ui.input(|i| i.pointer.secondary_down()) {
                let slot = t.0;
                self.pd.turn = None;
                let p = self.pd.page;
                let r = self.ed.layout(|ins, n| ins.set_step_view(n, p, slot, Some(v)));
                self.apply(r);
            }
        }
        if let Some(slot) = pointer.and_then(picture_at) {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let v = view_of(slot);
                let z = (v.zoom * (1.0 + scroll * 0.0015)).clamp(0.2, 6.0);
                let p = self.pd.page;
                let r = self.ed.layout(|ins, n| ins.set_step_view(n, p, slot, Some(ins::StepView { zoom: z, ..v })));
                self.apply(r);
            }
        }
        // Dragging moves a box; dragging its corner handle sizes it.
        if resp.drag_started_by(egui::PointerButton::Primary) {
            if let Some(p) = resp.interact_pointer_pos() {
                let sel_box = self.pd.sel.clone().and_then(|s| boxes.iter().find(|b| b.0 == s).cloned());
                match sel_box {
                    Some((s, r)) if handle(to_s(r)).contains(p) => self.pd.drag = Some((s, r, true, EVec2::ZERO)),
                    _ => {
                        if let Some((s, r)) = boxes.iter().rev().find(|(_, r)| to_s(*r).contains(p)).cloned() {
                            self.pd.sel = Some(s.clone());
                            self.pd.text_edit = None;
                            self.pd.drag = Some((s, r, false, EVec2::ZERO));
                        }
                    }
                }
            }
        }
        let moved = |start: [f32; 4], resize: bool, d: EVec2| -> [f32; 4] {
            let (dx, dy) = (d.x / scale, d.y / scale);
            if resize { [start[0], start[1], (start[2] + dx).max(3.0), (start[3] + dy).max(3.0)] } else { [start[0] + dx, start[1] + dy, start[2], start[3]] }
        };
        if let Some(dr) = self.pd.drag.as_mut() {
            dr.3 += resp.drag_delta();
            let (start, resize, d) = (dr.1, dr.2, dr.3);
            ui.painter().rect_stroke(to_s(moved(start, resize, d)), 0.0, egui::Stroke::new(2.0, accent), egui::StrokeKind::Outside);
            if resp.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
                let (sel, start, resize, d) = self.pd.drag.take().unwrap();
                if d.length() > 1.0 {
                    self.place(&sel, moved(start, resize, d));
                }
            }
        }
        if resp.clicked() {
            self.pd.sel = hovered;
            self.pd.text_edit = None;
        }
        let label = format!("Page {} / {}   ·   drag a box to move it, its corner to size it   ·   right-drag a step picture to turn it, wheel to zoom", self.pd.page + 1, pages.len());
        ui.painter().text(avail.left_top() + EVec2::new(10.0, 8.0), egui::Align2::LEFT_TOP, label, egui::FontId::proportional(13.0), ui.visuals().text_color());
    }

    /// Studio's bar above the page: Lock Page, Change Layout, Insert.
    fn page_top_bar(&mut self, ui: &mut egui::Ui) {
        let pages = self.ed.pages();
        let Some(page) = pages.get(self.pd.page) else { return };
        let p = self.pd.page;
        ui.horizontal(|ui| {
            ui.add_space((ui.available_width() / 2.0 - 190.0).max(0.0));
            let locked = page.locked;
            if ui.selectable_label(locked, if locked { "Page locked" } else { "Lock Page" }).on_hover_text("A locked page can't be changed").clicked() {
                let r = self.ed.layout(|ins, n| ins.set_locked(n, p, !locked));
                self.apply(r);
            }
            ui.menu_button(crate::i18n::t("Change Layout"), |ui| {
                for t in ins::TEMPLATES {
                    if ui.selectable_label(page.template == t.0, format!("{}  ({} step{})", t.0, t.1 * t.2, if t.1 * t.2 == 1 { "" } else { "s" })).clicked() {
                        let r = self.ed.layout(|ins, n| ins.set_template(n, p, t.0));
                        self.apply(r);
                        ui.close();
                    }
                }
            });
            ui.menu_button(crate::i18n::t("+ Insert"), |ui| {
                let c = self.ed.ins.setup().content();
                if ui.button(crate::i18n::t("Image…")).clicked() {
                    ui.close();
                    self.insert_picture(c);
                }
                if ui.button(crate::i18n::t("Text")).clicked() {
                    ui.close();
                    let kind = ItemKind::Text { text: "Text".into(), size: 24.0, color: [0, 0, 0], bold: false };
                    let r = [c[0] + c[2] / 2.0 - 10.0, c[1] + c[3] / 2.0, 20.0, 24.0 / ins::PX_PER_MM * 1.25];
                    self.insert_item(kind, r);
                }
                if ui.button(crate::i18n::t("Arrow")).clicked() {
                    ui.close();
                    let (x, y) = (c[0] + c[2] / 2.0, c[1] + c[3] / 2.0);
                    self.insert_item(ItemKind::Arrow { pts: vec![[x - 25.0, y - 15.0], [x, y]], width: 4.0, color: [0, 0, 0] }, [0.0; 4]);
                }
                if ui.button(crate::i18n::t("Flip")).on_hover_text("The turn-the-model-over sign").clicked() {
                    ui.close();
                    let r = self.ed.add_flip(p);
                    self.select_new(r);
                }
                if ui.button(crate::i18n::t("1:1  Size Guide…")).on_hover_text("Parts drawn at their real size: axles, beams, pins, bars, tiles, plates and bricks").clicked() {
                    ui.close();
                    match self.ed.size_guide_candidates(p) {
                        Ok(list) => self.pd.size_dialog = Some(list.into_iter().map(|(a, b, c)| (a, b, c, false)).collect()),
                        Err(e) => self.ed.status = e,
                    }
                }
                if ui.button(crate::i18n::t("Color Guide")).on_hover_text("The colours of this page's parts").clicked() {
                    ui.close();
                    let r = self.ed.add_color_guide(p);
                    self.select_new(r);
                }
                if ui.button(crate::i18n::t("Bill of Materials")).on_hover_text("A parts-list page after this one").clicked() {
                    ui.close();
                    match self.ed.layout(|ins, n| ins.add_bom_page(n, p + 1)) {
                        Ok(k) => self.pd.page = k,
                        Err(e) => self.ed.status = e,
                    }
                }
            });
        });
    }

    fn select_new(&mut self, r: Result<String, String>) {
        match r {
            Ok(id) => self.pd.sel = Some(Sel::Item(id)),
            Err(e) => self.ed.status = e,
        }
    }

    fn insert_item(&mut self, kind: ItemKind, r: [f32; 4]) {
        let p = self.pd.page;
        let res = self.ed.layout(|ins, n| ins.add_item(n, p, kind, r));
        self.select_new(res);
    }

    fn insert_picture(&mut self, c: [f32; 4]) {
        let Some(f) = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg"]).pick_file() else { return };
        match image::open(&f) {
            Ok(img) => {
                let mut png = Vec::new();
                let _ = img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png);
                let w = (c[2] * 0.4).min(img.width() as f32 / ins::PX_PER_MM);
                let h = w * img.height() as f32 / img.width().max(1) as f32;
                let p = self.pd.page;
                let r = [c[0] + (c[2] - w) / 2.0, c[1] + (c[3] - h) / 2.0, w, h];
                let res = self.ed.layout(|ins, n| {
                    let path = ins.add_image_bytes(png);
                    ins.add_item(n, p, ItemKind::Image { path }, r)
                });
                self.select_new(res);
            }
            Err(e) => self.ed.status = format!("Could not open the picture: {e}"),
        }
    }

    /// Insert > Size Guide (Studio's "Create Size Guide"): the page's parts that can have one,
    /// with a picture, item number, name and colour; ticked ones get a guide each.
    fn size_guide_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut list) = self.pd.size_dialog.take() else { return };
        let mut open = true;
        let mut create = false;
        egui::Window::new("Create Size Guide").collapsible(false).resizable(true).open(&mut open).show(ctx, |ui| {
            if list.is_empty() {
                ui.label(crate::i18n::t("No parts on this page can have a size guide."));
                ui.weak(crate::i18n::t("(Technic axles, beams and pins, bars, tiles, plates and bricks at least 2 studs long)"));
            }
            egui::Grid::new("size-guide-list").striped(true).num_columns(5).show(ui, |ui| {
                for h in ["", "Image", "Item no.", "Name", "Color"] {
                    ui.strong(h);
                }
                ui.end_row();
                for (part, colour, desc, on) in list.iter_mut() {
                    ui.checkbox(on, "");
                    match self.thumb(ctx, part, *colour) {
                        Some(t) => drop(ui.add(egui::Image::new(&t).fit_to_exact_size(EVec2::splat(36.0)))),
                        None => drop(ui.label("")),
                    }
                    ui.label(part.as_str());
                    ui.label(desc.as_str());
                    ui.label(self.ed.lib.colours.name(*colour));
                    ui.end_row();
                }
            });
            ui.horizontal(|ui| {
                create = ui.add_enabled(list.iter().any(|l| l.3), egui::Button::new(crate::i18n::t("Create"))).clicked();
                if ui.button(crate::i18n::t("Cancel")).clicked() {
                    list.clear();
                    list.push((String::new(), 0, String::new(), false));
                }
            });
        });
        if create {
            let p = self.pd.page;
            for (part, colour, _, on) in &list {
                if *on {
                    let r = self.ed.add_size_guide(p, Some((part.as_str(), *colour)));
                    self.select_new(r);
                }
            }
            return;
        }
        let cancelled = list.len() == 1 && list[0].0.is_empty();
        if open && !cancelled {
            self.pd.size_dialog = Some(list);
        }
    }

    /// Format (this page) / Global Style (every page): Studio's style panel.
    fn style_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.pd.global_tab, false, egui::RichText::new(crate::i18n::t("FORMAT")).strong());
            ui.selectable_value(&mut self.pd.global_tab, true, egui::RichText::new(crate::i18n::t("GLOBAL STYLE")).strong());
        });
        let p = self.pd.page;
        let pages = self.ed.pages();
        let Some(page) = pages.get(p) else { return };
        let global = self.pd.global_tab;
        let mut s = if global { self.ed.ins.global_style() } else { page.style };
        let before = s;
        if !global {
            ui.horizontal(|ui| {
                ui.weak(if page.own_style { "This page has its own style" } else { "This page uses the global style" });
                if page.own_style && ui.small_button(crate::i18n::t("Revert")).on_hover_text("Back to the global style").clicked() {
                    let r = self.ed.layout(|ins, n| ins.set_style(n, Some(p), None));
                    self.apply(r);
                }
                if ui.small_button(crate::i18n::t("Update Global")).on_hover_text("Make this the style of every page").clicked() {
                    let st = page.style;
                    let r = self.ed.layout(|ins, n| ins.set_style(n, None, Some(st)));
                    self.apply(r);
                }
            });
        }
        let colour = |ui: &mut egui::Ui, c: &mut [u8; 3]| {
            let mut col = Color32::from_rgb(c[0], c[1], c[2]);
            let ch = egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::Opaque).changed();
            *c = [col.r(), col.g(), col.b()];
            ch
        };
        ui.label(egui::RichText::new(crate::i18n::t("STYLE")).strong());
        egui::Grid::new("page-style").num_columns(3).show(ui, |ui| {
            let mut fill = s.fill.is_some();
            let mut fc = s.fill.unwrap_or([255, 255, 255]);
            ui.checkbox(&mut fill, crate::i18n::t("Fill"));
            colour(ui, &mut fc);
            ui.end_row();
            s.fill = fill.then_some(fc);
            let mut border = s.border.is_some();
            let mut bc = s.border.unwrap_or([0, 0, 0]);
            ui.checkbox(&mut border, crate::i18n::t("Border"));
            ui.add(egui::DragValue::new(&mut s.border_px).range(0.0..=60.0).suffix(" px"));
            colour(ui, &mut bc);
            ui.end_row();
            s.border = border.then_some(bc);
            ui.label(crate::i18n::t("Radius"));
            ui.add(egui::DragValue::new(&mut s.radius_px).range(0.0..=200.0).suffix(" px"));
            ui.end_row();
        });
        ui.label(egui::RichText::new(crate::i18n::t("LINE SEPARATOR")).strong());
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Between"));
            ui.checkbox(&mut s.sep_cols, crate::i18n::t("Columns"));
            ui.checkbox(&mut s.sep_rows, crate::i18n::t("Rows"));
        });
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Line"));
            ui.add(egui::DragValue::new(&mut s.sep_px).range(0.0..=40.0).suffix(" px"));
            colour(ui, &mut s.sep_color);
        });
        ui.label(egui::RichText::new(crate::i18n::t("SLOT SPACING")).strong());
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Across"));
            ui.add(egui::DragValue::new(&mut s.spacing[0]).range(0.0..=80.0).speed(0.5).suffix(" mm"));
            ui.label(crate::i18n::t("Down"));
            ui.add(egui::DragValue::new(&mut s.spacing[1]).range(0.0..=80.0).speed(0.5).suffix(" mm"));
        });
        if s != before {
            let target = if global { None } else { Some(p) };
            let r = self.ed.layout(|ins, n| ins.set_style(n, target, Some(s)));
            self.apply(r);
        }
    }

    /// The camera of a step's picture (Studio's Step Editor view): turn, tilt, zoom.
    fn step_view_panel(&mut self, ui: &mut egui::Ui, slot: usize) {
        let p = self.pd.page;
        let pages = self.ed.pages();
        let Some(s) = pages.get(p).and_then(|pg| pg.slots.get(slot)) else { return };
        let own = s.view.is_some();
        let mut v = s.view.unwrap_or_default();
        let before = v;
        ui.separator();
        ui.label(egui::RichText::new(crate::i18n::t("STEP VIEW")).strong());
        ui.add(egui::Slider::new(&mut v.yaw, -180.0..=180.0).suffix("°").text("Turn"));
        ui.add(egui::Slider::new(&mut v.pitch, -89.0..=89.0).suffix("°").text("Tilt"));
        ui.add(egui::Slider::new(&mut v.zoom, 0.2..=6.0).logarithmic(true).text("Zoom"));
        let mut set: Option<Option<ins::StepView>> = None;
        ui.horizontal_wrapped(|ui| {
            for (name, yaw, pitch) in [("Front", 0.0, 0.0), ("Back", 180.0, 0.0), ("Left", -90.0, 0.0), ("Right", 90.0, 0.0), ("Top", 0.0, 89.0), ("Iso", 34.4, 28.6)] {
                if ui.small_button(name).clicked() {
                    set = Some(Some(ins::StepView { yaw, pitch, zoom: v.zoom }));
                }
            }
        });
        ui.horizontal(|ui| {
            if ui.button(crate::i18n::t("Use the 3D view's angle")).on_hover_text("The angle the Build view shows now").clicked() {
                set = Some(Some(ins::StepView { yaw: self.cam.yaw.to_degrees(), pitch: self.cam.pitch.to_degrees(), zoom: v.zoom }));
            }
            if own && ui.button(crate::i18n::t("Reset")).clicked() {
                set = Some(None);
            }
        });
        if set.is_none() && v != before && !ui.input(|i| i.pointer.any_down()) {
            set = Some(Some(v));
        }
        if set.is_none() && v != before {
            // Sliders apply when let go; until then the numbers move.
            self.pd.pending_view = Some((slot, v));
        }
        if let Some((s2, pv)) = self.pd.pending_view.take() {
            if !ui.input(|i| i.pointer.any_down()) {
                set = Some(Some(pv));
                let _ = s2;
            } else {
                self.pd.pending_view = Some((s2, pv));
            }
        }
        if let Some(view) = set {
            let r = self.ed.layout(|ins, n| ins.set_step_view(n, p, slot, view));
            self.apply(r);
        }
    }

    /// Navigator: the pages, page setup and what to add.
    pub fn page_navigator(&mut self, ui: &mut egui::Ui) {
        let pages = self.ed.pages();
        let steps = ins::flat_steps(&self.ed.doc);
        ui.heading(crate::i18n::t("Pages"));
        if self.pd.new_template.is_empty() {
            self.pd.new_template = "OneByOne".into();
        }
        let cur = pages.get(self.pd.page).map(|p| p.template.clone()).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Steps on this page"));
            let mut pick = None;
            egui::ComboBox::from_id_salt("page-template").selected_text(&cur).show_ui(ui, |ui| {
                for t in ins::TEMPLATES {
                    if ui.selectable_label(cur == t.0, format!("{}  ({})", t.0, t.1 * t.2)).clicked() {
                        pick = Some(t.0);
                    }
                }
            });
            if let Some(t) = pick {
                let p = self.pd.page;
                let r = self.ed.layout(|ins, n| ins.set_template(n, p, t));
                self.apply(r);
            }
        });
        tile_grid(ui, |ui| {
            if tile(ui, PIcon::AddPage, "Add page", "Add a page after this one (steps flow on through the pages)", true).clicked() {
                let (at, t) = (self.pd.page + 1, self.pd.new_template.clone());
                match self.ed.layout(|ins, n| ins.add_page(n, at, &t)) {
                    Ok(k) => self.pd.page = k,
                    Err(e) => self.ed.status = e,
                }
            }
            if tile(ui, PIcon::RemovePage, "Remove", "Remove this page", pages.len() > 1).clicked() {
                let p = self.pd.page;
                let r = self.ed.layout(|ins, n| ins.remove_page(n, p));
                self.apply(r);
                self.pd.sel = None;
            }
            if tile(ui, PIcon::Undo, "Undo", "Undo the last page change (Ctrl+Z)", true).clicked() {
                self.ed.ins.undo();
            }
            if tile(ui, PIcon::Redo, "Redo", "Redo the page change", true).clicked() {
                self.ed.ins.redo();
            }
            if tile(ui, PIcon::Reset, "Reset", "Reset Layout: back to one step per page", true).clicked() {
                self.ed.exec("HandleReset");
                self.pd.sel = None;
            }
        });
        egui::CollapsingHeader::new("Page setup").show(ui, |ui| {
            let s = self.ed.ins.setup();
            let mut paper = if s.paper == "Custom" { "A4".to_string() } else { s.paper.to_string() };
            let mut portrait = s.h > s.w;
            let mut margin = s.margins[0];
            let mut changed = false;
            egui::ComboBox::from_id_salt("paper").selected_text(&paper).show_ui(ui, |ui| {
                for p in ["A4", "A3", "A2", "Letter", "Legal", "Tabloid"] {
                    changed |= ui.selectable_value(&mut paper, p.to_string(), p).changed();
                }
            });
            changed |= ui.checkbox(&mut portrait, crate::i18n::t("Portrait")).changed();
            changed |= ui.add(egui::DragValue::new(&mut margin).range(0.0..=60.0).speed(0.5).suffix(" mm margins")).drag_stopped();
            if changed {
                let r = self.ed.layout(|ins, n| ins.set_setup(n, &paper, portrait, margin));
                self.apply(r);
            }
            let mut hl = self.ed.ins.highlight_new();
            if ui.checkbox(&mut hl, crate::i18n::t("Highlight new parts")).on_hover_text(crate::i18n::t("Draw the parts from earlier steps paler, so each step's new parts stand out")).changed() {
                let r = self.ed.layout(|ins, n| ins.set_highlight_new(n, hl));
                self.apply(r);
            }
        });
        ui.separator();
        ui.label(crate::i18n::t("Add to this page"));
        ui.add(egui::TextEdit::singleline(&mut self.pd.new_text).hint_text(crate::i18n::t("Text")));
        tile_grid(ui, |ui| {
            let s = self.ed.ins.setup();
            let c = s.content();
            if tile(ui, PIcon::Text, "Text", "Add the typed text to this page", !self.pd.new_text.trim().is_empty()).clicked() {
                let t = self.pd.new_text.trim().to_string();
                let size = 24.0;
                let w = ins::text_width(&t, size / ins::PX_PER_MM).max(10.0);
                let p = self.pd.page;
                let kind = ItemKind::Text { text: t, size, color: [0, 0, 0], bold: false };
                match self.ed.layout(|ins, n| ins.add_item(n, p, kind, [c[0] + c[2] / 2.0 - w / 2.0, c[1] + c[3] / 2.0, w, size / ins::PX_PER_MM * 1.25])) {
                    Ok(id) => self.pd.sel = Some(Sel::Item(id)),
                    Err(e) => self.ed.status = e,
                }
                self.pd.new_text.clear();
            }
            if tile(ui, PIcon::Arrow, "Arrow", "Add an arrow to this page", true).clicked() {
                let (x, y) = (c[0] + c[2] / 2.0, c[1] + c[3] / 2.0);
                let p = self.pd.page;
                let kind = ItemKind::Arrow { pts: vec![[x - 25.0, y - 15.0], [x, y]], width: 4.0, color: [0, 0, 0] };
                match self.ed.layout(|ins, n| ins.add_item(n, p, kind, [0.0; 4])) {
                    Ok(id) => self.pd.sel = Some(Sel::Item(id)),
                    Err(e) => self.ed.status = e,
                }
            }
            if tile(ui, PIcon::Picture, "Picture", "Add a picture to this page", true).clicked() {
                if let Some(f) = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg"]).pick_file() {
                    match image::open(&f) {
                        Ok(img) => {
                            let mut png = Vec::new();
                            let _ = img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png);
                            let w = (c[2] * 0.4).min(img.width() as f32 / ins::PX_PER_MM);
                            let h = w * img.height() as f32 / img.width().max(1) as f32;
                            let p = self.pd.page;
                            let r = [c[0] + (c[2] - w) / 2.0, c[1] + (c[3] - h) / 2.0, w, h];
                            match self.ed.layout(|ins, n| {
                                let path = ins.add_image_bytes(png);
                                ins.add_item(n, p, ItemKind::Image { path }, r)
                            }) {
                                Ok(id) => self.pd.sel = Some(Sel::Item(id)),
                                Err(e) => self.ed.status = e,
                            }
                        }
                        Err(e) => self.ed.status = format!("Could not open the picture: {e}"),
                    }
                }
            }
        });
        ui.label(crate::i18n::t("Export"));
        tile_grid(ui, |ui| {
            if tile(ui, PIcon::Pdf, "PDF", "Export every page as one PDF", true).clicked() {
                self.export_pdf();
            }
            if tile(ui, PIcon::Png, "PNG", "Export every page as a PNG picture", true).clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.ed.status = match self.ed.write_export("png", &dir) {
                        Ok(()) => format!("Wrote {} pages to {}", pages.len(), dir.display()),
                        Err(e) => format!("PNG export failed: {e}"),
                    };
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("page-list").show(ui, |ui| {
            for (i, p) in pages.iter().enumerate() {
                let held: Vec<usize> = p.slots.iter().filter_map(|s| if let SlotKind::Step(Some(k)) = s.kind { Some(k + 1) } else { None }).collect();
                let what = if p.slots.iter().any(|s| s.kind == SlotKind::Cover) {
                    "Cover".to_string()
                } else if p.slots.iter().any(|s| s.kind == SlotKind::Bom) {
                    "Parts list".to_string()
                } else if held.is_empty() {
                    "No steps".to_string()
                } else if held.len() == 1 {
                    format!("Step {}", held[0])
                } else {
                    format!("Steps {}–{}", held[0], held[held.len() - 1])
                };
                let extra = if p.items.is_empty() { String::new() } else { format!("  +{}", p.items.len()) };
                if ui.selectable_label(i == self.pd.page, format!("{:>3}   {what}{extra}{}", i + 1, if p.generated { "  (auto)" } else { "" })).clicked() {
                    self.pd.page = i;
                    self.pd.sel = None;
                }
            }
        });
        let _ = steps;
    }

    /// Inspector: the selected box or item.
    pub fn page_inspector(&mut self, ui: &mut egui::Ui) {
        ui.heading(crate::i18n::t("Inspector"));
        let Some(sel) = self.pd.sel.clone() else {
            self.style_panel(ui);
            ui.separator();
            ui.weak(crate::i18n::t("Click a box on the page to move or size it: a step's picture, parts list, submodel callout or number, or a text, arrow, picture or guide."));
            return;
        };
        let Some((_, r)) = self.page_boxes().into_iter().find(|b| b.0 == sel) else {
            self.pd.sel = None;
            return;
        };
        let p = self.pd.page;
        let mut nr = r;
        let mut changed = false;
        ui.label(match &sel {
            Sel::Box { which, .. } => format!("Step {which} box"),
            Sel::Item(_) => "Page item".into(),
        });
        egui::Grid::new("insp-rect").num_columns(2).show(ui, |ui| {
            for (k, name) in ["Left", "Top", "Width", "Height"].iter().enumerate() {
                ui.label(*name);
                changed |= ui.add(egui::DragValue::new(&mut nr[k]).speed(0.5).suffix(" mm")).drag_stopped();
                ui.end_row();
            }
        });
        if changed || (nr != r && !ui.input(|i| i.pointer.any_down())) {
            self.place(&sel, nr);
        }
        match &sel {
            Sel::Box { slot, which } => {
                if *which == "picture" {
                    self.step_view_panel(ui, *slot);
                }
                if ui.button(crate::i18n::t("Back to automatic")).clicked() {
                    let (slot, which) = (*slot, *which);
                    let res = self.ed.layout(|ins, n| ins.clear_box(n, p, slot, which));
                    self.apply(res);
                }
            }
            Sel::Item(id) => {
                let item = self.ed.pages().get(p).and_then(|pg| pg.items.iter().find(|i| &i.id == id).cloned());
                if let Some(ins::Item { kind: ItemKind::Text { text, size, bold, .. }, .. }) = &item {
                    if self.pd.text_edit.as_ref().is_none_or(|t| &t.0 != id) {
                        self.pd.text_edit = Some((id.clone(), text.clone(), *size, *bold));
                    }
                    let mut apply = false;
                    if let Some(t) = self.pd.text_edit.as_mut() {
                        ui.add(egui::TextEdit::multiline(&mut t.1).desired_rows(2));
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut t.2).range(4.0..=200.0).suffix(" px"));
                            ui.checkbox(&mut t.3, crate::i18n::t("Bold"));
                            apply = ui.button(crate::i18n::t("Apply")).clicked();
                        });
                    }
                    if apply {
                        let (_, t, s, b) = self.pd.text_edit.clone().unwrap();
                        let id = id.clone();
                        let res = self.ed.layout(|ins, n| ins.set_item_text(n, p, &id, &t, s, b));
                        self.apply(res);
                    }
                }
                if ui.button(crate::i18n::t("Delete")).clicked() {
                    let id = id.clone();
                    let res = self.ed.layout(|ins, n| ins.remove_item(n, p, &id));
                    self.apply(res);
                    self.pd.sel = None;
                }
            }
        }
    }

    /// Keys while the page designer is open. Returns true (model keys don't apply here).
    pub fn page_keys(&mut self, ctx: &egui::Context) -> bool {
        if ctx.egui_wants_keyboard_input() {
            return true;
        }
        let n = self.ed.pages().len();
        ctx.input_mut(|i| {
            let cmd = egui::Modifiers::COMMAND;
            if i.consume_key(cmd, Key::Z) {
                self.ed.ins.undo();
            }
            if i.consume_key(cmd, Key::Y) {
                self.ed.ins.redo();
            }
            if i.consume_key(egui::Modifiers::NONE, Key::PageDown) || i.consume_key(egui::Modifiers::NONE, Key::ArrowRight) {
                self.pd.page = (self.pd.page + 1).min(n.saturating_sub(1));
                self.pd.sel = None;
            }
            if i.consume_key(egui::Modifiers::NONE, Key::PageUp) || i.consume_key(egui::Modifiers::NONE, Key::ArrowLeft) {
                self.pd.page = self.pd.page.saturating_sub(1);
                self.pd.sel = None;
            }
        });
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Delete)) {
            if let Some(Sel::Item(id)) = self.pd.sel.clone() {
                let p = self.pd.page;
                let res = self.ed.layout(|ins, n| ins.remove_item(n, p, &id));
                self.apply(res);
                self.pd.sel = None;
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::S)) {
            self.run_command(ctx, "HandleSaveModel");
        }
        true
    }
}

// ---------------------------------------------------------------- icon buttons

#[derive(Clone, Copy)]
enum PIcon {
    AddPage,
    RemovePage,
    Undo,
    Redo,
    Reset,
    Text,
    Arrow,
    Picture,
    Pdf,
    Png,
}

/// Tiles side by side, wrapping into rows like a grid.
fn tile_grid(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = EVec2::splat(4.0);
        add(ui);
    });
}

/// A button with a drawn icon and its name under it.
fn tile(ui: &mut egui::Ui, icon: PIcon, label: &str, tip: &str, enabled: bool) -> egui::Response {
    let (full, resp) = ui.allocate_exact_size(EVec2::new(56.0, 54.0), if enabled { Sense::click() } else { Sense::hover() });
    let v = ui.visuals();
    let bg = if enabled && resp.is_pointer_button_down_on() {
        v.widgets.active.weak_bg_fill
    } else if enabled && resp.hovered() {
        v.widgets.hovered.weak_bg_fill
    } else {
        v.widgets.inactive.weak_bg_fill
    };
    let col = if enabled { v.text_color() } else { v.weak_text_color() };
    let p = ui.painter();
    p.rect_filled(full, 5.0, bg);
    paint_page_icon(p, Rect::from_center_size(Pos2::new(full.center().x, full.top() + 20.0), EVec2::splat(26.0)), icon, col);
    p.text(Pos2::new(full.center().x, full.bottom() - 8.0), egui::Align2::CENTER_CENTER, crate::i18n::t(label), egui::FontId::proportional(11.0), col);
    resp.on_hover_text(tip)
}

fn paint_page_icon(p: &egui::Painter, r: Rect, icon: PIcon, col: Color32) {
    use egui::{Shape, Stroke, StrokeKind};
    let (c, s) = (r.center(), r.width() * 0.5);
    let st = Stroke::new(1.7, col);
    let at = |x: f32, y: f32| c + EVec2::new(x * s, y * s);
    let sheet = |p: &egui::Painter, dx: f32| {
        p.rect_stroke(Rect::from_min_max(at(-0.55 + dx, -0.9), at(0.55 + dx, 0.9)), 2.0, st, StrokeKind::Middle);
    };
    let turn = |p: &egui::Painter, flip: f32| {
        // Three quarters of a circle with an arrowhead: undo turns left, redo right.
        let pts: Vec<Pos2> = (0..=14).map(|i| {
            let a = (-2.9 + 4.4 * i as f32 / 14.0) * flip + if flip < 0.0 { std::f32::consts::PI } else { 0.0 };
            at(0.0, 0.1) + EVec2::new(a.cos(), a.sin()) * s * 0.7
        }).collect();
        let (a, b) = (pts[pts.len() - 2], pts[pts.len() - 1]);
        p.add(Shape::line(pts, st));
        let d = (b - a).normalized();
        let n = EVec2::new(-d.y, d.x);
        p.add(Shape::convex_polygon(vec![b + d * 3.0, b - d * 4.0 + n * 4.5, b - d * 4.0 - n * 4.5], col, Stroke::NONE));
    };
    match icon {
        PIcon::AddPage | PIcon::RemovePage => {
            sheet(p, -0.3);
            let (b, h) = (at(0.65, 0.6), s * 0.38);
            p.circle_stroke(b, h, st);
            p.line_segment([b - EVec2::X * h * 0.55, b + EVec2::X * h * 0.55], st);
            if matches!(icon, PIcon::AddPage) {
                p.line_segment([b - EVec2::Y * h * 0.55, b + EVec2::Y * h * 0.55], st);
            }
        }
        PIcon::Undo => turn(p, -1.0),
        PIcon::Redo => turn(p, 1.0),
        PIcon::Reset => {
            // A 2x2 grid of boxes: the default layout.
            for (x, y) in [(-0.85, -0.85), (0.05, -0.85), (-0.85, 0.05), (0.05, 0.05)] {
                p.rect_stroke(Rect::from_min_size(at(x, y), EVec2::splat(s * 0.8)), 1.5, st, StrokeKind::Middle);
            }
        }
        PIcon::Text => {
            p.line_segment([at(-0.7, -0.7), at(0.7, -0.7)], Stroke::new(2.4, col));
            p.line_segment([at(0.0, -0.7), at(0.0, 0.8)], Stroke::new(2.4, col));
            p.line_segment([at(-0.25, 0.8), at(0.25, 0.8)], Stroke::new(2.4, col));
        }
        PIcon::Arrow => {
            let (a, b) = (at(-0.8, 0.7), at(0.7, -0.7));
            p.line_segment([a, b], Stroke::new(2.4, col));
            let d = (b - a).normalized();
            let n = EVec2::new(-d.y, d.x);
            p.add(Shape::convex_polygon(vec![b + d * 2.0, b - d * 9.0 + n * 5.0, b - d * 9.0 - n * 5.0], col, Stroke::NONE));
        }
        PIcon::Picture => {
            p.rect_stroke(Rect::from_min_max(at(-0.9, -0.7), at(0.9, 0.7)), 2.0, st, StrokeKind::Middle);
            p.add(Shape::convex_polygon(vec![at(-0.7, 0.55), at(-0.15, -0.15), at(0.25, 0.55)], col, Stroke::NONE));
            p.add(Shape::convex_polygon(vec![at(0.0, 0.55), at(0.4, 0.0), at(0.75, 0.55)], col, Stroke::NONE));
            p.circle_filled(at(0.45, -0.38), s * 0.14, col);
        }
        PIcon::Pdf | PIcon::Png => {
            sheet(p, 0.0);
            // A tray under the page with a down arrow: saving it out.
            p.line_segment([at(-0.3, -0.35), at(0.3, -0.35)], Stroke::new(1.4, col));
            p.line_segment([at(-0.3, -0.05), at(0.3, -0.05)], Stroke::new(1.4, col));
            let b = at(0.0, 0.75);
            p.line_segment([at(0.0, 0.2), b], st);
            p.add(Shape::convex_polygon(vec![b + EVec2::Y * 3.0, b - EVec2::Y * 2.0 - EVec2::X * 5.0, b - EVec2::Y * 2.0 + EVec2::X * 5.0], col, Stroke::NONE));
        }
    }
}
