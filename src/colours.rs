//! The colour chooser: every colour under the basic colour it looks like (red, orange, yellow, ...)
//! or, for the special ones, under what they are made of (transparent, metallic, rubber, ...).

use crate::{rgba, App};
use eframe::egui::{self, Color32, Sense, Vec2 as EVec2};
use std::collections::HashSet;

/// Where a colour is listed, in the order of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Family {
    Red,
    Orange,
    Yellow,
    Green,
    Turquoise,
    Blue,
    Purple,
    Pink,
    Brown,
    Neutral,
    Transparent,
    Metallic,
    Rubber,
    Glitter,
}

impl Family {
    /// Its heading, in English.
    pub fn name(self) -> &'static str {
        match self {
            Family::Red => "Red",
            Family::Orange => "Orange",
            Family::Yellow => "Yellow",
            Family::Green => "Green",
            Family::Turquoise => "Turquoise",
            Family::Blue => "Blue",
            Family::Purple => "Purple",
            Family::Pink => "Pink",
            Family::Brown => "Brown and tan",
            Family::Neutral => "White, grey, black",
            Family::Transparent => "Transparent",
            Family::Metallic => "Metallic and pearl",
            Family::Rubber => "Rubber",
            Family::Glitter => "Glitter, glow, speckle",
        }
    }

    /// The special kinds come after the basic colours.
    pub fn special(self) -> bool {
        self >= Family::Transparent
    }
}

/// Where the colour called `name` belongs. Its name says what it is made of and, by its last word,
/// which basic colour it is ("Reddish Brown" is a brown); what the name doesn't say, its looks do.
pub fn family(name: &str, rgba: [u8; 4]) -> Family {
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["rubber"]) {
        return Family::Rubber;
    }
    if has(&["glitter", "opal", "speckle", "glow", "milky", "satin", "fluorescent"]) {
        return Family::Glitter;
    }
    if has(&["chrome", "metal", "pearl", "gold", "silver", "copper", "titanium", "conductive", "electric contact"]) {
        return Family::Metallic;
    }
    if rgba[3] < 255 || n.starts_with("trans") {
        return Family::Transparent;
    }
    let c = egui::ecolor::Hsva::from(Color32::from_rgb(rgba[0], rgba[1], rgba[2]));
    let hue = c.h * 360.0;
    match n.rsplit([' ', '-', '_']).next().unwrap_or("") {
        "red" | "rust" => Family::Red,
        "orange" => Family::Orange,
        "yellow" | "lemon" => Family::Yellow,
        "green" | "lime" => Family::Green,
        "turquoise" | "aqua" | "teal" => Family::Turquoise,
        "blue" | "azure" => Family::Blue,
        // Half of LDraw's violets and lilacs are plain blues to look at.
        "violet" | "lilac" if hue < 238.0 => Family::Blue,
        "purple" | "violet" | "lilac" | "lavender" | "magenta" => Family::Purple,
        "pink" | "salmon" | "coral" => Family::Pink,
        "brown" | "tan" | "nougat" => Family::Brown,
        "white" | "grey" | "gray" | "black" => Family::Neutral,
        _ if c.s < 0.12 || c.v < 0.12 => Family::Neutral,
        _ => match hue {
            h if h < 14.0 || h >= 346.0 => Family::Red,
            h if h < 44.0 && c.v < 0.65 => Family::Brown,
            h if h < 40.0 => Family::Orange,
            h if h < 66.0 => Family::Yellow,
            h if h < 160.0 => Family::Green,
            h if h < 188.0 => Family::Turquoise,
            h if h < 238.0 => Family::Blue,
            h if h < 300.0 => Family::Purple,
            _ => Family::Pink,
        },
    }
}

/// How light a colour looks, 0 to 1.
fn light(c: [u8; 4]) -> f32 {
    (0.30 * c[0] as f32 + 0.59 * c[1] as f32 + 0.11 * c[2] as f32) / 255.0
}

