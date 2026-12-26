//! The program's chrome, laid out like a modern CAD program's: a slim app bar (logo, File,
//! Save / Undo / Redo, the model's name, command search, Settings, Help), a ribbon of tabs
//! and grouped buttons, and a bottom bar with the build steps. The ribbon is a small layout
//! table over the existing commands (`commands::COMMANDS`) and tools; nothing in it is a new
//! feature, and every command is also reachable through the command search.

use crate::commands::{Cmd as CmdRow, COMMANDS};
use crate::features::ViewPreset;
use crate::look;
use crate::render::Camera;
use crate::tools::{paint_icon, GridSize, Icon, SelectMode, Tool as ToolId, AXIS_COLOURS};
use crate::{App, Mode};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

/// What the ribbon keeps between frames.
#[derive(Default)]
pub struct State {
    /// The chosen tab of each workspace (Build, Instructions, Creator).
    pub tab: [usize; 4],
    pub search: String,
    /// The command search box asked for focus (Ctrl+K).
    pub focus_search: bool,
    /// Its list of matches is showing.
    search_open: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum FlagId {
    Collision,
    Snap,
    Grid,
    Gears,
}

/// One thing in a ribbon group.
#[derive(Clone, Copy)]
pub enum It {
    /// A tool with a big icon button.
    Tool(ToolId, Icon, &'static str, &'static str),
    /// A switch with a big icon button.
    Flag(FlagId, Icon, &'static str, &'static str),
    /// A command by its handler name with a big icon button: handler, icon, short label.
    Big(&'static str, Icon, &'static str),
    /// A command as a small text button: handler, short label (empty = the command's own).
    Cmd(&'static str, &'static str),
    SelectMode,
    GridSize,
    Orientation,
    Render,
}

pub struct Group {
    pub name: &'static str,
    pub items: &'static [It],
}

pub struct Tab {
    pub name: &'static str,
    pub groups: &'static [Group],
}

use It::*;

pub const BUILD: &[Tab] = &[
    Tab {
        name: "Build",
        groups: &[
            Group { name: "Select", items: &[Tool(tid::SELECT, Icon::Select, "Select", "Select: click, Shift/Ctrl+click to add, drag on empty space to box-select"), SelectMode] },
            Group {
                name: "Transform",
                items: &[
                    Tool(tid::HINGE, Icon::Hinge, "Hinge", "Hinge: rotate the selection about an axis by a typed angle or 90°/45° steps"),
                    Tool(tid::MOVE, Icon::Move, "Move", "Move: move the selection along an axis (arrow keys or a typed offset)"),
                    Tool(tid::CLONE, Icon::Clone, "Clone", "Clone: duplicate the selection with an offset"),
                    Tool(tid::HIDE, Icon::Hide, "Hide", "Hide: click parts to hide them; Show all brings them back"),
                    Tool(tid::CONNECT, Icon::Connect, "Connect", "Connect: click a connector on one part, then one on another part to join them"),
                    Tool(tid::GLUE, Icon::Glue, "Glue", "Glue: click two parts to keep them together, also where nothing connects them"),
                ],
            },
            Group {
                name: "Assist",
                items: &[
                    Flag(FlagId::Collision, Icon::Collision, "Collision", "Collision: show overlapping parts and collision warnings"),
                    Flag(FlagId::Snap, Icon::Snap, "Snap", "Snap: snap parts to studs, pin and axle holes while placing and dragging"),
                    Flag(FlagId::Grid, Icon::Grid, "Grid", "Grid: round positions to the grid"),
                    GridSize,
                ],
            },
            Group { name: "Edit", items: &[Cmd("HandleCut", ""), Cmd("HandleCopy", ""), Cmd("HandlePaste", ""), Cmd("HandleDelete", ""), Cmd("bc:SelectAll", ""), Cmd("InvertSelection", "")] },
            Group {
                name: "Analyze",
                items: &[Tool(tid::STABILITY, Icon::Stability, "Stability", "Stability: mark parts that aren't attached to the main build"), Tool(tid::MEASURE, Icon::Measure, "Measure", "Measure: click two points (studs, holes or surfaces) to see the distance"), Tool(tid::MOTION, Icon::Motion, "Movement", "Movement: let the motors turn and watch everything they drive move"), Flag(FlagId::Gears, Icon::Gear, "Gear Ratios", "Gear Ratios: colour each gear train, show the ratio between meshing gears and which way and how fast every gear turns")],
            },
            Group { name: "Make", items: &[Tool(tid::FLEX, Icon::Flex, "Flexible", "Flexible: click two connectors to run a cable, hose, string or rubber band between them"), Tool(tid::MOSAIC, Icon::Mosaic, "Mosaic", "Mosaic: turn a picture into a flat plate mosaic"), Render] },
        ],
    },
    Tab {
        name: "Steps",
        groups: &[
            Group { name: "Steps", items: &[Cmd("HandleAddStep", ""), Cmd("HandleRemoveStep", ""), Cmd("HandleMergeStep", ""), Cmd("HandleFlipSteps", ""), Cmd("bc:StepBack", "Selection to previous step"), Cmd("bc:StepForward", "Selection to next step"), Cmd("bc:RemoveEmptySteps", "")] },
            Group {
                name: "Submodels",
                items: &[Cmd("HandleCreateIntoSubmodel", ""), Cmd("HandleEditSubmodel", ""), Cmd("HandleViewSubmodel", ""), Cmd("HandleReleaseSubmodel", ""), Cmd("HandleUnlinkSubmodel", ""), Cmd("HandleReturnToMainModel", "")],
            },
            Group { name: "Visibility", items: &[Cmd("HandleHideOrShow", ""), Cmd("HandleShowAll", ""), Cmd("HandleShowOnlySelectedBricks", "")] },
        ],
    },
    Tab {
        name: "Model",
        groups: &[
            Group { name: "Model", items: &[Cmd("HandleSetAsOrigin", ""), Cmd("bc:DropToWorkplane", ""), Cmd("bc:Glue", ""), Cmd("bc:Unglue", ""), Cmd("HandleAddReferenceImage", ""), Cmd("HandleModelInfo", ""), Cmd("HandleStabilityTest", "")] },
            Group { name: "Colour", items: &[Cmd("bc:PickColour", ""), Cmd("bc:ReplaceColour", "")] },
            Group {
                name: "Palette",
                items: &[Cmd("HandleAddSelectedBricksToFolder", "Selection to folder"), Cmd("HandleAddSelectedBricksToRecent", "Selection to Recent"), Cmd("bc:SetPalette", ""), Cmd("HandleAddSelectedBricksToSubmodelFolder", "Selection to submodel folder")],
            },
        ],
    },
    Tab {
        name: "View",
        groups: &[
            Group {
                name: "Zoom",
                items: &[Big("HandleZoomToFit", Icon::Fit, "Fit"), Cmd("HandleZoomIn", ""), Cmd("HandleZoomOut", ""), Cmd("bc:ZoomSelection", "")],
            },
            Group {
                name: "Camera",
                items: &[Cmd("HandlePerspective", ""), Orientation, Cmd("HandleHideGround", ""), Cmd("HandleShowGround", ""), Cmd("bc:AllSteps", ""), Cmd("bc:Seams", "")],
            },
            Group { name: "Views", items: &[Cmd("HandleAddViewport", ""), Cmd("HandleDeleteViewport", "")] },
            Group {
                name: "Panels",
                items: &[
                    Cmd("HandleHideAllPanels", ""),
                    Cmd("HandleShowAllPanels", ""),
                    Cmd("HandleShowHideSidePanelPanels", ""),
                    Cmd("HandleExpandBuildingPalette", ""),
                    Cmd("HandleCollapseBuildingPalette", ""),
                    Cmd("HandleExpandOrCollapseAllBuckets", ""),
                    Cmd("HandleSetRecentWidget", ""),
                ],
            },
            Group { name: "Window", items: &[Cmd("HandleEnterFullScreen", ""), Cmd("HandleExitFullScreen", "")] },
        ],
    },
    Tab {
        name: "AI Assist",
        groups: &[Group { name: "Assistant", items: &[Big("bc:Chat", Icon::Chat, "Chat"), Big("bc:MCP", Icon::Plug, "Connect")] }],
    },
    Tab {
        name: "Tools",
        groups: &[
            Group { name: "Workspaces", items: &[Cmd("HandleInstMaker", ""), Cmd("HandlePartDesigner", "")] },
            Group { name: "Parts", items: &[Cmd("bc:QuickBlock", ""), Cmd("bc:Combine", ""), Cmd("bc:TrueMirror", "")] },
        ],
    },
];

pub const INSTRUCTIONS: &[Tab] = &[
    Tab {
        name: "Pages",
        groups: &[
            Group { name: "Instructions", items: &[Cmd("HandleExitInstMaker", ""), Cmd("bc:ExportPdf", "Export PDF…")] },
            Group { name: "Panels", items: &[Cmd("HandleToggleNavigatorPanel", ""), Cmd("HandleToggleInspectorPanel", ""), Cmd("HandleReset", "")] },
        ],
    },
    Tab {
        name: "Steps",
        groups: &[Group { name: "Steps", items: &[Cmd("HandleAddStep", ""), Cmd("HandleRemoveStep", ""), Cmd("HandleMergeStep", ""), Cmd("HandleFlipSteps", ""), Cmd("bc:RemoveEmptySteps", "")] }],
    },
    Tab {
        name: "AI Assist",
        groups: &[Group { name: "Assistant", items: &[Big("bc:Chat", Icon::Chat, "Chat"), Big("bc:MCP", Icon::Plug, "Connect")] }],
    },
    Tab {
        name: "View",
        groups: &[
            Group { name: "Zoom", items: &[Big("HandleZoomToFit", Icon::Fit, "Fit"), Cmd("HandleZoomIn", ""), Cmd("HandleZoomOut", "")] },
            Group { name: "Window", items: &[Cmd("HandleEnterFullScreen", ""), Cmd("HandleExitFullScreen", "")] },
        ],
    },
];

/// Tool constants under short names, so the table above reads cleanly.
pub mod tid {
    use crate::tools::Tool as ToolId;
    pub const SELECT: ToolId = ToolId::Select;
    pub const HINGE: ToolId = ToolId::Hinge;
    pub const MOVE: ToolId = ToolId::Move;
    pub const CLONE: ToolId = ToolId::Clone;
    pub const HIDE: ToolId = ToolId::Hide;
    pub const CONNECT: ToolId = ToolId::Connect;
    pub const GLUE: ToolId = ToolId::Glue;
    pub const FLEX: ToolId = ToolId::Flex;
    pub const STABILITY: ToolId = ToolId::Stability;
    pub const MEASURE: ToolId = ToolId::Measure;
    pub const MOTION: ToolId = ToolId::Motion;
    pub const MOSAIC: ToolId = ToolId::Mosaic;
}

/// Commands that sit in the app bar, the File and Help menus or the command search only.
#[cfg(test)]
fn outside_the_ribbon(c: &CmdRow) -> bool {
    let top = c.menu.split('/').next().unwrap_or("");
    top == "File" || top == "Help" || top == "BrickLink" || matches!(c.handler, "-" | "HandleUndo" | "HandleRedo" | "HandlePreferences")
}

#[cfg(test)]
fn handlers(tabs: &'static [Tab]) -> impl Iterator<Item = &'static str> {
    tabs.iter().flat_map(|t| t.groups.iter()).flat_map(|g| g.items.iter()).filter_map(|i| match i {
        Big(h, ..) | Cmd(h, _) => Some(*h),
        Orientation => Some("HandleSetCameraOrientation"),
        _ => None,
    })
}

/// The ribbon's commands in the order they appear.
#[cfg(test)]
pub fn ribbon_handlers() -> Vec<&'static str> {
    handlers(BUILD).chain(handlers(INSTRUCTIONS)).collect()
}

fn command(h: &str) -> Option<&'static CmdRow> {
    COMMANDS.iter().find(|c| c.handler == h)
}

