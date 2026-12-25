//! The right-hand bar of the building window: sections under each other (colours, the selected part,
//! steps, reference images, parts list, warnings). Each folds, the lines between them are dragged to
//! share out the height, and a right click takes one out as a window of its own ("Detach") and
//! back ("Reattach"). What the person arranged is remembered.

use crate::{i18n::t, load_settings, save_settings, App, APP_NAME};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Vec2 as EVec2};
use serde_json::{json, Value};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sec {
    Colours,
    Selected,
    Steps,
    Images,
    Parts,
    Warnings,
}

impl Sec {
    pub const ALL: [Sec; 6] = [Sec::Colours, Sec::Selected, Sec::Steps, Sec::Images, Sec::Parts, Sec::Warnings];

    /// Its name in the settings file.
    fn key(self) -> &'static str {
        ["colours", "selected", "steps", "images", "parts", "warnings"][self as usize]
    }

    pub fn title(self) -> &'static str {
        t(["COLOR PALETTE", "SELECTION", "STEP LIST", "REFERENCE IMAGES", "PARTS LIST", "WARNINGS"][self as usize])
    }

    /// The least height it is of use at.
    fn least(self) -> f32 {
        [52.0, 40.0, 110.0, 60.0, 50.0, 26.0][self as usize]
    }

    /// Takes what room is left; the others keep the height they were given.
    fn grows(self) -> bool {
        matches!(self, Sec::Steps | Sec::Parts)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub open: bool,
    pub detached: bool,
    /// The height of what is under its heading, in the bar.
    h: f32,
    /// Its own window: where it is on the screen (once known) and its size.
    at: Option<Pos2>,
    size: EVec2,
}

pub struct SideBar {
    list: [Section; 6],
    /// Its width, as the person dragged it.
    pub width: f32,
    /// As last written to the settings, and since when it differs.
    saved: Value,
    since: Option<f64>,
    /// A window of its own as it was opened, and the last frame it was shown in.
    windows: [Option<(egui::ViewportBuilder, u64)>; 6],
    /// The pointer is over a row that has a right-click menu of its own.
    pub own_menu: bool,
    /// How many reference images there were, and whether a light was being changed: more, or one now, opens the section.
    images: usize,
    lamp: bool,
}

impl Default for SideBar {
    fn default() -> SideBar {
        let sec = |open, h, size: [f32; 2]| Section { open, detached: false, h, at: None, size: size.into() };
        let list = [sec(true, 92.0, [560.0, 660.0]), sec(true, 74.0, [340.0, 260.0]), sec(true, 360.0, [420.0, 640.0]), sec(false, 120.0, [340.0, 320.0]), sec(true, 110.0, [480.0, 560.0]), sec(true, 44.0, [460.0, 260.0])];
        SideBar { list, width: 310.0, saved: Value::Null, since: None, windows: Default::default(), own_menu: false, images: 0, lamp: false }
    }
}

impl SideBar {
    pub fn at(&mut self, s: Sec) -> &mut Section {
        &mut self.list[s as usize]
    }

    /// Whether a section is shown in a window of its own.
    pub fn has_window(&self, s: Sec) -> bool {
        self.windows[s as usize].is_some()
    }

    /// As the person left it.
    pub fn load() -> SideBar {
        let mut b = SideBar::default();
        let v = load_settings().get("side_bar").cloned().unwrap_or_default();
        b.read(&v);
        b.saved = b.write();
        b
    }

