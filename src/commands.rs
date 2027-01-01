//! Every command of the original, read from its code (the `MenuHandler` and `Ins_MenuHandler`
//! classes in Studio), and BrickCraft's File and Help menus, ribbon and command search built from that list.
//! The original's menu order was File, Edit, Model, View, Tool, BrickLink, Help. Commands BrickCraft can't do yet show
//! greyed out with the reason, so nothing is silently missing.

use crate::ldraw::*;
use crate::{load_settings, save_settings, spawn_scan, apply_theme, App, Mode, Next};
use eframe::egui;
use glam::{Mat4, Vec3};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    /// Works like the original.
    Done,
    /// Works, in a simpler form (the note says how).
    Partial,
    /// Not in BrickCraft yet.
    #[allow(dead_code)] // every command is in now; kept for new rows
    NotYet,
    /// Needs an online account or sends data to an outside service: left out for good (the
    /// owner's choice, 2026-12-02), so it is not shown in the menus.
    Online,
}

pub struct Cmd {
    /// Top menu, or "Menu/Submenu".
    pub menu: &'static str,
    pub label: &'static str,
    /// The original's handler name ("-" = separator, "bc:" = a BrickCraft extra).
    pub handler: &'static str,
    pub key: &'static str,
    pub status: Status,
    pub note: &'static str,
}

/// Finished commands that need the window, with the MCP tool that does the same job instead
/// ("window" when it is only about the window: dialogs, panels, help).
pub const WINDOW_ONLY: &[(&str, &str)] = &[
    ("bc:SetPalette", "add_set_palette"),
    ("HandleOpen", "open_model"),
    ("HandleOpenIO", "open_model"),
    ("HandleOpenLDraw", "open_model"),
    ("HandleSaveModel", "save_model"),
    ("HandleSaveAsModel", "save_model"),
    ("HandleImportModel", "import_model"),
    ("bc:ImportSubmodel", "import_model"),
    ("HandleImportMosaic", "window"),
    ("HandleImport3DModel", "import_3d_model"),
    ("HandleExportAsMosick", "export"),
    ("HandleDebugInfo", "window"),
    ("HandleStartTutorial", "tutorial"),
    ("HandleExportAsLDraw", "export"),
    ("HandleExportAsCollada", "export"),
    ("HandleExportAsPovRay", "export"),
    ("HandleExportAsObj", "export"),
    ("HandleExportAsCSV", "export"),
    ("HandleExportAsWantedListXML", "export"),
    ("bc:ExportStl", "export"),
    ("bc:ExportPdf", "export"),
    ("bc:ImportExchange", "exchange_import"),
    ("bc:Bundles", "bundles"),
    ("bc:ExportExchange", "exchange_export"),
    ("HandleRenderImage_Eyesight", "render_view"),
    ("HandleModelInfo", "model_info"),
    ("HandleExit", "window"),
    ("HandlePreferences", "window"),
    ("bc:MCP", "window"),
    ("bc:Chat", "window"),
    ("bc:Update", "window"),
    ("HandleHideGround", "window"),
    ("HandleShowGround", "window"),
    ("HandleHideAllPanels", "window"),
    ("HandleShowAllPanels", "window"),
    ("HandleShowHideSidePanelPanels", "window"),
    ("HandleExpandBuildingPalette", "window"),
    ("HandleCollapseBuildingPalette", "window"),
    ("HandleEnterFullScreen", "window"),
    ("HandleExitFullScreen", "window"),
    ("bc:QuickBlock", "window"),
    ("bc:Combine", "window"),
    ("HandleHelp", "window"),
    ("HandleAnalyticsTrackingConsent", "window"),
    ("HandleAboutStudio", "window"),
    ("HandleToggleNavigatorPanel", "page_list"),
    ("HandleWelcomeToStudio", "open_model"),
    ("HandleAddReferenceImage", "add_reference_image"),
    ("HandleAddViewport", "render_view"),
    ("HandleOpenLDD", "open_model"),
    ("HandleExportAsLxf", "export"),
    ("HandleAddSelectedBricksToFolder", "palette_folder_add"),
    ("HandleExpandOrCollapseAllBuckets", "window"),
    ("HandleSetRecentWidget", "recent_parts"),
    ("HandleDeleteViewport", "render_view"),
    ("HandleAddReferenceImageFromFile", "add_reference_image"),
    ("HandleToggleInspectorPanel", "page_list"),
    ("HandleSetCameraOrientation", "render_view"),
    ("bc:OpenRecent", "open_model"),
];

const fn c(menu: &'static str, label: &'static str, handler: &'static str, key: &'static str, status: Status, note: &'static str) -> Cmd {
    Cmd { menu, label, handler, key, status, note }
}
const fn sep(menu: &'static str) -> Cmd {
    c(menu, "", "-", "", Status::Done, "")
}

use Status::*;

#[cfg(test)]
pub const MENUS: [&str; 8] = ["File", "Edit", "Model", "View", "Tool", "BrickLink", "Help", "AI Assist"];