pub(crate) const APP_BAR_H: f32 = 38.0;
const TAB_H: f32 = 28.0;
const GROUP_H: f32 = 84.0;
const SMALL_H: f32 = 22.0;

/// A big button: an icon over its label. `on` highlights it.
pub(crate) fn big_button(ui: &mut egui::Ui, icon: Icon, label: &str, on: bool, enabled: bool, tip: &str) -> egui::Response {
    big_button_with(ui, label, on, enabled, tip, |p, r, ink| paint_icon(p, r, icon, ink))
}

/// A big button whose picture is drawn by `paint` (into the given box, in the given ink).
pub(crate) fn big_button_with(ui: &mut egui::Ui, label: &str, on: bool, enabled: bool, tip: &str, paint: impl FnOnce(&egui::Painter, Rect, Color32)) -> egui::Response {
    let t = look::current(ui.ctx());
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(11.5), t.text);
    let w = (galley.size().x + 14.0).max(52.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, GROUP_H - 22.0), if enabled { Sense::click() } else { Sense::hover() });
    let hovered = resp.hovered() && enabled;
    if on {
        ui.painter().rect_filled(rect, 6.0, t.accent_soft);
    } else if hovered {
        ui.painter().rect_filled(rect, 6.0, t.hover);
    }
    let ink = if !enabled { t.text_dim.gamma_multiply(0.6) } else if on { t.selected_ink } else { t.text };
    paint(ui.painter(), Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 21.0), Vec2::splat(32.0)), ink);
    ui.painter().text(Pos2::new(rect.center().x, rect.bottom() - 11.0), Align2::CENTER_CENTER, label, FontId::proportional(11.5), ink);
    if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tip)
    }
}

/// A small text button for a ribbon column.
pub(crate) fn small_button(ui: &mut egui::Ui, label: &str, width: f32, enabled: bool, tip: &str) -> egui::Response {
    let t = look::current(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, SMALL_H), if enabled { Sense::click() } else { Sense::hover() });
    if resp.hovered() && enabled {
        ui.painter().rect_filled(rect, 5.0, t.hover);
    }
    let ink = if enabled { t.text } else { t.text_dim.gamma_multiply(0.6) };
    ui.painter().text(Pos2::new(rect.left() + 8.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(12.0), ink);
    if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tip)
    }
}

/// A small button that opens a menu: its label and a little arrow.
pub(crate) fn small_menu_button(ui: &mut egui::Ui, label: &str, width: f32, tip: &str) -> egui::Response {
    let r = small_button(ui, label, width, true, tip);
    let t = look::current(ui.ctx());
    let c = Pos2::new(r.rect.right() - 11.0, r.rect.center().y);
    ui.painter().add(egui::Shape::convex_polygon(vec![c + Vec2::new(-3.5, -2.0), c + Vec2::new(3.5, -2.0), c + Vec2::new(0.0, 2.5)], t.text_dim, Stroke::NONE));
    r
}