/// The colours under their headings: basic ones light to dark, special ones round the colour circle.
pub fn grouped(colours: &[(u32, String, [u8; 4])]) -> Vec<(Family, Vec<u32>)> {
    let mut out: Vec<(Family, Vec<&(u32, String, [u8; 4])>)> = Vec::new();
    for c in colours {
        let f = family(&c.1, c.2);
        match out.iter_mut().find(|g| g.0 == f) {
            Some(g) => g.1.push(c),
            None => out.push((f, vec![c])),
        }
    }
    out.sort_by_key(|g| g.0);
    out.into_iter()
        .map(|(f, mut list)| {
            // Special colours: greys first, then by hue in twelve steps; each light to dark.
            let turn = |c: [u8; 4]| {
                let h = egui::ecolor::Hsva::from(Color32::from_rgb(c[0], c[1], c[2]));
                if !f.special() || h.s < 0.12 { 0 } else { 1 + ((h.h * 12.0 + 0.5) as u32) % 12 }
            };
            list.sort_by(|a, b| turn(a.2).cmp(&turn(b.2)).then(light(b.2).total_cmp(&light(a.2))).then(a.0.cmp(&b.0)));
            (f, list.into_iter().map(|c| c.0).collect())
        })
        .collect()
}

/// Spreads blocks of these heights, in order, over `cols` columns of about one height: which column each is in.
pub fn columns(heights: &[f32], cols: usize) -> Vec<usize> {
    // The lowest height at which they all fit, found by trying each possible one.
    let fit = |top: f32| {
        let (mut col, mut y, mut out) = (0, 0.0, Vec::with_capacity(heights.len()));
        for h in heights {
            if y > 0.0 && y + h > top {
                col += 1;
                y = 0.0;
            }
            y += h;
            out.push(col);
        }
        (col < cols.max(1)).then_some(out)
    };
    let mut tops: Vec<f32> = (0..heights.len()).flat_map(|a| (a..heights.len()).map(move |b| (a, b))).map(|(a, b)| heights[a..=b].iter().sum()).collect();
    tops.sort_by(f32::total_cmp);
    let most = heights.iter().copied().fold(0.0, f32::max);
    tops.into_iter().filter(|t| *t >= most).find_map(|t| fit(t + 0.01)).unwrap_or_else(|| vec![0; heights.len()])
}

/// A colour's square in the chooser, the space between two, and a heading's height.
const TILE: f32 = 21.0;
const GAP: f32 = 3.0;
const HEAD: f32 = 17.0;

impl App {
    /// The colours the selected parts (or the part being placed) are made in, when that is known.
    fn made_now(&mut self) -> Option<HashSet<u32>> {
        let parts: Vec<String> = match &self.placing {
            Some(p) => vec![p.clone()],
            None => {
                let mut v: Vec<String> = self.selected_parts().iter().filter_map(|l| self.doc.part(*l).map(|p| p.name.clone())).collect();
                v.sort();
                v.dedup();
                v
            }
        };
        self.made_in(&parts)
    }