    fn read(&mut self, v: &Value) {
        let num = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite()).map(|x| x as f32);
        if let Some(w) = num(v, "width") {
            self.width = w.clamp(200.0, 4000.0);
        }
        for s in Sec::ALL {
            let Some(e) = v.get(s.key()) else { continue };
            let x = self.at(s);
            x.open = e.get("open").and_then(Value::as_bool).unwrap_or(x.open);
            x.detached = e.get("detached").and_then(Value::as_bool).unwrap_or(false);
            x.h = num(e, "height").unwrap_or(x.h).clamp(s.least(), 4000.0);
            if let (Some(w), Some(h)) = (num(e, "w"), num(e, "h")) {
                x.size = EVec2::new(w.clamp(200.0, 8000.0), h.clamp(120.0, 8000.0));
            }
            x.at = num(e, "x").zip(num(e, "y")).map(|(x, y)| Pos2::new(x, y));
        }
    }

    fn write(&self) -> Value {
        let mut v = json!({ "width": self.width.round() });
        for s in Sec::ALL {
            let x = &self.list[s as usize];
            v[s.key()] = json!({ "open": x.open, "detached": x.detached, "height": x.h.round(), "w": x.size.x.round(), "h": x.size.y.round() });
            if let Some(p) = x.at {
                v[s.key()]["x"] = json!(p.x.round());
                v[s.key()]["y"] = json!(p.y.round());
            }
        }
        v
    }
}

/// Shares `total` out over sections that want these heights: (wanted, least, grows). The growing ones
/// take up what is left or missing; when that isn't enough, all of them do.
fn share(total: f32, want: &[(f32, f32, bool)]) -> Vec<f32> {
    let fill = |total: f32, of: &[usize], out: &mut [f32]| {
        let mut left: Vec<usize> = of.to_vec();
        let mut room = total;
        loop {
            let sum: f32 = left.iter().map(|k| want[*k].0.max(1.0)).sum();
            let small = left.iter().position(|k| want[*k].0.max(1.0) * room / sum < want[*k].1);
            let Some(p) = small else {
                for k in left {
                    out[k] = want[k].0.max(1.0) * room / sum;
                }
                return;
            };
            let k = left.remove(p);
            out[k] = want[k].1;
            room -= want[k].1;
        }
    };
    let mut out = vec![0.0; want.len()];
    let (grow, keep): (Vec<usize>, Vec<usize>) = (0..want.len()).partition(|k| want[*k].2);
    let rest = total - keep.iter().map(|k| want[*k].0.max(want[*k].1)).sum::<f32>();
    if !grow.is_empty() && rest >= grow.iter().map(|k| want[*k].1).sum() {
        for k in keep {
            out[k] = want[k].0.max(want[k].1);
        }
        fill(rest, &grow, &mut out);
    } else {
        fill(total, &(0..want.len()).collect::<Vec<_>>(), &mut out);
    }
    out
}

/// The line under section `k` was dragged down by `d` (up when negative): the sections on the side it
/// goes to give way, the nearest first, none below its least.
fn drag_line(h: &mut [f32], least: &[f32], k: usize, d: f32) {
    let (grows, give): (usize, Vec<usize>) = if d > 0.0 { (k, (k + 1..h.len()).collect()) } else { (k + 1, (0..=k).rev().collect()) };
    let mut need = d.abs();
    for g in give {
        let take = need.min((h[g] - least[g]).max(0.0));
        h[g] -= take;
        h[grows] += take;
        need -= take;
    }
}

/// A section's heading and the line to drag under it, in points.
const HEAD: f32 = 25.0;
const LINE: f32 = 7.0;

/// One line of text from `at` (its left middle), cut short with "…" where `width` ends; returns its width.
pub fn line_of_text(ui: &egui::Ui, at: Pos2, text: &str, size: f32, colour: Color32, width: f32) -> f32 {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), egui::FontId::proportional(size), colour);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(8.0));
    let g = ui.painter().layout_job(job);
    let w = g.size().x;
    ui.painter().galley(at - EVec2::new(0.0, g.size().y / 2.0), g, colour);
    w
}