/// Minimize, maximize/restore and close, flush with the window's top-right corner (the window
/// has no system title bar; the app bar is its title bar).
fn window_buttons(ui: &mut egui::Ui, ink: Color32) {
    let ctx = ui.ctx().clone();
    let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    let tr = crate::i18n::t;
    for (i, tip) in [(0, tr("Close")), (1, if max { tr("Restore") } else { tr("Maximize") }), (2, tr("Minimize"))] {
        let (r, resp) = ui.allocate_exact_size(Vec2::new(46.0, APP_BAR_H), Sense::click());
        let hot = resp.hovered();
        if hot {
            ui.painter().rect_filled(r, 0.0, if i == 0 { Color32::from_rgb(196, 43, 28) } else { Color32::from_white_alpha(28) });
        }
        let ink = if hot && i == 0 { Color32::WHITE } else { ink };
        let c = r.center();
        let s = Stroke::new(1.0, ink);
        let p = ui.painter();
        match i {
            0 => {
                p.line_segment([c + Vec2::new(-5.0, -5.0), c + Vec2::new(5.0, 5.0)], s);
                p.line_segment([c + Vec2::new(-5.0, 5.0), c + Vec2::new(5.0, -5.0)], s);
            }
            1 if max => {
                p.rect_stroke(Rect::from_center_size(c + Vec2::new(-1.5, 1.5), Vec2::splat(8.0)), 1.0, s, egui::StrokeKind::Middle);
                p.line_segment([c + Vec2::new(-1.5, -4.5), c + Vec2::new(4.5, -4.5)], s);
                p.line_segment([c + Vec2::new(4.5, -4.5), c + Vec2::new(4.5, 1.5)], s);
            }
            1 => {
                p.rect_stroke(Rect::from_center_size(c, Vec2::splat(10.0)), 1.0, s, egui::StrokeKind::Middle);
            }
            _ => {
                p.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(5.0, 0.0)], s);
            }
        }
        if resp.on_hover_text(tip).clicked() {
            ctx.send_viewport_cmd(match i {
                0 => egui::ViewportCommand::Close,
                1 => egui::ViewportCommand::Maximized(!max),
                _ => egui::ViewportCommand::Minimized(true),
            });
        }
    }
}

