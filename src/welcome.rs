//! The Start page (at start, and Help > Welcome to BrickCraft): a full page under the app bar
//! with a blue side column of file commands, cards to start a model, and the recent files with
//! their pictures and part counts. Esc or "Back" returns to the model.

use crate::iofile::IoFile;
use crate::look::Tokens;
use crate::tools::{paint_icon, Icon};
use crate::{load_settings, save_settings, App};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Welcome {
    pub open: bool,
    /// Recent file → its thumbnail (None when it has none) and "N parts".
    cards: HashMap<PathBuf, (Option<egui::TextureHandle>, String)>,
}

impl Welcome {
    pub fn start(open: bool) -> Welcome {
        Welcome { open, ..Default::default() }
    }
}

/// Whether the welcome screen opens at start (on unless the person turned it off).
pub fn on_start() -> bool {
    load_settings().get("welcome_on_start").and_then(|v| v.as_bool()).unwrap_or(true)
}

/// A recent file's picture (Studio keeps thumbnail.png in the .io) and its part count.
fn card_data(p: &Path) -> (Option<image::RgbaImage>, String) {
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("io")) {
        if let Ok(io) = IoFile::read(p) {
            let thumb = io.get("thumbnail.png").and_then(|b| image::load_from_memory(b).ok()).map(|i| i.into_rgba8());
            let parts = io
                .get(".info")
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(b).ok())
                .and_then(|v| v.get("total_parts").and_then(|n| n.as_u64()))
                .map(|n| format!("{n} parts"))
                .unwrap_or_default();
            return (thumb, parts);
        }
        return (None, String::new());
    }
    let parts = std::fs::read(p).map(|b| String::from_utf8_lossy(&b).lines().filter(|l| l.trim_start().starts_with("1 ")).count()).unwrap_or(0);
    (None, format!("{parts} part lines"))
}

/// The side column's blue: halfway between the app bar and the accent.
fn side_colour(t: &Tokens) -> Color32 {
    let m = |a: u8, b: u8| ((a as u16 + b as u16) / 2) as u8;
    Color32::from_rgb(m(t.app_bar.r(), t.accent.r()), m(t.app_bar.g(), t.accent.g()), m(t.app_bar.b(), t.accent.b()))
}

/// One row of the side column. Returns true when clicked.
fn side_item(ui: &mut egui::Ui, label: &str, key: &str, selected: bool, enabled: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), if enabled { Sense::click() } else { Sense::hover() });
    let ink = if enabled { Color32::WHITE } else { Color32::from_white_alpha(90) };
    if selected {
        ui.painter().rect_filled(rect, 6.0, Color32::from_white_alpha(38));
    } else if resp.hovered() && enabled {
        ui.painter().rect_filled(rect, 6.0, Color32::from_white_alpha(20));
    }
    let font = if selected { FontId::proportional(14.0) } else { FontId::proportional(13.5) };
    ui.painter().text(Pos2::new(rect.left() + 12.0, rect.center().y), Align2::LEFT_CENTER, label, font, ink);
    if !key.is_empty() {
        ui.painter().text(Pos2::new(rect.right() - 12.0, rect.center().y), Align2::RIGHT_CENTER, key, FontId::monospace(11.0), ink.gamma_multiply(0.8));
    }
    resp.clicked() && enabled
}

fn side_rule(ui: &mut egui::Ui) {
    ui.add_space(6.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range().shrink(12.0), r.center().y, Stroke::new(1.0, Color32::from_white_alpha(45)));
    ui.add_space(6.0);
}

/// A card's frame: soft fill, a border that lights up on hover.
fn card(ui: &mut egui::Ui, t: &Tokens, size: Vec2, tip: &str) -> (Rect, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hot = resp.hovered();
    ui.painter().rect(rect, 8.0, if hot { t.hover } else { t.panel }, Stroke::new(if hot { 1.5 } else { 1.0 }, if hot { t.accent } else { t.border }), egui::StrokeKind::Inside);
    let resp = if tip.is_empty() { resp } else { resp.on_hover_text(tip) };
    (rect, resp)
}

/// A folder, for the Open card (no folder among the toolbar icons).
fn paint_folder(p: &egui::Painter, r: Rect, ink: Color32) {
    let c = r.center();
    let s = r.width() / 28.0;
    let pt = |x: f32, y: f32| c + Vec2::new(x, y) * s;
    let back = vec![pt(-10.0, -7.0), pt(-3.0, -7.0), pt(-1.0, -5.0), pt(10.0, -5.0), pt(10.0, 8.0), pt(-10.0, 8.0)];
    p.add(egui::Shape::closed_line(back, Stroke::new(1.6, ink)));
    p.add(egui::Shape::convex_polygon(vec![pt(-8.0, -1.0), pt(12.0, -1.0), pt(10.0, 8.0), pt(-10.0, 8.0)], ink.gamma_multiply(0.45), Stroke::new(1.6, ink)));
}