impl App {
    /// The bar: the headings and what is under them, filling its height.
    pub fn side(&mut self, ui: &mut egui::Ui) {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        ui.spacing_mut().item_spacing.y = 0.0;
        // A reference image that came in, or a light to change, shows itself.
        let (images, lamp) = (self.ed.refimgs.list.len(), self.lamp_ui.open.is_some());
        if images > std::mem::replace(&mut self.bar.images, images) {
            self.bar.at(Sec::Images).open = true;
        }
        if lamp && !std::mem::replace(&mut self.bar.lamp, lamp) {
            let s = self.bar.at(Sec::Selected);
            (s.open, s.h) = (true, s.h.max(230.0));
        }
        self.bar.lamp = lamp;
        let shown: Vec<Sec> = Sec::ALL.into_iter().filter(|s| self.bar.at(*s).open && !self.bar.at(*s).detached).collect();
        let total = ui.available_height() - 1.0 - HEAD * Sec::ALL.len() as f32 - LINE * shown.len().saturating_sub(1) as f32;
        let want: Vec<(f32, f32, bool)> = shown.iter().map(|s| (self.bar.at(*s).h, s.least(), s.grows())).collect();
        let mut h = share(total, &want);
        let mut dragged = None;
        // In a window too low for them all, the bar as a whole scrolls.
        egui::ScrollArea::vertical().id_salt("side-scroll").auto_shrink([false, false]).show(ui, |ui| {
            for s in Sec::ALL {
                self.section_heading(ui, s);
                let Some(k) = shown.iter().position(|x| *x == s) else { continue };
                let (r, _) = ui.allocate_exact_size(EVec2::new(ui.available_width(), h[k]), Sense::hover());
                self.section(ui, r, s);
                if k + 1 < shown.len() {
                    let (bar, resp) = ui.allocate_exact_size(EVec2::new(ui.available_width(), LINE), Sense::drag());
                    let resp = resp.on_hover_cursor(egui::CursorIcon::ResizeVertical).on_hover_text(t("Drag to resize"));
                    let hot = resp.hovered() || resp.dragged();
                    let c = if hot { ui.visuals().widgets.active.bg_stroke.color } else { ui.visuals().widgets.noninteractive.bg_stroke.color };
                    ui.painter().hline(bar.x_range(), bar.center().y, egui::Stroke::new(if hot { 2.0 } else { 1.0 }, c));
                    if resp.dragged() {
                        dragged = Some((k, resp.drag_delta().y));
                    }
                }
            }
        });
        if let Some((k, d)) = dragged {
            let least: Vec<f32> = shown.iter().map(|s| s.least()).collect();
            drag_line(&mut h, &least, k, d);
            for (s, h) in shown.iter().zip(h) {
                self.bar.at(*s).h = h;
            }
        }
    }

    /// Detach or Reattach, in a right-click menu.
    pub fn detach_item(&mut self, ui: &mut egui::Ui, s: Sec) {
        let out = self.bar.at(s).detached;
        if ui.button(if out { t("Reattach") } else { t("Detach") }).on_hover_text(if out { t("Back into the bar on the right") } else { t("In a window of its own, to put anywhere") }).clicked() {
            self.bar.at(s).detached = !out;
            self.bar.at(s).open = true;
            ui.close();
        }
    }

    /// A right click anywhere on `resp`, also on a button or row in it, offers to detach the section
    /// (rows with a menu of their own have it in there).
    fn section_menu(&mut self, resp: &egui::Response, s: Sec) {
        let own = std::mem::take(&mut self.bar.own_menu);
        let set = if resp.container_secondary_clicked() {
            Some(egui::SetOpenCommand::Bool(!own))
        } else if resp.container_clicked() {
            Some(egui::SetOpenCommand::Bool(false))
        } else {
            None
        };
        egui::Popup::menu(resp).open_memory(set).at_pointer_fixed().show(|ui| self.detach_item(ui, s));
    }

    /// How many things a section holds, for its heading.
    fn section_count(&self, s: Sec) -> usize {
        match s {
            Sec::Images => self.ed.refimgs.list.len(),
            Sec::Parts => self.instances.len(),
            Sec::Warnings => self.shown_warnings(),
            _ => 0,
        }
    }