/// Without a system frame the window resizes from a thin band along its edges.
pub(crate) fn edge_resize(ctx: &egui::Context) {
    use egui::viewport::ResizeDirection as D;
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let r = ctx.content_rect();
    const B: f32 = 5.0;
    let (w, e, n, s) = (p.x < r.left() + B, p.x > r.right() - B, p.y < r.top() + B, p.y > r.bottom() - B);
    let (dir, cursor) = match (w, e, n, s) {
        (true, _, true, _) => (D::NorthWest, egui::CursorIcon::ResizeNorthWest),
        (_, true, true, _) => (D::NorthEast, egui::CursorIcon::ResizeNorthEast),
        (true, _, _, true) => (D::SouthWest, egui::CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (D::SouthEast, egui::CursorIcon::ResizeSouthEast),
        (true, ..) => (D::West, egui::CursorIcon::ResizeWest),
        (_, true, ..) => (D::East, egui::CursorIcon::ResizeEast),
        (_, _, true, _) => (D::North, egui::CursorIcon::ResizeNorth),
        (.., true) => (D::South, egui::CursorIcon::ResizeSouth),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
}

pub(crate) fn text_width(ui: &egui::Ui, s: &str, size: f32) -> f32 {
    ui.painter().layout_no_wrap(s.to_string(), FontId::proportional(size), Color32::WHITE).size().x
}

/// How wide the view buttons at the bottom of the 3D view are.
pub const VIEW_BAR_W: f32 = 5.0 * 32.0 + 16.0;

impl App {
    /// The app bar, the ribbon and (below the 3D view) the bottom bar are drawn from here.
    pub fn chrome(&mut self, ui: &mut egui::Ui) {
        let t = look::current(ui.ctx());
        egui::Panel::top("app-bar").exact_size(APP_BAR_H).frame(egui::Frame::NONE.fill(t.app_bar).inner_margin(egui::Margin { left: 10, right: 0, top: 0, bottom: 0 })).show_separator_line(false).show(ui, |ui| self.app_bar(ui, &t));
        egui::Panel::top("ribbon")
            .frame(egui::Frame::NONE.fill(t.toolbar).inner_margin(egui::Margin { left: 10, right: 10, top: 6, bottom: 6 }).stroke(Stroke::new(1.0, t.border)))
            .show_separator_line(false)
            .show(ui, |ui| self.ribbon(ui, &t));
        // The active tool's options, in a row of their own under the ribbon.
        if self.mode == Mode::Build && self.tools.tool != ToolId::Select {
            egui::Panel::top("tool-options")
                .frame(egui::Frame::NONE.fill(t.panel_header).inner_margin(egui::Margin::symmetric(12, 5)).stroke(Stroke::new(1.0, t.border)))
                .show_separator_line(false)
                .show(ui, |ui| self.tool_strip(ui));
        }
    }

    fn app_bar(&mut self, ui: &mut egui::Ui, t: &look::Tokens) {
        let ink = if t.app_bar.r() < 128 { Color32::from_rgb(230, 234, 242) } else { Color32::BLACK };
        let ctx = ui.ctx().clone();
        // The bar is also the window's title bar: drag it to move, double-click to maximize.
        // Widgets added after this sit on top of it and keep their clicks.
        let bar = ui.interact(ui.max_rect(), ui.scope_id().with("title-drag"), Sense::click_and_drag());
        if bar.double_clicked() {
            let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
        } else if bar.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            {
                // Buttons in the bar are ink on the bar's own colour, in either theme.
                let v = ui.visuals_mut();
                v.override_text_color = Some(ink);
                for (w, fill) in [(&mut v.widgets.inactive, Color32::TRANSPARENT), (&mut v.widgets.hovered, Color32::from_white_alpha(28)), (&mut v.widgets.active, Color32::from_white_alpha(40)), (&mut v.widgets.open, Color32::from_white_alpha(40))] {
                    w.weak_bg_fill = fill;
                    w.bg_fill = fill;
                    w.bg_stroke = Stroke::NONE;
                    w.fg_stroke.color = ink;
                }
            }
            let logo = self.logo_texture(&ctx);
            ui.add(egui::Image::new(&logo).fit_to_exact_size(Vec2::splat(22.0)));
            ui.label(egui::RichText::new(crate::APP_NAME).strong().size(14.0));
            ui.add_space(6.0);
            let creator = self.mode == Mode::Creator;
            ui.menu_button(egui::RichText::new(crate::i18n::t("File")).size(13.0), |ui| if creator { self.cr_file_menu(ui) } else { self.menu_items(ui, "File") });
            ui.add_space(2.0);
            let icon_btn = |ui: &mut egui::Ui, icon: Icon, tip: &str, enabled: bool| -> bool {
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), if enabled { Sense::click() } else { Sense::hover() });
                if resp.hovered() && enabled {
                    ui.painter().rect_filled(rect, 6.0, Color32::from_white_alpha(28));
                }
                paint_icon(ui.painter(), rect.shrink(0.0), icon, if enabled { ink } else { ink.gamma_multiply(0.4) });
                resp.on_hover_text(tip).clicked() && enabled
            };
            if icon_btn(ui, Icon::Save, "Save (Ctrl+S)", true) {
                if creator {
                    self.cr_save_pub(false);
                } else {
                    self.run_command(&ctx, "HandleSaveModel");
                }
            }
            let (can_undo, can_redo) = if creator { (true, true) } else { (self.cmd_enabled("HandleUndo"), self.cmd_enabled("HandleRedo")) };
            if icon_btn(ui, Icon::Undo, "Undo (Ctrl+Z)", can_undo) {
                if creator {
                    self.creator.undo();
                } else {
                    self.run_command(&ctx, "HandleUndo");
                }
            }
            if icon_btn(ui, Icon::Redo, "Redo (Ctrl+Y)", can_redo) {
                if creator {
                    self.creator.redo();
                } else {
                    self.run_command(&ctx, "HandleRedo");
                }
            }
            ui.add_space(8.0);
            // The model's name, like a document tab.
            let name = if creator { self.cr_part_name() } else { self.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| self.title.clone()) };
            let label = format!("{name}{}", if !creator && self.dirty { " •" } else { "" });
            let w = (text_width(ui, &label, 13.0) + 28.0).min(280.0);
            let (tab, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::hover());
            ui.painter().rect_filled(tab, 6.0, if t.app_bar.r() < 128 { Color32::from_rgb(48, 53, 64) } else { Color32::from_white_alpha(30) });
            ui.painter().with_clip_rect(tab.shrink2(Vec2::new(10.0, 0.0))).text(Pos2::new(tab.left() + 14.0, tab.center().y), Align2::LEFT_CENTER, &label, FontId::proportional(13.0), ink);
            resp.on_hover_text(self.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default());

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                window_buttons(ui, ink);
                ui.add_space(6.0);
                ui.spacing_mut().item_spacing.x = 4.0;
                let help = ui.menu_button(egui::RichText::new("?").size(15.0).strong().color(ink), |ui| if creator { self.cr_help_menu(ui) } else { self.menu_items(ui, "Help") });
                help.response.on_hover_text("Help");
                if icon_btn(ui, Icon::Gear, "Settings", true) {
                    self.run_command(&ctx, "HandlePreferences");
                }
                ui.add_space(6.0);
                if !creator {
                    self.command_search(ui, t);
                }
            });
        });
    }

    /// The command search box and its list of matches.
    fn command_search(&mut self, ui: &mut egui::Ui, t: &look::Tokens) {
        let (mut text, mut open, focus) = (std::mem::take(&mut self.rb.search), self.rb.search_open, std::mem::take(&mut self.rb.focus_search));
        let chosen = search_box(ui, t, &mut text, &mut open, focus, |q| self.found(q));
        (self.rb.search, self.rb.search_open) = (text, open);
        match chosen {
            Some(Act::Run(h)) => self.run_command(&ui.ctx().clone(), h),
            Some(Act::Press(it)) => self.press(it),
            None => {}
        }
    }

    /// What the command search lists for `q` (lower case): the ribbon's buttons, then the commands.
    fn found(&self, q: &str) -> Vec<Hit> {
        let mut hits = if self.mode == Mode::Build { found_buttons(q) } else { Vec::new() };
        hits.truncate(6);
        let shown = COMMANDS.iter().filter(|c| c.handler != "-" && c.status != crate::commands::Status::Online && self.cmd_visible(c.handler));
        let named = shown.filter(|c| crate::i18n::t(c.label).to_lowercase().contains(q) || c.menu.to_lowercase().contains(q));
        hits.extend(named.take(12 - hits.len()).map(|c| Hit { act: Act::Run(c.handler), label: c.label, place: c.menu.replace('/', " › "), enabled: self.cmd_enabled(c.handler) }));
        hits
    }

    fn ribbon(&mut self, ui: &mut egui::Ui, t: &look::Tokens) {
        let ws = match self.mode {
            Mode::Build => 0,
            Mode::Instructions => 1,
            Mode::Creator => 2,
            Mode::Play => 3,
        };
        let tabs: &'static [Tab] = if ws == 1 { INSTRUCTIONS } else { BUILD };
        let tab_names: Vec<&'static str> = if ws == 2 { crate::creator::RIBBON_TABS.to_vec() } else if ws == 3 { vec![crate::play::title()] } else { tabs.iter().map(|t| t.name).collect() };
        self.tools.buttons_drawn = 0;
        if self.rb.tab[ws] >= tab_names.len() {
            self.rb.tab[ws] = 0;
        }
        ui.horizontal_top(|ui| {
            self.workspace_box(ui, t);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                // The tab strip.
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (k, tab_name) in tab_names.iter().enumerate() {
                        let name = crate::i18n::t(tab_name);
                        let w = text_width(ui, &name, 13.0) + 24.0;
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, TAB_H - 4.0), Sense::click());
                        let on = self.rb.tab[ws] == k;
                        if on {
                            ui.painter().rect_filled(rect, 6.0, t.accent_soft);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(rect, 6.0, t.hover);
                        }
                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, name, FontId::proportional(13.0), if on { t.selected_ink } else { t.text });
                        if resp.clicked() {
                            self.rb.tab[ws] = k;
                        }
                    }
                });
                // The groups of the chosen tab.
                let tab = tabs.get(self.rb.tab[ws]);
                sideways(ui, t, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if ws == 2 {
                            self.cr_ribbon_tab(ui, self.rb.tab[ws], t);
                        }
                        if ws == 3 {
                            self.play_ribbon(ui, t);
                        }
                        for (gi, g) in tab.map(|t| t.groups).unwrap_or(&[]).iter().filter(|_| ws < 2).enumerate() {
                            if gi > 0 {
                                Self::group_rule(ui, t);
                            }
                            self.ribbon_group(ui, g, t);
                        }
                    });
                });
            });
        });
    }

    fn workspace_box(&mut self, ui: &mut egui::Ui, t: &look::Tokens) {
        let (icon, name) = match self.mode {
            Mode::Build => (Icon::Select, "Build"),
            Mode::Instructions => (Icon::Steps, "Instructions"),
            Mode::Creator => (Icon::Connect, "Brick Creator"),
            Mode::Play => (Icon::Drive, crate::play::title()),
        };
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(104.0, TAB_H + GROUP_H - 10.0), Sense::click());
        ui.painter().rect_filled(rect, 8.0, if resp.hovered() { t.hover } else { t.panel_header });
        ui.painter().rect_filled(Rect::from_min_size(rect.min + Vec2::new(10.0, 0.0), Vec2::new(rect.width() - 20.0, 3.0)), 1.5, t.accent);
        paint_icon(ui.painter(), Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 30.0), Vec2::splat(34.0)), icon, t.accent);
        ui.painter().text(Pos2::new(rect.center().x, rect.top() + 62.0), Align2::CENTER_CENTER, crate::i18n::t(name), FontId::proportional(13.0), t.text);
        let wl = crate::i18n::t("Workspace");
        let wg = ui.painter().layout_no_wrap(wl.to_string(), FontId::proportional(10.5), t.text_dim);
        let x0 = rect.center().x - (wg.size().x + 12.0) / 2.0;
        ui.painter().galley(Pos2::new(x0, rect.top() + 80.0 - wg.size().y / 2.0), wg.clone(), t.text_dim);
        let tip = Pos2::new(x0 + wg.size().x + 8.0, rect.top() + 80.0);
        ui.painter().add(egui::Shape::convex_polygon(vec![tip + Vec2::new(-3.5, -2.0), tip + Vec2::new(3.5, -2.0), tip + Vec2::new(0.0, 2.5)], t.text_dim, Stroke::NONE));
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_min_width(170.0);
            for (m, n, tip) in [(Mode::Build, "Build", "Place, move and connect parts"), (Mode::Instructions, "Instructions", "Pages, step boxes and the booklet"), (Mode::Creator, "Brick Creator", "Make your own parts"), (Mode::Play, crate::play::title(), "Drive the model about with its motors")] {
                if ui.selectable_label(self.mode == m, crate::i18n::t(n)).on_hover_text(tip).clicked() {
                    self.mode = m;
                    ui.close();
                }
            }
        });
    }

    fn ribbon_group(&mut self, ui: &mut egui::Ui, g: &'static Group, t: &look::Tokens) {
        let ctx = ui.ctx().clone();
        Self::group_box(ui, g.name, t, |ui| {
            {
                let mut small: Vec<&'static It> = Vec::new();
                let flush = |this: &mut App, ui: &mut egui::Ui, small: &mut Vec<&'static It>| {
                    if small.is_empty() {
                        return;
                    }
                    // Columns of three small buttons.
                    for col in small.chunks(3) {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let labels: Vec<String> = col.iter().map(|it| this.small_label(it)).collect();
                            let menu = col.iter().any(|it| matches!(it, SelectMode | GridSize | Orientation));
                            let w = labels.iter().map(|l| text_width(ui, l, 12.0)).fold(if menu { 40.0 } else { 70.0 }, f32::max) + 18.0 + if menu { 14.0 } else { 0.0 };
                            for (it, label) in col.iter().zip(labels) {
                                this.small_item(ui, &ctx, it, &label, w);
                            }
                        });
                    }
                    small.clear();
                };
                for it in g.items {
                    match it {
                        Cmd(h, _) if self.cmd_visible(h) => small.push(it),
                        Cmd(..) => {}
                        SelectMode | GridSize | Orientation => small.push(it),
                        _ => {
                            flush(self, ui, &mut small);
                            self.big_item(ui, &ctx, it);
                        }
                    }
                }
                flush(self, ui, &mut small);
            }
        });
    }

    /// One ribbon group: its buttons in a row, its name under them.
    pub(crate) fn group_box(ui: &mut egui::Ui, name: &str, t: &look::Tokens, add: impl FnOnce(&mut egui::Ui)) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
                ui.set_min_height(3.0 * SMALL_H + 2.0);
                add(ui);
            });
            ui.add_space(2.0);
            let w = ui.min_rect().width().max(40.0);
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 14.0), Sense::hover());
            ui.painter().text(Pos2::new(r.center().x, r.center().y), Align2::CENTER_CENTER, crate::i18n::t(name), FontId::proportional(10.5), t.text_dim);
        });
    }

    /// The vertical rule between two groups.
    pub(crate) fn group_rule(ui: &mut egui::Ui, t: &look::Tokens) {
        let (r, _) = ui.allocate_exact_size(Vec2::new(11.0, GROUP_H - 4.0), Sense::hover());
        ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, t.border));
    }

    /// The bar under the 3D view: the build steps (first, previous, next, last, new, play), the
    /// submodel picker, then the model's name, part count and the last message.
    pub fn bottom_bar(&mut self, ui: &mut egui::Ui) {
        let t = look::current(ui.ctx());
        egui::Panel::bottom("steps-bar")
            .frame(egui::Frame::NONE.fill(t.toolbar).stroke(Stroke::new(1.0, t.border)).inner_margin(egui::Margin::symmetric(10, 6)))
            .show_separator_line(false)
            .show(ui, |ui| {
                self.hud.status_bar = true;
                self.selection_status(ui);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(egui::RichText::new(crate::i18n::t("Steps")).strong().color(t.text));
                    let n = self.step_count();
                    let nav = |ui: &mut egui::Ui, text: &str, tip: &str| ui.add(egui::Button::new(text).min_size(Vec2::new(28.0, 24.0))).on_hover_text(tip).clicked();
                    if nav(ui, "|<", "First step") {
                        self.all_steps = false;
                        self.step = 0;
                        self.mesh_dirty = true;
                    }
                    if nav(ui, "<", "Previous step") {
                        if self.all_steps {
                            self.step = n - 1;
                        }
                        self.all_steps = false;
                        self.step = self.step.saturating_sub(1);
                        self.mesh_dirty = true;
                    }
                    ui.label(if self.all_steps && self.mode == Mode::Build { format!("{} ({n})", crate::i18n::t("All steps")) } else { format!("{} {} / {}", crate::i18n::t("Step"), self.step + 1, n.max(self.step + 1)) });
                    if nav(ui, ">", "Next step") {
                        self.all_steps = false;
                        self.step = (self.step + 1).min(n.max(self.step + 1) - 1);
                        self.mesh_dirty = true;
                    }
                    if nav(ui, ">|", "Last step") {
                        self.all_steps = false;
                        self.step = n - 1;
                        self.mesh_dirty = true;
                    }
                    if self.mode == Mode::Build && ui.button(crate::i18n::t("+ New step")).clicked() {
                        self.new_step();
                    }
                    self.play_button(ui);
                    let subs = self.doc.submodels();
                    if subs.len() > 1 {
                        ui.separator();
                        let cur = subs[self.model.min(subs.len() - 1)].name.clone();
                        let mut pick = None;
                        egui::ComboBox::from_id_salt("submodel").selected_text(format!("{}: {cur}", crate::i18n::t("Model"))).show_ui(ui, |ui| {
                            for (k, s) in subs.iter().enumerate() {
                                if ui.selectable_label(k == self.model, if s.name.is_empty() { "(main)" } else { &s.name }).clicked() {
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
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let parts = format!("{} {}", self.instances.len(), crate::i18n::t("parts"));
                        ui.label(egui::RichText::new(parts).color(t.text_dim));
                        ui.separator();
                        ui.add(egui::Label::new(egui::RichText::new(&self.status).color(t.text_dim)).truncate());
                    });
                });
            });
    }

    /// Frame of a side panel: the 3D view's colour around a rounded card, so the card floats.
    pub fn float_frame(ctx: &egui::Context) -> egui::Frame {
        egui::Frame::NONE.fill(look::current(ctx).viewport).inner_margin(egui::Margin { left: 8, right: 8, top: 8, bottom: 8 })
    }

    /// The rounded card inside a floating panel; it fills the panel.
    pub fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
        let t = look::current(ui.ctx());
        let size = ui.available_size();
        egui::Frame::NONE.fill(t.panel).stroke(Stroke::new(1.0, t.border)).corner_radius(10).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.set_min_size(size - Vec2::splat(18.0));
            ui.set_max_size(size - Vec2::splat(18.0));
            add(ui);
        });
    }

    /// Widgets floating over the 3D view: the view toolbar at the bottom centre and the axis
    /// compass at the top right. `rect` is the view's rectangle.
    pub fn view_widgets(&mut self, ctx: &egui::Context, rect: Rect) {
        let t = look::current(ctx);
        let ground = self.view.ground;
        let ortho = self.cam.ortho;
        // The view toolbar.
        let w = VIEW_BAR_W;
        let at = Pos2::new(rect.center().x - w / 2.0, rect.bottom() - 52.0);
        egui::Area::new(egui::Id::NULL.with("view-toolbar")).order(egui::Order::Background).fixed_pos(at).show(ctx, |ui| {
            egui::Frame::NONE.fill(t.panel.gamma_multiply(0.96)).stroke(Stroke::new(1.0, t.border)).corner_radius(14).inner_margin(egui::Margin::symmetric(8, 4)).shadow(egui::epaint::Shadow { offset: [0, 3], blur: 12, spread: 0, color: Color32::from_black_alpha(70) }).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let mut run: Option<&str> = None;
                    let btn = |ui: &mut egui::Ui, icon: Icon, on: bool, tip: &str| -> egui::Response {
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
                        if on {
                            ui.painter().rect_filled(r, 8.0, t.accent_soft);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(r, 8.0, t.hover);
                        }
                        paint_icon(ui.painter(), r, icon, if on { t.selected_ink } else { t.text });
                        resp.on_hover_text(tip)
                    };
                    if btn(ui, Icon::Fit, false, "Zoom to fit (F)").clicked() {
                        run = Some("HandleZoomToFit");
                    }
                    if btn(ui, Icon::Home, false, "Isometric view").clicked() {
                        self.set_view(crate::features::ViewPreset::Iso);
                    }
                    let views = btn(ui, Icon::Cube, false, "Standard views");
                    egui::Popup::menu(&views).show(|ui| {
                        for v in crate::features::ViewPreset::ALL {
                            if ui.button(format!("{v:?}")).clicked() {
                                self.set_view(v);
                                ui.close();
                            }
                        }
                    });
                    if btn(ui, Icon::Perspective, !ortho, "Perspective / orthographic").clicked() {
                        run = Some("HandlePerspective");
                    }
                    if btn(ui, Icon::Ground, ground, "Show or hide the ground grid").clicked() {
                        run = Some(if ground { "HandleHideGround" } else { "HandleShowGround" });
                    }
                    if let Some(h) = run {
                        self.run_command(ui.ctx(), h);
                    }
                });
            });
        });
        let (look, turn) = compass(ctx, rect.right_top() + Vec2::new(-56.0, 62.0), &self.cam);
        if let Some(v) = look {
            self.set_view(v);
        }
        if turn != Vec2::ZERO {
            self.orbit(turn.x, turn.y);
        }
    }

    fn small_label(&self, it: &It) -> String {
        match it {
            Cmd(h, short) => {
                let c = command(h);
                let l = if short.is_empty() { c.map_or(*h, |c| c.label) } else { short };
                crate::i18n::t(l).trim_end_matches('…').to_string()
            }
            // Just the value: the tooltip names what it is, and the ribbon stays narrow.
            SelectMode => crate::i18n::t(self.tools.select_mode.label()).to_string(),
            GridSize => crate::i18n::t(self.tools.grid.label().split(" (").next().unwrap_or("")).to_string(),
            Orientation => crate::i18n::t("Camera orientation").to_string(),
            _ => String::new(),
        }
    }

    fn small_item(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, it: &It, label: &str, w: f32) {
        match it {
            Cmd(h, _) => {
                let enabled = self.cmd_enabled(h);
                let tip = command(h).map_or("", |c| c.note);
                // The long label is the tooltip when the button shows a short one.
                let full = command(h).map_or("", |c| c.label);
                let tip = if tip.is_empty() { full.to_string() } else { format!("{full}\n{tip}") };
                if small_button(ui, label, w, enabled, &tip).clicked() {
                    self.run_command(ctx, h);
                }
            }
            SelectMode => {
                let r = small_menu_button(ui, label, w, "Select mode: how a click picks parts");
                egui::Popup::menu(&r).show(|ui| {
                    for m in SelectMode::ALL {
                        ui.selectable_value(&mut self.tools.select_mode, m, crate::i18n::t(m.label()));
                    }
                });
            }
            GridSize => {
                let r = small_menu_button(ui, label, w, "Grid size");
                egui::Popup::menu(&r).show(|ui| {
                    for g in GridSize::ALL {
                        ui.selectable_value(&mut self.tools.grid, g, crate::i18n::t(g.label()));
                    }
                });
            }
            Orientation => {
                let r = small_menu_button(ui, label, w, "Look at the model from a standard side");
                egui::Popup::menu(&r).show(|ui| {
                    for v in crate::features::ViewPreset::ALL {
                        if ui.button(format!("{v:?}")).clicked() {
                            self.set_view(v);
                            ui.close();
                        }
                    }
                });
            }
            _ => {}
        }
    }

    fn big_item(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, it: &It) {
        self.tools.buttons_drawn += 1;
        match it {
            Tool(tool, icon, label, tip) => {
                if big_button(ui, *icon, &crate::i18n::t(label), self.tools.tool == *tool, true, tip).clicked() {
                    self.press(it);
                }
            }
            Flag(flag, icon, label, tip) => {
                let on = match flag {
                    FlagId::Collision => self.tools.collisions_on,
                    FlagId::Snap => self.tools.snap_on,
                    FlagId::Grid => self.tools.grid_on,
                    FlagId::Gears => self.tools.gears_on,
                };
                if big_button(ui, *icon, &crate::i18n::t(label), on, true, tip).clicked() {
                    self.press(it);
                }
            }
            Big(h, icon, label) => {
                let enabled = self.cmd_enabled(h);
                if big_button(ui, *icon, &crate::i18n::t(label), false, enabled, command(h).map_or("", |c| c.label)).clicked() {
                    self.run_command(ctx, h);
                }
            }
            Render => {
                if big_button(ui, Icon::Render, &crate::i18n::t("Render"), self.photo.ui.open, true, "Render: open the render window (photo-real pictures and animations)").clicked() {
                    self.press(it);
                }
            }
            _ => {}
        }
    }

    /// What a click on a tool, a switch or Render does.
    fn press(&mut self, it: &It) {
        match it {
            Tool(tool, ..) => self.set_tool(*tool),
            Flag(FlagId::Collision, ..) => {
                self.tools.collisions_on = !self.tools.collisions_on;
                self.mesh_dirty = true;
            }
            Flag(FlagId::Snap, ..) => self.tools.snap_on = !self.tools.snap_on,
            Flag(FlagId::Grid, ..) => self.tools.grid_on = !self.tools.grid_on,
            Flag(FlagId::Gears, ..) => {
                self.tools.gears_on = !self.tools.gears_on;
                self.mesh_dirty = true;
            }
            Render => self.open_render_window(),
            _ => {}
        }
    }
}