pub const COMMANDS: &[Cmd] = &[
    // ---- File
    c("File", "New", "HandleNew", "Ctrl+N", Done, ""),
    c("File", "Open…", "HandleOpen", "Ctrl+O", Done, "Opens .io, .ldr, .mpd and .dat models"),
    c("File", "Open Recent", "bc:OpenRecent", "", Done, ""),
    c("File/Open as", ".io model…", "HandleOpenIO", "", Done, ""),
    c("File/Open as", "LDraw model (.ldr, .mpd)…", "HandleOpenLDraw", "", Done, ""),
    c("File", "Save", "HandleSaveModel", "Ctrl+S", Done, ""),
    c("File", "Save As…", "HandleSaveAsModel", "", Done, ""),
    sep("File"),
    c("File/Import", "LDD model (.lxf, .lxfml)…", "HandleOpenLDD", "", Done, "Uses LDD's part table (ldraw.xml) from the Studio or LDD install; 96% of parts land where Studio puts them"),
    c("File/Import", "Model as a submodel…", "bc:ImportSubmodel", "", Done, "Puts another model (.io, .ldr, .mpd) beside this one as one piece, with its steps and its own submodels"),
    c("File/Import", "Model as loose parts…", "HandleImportModel", "", Done, "Adds the parts of another model at the current step; one with submodels comes in as a submodel"),
    c("File/Import", "3D model (OBJ, STL) as bricks…", "HandleImport3DModel", "", Partial, "Studio's sculpture: same grid, walls, base, bricks, colours and steps; bricks are merged by BrickCraft's own rule"),
    c("File/Import", "Picture as mosaic…", "HandleImportMosaic", "", Partial, "Opens the Mosaic tool: flat mosaics from a picture"),
    c("File/Import", "Palettes and custom parts (.bcpack.json)…", "bc:ImportExchange", "", Done, "Palette folders of the same name are replaced"),
    c("File/Import", "Bundles of parts (.brick)…", "bc:Bundles", "", Done, "Sets of parts with their sockets and cables: install, update, remove or make one"),
    c("File/Import", "LEGO set by number…", "HandleImportLEGOSet", "", Online, ""),
    c("File/Export As", "LDraw (.ldr, .mpd)…", "HandleExportAsLDraw", "", Done, ""),
    c("File/Export As", "LDD (.lxf)…", "HandleExportAsLxf", "", Done, "Writes LXFML the way Studio does; submodels are flattened"),
    c("File/Export As", "Collada (.dae)…", "HandleExportAsCollada", "", Done, ""),
    c("File/Export As", "OBJ…", "HandleExportAsObj", "", Done, ""),
    c("File/Export As", "POV-Ray scene (.pov)…", "HandleExportAsPovRay", "", Partial, "Writes the scene file; render it with POV-Ray"),
    c("File/Export As", "Instructions (PDF)…", "bc:ExportPdf", "", Done, "The instruction booklet as a PDF"),
    c("File/Export As", "Mosaic…", "HandleExportAsMosick", "", Done, "Saves the model as a .mo file, which is Studio's normal model file under another name; File > Open reads .mo"),
    c("File/Export As", "Parts list (.csv)…", "HandleExportAsCSV", "", Done, ""),
    c("File/Export As", "BrickLink wanted list (.xml)…", "HandleExportAsWantedListXML", "", Done, ""),
    c("File/Export As", "3D print (.stl)…", "bc:ExportStl", "", Done, "A BrickCraft extra"),
    c("File/Export As", "Palettes and custom parts (.bcpack.json)…", "bc:ExportExchange", "", Done, "Every palette folder and custom part, for the Android companion"),
    c("File/Export As", "Sketchfab…", "HandleExportToSketchFab", "", Online, ""),
    c("File/Export As", "Sketchfab (model only)…", "ExportModelToSketchfab", "", Online, ""),
    c("File", "Render Image…", "HandleRenderImage_Eyesight", "", Done, "Photo-real path-traced render like the original's (quality Draft to Ultra, image sizes to 4K, studio / daylight / dark lighting, surroundings, colour or transparent background, floor shadow, depth of field, denoise, exposure, live progress, on the graphics card when there is one), turntable and build-step animations as GIF and PNG frames, parts that give off light (right-click > Emit Light), plus a quick PNG of the view"),
    sep("File"),
    c("File", "Exit", "HandleExit", "", Done, ""),
    // ---- Edit
    c("Edit", "Undo", "HandleUndo", "Ctrl+Z", Done, ""),
    c("Edit", "Redo", "HandleRedo", "Ctrl+Y", Done, ""),
    sep("Edit"),
    c("Edit", "Cut", "HandleCut", "Ctrl+X", Done, ""),
    c("Edit", "Copy", "HandleCopy", "Ctrl+C", Done, ""),
    c("Edit", "Paste", "HandlePaste", "Ctrl+V", Done, ""),
    c("Edit", "Delete", "HandleDelete", "Del", Done, ""),
    sep("Edit"),
    c("Edit", "Select All", "bc:SelectAll", "Ctrl+A", Done, ""),
    c("Edit", "Invert Selection", "InvertSelection", "Ctrl+I", Done, ""),
    sep("Edit"),
    c("Edit", "Settings…", "HandlePreferences", "", Done, "Every setting in one window: theme, parts library (or download the official one), Studio's folder, custom parts, updates, AI assistants, privacy"),
    // ---- Model
    c("Model", "Add Step", "HandleAddStep", "Ctrl+T", Done, ""),
    c("Model", "Remove Step", "HandleRemoveStep", "", Done, "The step's parts join the step before it"),
    c("Model", "Merge Step", "HandleMergeStep", "", Done, "The next step's parts join this step"),
    c("Model", "Flip Steps", "HandleFlipSteps", "", Partial, "Swaps this step with the next one"),
    c("Model", "Move Selection to Previous Step", "bc:StepBack", "", Done, "A BrickCraft extra"),
    c("Model", "Move Selection to Next Step", "bc:StepForward", "", Done, "A BrickCraft extra"),
    c("Model", "Remove Empty Steps", "bc:RemoveEmptySteps", "", Done, "A BrickCraft extra"),
    sep("Model"),
    c("Model", "Create into Submodel", "HandleCreateIntoSubmodel", "Ctrl+G", Done, ""),
    c("Model", "Edit Submodel", "HandleEditSubmodel", "", Done, "Opens the selected submodel for editing"),
    c("Model", "Edit Submodel, Assembly or Flexible Part", "HandleEditSubmodelOrAssemblyOrFlexiblePart", "", Partial, "Submodels only; assemblies and flexible parts are not in BrickCraft yet"),
    c("Model", "View Submodel", "HandleViewSubmodel", "", Done, ""),
    c("Model", "Release Submodel", "HandleReleaseSubmodel", "Ctrl+U", Done, ""),
    c("Model", "Unlink Submodel", "HandleUnlinkSubmodel", "", Done, "The selected copy gets its own submodel, so editing it leaves the others"),
    c("Model", "Return to Upper Model", "HandleReturnToUpperModel", "", Partial, "Goes to the main model"),
    c("Model", "Return to Main Model", "HandleReturnToMainModel", "", Done, ""),
    sep("Model"),
    c("Model", "Hide", "HandleHideOrShow", "Ctrl+L", Done, ""),
    c("Model", "Show All", "HandleShowAll", "Shift+Ctrl+L", Done, ""),
    c("Model", "Show Only Selected Bricks", "HandleShowOnlySelectedBricks", "", Done, ""),
    sep("Model"),
    c("Model", "Set as Origin", "HandleSetAsOrigin", "", Done, "Moves the model so the selection's centre is at the origin"),
    c("Model", "Drop to Workplane", "bc:DropToWorkplane", "", Done, "The selected parts fall straight down, as one piece, onto the ground where the lowest part stands"),
    c("Model", "Take Joint Apart", "bc:SplitJoint", "", Done, "The selected universal joint becomes its two halves and the cross between them: then it bends (Hinge, or Connect an end to the next axle)"),
    c("Model", "Glue Together", "bc:Glue", "", Done, "The selected parts move, turn and snap as one piece from then on, also where nothing connects them; kept in the model's file"),
    c("Model", "Unglue", "bc:Unglue", "", Done, "The selected parts move on their own again"),
    c("Model", "Chain round Gears", "bc:Chain", "", Done, "Lays a chain round the selected gears, or a track round the selected sprockets: as many links as it takes, each in its place"),
    c("Model", "Add Reference Image…", "HandleAddReferenceImage", "", Done, "Placed, sized, faded, hidden or locked in Reference images (right panel); kept in the .io like Studio's"),
    c("Model", "Add Reference Image from File…", "HandleAddReferenceImageFromFile", "", Done, "Same as Add Reference Image"),
    c("Model/Palette", "Add Selected Bricks to Palette Folder", "HandleAddSelectedBricksToFolder", "", Done, "Folders show at the top of the parts palette; right-click one to delete it"),
    c("Model/Palette", "Add Selected Bricks to Recent", "HandleAddSelectedBricksToRecent", "", Done, "Placed parts join the Recent group by themselves too"),
    c("Model/Palette", "Add Set Palette…", "bc:SetPalette", "", Done, "A LEGO set's parts as a palette by its number (Rebrickable's free lists), or a model file's parts; shown with Studio's set palettes"),
    c("Model/Palette", "Add Selected Bricks to Submodel Folder", "HandleAddSelectedBricksToSubmodelFolder", "", Done, "A palette folder named after the model being edited"),
    sep("Model"),
    c("Model", "Pick Colour from Selection", "bc:PickColour", "", Done, "A BrickCraft extra"),
    c("Model", "Replace Colour of Selection Everywhere", "bc:ReplaceColour", "", Done, "A BrickCraft extra: every part in the selection's colour gets the current colour"),
    c("Model", "Stability Test", "HandleStabilityTest", "", Done, "Detached sections, and Studio's stability test: centre of mass per connected structure against the box of the parts on its floor (green/red floor overlay), then the clutch-power test (weak joints painted 320/4/5/351, the rest Trans-Clear), on BrickCraft's own connections with weights from the person's Studio install"),
    c("Model", "Model Info…", "HandleModelInfo", "", Partial, "Part, colour and step counts, size and weight estimate"),
    // ---- View
    c("View", "Zoom In", "HandleZoomIn", "", Done, ""),
    c("View", "Zoom Out", "HandleZoomOut", "", Done, ""),
    c("View", "Zoom to Fit", "HandleZoomToFit", "F", Done, ""),
    c("View", "Zoom to Selection", "bc:ZoomSelection", "Z", Done, "A BrickCraft extra"),
    sep("View"),
    c("View", "Perspective", "HandlePerspective", "", Done, "Switches between perspective and orthographic"),
    c("View", "Camera Orientation", "HandleSetCameraOrientation", "", Done, ""),
    c("View", "Hide Ground", "HandleHideGround", "", Done, ""),
    c("View", "Show Ground", "HandleShowGround", "", Done, ""),
    c("View", "Show All Steps", "bc:AllSteps", "", Done, "A BrickCraft extra"),
    c("View", "Seams Between Bricks", "bc:Seams", "", Done, "Each brick a shade lighter or darker, so bricks that touch don't look like one block (in photo-real renders with a thin line between them); Settings (the gear at the top) > General"),
    sep("View"),
    c("View", "Add Viewport", "HandleAddViewport", "", Done, "Up to three more views beside the main one (Top, Front, Right), each with its own camera"),
    c("View", "Delete Viewport", "HandleDeleteViewport", "", Done, ""),
    sep("View"),
    c("View/Panels", "Hide All Panels", "HandleHideAllPanels", "", Done, ""),
    c("View/Panels", "Show All Panels", "HandleShowAllPanels", "", Done, ""),
    c("View/Panels", "Show / Hide Side Panel", "HandleShowHideSidePanelPanels", "", Done, ""),
    c("View/Panels", "Expand Building Palette", "HandleExpandBuildingPalette", "", Done, ""),
    c("View/Panels", "Collapse Building Palette", "HandleCollapseBuildingPalette", "", Done, ""),
    c("View/Panels", "Expand or Collapse All Buckets", "HandleExpandOrCollapseAllBuckets", "", Done, "Opens or closes every group of the parts palette"),
    c("View/Panels", "Recently Used Parts", "HandleSetRecentWidget", "", Done, "Shows or hides the Recent group of the parts palette"),
    sep("View"),
    c("View", "Enter Full Screen", "HandleEnterFullScreen", "", Done, ""),
    c("View", "Exit Full Screen", "HandleExitFullScreen", "", Done, ""),
    // ---- Tool
    c("Tool", "Instruction Maker", "HandleInstMaker", "", Done, "Page designer: pages holding several steps, step boxes moved and sized by hand, submodel callouts, text, arrows, pictures, page setup; PDF and PNG; kept in the .io's model.ins"),
    c("Tool", "Instruction Maker (new)", "HandleInstMaker2", "", Done, "Same as Instruction Maker"),
    c("Tool", "Brick Creator", "HandlePartDesigner", "", Done, ""),
    c("Tool", "Quick Block Maker…", "bc:QuickBlock", "", Done, "A BrickCraft extra"),
    c("Tool", "Combine Selection into One Part…", "bc:Combine", "", Done, "A BrickCraft extra"),
    c("Tool", "True Mirror of Selection", "bc:TrueMirror", "", Done, "A BrickCraft extra"),
    c("Tool/Instruction Maker", "Back to Building", "HandleExitInstMaker", "", Done, ""),
    c("Tool/Instruction Maker", "Navigator", "HandleToggleNavigatorPanel", "", Done, ""),
    c("Tool/Instruction Maker", "Inspector", "HandleToggleInspectorPanel", "", Done, ""),
    c("Tool/Instruction Maker", "Reset Layout", "HandleReset", "", Done, ""),
    // ---- BrickLink (online)
    c("BrickLink", "Log In…", "HandleLogIn", "", Online, ""),
    c("BrickLink", "Log Out", "HandleLogOut", "", Online, ""),
    c("BrickLink", "Upload to My Models…", "ShowUploadToMyModelsDialog", "", Online, ""),
    c("BrickLink", "Upload to My Space…", "_HandleUploadToMySpace", "", Online, ""),
    c("BrickLink", "Go to My Baseplate", "HandleGotoMyBaseplate", "", Online, ""),
    c("BrickLink", "Upload to My Baseplate", "HandleUploadToMyBaseplate", "", Online, ""),
    c("BrickLink", "Build Together…", "HandleBuildTogether", "", Online, ""),
    c("BrickLink", "Add to Wanted List…", "HandleAddToWantedList", "", Online, ""),
    c("BrickLink", "Request Missing Parts…", "HandleRequestMissingParts", "", Online, ""),
    // ---- Help
    c("Help", "Welcome to BrickCraft", "HandleWelcomeToStudio", "", Done, "New, open, the example and recent files with their pictures and part counts"),
    c("Help", "Start Tutorial", "HandleStartTutorial", "", Done, "A guided tour: camera, picking, turning, placing, search, several parts at once, colour and the Hinge tool while building a small snail; your model is put aside and comes back"),
    c("Help", "Open Example Model", "bc:OpenExample", "", Done, "The example house"),
    c("Help", "Open Example Car", "bc:ExampleCar", "", Done, "A small car with a motor, to drive in Play"),
    c("Help", "Controls", "HandleHelp", "", Partial, "The keys and mouse controls; there is no online help"),
    sep("Help"),
    c("AI Assist", "AI Assistant Chat…", "bc:Chat", "", Done, "Chat with an AI found on this computer (Claude Code, Ollama, LM Studio); it uses BrickCraft's tools to build and edit"),
    c("AI Assist", "Connect AI Assistants (MCP)…", "bc:MCP", "", Done, "Start BrickCraft's MCP server in this window and copy the setup for opencode, Claude Code or Claude Desktop"),
    c("Help", "Check for Updates…", "bc:Update", "", Done, "Looks for a newer BrickCraft on GitHub, shows what changed, installs it and restarts; can check at start and install by itself"),
    c("Help", "User Forum", "HandleUserForum", "", Online, ""),
    c("Help", "Submit Feedback", "HandleSubmitFeedback", "", Online, ""),
    // In Settings > Privacy (the menu leaves it out).
    c("Help", "Privacy: Data Collection", "HandleAnalyticsTrackingConsent", "", Done, "BrickCraft collects and sends nothing: Settings > Privacy"),
    sep("Help"),
    c("Help", "Debug Info", "HandleDebugInfo", "", Done, "Version, branch and commit as in Studio, plus the parts folders in use"),
    c("Help", "About BrickCraft", "HandleAboutStudio", "", Done, ""),
];

/// The original's user-facing command handlers (Studio MenuHandler / Ins_MenuHandler):
/// every one must have a row above.
#[allow(dead_code)] // read by the test below
pub const STUDIO_HANDLERS: &[&str] = &[
    "HandleAboutStudio", "HandleAddReferenceImage", "HandleAddReferenceImageFromFile", "HandleAddSelectedBricksToFolder",
    "HandleAddSelectedBricksToRecent", "HandleAddSelectedBricksToSubmodelFolder", "HandleAddStep", "HandleAddToWantedList",
    "HandleAddViewport", "HandleAnalyticsTrackingConsent", "HandleBuildTogether", "HandleCollapseBuildingPalette", "HandleCopy",
    "HandleCreateIntoSubmodel", "HandleCut", "HandleDebugInfo", "HandleDelete", "HandleDeleteViewport", "HandleEditSubmodel",
    "HandleEditSubmodelOrAssemblyOrFlexiblePart", "HandleEnterFullScreen", "HandleExit", "HandleExitFullScreen",
    "HandleExpandBuildingPalette", "HandleExpandOrCollapseAllBuckets", "HandleExportAsCSV", "HandleExportAsCollada",
    "HandleExportAsLDraw", "HandleExportAsLxf", "HandleExportAsMosick", "HandleExportAsObj", "HandleExportAsPovRay",
    "HandleExportAsWantedListXML", "HandleExportToSketchFab", "HandleFlipSteps", "HandleGotoMyBaseplate", "HandleHelp",
    "HandleHideAllPanels", "HandleHideGround", "HandleHideOrShow", "HandleImport3DModel", "HandleImportLEGOSet",
    "HandleImportModel", "HandleImportMosaic", "HandleInstMaker", "HandleInstMaker2", "HandleLogIn", "HandleLogOut",
    "HandleMergeStep", "HandleModelInfo", "HandleNew", "HandleOpen", "HandleOpenIO", "HandleOpenLDD", "HandleOpenLDraw",
    "HandlePartDesigner", "HandlePaste", "HandlePerspective", "HandlePreferences", "HandleRedo", "HandleReleaseSubmodel",
    "HandleRemoveStep", "HandleRenderImage_Eyesight", "HandleRequestMissingParts", "HandleReturnToMainModel",
    "HandleReturnToUpperModel", "HandleSaveAsModel", "HandleSaveModel", "HandleSetAsOrigin", "HandleSetCameraOrientation",
    "HandleSetRecentWidget", "HandleShowAll", "HandleShowAllPanels", "HandleShowGround", "HandleShowHideSidePanelPanels",
    "HandleShowOnlySelectedBricks", "HandleStabilityTest", "HandleStartTutorial", "HandleSubmitFeedback", "HandleUndo",
    "HandleUnlinkSubmodel", "HandleUploadToMyBaseplate", "HandleUserForum", "HandleViewSubmodel", "HandleWelcomeToStudio",
    "HandleZoomIn", "HandleZoomOut", "HandleZoomToFit", "InvertSelection", "ExportModelToSketchfab", "ShowUploadToMyModelsDialog",
    "_HandleUploadToMySpace", "HandleExitInstMaker", "HandleToggleInspectorPanel", "HandleToggleNavigatorPanel", "HandleReset",
];