    /// A section's heading in the bar: an arrow that folds it, its name, its tools, and a sign to detach it.
    fn section_heading(&mut self, ui: &mut egui::Ui, s: Sec) {
        let (r, resp) = ui.allocate_exact_size(EVec2::new(ui.available_width(), HEAD), Sense::click());
        let (open, out) = (self.bar.at(s).open, self.bar.at(s).detached);
        let (text, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
        if resp.hovered() {
            ui.painter().rect_filled(r.shrink2(EVec2::new(0.0, 2.0)), 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let sign = Rect::from_center_size(Pos2::new(r.right() - 11.0, r.center().y), EVec2::splat(20.0));
        let b = ui.interact(sign, ui.scope_id().with(("detach", s.key())), Sense::click()).on_hover_text(if out { t("Reattach: back into this bar") } else { t("Detach: open in a window of its own (or right-click)") });
        b.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{}: {}", if out { t("Reattach") } else { t("Detach") }, s.title())));
        crate::steplist::glyph(ui.painter(), sign.center(), if out { crate::steplist::Glyph::Attach } else { crate::steplist::Glyph::Detach }, if b.hovered() { text } else { weak });
        if out {
            line_of_text(ui, r.left_center() + EVec2::new(20.0, 0.0), &format!("{}  ·  {}", s.title(), t("in its own window")), 12.0, weak, r.width() - 46.0);
        } else {
            crate::steplist::glyph(ui.painter(), r.left_center() + EVec2::new(8.0, 0.0), if open { crate::steplist::Glyph::Open } else { crate::steplist::Glyph::Folded }, text);
            let room = Rect::from_min_max(r.min + EVec2::new(18.0, 0.0), Pos2::new(sign.left() - 2.0, r.bottom()));
            let mut head = ui.new_child(egui::UiBuilder::new().max_rect(room).id_salt(("heading", s.key())).layout(egui::Layout::left_to_right(egui::Align::Center)));
            head.set_clip_rect(room.intersect(ui.clip_rect()));
            self.section_tools(&mut head, s, true);
        }
        if b.clicked() || out && resp.clicked() {
            self.bar.at(s).detached = !out;
            self.bar.at(s).open = true;
        } else if resp.clicked() {
            self.bar.at(s).open = !open;
        }
        self.section_menu(&resp, s);
    }

    /// The name of a section with the buttons that stand beside it.
    fn section_tools(&mut self, ui: &mut egui::Ui, s: Sec, name: bool) {
        ui.spacing_mut().button_padding = EVec2::new(6.0, 1.0);
        ui.spacing_mut().interact_size.y = 19.0;
        ui.spacing_mut().item_spacing.x = 2.0;
        if s == Sec::Steps {
            // Two lists in one place: the steps, and the colours parts aren't made in.
            for (v, n, tip) in [(false, "STEP LIST", ""), (true, "COLOR VALIDATOR", "Parts in colours LEGO doesn't make them in, with colours they are made in")] {
                let r = ui.selectable_label(self.steplist.validator_tab == v, egui::RichText::new(t(n)).strong());
                let r = if tip.is_empty() { r } else { r.on_hover_text(t(tip)) };
                if r.clicked() {
                    self.steplist.validator_tab = v;
                    self.bar.at(s).open = true;
                }
            }
            return;
        }
        if name {
            let n = self.section_count(s);
            let title = if n == 0 { s.title().to_string() } else { format!("{} ({n})", s.title()) };
            ui.add_space(4.0);
            ui.add(egui::Label::new(egui::RichText::new(title).strong()).selectable(false).sense(Sense::hover()));
        }
        if s == Sec::Colours {
            ui.with_layout(if name { egui::Layout::right_to_left(egui::Align::Center) } else { *ui.layout() }, |ui| {
                use crate::tools::Tool;
                let now = self.tools.tool;
                let mut tools = [(Tool::Paint, "Paint", "Paint bucket: click parts to give them the current colour"), (Tool::Eyedrop, "Eyedropper", "Eyedropper: click a part to take its colour")];
                // Beside the heading they are laid out from the right.
                if name {
                    tools.reverse();
                }
                for (tool, n, tip) in tools {
                    if ui.selectable_label(now == tool, t(n)).on_hover_text(t(tip)).clicked() {
                        self.set_tool(if now == tool { Tool::Select } else { tool });
                    }
                }
            });
        }
    }

    /// What is under a section's heading, inside `r`.
    fn section(&mut self, ui: &mut egui::Ui, r: Rect, s: Sec) {
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(EVec2::new(2.0, 1.0))).id_salt(("section", s.key())).layout(egui::Layout::top_down(egui::Align::Min)));
        inner.set_clip_rect(r.intersect(ui.clip_rect()));
        inner.spacing_mut().item_spacing.y = 4.0;
        self.bar.own_menu = false;
        let ui2 = &mut inner;
        match s {
            Sec::Steps => self.step_list(ui2),
            Sec::Parts => self.parts_list(ui2),
            Sec::Warnings => self.warnings_list(ui2),
            _ => {
                egui::ScrollArea::vertical().id_salt(("scroll", s.key())).min_scrolled_height(0.0).auto_shrink([false, false]).show(ui2, |ui| match s {
                    Sec::Colours => self.colour_panel(ui, r.height()),
                    Sec::Selected => self.selected_panel(ui),
                    _ => self.reference_panel(ui),
                });
            }
        }
        let resp = ui.interact(r, ui.scope_id().with(("section-area", s.key())), Sense::hover());
        self.section_menu(&resp, s);
    }

    /// The sections that were taken out, each in its window. Closing the window puts it back.
    pub fn section_windows(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        // A picture of the window (`--screenshot`) and the self-test keep them inside it.
        if self.shot.is_some() || self.selftest.is_some() {
            ctx.set_embed_viewports(true);
        }
        for s in Sec::ALL {
            let k = s as usize;
            if !self.bar.at(s).detached {
                self.bar.windows[k] = None;
                continue;
            }
            // How it opens is settled once: changing it later would move the window under the person's hands.
            let fresh = self.bar.windows[k].as_ref().is_none_or(|w| w.1 + 2 < self.frames);
            if fresh {
                let x = self.bar.at(s).clone();
                let mut b = egui::ViewportBuilder::default().with_title(format!("{} - {APP_NAME}", s.title())).with_icon(std::sync::Arc::new(crate::icon_data())).with_inner_size(x.size).with_min_inner_size([220.0, 140.0]);
                let scale = ctx.pixels_per_point();
                if let Some(p) = x.at.filter(|p| on_a_screen(p.x * scale, p.y * scale)) {
                    b = b.with_position(p);
                }
                self.bar.windows[k] = Some((b, self.frames));
            }
            let w = self.bar.windows[k].as_mut().unwrap();
            w.1 = self.frames;
            let b = w.0.clone();
            let title = b.title.clone().unwrap_or_default();
            let id = egui::ViewportId::from_hash_of(("section", s.key()));
            ctx.clone().show_viewport_immediate(id, b, |ui, class| {
                let embedded = class == egui::ViewportClass::EmbeddedWindow;
                if embedded {
                    ui.set_min_size(self.bar.at(s).size);
                    ui.set_max_size(self.bar.at(s).size);
                } else {
                    if fresh {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::SetTheme(if self.dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light }));
                        keep_above(&title, frame);
                    }
                    let (close, inner, outer) = ui.input(|i| (i.viewport().close_requested(), i.viewport().inner_rect, i.viewport().outer_rect));
                    let small = ui.input(|i| i.viewport().minimized.unwrap_or(false));
                    let x = self.bar.at(s);
                    if close {
                        x.detached = false;
                    }
                    if let (Some(i), Some(o), false) = (inner, outer, small) {
                        (x.size, x.at) = (i.size(), Some(o.min));
                    }
                    self.keys(&ui.ctx().clone());
                }
                let look = crate::look::current(ui.ctx());
                egui::Frame::NONE.fill(look.panel).inner_margin(8).show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    if matches!(s, Sec::Colours | Sec::Steps) {
                        let row = ui.horizontal(|ui| self.section_tools(ui, s, false)).response;
                        self.section_menu(&row, s);
                    }
                    let r = ui.available_rect_before_wrap();
                    self.section(ui, r, s);
                    ui.advance_cursor_after_rect(r);
                });
            });
        }
    }

    /// Writes the arrangement to the settings once it has stood for a moment.
    pub fn remember_bar(&mut self, ctx: &egui::Context) {
        if self.shot.is_some() || self.selftest.is_some() {
            return;
        }
        let now = self.bar.write();
        if now == self.bar.saved {
            self.bar.since = None;
            return;
        }
        let (time, leaving) = ctx.input(|i| (i.time, i.viewport().close_requested()));
        let since = *self.bar.since.get_or_insert(time);
        if time - since < 0.8 && !leaving {
            ctx.request_repaint_after(std::time::Duration::from_millis(850));
            return;
        }
        let mut st = load_settings();
        st["side_bar"] = now.clone();
        save_settings(&st);
        (self.bar.saved, self.bar.since) = (now, None);
    }

    /// The selected part: what it is, its colour and place, and its lights.
    fn selected_panel(&mut self, ui: &mut egui::Ui) {
        let sel = self.selected_parts();
        let Some(p) = sel.first().and_then(|l| self.doc.part(*l)).cloned() else {
            self.leave_lamp("");
            ui.weak(t("Click a part in the model to see it here."));
            return;
        };
        let d = self.lib.description(&p.name);
        ui.strong(if sel.len() > 1 { format!("{} {}", sel.len(), t("parts selected")) } else { d });
        // Three decimals: float noise (-15.999998) reads as -16.
        let show = |v: f32| crate::ldraw::fmt_num(((v as f64 * 1000.0).round() / 1000.0) as f32);
        let at = p.m.w_axis;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = EVec2::new(14.0, 2.0);
            ui.spacing_mut().interact_size.y = 18.0;
            ui.label(format!("{}  ·  {}", p.name.trim_end_matches(".dat"), self.lib.colours.name(p.color)));
            ui.label(format!("{}  x {}  y {}  z {}", t("Position"), show(at.x), show(at.y), show(at.z)));
        });
        self.light_list(ui, &sel);
    }

    /// Every kind of part in the model with how many there are, in as many columns as fit.
    fn parts_list(&mut self, ui: &mut egui::Ui) {
        let mut bom: std::collections::BTreeMap<(String, u32), (usize, usize)> = Default::default();
        for i in &self.instances {
            let e = bom.entry((i.name.to_lowercase(), i.color)).or_insert((0, i.line));
            e.0 += 1;
        }
        self.hud.parts_rows = bom.len();
        let (text, weak) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
        let ctx = ui.ctx().clone();
        const ROW: f32 = 32.0;
        let mut pick = None;
        egui::ScrollArea::vertical().id_salt("bom").min_scrolled_height(0.0).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = EVec2::ZERO;
            let cols = ((ui.available_width() / 210.0) as usize).max(1);
            let w = ui.available_width() / cols as f32;
            let rows: Vec<_> = bom.into_iter().collect();
            for row in rows.chunks(cols) {
                let (r, _) = ui.allocate_exact_size(EVec2::new(ui.available_width(), ROW), Sense::hover());
                if !ui.is_rect_visible(r) {
                    continue;
                }
                for (k, ((name, colour), (n, _))) in row.iter().enumerate() {
                    let c = Rect::from_min_size(r.min + EVec2::new(w * k as f32, 0.0), EVec2::new(w - 6.0, ROW));
                    let resp = ui.interact(c, ui.scope_id().with(("bom", name, colour)), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(c, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
                    }
                    if let Some(p) = self.thumb(&ctx, name, *colour) {
                        ui.painter().image(p.id(), Rect::from_min_size(c.min + EVec2::splat(1.0), EVec2::splat(ROW - 2.0)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    }
                    let left = c.left() + ROW + 3.0;
                    let d = self.lib.description(name);
                    let used = line_of_text(ui, Pos2::new(left, c.top() + 10.0), &format!("{n}x"), 12.5, text, 60.0) + 5.0;
                    line_of_text(ui, Pos2::new(left + used, c.top() + 10.0), &d, 12.5, text, c.right() - left - used);
                    line_of_text(ui, Pos2::new(left, c.top() + 24.0), &format!("{} · {}", name.trim_end_matches(".dat"), self.lib.colours.name(*colour)), 11.0, weak, c.right() - left);
                    if resp.on_hover_text(format!("{d}\n{}", t("Click to select them in the model"))).clicked() {
                        pick = Some((name.clone(), *colour));
                    }
                }
            }
        });
        if let Some((name, colour)) = pick {
            self.selection = self.instances.iter().filter(|i| i.color == colour && i.name.eq_ignore_ascii_case(&name)).map(|i| i.line).collect();
            self.selection.dedup();
            self.mesh_dirty = true;
        }
    }

    /// Collision off: those warnings are left out of the list (and not drawn red).
    fn shown_warnings(&self) -> usize {
        self.warnings.iter().filter(|w| self.tools.collisions_on || w.kind != "Collision").count()
    }

    fn warnings_list(&mut self, ui: &mut egui::Ui) {
        self.hud.warnings_panel = true;
        let n = self.shown_warnings();
        let mut pick = None;
        egui::ScrollArea::vertical().id_salt("warn").min_scrolled_height(0.0).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.spacing_mut().interact_size.y = 18.0;
            ui.spacing_mut().button_padding.y = 0.0;
            if n == 0 {
                ui.label(if self.tools.collisions_on { "OK: every part is connected; nothing overlaps." } else { "OK: every part is connected (collision checks are off)." });
            }
            if n > 300 {
                ui.label(format!("Showing the first 300 of {n} warnings"));
            }
            for w in self.warnings.iter().filter(|w| self.tools.collisions_on || w.kind != "Collision").take(300) {
                let col = if w.kind == "Collision" { Color32::from_rgb(200, 60, 30) } else { Color32::from_rgb(190, 130, 0) };
                if ui.add(egui::Button::new(egui::RichText::new(format!("! {}: {}", w.kind, w.text)).color(col)).frame(false)).on_hover_text(format!("{}\n{}", w.text, t("Click to select"))).clicked() {
                    pick = Some(w.lines.clone());
                }
            }
        });
        if let Some(l) = pick {
            self.selection = l;
            self.mesh_dirty = true;
        }
    }
}