/// What a result of the command search does: runs a command or presses a button of the ribbon.
#[derive(Clone, Copy)]
enum Act {
    Run(&'static str),
    Press(&'static It),
}

/// A result of the command search; `place` is its menu or tab.
struct Hit {
    act: Act,
    label: &'static str,
    place: String,
    enabled: bool,
}

/// The ribbon's buttons that are no commands (tools, switches, Render) with `q` (lower case) in their name.
fn found_buttons(q: &str) -> Vec<Hit> {
    let items = BUILD.iter().flat_map(|tab| tab.groups.iter().flat_map(|g| g.items).map(move |it| (it, tab.name)));
    let named = items.filter_map(|(it, tab)| match it {
        Tool(_, _, label, _) | Flag(_, _, label, _) => Some((it, *label, tab)),
        Render => Some((it, "Render", tab)),
        _ => None,
    });
    let hits = named.filter(|(_, label, _)| crate::i18n::t(label).to_lowercase().contains(q));
    hits.map(|(it, label, tab)| Hit { act: Act::Press(it), label, place: crate::i18n::t(tab).to_string(), enabled: true }).collect()
}

/// The command search's box with its list under it, which shows what `hits` finds for the text. Returns
/// the result that was clicked, or with Enter the first one.
fn search_box(ui: &mut egui::Ui, t: &look::Tokens, text: &mut String, open: &mut bool, focus: bool, hits: impl FnOnce(&str) -> Vec<Hit>) -> Option<Act> {
    let ctx = ui.ctx().clone();
    let id = egui::Id::NULL.with("command-search");
    let list = id.with("list");
    let resp = ui.add(egui::TextEdit::singleline(text).id(id).desired_width(210.0).hint_text(crate::i18n::t("Search commands")).margin(egui::Margin::symmetric(8, 5)));
    if focus {
        resp.request_focus();
    }
    let q = text.trim().to_lowercase();
    // A press on the list, like Enter, takes the focus from the box before it counts.
    let on_list = *open && ctx.input(|i| i.pointer.latest_pos()).is_some_and(|p| ctx.memory(|m| m.area_rect(list)).is_some_and(|r| r.contains(p)));
    let enter = resp.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter));
    let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if escape && (*open || resp.lost_focus()) {
        text.clear();
    }
    *open = !q.is_empty() && !escape && !enter && (resp.has_focus() || on_list);
    if q.is_empty() || !*open && !enter {
        return None;
    }
    let hits = hits(&q);
    let mut chosen = hits.iter().find(|h| enter && h.enabled).map(|h| h.act);
    if *open {
        egui::Area::new(list).order(egui::Order::Foreground).fixed_pos(resp.rect.right_bottom() + Vec2::new(-330.0 - 16.0, 4.0)).show(&ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(330.0);
                if hits.is_empty() {
                    ui.label(egui::RichText::new(crate::i18n::t("No command found")).color(t.text_dim));
                }
                for h in &hits {
                    let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), if h.enabled { Sense::click() } else { Sense::hover() });
                    if r.hovered() && h.enabled {
                        ui.painter().rect_filled(rect, 5.0, t.hover);
                    }
                    let ink = if h.enabled { t.text } else { t.text_dim };
                    ui.painter().text(Pos2::new(rect.left() + 8.0, rect.center().y), Align2::LEFT_CENTER, crate::i18n::t(h.label), FontId::proportional(13.0), ink);
                    ui.painter().text(Pos2::new(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, &h.place, FontId::proportional(11.0), t.text_dim);
                    if r.clicked() && h.enabled {
                        chosen = Some(h.act);
                    }
                }
            });
        });
    }
    if chosen.is_some() {
        text.clear();
        *open = false;
    }
    chosen
}

