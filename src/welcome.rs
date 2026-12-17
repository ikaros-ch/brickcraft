//! The welcome screen (Help > Welcome to BrickCraft, and at start): create a new model, open a
//! file, open the example, or pick a recent file by its picture and part count.

use crate::iofile::IoFile;
use crate::{load_settings, save_settings, App};
use eframe::egui::{self, Color32, Sense, Vec2 as EVec2};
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

impl App {
    pub fn welcome_window(&mut self, ctx: &egui::Context) {
        if !self.welcome.open {
            return;
        }
        let recent = crate::commands::recent_files();
        for p in recent.iter().take(8) {
            if !self.welcome.cards.contains_key(p) {
                let (img, parts) = card_data(p);
                let tex = img.map(|i| ctx.load_texture(p.display().to_string(), egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw()), egui::TextureOptions::LINEAR));
                self.welcome.cards.insert(p.clone(), (tex, parts));
            }
        }
        let mut open = true;
        let mut pick: Option<PathBuf> = None;
        let mut action: Option<&str> = None;
        egui::Window::new(crate::i18n::t("Welcome to BrickCraft"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(EVec2::new(760.0, 440.0))
            .anchor(egui::Align2::CENTER_CENTER, EVec2::ZERO)
            .show(ctx, |ui| crate::fixed_area(ui, |ui| {
                // The lists take the window's height less the checkbox row, so the window keeps
                // the size it is given (or dragged to).
                let top = (ui.available_height() - 34.0).max(120.0);
                ui.allocate_ui(EVec2::new(ui.available_width(), top), |ui| ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(200.0);
                        ui.heading(crate::i18n::t("Start"));
                        ui.add_space(6.0);
                        for (label, what) in [("Create new model", "new"), ("Open a file…", "open"), ("Open the example house", "example"), ("Brick Creator", "creator")] {
                            if ui.add_sized([190.0, 34.0], egui::Button::new(egui::RichText::new(crate::i18n::t(label)).size(15.0))).clicked() {
                                action = Some(what);
                            }
                        }
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.heading(crate::i18n::t("Recent files"));
                        if recent.is_empty() {
                            ui.label(crate::i18n::t("Models you open or save appear here."));
                        }
                        egui::ScrollArea::vertical().max_height(ui.available_height()).show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = EVec2::splat(10.0);
                                for p in recent.iter().take(8) {
                                    let (tex, parts) = self.welcome.cards.get(p).cloned().unwrap_or_default();
                                    let (rect, resp) = ui.allocate_exact_size(EVec2::new(160.0, 160.0), Sense::click());
                                    let bg = if resp.hovered() { ui.visuals().widgets.hovered.weak_bg_fill } else { ui.visuals().widgets.inactive.weak_bg_fill };
                                    ui.painter().rect_filled(rect, 6.0, bg);
                                    let pic = egui::Rect::from_min_size(rect.min + EVec2::new(8.0, 8.0), EVec2::new(144.0, 104.0));
                                    match &tex {
                                        Some(t) => {
                                            let s = t.size_vec2();
                                            let k = (pic.width() / s.x).min(pic.height() / s.y);
                                            ui.painter().image(t.id(), egui::Rect::from_center_size(pic.center(), s * k), egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)), Color32::WHITE);
                                        }
                                        None => {
                                            ui.painter().rect_filled(pic, 4.0, ui.visuals().extreme_bg_color);
                                        }
                                    }
                                    let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                                    let text = ui.visuals().text_color();
                                    ui.painter().text(rect.min + EVec2::new(8.0, 118.0), egui::Align2::LEFT_TOP, name.chars().take(22).collect::<String>(), egui::FontId::proportional(13.0), text);
                                    ui.painter().text(rect.min + EVec2::new(8.0, 138.0), egui::Align2::LEFT_TOP, parts, egui::FontId::proportional(11.0), text.gamma_multiply(0.7));
                                    if resp.on_hover_text(p.display().to_string()).clicked() {
                                        pick = Some(p.clone());
                                    }
                                }
                            });
                        });
                    });
                }));
                ui.separator();
                let mut show = on_start();
                if ui.checkbox(&mut show, crate::i18n::t("Display welcome screen on start")).changed() && self.shot.is_none() && self.selftest.is_none() {
                    let mut s = load_settings();
                    s["welcome_on_start"] = serde_json::json!(show);
                    save_settings(&s);
                }
            }));
        if let Some(p) = pick {
            self.open(&p);
            open = false;
        }
        match action {
            Some("new") => {
                self.ed.exec("HandleNew");
                open = false;
            }
            Some("open") => {
                self.run_command(ctx, "HandleOpen");
                open = false;
            }
            Some("example") => {
                self.ed.load_demo();
                open = false;
            }
            Some("creator") => {
                self.mode = crate::Mode::Creator;
                open = false;
            }
            _ => {}
        }
        self.welcome.open = open;
    }
}