/// View toggles the original keeps in its config (ground, panels, palette, full screen).
#[derive(Clone, Copy)]
pub struct ViewFlags {
    pub ground: bool,
    pub palette: bool,
    pub side: bool,
    pub palette_wide: bool,
    pub fullscreen: bool,
    pub prefs: bool,
    pub privacy: bool,
    /// Which section of Settings is showing.
    pub settings_tab: u8,
    /// The Instruction Maker's Navigator (pages) and Inspector (selection) panels.
    pub ins_nav: bool,
    pub ins_insp: bool,
    /// View > Recently Used Parts: the Recent group in the palette.
    pub recent: bool,
}

impl Default for ViewFlags {
    fn default() -> Self {
        ViewFlags { ground: true, palette: true, side: true, palette_wide: false, fullscreen: false, prefs: false, privacy: false, settings_tab: 0, ins_nav: true, ins_insp: true, recent: true }
    }
}

pub const RECENT_MAX: usize = 10;

fn reason(cmd: &Cmd) -> &'static str {
    match cmd.status {
        Online => "Left out: it needs an online account (your choice)",
        _ => cmd.note,
    }
}

/// "Menu/Submenu" → the submenu part.
fn submenu(menu: &str) -> Option<&str> {
    menu.split_once('/').map(|(_, s)| s)
}

// ---------------------------------------------------------------- exports

/// Collada 1.4 (.dae): one geometry per colour, millimetres via the unit (1 LDU = 0.4 mm),
/// Y up (LDraw's Y points down, so Y and Z are negated: a 180° turn, nothing mirrored).
pub fn collada_export(lib: &mut Library, doc: &Document) -> String {
    let mesh = crate::features::model_mesh(lib, doc);
    let mut groups: BTreeMap<[u8; 4], Vec<[f32; 3]>> = BTreeMap::new();
    for tri in mesh.opaque.chunks_exact(3).chain(mesh.trans.chunks_exact(3)) {
        let key = tri[0].col.map(|v| (v * 255.0).round() as u8);
        groups.entry(key).or_default().extend(tri.iter().map(|v| [v.pos[0], -v.pos[1], -v.pos[2]]));
    }
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<COLLADA xmlns=\"http://www.collada.org/2005/11/COLLADASchema\" version=\"1.4.1\">\n<asset><contributor><authoring_tool>BrickCraft</authoring_tool></contributor><unit name=\"LDU\" meter=\"0.0004\"/><up_axis>Y_UP</up_axis></asset>\n");
    let (mut fx, mut mats, mut geoms, mut nodes) = (String::new(), String::new(), String::new(), String::new());
    for (k, (col, pts)) in groups.iter().enumerate() {
        let c = col.map(|v| v as f32 / 255.0);
        let _ = writeln!(fx, "<effect id=\"fx{k}\"><profile_COMMON><technique sid=\"t\"><lambert><diffuse><color>{:.3} {:.3} {:.3} 1</color></diffuse><transparency><float>{:.3}</float></transparency></lambert></technique></profile_COMMON></effect>", c[0], c[1], c[2], c[3]);
        let _ = writeln!(mats, "<material id=\"m{k}\"><instance_effect url=\"#fx{k}\"/></material>");
        let nums: Vec<String> = pts.iter().flat_map(|p| p.iter().map(|v| fmt_num(*v))).collect();
        let idx: Vec<String> = (0..pts.len()).map(|i| i.to_string()).collect();
        let _ = writeln!(
            geoms,
            "<geometry id=\"g{k}\"><mesh><source id=\"g{k}p\"><float_array id=\"g{k}a\" count=\"{}\">{}</float_array><technique_common><accessor source=\"#g{k}a\" count=\"{}\" stride=\"3\"><param name=\"X\" type=\"float\"/><param name=\"Y\" type=\"float\"/><param name=\"Z\" type=\"float\"/></accessor></technique_common></source><vertices id=\"g{k}v\"><input semantic=\"POSITION\" source=\"#g{k}p\"/></vertices><triangles material=\"mat\" count=\"{}\"><input semantic=\"VERTEX\" source=\"#g{k}v\" offset=\"0\"/><p>{}</p></triangles></mesh></geometry>",
            nums.len(),
            nums.join(" "),
            pts.len(),
            pts.len() / 3,
            idx.join(" ")
        );
        let _ = writeln!(nodes, "<node id=\"n{k}\"><instance_geometry url=\"#g{k}\"><bind_material><technique_common><instance_material symbol=\"mat\" target=\"#m{k}\"/></technique_common></bind_material></instance_geometry></node>");
    }
    let _ = write!(
        s,
        "<library_effects>\n{fx}</library_effects>\n<library_materials>\n{mats}</library_materials>\n<library_geometries>\n{geoms}</library_geometries>\n<library_visual_scenes><visual_scene id=\"scene\">\n{nodes}</visual_scene></library_visual_scenes>\n<scene><instance_visual_scene url=\"#scene\"/></scene>\n</COLLADA>\n"
    );
    s
}

/// A POV-Ray 3.7 scene: one mesh2 per colour, a camera from the front-right above and a light.
/// POV-Ray is left-handed with Y up, so LDraw's Y is negated (which also swaps handedness).
pub fn povray_export(lib: &mut Library, doc: &Document) -> String {
    let mesh = crate::features::model_mesh(lib, doc);
    let mut groups: BTreeMap<[u8; 4], Vec<[f32; 3]>> = BTreeMap::new();
    for tri in mesh.opaque.chunks_exact(3).chain(mesh.trans.chunks_exact(3)) {
        let key = tri[0].col.map(|v| (v * 255.0).round() as u8);
        groups.entry(key).or_default().extend(tri.iter().map(|v| [v.pos[0], -v.pos[1], v.pos[2]]));
    }
    let bb = mesh.bbox.unwrap_or(Aabb { min: Vec3::splat(-20.0), max: Vec3::splat(20.0) });
    let (c, r) = (bb.center(), ((bb.max - bb.min).length() * 0.5).max(20.0));
    let (cx, cy, cz) = (c.x, -c.y, c.z);
    let mut s = format!(
        "// BrickCraft POV-Ray scene (1 unit = 1 LDraw unit = 0.4 mm)\n#version 3.7;\nglobal_settings {{ assumed_gamma 1.0 }}\nbackground {{ color rgb <1, 1, 1> }}\ncamera {{ location <{}, {}, {}> look_at <{cx}, {cy}, {cz}> angle 35 }}\nlight_source {{ <{}, {}, {}> color rgb 1 }}\nlight_source {{ <{}, {}, {}> color rgb 0.4 shadowless }}\n",
        fmt_num(cx + r * 1.6), fmt_num(cy + r * 1.4), fmt_num(cz - r * 2.4),
        fmt_num(cx + r * 3.0), fmt_num(cy + r * 5.0), fmt_num(cz - r * 2.0),
        fmt_num(cx - r * 3.0), fmt_num(cy + r * 2.0), fmt_num(cz + r * 2.0)
    );
    for (col, pts) in &groups {
        let c = col.map(|v| v as f32 / 255.0);
        let verts: Vec<String> = pts.iter().map(|p| format!("<{}, {}, {}>", fmt_num(p[0]), fmt_num(p[1]), fmt_num(p[2]))).collect();
        let faces: Vec<String> = (0..pts.len() / 3).map(|i| format!("<{}, {}, {}>", 3 * i, 3 * i + 1, 3 * i + 2)).collect();
        let _ = writeln!(
            s,
            "mesh2 {{\n  vertex_vectors {{ {}, {} }}\n  face_indices {{ {}, {} }}\n  texture {{ pigment {{ color rgbt <{:.3}, {:.3}, {:.3}, {:.3}> }} finish {{ phong 0.4 }} }}\n}}",
            verts.len(),
            verts.join(", "),
            faces.len(),
            faces.join(", "),
            c[0],
            c[1],
            c[2],
            1.0 - c[3]
        );
    }
    s
}

// ---------------------------------------------------------------- the App side

impl App {
    pub(crate) fn menu_items(&mut self, ui: &mut egui::Ui, top: &str) {
        let mut subs_done: Vec<&str> = Vec::new();
        for cmd in COMMANDS.iter().filter(|c| c.menu.split('/').next() == Some(top)) {
            match submenu(cmd.menu) {
                Some(sub) => {
                    if !subs_done.contains(&sub) && COMMANDS.iter().any(|c2| c2.menu == cmd.menu && c2.status != Online && self.cmd_visible(c2.handler)) {
                        subs_done.push(sub);
                        ui.menu_button(crate::i18n::t(sub), |ui| {
                            for c2 in COMMANDS.iter().filter(|c2| c2.menu == cmd.menu) {
                                self.menu_item(ui, c2);
                            }
                        });
                    }
                }
                None => self.menu_item(ui, cmd),
            }
        }
    }

    fn menu_item(&mut self, ui: &mut egui::Ui, cmd: &Cmd) {
        if cmd.handler == "-" {
            ui.separator();
            return;
        }
        if cmd.status == Online || !self.cmd_visible(cmd.handler) {
            return;
        }
        if cmd.handler == "bc:OpenRecent" {
            ui.menu_button(crate::i18n::t("Open Recent"), |ui| {
                let recent = recent_files();
                if recent.is_empty() {
                    ui.label(crate::i18n::t("No recent models"));
                }
                for p in recent {
                    if ui.button(p.display().to_string()).clicked() {
                        self.go_to(&ui.ctx().clone(), Next::Open(p));
                    }
                }
            });
            return;
        }
        if cmd.handler == "HandleSetCameraOrientation" {
            ui.menu_button(crate::i18n::t(cmd.label), |ui| {
                for v in crate::features::ViewPreset::ALL {
                    if ui.button(format!("{v:?}")).clicked() {
                        self.set_view(v);
                    }
                }
            });
            return;
        }
        let label = crate::i18n::t(cmd.label);
        let button = || {
            let b = egui::Button::new(label.to_string());
            if cmd.key.is_empty() {
                b
            } else {
                b.shortcut_text(cmd.key)
            }
        };
        let text = label.to_string();
        match cmd.status {
            Done | Partial => {
                let resp = ui.add_enabled(self.cmd_enabled(cmd.handler), button());
                let resp = if cmd.note.is_empty() { resp } else { resp.on_hover_text(cmd.note) };
                if resp.clicked() {
                    let ctx = ui.ctx().clone();
                    self.run_command(&ctx, cmd.handler);
                }
            }
            NotYet | Online => {
                ui.add_enabled(false, egui::Button::new(text)).on_disabled_hover_text(reason(cmd));
            }
        }
    }

    /// Items shown only in the state they apply to (Studio swaps them the same way).
    pub(crate) fn cmd_visible(&self, h: &str) -> bool {
        match h {
            // Duplicates of other entries, left out of the menus (still commands for MCP).
            "HandleAnalyticsTrackingConsent" | "HandleOpenIO" | "HandleOpenLDraw" | "HandleExportAsMosick" | "HandleEditSubmodelOrAssemblyOrFlexiblePart" | "HandleReturnToUpperModel" | "HandleAddReferenceImageFromFile" | "HandleInstMaker2" => false,
            "HandleHideGround" => self.view.ground,
            "HandleShowGround" => !self.view.ground,
            "HandleEnterFullScreen" => !self.view.fullscreen,
            "HandleExitFullScreen" => self.view.fullscreen,
            "HandleExpandBuildingPalette" => !self.view.palette_wide,
            "HandleCollapseBuildingPalette" => self.view.palette_wide,
            "HandleHideAllPanels" => self.view.palette || self.view.side,
            "HandleShowAllPanels" => !(self.view.palette && self.view.side),
            "HandleExitInstMaker" => self.mode == Mode::Instructions,
            _ => true,
        }
    }