    /// Every colour by its basic colour or kind, in as many columns as fit; a search lists the
    /// matching ones by name. Returns the colour that was clicked.
    pub fn colour_chooser(&mut self, ui: &mut egui::Ui) -> Option<u32> {
        let made = self.made_now();
        let mut chosen = None;
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.add(egui::TextEdit::singleline(&mut self.steplist.colour_search).hint_text(crate::i18n::t("Search colours")).desired_width(ui.available_width()));
        if made.is_some() {
            ui.checkbox(&mut self.steplist.only_made, crate::i18n::t("Only colours this part is made in"));
        }
        let q = self.steplist.colour_search.trim().to_lowercase();
        let all: Vec<(u32, String, [u8; 4])> = self.lib.colours.palette().into_iter().map(|c| (c, self.lib.colours.name(c), self.lib.colours.get(c).rgba)).filter(|c| !self.steplist.only_made || made.as_ref().is_none_or(|m| m.contains(&c.0))).collect();
        if !q.is_empty() {
            // By name first ("blue" finds Dark Blue), then the rest of a heading that matches ("metallic").
            let hit = |c: &(u32, String, [u8; 4])| if c.1.to_lowercase().contains(&q) || c.0.to_string() == q { Some(0) } else { family(&c.1, c.2).name().to_lowercase().contains(&q).then_some(1) };
            let mut found: Vec<(i32, &(u32, String, [u8; 4]))> = all.iter().filter_map(|c| Some((hit(c)?, c))).collect();
            found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.1.len().cmp(&b.1.1.len())).then(a.1.1.cmp(&b.1.1)));
            if found.is_empty() {
                ui.label(crate::i18n::t("No colours match."));
            }
            let cols = ((ui.available_width() / 190.0) as usize).max(1);
            let w = ui.available_width() / cols as f32 - 6.0;
            for row in found.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (_, c) in row {
                        let (r, resp) = ui.allocate_exact_size(EVec2::new(w, TILE), Sense::click());
                        if resp.hovered() || c.0 == self.cur_color {
                            ui.painter().rect_filled(r, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
                        }
                        ui.painter().rect_filled(egui::Rect::from_min_size(r.min + EVec2::splat(3.0), EVec2::splat(TILE - 6.0)), 3.0, rgba(self.lib.colours.get(c.0)));
                        crate::sidebar::line_of_text(ui, r.left_center() + EVec2::new(TILE + 2.0, 0.0), &c.1, 12.5, ui.visuals().text_color(), w - TILE - 4.0);
                        if resp.on_hover_text(format!("{} ({})", c.1, c.0)).clicked() {
                            chosen = Some(c.0);
                        }
                    }
                });
            }
            return self.picked_colour(chosen);
        }
        let groups = grouped(&all);
        let width = ui.available_width();
        let cols = ((width + 14.0) / 254.0).floor().max(1.0);
        let w = ((width + 14.0) / cols - 14.0).floor();
        let across = (((w + GAP) / (TILE + GAP)) as usize).max(1);
        let heights: Vec<f32> = groups.iter().map(|g| HEAD + g.1.len().div_ceil(across) as f32 * (TILE + GAP) + 4.0).collect();
        let at = columns(&heights, cols as usize);
        let top = ui.cursor().min;
        let mut y = vec![0.0f32; cols as usize];
        for ((g, h), col) in groups.iter().zip(&heights).zip(at) {
            let r = egui::Rect::from_min_size(top + EVec2::new(col as f32 * (w + 14.0), y[col]), EVec2::new(w, *h));
            y[col] += h;
            crate::sidebar::line_of_text(ui, r.left_top() + EVec2::new(0.0, HEAD / 2.0), crate::i18n::t(g.0.name()), 11.5, ui.visuals().weak_text_color(), w);
            for (k, c) in g.1.iter().enumerate() {
                let tile = egui::Rect::from_min_size(r.min + EVec2::new((k % across) as f32 * (TILE + GAP), HEAD + (k / across) as f32 * (TILE + GAP)), EVec2::splat(TILE));
                let resp = ui.interact(tile, ui.scope_id().with(("colour", *c)), Sense::click());
                self.paint_swatch(ui, tile, *c, &resp);
                let not = made.as_ref().is_some_and(|m| !m.contains(c));
                let text = format!("{} ({c})", self.lib.colours.name(*c));
                if resp.on_hover_text(if not { format!("{text}\n{}", crate::i18n::t("LEGO doesn't make this part in this colour")) } else { text }).clicked() {
                    chosen = Some(*c);
                }
            }
        }
        ui.allocate_space(EVec2::new(width, y.into_iter().fold(0.0, f32::max)));
        self.picked_colour(chosen)
    }

    /// The next search starts empty, not "lime" + "orange".
    fn picked_colour(&mut self, c: Option<u32>) -> Option<u32> {
        if c.is_some() {
            self.steplist.colour_search.clear();
        }
        c
    }

    /// One colour's square: transparent ones with a diagonal, the current one with a ring round it.
    pub fn paint_swatch(&self, ui: &egui::Ui, r: egui::Rect, code: u32, resp: &egui::Response) {
        let col = self.lib.colours.get(code);
        ui.painter().rect_filled(r, 3.0, rgba(col));
        if col.rgba[3] < 255 {
            ui.painter().line_segment([r.left_bottom() + EVec2::new(2.0, -2.0), r.right_top() + EVec2::new(-2.0, 2.0)], egui::Stroke::new(1.0, Color32::from_white_alpha(120)));
        }
        // A thin edge, so that black shows on a dark panel and white on a light one.
        ui.painter().rect_stroke(r, 3.0, egui::Stroke::new(1.0, ui.visuals().text_color().gamma_multiply(if resp.hovered() { 0.9 } else { 0.18 })), egui::StrokeKind::Inside);
        if code == self.cur_color {
            ui.painter().rect_stroke(r, 3.0, egui::Stroke::new(2.0, Color32::from_rgb(255, 140, 25)), egui::StrokeKind::Outside);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_go_under_the_colour_a_person_would_look_for() {
        let of = |n: &str, rgb: u32, a: u8| family(n, [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, a]);
        for (n, rgb, want) in [
            ("Red", 0xB40000, Family::Red),
            ("Dark Red", 0x720012, Family::Red),
            ("Reddish Orange", 0xCA4C0B, Family::Orange),
            ("Bright Light Yellow", 0xFFEC6C, Family::Yellow),
            ("Lime", 0xA5CA18, Family::Green),
            ("Yellowish Green", 0xE2F99A, Family::Green),
            ("Dark Turquoise", 0x069D9F, Family::Turquoise),
            ("Medium Azure", 0x68C3E2, Family::Blue),
            ("Blue Violet", 0x1C58A7, Family::Blue),
            ("Dark Purple", 0x441A91, Family::Purple),
            ("Medium Lilac", 0x441A91, Family::Purple),
            ("Coral", 0xFF6D77, Family::Pink),
            ("Reddish Brown", 0x5F3109, Family::Brown),
            ("Tan", 0xD7BA8C, Family::Brown),
            ("Light Bluish Grey", 0x969696, Family::Neutral),
            ("Black", 0x1B2A34, Family::Neutral),
            // Names that say nothing go by their looks.
            ("#00A000", 0x00A000, Family::Green),
            ("#101010", 0x101010, Family::Neutral),
        ] {
            assert_eq!(of(n, rgb, 255), want, "{n}");
        }
        assert_eq!(of("Trans Clear", 0xFCFCFC, 128), Family::Transparent);
        assert_eq!(of("Pearl Gold", 0xAA7F2E, 255), Family::Metallic);
        assert_eq!(of("Chrome Blue", 0x6C96BF, 255), Family::Metallic);
        assert_eq!(of("Rubber Trans Yellow", 0xF5CD2F, 128), Family::Rubber);
        assert_eq!(of("Glitter Trans Clear", 0xFFFFFF, 128), Family::Glitter);
        assert_eq!(of("Glow In Dark White", 0xF5F3D7, 245), Family::Glitter);
    }

    #[test]
    fn each_colour_is_listed_once_basic_ones_light_to_dark() {
        let table = crate::ldraw::ColourTable::builtin();
        let all: Vec<_> = table.palette().into_iter().map(|c| (c, table.name(c), table.get(c).rgba)).collect();
        let g = grouped(&all);
        let mut listed: Vec<u32> = g.iter().flat_map(|g| g.1.clone()).collect();
        listed.sort();
        assert_eq!(listed, table.palette());
        assert!(g.windows(2).all(|w| w[0].0 < w[1].0), "one heading each, in order: {g:?}");
        let blue = &g.iter().find(|g| g.0 == Family::Blue).unwrap().1;
        assert_eq!((blue.first(), blue.last()), (Some(&9), Some(&272)), "light blue first, dark blue last");
    }

    #[test]
    fn headings_spread_evenly_over_the_columns() {
        assert_eq!(columns(&[40.0, 40.0, 40.0, 40.0], 2), [0, 0, 1, 1]);
        assert_eq!(columns(&[100.0, 20.0, 20.0, 60.0], 2), [0, 1, 1, 1]);
        assert_eq!(columns(&[10.0, 10.0, 10.0], 1), [0, 0, 0]);
        assert_eq!(columns(&[10.0], 3), [0]);
        assert!(columns(&[], 2).is_empty());
    }
}