/// A row that may be wider than the window: the mouse wheel moves it, and an arrow at each end
/// where there is more shows it and moves it too.
fn sideways(ui: &mut egui::Ui, t: &look::Tokens, add: impl FnOnce(&mut egui::Ui)) {
    ui.style_mut().always_scroll_the_only_direction = true;
    let mut row = egui::ScrollArea::horizontal().id_salt("ribbon-scroll").auto_shrink([false, true]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded);
    // Where an arrow sent it.
    let to = ui.id().with("ribbon-to");
    if let Some(x) = ui.data_mut(|d| d.remove_temp::<f32>(to)) {
        row = row.horizontal_scroll_offset(x);
    }
    let out = row.show(ui, add);
    let (seen, at) = (out.inner_rect, out.state.clamped_offset().x);
    let far = out.content_size.x - seen.width();
    for (way, more) in [(-1.0, at > 1.0), (1.0, at < far - 1.0)] {
        if !more {
            continue;
        }
        let x = if way < 0.0 { seen.left() } else { seen.right() - ARROW_W };
        let rect = Rect::from_min_size(Pos2::new(x, seen.top()), Vec2::new(ARROW_W, seen.height()));
        let r = ui.interact(rect, ui.id().with(("ribbon-arrow", way > 0.0)), Sense::click());
        ui.painter().rect_filled(rect, 4.0, if r.hovered() { t.hover } else { t.panel_header });
        let (c, d) = (rect.center(), 4.0 * way);
        ui.painter().add(egui::Shape::convex_polygon(vec![c + Vec2::new(-d * 0.6, -5.0), c + Vec2::new(d * 0.9, 0.0), c + Vec2::new(-d * 0.6, 5.0)], t.text, Stroke::NONE));
        if r.clicked() {
            let x = (at + way * seen.width() * 0.7).clamp(0.0, far);
            ui.data_mut(|d| d.insert_temp(to, x));
            ui.ctx().request_repaint();
        }
    }
}
/// Width of the arrows at the ends of a ribbon that is wider than the window.
const ARROW_W: f32 = 18.0;