/// Whether a point (in pixels) is on one of the screens: a window's old place may be on one that is gone.
#[cfg(windows)]
fn on_a_screen(x: f32, y: f32) -> bool {
    #[repr(C)]
    struct Point(i32, i32);
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MonitorFromPoint(p: Point, flags: u32) -> isize;
    }
    // The middle of its title bar's left part has to be reachable. SAFETY: plain values in and out.
    unsafe { MonitorFromPoint(Point(x as i32 + 60, y as i32 + 15), 0) != 0 }
}

#[cfg(not(windows))]
fn on_a_screen(_: f32, _: f32) -> bool {
    true
}

/// Makes the window called `title` belong to the main window: it stays in front of it, and goes away
/// and comes back with it.
#[cfg(windows)]
fn keep_above(title: &str, frame: &eframe::Frame) {
    use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumThreadWindows(thread: u32, each: unsafe extern "system" fn(isize, isize) -> i32, arg: isize) -> i32;
        fn GetWindowTextW(h: isize, text: *mut u16, n: i32) -> i32;
        fn SetWindowLongPtrW(h: isize, which: i32, v: isize) -> isize;
    }
    struct Find {
        title: Vec<u16>,
        found: isize,
    }
    unsafe extern "system" fn each(h: isize, arg: isize) -> i32 {
        // SAFETY: `arg` is the `Find` below, alive and not otherwise used while the windows are listed.
        let f = unsafe { &mut *(arg as *mut Find) };
        let mut text = [0u16; 200];
        // SAFETY: the buffer is as long as it says.
        let n = unsafe { GetWindowTextW(h, text.as_mut_ptr(), text.len() as i32) }.max(0) as usize;
        if text[..n] == f.title[..] {
            f.found = h;
            return 0;
        }
        1
    }
    let Ok(RawWindowHandle::Win32(main)) = frame.window_handle().map(|h| h.as_raw()) else { return };
    let mut f = Find { title: title.encode_utf16().collect(), found: 0 };
    // SAFETY: only this thread's windows are listed, and `f` outlives the call.
    unsafe {
        EnumThreadWindows(GetCurrentThreadId(), each, &mut f as *mut Find as isize);
        if f.found != 0 {
            const OWNER: i32 = -8;
            SetWindowLongPtrW(f.found, OWNER, main.hwnd.get() as isize);
        }
    }
}

