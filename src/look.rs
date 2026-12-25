//! BrickCraft's look: one dark and one light theme, IBM Plex Sans, rounded controls and soft
//! cards. Colours follow the design tokens of SolidCraft's themes (MIT OR Apache-2.0); the code
//! and every icon are BrickCraft's own. Everything that draws a window, menu or panel takes its
//! colours from [`tokens`], so a theme change reaches the whole program.

use eframe::egui::{self, epaint::Shadow, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, TextStyle};
use std::sync::Arc;

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// The colours the interface is drawn with.
#[derive(Clone, Copy)]
pub struct Tokens {
    /// The thin bar at the very top (logo, File, document name).
    pub app_bar: Color32,
    /// The ribbon and the bottom bar.
    pub toolbar: Color32,
    /// Side panels and cards.
    pub panel: Color32,
    /// Headers inside a card, fields on a card.
    pub panel_header: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub hover: Color32,
    pub control_fill: Color32,
    pub control_border: Color32,
    /// Text on a selected row or tab.
    pub selected_ink: Color32,
    /// The 3D view's background.
    pub viewport: Color32,
    pub grid: Color32,
    pub error: Color32,
    pub warning: Color32,
}

pub const DARK: Tokens = Tokens {
    app_bar: rgb(28, 31, 38),
    toolbar: rgb(39, 43, 52),
    panel: rgb(39, 43, 52),
    panel_header: rgb(47, 52, 62),
    border: rgb(63, 69, 82),
    text: rgb(222, 226, 232),
    text_dim: rgb(148, 155, 168),
    accent: rgb(58, 136, 238),
    accent_soft: rgb(42, 70, 110),
    on_accent: Color32::WHITE,
    hover: rgb(54, 61, 74),
    control_fill: rgb(28, 31, 38),
    control_border: rgb(74, 82, 98),
    selected_ink: rgb(156, 199, 245),
    viewport: rgb(46, 52, 64),
    grid: rgb(73, 79, 90),
    error: rgb(240, 100, 96),
    warning: rgb(236, 170, 70),
};

pub const LIGHT: Tokens = Tokens {
    app_bar: rgb(52, 56, 64),
    toolbar: rgb(246, 247, 249),
    panel: rgb(250, 251, 252),
    panel_header: rgb(236, 238, 242),
    border: rgb(208, 212, 220),
    text: rgb(38, 42, 50),
    text_dim: rgb(110, 116, 128),
    accent: rgb(38, 120, 218),
    accent_soft: rgb(214, 230, 250),
    on_accent: Color32::WHITE,
    hover: rgb(226, 234, 246),
    control_fill: Color32::WHITE,
    control_border: rgb(190, 196, 208),
    selected_ink: rgb(24, 90, 175),
    viewport: rgb(222, 227, 235),
    grid: rgb(170, 178, 190),
    error: rgb(200, 60, 56),
    warning: rgb(180, 110, 0),
};

/// The "Studio" theme: the neutral greys BrickCraft had before 5.0.0 (a dark theme).
pub const STUDIO: Tokens = Tokens {
    app_bar: rgb(24, 25, 28),
    toolbar: rgb(36, 37, 41),
    panel: rgb(30, 31, 34),
    panel_header: rgb(44, 45, 50),
    border: rgb(58, 60, 66),
    text: rgb(212, 214, 218),
    text_dim: rgb(140, 144, 152),
    accent: rgb(47, 133, 255),
    accent_soft: rgb(36, 70, 120),
    on_accent: Color32::WHITE,
    hover: rgb(58, 60, 66),
    control_fill: rgb(22, 23, 25),
    control_border: rgb(70, 72, 80),
    selected_ink: rgb(140, 185, 255),
    viewport: rgb(42, 44, 48),
    grid: rgb(69, 71, 79),
    error: rgb(240, 100, 96),
    warning: rgb(236, 170, 70),
};

static STUDIO_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Choose the Studio greys for the dark theme.
pub fn set_studio(on: bool) {
    STUDIO_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn is_studio() -> bool {
    STUDIO_ON.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn tokens(dark: bool) -> Tokens {
    match (dark, is_studio()) {
        (true, true) => STUDIO,
        (true, false) => DARK,
        (false, _) => LIGHT,
    }
}

/// The tokens of the theme the context is showing now.
pub fn current(ctx: &egui::Context) -> Tokens {
    tokens(ctx.global_style().visuals.dark_mode)
}

/// The viewport background as the renderer wants it.
pub fn viewport_rgb(dark: bool) -> [f32; 3] {
    let c = tokens(dark).viewport;
    [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0]
}

/// The ground grid colour as the renderer wants it.
pub fn grid_rgba(dark: bool) -> [f32; 4] {
    let c = tokens(dark).grid;
    // Dimmer than the major lines of the original: the grid should sit back.
    let a = if dark { 0.6 } else { 0.55 };
    let v = tokens(dark).viewport;
    let mix = |g: u8, b: u8| (g as f32 * a + b as f32 * (1.0 - a)) / 255.0;
    [mix(c.r(), v.r()), mix(c.g(), v.g()), mix(c.b(), v.b()), 1.0]
}

/// IBM Plex Sans (SIL Open Font License 1.1, `assets/fonts/IBMPlexSans-OFL.txt`), ahead of
/// egui's own faces, which stay behind it for the letters and symbols it lacks.
const PLEX_SANS: &[u8] = include_bytes!("../assets/fonts/IBMPlexSans-Variable.ttf");

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut data = FontData::from_static(PLEX_SANS);
    data.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 400.0)]);
    fonts.font_data.insert("plex-sans".into(), Arc::new(data));
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "plex-sans".into());
    // Part names in Chinese, Japanese or Korean (custom parts often have them): the system's CJK
    // font last in line, read from Windows' own fonts when it is there (nothing is bundled).
    if let Some(bytes) = cjk_font() {
        fonts.font_data.insert("system-cjk".into(), Arc::new(FontData::from_owned(bytes)));
        for f in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(f).or_default().push("system-cjk".into());
        }
    }
    ctx.set_fonts(fonts);
}