    pub fn run_command(&mut self, ctx: &egui::Context, h: &str) {
        match h {
            "HandleOpen" | "HandleOpenIO" | "HandleOpenLDraw" => self.go_to(ctx, Next::Pick),
            "HandleNew" => self.go_to(ctx, Next::New),
            "bc:OpenExample" => self.go_to(ctx, Next::House),
            "bc:ExampleCar" => self.go_to(ctx, Next::Car),
            "HandleSaveModel" => self.save(false),
            "HandleSaveAsModel" => self.save(true),
            "bc:ImportSubmodel" => {
                if let Some(p) = rfd::FileDialog::new().set_title(crate::i18n::t("Model as a submodel…")).add_filter("Models", &["io", "ldr", "mpd", "dat"]).pick_file() {
                    self.status = match self.import_submodel(&p) {
                        Ok((name, n)) => {
                            self.fit_view();
                            format!("{} {} ({n} {})", crate::i18n::t("Added as a submodel:"), name.trim_end_matches(".ldr"), crate::i18n::t(if n == 1 { "part" } else { "parts" }))
                        }
                        Err(e) => format!("{} {}", crate::i18n::t("Could not import:"), crate::i18n::t(&e)),
                    };
                }
            }
            "HandleImportModel" => {
                if let Some(p) = rfd::FileDialog::new().add_filter("Models", &["io", "ldr", "mpd", "dat"]).pick_file() {
                    self.status = match self.import_model(&p) {
                        Ok(n) => format!("Imported {n} parts from {}", p.display()),
                        Err(e) => format!("Could not import: {e}"),
                    };
                }
            }
            "HandleImportMosaic" => self.set_tool(crate::tools::Tool::Mosaic),
            "HandleExportAsLDraw" => self.export_file("ldraw"),
            "HandleExportAsCollada" => self.export_file("dae"),
            "HandleExportAsPovRay" => self.export_file("pov"),
            "HandleExportAsObj" => self.export_dialog("obj"),
            "HandleExportAsCSV" => self.export_dialog("csv"),
            "HandleExportAsWantedListXML" => self.export_dialog("xml"),
            "bc:ExportStl" => self.export_dialog("stl"),
            "HandleRenderImage_Eyesight" => {
                self.open_render_window();
            }
            "bc:ExportPdf" => self.export_pdf(),
            "bc:ImportExchange" => {
                if let Some(p) = rfd::FileDialog::new().add_filter("BrickCraft exchange", &["json"]).pick_file() {
                    self.ed.status = self.ed.exchange_import(&p).unwrap_or_else(|e| format!("Import failed: {e}"));
                }
            }
            "bc:ExportExchange" => {
                if let Some(p) = rfd::FileDialog::new().set_file_name("brickcraft.bcpack.json").add_filter("BrickCraft exchange", &["json"]).save_file() {
                    self.ed.status = self.ed.exchange_export(&p, None, None).unwrap_or_else(|e| format!("Export failed: {e}"));
                }
            }
            "HandleExit" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            "HandlePreferences" => self.view.prefs = true,
            "HandleModelInfo" => self.features.show_stats = true,
            "HandleHideGround" | "HandleShowGround" => {
                self.view.ground = h == "HandleShowGround";
                self.mesh_dirty = true;
            }
            "HandleHideAllPanels" => (self.view.palette, self.view.side) = (false, false),
            "HandleShowAllPanels" => (self.view.palette, self.view.side) = (true, true),
            "HandleShowHideSidePanelPanels" => self.view.side = !self.view.side,
            "HandleExpandBuildingPalette" | "HandleCollapseBuildingPalette" => {
                self.view.palette_wide = h == "HandleExpandBuildingPalette";
                self.view.palette = true;
            }
            "HandleEnterFullScreen" | "HandleExitFullScreen" => {
                self.view.fullscreen = h == "HandleEnterFullScreen";
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.view.fullscreen));
            }
            "bc:QuickBlock" | "bc:Combine" => self.designer.open = true,
            "HandleHelp" => self.show_help = true,
            "bc:MCP" => self.show_mcp = true,
            "bc:Chat" => self.chat.open = true,
            "bc:Update" => {
                self.upd.open = true;
                self.upd.check_now = true;
            }
            "HandleAnalyticsTrackingConsent" => self.view.privacy = true,
            "HandleAboutStudio" => self.show_about = true,
            "HandleToggleNavigatorPanel" => self.view.ins_nav = !self.view.ins_nav,
            "HandleWelcomeToStudio" => self.welcome.open = true,
            "HandleOpenLDD" => {
                if let Some(p) = rfd::FileDialog::new().add_filter("LDD model", &["lxf", "lxfml"]).pick_file() {
                    self.go_to(ctx, Next::Open(p));
                }
            }
            "HandleExportAsLxf" => {
                if let Some(p) = rfd::FileDialog::new().set_file_name(format!("{}.lxf", self.title)).add_filter("LDD model", &["lxf", "lxfml"]).save_file() {
                    let kind = if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lxfml")) { "lxfml" } else { "lxf" };
                    self.status = match self.ed.write_export(kind, &p) {
                        Ok(()) => format!("Exported {}", p.display()),
                        Err(e) => format!("Export failed: {e}"),
                    };
                }
            }
            "HandleAddSelectedBricksToFolder" => self.folder_prompt = Some(String::new()),
            "bc:SetPalette" => self.set_prompt = Some((String::new(), None)),
            "bc:Bundles" => self.bundles.open = true,
            "HandleSetRecentWidget" => self.view.recent = !self.view.recent,
            "HandleExpandOrCollapseAllBuckets" => {
                self.buckets_open = !self.buckets_open;
                self.buckets = Some(self.buckets_open);
            }
            "HandleAddViewport" => {
                if !self.add_viewport() {
                    self.status = "Four views is the most".into();
                }
            }
            "HandleDeleteViewport" => {
                self.views.pop();
            }
            "HandleAddReferenceImage" | "HandleAddReferenceImageFromFile" => self.add_reference_image_dialog(),
            "HandleToggleInspectorPanel" => self.view.ins_insp = !self.view.ins_insp,
            "HandleImport3DModel" => {
                if let Some(p) = rfd::FileDialog::new().add_filter("3D model files", &["obj", "stl"]).pick_file() {
                    let opts = crate::sculpt::Opts { up: crate::sculpt::Up::for_file(&p), ..Default::default() };
                    self.sculpt_dlg = Some((p, opts));
                }
            }
            "HandleExportAsMosick" => {
                if let Some(p) = rfd::FileDialog::new().set_file_name(format!("{}.mo", self.title)).add_filter("Mosaic files", &["mo"]).add_filter("All files", &["*"]).save_file() {
                    self.status = match self.ed.write_export("mo", &p) {
                        Ok(()) => format!("Exported {}", p.display()),
                        Err(e) => format!("Export failed: {e}"),
                    };
                }
            }
            "HandleDebugInfo" => self.show_debug = true,
            "HandleStartTutorial" => self.tutorial_start(),
            _ => {
                if !self.exec(h) {
                    self.status = format!("{h} is not in BrickCraft yet");
                }
                if matches!(h, "HandleCopy" | "HandleCut") {
                    self.share_clipboard(ctx);
                }
            }
        }
    }









    /// Help > Debug Info: Studio shows its version, branch and commit; BrickCraft adds where it
    /// reads parts from, so a bug report says everything needed.
    pub fn debug_info(&self) -> String {
        let dir = |p: &Option<PathBuf>| p.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "none".into());
        let studio = crate::ldraw::studio_dir().filter(|p| p.join("data").is_dir());
        format!(
            "Version:     {}\nBranch:      {}\nCommit:      {}\nBuild:       {} ({} {})\nLDraw:       {}\nCustom:      {}\nCreator:     {}\nStudio:      {}\nModel:       {} parts, {} steps",
            crate::update::shown(),
            env!("BC_BRANCH"),
            env!("BC_COMMIT"),
            if cfg!(debug_assertions) { "debug" } else { "release" },
            std::env::consts::OS,
            std::env::consts::ARCH,
            dir(&self.lib.root),
            dir(&self.lib.custom_root),
            dir(&self.designer.root),
            studio.map(|p| p.display().to_string()).unwrap_or_else(|| "not found".into()),
            self.instances.len(),
            self.step_count(),
        )
    }

    /// Help > Start Tutorial: the mission card at the bottom of the window (progress, what to
    /// do, Back / Next / Close), checked every frame.
    pub fn tutorial_window(&mut self, ctx: &egui::Context) {
        use crate::tutorial::{FINISH, STAGES};
        if !self.tutorial.running() {
            return;
        }
        let search = self.search.clone();
        let passed = self.tutorial_poll(&search);
        let stage = self.tutorial.stage;
        let st = &STAGES[stage];
        let (mut next, mut prev, mut close) = (false, false, false);
        egui::Window::new("Tutorial")
            .title_bar(false)
            .resizable(true)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -40.0])
            .default_width(380.0)
            .show(ctx, |ui| {
                if stage > 1 && stage < FINISH {
                    ui.add(egui::ProgressBar::new(st.progress).desired_height(6.0));
                }
                ui.horizontal(|ui| {
                    ui.heading(st.title);
                    if passed {
                        ui.colored_label(egui::Color32::from_rgb(80, 200, 120), "\u{2714} Done");
                    }
                });
                ui.label(st.text);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    match stage {
                        1 => {
                            next = ui.button(crate::i18n::t("Start")).clicked();
                            close = ui.button(crate::i18n::t("Not now")).clicked();
                        }
                        FINISH => next = ui.button(crate::i18n::t("Finish")).clicked(),
                        _ => {
                            prev = ui.button("\u{25C0} Back").clicked();
                            let ready = passed || st.manual;
                            let b = egui::Button::new(if ready { "Next \u{25B6}" } else { "Skip \u{25B6}" });
                            let b = if ready { b.fill(ui.visuals().selection.bg_fill) } else { b };
                            next = ui.add(b).clicked();
                            close = ui.button(crate::i18n::t("Close")).clicked();
                        }
                    }
                });
            });
        if close {
            self.tutorial_finish();
        } else if next {
            self.tutorial_next();
        } else if prev {
            self.tutorial_prev();
        }
        if passed {
            ctx.request_repaint();
        }
    }

    /// File > Import > 3D model: Studio's sculpture options, then the bricks.
    pub fn sculpt_window(&mut self, ctx: &egui::Context) {
        use crate::sculpt::{Up, BRICKS};
        let Some((path, mut o)) = self.sculpt_dlg.take() else { return };
        let (mut open, mut go, mut cancel) = (true, false, false);
        let name = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        egui::Window::new("Import 3D model as bricks").open(&mut open).collapsible(false).resizable(true).show(ctx, |ui| {
            ui.label(&name);
            egui::Grid::new("sculpt").num_columns(2).show(ui, |ui| {
                ui.label(crate::i18n::t("Size (studs)"));
                ui.add(egui::DragValue::new(&mut o.size).range(4..=256));
                ui.end_row();
                ui.label(crate::i18n::t("Wall (bricks)"));
                ui.add(egui::DragValue::new(&mut o.skin).range(0..=64)).on_hover_text("0 = only the outer shell");
                ui.end_row();
                ui.label(crate::i18n::t("Base (layers)"));
                ui.add(egui::DragValue::new(&mut o.base).range(0..=64)).on_hover_text("Solid layers at the bottom");
                ui.end_row();
                ui.label(crate::i18n::t("Up axis"));
                egui::ComboBox::from_id_salt("sculpt-up").selected_text(o.up.label()).show_ui(ui, |ui| {
                    for u in Up::ALL {
                        ui.selectable_value(&mut o.up, u, u.label());
                    }
                });
                ui.end_row();
            });
            ui.checkbox(&mut o.merge, crate::i18n::t("Merge into bigger bricks"));
            ui.add_enabled_ui(o.merge, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (k, (_, l, s)) in BRICKS.iter().enumerate().skip(1) {
                        ui.checkbox(&mut o.use_brick[k], format!("{s}x{l}"));
                    }
                });
            });
            ui.checkbox(&mut o.layer_colours, crate::i18n::t("One colour per layer"));
            ui.checkbox(&mut o.steps, crate::i18n::t("A step for each layer"));
            ui.checkbox(&mut o.submodel, crate::i18n::t("Put it in a submodel"));
            ui.horizontal(|ui| {
                go = ui.button(crate::i18n::t("Import")).clicked();
                cancel = ui.button(crate::i18n::t("Cancel")).clicked();
            });
        });
        let open = open && !cancel;
        if go {
            self.status = match self.ed.import_sculpture(&path, &o) {
                Ok(n) => {
                    self.fit_view();
                    format!("Built {name} from {n} bricks")
                }
                Err(e) => format!("Could not import {name}: {e}"),
            };
        } else if open {
            self.sculpt_dlg = Some((path, o));
        }
    }

    /// LDraw, Collada or POV-Ray file of the model, through a save dialog.
    pub fn export_file(&mut self, kind: &str) {
        let (filter, exts): (&str, &[&str]) = match kind {
            "ldraw" => ("LDraw model", &["ldr", "mpd"]),
            "dae" => ("Collada", &["dae"]),
            _ => ("POV-Ray scene", &["pov"]),
        };
        let multi = self.doc.submodels().len() > 1;
        let ext = match kind {
            "ldraw" if multi => "mpd",
            "ldraw" => "ldr",
            k => k,
        };
        let Some(p) = rfd::FileDialog::new().set_file_name(format!("{}.{ext}", self.title)).add_filter(filter, exts).save_file() else { return };
        self.status = match self.write_export(kind, &p) {
            Ok(()) => format!("Exported {}", p.display()),
            Err(e) => format!("Export failed: {e}"),
        };
    }


    /// Remembers an opened or saved model for File > Open Recent (real sessions only).
    pub fn remember_recent(&self, p: &Path) {
        if self.shot.is_some() || self.selftest.is_some() {
            return;
        }
        let mut s = load_settings();
        let mut list: Vec<String> = s.get("recent").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
        let me = p.to_string_lossy().to_string();
        list.retain(|x| !x.eq_ignore_ascii_case(&me));
        list.insert(0, me);
        list.truncate(RECENT_MAX);
        s["recent"] = serde_json::json!(list);
        save_settings(&s);
    }

    /// Turns seams between bricks on or off (remembered), and redraws.
    pub fn set_seams(&mut self, on: bool) {
        crate::render::set_seams(on);
        let mut s = load_settings();
        s["seams"] = serde_json::json!(on);
        save_settings(&s);
        self.mesh_dirty = true;
        self.status = if on { "Seams between bricks: on".into() } else { "Seams between bricks: off".into() };
    }

    /// Uses `dir` as the parts library from now on (and remembers it).
    fn use_library(&mut self, ctx: &egui::Context, dir: PathBuf) {
        let mut s = load_settings();
        s["ldraw"] = serde_json::Value::String(dir.to_string_lossy().to_string());
        save_settings(&s);
        let (custom, custom_root, designer_root) = (self.lib.custom.clone(), self.lib.custom_root.clone(), self.lib.designer_root.clone());
        let places = self.lib.places();
        self.lib = Library::new(Some(dir.clone()));
        self.lib.set_places(places);
        self.lib.set_custom(custom);
        self.lib.set_custom_root(custom_root);
        self.lib.designer_root = designer_root;
        self.thumbs.clear();
        self.scans.push(spawn_scan(ctx, dir, false));
        self.refresh();
        self.status = "Parts library loaded".into();
    }

    /// Edit > Settings: every setting in one window, in sections.
    pub fn prefs_windows(&mut self, ctx: &egui::Context) {
        if self.view.privacy {
            self.view.privacy = false;
            self.view.prefs = true;
            self.view.settings_tab = 4;
        }
        if !self.view.prefs {
            return;
        }
        // A library download finished: use it.
        let finished = LIB_DL.lock().unwrap().as_ref().and_then(|d| d.1.clone());
        if let Some(r) = finished {
            *LIB_DL.lock().unwrap() = None;
            match r {
                Ok(dir) => self.use_library(ctx, dir),
                Err(e) => self.status = format!("The library didn't download: {e}"),
            }
        }
        let mut open = true;
        let mut tab = self.view.settings_tab;
        let mut pick_library = false;
        egui::Window::new(crate::i18n::t("Settings")).open(&mut open).collapsible(false).default_width(560.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                for (k, name) in ["General", "Parts & Studio", "Updates", "AI assistants", "Privacy"].iter().enumerate() {
                    ui.selectable_value(&mut tab, k as u8, crate::i18n::t(name));
                }
            });
            ui.separator();
            match tab {
                0 => {
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::t("Theme"));
                        let before = if !self.dark { "light" } else if crate::look::is_studio() { "studio" } else { "dark" };
                        let mut choice = before;
                        ui.selectable_value(&mut choice, "dark", crate::i18n::t("Dark"));
                        ui.selectable_value(&mut choice, "studio", "Studio").on_hover_text("The neutral greys BrickCraft had before 5.0.0");
                        ui.selectable_value(&mut choice, "light", crate::i18n::t("Light"));
                        if before != choice {
                            self.dark = choice != "light";
                            crate::look::set_studio(choice == "studio");
                            apply_theme(ui.ctx(), self.dark);
                            let mut s = load_settings();
                            s["theme"] = serde_json::Value::String(choice.into());
                            save_settings(&s);
                            self.thumbs.clear();
                            self.mesh_dirty = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::t("Language"));
                        let mut el = crate::i18n::greek();
                        let before = el;
                        ui.selectable_value(&mut el, false, crate::i18n::t("English"));
                        ui.selectable_value(&mut el, true, "Ελληνικά (σε εξέλιξη)");
                        if el != before {
                            crate::i18n::set_greek(el);
                            let mut s = load_settings();
                            s["language"] = serde_json::Value::String(if el { "el" } else { "en" }.into());
                            save_settings(&s);
                        }
                    });
                    if crate::i18n::greek() {
                        ui.small("Η ελληνική μετάφραση είναι σε εξέλιξη: μενού, εργαλεία, πάνελ, οθόνη υποδοχής, ρυθμίσεις και render είναι μεταφρασμένα, τα υπόλοιπα είναι ακόμη στα αγγλικά. (Greek is a work in progress.)");
                    }
                    let mut seams = crate::render::seams_on();
                    if ui.checkbox(&mut seams, crate::i18n::t("Show seams between bricks")).on_hover_text("Each brick a shade lighter or darker, so bricks that touch don't look like one block (in photo-real renders with a thin line between them)").changed() {
                        self.set_seams(seams);
                    }
                    setting_check(ui, "welcome_on_start", true, crate::i18n::t("Show the welcome screen when BrickCraft starts"));
                }
                1 => {
                    ui.strong(crate::i18n::t("Parts library"));
                    ui.label(match &self.lib.root {
                        Some(r) => r.display().to_string(),
                        None => "Not found: the built-in starter parts are used".into(),
                    });
                    let busy = LIB_DL.lock().unwrap().as_ref().map(|d| d.0.clone());
                    ui.horizontal(|ui| {
                        pick_library = ui.button(crate::i18n::t("Choose folder…")).clicked();
                        if ui.add_enabled(busy.is_none(), egui::Button::new(crate::i18n::t("Download the official LDraw library"))).on_hover_text(format!("About 137 MB from library.ldraw.org (free, CC BY 4.0), into {}", crate::setup::default_library().display())).clicked() {
                            *LIB_DL.lock().unwrap() = Some(("Starting the download".into(), None));
                            let ctx = ui.ctx().clone();
                            std::thread::spawn(move || {
                                let dir = crate::setup::default_library();
                                let say = |t: String, _: Option<f32>| {
                                    if let Some(d) = LIB_DL.lock().unwrap().as_mut() {
                                        d.0 = t;
                                    }
                                    ctx.request_repaint();
                                };
                                let r = crate::setup::download_library(&dir, &say).map(|_| dir);
                                if let Some(d) = LIB_DL.lock().unwrap().as_mut() {
                                    d.1 = Some(r);
                                }
                                ctx.request_repaint();
                            });
                        }
                    });
                    if let Some(b) = busy {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(b);
                        });
                    }
                    ui.add_space(8.0);
                    ui.strong(crate::i18n::t("BrickLink Studio"));
                    match crate::ldraw::studio_dir() {
                        Some(d) => drop(ui.label(format!("{} — its connection and collision data is used", d.display()))),
                        None => drop(ui.label(crate::i18n::t("Not found. Without it, connections and collisions come from the parts' own shapes."))),
                    }
                    if ui.button(crate::i18n::t("Choose Studio's folder…")).on_hover_text("The folder with ldraw inside; used from the next start").clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            if crate::ldraw::is_studio(&dir) {
                                let mut s = load_settings();
                                s["studio_dir"] = serde_json::Value::String(dir.to_string_lossy().to_string());
                                save_settings(&s);
                                self.status = "Studio's folder is set; it's used from the next start".into();
                            } else {
                                self.status = "That folder isn't BrickLink Studio's (no ldraw\\parts inside)".into();
                            }
                        }
                    }
                    ui.add_space(8.0);
                    ui.strong(crate::i18n::t("Custom parts"));
                    ui.label(match &self.designer.root {
                        Some(r) => format!("Made in the Brick Creator: {}", r.display()),
                        None => "Made in the Brick Creator: none yet".into(),
                    });
                    ui.label(match &self.lib.custom_root {
                        Some(r) => format!("Also read: {}", r.display()),
                        None => "Also read: none".into(),
                    });
                    if ui.button(crate::i18n::t("Choose another custom parts folder…")).clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            let mut s = load_settings();
                            s["custom_parts"] = serde_json::Value::String(dir.to_string_lossy().to_string());
                            save_settings(&s);
                            self.lib.set_custom_root(Some(dir));
                            self.thumbs.clear();
                            self.rescan_custom();
                            self.refresh();
                            self.status = "Custom parts folder set".into();
                        }
                    }
                }
                2 => {
                    ui.label(format!("You have BrickCraft {}.", crate::update::current()));
                    setting_check(ui, "update_check", true, crate::i18n::t("Check for updates when BrickCraft starts"));
                    setting_check(ui, "update_auto", false, crate::i18n::t("Install updates automatically (used from the next start)"));
                    if ui.button(crate::i18n::t("Check now")).clicked() {
                        self.upd.open = true;
                        self.upd.check_now = true;
                    }
                    ui.small("Updates come from BrickCraft's GitHub releases.");
                }
                3 => {
                    setting_check(ui, "mcp_server", false, crate::i18n::t("Start the AI assistant (MCP) server when BrickCraft opens"));
                    if ui.button(crate::i18n::t("Connect an assistant…")).on_hover_text("Start the server now and copy the setup for opencode, Claude Code or Claude Desktop").clicked() {
                        self.show_mcp = true;
                    }
                }
                _ => {
                    ui.label(crate::i18n::t("BrickCraft collects nothing and sends nothing anywhere: no analytics, no accounts."));
                    ui.label(crate::i18n::t("It only goes online to check for updates (Updates, above, and for a bundle when you open its .brick file) and when you ask it to download the LDraw parts library."));
                }
            }
        });
        if pick_library {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                if dir.join("parts").is_dir() {
                    self.use_library(ctx, dir);
                } else {
                    self.status = "That folder has no 'parts' folder inside; pick the library folder itself".into();
                }
            }
        }
        self.view.settings_tab = tab;
        self.view.prefs = open;
    }
    /// Help > AI Assistant Chat: finds the AI on this computer and chats with it, using this window's tools.
    pub fn chat_window(&mut self, ctx: &egui::Context) {
        if !self.chat.open {
            return;
        }
        self.mcp_start_with(ctx, false);
        let url = self.mcp_http.as_ref().map(|s| s.url.clone());
        self.chat.window(ctx, url.as_deref());
    }

    /// Help > Connect AI Assistants (MCP): the in-window server and ready-to-paste client setup.
    pub fn mcp_window(&mut self, ctx: &egui::Context) {
        if !self.show_mcp {
            return;
        }
        let mut open = true;
        let mut start = false;
        let mut stop = false;
        let mut tab = self.mcp_tab;
        let mut port = self.mcp_port_text.clone();
        let running = self.mcp_http.as_ref().map(|s| s.url.clone());
        let stdio = self.mcp.is_some();
        let status = self.status.clone();
        let exe = std::env::current_exe().unwrap_or_default();
        let setups = crate::mcp::client_setups(&exe, running.as_deref());
        let clients = ["opencode", "Claude Code", "Claude Desktop"];
        egui::Window::new("Connect AI Assistants (MCP)").open(&mut open).default_width(620.0).resizable(true).show(ctx, |ui| {
            ui.label(crate::i18n::t("BrickCraft speaks the Model Context Protocol: opencode, Claude Code and Claude Desktop can drive the same tools as the menus and see the model change live."));
            ui.add_space(4.0);
            ui.separator();
            ui.heading(crate::i18n::t("In-app server"));
            if let Some(url) = &running {
                ui.colored_label(egui::Color32::from_rgb(90, 200, 120), format!("Running at {url}"));
                ui.label(crate::i18n::t("Only this computer can connect. The server stops when BrickCraft closes."));
                if ui.button(crate::i18n::t("Stop server")).clicked() {
                    stop = true;
                }
            } else if stdio {
                ui.label(crate::i18n::t("Serving on stdin/stdout: this window was started with --mcp --window, so a client launched it."));
                ui.label(crate::i18n::t("The setup below works as it is."));
            } else {
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Port"));
                    ui.add(egui::TextEdit::singleline(&mut port).desired_width(64.0));
                    if ui.button(crate::i18n::t("Start server")).clicked() {
                        start = true;
                    }
                });
                ui.label(crate::i18n::t("Starts a Streamable-HTTP MCP endpoint on 127.0.0.1. This window must stay open."));
                if !status.is_empty() {
                    ui.label(&status);
                }
            }
            ui.add_space(6.0);
            ui.separator();
            ui.heading(crate::i18n::t("Connect a client"));
            ui.horizontal(|ui| {
                for (i, name) in clients.iter().enumerate() {
                    ui.selectable_value(&mut tab, i, *name);
                }
            });
            ui.add_space(4.0);
            for s in setups.iter().filter(|s| s.client == clients[tab.min(clients.len() - 1)]) {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.strong(s.transport);
                    if s.transport == "HTTP" && running.is_none() {
                        ui.weak(crate::i18n::t("(start the server first)"));
                    }
                    if ui.small_button(crate::i18n::t("Copy")).clicked() {
                        ui.ctx().copy_text(s.text.clone());
                    }
                });
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(&s.text).monospace()).selectable(true));
                });
                ui.weak(s.hint);
            }
        });
        self.mcp_tab = tab;
        self.mcp_port_text = port;
        if stop {
            self.mcp_stop();
        }
        if start {
            self.mcp_start(ctx);
        }
        self.show_mcp = open;
    }

    /// Starts the in-window MCP server, remembers the choice and reports problems in the status bar.
    pub fn mcp_start(&mut self, ctx: &egui::Context) {
        self.mcp_start_with(ctx, true);
    }

    /// The chat window needs the server too; that start isn't remembered for the next launch.
    fn mcp_start_with(&mut self, ctx: &egui::Context, remember: bool) {
        if self.mcp_http.is_some() {
            return;
        }
        let port = self.mcp_port_text.trim().parse::<u16>().unwrap_or(self.mcp_port);
        // The chat only needs some port: another BrickCraft may already hold the usual one.
        let started = crate::mcp::http_listen(port, ctx.clone()).or_else(|e| if remember { Err(e) } else { crate::mcp::http_listen(0, ctx.clone()) });
        match started {
            Ok(server) => {
                self.mcp_port = server.port;
                self.mcp_port_text = server.port.to_string();
                self.mcp_http = Some(server);
                if remember {
                    let mut s = load_settings();
                    s["mcp_server"] = serde_json::json!(true);
                    s["mcp_port"] = serde_json::json!(self.mcp_port);
                    save_settings(&s);
                }
                self.status = format!("MCP server listening on http://127.0.0.1:{}/mcp", self.mcp_port);
            }
            Err(e) => self.status = format!("MCP server could not start: {e}"),
        }
    }

    /// Stops the in-window server and remembers that it should not start with the next window.
    pub fn mcp_stop(&mut self) {
        if let Some(server) = self.mcp_http.take() {
            server.stop();
            let mut s = load_settings();
            s["mcp_server"] = serde_json::json!(false);
            save_settings(&s);
            self.status = "MCP server stopped".into();
        }
    }
}