#[cfg(not(windows))]
fn keep_above(_: &str, _: &eframe::Frame) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_share_the_height() {
        // The growing one takes the rest.
        assert_eq!(share(500.0, &[(100.0, 50.0, false), (300.0, 90.0, true), (60.0, 40.0, false)]), [100.0, 340.0, 60.0]);
        // Two growing ones share it as they were.
        assert_eq!(share(700.0, &[(100.0, 50.0, false), (200.0, 90.0, true), (100.0, 60.0, true)]), [100.0, 400.0, 200.0]);
        // Too little for that: all of them give way, none below its least.
        let s = share(200.0, &[(100.0, 50.0, false), (300.0, 90.0, true), (60.0, 40.0, false)]);
        assert!((s.iter().sum::<f32>() - 200.0).abs() < 0.01 && s[0] >= 50.0 && s[1] >= 90.0 && s[2] >= 40.0, "{s:?}");
        // Nothing growing is open: the others fill the bar.
        assert_eq!(share(300.0, &[(100.0, 50.0, false), (50.0, 40.0, false)]), [200.0, 100.0]);
        // No room at all: the least of each, and the bar scrolls.
        assert_eq!(share(10.0, &[(100.0, 50.0, false), (300.0, 90.0, true)]), [50.0, 90.0]);
        assert!(share(100.0, &[]).is_empty());
    }

    #[test]
    fn a_dragged_line_takes_from_the_nearest_first() {
        let least = [50.0, 90.0, 40.0];
        let mut h = [100.0, 200.0, 60.0];
        drag_line(&mut h, &least, 0, 30.0);
        assert_eq!(h, [130.0, 170.0, 60.0]);
        // Past the least of the next one, the one after it gives way too; then it stops.
        drag_line(&mut h, &least, 0, 500.0);
        assert_eq!(h, [230.0, 90.0, 40.0]);
        drag_line(&mut h, &least, 1, -100.0);
        assert_eq!(h, [130.0, 90.0, 140.0]);
        // The height as a whole never changes.
        assert_eq!(h.iter().sum::<f32>(), 360.0);
    }

    #[test]
    fn the_arrangement_is_written_and_read_back() {
        let mut a = SideBar::default();
        a.width = 420.0;
        a.at(Sec::Parts).open = false;
        *a.at(Sec::Steps) = Section { open: true, detached: true, h: 333.0, at: Some(Pos2::new(-900.0, 40.0)), size: EVec2::new(500.0, 700.0) };
        let mut b = SideBar::default();
        b.read(&a.write());
        assert_eq!((b.width, &b.list), (420.0, &a.list));
        // Settings of another version, or changed by hand, do no harm.
        let mut c = SideBar::default();
        c.read(&json!({ "width": "wide", "steps": { "height": -5, "w": 1, "h": 1e30 }, "parts": 7 }));
        assert_eq!((c.width, c.at(Sec::Steps).h, c.at(Sec::Steps).size), (310.0, 110.0, EVec2::new(200.0, 8000.0)));
        assert!(c.at(Sec::Parts).open);
    }
}