impl App {
    pub fn welcome_window(&mut self, ctx: &egui::Context) {
        if !self.welcome.open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.welcome.open = false;
            return;
        }
        let recent = crate::commands::recent_files();
        for p in recent.iter().take(12) {
            if !self.welcome.cards.contains_key(p) {
                let (img, parts) = card_data(p);
                let tex = img.map(|i| ctx.load_texture(p.display().to_string(), egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw()), egui::TextureOptions::LINEAR));
                self.welcome.cards.insert(p.clone(), (tex, parts));
            }
        }
        let t = crate::look::current(ctx);
        let tr = crate::i18n::t;
        let page = Rect::from_min_max(ctx.content_rect().min + Vec2::new(0.0, crate::ribbon::APP_BAR_H), ctx.content_rect().max);
        let name = self.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| self.title.clone());
        let mut pick: Option<PathBuf> = None;
        let mut action: Option<&str> = None;
        let mut close = false;

        egui::Area::new(egui::Id::NULL.with("start-page")).order(egui::Order::Middle).fixed_pos(page.min).show(ctx, |ui| {
            ui.set_min_size(page.size());
            ui.set_max_size(page.size());
            // Dark themes: the app bar's colour; light: a soft grey the white cards stand out on.
            let dark = ctx.global_style().visuals.dark_mode;
            ui.painter().rect_filled(page, 0.0, if dark { t.app_bar } else { t.panel_header });
            let side = Rect::from_min_size(page.min, Vec2::new(250.0, page.height()));
            ui.painter().rect_filled(side, 0.0, side_colour(&t));
            // Swallow clicks on the page's empty parts, so nothing behind it reacts.
            ui.interact(page, egui::Id::NULL.with("start-page-bg"), Sense::click_and_drag());

            // The side column.
            ui.scope_builder(egui::UiBuilder::new().max_rect(side.shrink2(Vec2::new(12.0, 18.0))), |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let back = format!("‹  {} {name}", tr("Back to"));
                if side_item(ui, &back, "Esc", false, true) {
                    close = true;
                }
                ui.add_space(8.0);
                side_item(ui, tr("Start"), "", true, true);
                for (label, key, what) in [("New", "Ctrl+N", "new"), ("Open…", "Ctrl+O", "open")] {
                    if side_item(ui, tr(label), key, false, true) {
                        action = Some(what);
                    }
                }
                side_rule(ui);
                for (label, key, what, cmd) in [("Save", "Ctrl+S", "save", "HandleSaveModel"), ("Save As…", "", "save-as", "HandleSaveAsModel"), ("Render Image…", "", "render", "HandleRenderImage_Eyesight")] {
                    if side_item(ui, tr(label), key, false, self.cmd_enabled(cmd)) {
                        action = Some(what);
                    }
                }
                side_rule(ui);
                for (label, what) in [("Settings", "settings"), ("About BrickCraft", "about")] {
                    if side_item(ui, tr(label), "", false, true) {
                        action = Some(what);
                    }
                }
            });

            // The page itself.
            let body = Rect::from_min_max(Pos2::new(side.right(), page.top()), page.max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    egui::Frame::NONE.inner_margin(egui::Margin { left: 40, right: 40, top: 30, bottom: 30 }).show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(12.0, 12.0);
                        ui.label(egui::RichText::new(tr("Start")).size(28.0).strong().color(t.text));
                        ui.label(egui::RichText::new(tr("Create a model, open a recent file, or try an example.")).size(13.5).color(t.text));
                        ui.add_space(14.0);
                        ui.label(egui::RichText::new(tr("New")).size(16.0).strong().color(t.text));
                        ui.horizontal_wrapped(|ui| {
                            let cards: [(&str, &str, &str, Icon); 5] = [
                                ("New model", "An empty build", "new", Icon::Cube),
                                ("Open…", "An .io, .ldr or .mpd model (Ctrl+O)", "open", Icon::Save),
                                ("Medieval House", "A 420-part model to explore", "example", Icon::Home),
                                ("Example Car", "A small car to drive in Play", "car", Icon::Drive),
                                ("Brick Creator", "Design your own part", "creator", Icon::Measure),
                            ];
                            for (title, sub, what, icon) in cards {
                                let (r, resp) = card(ui, &t, Vec2::new(240.0, 82.0), "");
                                let ic = Rect::from_center_size(Pos2::new(r.left() + 36.0, r.center().y), Vec2::splat(34.0));
                                if what == "open" {
                                    paint_folder(ui.painter(), ic, t.text);
                                } else {
                                    paint_icon(ui.painter(), ic, icon, t.accent);
                                }
                                if what == "new" {
                                    let b = ic.right_bottom() - Vec2::new(5.0, 5.0);
                                    ui.painter().circle_filled(b, 7.0, t.accent);
                                    ui.painter().text(b, Align2::CENTER_CENTER, "+", FontId::proportional(13.0), t.on_accent);
                                }
                                let x = r.left() + 68.0;
                                let title_g = ui.painter().layout_no_wrap(tr(title).to_string(), FontId::proportional(14.0), t.text);
                                let sub_g = ui.painter().layout(tr(sub).to_string(), FontId::proportional(12.0), t.text_dim, r.right() - x - 12.0);
                                let h = title_g.size().y + 3.0 + sub_g.size().y;
                                let y = r.center().y - h / 2.0;
                                ui.painter().galley(Pos2::new(x, y), title_g, t.text);
                                ui.painter().galley(Pos2::new(x, y + 17.0 + 3.0), sub_g, t.text_dim);
                                if resp.clicked() {
                                    action = Some(what);
                                }
                            }
                        });
                        ui.add_space(14.0);
                        ui.label(egui::RichText::new(tr("Recent")).size(16.0).strong().color(t.text));
                        if recent.is_empty() {
                            ui.label(egui::RichText::new(tr("Models you open or save appear here.")).color(t.text));
                        }
                        ui.horizontal_wrapped(|ui| {
                            for p in recent.iter().take(12) {
                                let (tex, parts) = self.welcome.cards.get(p).cloned().unwrap_or_default();
                                let (r, resp) = card(ui, &t, Vec2::new(200.0, 172.0), &p.display().to_string());
                                let pic = Rect::from_min_size(r.min + Vec2::new(8.0, 8.0), Vec2::new(184.0, 104.0));
                                ui.painter().rect_filled(pic, 5.0, t.viewport);
                                if let Some(tx) = &tex {
                                    let s = tx.size_vec2();
                                    let k = (pic.width() / s.x).min(pic.height() / s.y);
                                    ui.painter().image(tx.id(), Rect::from_center_size(pic.center(), s * k), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                                } else {
                                    paint_icon(ui.painter(), Rect::from_center_size(pic.center(), Vec2::splat(40.0)), Icon::Cube, t.text_dim);
                                }
                                let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                                let clip = ui.painter().with_clip_rect(r.shrink(8.0));
                                clip.text(Pos2::new(r.left() + 10.0, r.top() + 122.0), Align2::LEFT_TOP, stem, FontId::proportional(13.5), t.text);
                                clip.text(Pos2::new(r.left() + 10.0, r.top() + 143.0), Align2::LEFT_TOP, parts, FontId::proportional(12.0), t.text_dim);
                                if resp.clicked() {
                                    pick = Some(p.clone());
                                }
                            }
                        });
                        ui.add_space(18.0);
                        let mut show = on_start();
                        if ui.checkbox(&mut show, tr("Display welcome screen on start")).changed() && self.shot.is_none() && self.selftest.is_none() {
                            let mut s = load_settings();
                            s["welcome_on_start"] = serde_json::json!(show);
                            save_settings(&s);
                        }
                    });
                });
            });
        });

        if let Some(p) = pick {
            self.go_to(ctx, crate::Next::Open(p));
            close = true;
        }
        match action {
            Some("creator") => {
                self.mode = crate::Mode::Creator;
                close = true;
            }
            Some(what) => {
                let cmd = match what {
                    "new" => "HandleNew",
                    "open" => "HandleOpen",
                    "example" => "bc:OpenExample",
                    "car" => "bc:ExampleCar",
                    "save" => "HandleSaveModel",
                    "save-as" => "HandleSaveAsModel",
                    "render" => "HandleRenderImage_Eyesight",
                    "settings" => "HandlePreferences",
                    _ => "HandleAboutStudio",
                };
                self.run_command(ctx, cmd);
                close = true;
            }
            None => {}
        }
        if close {
            self.welcome.open = false;
        }
    }
}