/// Studio's align directions (BLStudio/AlignDirectionT): Left, Right, Top, Bottom, Near, Far.
pub const ALIGN: [(&str, usize, bool); 6] = [("Left", 0, false), ("Right", 0, true), ("Top", 1, false), ("Bottom", 1, true), ("Near", 2, false), ("Far", 2, true)];

impl App {
    /// The 3D view's right-click menu, in the original's order (its PopUpForViewport).
    pub fn viewport_menu(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let sel = !self.selection.is_empty();
        for (label, h) in [("Copy", "HandleCopy"), ("Cut", "HandleCut"), ("Paste", "HandlePaste"), ("Delete", "HandleDelete"), ("Hide", "HandleHideOrShow")] {
            if ui.add_enabled(self.cmd_enabled(h), egui::Button::new(label)).clicked() {
                self.run_command(&ctx, h);
            }
        }
        ui.separator();
        // Split and Merge: greyed with the reason when the selection can't take them (the
        // original greys them the same way, from SplitMergeManager.CanSplit / CanMerge).
        let can_split = sel && self.ed.can_split();
        let merge_problem = if sel { self.ed.merge_problem() } else { Some("Select the bricks, plates or tiles to merge".to_string()) };
        if ui.add_enabled(can_split, egui::Button::new(crate::i18n::t("Split"))).on_hover_text("Split into 1 x 1 parts, one per stud").on_disabled_hover_text("Select a brick, plate or tile larger than 1 x 1").clicked() {
            self.ed.split_selection();
        }
        if ui.add_enabled(merge_problem.is_none(), egui::Button::new(crate::i18n::t("Merge"))).on_hover_text("Join the selected parts into the one part that covers them").on_disabled_hover_text(merge_problem.clone().unwrap_or_default()).clicked() {
            let _ = self.ed.merge_selection();
        }
        ui.add_enabled_ui(sel, |ui| {
            ui.menu_button(crate::i18n::t("Emit Light"), |ui| {
                let now = self.selection.first().and_then(|l| self.whole_light(*l));
                let cur = self.lib.colours.get(self.cur_color).rgba;
                let presets: [(&str, [u8; 3]); 7] = [("Warm white", [255, 214, 160]), ("White", [255, 255, 255]), ("Part colour", [0, 0, 0]), ("Current colour", [cur[0], cur[1], cur[2]]), ("Red", [255, 60, 40]), ("Green", [60, 255, 90]), ("Blue", [70, 140, 255])];
                for (name, rgb) in presets {
                    if ui.button(name).on_hover_text("The selected parts give off this light in the photo-real render, and show bright here").clicked() {
                        let strength = now.map(|g| g.strength).unwrap_or(4.0);
                        let lines = self.selection.clone();
                        let pick = |p: &crate::ldraw::PartLine, lib: &crate::ldraw::Library| if name == "Part colour" { let c = lib.colours.get(p.color).rgba; [c[0], c[1], c[2]] } else { rgb };
                        let colours: Vec<(usize, [u8; 3])> = lines.iter().filter_map(|l| self.doc.part(*l).map(|p| (*l, pick(p, &self.lib)))).collect();
                        self.ed.set_glow(&colours.iter().map(|(l, c)| (*l, Some(crate::ldraw::Glow { color: *c, strength }))).collect::<Vec<_>>());
                        ui.close();
                    }
                }
                if let Some(g) = now {
                    let mut s = g.strength;
                    if ui.add(egui::Slider::new(&mut s, 0.5..=30.0).logarithmic(true).text("Brightness")).changed() {
                        let lines: Vec<(usize, Option<crate::ldraw::Glow>)> = self.selection.iter().filter_map(|l| Some((*l, Some(crate::ldraw::Glow { strength: s, ..self.whole_light(*l)? })))).collect();
                        self.ed.set_glow(&lines);
                    }
                    if ui.button(crate::i18n::t("No light")).clicked() {
                        let lines: Vec<(usize, Option<crate::ldraw::Glow>)> = self.selection.iter().map(|l| (*l, None)).collect();
                        self.ed.set_glow(&lines);
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button(crate::i18n::t("Only one spot of a part…")).on_hover_text(crate::i18n::t("Then click the spot that should light up. Every copy of the part has it.")).clicked() {
                    self.pick_lamp();
                    ui.close();
                }
            });
        });
        let one = (self.selection.len() == 1).then(|| self.selection[0]).and_then(|l| self.doc.part(l)).map(|p| (p.name.clone(), p.color));
        if ui.add_enabled(one.is_some(), egui::Button::new(crate::i18n::t("Open in Brick Creator"))).on_hover_text(crate::i18n::t("Open this part in the Brick Creator to change it or build on it; export saves a new part beside the original")).on_disabled_hover_text(crate::i18n::t("Select one part")).clicked() {
            if let Some((name, color)) = one.clone() {
                self.ed.cr_open_part(&name, color);
                self.mode = Mode::Creator;
                self.creator.show_welcome = false;
                ui.close();
            }
        }
        if ui.add_enabled(sel, egui::Button::new(crate::i18n::t("Replace"))).on_hover_text("Then click the new part in the palette").clicked() {
            self.tools.replace_mode = true;
            self.status = "Replace: click the new part in the palette (Esc cancels)".into();
        }
        ui.separator();
        if ui.add_enabled(sel, egui::Button::new(crate::i18n::t("Move"))).clicked() {
            self.set_tool(crate::tools::Tool::Move);
        }
        if ui.add_enabled(sel, egui::Button::new(crate::i18n::t("Drop to Workplane"))).clicked() {
            self.run_command(&ctx, "bc:DropToWorkplane");
        }
        ui.separator();
        // One part: the one it is glued to is clicked next.
        match self.selection[..] {
            [one] => {
                if ui.button(crate::i18n::t("Glue to…")).on_hover_text(crate::i18n::t("Then click the other part: the two stay together, also where nothing connects them")).clicked() {
                    self.glue_from(one);
                }
                if self.selected_joint().is_some() && ui.button(crate::i18n::t("Take Joint Apart")).on_hover_text(crate::i18n::t("Two halves and the cross between them: then it bends")).clicked() {
                    self.run_command(&ctx, "bc:SplitJoint");
                    ui.close();
                }
                if !self.gears_for_chain(&[one]).is_empty() && ui.button(crate::i18n::t("Chain from here…")).on_hover_text(crate::i18n::t("Then click the next gear: a chain is laid round both")).clicked() {
                    self.chain_from(one);
                    ui.close();
                }
            }
            _ => {
                if ui.add_enabled(sel, egui::Button::new(crate::i18n::t("Glue Together"))).on_hover_text(crate::i18n::t("The selected parts stay together, also where nothing connects them")).clicked() {
                    self.run_command(&ctx, "bc:Glue");
                }
            }
        }
        if ui.add_enabled(self.selection_glued(), egui::Button::new(crate::i18n::t("Unglue"))).clicked() {
            self.run_command(&ctx, "bc:Unglue");
        }
        let chosen = self.selection.clone();
        if chosen.len() >= 2 && self.gears_for_chain(&chosen).len() >= 2 && ui.button(crate::i18n::t("Chain round Gears")).on_hover_text(crate::i18n::t("Lays a chain round the selected gears, or a track round the selected sprockets: as many links as it takes, each in its place")).clicked() {
            self.run_command(&ctx, "bc:Chain");
            ui.close();
        }
        ui.separator();
        ui.menu_button(crate::i18n::t("Align"), |ui| {
            for (label, ax, max) in ALIGN {
                if ui.add_enabled(self.selection.len() >= 2, egui::Button::new(label)).on_hover_text("Lines the selected parts up with the first one you selected").clicked() {
                    let n = self.align_selection(ax, max);
                    self.status = format!("Aligned {n} part(s) {}", label.to_lowercase());
                }
            }
        });
        ui.menu_button(crate::i18n::t("Submodel"), |ui| {
            for (label, h) in [("Create", "HandleCreateIntoSubmodel"), ("Edit", "HandleEditSubmodel"), ("View", "HandleViewSubmodel"), ("Release", "HandleReleaseSubmodel"), ("Unlink", "HandleUnlinkSubmodel")] {
                if ui.add_enabled(self.cmd_enabled(h), egui::Button::new(label)).clicked() {
                    self.run_command(&ctx, h);
                }
            }
        });
        ui.menu_button(crate::i18n::t("Add To Palette"), |ui| {
            if ui.add_enabled(sel, egui::Button::new(crate::i18n::t("New folder…"))).clicked() {
                self.run_command(&ctx, "HandleAddSelectedBricksToFolder");
            }
            // Each folder that exists already takes the selected parts with one click.
            for (folder, _) in self.ed.palette_folders.clone() {
                if ui.add_enabled(sel, egui::Button::new(&folder)).clicked() {
                    let parts = self.ed.selected_part_names();
                    self.ed.status = match self.ed.add_to_folder(&folder, &parts) {
                        Ok(n) => format!("Added {n} part(s) to the folder {folder}"),
                        Err(e) => e,
                    };
                    ui.close();
                }
            }
        });
        ui.menu_button(crate::i18n::t("Reference Image"), |ui| {
            if ui.button(crate::i18n::t("Add…")).clicked() {
                self.run_command(&ctx, "HandleAddReferenceImage");
            }
        });
        if ui.add_enabled(sel, egui::Button::new(crate::i18n::t("Set as Origin"))).clicked() {
            self.run_command(&ctx, "HandleSetAsOrigin");
        }
        ui.separator();
        if ui.add_enabled(self.features.menu_at.is_some(), egui::Button::new(crate::i18n::t("Pan to cursor"))).clicked() {
            if let Some(p) = self.features.menu_at {
                self.cam.target = p;
                self.mesh_dirty = true;
            }
        }
        if ui.button(crate::i18n::t("Reset camera origin")).clicked() {
            let mut bb = Aabb::empty();
            for i in &self.ed.instances {
                let b = self.ed.lib.part(&i.name).bbox().transformed(&i.m);
                bb.add(b.min);
                bb.add(b.max);
            }
            self.cam.target = if bb.is_empty() { Vec3::ZERO } else { bb.center() };
            self.mesh_dirty = true;
        }
    }

    /// Moves every selected part but the first so its side `ax` (its high side when `max`)
    /// lines up with the first selected part's. One undo step. LDraw's up is -Y, so Top is the
    /// low side of Y.
    pub fn align_selection(&mut self, ax: usize, max: bool) -> usize {
        let sel: Vec<usize> = self.selection.iter().copied().filter(|l| self.doc.part(*l).is_some()).collect();
        if sel.len() < 2 {
            return 0;
        }
        let bbox = |app: &mut App, l: usize| {
            let p = app.doc.part(l).unwrap().clone();
            app.lib.part(&p.name).body().transformed(&p.m)
        };
        let r = bbox(self, sel[0]);
        let target = if max { r.max[ax] } else { r.min[ax] };
        self.push_undo();
        // What is glued to a part comes along, and what is glued to the first one stays.
        let mut done: HashSet<usize> = self.doc.mates(&sel[..1]).into_iter().collect();
        for &l in &sel[1..] {
            if done.contains(&l) {
                continue;
            }
            let b = bbox(self, l);
            let mut d = Vec3::ZERO;
            d[ax] = target - if max { b.max[ax] } else { b.min[ax] };
            for l in self.doc.mates(&[l]) {
                done.insert(l);
                if let Some(p) = self.doc.part_mut(l) {
                    p.m = Mat4::from_translation(d) * p.m;
                }
            }
        }
        self.changed();
        sel.len() - 1
    }
}

/// Models in File > Open Recent that still exist.
pub fn recent_files() -> Vec<PathBuf> {
    load_settings()
        .get("recent")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(PathBuf::from)).filter(|p| p.is_file()).collect())
        .unwrap_or_default()
}