/// The ends of the compass's axes: name, direction (LDraw's y points down) and the view from
/// there. The opposite end of `k` is `(k + 3) % 6`.
const AXIS_ENDS: [(&str, glam::Vec3, ViewPreset); 6] = [
    ("X", glam::Vec3::X, ViewPreset::Right),
    ("Y", glam::Vec3::NEG_Y, ViewPreset::Top),
    ("Z", glam::Vec3::Z, ViewPreset::Back),
    ("-X", glam::Vec3::NEG_X, ViewPreset::Left),
    ("-Y", glam::Vec3::Y, ViewPreset::Bottom),
    ("-Z", glam::Vec3::NEG_Z, ViewPreset::Front),
];
/// Length of the compass's axes in points; its disc is 16 points larger.
const COMPASS_LEN: f32 = 40.0;

/// Where the axis ends are around `centre`, back to front: (how much it faces the viewer, place,
/// index in AXIS_ENDS). Only the camera's turn counts, not its distance or the perspective.
fn compass_ends(cam: &Camera, centre: Pos2) -> [(f32, Pos2, usize); 6] {
    let to_eye = cam.dir();
    let right = glam::Vec3::NEG_Y.cross(to_eye).normalize_or_zero();
    let up = to_eye.cross(right);
    let mut ends = std::array::from_fn(|k| {
        let d = AXIS_ENDS[k].1;
        (to_eye.dot(d), centre + Vec2::new(right.dot(d), -up.dot(d)) * COMPASS_LEN, k)
    });
    ends.sort_by(|a, b| a.0.total_cmp(&b.0));
    ends
}

/// The axis end at `p`: the front one of those drawn there, or else the nearest one close by.
fn compass_pick(ends: &[(f32, Pos2, usize); 6], p: Pos2) -> Option<(f32, usize)> {
    let near = |e: &&(f32, Pos2, usize)| e.1.distance(p);
    let drawn = ends.iter().rev().find(|e| near(e) <= 10.0);
    drawn.or_else(|| ends.iter().filter(|e| near(e) <= 16.0).min_by(|a, b| near(a).total_cmp(&near(b)))).map(|e| (e.0, e.2))
}