fn cjk_font() -> Option<Vec<u8>> {
    let dir = std::path::PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
    ["msyh.ttc", "msyh.ttf", "simsun.ttc", "meiryo.ttc", "malgun.ttf"].iter().find_map(|f| std::fs::read(dir.join(f)).ok())
}

/// Colours, rounding, spacing and text sizes for the whole program.
pub fn apply(ctx: &egui::Context, dark: bool) {
    let t = tokens(dark);
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    let r = CornerRadius::same(6);
    v.panel_fill = t.panel;
    v.window_fill = t.panel;
    v.window_stroke = Stroke::new(1.0, t.border);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_shadow = Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(if dark { 130 } else { 50 }) };
    v.popup_shadow = Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(if dark { 120 } else { 45 }) };
    v.extreme_bg_color = t.control_fill;
    v.faint_bg_color = t.panel_header;
    v.code_bg_color = t.panel_header;
    v.override_text_color = Some(t.text);
    v.weak_text_color = Some(t.text_dim);
    v.hyperlink_color = t.accent;
    v.selection.bg_fill = t.accent_soft;
    // The rest of a slider's track has nearly the colour of the bar it is on.
    v.slider_trailing_fill = true;
    v.selection.stroke = Stroke::new(1.0, t.selected_ink);
    v.warn_fg_color = t.warning;
    v.error_fg_color = t.error;
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = t.panel;
    w.noninteractive.weak_bg_fill = t.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, t.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
    w.noninteractive.corner_radius = r;
    w.inactive.bg_fill = t.panel_header;
    w.inactive.weak_bg_fill = t.panel_header;
    w.inactive.bg_stroke = Stroke::new(1.0, t.control_border);
    w.inactive.fg_stroke = Stroke::new(1.0, t.text);
    w.inactive.corner_radius = r;
    w.hovered.bg_fill = t.hover;
    w.hovered.weak_bg_fill = t.hover;
    w.hovered.bg_stroke = Stroke::new(1.0, t.accent);
    w.hovered.fg_stroke = Stroke::new(1.5, t.text);
    w.hovered.corner_radius = r;
    // The pressed state also colours bold text (egui's `strong`), so on a light theme it is a
    // soft accent with dark ink, never white on white.
    let (press_fill, press_ink) = if dark { (t.accent, t.on_accent) } else { (t.accent_soft, t.selected_ink) };
    w.active.bg_fill = press_fill;
    w.active.weak_bg_fill = press_fill;
    w.active.bg_stroke = Stroke::new(1.0, t.accent);
    w.active.fg_stroke = Stroke::new(1.5, press_ink);
    w.active.corner_radius = r;
    // Also the title bar of a window: a quiet header, not an accent colour.
    w.open.bg_fill = t.panel_header;
    w.open.weak_bg_fill = t.panel_header;
    w.open.bg_stroke = Stroke::new(1.0, t.accent);
    w.open.fg_stroke = Stroke::new(1.0, t.selected_ink);
    w.open.corner_radius = r;
    ctx.set_visuals(v);

    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
        s.spacing.interact_size = egui::vec2(32.0, 26.0);
        s.spacing.menu_margin = Margin::same(6);
        s.spacing.window_margin = Margin::same(12);
        s.spacing.indent = 16.0;
        s.spacing.combo_height = 320.0;
        // Pop-ups may be this high before they scroll (the colour chooser shows every colour).
        s.spacing.default_area_size.y = 660.0;
        s.text_styles.insert(TextStyle::Body, FontId::proportional(13.0));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(13.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(11.0));
        s.text_styles.insert(TextStyle::Heading, FontId::proportional(17.0));
        s.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests take turns: the theme is one for the whole program.
    static THEME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn studio_is_a_dark_theme_with_its_own_greys() {
        let _turn = THEME.lock();
        set_studio(true);
        assert_eq!(tokens(true).panel, STUDIO.panel);
        assert_eq!(tokens(false).panel, LIGHT.panel);
        let ctx = egui::Context::default();
        apply(&ctx, true);
        assert!(ctx.global_style().visuals.dark_mode && ctx.global_style().visuals.panel_fill == STUDIO.panel);
        set_studio(false);
        assert_eq!(tokens(true).panel, DARK.panel);
    }

    #[test]
    fn both_themes_apply_and_the_renderer_colours_match_the_view() {
        let _turn = THEME.lock();
        let ctx = egui::Context::default();
        for dark in [true, false] {
            apply(&ctx, dark);
            assert_eq!(ctx.global_style().visuals.dark_mode, dark);
            assert_eq!(ctx.global_style().visuals.panel_fill, tokens(dark).panel);
            let bg = viewport_rgb(dark);
            assert!(bg.iter().all(|c| (0.0..=1.0).contains(c)));
        }
        assert!(grid_rgba(true)[0] < tokens(true).grid.r() as f32 / 255.0, "the grid sits back from the major-line colour");
    }
}