impl crate::editor::Editor {
    pub(crate) fn cmd_enabled(&self, h: &str) -> bool {
        let sel = !self.selection.is_empty();
        match h {
            "HandleUndo" => !self.undo.is_empty(),
            "HandleRedo" => !self.redo.is_empty(),
            "HandleCut" | "HandleCopy" | "HandleDelete" | "HandleHideOrShow" | "HandleShowOnlySelectedBricks" | "HandleCreateIntoSubmodel"
            | "HandleSetAsOrigin" | "bc:StepBack" | "bc:StepForward" | "bc:PickColour" | "bc:ReplaceColour" | "bc:TrueMirror"
            | "bc:ZoomSelection" | "bc:DropToWorkplane" => sel,
            "HandlePaste" => !self.clipboard.is_empty(),
            "bc:Combine" | "bc:Glue" => self.selection.len() >= 2,
            "bc:Unglue" => self.selection_glued(),
            "bc:SplitJoint" => self.selection.len() == 1,
            "HandleEditSubmodel" | "HandleViewSubmodel" | "HandleEditSubmodelOrAssemblyOrFlexiblePart" | "HandleReleaseSubmodel"
            | "HandleUnlinkSubmodel" => self.selected_submodel().is_some(),
            "HandleReturnToMainModel" | "HandleReturnToUpperModel" => self.model != 0,
            "HandleRemoveStep" | "HandleMergeStep" | "HandleFlipSteps" => self.step_count() > 1,
            _ => true,
        }
    }