/// The compass: every axis as a coloured ball, its negative end as a ring. A click on an end
/// looks along it (from the other side if the view is already there), a drag anywhere on the
/// disc orbits. Returns the view to turn to and the orbit drag.
fn compass(ctx: &egui::Context, centre: Pos2, cam: &Camera) -> (Option<ViewPreset>, Vec2) {
    let t = look::current(ctx);
    let ends = compass_ends(cam, centre);
    let size = Vec2::splat(2.0 * (COMPASS_LEN + 16.0));
    egui::Area::new(egui::Id::NULL.with("compass")).order(egui::Order::Background).fixed_pos(centre - size / 2.0).show(ctx, |ui| {
        let (_, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let over = resp.hover_pos().and_then(|p| compass_pick(&ends, p));
        let paint = ui.painter();
        paint.circle_filled(centre, COMPASS_LEN + 14.0, t.panel.gamma_multiply(if resp.hovered() { 0.85 } else { 0.55 }));
        for (_, at, k) in ends {
            let (name, col) = (AXIS_ENDS[k].0, AXIS_COLOURS[k % 3]);
            let lit = over.is_some_and(|o| o.1 == k);
            if k < 3 {
                paint.line_segment([centre, at], Stroke::new(2.0, col.gamma_multiply(0.8)));
            }
            if k < 3 || lit {
                paint.circle_filled(at, 10.0, if lit { col } else { col.gamma_multiply(0.9) });
                paint.text(at, Align2::CENTER_CENTER, name, FontId::proportional(11.0), Color32::from_rgb(20, 24, 30));
            } else {
                paint.circle(at, 7.0, t.panel, Stroke::new(1.5, col.gamma_multiply(0.7)));
            }
        }
        let clicked = if resp.clicked() { resp.interact_pointer_pos().and_then(|p| compass_pick(&ends, p)) } else { None };
        let turn = if resp.dragged_by(egui::PointerButton::Primary) || resp.dragged_by(egui::PointerButton::Secondary) { resp.drag_delta() } else { Vec2::ZERO };
        resp.on_hover_text_at_pointer(match over {
            Some((_, k)) => format!("Look along {}", AXIS_ENDS[k].0),
            None => "Drag to turn the view".to_string(),
        });
        (clicked.map(|(facing, k)| AXIS_ENDS[if facing > 0.999 { (k + 3) % 6 } else { k }].2), turn)
    }).inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Status;

    /// Nothing was lost in the move to a ribbon: every command that isn't in the File or Help
    /// menu, the app bar or BrickLink's online list sits in a ribbon group.
    #[test]
    fn every_command_has_a_place() {
        let placed = ribbon_handlers();
        for c in COMMANDS.iter().filter(|c| !outside_the_ribbon(c) && c.status != Status::Online) {
            assert!(placed.contains(&c.handler) || matches!(c.handler, "HandleEditSubmodelOrAssemblyOrFlexiblePart" | "HandleReturnToUpperModel" | "HandleAddReferenceImageFromFile" | "HandleInstMaker2"), "{} ({}) is not in the ribbon", c.label, c.handler);
        }
        for h in &placed {
            assert!(command(h).is_some(), "{h} is not a command");
        }
    }

    /// The command search finds the buttons too, Movement for one, in English and in Greek.
    #[test]
    fn the_search_finds_every_button() {
        for it in BUILD.iter().flat_map(|t| t.groups).flat_map(|g| g.items) {
            let (Tool(_, _, label, _) | Flag(_, _, label, _)) = it else { continue };
            assert!(found_buttons(&crate::i18n::t(label).to_lowercase()).iter().any(|b| b.label == *label), "{label}");
        }
        assert_eq!(found_buttons("movem").iter().map(|b| b.label).collect::<Vec<_>>(), ["Movement"]);
        assert_eq!(found_buttons("render").len(), 1);
        assert!(found_buttons("no such thing").is_empty());
    }

    /// A result of the command search is chosen by a click, or the first one that can be used by Enter.
    #[test]
    fn the_search_does_what_you_choose() {
        let t = look::tokens(true);
        let hit = |label, enabled| Hit { act: Act::Run(label), label, place: "View".into(), enabled };
        let mouse = |x: f32, y: f32| {
            let button = |pressed| egui::Event::PointerButton { pos: Pos2::new(x, y), button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            [Some(egui::Event::PointerMoved(Pos2::new(x, y))), None, Some(button(true)), None, Some(button(false)), None]
        };
        let key = |key| [Some(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }), None];
        // Types "zoom", then does `then`: what was chosen, the text left and whether the list still shows.
        let run = |then: Vec<Option<egui::Event>>| {
            let (ctx, mut text, mut open, mut chosen) = (egui::Context::default(), String::new(), false, None);
            for (n, e) in [None, None, Some(egui::Event::Text("zoom".into())), None, None].into_iter().chain(then).enumerate() {
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(400.0))), time: Some(n as f64 / 60.0), events: e.into_iter().collect(), focused: true, ..Default::default() };
                let out = ctx.run_ui(input, |ui| {
                    ui.add_space(20.0);
                    ui.horizontal(|ui| {
                        ui.add_space(170.0);
                        let hits = |q: &str| if q == "zoom" { vec![hit("Grey", false), hit("First", true), hit("Second", true)] } else { vec![] };
                        if let Some(Act::Run(h)) = search_box(ui, &t, &mut text, &mut open, n == 0, hits) {
                            assert!(chosen.replace(h).is_none(), "only once");
                        }
                    });
                });
                out.drop_without_applying_deltas();
            }
            (chosen, text, open)
        };
        assert_eq!(run(vec![]), (None, "zoom".into(), true));
        let at = |row: f32| mouse(200.0, 20.0 + 26.0 + 4.0 + 7.0 + 29.0 * row + 13.0).to_vec();
        assert_eq!(run(at(1.0)), (Some("First"), "".into(), false));
        assert_eq!(run(at(2.0)), (Some("Second"), "".into(), false));
        assert_eq!(run(at(0.0)).0, None, "a grey one does nothing");
        assert_eq!(run(key(egui::Key::Enter).to_vec()), (Some("First"), "".into(), false));
        assert_eq!(run(key(egui::Key::Escape).to_vec()), (None, "".into(), false));
        assert_eq!(run(mouse(20.0, 380.0).to_vec()), (None, "zoom".into(), false), "a click elsewhere closes the list");
    }

    /// In a narrow window the wheel and the arrows bring every button of the ribbon into view.
    #[test]
    fn a_ribbon_wider_than_the_window_moves_sideways() {
        let ctx = egui::Context::default();
        let t = look::tokens(true);
        let mut n = 0;
        // Where the row of 1000 points starts in a window of 400, after `events`, one a frame.
        let mut left = |events: Vec<egui::Event>| {
            let mut x = 0.0;
            for e in events.into_iter().map(Some).chain((0..30).map(|_| None)) {
                n += 1;
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(400.0))), time: Some(n as f64 / 60.0), events: e.into_iter().collect(), ..Default::default() };
                let out = ctx.run_ui(input, |ui| sideways(ui, &t, |ui| x = ui.allocate_exact_size(Vec2::new(1000.0, 60.0), Sense::click()).0.left()));
                out.drop_without_applying_deltas();
            }
            x
        };
        let click = |x: f32| {
            let button = |pressed| egui::Event::PointerButton { pos: Pos2::new(x, 30.0), button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            vec![egui::Event::PointerMoved(Pos2::new(x, 30.0)), button(true), button(false)]
        };
        let start = left(vec![]);
        assert_eq!(left(click(5.0)), start, "no arrow where there is no more");
        let once = left(click(390.0));
        assert!(once < start - 200.0, "the right arrow moves it: {start} to {once}");
        left(click(390.0));
        let end = left(click(390.0));
        assert!((start - end - 600.0).abs() < 20.0, "to its end: {start} to {end}");
        assert_eq!(left(click(390.0)), end, "and no further");
        assert!(left(click(10.0)) > end + 200.0, "the left arrow moves it back");
        let before = left(vec![]);
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -80.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: egui::Modifiers::NONE };
        assert!(left(vec![egui::Event::PointerMoved(Pos2::new(200.0, 30.0)), wheel]) < before - 40.0, "the wheel moves it");
    }

    /// Moves the mouse to `from`, presses, moves by `drag` and lets go, one event a frame as in
    /// the window, with the 3D view under the compass. Returns what the compass and the view got.
    fn mouse(cam: &Camera, from: Pos2, drag: Vec2) -> (Option<ViewPreset>, Vec2, bool) {
        let ctx = egui::Context::default();
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let to = from + drag;
        let events = [None, None, Some(egui::Event::PointerMoved(from)), None, Some(button(from, true)), Some(egui::Event::PointerMoved(to)), None, Some(button(to, false)), None];
        let (mut look, mut turn, mut view) = (None, Vec2::ZERO, false);
        for (n, e) in events.into_iter().enumerate() {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(400.0))), time: Some(n as f64 / 60.0), events: e.into_iter().collect(), ..Default::default() };
            let out = ctx.run_ui(input, |ui| {
                let r = ui.allocate_rect(ui.max_rect(), Sense::click_and_drag());
                view |= r.clicked() || r.dragged();
                let (l, d) = compass(ui.ctx(), CENTRE, cam);
                look = look.or(l);
                turn += d;
            });
            out.drop_without_applying_deltas();
        }
        (look, turn, view)
    }
    const CENTRE: Pos2 = Pos2::new(300.0, 100.0);

    #[test]
    fn every_end_of_the_compass_looks_along_its_axis() {
        // A far camera too: the balls used to shrink together for a large model.
        for dist in [500.0, 20000.0] {
            let cam = Camera { dist, ..Default::default() };
            for (_, at, k) in compass_ends(&cam, CENTRE) {
                let (name, dir, view) = AXIS_ENDS[k];
                assert_eq!(mouse(&cam, at, Vec2::ZERO), (Some(view), Vec2::ZERO, false), "{name}");
                // A hand that shakes a little, and a click just beside the ball.
                assert_eq!(mouse(&cam, at, Vec2::new(3.0, 2.0)).0, Some(view), "{name}");
                let (yaw, pitch) = view.angles();
                let there = Camera { yaw, pitch, ..cam };
                assert!(there.dir().dot(dir) > 0.999, "{name} is looked at from its own side");
                // The view is there already: the same ball, now in the middle, turns to the back.
                assert_eq!(mouse(&there, CENTRE, Vec2::ZERO).0, Some(AXIS_ENDS[(k + 3) % 6].2), "{name}");
            }
        }
    }

    #[test]
    fn dragging_the_compass_turns_the_view_and_its_empty_part_does_nothing() {
        let cam = Camera::default();
        let empty = CENTRE + Vec2::new(-38.0, -38.0);
        assert_eq!(mouse(&cam, empty, Vec2::ZERO), (None, Vec2::ZERO, false));
        for (_, at, _) in compass_ends(&cam, CENTRE) {
            assert_eq!(mouse(&cam, at, Vec2::new(30.0, 12.0)), (None, Vec2::new(30.0, 12.0), false));
        }
    }
}