    /// The submodel the selection's first part refers to, if any.
    pub fn selected_submodel(&self) -> Option<String> {
        let l = *self.selection.first()?;
        let p = self.doc.part(l)?;
        self.doc.find_submodel(&p.name).map(|s| s.name)
    }

    pub fn invert_selection(&mut self) {
        let sel: HashSet<usize> = self.selection.iter().copied().collect();
        let mut all: Vec<usize> = self.instances.iter().filter(|i| self.visible(i)).map(|i| i.line).collect::<HashSet<_>>().into_iter().collect();
        all.retain(|l| !sel.contains(l));
        all.sort_unstable();
        self.selection = all;
        self.mesh_dirty = true;
    }

    /// STEP lines of the edited submodel, in order.
    pub(crate) fn step_lines(&self) -> Vec<usize> {
        let sm = self.sm();
        (sm.start..sm.end).filter(|i| matches!(&self.doc.lines[*i], Line::Raw(r) if is_step(r))).collect()
    }

    /// Removes the STEP line that closes the current step (`merge_next`: its parts and the
    /// next step's become one) or the one before it (its parts join the previous step).
    pub fn remove_step_marker(&mut self, merge_next: bool) -> bool {
        let steps = self.step_lines();
        let k = if merge_next { steps.get(self.step) } else { self.step.checked_sub(1).and_then(|s| steps.get(s)) };
        let Some(&line) = k else { return false };
        self.push_undo();
        self.doc.lines.remove(line);
        self.selection.clear();
        if !merge_next {
            self.step = self.step.saturating_sub(1);
        }
        self.changed();
        self.step = self.step.min(self.step_count().saturating_sub(1));
        true
    }

    /// Swaps the current step's parts with the next step's.
    pub fn swap_with_next_step(&mut self) -> bool {
        let sm = self.sm();
        let steps: Vec<(usize, usize)> = self.doc.parts_with_steps(&sm);
        let (a, b) = (self.step, self.step + 1);
        if b >= self.step_count() {
            return false;
        }
        self.push_undo();
        let take = |s: usize| -> Vec<(usize, PartLine)> { steps.iter().filter(|(_, st)| *st == s).filter_map(|(l, _)| self.doc.part(*l).cloned().map(|p| (*l, p))).collect() };
        let (pa, pb) = (take(a), take(b));
        let mut gone: Vec<usize> = pa.iter().chain(pb.iter()).map(|(l, _)| *l).collect();
        gone.sort_unstable_by(|x, y| y.cmp(x));
        for l in gone {
            self.doc.lines.remove(l);
        }
        for (target, parts) in [(a, pb), (b, pa)] {
            for (_, p) in parts {
                let sm = self.sm();
                self.doc.insert_part(&sm, target, p);
            }
        }
        self.selection.clear();
        self.changed();
        true
    }

    pub fn go_to_submodel(&mut self, name: &str) {
        if let Some(k) = self.doc.submodels().iter().position(|s| s.name.eq_ignore_ascii_case(name)) {
            self.model = k;
            self.selection.clear();
            self.refresh();
            self.step = self.step_count() - 1;
            self.fit_view();
            self.status = format!("Editing submodel {name}");
        }
    }

    /// Gives the selected submodel reference its own copy of the submodel. Returns the new name.
    pub fn unlink_submodel(&mut self) -> Option<String> {
        let l = *self.selection.first()?;
        let sub = self.doc.find_submodel(&self.doc.part(l)?.name)?;
        let stem = sub.name.trim_end_matches(".ldr").trim_end_matches(".mpd").to_string();
        let names: HashSet<String> = self.doc.submodels().iter().map(|s| s.name.to_lowercase()).collect();
        let new = (2..).map(|k| format!("{stem} {k}.ldr")).find(|n| !names.contains(&n.to_lowercase()))?;
        self.push_undo();
        let mut copy: Vec<Line> = self.doc.lines[sub.start..sub.end].to_vec();
        for line in copy.iter_mut() {
            if let Line::Raw(r) = line {
                let t = r.trim_start();
                if t.starts_with("0 FILE ") {
                    *r = format!("0 FILE {new}");
                } else if t.starts_with("0 Name:") {
                    *r = format!("0 Name: {new}");
                }
            }
        }
        if !matches!(copy.last(), Some(Line::Raw(r)) if r.trim() == "0 NOFILE") {
            copy.push(Line::Raw("0 NOFILE".into()));
        }
        self.doc.lines.extend(copy);
        if let Some(p) = self.doc.part_mut(l) {
            p.name = new.clone();
            p.orig = None;
        }
        self.changed();
        Some(new)
    }

    /// Moves every part of the edited model so the selection's centre is at the origin
    /// (rounded to the stud and plate grid so studs stay aligned).
    pub fn set_as_origin(&mut self) -> bool {
        if self.selection.is_empty() {
            return false;
        }
        let c = self.pivot_world();
        let d = -Vec3::new((c.x / 10.0).round() * 10.0, (c.y / crate::PLATE).round() * crate::PLATE, (c.z / 10.0).round() * 10.0);
        let sm = self.sm();
        let lines: Vec<usize> = (sm.start..sm.end).filter(|i| matches!(self.doc.lines[*i], Line::Part(_))).collect();
        self.push_undo();
        for l in lines {
            if let Some(p) = self.doc.part_mut(l) {
                p.m = Mat4::from_translation(d) * p.m;
                p.orig = None;
            }
        }
        self.changed();
        self.fit_view();
        true
    }

    /// Adds the main model of another file at the current step (one undo step).
    pub fn import_model(&mut self, path: &Path) -> Result<usize, String> {
        let (mut doc, custom) = crate::roundtrip::read_model(path)?;
        if doc.submodels().len() > 1 {
            return Err("it has submodels: choose Model as a submodel instead".into());
        }
        Places::of(path).changed(self.lib.places(), &mut doc);
        let mut parts: Vec<PartLine> = doc.lines.iter().filter_map(|l| if let Line::Part(p) = l { Some(p.clone()) } else { None }).collect();
        self.doc.glue_copies(&mut parts);
        if parts.is_empty() {
            return Err("it has no parts".into());
        }
        for (k, v) in custom {
            self.lib.custom.entry(k).or_insert(v);
        }
        let step = if self.all_steps && self.mode == Mode::Build { self.step_count() - 1 } else { self.step };
        self.push_undo();
        let mut sel = Vec::new();
        for mut p in parts.iter().cloned() {
            p.orig = None;
            let sm = self.sm();
            let (idx, n) = self.doc.insert_part(&sm, step, p);
            for s in sel.iter_mut() {
                if *s >= idx {
                    *s += n;
                }
            }
            sel.push(idx);
        }
        self.selection = sel;
        self.lib.clear_cache();
        self.changed();
        Ok(parts.len())
    }

    /// Writes the model as `kind` (ldraw, ldr, mpd, io, dae, pov, obj, stl, csv, xml/wantedlist,
    /// pdf). The export menus and MCP's export tool both come here.
    pub fn write_export(&mut self, kind: &str, p: &Path) -> Result<(), String> {
        self.write_export_with(kind, p, &Default::default()).map(|_| ())
    }

    /// Like `write_export`, with the 3D options (obj, stl); returns their triangle counts
    /// (before, after simplifying).
    pub fn write_export_with(&mut self, kind: &str, p: &Path, o: &crate::features::ExportOpts) -> Result<Option<(usize, usize)>, String> {
        use crate::features::{bricklink_xml, obj_export, parts_csv, stl_export};
        let mut counts = None;
        if o.only.as_ref().is_some_and(|s| s.is_empty()) {
            return Err("nothing is selected".into());
        }
        let bytes = match kind {
            "ldraw" | "ldr" | "mpd" => crate::roundtrip::ldraw_for_save(&self.lib, &self.doc, p),
            "dae" => collada_export(&mut self.lib, &self.doc).into_bytes(),
            "pov" => povray_export(&mut self.lib, &self.doc).into_bytes(),
            "csv" => parts_csv(&mut self.lib, &self.doc).into(),
            "xml" | "wantedlist" => bricklink_xml(&mut self.lib, &self.doc).into(),
            "stl" => {
                let (b, c) = stl_export(&mut self.lib, &self.doc, o);
                counts = Some(c);
                b
            }
            "obj" => {
                let mtl = p.with_extension("mtl");
                let mtl_name = mtl.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                let (obj, mtl_text, c) = obj_export(&mut self.lib, &self.doc, &mtl_name, o);
                counts = Some(c);
                std::fs::write(&mtl, mtl_text).map_err(|e| e.to_string())?;
                obj.into()
            }
            // Studio's Mosaic export (.mo) is its normal model save under another extension.
            "io" | "mo" => return self.io_bytes(None).write(p).map(|_| None),
            "lxf" | "lxfml" => {
                let map = crate::lxf::Mapping::find(self.lib.root.as_deref());
                let inst = collect_instances(&self.doc, &self.doc.submodels()[0]);
                let mut there = self.doc.clone();
                self.lib.places().changed(map.places(), &mut there);
                let text = crate::lxf::export(&collect_instances(&there, &there.submodels()[0]), &self.title, &map);
                if kind == "lxfml" {
                    text.into_bytes()
                } else {
                    let items: Vec<_> = inst.into_iter().map(|i| (i, crate::render::Look::Normal)).collect();
                    let mesh = crate::render::build_mesh(&mut self.lib, &items, true);
                    let png = crate::export::png_bytes(&crate::export::raster(&mesh, 256, 256, crate::export::VIEW_YAW, crate::export::VIEW_PITCH, [255, 255, 255]));
                    crate::lxf::lxf_zip(&text, &png)
                }
            }
            "pdf" => return crate::export::export_instructions(&mut self.lib, &self.doc, &self.ins, &self.title, p).map(|_| None),
            // `p` is a folder: page-001.png, page-002.png ...
            "png" => return crate::export::pages_png(&mut self.lib, &self.doc, &self.ins, &self.title, p, 150.0).map(|_| None),
            k => return Err(format!("unknown export format {k}")),
        };
        std::fs::write(p, bytes).map_err(|e| e.to_string())?;
        Ok(counts)
    }
}


impl crate::editor::Editor {
    /// The commands that need no window: the menus, keys and MCP's run_command all use this.
    /// False when `h` needs the window (a dialog, a panel) or isn't built yet.
    pub fn exec(&mut self, h: &str) -> bool {
        match h {
            "HandleNew" => self.set_doc(Document::new_empty("Untitled"), None, None, "Untitled".into()),
            "bc:OpenExample" => self.load_example(),
            "bc:ExampleCar" => self.load_car(),
            "HandleUndo" => self.undo(),
            "HandleRedo" => self.redo(),
            "HandleCut" => {
                self.copy();
                self.delete_selection();
            }
            "HandleCopy" => self.copy(),
            "HandlePaste" => self.paste(),
            "HandleDelete" => self.delete_selection(),
            "bc:DropToWorkplane" => self.drop_selection(),
            "bc:SplitJoint" => {
                let done = self.selected_joint().and_then(|l| self.split_joint(l)).is_some();
                self.status = crate::i18n::t(if done { "Apart: select one half and turn it with Hinge." } else { "Select a universal joint first." }).into();
            }
            "bc:Glue" => {
                self.glue_lines(&self.selection.clone());
            }
            // (with nothing selected to lay it round, they are clicked)
            "bc:Chain" if self.gears_for_chain(&self.selection.clone()).len() < 2 => self.set_tool(crate::tools::Tool::Chain),
            "bc:Chain" => {
                if let Err(e) = self.chain_round(&self.selection.clone(), None) {
                    self.status = crate::i18n::t(e).into();
                }
            }
            "bc:Unglue" => {
                self.unglue_lines(&self.selection.clone());
            }
            "bc:SelectAll" => {
                self.selection = self.instances.iter().map(|i| i.line).collect::<HashSet<_>>().into_iter().collect();
                self.mesh_dirty = true;
            }
            "InvertSelection" => self.invert_selection(),
            "HandleAddStep" => self.new_step(),
            "HandleRemoveStep" => {
                self.status = if self.remove_step_marker(false) { "Step removed: its parts joined the step before".into() } else { "Nothing to remove".into() }
            }
            "HandleMergeStep" => {
                self.status = if self.remove_step_marker(true) { "Merged the next step into this one".into() } else { "Nothing to merge".into() }
            }
            "HandleFlipSteps" => {
                self.status = if self.swap_with_next_step() { "Swapped this step with the next".into() } else { "No next step to swap with".into() }
            }
            "bc:StepBack" => {
                self.move_selection_to_step(-1);
            }
            "bc:StepForward" => {
                self.move_selection_to_step(1);
            }
            "bc:RemoveEmptySteps" => {
                let n = self.remove_empty_steps();
                self.status = format!("Removed {n} empty step(s)");
            }
            "HandleCreateIntoSubmodel" => {
                let name = self.new_submodel_name();
                if self.create_submodel(&name).is_some() {
                    self.status = format!("Created {name}");
                }
            }
            "HandleEditSubmodel" | "HandleViewSubmodel" | "HandleEditSubmodelOrAssemblyOrFlexiblePart" => {
                if let Some(name) = self.selected_submodel() {
                    self.go_to_submodel(&name);
                }
            }
            "HandleReleaseSubmodel" => {
                let n = self.release_submodel();
                self.status = if n == 0 { "Select a submodel first".into() } else { format!("Released {n} parts") };
            }
            "HandleUnlinkSubmodel" => {
                self.status = match self.unlink_submodel() {
                    Some(n) => format!("This copy now uses its own submodel {n}"),
                    None => "Select a submodel first".into(),
                }
            }
            "HandleReturnToMainModel" | "HandleReturnToUpperModel" => {
                self.model = 0;
                self.selection.clear();
                self.refresh();
                self.step = self.step_count() - 1;
                self.fit_view();
            }
            "HandleHideOrShow" => {
                let sel = self.selection.clone();
                self.set_hidden(&sel, true);
            }
            "HandleShowAll" => self.show_all(),
            "HandleShowOnlySelectedBricks" => {
                let keep: HashSet<usize> = self.selection.iter().copied().collect();
                let others: Vec<usize> = self.instances.iter().map(|i| i.line).filter(|l| !keep.contains(l)).collect();
                self.set_hidden(&others, true);
            }
            "HandleSetAsOrigin" => {
                self.status = if self.set_as_origin() { "The selection's centre is now the origin".into() } else { "Select parts first".into() }
            }
            "bc:PickColour" => {
                self.pick_colour_from_selection();
            }
            "bc:ReplaceColour" => {
                if let Some(from) = self.selected_parts().first().and_then(|l| self.doc.part(*l)).map(|p| p.color) {
                    let n = self.replace_colour(from, self.cur_color);
                    self.status = format!("Recoloured {n} part(s)");
                }
            }
            "HandleStabilityTest" => self.set_tool(crate::tools::Tool::Stability),
            "HandleZoomIn" => {
                self.cam.dist = (self.cam.dist * 0.8).max(20.0);
                self.mesh_dirty = true;
            }
            "HandleZoomOut" => {
                self.cam.dist = (self.cam.dist * 1.25).min(20000.0);
                self.mesh_dirty = true;
            }
            "HandleZoomToFit" => self.fit_view(),
            "bc:ZoomSelection" => self.zoom_to_selection(),
            "HandlePerspective" => {
                self.cam.ortho = !self.cam.ortho;
                self.mesh_dirty = true;
            }
            "bc:AllSteps" => {
                self.all_steps = !self.all_steps;
                self.mesh_dirty = true;
            }
            "bc:Seams" => {
                let on = !crate::render::seams_on();
                crate::render::set_seams(on);
                let mut s = crate::load_settings();
                s["seams"] = serde_json::json!(on);
                crate::save_settings(&s);
                self.mesh_dirty = true;
                self.status = format!("Seams between bricks: {}", if on { "on" } else { "off" });
            }
            "HandleInstMaker" | "HandleInstMaker2" => self.set_tool(crate::tools::Tool::Instruction),
            "HandleExitInstMaker" => self.mode = Mode::Build,
            "HandleAddSelectedBricksToRecent" => {
                let parts = self.selected_part_names();
                self.note_recent(&parts);
                self.status = format!("{} part(s) in Recent", parts.len());
            }
            "HandleAddSelectedBricksToSubmodelFolder" => {
                let parts = self.selected_part_names();
                let folder = self.submodel_folder_name();
                self.status = match self.add_to_folder(&folder, &parts) {
                    Ok(n) => format!("Added {n} part(s) to {folder}"),
                    Err(e) => e,
                };
            }
            "HandleReset" => {
                self.status = match self.layout(|ins, n| ins.reset(n)) {
                    Ok(()) => "Instruction layout back to one step per page".into(),
                    Err(e) => e,
                };
            }
            "HandlePartDesigner" => self.mode = Mode::Creator,
            "bc:TrueMirror" => self.mirror_selection(),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_of_the_original_has_a_menu_entry() {
        for h in STUDIO_HANDLERS {
            assert!(COMMANDS.iter().any(|c| c.handler == *h), "{h} missing from the menus");
        }
        for c in COMMANDS {
            assert!(c.handler == "-" || c.handler.starts_with("bc:") || STUDIO_HANDLERS.contains(&c.handler), "{} isn't a known command", c.handler);
            assert!(MENUS.contains(&c.menu.split('/').next().unwrap()), "{} has an unknown menu", c.label);
            assert!(!matches!(c.status, Status::NotYet | Status::Partial) || !c.note.is_empty(), "{} needs a note", c.label);
        }
    }

    #[test]
    fn align_names_follow_the_original() {
        let names: Vec<&str> = ALIGN.iter().map(|a| a.0).collect();
        assert_eq!(names, ["Left", "Right", "Top", "Bottom", "Near", "Far"]);
    }

    #[test]
    fn left_out_commands_stay_out_of_the_menus() {
        // Every BrickLink command needs an account: none is drawn, so the menu isn't either.
        assert!(COMMANDS.iter().filter(|c| c.menu == "BrickLink").all(|c| c.status == Status::Online));
        assert!(COMMANDS.iter().filter(|c| c.status == Status::Online).count() >= 14);
    }

    #[test]
    fn collada_and_povray_carry_every_triangle() {
        let mut lib = Library::new(None);
        let doc = Document::parse(b"1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n");
        let tris = crate::features::model_mesh(&mut lib, &doc).opaque.len() / 3;
        let dae = collada_export(&mut lib, &doc);
        let pov = povray_export(&mut lib, &doc);
        let dae_tris: usize = dae.match_indices("<triangles material=\"mat\" count=\"").map(|(i, m)| dae[i + m.len()..].split('"').next().unwrap().parse::<usize>().unwrap()).sum();
        let pov_tris: usize = pov.match_indices("face_indices { ").map(|(i, m)| pov[i + m.len()..].split(',').next().unwrap().trim().parse::<usize>().unwrap()).sum();
        assert!(tris > 0);
        assert_eq!((dae_tris, pov_tris), (tris, tris));
        assert!(dae.contains("<up_axis>Y_UP</up_axis>") && pov.contains("camera {"));
    }
}

/// The LDraw library download started from Settings: what it's doing, and how it ended.
// ponytail: one download at a time, in a global; fine for a once-in-a-while action.
static LIB_DL: std::sync::Mutex<Option<(String, Option<Result<PathBuf, String>>)>> = std::sync::Mutex::new(None);

/// A checkbox kept in the settings file under `key`.
fn setting_check(ui: &mut egui::Ui, key: &str, default: bool, label: &str) {
    let mut v = load_settings().get(key).and_then(|v| v.as_bool()).unwrap_or(default);
    if ui.checkbox(&mut v, label).changed() {
        let mut s = load_settings();
        s[key] = serde_json::json!(v);
        save_settings(&s);
    }
}