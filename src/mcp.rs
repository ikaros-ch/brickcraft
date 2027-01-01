//! Control over MCP (Model Context Protocol) and scripted runs.
//!
//! `--mcp`: a stdio MCP server (JSON-RPC 2.0, one message per line) with no window.
//! `--mcp --window`: the same server while the window is open; each call runs inside the window's
//! frame loop, so the model changes live. `--headless script.json`: a list of tool calls.
//! Every path goes through `call`, which uses the same Editor methods as the menus and tools.
//! stdout carries protocol messages only; anything else goes to stderr.

use crate::creator::{AccType, BottomType, BrickType, HoleType, Kind, Piece, StudType, Tool as CTool};
use crate::editor::Editor;
use crate::features::ViewPreset;
use crate::ldraw::*;
use eframe::egui;
use glam::{Mat4, Vec3};
use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

const PROTOCOL: &str = "2025-06-18";

const UNITS: &str = "Positions are in studs across (x, z; 1 stud = 20 LDraw units) and plates up (y; 1 plate = 8 LDU, a brick is 3 plates; up is positive), or raw LDraw units with units=\"ldu\" (y points down, as in LDraw files).";

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": description, "inputSchema": { "type": "object", "properties": properties, "required": required } })
}

fn xyz(extra: Value) -> Value {
    let mut p = json!({
        "x": { "type": "number", "description": "Across, in studs (or LDU)" },
        "y": { "type": "number", "description": "Up, in plates (or LDU, down positive)" },
        "z": { "type": "number", "description": "Depth, in studs (or LDU)" },
        "units": { "type": "string", "enum": ["studs", "ldu"], "description": "studs (default) or ldu" }
    });
    if let (Some(p), Some(e)) = (p.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    p
}

fn indices(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "integer" }, "description": desc })
}

/// Commands of the original that run without a window (MCP's run_command).
pub fn command_handlers() -> Vec<&'static str> {
    use crate::commands::{Status, COMMANDS, WINDOW_ONLY};
    let mut v: Vec<&str> = COMMANDS
        .iter()
        .filter(|c| matches!(c.status, Status::Done | Status::Partial) && c.handler != "-" && !WINDOW_ONLY.iter().any(|w| w.0 == c.handler))
        .map(|c| c.handler)
        .collect();
    v.sort();
    v.dedup();
    v
}

pub fn tool_list() -> Vec<Value> {
    let face = json!({ "type": "string", "enum": ["top", "bottom", "front", "back", "left", "right"], "description": "Which face of the part to work on (front = -z). Default top." });
    let element = json!({ "type": "integer", "description": "The component (from creator_list) to work on; default: the one under the point" });
    let commands = command_handlers().join(", ");
    let template = json!({ "type": "string", "enum": crate::ins::TEMPLATES.iter().map(|t| t.0).collect::<Vec<_>>(), "description": "Rows by columns of steps (OneByOne = one step)" });
    vec![
        tool("new_model", "Start a new, empty model (the old one is dropped without saving).", json!({ "title": { "type": "string" } }), &[]),
        tool("open_model", "Open a model: Studio .io (plain or password-protected), LDraw .ldr, .mpd or .dat, or LDD .lxf / .lxfml.", json!({ "path": { "type": "string" } }), &["path"]),
        tool("save_model", "Save the model. The extension picks the format: .io (Studio), .ldr or .mpd (LDraw). Unedited .io files keep every entry byte-for-byte.", json!({ "path": { "type": "string" } }), &["path"]),
        tool("model_info", "Title, file, part and step counts, submodels, size, selection, warnings and the parts library in use.", json!({}), &[]),
        tool("list_parts", &format!("The parts of the current submodel: index (the part's line in the model file, so the first part is not 0; use it with select and other tools; indices shift after adding or removing parts), part file, description, colour, step, position, hidden, selected. {UNITS}"), json!({ "units": { "type": "string", "enum": ["studs", "ldu"] }, "offset": { "type": "integer" }, "limit": { "type": "integer" } }), &[]),
        tool("search_palette", "Find parts in the parts palette by keyword, part number or size (\"2x4\", \"technic beam\", \"3001\"). Every word must match.", json!({ "query": { "type": "string" }, "limit": { "type": "integer" } }), &["query"]),
        tool("list_colors", "Every colour: LDraw code, name, hex, whether it is transparent, and its group: the basic colour it looks like (Red, Blue, Brown and tan, ...) or its kind (Transparent, Metallic and pearl, Rubber, ...).", json!({ "query": { "type": "string", "description": "Only colours whose name or group contains this" } }), &[]),
        tool("place_part", &format!("Add a part to the current step. x/z place the part's own LDraw origin (bricks and plates: the middle of their top; axles, gears and wheels: their centre); y is the height of its bottom above the ground (0 = on the ground). With units=\"ldu\", x/y/z are the origin itself in LDraw units (y down). rot turns it about the vertical axis in degrees: an axle lies along x at rot 0 and along z at rot 90 (rot 270 is the same line, its ends swapped). Returns the new part's index and `connected` (whether it joins another part; null for the only part in the model); when not connected, `why` names the nearest connector that would fit and how far to move. {UNITS}"), xyz(json!({ "part": { "type": ["string", "integer"], "description": "Part file or number, e.g. 3001 or 3001.dat (a Brick Creator export works at once)" }, "color": { "type": ["string", "integer"], "description": "LDraw colour code or name (default: the current colour)" }, "rot": { "type": "number" }, "rot_x": { "type": "number" }, "rot_z": { "type": "number" } })), &["part"]),
        tool("select", "Select parts: by indices, or mode all / none / same_part / same_colour / same_part_colour / connected (the last four start from index).", json!({ "indices": indices("Part indices"), "mode": { "type": "string", "enum": ["indices", "all", "none", "same_part", "same_colour", "same_part_colour", "connected"] }, "index": { "type": "integer" }, "add": { "type": "boolean", "description": "Add to the selection instead of replacing it" } }), &[]),
        tool("move_selection", &format!("Move the selected parts by dx, dy, dz. {UNITS}"), json!({ "dx": { "type": "number" }, "dy": { "type": "number" }, "dz": { "type": "number" }, "units": { "type": "string", "enum": ["studs", "ldu"] } }), &[]),
        tool("rotate_selection", "Turn the selected parts about their centre: axis x, y (vertical) or z, by degrees. Quarter turns land back on the stud grid.", json!({ "axis": { "type": "string", "enum": ["x", "y", "z"] }, "degrees": { "type": "number" } }), &["degrees"]),
        tool("hinge", "Hinge tool: turn the selection by degrees, + clockwise seen from the axis' + side. pivot 'joint' (default) turns about the pin, axle, hinge, ball or stud joining the selection to the rest, along that connector's axis (a ball: the given axis), and takes along what hangs only on the selection; 'centre', and a selection that nothing holds, turns about the selection's centre on axis x, y (up) or z. Returns the pivot used (LDraw coordinates).", json!({ "degrees": { "type": "number" }, "axis": { "type": "string", "enum": ["x", "y", "z"] }, "pivot": { "type": "string", "enum": ["centre", "joint"] } }), &["degrees"]),
        tool("delete_selection", "Delete the selected parts.", json!({}), &[]),
        tool("split_selection", "Split the selected bricks, plates and tiles into 1 x 1 parts of the same kind and colour, one per stud (the original's right-click Split). The new parts become the selection.", json!({}), &[]),
        tool("merge_selection", "Merge the selected bricks, plates or tiles into the one part that covers them (the original's right-click Merge). They must be the same kind, colour and height, face the same way up and fill one whole rectangle of studs.", json!({}), &[]),
        tool("clone_selection", &format!("Copy the selected parts, offset by dx, dy, dz (default: stacked on top). The copies become the selection. {UNITS}"), json!({ "dx": { "type": "number" }, "dy": { "type": "number" }, "dz": { "type": "number" }, "units": { "type": "string", "enum": ["studs", "ldu"] } }), &[]),
        tool("glue_parts", "Glue tool: these parts (default: the selection) stay together from now on, also where nothing connects them: moving, turning or connecting one brings the others along, and they count as connected. Each keeps its own colour and can be deleted on its own; overlaps are still reported. off: true lets these parts go again.", json!({ "indices": indices("Part indices"), "off": { "type": "boolean" } }), &[]),
        tool("split_joint", "Take Joint Apart: a whole universal joint (61903, 3712c01...) becomes its two halves and the cross between them, still joined, so that it can bend. Returns the lines: halves and cross. Not needed before connect: an end of a joint that sits on a shaft by its other end bends by itself towards the axle it is connected to.", json!({ "index": { "type": "integer" } }), &["index"]),
        tool("chain_round", "Chain round Gears: lays a closed chain of new links round these gears (default: the selection), or a tank's track round sprockets, each link in its place. The gears have to stand in one line on parallel axles (those of several sides, as of a tank, get a chain each) and must not mesh. In motion and play the chain turns them all and goes round, and a car can drive on its tracks. Links hang together only as a closed loop: don't take single ones out. A rubber tread is one part instead (such as 53992-f1 for wheels 12 studs apart, 43903-f1 for small ones 6 studs apart, 71965-f1 for 10): connect each of its Tyre connectors to the Rim of a wheel; the wheels turn it and a car drives on it.", json!({ "indices": indices("Part indices of the gears"), "part": { "type": "string", "description": "Which link: for gears 3711 (default) or 3873 (rubber-like tread), for sprockets (57519, 57520 or 42529) 88323 (default), 57518 or 69910" } }), &[]),
        tool("set_color", "Make a colour current and give it to the selected parts.", json!({ "color": { "type": ["string", "integer"] } }), &["color"]),
        tool("hide_parts", "Hide parts (default: the selection). Hidden parts stay in the file.", json!({ "indices": indices("Part indices") }), &[]),
        tool("show_parts", "Show hidden parts (default: all of them).", json!({ "indices": indices("Part indices") }), &[]),
        tool("undo", "Undo the last change.", json!({}), &[]),
        tool("redo", "Redo the last undone change.", json!({}), &[]),
        tool("add_step", "Start a new step at the end; parts placed next go into it.", json!({}), &[]),
        tool("remove_step", "Remove a step (1-based; default the current one). Its parts join the step before.", json!({ "step": { "type": "integer" } }), &[]),
        tool("goto_step", "Show the model up to a step (1-based) and make it current, or all steps.", json!({ "step": { "type": "integer" }, "all": { "type": "boolean" } }), &[]),
        tool("move_to_step", "Move parts (default: the selection) into a step (1-based).", json!({ "step": { "type": "integer" }, "indices": indices("Part indices") }), &["step"]),
        tool("import_model", "File > Import: adds another model file (.io, .ldr, .mpd, .dat) to the open one, in the current step. It comes in as one submodel beside the model, with its own steps, submodels, custom parts and cables, and is selected (move_selection, connect and rotate_selection then move all of it). loose: true adds its parts one by one where they are in that file instead; not for a file with submodels.", json!({ "path": { "type": "string" }, "loose": { "type": "boolean" } }), &["path"]),
        tool("create_submodel", "Turn the selected parts into a submodel; they stay where they were.", json!({ "name": { "type": "string" } }), &[]),
        tool("release_submodel", "Unpack the selected submodel back into separate parts.", json!({}), &[]),
        tool("list_submodels", "The model's submodels with their part counts; which one is being edited.", json!({}), &[]),
        tool("check_model", "Connectivity and collision warnings: parts not connected to anything, parts overlapping, missing parts.", json!({}), &[]),
        tool("render_cartoon", "A cartoon picture of the model: flat bands of light and dark outlines (same camera args as render_view: view, yaw, pitch, step, fit, width, height, path). Optional look: bands (light steps, 3), ambient (darkest tone 0..1, 0.45), outline_width (px, 2; 0 = none), outline_color [r,g,b], light [x,y,z] direction towards the light (y points down), saturation (1.25), background [r,g,b(,a)], crease (0.6; lower = fewer inner lines), depth_edge (0.02), supersample (2).", json!({ "view": { "type": "string" }, "yaw": { "type": "number" }, "pitch": { "type": "number" }, "step": { "type": "integer" }, "fit": { "type": "boolean" }, "width": { "type": "integer" }, "height": { "type": "integer" }, "path": { "type": "string" }, "bands": { "type": "integer" }, "ambient": { "type": "number" }, "outline_width": { "type": "number" }, "outline_color": { "type": "array" }, "light": { "type": "array" }, "saturation": { "type": "number" }, "background": { "type": "array" }, "crease": { "type": "number" }, "depth_edge": { "type": "number" }, "supersample": { "type": "integer" } }), &[]),
        tool("export", "Write the model to a file: ldr, mpd, io, obj (with .mtl), stl, dae (Collada), pov (POV-Ray), csv (parts list), wantedlist (BrickLink XML), lxf / lxfml (LDD) or pdf (building instructions).", json!({ "format": { "type": "string", "enum": ["ldr", "mpd", "io", "mo", "obj", "stl", "dae", "pov", "csv", "wantedlist", "lxf", "lxfml", "pdf"] }, "path": { "type": "string" }, "selected_only": { "type": "boolean", "description": "obj/stl: only the selected parts (default: every visible part; hidden parts are never exported)" }, "simplify": { "type": "string", "enum": ["off", "normal", "aggressive"], "description": "obj/stl: drop faces nobody can see (between touching parts, sealed cavities) and join equal corners; aggressive also drops tiny slivers. Default off. The result gives triangles before and after." }, "stl_colour": { "type": "boolean", "description": "stl: write per-triangle colours (VisCAM/SolidView; some programs ignore them). Default true." } }), &["format", "path"]),
        tool("run_command", &format!("Run a menu command of the original by its handler name. Available: {commands}."), json!({ "handler": { "type": "string" } }), &["handler"]),
        tool("render_view", "A picture of the model (PNG), drawn with the GPU and no window, or photoreal: true for the path-traced render (File > Render Image's Photo Realistic: quality Draft/Medium/High/Ultra or samples, lighting studio/daylight/sunset/cloudy/night/dark/black, background environment/transparent/#rrggbb, floor shadow, depth_of_field 0-1, denoise, exposure). Optionally saved to path.", json!({ "photoreal": { "type": "boolean" }, "quality": { "type": "string", "enum": ["Draft", "Medium", "High", "Ultra"] }, "samples": { "type": "integer" }, "lighting": { "type": "string", "enum": ["studio", "daylight", "sunset", "cloudy", "night", "dark", "black"], "description": "black = Absolute Dark: only parts that give off light are seen" }, "background": { "type": "string" }, "floor": { "type": "boolean" }, "depth_of_field": { "type": "number" }, "denoise": { "type": "boolean" }, "gpu": { "type": "boolean", "description": "Render on the graphics card (default true; the CPU when there is none)" }, "gpu_index": { "type": "integer", "description": "Which graphics card when there are several: 0 = the best one (default), 1, 2... = the cards in the Render window's list" }, "surroundings": { "type": "string", "description": "showroom, studs (endless studded plate), technic (endless Technic floor with pin holes), forest, forest_night, or the path of an OBJ file" }, "surroundings_color": { "type": "string", "description": "#rrggbb colour of the studs or technic floor" }, "surroundings_size": { "type": "number" }, "fall_to_ground": { "type": "boolean", "description": "Photoreal: the model drops onto the floor and tips over until it rests the way it would really land" }, "cables_fall": { "type": "boolean", "description": "Photoreal: cables, hoses and strings hang down and lie on the ground, still connected (the model keeps its own)" }, "focus": { "type": "number", "description": "Depth of field: the sharp distance from the camera (LDU)" }, "exposure": { "type": "number" }, "ambient_occlusion": { "type": "number", "description": "darker corners where parts meet, 0 to 1 (0.7)" }, "width": { "type": "integer" }, "height": { "type": "integer" }, "view": { "type": "string", "enum": ["iso", "front", "back", "left", "right", "top", "bottom", "current"], "description": "LDraw's sides: front looks from -z towards +z (+x to the right), back from +z, left from -x, right from +x, top from above. These are the model file's sides, not a car's: a car built along x has its nose at left or right." }, "yaw": { "type": "number", "description": "Degrees about the vertical, instead of view: the camera sits on the side (sin yaw, cos yaw) in x and z, so 90 looks from +x, -90 from -x, 0 from +z, 180 from -z" }, "pitch": { "type": "number", "description": "Degrees, instead of view" }, "step": { "type": "integer", "description": "Show the model up to this step (1-based); default all" }, "fit": { "type": "boolean", "description": "Frame the whole model (default true)" }, "path": { "type": "string" } }), &[]),
        tool("page_list", "Instruction pages: paper size, and for each page its template, the steps on it, its boxes (step picture, parts list, submodel callout, step number) and its texts, arrows and pictures. Page positions are mm from the page's top-left corner.", json!({}), &[]),
        tool("page_add", "Add an instruction page with a template (how many steps it holds); steps flow on through the pages.", json!({ "at": { "type": "integer", "description": "Page number it becomes (default: last)" }, "template": template.clone() }), &[]),
        tool("page_remove", "Remove an instruction page; its steps flow on to the next pages.", json!({ "page": { "type": "integer" } }), &["page"]),
        tool("page_template", "Change how many steps a page holds; steps flow on through the pages.", json!({ "page": { "type": "integer" }, "template": template }), &["page", "template"]),
        tool("page_layout", "Move or size a box on a page by hand (mm): a step's picture, parts, callout or number box (slot = which step on the page, 1-based), or a text, arrow or picture by its id.", json!({ "page": { "type": "integer" }, "box": { "type": "string", "description": "picture, parts, callout, number, or an item id from page_list" }, "slot": { "type": "integer" }, "x": { "type": "number" }, "y": { "type": "number" }, "w": { "type": "number" }, "h": { "type": "number" } }), &["page", "box", "x", "y"]),
        tool("add_text", "Put text on an instruction page at x, y (mm from the top-left).", json!({ "page": { "type": "integer" }, "text": { "type": "string" }, "x": { "type": "number" }, "y": { "type": "number" }, "w": { "type": "number" }, "h": { "type": "number" }, "size": { "type": "number", "description": "Font size (Studio pixels, default 20)" }, "bold": { "type": "boolean" }, "color": { "type": "string", "description": "#RRGGBB" } }), &["page", "text", "x", "y"]),
        tool("add_arrow", "Draw an arrow on an instruction page through points (mm), the head at the last one.", json!({ "page": { "type": "integer" }, "points": { "type": "array", "items": { "type": "array", "items": { "type": "number" } } }, "thickness": { "type": "number", "description": "Studio pixels (default 4)" }, "color": { "type": "string" } }), &["page", "points"]),
        tool("add_image", "Put a picture (PNG or JPEG file) on an instruction page; it is stored inside the .io.", json!({ "page": { "type": "integer" }, "path": { "type": "string" }, "x": { "type": "number" }, "y": { "type": "number" }, "w": { "type": "number" }, "h": { "type": "number" } }), &["page", "path", "x", "y", "w"]),
        tool("remove_item", "Remove a text, arrow or picture from a page by its id.", json!({ "page": { "type": "integer" }, "id": { "type": "string" } }), &["page", "id"]),
        tool("page_setup", "Paper (A4, A3, A2, Letter, Legal, Tabloid), portrait or landscape, margins in mm, and highlight_new: draw earlier steps' parts paler in step pictures so the new parts stand out.", json!({ "paper": { "type": "string" }, "portrait": { "type": "boolean" }, "margin": { "type": "number" }, "highlight_new": { "type": "boolean" } }), &[]),
        tool("page_undo", "Undo the last change to the instruction pages (redo=true to redo).", json!({ "redo": { "type": "boolean" } }), &[]),
        tool("instructions_guide", "Read this before making building instructions: how to plan steps, views and pages so a builder (often a child) can follow them, and how to check the result.", json!({}), &[]),
        tool("export_instructions", "Write the instructions as laid out: a PDF file, or PNG pages (page-001.png ...) into a folder.", json!({ "format": { "type": "string", "enum": ["pdf", "png"] }, "path": { "type": "string" } }), &["path"]),
        tool("add_reference_image", &format!("Put a picture (PNG or JPEG file) in the building area to build over: on the ground or standing (front / side). It is kept in the .io. {UNITS}"), xyz(json!({ "path": { "type": "string" }, "width": { "type": "number", "description": "Width in studs (default 20)" }, "facing": { "type": "string", "enum": ["ground", "front", "side"] }, "opacity": { "type": "number", "description": "0 to 1 (default 0.6)" } })), &["path"]),
        tool("list_reference_images", "The reference images: name, centre, size (studs), facing, opacity, hidden, locked.", json!({}), &[]),
        tool("set_reference_image", &format!("Move, size, fade, hide or lock a reference image (index from list_reference_images, 1-based). {UNITS}"), xyz(json!({ "index": { "type": "integer" }, "width": { "type": "number" }, "facing": { "type": "string", "enum": ["ground", "front", "side"] }, "opacity": { "type": "number" }, "hidden": { "type": "boolean" }, "locked": { "type": "boolean" } })), &["index"]),
        tool("remove_reference_image", "Remove a reference image (1-based index).", json!({ "index": { "type": "integer" } }), &["index"]),
        tool("list_connectors", "The connectors of a part (index from list_parts): kind (stud, anti-stud, pin, hole, axle...), position (world LDU, where the part now stands, LDraw axes: y points down), axis, and length: how far a pin, axle or hole runs along its axis from the position ([from, to] in LDU; a gear can go anywhere along an axle). Use their numbers with connect.", json!({ "index": { "type": "integer" } }), &["index"]),
        tool("connect", "Connect tool: move part `index` so its connector `from` sits on connector `to` of part `onto`, turned to fit (a stud on an anti-stud, a pin or axle in a hole, a screw through a hole up to its head, a Tyre on a Rim of its size, a micro:bit's Edge in a board's EdgeSlot, a module's I2cPins in an I2cPort). An end (AxleHole) of a universal joint whose other end is on a shaft bends up to 45° to take the axle `to`, and slides along its shaft to where the two lines meet.", json!({ "index": { "type": "integer" }, "from": { "type": "integer" }, "onto": { "type": "integer" }, "to": { "type": "integer" } }), &["index", "from", "onto", "to"]),
        tool("add_flexible", "Model > Flexible part: a cable, hose, string or rubber band bent between two connectors (indices from list_parts, connector numbers from list_connectors). A cable/hose/string leaves each end along its connector and sags with slack (0..1). It goes round the parts in its way; falls: true lets it hang down from both ends and lie on the ground (the lowest point of the other parts), still connected. A band loops round the two axles or pulleys (its size from the parts there). LEGO's cables: ev3 between two Ev3 sockets (EV3 and NXT bricks, motors, sensors); powered up for WeDo 2.0 and SPIKE, from a motor's or sensor's PoweredUpWire to a PoweredUpPort on a hub; power functions from a PowerFunctionsWire to a PowerFunctionsPort (battery box, receiver, switch, or the plug of another such cable). These take the colour of the wire they start at (EV3: black) unless color is given. Other kinds come with bundles (the bundles tool; the robotic-bricks bundle has the ELECFREAKS ones: rj11, servo, motor, 3pin, 4pin) or are made with the flexible_kind tool, which also lists every kind there is and the sockets each goes to. They are laid again when a part they are connected to moves or another one gets in their way. Returns the new part's index, its file name, its length in studs, whether its way is clear, and the parts it goes through when there is no clear way. Flexible parts are left out of the connection and collision checks.", json!({ "kind": { "type": "string", "description": "cable, hose, string, band, ev3, powered up, power functions, or a kind of a bundle or your own" }, "from_index": { "type": "integer" }, "from_connector": { "type": "integer" }, "to_index": { "type": "integer" }, "to_connector": { "type": "integer" }, "slack": { "type": "number" }, "falls": { "type": "boolean" }, "color": { "type": ["string", "integer"] } }), &["kind", "from_index", "from_connector", "to_index", "to_connector"]),
        tool("lay_flexible", "Lays flexible parts of the model again (one undo step): round the other parts, or with falls: true down onto the ground. For cables that run through parts, and to switch between the two. Without slack or falls each keeps its own. Rubber bands stay as they are, and so do cables inside a submodel (edit that one to lay them). Returns for each the same as add_flexible.", json!({ "indices": indices("The flexible parts (default: all of them)"), "slack": { "type": "number" }, "falls": { "type": "boolean" } }), &[]),
        tool("flexible_kind", "Your own kinds of cable or hose for add_flexible. action list: every kind there is, with the sockets each end goes to. save: makes one, or changes the one with the same id (made from its name when not given). remove: takes one of your own away (id); cables already in models stay. start and end: { sockets: names of the sockets that end fits (see cable_socket; the start and end may differ, and without end both are alike), plug: a part's file name, or LDraw lines (x right, y down, z out of the socket, its place at 0 0 0; 16 is the cable's colour), or nothing for loose wires, and for a part: cable_side: the side the cable leaves it from (x, -x, y, -y, z, -z), depth: LDU of it inside the socket, turn: quarter turns about the cable, color; sticks_out: how far out of the socket the cable starts (worked out for a part) }. Without start it goes between any two connectors and hangs with slack. wires: LDraw colours from left to right (16: the colour it is placed in; \"0x2RRGGBB\" for any other). Sizes in LDU (1 mm is 2.5): thickness of a wire, pitch from wire to wire at a plug, twist: the length they go once round each other in; flat: times as wide as thick; ribs: ribbed like a hose.", json!({ "action": { "type": "string", "enum": ["list", "save", "remove"] }, "id": { "type": "string" }, "name": { "type": "string" }, "hint": { "type": "string", "description": "What the Flexible tool asks for first" }, "start": { "type": "object" }, "end": { "type": "object" }, "wires": { "type": "array", "items": { "type": ["integer", "string"] } }, "thickness": { "type": "number" }, "flat": { "type": "number" }, "pitch": { "type": "number" }, "twist": { "type": "number" }, "ribs": { "type": "boolean" } }), &["action"]),
        tool("cable_socket", "Your own sockets on a part (its file name, any part of the library or your own): where a cable plugs in. Every copy of the part has them, also in other models. action list: all its sockets, and which are your own. add: name (letters, digits, - and _; your cable's start and end ask for it), the place x y z and the way it opens ax ay az in the part's own LDraw coordinates (LDU, y down), turn: quarter turns that bring the plug's top up. remove: your own with that name, or only the one at x y z.", json!({ "action": { "type": "string", "enum": ["list", "add", "remove"] }, "part": { "type": "string" }, "name": { "type": "string" }, "x": { "type": "number" }, "y": { "type": "number" }, "z": { "type": "number" }, "ax": { "type": "number" }, "ay": { "type": "number" }, "az": { "type": "number" }, "turn": { "type": "number" } }), &["action", "part"]),
        tool("gear_ratios", "Build > Gear Ratios as data: every gear (teeth, train, speed for one turn of its train's driver, negative = turns the other way), the meshing pairs, those on one chain, the gears sharing an axle, and each train's driver and overall ratio. Where motors drive a train, its `power` is what they do together at the driver (`rpm` with nothing to turn, `torque_ncm` when held fast; `at_wheels`: what reaches its wheels), and each gear's `most` is what reaches it, as if nothing were lost to friction; either side of a differential gets half the torque. The axles of a differential turn as fast as its case (straight on); its small gears between them don't turn then.", json!({}), &[]),
        tool("movement", "Movement tool as data: every motor and servo that turns something. For a servo the angles it knows (from, to) and the one it stands at as the model is built; `clear` is how far each can turn before another part is in its way, and `stops` those parts. Use it to choose a servo's angles for a program. `springs` are the shock absorbers that can move, with how far each can be squeezed (mm); with weight (grams on all wheels together) also how far each is squeezed then. In a `realistic` project (a switch of play) `no_power` says why a motor has none, e.g. that no cable leads to a hub. A gearbox: `driving_rings` lists each ring that slides on a joiner, the gears it can go into, the one it is `in` now (null: out of gear, nothing is passed on) and the fork or catch that pushes it; a servo that pushes one has `gears`, the angles to turn it `at` and the gears that are in there (none: out of gear).", json!({ "weight": { "type": "number" } }), &[]),
        tool("play", "The Play workspace as data: drives the model about on an endless floor, with its weight, tyre grip and the real strength of its motors. Drives on for `seconds` from where it is (0 only looks) with ahead / right (-1 to 1) or brake. Returns the speed (m/s), the place (studs from the start: ahead, right) and which way it looks (degrees to the right of the start), whether it stands on its wheels, in which gear its `driving_rings` are (a servo that changes gear has `gears`; each press of its key goes one gear on, or send it `at` one with turn_to), grams on the front and rear wheels, how well each kind of `tyres` grips now on every ground (1: sideways as hard as it weighs; smooth ones best on a road, open treads off it, wide ones better where it is soft), what each motor does (`now` and at `most`: rpm, torque in newton centimetres and watts), and in `trouble` why it can't drive. Things can stand on the floor to climb, hit, push or lift (`things`, `playground`); `floor` lists them and which were knocked over or pushed away. What stands on a track, a course or a playground falls apart when a car runs into it. A kart track with a lap clock can lie there too (`track`), and parts can break off in a crash (`break_off`). In a derby arena (make_playground, example derby) other cars ram this one and each other. Use it to see whether a car works before it is built. No car yet: run_command bc:ExampleCar opens a small one. picture: true also gives a picture.", json!({ "seconds": { "type": "number", "description": "0 to 30" }, "ahead": { "type": "number" }, "right": { "type": "number" }, "brake": { "type": "boolean" }, "clutch": { "type": "number", "description": "how far the clutch of a petrol engine is held open, 0 to 1. With ahead: 1 the engine revs up freely meanwhile; a next call without it lets it grip all at once (a clutch kick), which makes the driven wheels slide" }, "motors": { "type": "object", "description": "turns the other motors: their index and -1 to 1, e.g. {\"12\": 1}" }, "power": { "type": "number", "description": "how strong the motors are, 0.5 to 5; 1 as the real ones" }, "press": { "type": "object", "description": "drives with keys as they are bound (with two players only those of the first), each pressed 0 to 1 all that time, e.g. {\"key:W\": 1, \"pad:lx+\": 0.5}" }, "controls": { "type": "object", "description": "binds keys and saves them in the model. For the whole car: {\"car\": {\"ahead\": [\"key:W\", \"pad:r2\"]}} (ahead, back, left, right, brake, clutch); for a motor by its index (a part with two: \"3 left\"): {\"12\": {\"one_way\": [\"key:I\"], \"other_way\": [\"key:K\"], \"own_keys\": true (it no longer drives the car), \"speed\": 0.05 to 1, \"turned\": true, \"let_go\": \"stays\", \"back\" (a servo; one on a stick, a trigger or the mouse then stands as far as that is pushed) or \"goes_on\", \"from\" / \"to\": degrees of a servo, \"angles\": [{\"at\": 45, \"keys\": [\"key:1\"]}] (one press turns it to exactly that angle, where it stays)}}. Names: key:A, key:ArrowUp, key:Space; mouse:left, right, middle, wheel-up, x- x+ y- y+ (the mouse's place); pad:south east west north (A B X Y or cross circle square triangle), l1 r1 l2 r2 l3 r3, up down left right, lx- lx+ ly- ly+ rx- rx+ ry- ry+ (sticks)" }, "first_controls": { "type": "boolean", "description": "all keys as they were at first" }, "again": { "type": "string", "enum": ["start", "upright"], "description": "first put it back to the start, or on its wheels where it is" }, "turn_to": { "type": "object", "description": "turns servos (or other motors with keys of their own) to an exact angle in degrees, where they stay: their index and the angle, e.g. {\"12\": 45}. Let some seconds pass for it" }, "visit": { "type": "string", "enum": crate::motion::machines::Kind::ALL.map(|k| k.word()), "description": "puts the car before that machine of the floor (`machines` in the answer lists them and what they show). Drive onto a lift, scales, press or shaker and stop there; the cannon shoots at once, and `rivals` ram the car as soon as it drives into their arena (`cars` lists where each is and how much it still holds, in percent)" }, "rewind": { "type": "number", "description": "first let it go back the way it came, with all that it pushed, by so many seconds of driving (as holding R does); it stands there whole" }, "turn_round": { "type": "boolean", "description": "its other end is the front" }, "engine": { "type": "boolean", "description": "starts its petrol engine (true) or stops it (false) first; it takes about a second to run. A car with one goes nowhere before. `engine` in the answer tells how it runs, and what it lacks when realistic" }, "players": { "type": "integer", "description": "1, or 2: then a second car like this one (or another one: `model` in `second`) stands beside it, for a second person. Both are in the same place: they push each other and the same things, and each has their own lap clock. again: start puts both back" }, "second": { "type": "object", "description": "what the second player does meanwhile: ahead, right, brake, press, motors, turn_to, again, rewind, camera and far as for the first. model: what they drive, the path of another model file (.io, .ldr, .mpd), \"example\" or \"same\" (the same car as the first); it stays until another is chosen, and that file is not changed. Their keys are the arrows and 0; controls has car2 for them, and one_way2, other_way2 and keys2 for a motor. Another model has controls and turn_round of its own in here, with the indices of its own parts, which `second.motors` in the answer tells. `second` in the answer tells of their car, with its place from the first car's start" }, "things": { "type": "array", "description": "puts these on the floor as well, and saves them in the model: {\"kind\": \"ramp\" (it rises ahead), \"bumps\", \"stairs\", \"wall\", \"cone\", \"ball\", \"brick\", \"brick-wall\" (loose bricks), \"light\" (bricks that shine) or \"model\", \"at\": [ahead, right] in studs from the start, \"turn\": degrees to the right, \"size\": 0, 1 or 2, \"colour\": a code; a model: \"file\": its path, \"loose\": true (the car can push it)}. Without `at` it goes to a free place ahead", "items": { "type": "object" } }, "playground": { "type": "boolean", "description": "puts some of everything ahead of the car" }, "clear_floor": { "type": "boolean", "description": "first takes away all that was put there" }, "track": { "description": "lays a kart track with a lap clock and takes away what else stood there (`things` of the same call are put on it), 0 small, 1 medium (a lap of about 106 m) or 2 large; false takes it away. The car begins at its start. `track` in the answer then tells the laps, the time now, the next checkpoint and the best time, and `line` is the middle of the road, [ahead, right] in studs from the start" }, "offroad": { "description": "the same with an off-road course: hills, washboard, stones, mud, a ford, logs and a jump on a lap of about 16 m. 0 small, 1 medium, 2 large, or false. make_playground makes others" }, "line": { "type": "boolean", "description": "tells the line of the lap again" }, "layout": { "type": "string", "enum": ["full", "fast", "outer", "inner", "short"], "description": "which way round the track, inner being the shortest" }, "break_off": { "type": "boolean", "description": "parts that are not held well fall off in a hard crash, also with what stands beside a track; `fell_off` lists their indices, and again puts the car together. The model never changes" }, "realistic": { "type": "boolean", "description": "motors run only with a cable to a hub, a battery box or a board that has power (a micro:bit or CLUE in its slot), and cables tear when pulled too far or hit hard; `no_power` says of each motor why it has none. Also switches break_off on, and is saved in the model" }, "sky": { "type": "string", "enum": ["daylight", "sunset", "cloudy", "night", "plain"], "description": "the sky and its light, also of a photo-real picture; at night lamps and glowing parts light up what is round them" }, "camera": { "type": "string", "enum": ["behind", "beside", "above", "minifig"], "description": "where the picture is taken from; minifig: with the eyes of the one that sits in the car" }, "far": { "type": "number", "description": "how far from the car, in studs" }, "look_at": { "type": "array", "items": { "type": "number" }, "description": "a picture of this place instead of the car: [ahead, right] in studs from the start" }, "look_turn": { "type": "number", "description": "which way that picture looks, degrees to the right" }, "picture": { "type": "boolean" }, "picture_size": { "type": "array", "items": { "type": "integer" }, "description": "[wide, high] in points, 900 by 600 if not given" }, "photoreal": { "type": "boolean", "description": "that picture photo-real (path-traced): the car as it stands at that moment, on the track, the course or the floor with all that is there; quality or samples, lighting (that of the sky if not given), background, depth_of_field, exposure and gpu as in render_view" }, "quality": { "type": "string", "enum": ["Draft", "Medium", "High", "Ultra"] }, "samples": { "type": "integer" }, "lighting": { "type": "string", "enum": ["studio", "daylight", "sunset", "cloudy", "night", "dark", "black"] }, "background": { "type": "string" }, "depth_of_field": { "type": "number" }, "exposure": { "type": "number" }, "ambient_occlusion": { "type": "number", "description": "darker corners where parts meet, 0 to 1 (0.7)" }, "gpu": { "type": "boolean" }, "path": { "type": "string", "description": "saves the picture there too (PNG)" }, "sound": { "type": "string", "description": "saves what is to be heard in these seconds as this file (WAV): motors, tyres, crashing bricks and the bell of the lap clock" } }), &[]),
        tool("make_playground", "Makes a place for Play from a description: an off-road course, a race track with hills, a parkour, a derby arena with cars that ram each other, a showroom... Hills, roads, water, walls, signs, trees; cars feel all of it. Read playground_guide first. It needs a car in the open model (run_command bc:ExampleCar opens one). Without anything to lay it tells what lies there now. Returns its size, roads, `look_at_this` (what looks like a mistake), and pictures. It is kept in the model; `save` also puts it in the person's list in Play (More places).", json!({
            "playground": { "type": "object", "description": "all of it: {\"name\", \"ground\": {...}, \"build\": [...], \"things\": [...]}" },
            "example": { "type": "string", "enum": crate::play::land::OWN.iter().map(|o| o.0).collect::<Vec<_>>(), "description": "begins with one that BrickCraft has" },
            "open": { "type": "string", "description": "begins with one that was saved: its name, or a file" },
            "change": { "type": "object", "description": "changes what lies there, or what one of the others began with: {\"name\": \"...\", \"ground\": {only the keys that change}, \"replace\": {\"3\": {...}}, \"remove\": [5, 6], \"add\": [...], \"things\": [...]}. The numbers are places in `build`, from 0, as it was before" },
            "describe": { "type": "boolean", "description": "gives its whole description too (always with `example`, `open` and without anything to lay)" },
            "save": { "type": "boolean", "description": "saves it under its name, once it is done" },
            "replace_saved": { "type": "boolean", "description": "saves it even if another one has that name" },
            "picture": { "type": "boolean", "description": "a picture of all of it from above (true if not given)" },
            "views": { "type": "array", "items": { "type": "array", "items": { "type": "number" } }, "description": "up to 6 more pictures of places on it: [ahead, right, which way it looks in degrees to the right, how far away in studs], e.g. [[0, 0, 30, 120]]" }
        }), &[]),
        tool("playground_guide", "Read this before make_playground: how to describe a playground, an off-road course or a showroom, what works well, and how to check it.", json!({}), &[]),
        tool("stability_check", "Stability: which parts are not attached to the main build (they would fall off).", json!({}), &[]),
        tool("clutch_power_check", "Stability test (Studio's): centre of mass and clutch power. Each connected structure's weighted centre is checked against the box of the parts on its floor (ratio > 1 = tips over). Then every joint is weighed against the parts hanging on it. Returns warnings (keys 0-1, painted 320/4), cautions (keys 2-3, painted 5/351), the marked part indices with their colour, and per structure: tips, ratio, centre_of_mass, floor_min/max and its indices.", json!({}), &[]),
        tool("import_3d_model", "File > Import > 3D model (Studio's sculpture): turn an OBJ or STL file into bricks, one cell per 1x1 brick, beside the model in a new step. size = studs across the wider flat side; wall = brick thickness of the walls (0 = shell only); base = solid layers at the bottom; up = the file's up axis (default +Z for STL, +Y for OBJ). Colours come from the OBJ's texture or material colours, else white.", json!({ "path": { "type": "string" }, "size": { "type": "integer" }, "wall": { "type": "integer" }, "base": { "type": "integer" }, "up": { "type": "string", "enum": ["+X", "+Y", "+Z", "-X", "-Y", "-Z"] }, "merge": { "type": "boolean", "description": "Merge into bigger bricks (default true)" }, "bricks": { "type": "array", "items": { "type": "string" }, "description": "Bricks merging may use, e.g. [\"1x2\", \"2x4\"] (default all; 1x1 always)" }, "layer_colours": { "type": "boolean" }, "steps": { "type": "boolean", "description": "A step per layer (default true)" }, "submodel": { "type": "boolean" } }), &["path"]),
        tool("tutorial", "Help > Start Tutorial (the snail build). action: start (puts the open model aside, stage 1), next, prev, goto (with stage 1-19; builds that stage's scene), status, finish (brings the model back). Returns the stage, its title and text, and whether its mission check passes now. search = the palette search text, for the search mission (stage 11).", json!({ "action": { "type": "string", "enum": ["start", "next", "prev", "goto", "status", "finish"] }, "stage": { "type": "integer" }, "search": { "type": "string" } }), &["action"]),
        tool("recent_parts", "The recently used parts (newest first).", json!({}), &[]),
        tool("palette_folders", "The palette folders and the parts in each.", json!({}), &[]),
        tool("check_for_updates", "Help > Check for Updates: the newest BrickCraft release on GitHub , whether it is newer than this one, and its notes. Also, for each installed bundle, its newest release on GitHub.", json!({}), &[]),
        tool("install_update", "Download the newest release's brickcraft.exe and put it in place of this program (the running one is renamed aside). It is used from the next start. Refused for development builds and when nothing newer exists.", json!({}), &[]),
        tool("color_check", "Color Validator: parts of the current submodel in a colour LEGO doesn't make them in (from the Studio install's element list), grouped by part and colour, each with its part indices and up to 6 colours it is made in (nearest first); repaint with set_color. Also how many parts couldn't be checked.", json!({}), &[]),
        tool("part_numbers", "What a motor or a tyre can do, as BrickCraft tells it when the mouse points at one. A motor: for each of its outputs `rpm` with nothing to turn, `torque_ncm` when it is held fast (newton centimetres) and the most `watts` in between; `measured` false: nobody measured it, the numbers are a guess. A tyre: its tread, how wide it treads and how well it grips on every ground with the usual weight for its width (1: sideways as hard as it weighs). In play the same is told of the car as it drives.", json!({ "part": { "type": "string" } }), &["part"]),
        tool("part_colors", "The LDraw colours a part is made in (Studio's element list).", json!({ "part": { "type": "string" } }), &["part"]),
        tool("page_style", "Instruction page look (Studio's Page Design > Format, or Global Style without page): fill (page background [r,g,b] or null), border ([r,g,b] or null), border_px, radius_px (rounded corners), sep_cols / sep_rows (lines between the step slots), sep_px, sep_color, spacing_mm [across, down] between slots. Give only what changes; reset: true takes a page back to the global style. Returns the page list.", json!({ "page": { "type": "integer" }, "fill": {}, "border": {}, "border_px": { "type": "number" }, "radius_px": { "type": "number" }, "sep_cols": { "type": "boolean" }, "sep_rows": { "type": "boolean" }, "sep_px": { "type": "number" }, "sep_color": { "type": "array" }, "spacing_mm": { "type": "array" }, "reset": { "type": "boolean" } }), &[]),
        tool("page_step_view", "The camera of a step's picture on an instruction page (Studio's Step Editor view): yaw (turn, degrees), turn (degrees added to the yaw: 90 turns the model a quarter), pitch (tilt, -89..89), zoom (1 fills the box); only what is given changes. A step Studio has turned is read from its file. slot = the step's slot on the page (from page_list, 1-based, default 1); reset: true goes back to the default angle; following: true gives every later step the same camera (Studio's apply to following steps).", json!({ "page": { "type": "integer" }, "following": { "type": "boolean" }, "slot": { "type": "integer" }, "yaw": { "type": "number" }, "turn": { "type": "number" }, "pitch": { "type": "number" }, "zoom": { "type": "number" }, "reset": { "type": "boolean" } }), &["page"]),
        tool("page_step_component", "Studio's Step Components switches for a step on an instruction page: show or hide its number, parts list or submodel box.", json!({ "page": { "type": "integer" }, "slot": { "type": "integer" }, "component": { "type": "string", "enum": ["number", "parts", "submodel"] }, "visible": { "type": "boolean" } }), &["page", "component", "visible"]),
        tool("page_lock", "Lock Page: a locked instruction page's boxes and items can't be changed (Studio's IsLocked).", json!({ "page": { "type": "integer" }, "locked": { "type": "boolean" } }), &["page", "locked"]),
        tool("size_guide_candidates", "Parts on an instruction page a Size Guide can show (axles, beams, liftarms, pins, bars, tiles, plates and bricks at least 2 studs long).", json!({ "page": { "type": "integer" } }), &["page"]),
        tool("add_size_guide", "Insert > Size Guide: a part drawn at its real size (1:1) with its length in studs in a circle, at the page's bottom right. part and color pick one (default: the first candidate on the page; a part without color is drawn in its colour on that page).", json!({ "page": { "type": "integer" }, "part": { "type": "string" }, "color": { "type": "integer" } }), &["page"]),
        tool("add_flip", "Insert > Flip: the turn-the-model-over sign, at the page's top right.", json!({ "page": { "type": "integer" } }), &["page"]),
        tool("add_color_guide", "Insert > Color Guide: the colours of the page's parts with their names.", json!({ "page": { "type": "integer" } }), &["page"]),
        tool("add_bom_page", "Insert > Bill of Materials: a parts-list page after page `after` (default: at the end).", json!({ "after": { "type": "integer" } }), &[]),
        tool("render_animation", "Render an animation like Studio's: kind turntable (frames, default 36, once round the model from the current view) or steps (one frame per build step); photo-real (default; quality, lighting, background, floor, gpu as in render_view) or quick: true for the view's own pictures. Writes path (a looping GIF at fps, default 12) and the frames as PNGs in \"<name> frames\" beside it.", json!({ "path": { "type": "string" }, "kind": { "type": "string", "enum": ["turntable", "steps"] }, "frames": { "type": "integer" }, "fps": { "type": "integer" }, "quick": { "type": "boolean" }, "width": { "type": "integer" }, "height": { "type": "integer" }, "quality": { "type": "string" }, "samples": { "type": "integer" }, "lighting": { "type": "string" }, "background": { "type": "string" }, "floor": { "type": "boolean" }, "gpu": { "type": "boolean" } }), &["path"]),
        tool("set_light", "Switches light on or off, for the parts at indices (default: the selection). With lamps (names from part_lamp, or [\"all\"]) only those lights of the parts, for example the LED of a hub, in color [r,g,b] (default: the light's usual colour) at brightness (1 to 100 percent); what isn't given stays as it was. Without lamps the whole part gives off light (Emit Light in the right-click menu) of color (default warm white) at strength (default 4; 1 soft, 10 a lamp). off: true switches it off. It shows in the view and render_view, and lights the photo-real render. Saved in the file as 0 !BRICKCRAFT LAMP and LIGHT lines.", json!({ "indices": indices("Part indices"), "lamps": { "type": "array", "items": { "type": "string" } }, "color": { "type": "array" }, "brightness": { "type": "number" }, "strength": { "type": "number" }, "off": { "type": "boolean" } }), &[]),
        tool("part_lamp", "The lights a part has: spots that can light up on their own, like the LED of a hub (switch them on placed parts with set_light). action list: each light's name, faces (all, an LDraw colour number, or a round or square patch of its own), box and center in the part's own LDraw coordinates (LDU, y down), usual color and strength, whether it is on when the part is placed, and which are your own (of a display with more than 40 only name and center). add: a light of your own on any part, or a change of the one with that name; every copy of the part has it, also in other models. Either at: [x, y, z], for the little shape of the part there (an LED, a window), or faces and box: all, or an LDraw colour number (16: the part's own colour), for the faces wholly inside the box; round or square, for a flat patch in the middle of the box across its thinnest side, best 0.1 in front of a face. color [r,g,b] and strength (4 normal, about 30 for something as small as an LED) are what set_light starts from; on: true for lit when placed. remove: your own light with that name. shapes: the part's separate shapes, each faces of one colour that hang together, small ones first, 80 at a time (skip), to find what could be an LED.", json!({ "action": { "type": "string", "enum": ["list", "add", "remove", "shapes"] }, "part": { "type": "string" }, "name": { "type": "string" }, "at": { "type": "array", "items": { "type": "number" } }, "faces": { "type": "string" }, "box": { "type": "array", "items": { "type": "array", "items": { "type": "number" } } }, "color": { "type": "array", "items": { "type": "integer" } }, "strength": { "type": "number" }, "on": { "type": "boolean" }, "skip": { "type": "integer" } }), &["action", "part"]),
        tool("add_set_palette", "Model > Add Set Palette: a LEGO set's parts (spares and minifigures left out) as a palette, by its number (\"45300\" or \"45300-1\"), from Rebrickable's free database downloads (about 15 MB the first time, kept 30 days). Shown with Studio's set palettes.", json!({ "set": { "type": "string" } }), &["set"]),
        tool("palette_from_model", "A palette of every part of a model file (.io, .ldr, .mpd), each in its colour with how many.", json!({ "path": { "type": "string" } }), &["path"]),
        tool("palettes", "The parts palette's dropdown, in Studio's order: Main (the whole library), New Parts, Custom Parts, Studio's contest and set palettes (read from the person's Stud.io folder) and those of the installed bundles, then palette folders (\"Folder: <name>\"), each with its tile count.", json!({}), &[]),
        tool("palette_parts", "One palette's tiles under Studio's headings: tab shapes (default; Studio's Shapes categories with sub categories) or bl (BrickLink categories). category limits it to one heading, search filters by name or number. Each tile: part, description, colour and quantity (set palettes), sub category. Under a heading plain parts come first, by name and size, then printed ones. limit = tiles per heading (default 200).", json!({ "palette": { "type": "string" }, "tab": { "type": "string", "enum": ["shapes", "bl"] }, "category": { "type": "string" }, "search": { "type": "string" }, "limit": { "type": "integer" } }), &[]),
        tool("palette_folder_add", "Add parts (default: the selected ones) to a palette folder, made when new.", json!({ "folder": { "type": "string" }, "parts": { "type": "array", "items": { "type": "string" } } }), &["folder"]),
        tool("palette_folder_remove", "Remove a part from a palette folder, or the whole folder when no part is given.", json!({ "folder": { "type": "string" }, "part": { "type": "string" } }), &["folder"]),
        tool("bundles", "File > Import > Bundles of parts: a .brick file adds a set of parts with their English names, sockets, colours, cables and palettes. action list: the installed bundles, and those that can be installed from BrickCraft's list on GitHub (their url). install: a .brick file on this computer (path), or one from the list or any GitHub release (url); installing again brings it up to date. remove: take an installed one away (id). make: a .brick file from a folder (path) laid out as docs/bundles.md says, into out or beside the folder; palettes (set palettes and palette folders, by their names in palettes) are put into it first.", json!({ "action": { "type": "string", "enum": ["list", "install", "remove", "make"] }, "path": { "type": "string" }, "url": { "type": "string" }, "id": { "type": "string" }, "out": { "type": "string" }, "palettes": { "type": "array", "items": { "type": "string" } } }), &["action"]),
        tool("exchange_import", "File > Import > Palettes and custom parts: read a *.bcpack.json (format brickcraft-exchange). Each palette becomes a palette folder, replacing a folder of the same name (any case); each customPart is written to the custom parts folder so it can be placed.", json!({ "path": { "type": "string" } }), &["path"]),
        tool("exchange_export", "File > Export As > Palettes and custom parts: write a *.bcpack.json with the named palette folders (default all) and custom part files (default all).", json!({ "path": { "type": "string" }, "palettes": { "type": "array", "items": { "type": "string" } }, "custom_parts": { "type": "array", "items": { "type": "string" } } }), &["path"]),
        tool("creator_new", "Brick Creator: start a new, empty part design.", json!({}), &[]),
        tool("creator_open", "Brick Creator: open a .part file (Brick Creator's or PartDesigner's).", json!({ "path": { "type": "string" } }), &["path"]),
        tool("creator_add_brick", "Brick Creator: draw a brick, plate or tile w x d studs, h_plates high (3 = brick, 1 = plate), with studs on top (studs: regular, hollow or none; a tile has none) and tubes below. x, z = its corner in studs (default: centred); y = its bottom in plates. Its colour becomes the part's main colour: the exported part takes the colour it is placed in.", json!({ "studs": { "type": "string", "enum": ["regular", "hollow", "none"] }, "w": { "type": "integer" }, "d": { "type": "integer" }, "h_plates": { "type": "number" }, "type": { "type": "string", "enum": ["brick", "plate", "tile"] }, "x": { "type": "number" }, "y": { "type": "number" }, "z": { "type": "number" }, "color": { "type": ["string", "integer"] } }), &["w", "d"]),
        tool("creator_add_stud", "Brick Creator: put a stud on a face. x and z (studs) and y (plates above the design's ground) are design coordinates, not relative to the face; the face's own axis is ignored (the stud lands on that face of the part there). On top it stands up; on front/back/left/right/bottom it sticks out of that face (heights snap to half plates, so y=1.5 centres it on a brick). It takes the colour of the part it is on.", json!({ "x": { "type": "number" }, "y": { "type": "number" }, "z": { "type": "number" }, "face": face, "element": element, "hollow": { "type": "boolean" } }), &[]),
        tool("creator_add_bottom", "Brick Creator: put one bottom connection under a part at x, z (studs, design coordinates): tube = a round tube that grips studs (as under 2-wide bricks), post = a thin solid post (as under 1-wide bricks), tooth = a small rib that steadies the part (no connection), base = a flat ring. Tubes and posts become anti-studs. Drawn bricks already have tubes; this adds single ones.", json!({ "kind": { "type": "string", "enum": ["tube", "post", "tooth", "base"] }, "x": { "type": "number" }, "z": { "type": "number" }, "element": element }), &["kind"]),
        tool("creator_add_accessory", "Brick Creator: put an accessory on a face at x, y, z (design coordinates: studs across, plates up): axle (1 stud; long=true makes it 2), pin (a Technic pin, fixed length), clip (a ring a bar clips into), handle (a bar other parts clip onto; long=true makes it 2 studs). Each becomes a connection of its kind.", json!({ "kind": { "type": "string", "enum": ["axle", "clip", "handle", "pin"] }, "x": { "type": "number" }, "y": { "type": "number" }, "z": { "type": "number" }, "face": face, "element": element, "long": { "type": "boolean", "description": "Drag-length version" } }), &["kind"]),
        tool("creator_cut_hole", "Brick Creator: cut a hole into a face at x, y, z (design coordinates): techpin / round (Technic pin hole), axle / axlex (cross-shaped), bar (takes a bar or handle), pin (a small decorative bore, no connection). One hole is 1.2 studs deep; through=true cuts right through the part to the far face (open at both ends).", json!({ "kind": { "type": "string", "enum": ["axle", "axlex", "techpin", "bar", "pin", "round"] }, "x": { "type": "number" }, "y": { "type": "number" }, "z": { "type": "number" }, "face": face, "element": element, "through": { "type": "boolean" } }), &["kind"]),
        tool("creator_add_decal", "Brick Creator: put a picture (PNG or JPEG file) on a face at x, y, z; it fills most of the face and keeps its shape. It shows in every LDraw program as small coloured squares.", json!({ "path": { "type": "string" }, "x": { "type": "number" }, "y": { "type": "number" }, "z": { "type": "number" }, "face": face, "element": element }), &["path"]),
        tool("creator_add_lamp", "Brick Creator: a spot of the part that lights up, such as an LED, on the face at x, y, z. shape round or square: a flat spot, size across in studs (default 0.4), in the light's colour. shape faces: the faces of the component there that hang together and have one colour light up themselves, for example a small brick you drew or an LED of an opened part. name: what set_light calls it, such as LED or Power light. color [r,g,b] and strength (4 normal, about 30 for something as small as an LED) are its usual light; on: true for lit when the part is placed. To change one, delete it and add it again.", json!({ "shape": { "type": "string", "enum": ["round", "square", "faces"] }, "x": { "type": "number" }, "y": { "type": "number" }, "z": { "type": "number" }, "face": face, "element": element, "size": { "type": "number" }, "name": { "type": "string" }, "color": { "type": "array", "items": { "type": "integer" } }, "strength": { "type": "number" }, "on": { "type": "boolean" } }), &["name"]),
        tool("creator_list", "Brick Creator: the components of the part being designed, with their sizes (studs and plates).", json!({}), &[]),
        tool("creator_open_part", "Right-click > Open in Brick Creator: a new design holding the model's part at index as it is (an .io's own custom parts too), to change or build on; export saves a new part.", json!({ "index": { "type": "integer" } }), &["index"]),
        tool("creator_optimize_print", "Brick Creator > 3D Print: optimise the components at indices (default: all) for 3D printing. An imported part (a detailed mesh) becomes a plain block of its size with every connection it had rebuilt as a real feature: studs, Technic and axle holes cut in, pins and axles, tubes underneath, clips and handles. Decals and lights are removed. Returns the counts and the new component list.", json!({ "indices": indices("Component indices (default: all)") }), &[]),
        tool("creator_delete", "Brick Creator: delete components by index.", json!({ "indices": indices("Component indices from creator_list") }), &["indices"]),
        tool("creator_save", "Brick Creator: save the design as a .part file.", json!({ "path": { "type": "string" } }), &["path"]),
        tool("creator_export", "Brick Creator: export the design as a part into BrickCraft's custom parts folder; place_part can use it at once.", json!({ "file": { "type": "string", "description": "File name, e.g. my-brick (.dat is added)" }, "name": { "type": "string", "description": "Description shown in the palette" }, "overwrite": { "type": "boolean" }, "to_studio": { "type": "boolean", "description": "Also copy it to Studio's custom parts folder" } }), &["file"]),
    ]
}

// ------------------------------------------------------------ arguments

fn num(a: &Value, k: &str) -> Option<f32> {
    a.get(k).and_then(Value::as_f64).map(|v| v as f32)
}

fn text<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    a.get(k).and_then(Value::as_str)
}

fn texts(a: &Value, k: &str) -> Option<Vec<String>> {
    Some(a.get(k)?.as_array()?.iter().filter_map(|x| x.as_str().map(String::from)).collect())
}

fn need<'a>(a: &'a Value, k: &str) -> Result<&'a str, String> {
    text(a, k).filter(|s| !s.trim().is_empty()).ok_or_else(|| format!("{k} is required"))
}

fn flag(a: &Value, k: &str) -> Option<bool> {
    a.get(k).and_then(Value::as_bool)
}

fn list(a: &Value, k: &str) -> Option<Vec<usize>> {
    a.get(k).and_then(Value::as_array).map(|v| v.iter().filter_map(Value::as_u64).map(|n| n as usize).collect())
}

fn ldu(a: &Value) -> bool {
    text(a, "units") == Some("ldu")
}

/// A move in studs / plates (up positive) or raw LDU.
fn delta(a: &Value, kx: &str, ky: &str, kz: &str) -> Vec3 {
    let (x, y, z) = (num(a, kx).unwrap_or(0.0), num(a, ky).unwrap_or(0.0), num(a, kz).unwrap_or(0.0));
    if ldu(a) { Vec3::new(x, y, z) } else { Vec3::new(x * 20.0, -y * 8.0, z * 20.0) }
}

fn ok(v: Value) -> Result<Vec<Value>, String> {
    Ok(vec![json!({ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() })])
}

fn colour(ed: &Editor, v: Option<&Value>) -> Result<Option<u32>, String> {
    let Some(v) = v else { return Ok(None) };
    if let Some(n) = v.as_u64() {
        return Ok(Some(n as u32));
    }
    let s = v.as_str().unwrap_or("").trim();
    if let Ok(n) = s.parse::<u32>() {
        return Ok(Some(n));
    }
    let key = |n: &str| n.to_lowercase().replace(['_', '-', ' '], "");
    ed.lib.colours.map.iter().find(|(_, (n, _))| key(n) == key(s)).map(|(c, _)| Some(*c)).ok_or_else(|| format!("no colour named {s} (see list_colors)"))
}

fn part_file(ed: &mut Editor, v: Option<&Value>) -> Result<String, String> {
    let raw = match v {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) => s.trim().to_string(),
        _ => return Err("part is required".into()),
    };
    let name = if raw.to_lowercase().ends_with(".dat") || raw.to_lowercase().ends_with(".ldr") { raw.clone() } else { format!("{raw}.dat") };
    if ed.lib.part(&name).missing {
        // Suggestions from what the library scan has found so far; never wait for it here.
        ed.ensure_catalogue(false);
        let close: Vec<String> = ed.catalogue.iter().filter(|e| crate::catalogue_match(e, &raw.to_lowercase())).take(5).map(|e| format!("{} ({})", e.0, e.1)).collect();
        return Err(format!("{name} is not in the parts library{}", if close.is_empty() { String::new() } else { format!("; maybe: {}", close.join(", ")) }));
    }
    Ok(name)
}

/// A part's origin in the units asked for, and its bottom's height (plates, up positive).
fn place_of(ed: &mut Editor, p: &PartLine, ldu: bool) -> Value {
    let o = p.m.w_axis.truncate();
    if ldu {
        return json!({ "x": o.x, "y": o.y, "z": o.z });
    }
    let b = ed.lib.part(&p.name).body().transformed(&p.m);
    // Rounded as f64: an f32 widened for JSON would print 4.938000202178955.
    let r = |v: f32| (v as f64 * 1000.0).round() / 1000.0;
    json!({ "x": r(o.x / 20.0), "y": r(-b.max.y / 8.0), "z": r(o.z / 20.0) })
}

/// The light that `part_lamp` add asks for.
fn lamp_from(ed: &mut Editor, part: &str, a: &Value) -> Result<crate::lamp::Lamp, String> {
    use crate::lamp::{bounds, is_big, of_shape, shapes, Faces, Lamp};
    let point = |v: &Value| Some(Vec3::from_slice(&v.as_array().filter(|v| v.len() == 3)?.iter().map(|n| n.as_f64().map(|n| n as f32)).collect::<Option<Vec<_>>>()?));
    let mut l = if let Some(at) = a.get("at") {
        let at = point(at).ok_or("at is [x, y, z]")?;
        let g = ed.lib.part(part);
        let there = shapes(&g).into_iter().map(|s| (bounds(&g, &s), s)).filter(|(b, _)| at.cmpge(b.min - 0.5).all() && at.cmple(b.max + 0.5).all());
        let least = there.min_by(|(a, _), (b, _)| a.min.distance(a.max).total_cmp(&b.min.distance(b.max)));
        let shape = least.ok_or_else(|| format!("{part} has no face at {at} (action shapes says where its little shapes are)"))?.1;
        if is_big(&g, &shape) {
            return Err("what is there is a big piece of the part: give faces round or square, and a box, for a light on it".into());
        }
        of_shape(&g, &ed.lib.colours, &shape)
    } else {
        let faces = a.get("faces").map(|f| f.as_str().map_or_else(|| f.to_string(), String::from)).unwrap_or("all".into());
        let faces = Faces::read(faces.trim()).ok_or("faces is all, an LDraw colour (16: the part's own), round or square")?;
        let area = match a.get("box").filter(|b| !b.is_null()) {
            None => None,
            Some(b) => Some(b.as_array().filter(|b| b.len() == 2).and_then(|b| Some((point(&b[0])?, point(&b[1])?))).map(|(p, q)| (p.min(q), p.max(q))).ok_or("box is [[x, y, z], [x, y, z]]")?),
        };
        Lamp { faces, area, color: [255; 3], strength: 6.0, on: false, name: String::new() }
    };
    l.name = need(a, "name")?.trim().into();
    l.color = rgb(a).unwrap_or(l.color);
    l.strength = num(a, "strength").unwrap_or(l.strength).clamp(0.1, 100.0);
    l.on = flag(a, "on") == Some(true);
    Ok(l)
}

/// A place with no more digits than anyone needs.
fn short(p: Vec3) -> [f64; 3] {
    p.to_array().map(|c| (c as f64 * 1000.0).round() / 1000.0)
}

/// `color` as [r, g, b].
fn rgb(a: &Value) -> Option<[u8; 3]> {
    let v: Vec<u8> = a.get("color")?.as_array()?.iter().filter_map(|x| x.as_u64().map(|x| x.min(255) as u8)).collect();
    v.try_into().ok()
}

/// A part's light, as part_lamp gives it.
fn lamp_json(l: &crate::lamp::PartLamp, g: &crate::ldraw::PartGeom) -> Value {
    let points: Vec<Vec3> = l.tris.iter().map(|t| g.tris[*t as usize].0).chain(l.patch.iter().copied()).flatten().collect();
    let lo = points.iter().copied().fold(Vec3::MAX, Vec3::min);
    let hi = points.iter().copied().fold(Vec3::MIN, Vec3::max);
    json!({
        "name": l.lamp.name,
        "faces": l.lamp.faces.text(),
        "box": l.lamp.area.map(|(a, b)| [short(a), short(b)]),
        "color": l.lamp.color,
        "strength": l.lamp.strength,
        "on": l.lamp.on,
        "center": short((lo + hi) * 0.5),
        "triangles": l.tris.len() + l.patch.len(),
    })
}

fn part_row(ed: &mut Editor, line: usize, step: usize, ldu: bool) -> Value {
    let p = ed.doc.part(line).cloned().unwrap();
    let mut row = json!({
        "index": line,
        "part": p.name,
        "description": ed.called(&p.name),
        "color": p.color,
        "color_name": ed.lib.colours.name(p.color),
        "step": step + 1,
        "position": place_of(ed, &p, ldu),
        "hidden": p.hidden,
        "selected": ed.selection.contains(&line),
    });
    let glued = ed.doc.mates(&[line]);
    if glued.len() > 1 {
        row["glued_to"] = json!(glued[1..]);
    }
    if let Some(g) = &p.glow {
        if !g.lamps.is_empty() {
            row["lights"] = g.lamps.iter().map(|l| json!({ "name": l.name, "color": l.color, "brightness": l.percent })).collect();
        }
        if let Some(w) = g.whole {
            row["light"] = json!({ "color": w.color, "strength": w.strength });
        }
    }
    row
}

fn steps_of(ed: &Editor) -> std::collections::BTreeMap<usize, usize> {
    ed.doc.parts_with_steps(&ed.sm()).into_iter().collect()
}

fn targets(ed: &Editor, a: &Value) -> Vec<usize> {
    list(a, "indices").unwrap_or_else(|| ed.selection.clone())
}

// ------------------------------------------------------------ the dispatcher

/// Runs one tool. The window (over its channel), `--mcp` and `--headless` all come here.
pub fn call(ed: &mut Editor, name: &str, a: &Value) -> Result<Vec<Value>, String> {
    match name {
        "new_model" => {
            let t = text(a, "title").unwrap_or("Untitled").to_string();
            ed.set_doc(Document::new_empty(&t), None, None, t.clone());
            ok(json!({ "title": t }))
        }
        "open_model" => {
            let p = PathBuf::from(need(a, "path")?);
            ed.load_file(&p)?;
            model_info(ed)
        }
        "save_model" => {
            let raw = need(a, "path")?;
            // A Python "C:..." without r"" turns  into a bell: refuse it rather than save
            // somewhere nobody will look.
            if raw.chars().any(|c| c.is_control()) {
                return Err(format!("the path has a control character in it ({raw:?}); in Python use a raw string r\"...\" or forward slashes"));
            }
            let p = PathBuf::from(raw);
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !["io", "ldr", "mpd", "dat"].contains(&ext.as_str()) {
                return Err("save_model writes .io, .ldr or .mpd (use export for other formats)".into());
            }
            ed.save_to(&p)?;
            ok(json!({ "saved": p, "parts": ed.instances.len() }))
        }
        "model_info" => model_info(ed),
        "instructions_guide" => Ok(vec![json!({ "type": "text", "text": INSTRUCTIONS_GUIDE })]),
        "playground_guide" => Ok(vec![json!({ "type": "text", "text": PLAYGROUND_GUIDE })]),
        "make_playground" => make_playground(ed, a),
        "list_parts" => {
            let l = ldu(a);
            let off = a.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
            let lim = a.get("limit").and_then(Value::as_u64).unwrap_or(500) as usize;
            let rows: Vec<(usize, usize)> = steps_of(ed).into_iter().skip(off).take(lim).collect();
            let parts: Vec<Value> = rows.into_iter().map(|(line, s)| part_row(ed, line, s, l)).collect();
            ok(json!({ "total": steps_of(ed).len(), "parts": parts }))
        }
        "search_palette" => {
            let q = need(a, "query")?.to_lowercase();
            let lim = a.get("limit").and_then(Value::as_u64).unwrap_or(40) as usize;
            ed.ensure_catalogue(true);
            let mut hits: Vec<&crate::Entry> = ed.catalogue.iter().filter(|e| crate::catalogue_match(e, &q)).collect();
            hits.sort_by_key(|e| crate::search_rank(&e.0, &e.1, &q));
            let found: Vec<Value> = hits.into_iter().take(lim).map(|e| json!({ "part": e.0, "description": e.1, "category": e.2 })).collect();
            ok(json!({ "found": found.len(), "parts": found }))
        }
        "list_colors" => {
            let q = text(a, "query").unwrap_or("").to_lowercase();
            let rows: Vec<Value> = ed
                .lib
                .colours
                .palette()
                .into_iter()
                .filter(|c| {
                    let n = ed.lib.colours.name(*c);
                    n.to_lowercase().contains(&q) || crate::colours::family(&n, ed.lib.colours.get(*c).rgba).name().to_lowercase().contains(&q)
                })
                .map(|c| {
                    let k = ed.lib.colours.get(c);
                    json!({ "code": c, "name": ed.lib.colours.name(c), "hex": format!("#{:02X}{:02X}{:02X}", k.rgba[0], k.rgba[1], k.rgba[2]), "transparent": k.rgba[3] < 255, "group": crate::colours::family(&ed.lib.colours.name(c), k.rgba).name() })
                })
                .collect();
            ok(json!({ "colors": rows }))
        }
        "place_part" => {
            let name = part_file(ed, a.get("part"))?;
            let c = colour(ed, a.get("color"))?.unwrap_or(ed.cur_color);
            let rot = Mat4::from_rotation_y(num(a, "rot").unwrap_or(0.0).to_radians()) * Mat4::from_rotation_x(num(a, "rot_x").unwrap_or(0.0).to_radians()) * Mat4::from_rotation_z(num(a, "rot_z").unwrap_or(0.0).to_radians());
            let origin = if ldu(a) {
                Vec3::new(num(a, "x").unwrap_or(0.0), num(a, "y").unwrap_or(0.0), num(a, "z").unwrap_or(0.0))
            } else {
                let body = ed.lib.part(&name).body().transformed(&rot);
                Vec3::new(num(a, "x").unwrap_or(0.0) * 20.0, -num(a, "y").unwrap_or(0.0) * 8.0 - body.max.y, num(a, "z").unwrap_or(0.0) * 20.0)
            };
            ed.cur_color = c;
            let line = ed.add_part(&name, Mat4::from_translation(origin) * rot, c);
            let step = steps_of(ed).get(&line).copied().unwrap_or(0);
            let mut row = part_row(ed, line, step, ldu(a));
            let loose = ed.warnings.iter().any(|w| w.lines.contains(&line) && w.kind != "Collision");
            row["connected"] = if ed.instances.len() < 2 { Value::Null } else { json!(!loose) };
            if loose && ed.instances.len() > 1 {
                row["why"] = near_miss(ed, line);
            }
            ok(row)
        }
        "select" => {
            let mode = text(a, "mode").unwrap_or("indices");
            let add = flag(a, "add").unwrap_or(false);
            let picked: Vec<usize> = match mode {
                "all" => steps_of(ed).into_keys().collect(),
                "none" => Vec::new(),
                "indices" => list(a, "indices").ok_or("indices is required")?,
                m => {
                    use crate::tools::SelectMode;
                    let i = a.get("index").and_then(Value::as_u64).ok_or("index is required for this mode")? as usize;
                    let keep = ed.tools.select_mode;
                    ed.tools.select_mode = match m {
                        "same_part" => SelectMode::SamePart,
                        "same_colour" | "same_color" => SelectMode::SameColour,
                        "same_part_colour" | "same_part_color" => SelectMode::SamePartColour,
                        "connected" => SelectMode::Connected,
                        _ => return Err(format!("unknown mode {m}")),
                    };
                    let g = ed.select_group(i);
                    ed.tools.select_mode = keep;
                    g
                }
            };
            if let Some(bad) = picked.iter().find(|l| ed.doc.part(**l).is_none()) {
                return Err(bad_index(ed, *bad));
            }
            if !add || mode == "none" {
                ed.selection.clear();
            }
            for l in picked {
                if !ed.selection.contains(&l) {
                    ed.selection.push(l);
                }
            }
            ed.mesh_dirty = true;
            ok(json!({ "selection": ed.selection }))
        }
        "move_selection" => {
            need_selection(ed)?;
            ed.transform_selection(Mat4::from_translation(delta(a, "dx", "dy", "dz")));
            ok(json!({ "moved": ed.selection.len() }))
        }
        "rotate_selection" => {
            need_selection(ed)?;
            let axis = match text(a, "axis").unwrap_or("y") {
                "x" => Vec3::X,
                "z" => Vec3::Z,
                _ => Vec3::Y,
            };
            ed.rotate_selection(axis, num(a, "degrees").ok_or("degrees is required")?.to_radians());
            ok(json!({ "rotated": ed.selection.len() }))
        }
        "hinge" => {
            need_selection(ed)?;
            ed.tools.axis = match text(a, "axis").unwrap_or("y") {
                "x" => 0,
                "z" => 2,
                _ => 1,
            };
            ed.tools.hinge_on_joint = text(a, "pivot") != Some("centre");
            let joint = if ed.tools.hinge_on_joint { ed.hinge_joint() } else { None };
            ed.hinge(num(a, "degrees").ok_or("degrees is required")?);
            ok(json!({
                "turned": ed.selection.len(),
                "pivot": joint.map(|(p, d)| json!({ "at": [p.x, p.y, p.z], "axis": [d.x, d.y, d.z] })),
                "status": ed.status,
            }))
        }
        "delete_selection" => {
            let n = need_selection(ed)?;
            ed.delete_selection();
            ok(json!({ "deleted": n }))
        }
        "split_selection" => {
            need_selection(ed)?;
            ed.ensure_catalogue(true);
            let n = ed.split_selection();
            if n == 0 {
                return Err(ed.status.clone());
            }
            ok(json!({ "split": n, "selection": ed.selection }))
        }
        "merge_selection" => {
            need_selection(ed)?;
            ed.ensure_catalogue(true);
            let n = ed.merge_selection()?;
            ok(json!({ "merged": n, "selection": ed.selection }))
        }
        "clone_selection" => {
            need_selection(ed)?;
            let custom = ["dx", "dy", "dz"].iter().any(|k| a.get(*k).is_some());
            let keep = (ed.tools.clone_stack, ed.tools.clone_offset);
            if custom {
                let d = delta(a, "dx", "dy", "dz");
                ed.tools.clone_stack = false;
                ed.tools.clone_offset = [d.x, d.y, d.z];
            } else {
                ed.tools.clone_stack = true;
            }
            let n = ed.clone_selected();
            (ed.tools.clone_stack, ed.tools.clone_offset) = keep;
            ok(json!({ "copies": n, "selection": ed.selection }))
        }
        "set_color" => {
            let c = colour(ed, a.get("color"))?.ok_or("color is required")?;
            ed.set_selection_color(c);
            ok(json!({ "color": c, "name": ed.lib.colours.name(c), "recoloured": ed.selection.len() }))
        }
        "glue_parts" => {
            let t = targets(ed, a);
            if let Some(l) = t.iter().find(|l| ed.doc.part(**l).is_none()) {
                return Err(format!("there is no part {l}"));
            }
            if flag(a, "off") == Some(true) {
                let n = ed.unglue_lines(&t);
                return ok(json!({ "unglued": n }));
            }
            if ed.doc.mates(&t).len() < 2 {
                return Err("give two parts or more".into());
            }
            ed.glue_lines(&t);
            ok(json!({ "one_piece": ed.doc.mates(&t[..1]) }))
        }
        "split_joint" => {
            let l = a.get("index").and_then(Value::as_u64).ok_or("index is required")? as usize;
            ed.selection = vec![l];
            let [one, cross, other] = ed.selected_joint().and_then(|l| ed.split_joint(l)).ok_or("that is not a whole universal joint")?;
            ok(json!({ "halves": [one, other], "cross": cross }))
        }
        "chain_round" => {
            let t = targets(ed, a);
            let with = text(a, "part").map(|p| format!("{}.dat", p.trim_end_matches(".dat")));
            let links = ed.chain_round(&t, with.as_deref())?;
            let name = ed.doc.part(links[0]).map(|p| p.name.clone());
            ok(json!({ "links": links.len(), "part": name, "indices": links }))
        }
        "hide_parts" => {
            let t = targets(ed, a);
            ed.set_hidden(&t, true);
            ok(json!({ "hidden": t.len() }))
        }
        "show_parts" => {
            match list(a, "indices") {
                Some(t) => ed.set_hidden(&t, false),
                None => ed.show_all(),
            }
            ok(json!({ "shown": true }))
        }
        "undo" => {
            let n = ed.undo.len();
            ed.undo();
            ok(json!({ "undone": n > 0 }))
        }
        "redo" => {
            let n = ed.redo.len();
            ed.redo();
            ok(json!({ "redone": n > 0 }))
        }
        "add_step" => {
            ed.new_step();
            ok(json!({ "current_step": ed.step + 1 }))
        }
        "remove_step" => {
            let s = num(a, "step").map(|s| s as usize).unwrap_or(ed.step + 1);
            if s == 0 || s > ed.step_count() {
                return Err(format!("there are {} steps", ed.step_count()));
            }
            if !ed.delete_step(s - 1) {
                return Err("a model with one step has nothing to remove".into());
            }
            ok(json!({ "steps": ed.step_count() }))
        }
        "goto_step" => {
            if flag(a, "all") == Some(true) || a.get("step").is_none() {
                ed.all_steps = true;
            } else {
                let s = num(a, "step").unwrap_or(1.0).max(1.0) as usize;
                ed.all_steps = false;
                ed.step = (s - 1).min(ed.step_count().saturating_sub(1));
            }
            ed.mesh_dirty = true;
            ok(json!({ "current_step": ed.step + 1, "all_steps": ed.all_steps, "steps": ed.step_count() }))
        }
        "move_to_step" => {
            let s = num(a, "step").ok_or("step is required")?.max(1.0) as usize;
            let t = targets(ed, a);
            let n = ed.move_parts_to_step(&t, s - 1);
            ok(json!({ "moved": n, "steps": ed.step_count() }))
        }
        "import_model" => {
            let path = std::path::PathBuf::from(need(a, "path")?);
            if a.get("loose").and_then(Value::as_bool) == Some(true) {
                return ok(json!({ "parts": ed.import_model(&path)?, "selected": ed.selection }));
            }
            let (name, parts) = ed.import_submodel(&path)?;
            let at = ed.doc.part(ed.selection[0]).unwrap().m.w_axis;
            ok(json!({ "submodel": name, "parts": parts, "index": ed.selection[0], "position": [at.x, at.y, at.z] }))
        }
        "create_submodel" => {
            need_selection(ed)?;
            let name = text(a, "name").map(String::from).unwrap_or_else(|| ed.new_submodel_name());
            let name = if name.to_lowercase().ends_with(".ldr") { name } else { format!("{name}.ldr") };
            ed.create_submodel(&name).ok_or("could not make a submodel of the selection")?;
            ok(json!({ "submodel": name }))
        }
        "release_submodel" => {
            let n = ed.release_submodel();
            if n == 0 {
                return Err("select a submodel first".into());
            }
            ok(json!({ "released_parts": n }))
        }
        "list_submodels" => {
            let subs = ed.doc.submodels();
            let rows: Vec<Value> = subs
                .iter()
                .enumerate()
                .map(|(k, s)| json!({ "index": k, "name": if s.name.is_empty() { "Main Model".to_string() } else { s.name.clone() }, "parts": ed.doc.parts_with_steps(s).len(), "editing": k == ed.model }))
                .collect();
            ok(json!({ "submodels": rows }))
        }
        "check_model" => {
            let rows: Vec<Value> = ed.warnings.iter().map(|w| json!({ "kind": w.kind, "text": w.text, "parts": w.lines })).collect();
            ok(json!({ "ok": rows.is_empty(), "warnings": rows }))
        }
        "export" => {
            let f = need(a, "format")?;
            let p = PathBuf::from(need(a, "path")?);
            let o = crate::features::ExportOpts {
                only: (flag(a, "selected_only") == Some(true)).then(|| ed.selection.clone()),
                simplify: match a.get("simplify").and_then(Value::as_str) {
                    None => Default::default(),
                    Some(s) => crate::meshsimplify::Level::parse(s).ok_or("simplify is off, normal or aggressive")?,
                },
                stl_colour: flag(a, "stl_colour").unwrap_or(true),
            };
            match ed.write_export_with(f, &p, &o)? {
                Some((before, after)) => ok(json!({ "exported": p, "format": f, "triangles_before": before, "triangles_after": after })),
                None => ok(json!({ "exported": p, "format": f })),
            }
        }
        "run_command" => {
            let h = need(a, "handler")?;
            if let Some(w) = crate::commands::WINDOW_ONLY.iter().find(|w| w.0 == h) {
                return Err(format!("{h} needs the window ({})", w.1));
            }
            if !ed.exec(h) {
                return Err(format!("{h} is not a command BrickCraft can run (see run_command's description)"));
            }
            ok(json!({ "ran": h, "status": ed.status }))
        }
        "render_view" => render_view(ed, a),
        "render_cartoon" => {
            let mut a = a.clone();
            a["cartoon"] = json!(true);
            render_view(ed, &a)
        }
        "page_list" => page_list(ed),
        "list_connectors" => {
            let l = a.get("index").and_then(Value::as_u64).ok_or("index is required")? as usize;
            let rows: Vec<Value> = part_conns(ed, l)?.iter().enumerate().map(|(k, c)| json!({ "connector": k, "kind": kind_name(c.kind), "pos": [c.pos.x, c.pos.y, c.pos.z], "axis": [c.axis.x, c.axis.y, c.axis.z], "length": [c.lo, c.hi] })).collect();
            // The part's box too (world LDU), so its real width (a rim, a tyre) can be read.
            let bounds = ed.instances.iter().find(|i| i.line == l).cloned().map(|i| ed.lib.part(&i.name).body().transformed(&i.m));
            ok(json!({ "index": l, "connectors": rows, "bounds": bounds.map(|b| json!({ "min": [b.min.x, b.min.y, b.min.z], "max": [b.max.x, b.max.y, b.max.z] })) }))
        }
        "connect" => {
            let n = |k: &str| a.get(k).and_then(Value::as_u64).map(|v| v as usize).ok_or(format!("{k} is required"));
            let (l, f, o, t) = (n("index")?, n("from")?, n("onto")?, n("to")?);
            if l == o {
                return Err("a part can't connect to itself".into());
            }
            let ca = *part_conns(ed, l)?.get(f).ok_or("no such connector on the part (see list_connectors)")?;
            let cb = *part_conns(ed, o)?.get(t).ok_or("no such connector on the other part")?;
            if ed.doc.mates(&[l]).contains(&o) {
                return Err("they are glued together already (glue_parts with off lets them go)".into());
            }
            if !ed.join_connectors((l, ca), (o, cb)) {
                if let Some(why) = ed.tools.joint_says.take() {
                    return Err(why.into());
                }
                let size = if ca.kind.rolls() && cb.kind.rolls() { " (their sizes differ)" } else { "" };
                return Err(format!("a {} doesn't fit a {}{}", kind_name(ca.kind), kind_name(cb.kind), size));
            }
            let loose = ed.warnings.iter().any(|w| w.lines.contains(&l) && w.kind != "Collision");
            let mut out = json!({ "joined": true, "connected": !loose });
            if loose {
                out["why"] = near_miss(ed, l);
            }
            ok(out)
        }
        "add_flexible" => {
            let kind = crate::flex::FlexKind::parse(need(a, "kind")?)?;
            let n = |k: &str| a.get(k).and_then(Value::as_u64).map(|v| v as usize).ok_or(format!("{k} is required"));
            let (fi, fc, ti, tc) = (n("from_index")?, n("from_connector")?, n("to_index")?, n("to_connector")?);
            let ca = *part_conns(ed, fi)?.get(fc).ok_or("no such connector on the first part (see list_connectors)")?;
            let cb = *part_conns(ed, ti)?.get(tc).ok_or("no such connector on the second part")?;
            let spec = crate::flex::FlexSpec { falls: flag(a, "falls").unwrap_or(false), ..ed.flex_spec(kind, (fi, ca), (ti, cb), num(a, "slack").unwrap_or(0.25))? };
            let c = colour(ed, a.get("color"))?.unwrap_or_else(|| ed.flex_color(&spec));
            let line = ed.add_flexible(&spec, c);
            ok(flex_row(ed, line, &spec))
        }
        "lay_flexible" => {
            let lines = list(a, "indices").unwrap_or_default();
            if let Some(l) = lines.iter().find(|l| !ed.instances.iter().any(|i| i.line == **l && crate::flex::is_flex(&i.name))) {
                return Err(format!("part {l} is no flexible part"));
            }
            let laid = ed.lay_again(&lines, num(a, "slack"), flag(a, "falls"));
            if laid.is_empty() {
                return Err(ed.status.clone());
            }
            let rows: Vec<Value> = laid.into_iter().filter_map(|l| {
                let i = ed.instances.iter().find(|i| i.line == l).cloned()?;
                let (s, _) = ed.laid(&i)?;
                Some(flex_row(ed, l, &s))
            }).collect();
            ok(json!({ "laid": rows }))
        }
        "flexible_kind" => match need(a, "action")? {
            "list" => ok(json!({ "kinds": crate::flex::FlexKind::all().iter().map(|k| k.json()).collect::<Vec<_>>() })),
            "save" => {
                let id = ed.save_own_kind(a)?;
                ok(json!({ "saved": id, "kind": crate::flex::FlexKind::parse(&id)?.json() }))
            }
            "remove" => {
                ed.remove_own_kind(need(a, "id")?)?;
                ok(json!({ "removed": a["id"] }))
            }
            other => Err(format!("unknown action {other}")),
        },
        "cable_socket" => {
            let part = need(a, "part")?;
            let mut own = ed.own_sockets(part);
            let at = |k: [&str; 3]| Some(Vec3::new(num(a, k[0])?, num(a, k[1])?, num(a, k[2])?));
            match need(a, "action")? {
                "list" => {}
                "add" => {
                    let axis = at(["ax", "ay", "az"]).map(Vec3::normalize_or_zero).filter(|v| *v != Vec3::ZERO).ok_or("ax, ay and az (the way the socket opens) are required")?;
                    own.push(crate::ownflex::Socket { name: need(a, "name")?.trim().into(), pos: at(["x", "y", "z"]).ok_or("x, y and z are required")?, axis, turn: num(a, "turn").unwrap_or(0.0), dot: 0.0 });
                    ed.set_own_sockets(part, &own)?;
                }
                "remove" => {
                    let (name, pos, n) = (need(a, "name")?, at(["x", "y", "z"]), own.len());
                    own.retain(|s| s.name != name || pos.is_some_and(|p| p.distance(s.pos) > 0.5));
                    if own.len() == n {
                        return Err(format!("{part} has no socket of your own called {name} there"));
                    }
                    ed.set_own_sockets(part, &own)?;
                }
                other => return Err(format!("unknown action {other}")),
            }
            if ed.lib.read_file(&norm_name(part)).is_none() {
                return Err(format!("there is no part called {part:?}"));
            }
            let mine = |c: &Conn| own.iter().any(|s| s.pos.distance(c.pos) < 0.01 && Some(s.name.as_str()) == c.kind.mark());
            let all: Vec<Value> = ed.lib.part(&norm_name(part)).conns.iter().filter(|c| c.kind.mark().is_some()).map(|c| json!({ "name": c.kind.mark(), "pos": [c.pos.x, c.pos.y, c.pos.z], "axis": [c.axis.x, c.axis.y, c.axis.z], "turn": c.lo, "own": mine(c) })).collect();
            ok(json!({ "part": part, "sockets": all }))
        }
        "part_lamp" => {
            let name = part_file(ed, a.get("part"))?;
            match need(a, "action")? {
                "list" => {}
                "shapes" => {
                    let g = ed.lib.part(&name);
                    let mut all: Vec<(f32, Value)> = crate::lamp::shapes(&g).iter().map(|s| {
                        let b = crate::lamp::bounds(&g, s);
                        (b.min.distance(b.max), json!({ "color": fmt_color(g.tris[s[0] as usize].1), "box": [short(b.min), short(b.max)], "center": short(b.center()), "triangles": s.len() }))
                    }).collect();
                    all.sort_by(|a, b| a.0.total_cmp(&b.0));
                    return ok(json!({ "part": name, "count": all.len(), "shapes": all.into_iter().skip(num(a, "skip").unwrap_or(0.0) as usize).take(80).map(|s| s.1).collect::<Vec<_>>() }));
                }
                "add" => {
                    let l = lamp_from(ed, &name, a)?;
                    ed.save_own_lamp(&name, None, l)?;
                }
                "remove" => ed.remove_own_lamp(&name, need(a, "name")?.trim())?,
                other => return Err(format!("unknown action {other}")),
            }
            let (g, own) = (ed.lib.part(&name), ed.own_lamps(&name));
            // Those of a display are many, and alike.
            let many = g.lamps.len() > 40;
            let one = |l: &crate::lamp::PartLamp| {
                let mut v = lamp_json(l, &g);
                if many {
                    v = json!({ "name": v["name"], "center": v["center"] });
                }
                if own.iter().any(|o| o.name == l.lamp.name) {
                    v["own"] = json!(true);
                }
                v
            };
            ok(json!({ "part": name, "lights": g.lamps.iter().map(one).collect::<Vec<_>>() }))
        }
        "movement" => {
            let parts = ed.instances.len();
            let m = ed.motion_found().mech.as_ref();
            let turning: Vec<(usize, crate::motion::Motor)> = m.into_iter().flat_map(|m| m.motors.iter().enumerate().filter(|(k, _)| m.turns(*k)).map(|x| (x.0, x.1.clone()))).collect();
            let moving = m.map_or(0, |m| (0..parts).filter(|k| m.moves(*k)).count());
            let idle: Vec<usize> = m.into_iter().flat_map(|m| m.motors.iter().enumerate().filter(|(k, x)| !m.turns(*k) && !x.stalled && x.against.is_none()).map(|x| x.1.part)).collect();
            let rings = m.map_or(vec![], |m| m.in_gear());
            let (real, dead) = (ed.realistic(), ed.motion().dead.clone());
            let mut part = |k: usize| json!({ "index": ed.instances[k].line, "name": crate::ldraw::shown_name(&ed.instances[k].name, &ed.lib.description(&ed.instances[k].name)) });
            let motors: Vec<Value> = turning
                .iter()
                .map(|(k, x)| {
                    let mut v = part(x.part);
                    if let Some(Some(why)) = dead.get(*k) {
                        v["no_power"] = json!(why);
                    }
                    v["kind"] = json!(if x.servo { "servo" } else { "motor" });
                    if let Some(side) = x.wheel {
                        v["wheel"] = json!(if side == crate::motion::Side::Left { "left" } else { "right" });
                    }
                    if x.servo {
                        v["angles"] = json!({ "from": x.knows().0, "to": x.knows().1, "as_built": x.built });
                    }
                    if !x.gears.is_empty() {
                        v["gears"] = x.gears.iter().map(|(at, g)| json!({ "at": (at * 10.0).round() / 10.0, "gears": g.iter().map(|p| part(*p)).collect::<Vec<_>>() })).collect();
                    }
                    if let (Some((from, to)), Some(f)) = (x.clear(), x.free) {
                        v["clear"] = json!({ "from": from, "to": to });
                        v["stops"] = json!({ "from": f.stops[0].map(&mut part), "to": f.stops[1].map(&mut part) });
                    }
                    v
                })
                .collect();
            let rings: Vec<Value> = rings.iter().map(|g| in_gear(g, &mut part)).collect();
            let idle: Vec<Value> = idle.into_iter().map(&mut part).collect();
            let grams = a.get("weight").and_then(|v| v.as_f64()).map(|g| g.clamp(0.0, 5000.0));
            let springs = ed.motion().mech.as_mut().map_or(vec![], |m| m.squeezed_under(grams.unwrap_or(0.0)));
            let mut out = json!({ "motors": motors, "moving_parts": moving, "realistic": real });
            if !idle.is_empty() {
                out["nothing_on_shaft"] = json!(idle);
            }
            if !rings.is_empty() {
                out["driving_rings"] = json!(rings);
            }
            if !springs.is_empty() {
                let mm = |ldu: f64| (ldu / 2.5 * 10.0).round() / 10.0;
                let one = |s: &crate::motion::Squeeze| {
                    let i = &ed.instances[s.part];
                    let mut v = json!({ "index": i.line, "name": crate::ldraw::shown_name(&i.name, &ed.lib.description(&i.name)), "travel_mm": mm(s.most) });
                    if grams.is_some() {
                        v["squeezed_mm"] = json!(mm(s.now));
                    }
                    v
                };
                out["springs"] = springs.iter().map(one).collect();
            }
            ok(out)
        }
        "play" => play(ed, a),
        "gear_ratios" => {
            let r = ed.gear_report_now().clone();
            let gears: Vec<Value> = r.gears.iter().map(|g| json!({ "index": g.line, "part": g.name, "teeth": g.teeth, "train": g.train, "speed": (g.speed * 1000.0).round() / 1000.0, "driver": g.driver, "differential": g.differential, "inside_differential": g.inside })).collect();
            let mut gears = gears;
            for (k, v) in gears.iter_mut().enumerate() {
                if let Some(d) = r.does(k) {
                    v["most"] = does(&d);
                }
            }
            let trains: Vec<Value> = r.trains.iter().enumerate().map(|(k, (d, motor))| {
                let out = r.output(k);
                let power = r.power[k].as_ref().map(|(of, d)| {
                    let mut v = does(d);
                    v["motors"] = json!(of);
                    if let Some(d) = r.wheels[k].and_then(|k| r.does(k)) {
                        v["at_wheels"] = does(&d);
                    }
                    v
                });
                json!({ "power": power, "train": k, "driver": r.gears[*d].line, "motor": motor, "output": out.map(|o| r.gears[o].line), "ratio": out.filter(|o| r.gears[*o].speed != 0.0).map(|o| ((1.0 / r.gears[o].speed.abs()) * 1000.0).round() / 1000.0) })
            }).collect();
            let pair = |v: &[(usize, usize)]| v.iter().map(|(x, y)| json!([r.gears[*x].line, r.gears[*y].line])).collect::<Vec<_>>();
            ok(json!({ "gears": gears, "meshes": pair(&r.meshes), "on_chains": pair(&r.chained), "shared_axles": pair(&r.shared), "trains": trains }))
        }
        "stability_check" => {
            let n = ed.run_stability();
            let marked: Vec<usize> = ed.tools.unstable.clone().map(|s| { let mut v: Vec<usize> = s.into_iter().collect(); v.sort(); v }).unwrap_or_default();
            ok(json!({ "loose_parts": n, "indices": marked }))
        }
        "clutch_power_check" => {
            let (w, c) = ed.run_clutch_test();
            // By part drawn: `index` is the document line (a submodel's parts share its line).
            let mut marked: Vec<(usize, u32)> = ed.tools.clutch.as_ref().map(|c| c.0.iter().filter(|(_, k)| **k != crate::clutch::FINE_COLOUR).map(|(i, k)| (*i, *k)).collect()).unwrap_or_default();
            marked.sort();
            let weights = ed.clutch_weights.as_ref().is_some_and(|w| w.source.is_some());
            let list: Vec<Value> = marked.iter().filter_map(|(i, k)| ed.instances.get(*i).map(|p| json!({ "index": p.line, "part": p.name, "colour": k }))).collect();
            let tipping: Vec<Value> = ed
                .tools
                .tipping
                .iter()
                .flatten()
                .map(|t| {
                    let mut lines: Vec<usize> = t.parts.iter().filter_map(|i| ed.instances.get(*i).map(|p| p.line)).collect();
                    lines.sort();
                    lines.dedup();
                    json!({ "tips": t.tips(), "ratio": t.ratio, "parts": t.parts.len(), "centre_of_mass": t.com.to_array(), "floor_min": t.support_min.to_array(), "floor_max": t.support_max.to_array(), "indices": lines })
                })
                .collect();
            let tips = tipping.iter().filter(|t| t["tips"] == true).count();
            ok(json!({ "warnings": w, "cautions": c, "marked": list, "studio_weights": weights, "tipping_structures": tips, "structures": tipping }))
        }
        "import_3d_model" => {
            use crate::sculpt::{Opts, Up, BRICKS};
            let path = std::path::PathBuf::from(need(a, "path")?);
            let int = |k: &str| a.get(k).and_then(Value::as_u64).map(|v| v as u32);
            let flag = |k: &str| a.get(k).and_then(Value::as_bool);
            let d = Opts::default();
            let mut o = Opts {
                size: int("size").unwrap_or(d.size),
                skin: int("wall").unwrap_or(d.skin),
                base: int("base").unwrap_or(d.base),
                up: match text(a, "up") {
                    Some(s) => Up::parse(s).ok_or_else(|| format!("up must be one of +X +Y +Z -X -Y -Z, not {s}"))?,
                    None => Up::for_file(&path),
                },
                merge: flag("merge").unwrap_or(true),
                layer_colours: flag("layer_colours").unwrap_or(false),
                steps: flag("steps").unwrap_or(true),
                submodel: flag("submodel").unwrap_or(false),
                ..d
            };
            if let Some(list) = a.get("bricks").and_then(Value::as_array) {
                let want: Vec<String> = list.iter().filter_map(Value::as_str).map(|s| s.trim().to_lowercase()).collect();
                for (k, (_, l, s)) in BRICKS.iter().enumerate() {
                    o.use_brick[k] = k == 0 || want.contains(&format!("{s}x{l}")) || want.contains(&format!("{l}x{s}"));
                }
            }
            let before = ed.step_count();
            let n = ed.import_sculpture(&path, &o)?;
            let mut used: std::collections::BTreeMap<String, usize> = Default::default();
            for l in &ed.selection {
                if let Some(p) = ed.doc.part(*l) {
                    *used.entry(p.name.clone()).or_default() += 1;
                }
            }
            ok(json!({ "bricks": n, "by_part": used, "steps_before": before, "steps_after": ed.step_count(), "up": o.up.label() }))
        }
        "tutorial" => {
            use crate::tutorial::{FINISH, STAGES};
            match need(a, "action")? {
                "start" => ed.tutorial_start(),
                "next" => ed.tutorial_next(),
                "prev" => ed.tutorial_prev(),
                "goto" => {
                    let s = a.get("stage").and_then(Value::as_u64).ok_or("goto needs stage")? as usize;
                    if !(1..=FINISH).contains(&s) {
                        return Err(format!("stage must be 1..={FINISH}"));
                    }
                    ed.tutorial_go(s);
                }
                "finish" => ed.tutorial_finish(),
                "status" => {}
                other => return Err(format!("unknown action {other}")),
            }
            let t = &ed.tutorial;
            let st = &STAGES[t.stage];
            let check = t.running() && ed.tutorial_check(text(a, "search").unwrap_or(""));
            ok(json!({ "running": t.running(), "stage": t.stage, "title": st.title, "text": st.text, "progress": st.progress, "manual": st.manual, "passed": check, "completed_once": t.completed, "parts": ed.instances.len(), "title_of_model": ed.title }))
        }
        "recent_parts" => ok(json!({ "parts": ed.recent_parts })),
        "check_for_updates" => {
            let r = crate::update::latest()?;
            let found = crate::bundle::newest_of_installed();
            let bundles: Vec<Value> = crate::bundle::installed()
                .iter()
                .map(|b| {
                    let n = found.iter().find(|f| f.0 == b.info.id).and_then(|f| f.1.as_ref().ok());
                    json!({ "id": b.info.id, "name": b.info.name, "installed": b.info.version, "newest": n.map(|n| &n.version), "newer": n.is_some_and(|n| crate::update::newer(&n.version, &b.info.version)), "url": n.map(|n| &n.url) })
                })
                .collect();
            ok(json!({ "current": crate::update::current(), "latest": r.version, "newer": r.is_newer(), "notes": r.notes, "via": r.via, "can_install": crate::update::installed_exe().map(|p| p.display().to_string()).unwrap_or_else(|e| e), "bundles": bundles }))
        }
        "install_update" => {
            let r = crate::update::latest()?;
            if !r.is_newer() {
                return Err(format!("BrickCraft {} is the newest version", crate::update::current()));
            }
            let v = crate::update::install(&r)?;
            ok(json!({ "installed": v, "program": crate::update::installed_exe()?.display().to_string(), "note": "the new version is used from the next start" }))
        }
        "color_check" => {
            if !ed.colour_avail().is_loaded() {
                return Err("needs BrickLink Studio installed (its data/elementInfoList.json lists the colours each part is made in)".into());
            }
            let (problems, unknown) = ed.colour_problems();
            let rows: Vec<Value> = problems
                .iter()
                .map(|p| json!({ "part": p.part, "description": ed.lib.description(&p.part), "color": p.colour, "color_name": ed.lib.colours.name(p.colour), "indices": p.lines, "made_in": p.suggestions.iter().map(|c| json!({ "color": c, "name": ed.lib.colours.name(*c) })).collect::<Vec<_>>() }))
                .collect();
            ok(json!({ "problems": rows, "parts_in_wrong_colour": problems.iter().map(|p| p.lines.len()).sum::<usize>(), "not_checked": unknown }))
        }
        "part_numbers" => {
            let part = crate::ldraw::norm_name(need(a, "part")?);
            let round = |x: f64, by: f64| (x * by).round() / by;
            let motors = crate::point::motors(&mut ed.lib, &part);
            if !motors.is_empty() {
                let of = |(what, d): &(String, crate::motion::drive::Does)| {
                    let mut v = does(d);
                    if !what.is_empty() {
                        v["when"] = json!(what);
                    }
                    v
                };
                return ok(json!({ "part": part, "name": ed.lib.description(&part), "motor": motors.iter().map(of).collect::<Vec<_>>() }));
            }
            let x = crate::motion::drive::tyre(&mut ed.lib, &part).ok_or(format!("{part} is neither a motor nor a tyre"))?;
            let [_, grass, road, loose, wet, ice] = x.grips.map(|g| round(g, 100.0));
            ok(json!({ "part": part, "name": ed.lib.description(&part), "tyre": { "tread": crate::motion::tread::kind(x.open), "wide_mm": round(x.wide, 10.0), "road": road, "grass": grass, "loose": loose, "wet": wet, "ice": ice } }))
        }
        "part_colors" => {
            let part = need(a, "part")?.to_string();
            let mut c: Vec<u32> = ed.made_in(&[part.clone()]).ok_or(format!("{part} isn't in Studio's element list"))?.into_iter().collect();
            c.sort();
            ok(json!({ "part": part, "colors": c.iter().map(|c| json!({ "color": c, "name": ed.lib.colours.name(*c) })).collect::<Vec<_>>() }))
        }
        "page_style" => {
            let page = match a.get("page") {
                Some(_) => Some(page_arg(a)?),
                None => None,
            };
            if flag(a, "reset") == Some(true) {
                let p = page.ok_or("reset needs page")?;
                ed.layout(|ins, n| ins.set_style(n, Some(p), None))?;
            } else {
                let base = match page {
                    Some(p) => ed.pages().get(p).map(|pg| pg.style).ok_or_else(|| format!("there is no page {}", p + 1))?,
                    None => ed.ins.global_style(),
                };
                let s = crate::ins::PageStyle::from_json(a, base);
                ed.layout(|ins, n| ins.set_style(n, page, Some(s)))?;
            }
            page_list(ed)
        }
        "page_step_view" => {
            let p = page_arg(a)?;
            let slot = a.get("slot").and_then(Value::as_u64).unwrap_or(1).max(1) as usize - 1;
            let view = if flag(a, "reset") == Some(true) {
                None
            } else {
                let cur = ed.pages().get(p).and_then(|pg| pg.slots.get(slot)).and_then(|s| s.view).unwrap_or_default();
                Some(crate::ins::StepView { yaw: num(a, "yaw").unwrap_or(cur.yaw) + num(a, "turn").unwrap_or(0.0), pitch: num(a, "pitch").unwrap_or(cur.pitch), zoom: num(a, "zoom").unwrap_or(cur.zoom) })
            };
            ed.layout(|ins, n| ins.set_step_view(n, p, slot, view))?;
            if flag(a, "following") == Some(true) {
                // Studio's "apply to following steps": every later step slot gets the same camera.
                let later: Vec<(usize, usize)> = ed.pages().iter().enumerate().flat_map(|(pi, pg)| {
                    pg.slots.iter().enumerate().filter(|(_, s)| matches!(s.kind, crate::ins::SlotKind::Step(Some(_)))).map(move |(si, _)| (pi, si))
                }).filter(|&(pi, si)| (pi, si) > (p, slot)).collect();
                for (pi, si) in later {
                    ed.layout(|ins, n| ins.set_step_view(n, pi, si, view))?;
                }
            }
            page_list(ed)
        }
        "page_step_component" => {
            let p = page_arg(a)?;
            let slot = a.get("slot").and_then(Value::as_u64).unwrap_or(1).max(1) as usize - 1;
            let comp = text(a, "component").ok_or("component is required")?.to_string();
            let on = flag(a, "visible").ok_or("visible is required")?;
            ed.layout(|ins, n| ins.set_step_component(n, p, slot, &comp, on))?;
            page_list(ed)
        }
        "page_lock" => {
            let p = page_arg(a)?;
            let on = flag(a, "locked").ok_or("locked is required")?;
            ed.layout(|ins, n| ins.set_locked(n, p, on))?;
            page_list(ed)
        }
        "size_guide_candidates" => {
            let p = page_arg(a)?;
            let c = ed.size_guide_candidates(p)?;
            ok(json!({ "parts": c.iter().map(|(n, col, d)| json!({ "part": n, "color": col, "color_name": ed.lib.colours.name(*col), "description": d })).collect::<Vec<_>>() }))
        }
        "add_size_guide" => {
            let p = page_arg(a)?;
            let part = text(a, "part").map(|s| crate::ldraw::norm_name(if s.to_lowercase().ends_with(".dat") { s.to_string() } else { format!("{s}.dat") }.as_str()));
            // No colour given: the part's own colour on that page (not the current colour).
            let col = match a.get("color").and_then(Value::as_u64) {
                Some(c) => c as u32,
                None => part
                    .as_deref()
                    .and_then(|n| ed.size_guide_candidates(p).ok()?.into_iter().find(|(m, _, _)| m.eq_ignore_ascii_case(n)).map(|(_, c, _)| c))
                    .unwrap_or(ed.cur_color),
            };
            let id = ed.add_size_guide(p, part.as_deref().map(|n| (n, col)))?;
            ok(json!({ "id": id }))
        }
        "add_flip" => {
            let p = page_arg(a)?;
            let id = ed.add_flip(p)?;
            ok(json!({ "id": id }))
        }
        "add_color_guide" => {
            let p = page_arg(a)?;
            let id = ed.add_color_guide(p)?;
            ok(json!({ "id": id }))
        }
        "add_bom_page" => {
            let at = a.get("after").and_then(Value::as_u64).map(|v| v as usize).unwrap_or(usize::MAX);
            let k = ed.layout(|ins, n| ins.add_bom_page(n, at))?;
            ok(json!({ "page": k + 1 }))
        }
        "render_animation" => {
            let path = std::path::PathBuf::from(need(a, "path")?);
            let w = a.get("width").and_then(Value::as_u64).unwrap_or(480).clamp(16, 3840) as u32;
            let h = a.get("height").and_then(Value::as_u64).unwrap_or(320).clamp(16, 2160) as u32;
            let mut set = crate::pathtrace::settings_from(a, w, h);
            if a.get("quality").is_none() && a.get("samples").is_none() {
                set.samples = 16;
            }
            let kind = if text(a, "kind") == Some("steps") { crate::pathtrace::anim::AnimKind::Steps } else { crate::pathtrace::anim::AnimKind::Turntable };
            let frames = a.get("frames").and_then(Value::as_u64).unwrap_or(36) as u32;
            let fps = a.get("fps").and_then(Value::as_u64).unwrap_or(12) as u32;
            ed.ensure_catalogue(false);
            if ed.view_rect.width() < 2.0 || ed.cam.dist <= 0.0 {
                ed.fit_view();
            }
            let started = std::time::Instant::now();
            let (n, dir) = ed.render_animation(kind, frames, fps, flag(a, "quick") != Some(true), set, &path, |_, _| true)?;
            ok(json!({ "frames": n, "gif": path.display().to_string(), "frames_folder": dir.display().to_string(), "seconds": started.elapsed().as_secs_f32() }))
        }
        "set_light" => {
            let lines: Vec<usize> = list(a, "indices").unwrap_or_else(|| ed.selection.clone());
            if lines.is_empty() {
                return Err("give indices or select parts first".into());
            }
            let off = flag(a, "off") == Some(true);
            let color = rgb(a);
            if let Some(want) = texts(a, "lamps").or_else(|| text(a, "lamps").map(|l| vec![l.into()])) {
                if a.get("strength").is_some() {
                    return Err("strength is for a whole part; give brightness (1 to 100 percent) with lamps".into());
                }
                let have: Vec<String> = ed.lights_of(&lines).into_iter().map(|l| l.0.name).collect();
                if have.is_empty() {
                    return Err("those parts have no lights of their own; leave lamps out to light a whole part".into());
                }
                let all = want.iter().any(|w| w == "all");
                if let Some(w) = want.iter().find(|w| !all && !have.contains(w)) {
                    return Err(format!("those parts have no light called {w}; they have: {}", have.join(", ")));
                }
                let to = (!off).then(|| (color, num(a, "brightness").map(|b| b.round().clamp(1.0, 100.0) as u8)));
                let n = ed.set_lamps(&lines, |n| all || want.iter().any(|w| w == n), to, true);
                return ok(json!({ "parts": n, "lights": if all { have } else { want }, "on": !off }));
            }
            let glow = (!off).then(|| crate::ldraw::Glow { color: color.unwrap_or([255, 214, 160]), strength: num(a, "strength").unwrap_or(4.0).clamp(0.1, 100.0) });
            let n = ed.set_glow(&lines.iter().map(|l| (*l, glow)).collect::<Vec<_>>());
            ok(json!({ "parts": n, "light": glow.map(|g| json!({ "color": g.color, "strength": g.strength })) }))
        }
        "add_set_palette" => {
            let (name, n, missing) = ed.add_set_palette(need(a, "set")?)?;
            ok(json!({ "palette": name, "kinds": n, "not_in_library": missing }))
        }
        "palette_from_model" => {
            let (name, n) = ed.palette_from_model(Path::new(need(a, "path")?))?;
            ok(json!({ "palette": name, "kinds": n }))
        }
        "palettes" => {
            const SECTIONS: [&str; 4] = ["built-in", "contest", "set", "folder"];
            let names = ed.palette_names();
            let list: Vec<Value> = names.into_iter().map(|(n, s)| json!({ "name": n, "section": SECTIONS[s as usize], "tiles": ed.palette_items(&n).map(|i| i.len()).unwrap_or(0) })).collect();
            ok(json!({ "palettes": list }))
        }
        "palette_parts" => {
            let name = text(a, "palette").unwrap_or(crate::studiopal::MAIN).to_string();
            let mut items = ed.palette_items(&name)?;
            if let Some(q) = text(a, "search").map(str::to_lowercase).filter(|q| !q.is_empty()) {
                items.retain(|it| crate::catalogue_match(&(it.part.clone(), it.desc.clone(), String::new()), &q));
            }
            let bl = text(a, "tab") == Some("bl");
            let limit = a.get("limit").and_then(Value::as_u64).unwrap_or(200) as usize;
            let groups: Vec<Value> = ed
                .group_palette(&name, &items, bl)
                .into_iter()
                .filter(|g| text(a, "category").is_none_or(|c| g.name.eq_ignore_ascii_case(c)))
                .map(|g| {
                    let tiles: Vec<Value> = g.items.iter().take(limit).map(|(it, sub)| json!({ "part": it.part, "description": it.desc, "colour": it.colour, "quantity": it.qty, "sub_category": sub })).collect();
                    json!({ "category": g.name, "count": g.items.len(), "sub_categories": g.subs.iter().map(|s| json!({ "name": s.0, "count": s.1 })).collect::<Vec<_>>(), "tiles": tiles })
                })
                .collect();
            ok(json!({ "palette": name, "tab": if bl { "bl" } else { "shapes" }, "categories": groups }))
        }
        "palette_folders" => ok(json!({ "folders": ed.palette_folders.iter().map(|(n, p)| json!({ "name": n, "parts": p })).collect::<Vec<_>>() })),
        "palette_folder_add" => {
            let folder = need(a, "folder")?.to_string();
            let parts: Vec<String> = match a.get("parts").and_then(Value::as_array) {
                Some(list) => {
                    let mut out = Vec::new();
                    for p in list {
                        out.push(part_file(ed, Some(p))?);
                    }
                    out
                }
                None => ed.selected_part_names(),
            };
            let n = ed.add_to_folder(&folder, &parts)?;
            ok(json!({ "folder": folder, "added": n }))
        }
        "bundles" => {
            let quiet = |_: String| {};
            let said = match need(a, "action")? {
                "list" => {
                    let have: Vec<Value> = crate::bundle::installed().iter().map(|b| json!({ "id": b.info.id, "name": b.info.name, "version": b.info.version, "author": b.info.author, "about": b.info.about, "page": b.info.page, "parts": b.parts, "flexible_kinds": b.kinds, "palettes": b.palettes })).collect();
                    let more: Vec<Value> = crate::bundle::listed().iter().map(|b| json!({ "id": b.id, "name": b.name, "about": b.about, "url": b.url, "installed": have.iter().any(|h| h["id"] == b.id.as_str()) })).collect();
                    return ok(json!({ "installed": have, "on_github": more }));
                }
                "install" => match text(a, "url") {
                    Some(u) => crate::bundle::fetch(u, &quiet)?,
                    None => crate::bundle::install(Path::new(need(a, "path")?), &quiet)?,
                },
                "remove" => crate::bundle::remove(need(a, "id")?)?,
                "make" => {
                    let palettes = ed.palette_files(&texts(a, "palettes").unwrap_or_default())?;
                    crate::bundle::make(Path::new(need(a, "path")?), text(a, "out").map(Path::new), &palettes, &quiet)?.1
                }
                other => return Err(format!("unknown action {other}")),
            };
            ed.take_bundles();
            ok(json!({ "result": said }))
        }
        "exchange_import" => ok(json!({ "result": ed.exchange_import(Path::new(need(a, "path")?))? })),
        "exchange_export" => {
            ok(json!({ "result": ed.exchange_export(Path::new(need(a, "path")?), texts(a, "palettes").as_deref(), texts(a, "custom_parts").as_deref())? }))
        }
        "palette_folder_remove" => {
            let folder = need(a, "folder")?.to_string();
            ed.remove_from_folder(&folder, text(a, "part"))?;
            ok(json!({ "removed": text(a, "part").unwrap_or("the folder") }))
        }
        "add_reference_image" => {
            let path = need(a, "path")?;
            let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
            let name = Path::new(path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| "picture.png".into());
            let k = ed.add_reference_image(&name, bytes)?;
            ed.edit_reference_image(k, |r| set_refimg(r, a))?;
            ok(refimg_row(ed, k))
        }
        "list_reference_images" => ok(json!({ "reference_images": (0..ed.refimgs.list.len()).map(|k| refimg_row(ed, k)).collect::<Vec<_>>() })),
        "set_reference_image" => {
            let k = (num(a, "index").ok_or("index is required")?.max(1.0) as usize) - 1;
            ed.edit_reference_image(k, |r| set_refimg(r, a))?;
            ok(refimg_row(ed, k))
        }
        "remove_reference_image" => {
            let k = (num(a, "index").ok_or("index is required")?.max(1.0) as usize) - 1;
            ed.remove_reference_image(k)?;
            ok(json!({ "left": ed.refimgs.list.len() }))
        }
        "page_add" => {
            let at = num(a, "at").map(|p| (p as usize).saturating_sub(1)).unwrap_or(usize::MAX);
            let t = text(a, "template").unwrap_or("OneByOne").to_string();
            let k = ed.layout(|ins, n| ins.add_page(n, at, &t))?;
            ok(json!({ "page": k + 1, "pages": ed.pages().len() }))
        }
        "page_remove" => {
            let p = page_arg(a)?;
            ed.layout(|ins, n| ins.remove_page(n, p))?;
            ok(json!({ "pages": ed.pages().len() }))
        }
        "page_template" => {
            let p = page_arg(a)?;
            let t = need(a, "template")?.to_string();
            ed.layout(|ins, n| ins.set_template(n, p, &t))?;
            page_list(ed)
        }
        "page_layout" => {
            let p = page_arg(a)?;
            let b = need(a, "box")?.to_string();
            let (x, y) = (num(a, "x").ok_or("x is required")?, num(a, "y").ok_or("y is required")?);
            let pages = ed.pages();
            let page = pages.get(p).ok_or_else(|| format!("there is no page {}", p + 1))?;
            if ["picture", "parts", "callout", "number"].contains(&b.as_str()) {
                let slot = num(a, "slot").map(|s| (s as usize).max(1) - 1).unwrap_or(0);
                let steps = crate::ins::flat_steps(&ed.doc);
                let s = page.slots.get(slot).ok_or_else(|| format!("page {} has no slot {}", p + 1, slot + 1))?;
                let crate::ins::SlotKind::Step(Some(k)) = s.kind else { return Err("that slot holds no step".into()) };
                let cur = crate::ins::step_boxes(s, &steps[k]);
                let now = match b.as_str() { "picture" => cur.picture, "parts" => cur.parts, "callout" => cur.callout, _ => cur.number }.ok_or_else(|| format!("this step has no {b} box"))?;
                let r = [x, y, num(a, "w").unwrap_or(now[2]), num(a, "h").unwrap_or(now[3])];
                ed.layout(|ins, n| ins.set_box(n, p, slot, &b, r))?;
            } else {
                let it = page.items.iter().find(|i| i.id == b).ok_or_else(|| format!("page {} has no box or item {b}", p + 1))?;
                let r = [x, y, num(a, "w").unwrap_or(it.rect[2]), num(a, "h").unwrap_or(it.rect[3])];
                ed.layout(|ins, n| ins.move_item(n, p, &b, r, None))?;
            }
            ok(json!({ "moved": b }))
        }
        "add_text" => {
            let p = page_arg(a)?;
            let t = need(a, "text")?.to_string();
            let size = num(a, "size").unwrap_or(20.0);
            let h = num(a, "h").unwrap_or(size / crate::ins::PX_PER_MM * 1.25 * t.lines().count().max(1) as f32);
            let w = num(a, "w").unwrap_or_else(|| t.lines().map(|l| crate::ins::text_width(l, size / crate::ins::PX_PER_MM)).fold(10.0, f32::max));
            let kind = crate::ins::ItemKind::Text { text: t, size, color: hex_colour(text(a, "color")), bold: flag(a, "bold").unwrap_or(false) };
            let r = [num(a, "x").unwrap_or(0.0), num(a, "y").unwrap_or(0.0), w, h];
            let id = ed.layout(|ins, n| ins.add_item(n, p, kind, r))?;
            ok(json!({ "id": id }))
        }
        "add_arrow" => {
            let p = page_arg(a)?;
            let pts: Vec<[f32; 2]> = a.get("points").and_then(Value::as_array).ok_or("points is required")?.iter().filter_map(|q| q.as_array().filter(|v| v.len() == 2).map(|v| [v[0].as_f64().unwrap_or(0.0) as f32, v[1].as_f64().unwrap_or(0.0) as f32])).collect();
            if pts.len() < 2 {
                return Err("an arrow needs at least two points [[x, y], [x, y]]".into());
            }
            let kind = crate::ins::ItemKind::Arrow { pts, width: num(a, "thickness").unwrap_or(4.0), color: hex_colour(text(a, "color")) };
            let id = ed.layout(|ins, n| ins.add_item(n, p, kind, [0.0; 4]))?;
            ok(json!({ "id": id }))
        }
        "add_image" => {
            let p = page_arg(a)?;
            let path = need(a, "path")?;
            let img = image::open(path).map_err(|e| format!("{path}: {e}"))?;
            let mut png = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
            let w = num(a, "w").ok_or("w is required")?;
            let h = num(a, "h").unwrap_or(w * img.height() as f32 / img.width().max(1) as f32);
            let r = [num(a, "x").unwrap_or(0.0), num(a, "y").unwrap_or(0.0), w, h];
            let id = ed.layout(|ins, n| {
                let res = ins.add_image_bytes(png);
                ins.add_item(n, p, crate::ins::ItemKind::Image { path: res }, r)
            })?;
            ok(json!({ "id": id }))
        }
        "remove_item" => {
            let p = page_arg(a)?;
            let id = need(a, "id")?.to_string();
            ed.layout(|ins, n| ins.remove_item(n, p, &id))?;
            ok(json!({ "removed": id }))
        }
        "page_setup" => {
            let s = ed.ins.setup();
            let paper = text(a, "paper").unwrap_or(if s.paper == "Custom" { "A4" } else { s.paper }).to_string();
            let portrait = flag(a, "portrait").unwrap_or(s.h > s.w);
            let margin = num(a, "margin").unwrap_or(s.margins[0]);
            ed.layout(|ins, n| ins.set_setup(n, &paper, portrait, margin))?;
            if let Some(h) = flag(a, "highlight_new") {
                ed.layout(|ins, n| ins.set_highlight_new(n, h))?;
            }
            page_list(ed)
        }
        "page_undo" => {
            let done = if flag(a, "redo") == Some(true) { ed.ins.redo() } else { ed.ins.undo() };
            ed.dirty = true;
            ok(json!({ "done": done, "pages": ed.pages().len() }))
        }
        "export_instructions" => {
            let f = text(a, "format").unwrap_or("pdf");
            if f != "pdf" && f != "png" {
                return Err("format is pdf or png".into());
            }
            let p = PathBuf::from(need(a, "path")?);
            ed.write_export(f, &p)?;
            ok(json!({ "exported": p, "format": f, "pages": ed.pages().len() }))
        }
        "creator_new" => {
            ed.creator.new_design();
            ok(json!({ "components": 0 }))
        }
        "creator_open" => {
            ed.cr_open(Path::new(need(a, "path")?))?;
            creator_list(ed)
        }
        "creator_add_brick" => {
            let w = num(a, "w").ok_or("w is required")?.round().max(1.0);
            let d = num(a, "d").ok_or("d is required")?.round().max(1.0);
            let given = num(a, "h_plates");
            let ty = match text(a, "type") {
                Some(t) => BrickType::from_token(t).ok_or_else(|| format!("unknown type {t}"))?,
                None if given.is_some_and(|h| h < 3.0) => BrickType::Plate,
                None => BrickType::Brick,
            };
            // A plate or tile is one plate high unless told otherwise, a brick three.
            let h = given.unwrap_or(if ty == BrickType::Brick { 3.0 } else { 1.0 }).max(1.0);
            if let Some(c) = colour(ed, a.get("color"))? {
                ed.creator.color = c;
            }
            ed.cr_set_tool(CTool::Brick);
            ed.creator.brick = ty;
            ed.creator.height = h * 8.0;
            let (x0, z0) = (num(a, "x").unwrap_or(-w / 2.0), num(a, "z").unwrap_or(-d / 2.0));
            let base = -num(a, "y").unwrap_or(0.0) * 8.0;
            let ca = Vec3::new(x0 * 20.0 + 10.0, base, z0 * 20.0 + 10.0);
            let cb = Vec3::new((x0 + w - 1.0) * 20.0 + 10.0, base, (z0 + d - 1.0) * 20.0 + 10.0);
            let i = ed.cr_draw_rect(ca, cb);
            // Exactly the asked footprint (the mouse's rounding drops a cell from odd sizes).
            {
                let e = &mut ed.creator.elems[i];
                e.min.x = x0 * 20.0;
                e.max.x = (x0 + w) * 20.0;
                e.min.z = z0 * 20.0;
                e.max.z = (z0 + d) * 20.0;
                ed.creator.changed();
            }
            // Its own studs: regular (default for bricks and plates), hollow, or none.
            if let Some(st) = text(a, "studs") {
                let want = match st {
                    "regular" => Some(StudType::Regular),
                    "hollow" => Some(StudType::Hollow),
                    "none" => None,
                    s => return Err(format!("studs is regular, hollow or none, not {s}")),
                };
                if let Kind::Body { studs, .. } = &mut ed.creator.elems[i].kind {
                    *studs = want;
                }
                ed.creator.changed();
            }
            ok(elem_row(ed, i))
        }
        "creator_add_stud" => {
            ed.cr_set_tool(CTool::Stud);
            ed.creator.stud = if flag(a, "hollow") == Some(true) { StudType::Hollow } else { StudType::Regular };
            creator_click(ed, a, false)
        }
        "creator_add_bottom" => {
            let k = need(a, "kind")?;
            ed.cr_set_tool(CTool::Bottom);
            ed.creator.bottom = match k {
                "base" | "empty" => BottomType::Empty,
                t => BottomType::from_token(t).ok_or_else(|| format!("unknown bottom {t}"))?,
            };
            let mut a = a.clone();
            a["face"] = json!("bottom");
            creator_click(ed, &a, false)
        }
        "creator_add_accessory" => {
            let k = need(a, "kind")?;
            ed.cr_set_tool(CTool::Acc);
            ed.creator.acc = AccType::from_token(k).ok_or_else(|| format!("unknown accessory {k}"))?;
            creator_click(ed, a, flag(a, "long").unwrap_or(false))
        }
        "creator_cut_hole" => {
            let k = need(a, "kind")?;
            ed.cr_set_tool(CTool::Hole);
            ed.creator.hole = HoleType::from_token(k).ok_or_else(|| format!("unknown hole {k}"))?;
            creator_click(ed, a, flag(a, "through").unwrap_or(false))
        }
        "creator_add_decal" => {
            ed.cr_load_decal(Path::new(need(a, "path")?))?;
            ed.cr_set_tool(CTool::Decal);
            creator_click(ed, a, false)
        }
        "creator_add_lamp" => {
            use crate::lamp::{valid_name, Faces, BAD_NAME};
            let name = valid_name(need(a, "name")?).ok_or(BAD_NAME)?;
            let c = &mut ed.creator;
            c.light.faces = match text(a, "shape").unwrap_or("round") {
                "round" => Faces::Round,
                "square" => Faces::Square,
                "faces" => Faces::All,
                other => return Err(format!("unknown shape {other}: round, square or faces")),
            };
            c.light_size = num(a, "size").unwrap_or(0.4).clamp(0.05, 50.0) * 20.0;
            let (at, n, _) = creator_spot(ed, a)?;
            // Seen from just outside the component, as the mouse would.
            let i = ed.cr_light_at(at + n, -n).ok_or("there is no face there")?;
            let e = &mut ed.creator.elems[i];
            let l = e.lamp().unwrap();
            e.set_lamp(crate::lamp::Lamp { name, color: rgb(a).unwrap_or(l.color), strength: num(a, "strength").unwrap_or(l.strength).clamp(0.1, 100.0), on: flag(a, "on") == Some(true), ..l });
            ed.creator.changed();
            ok(elem_row(ed, i))
        }
        "creator_open_part" => {
            let l = a.get("index").and_then(Value::as_u64).ok_or("index is required")? as usize;
            let (name, color) = ed.doc.part(l).map(|p| (p.name.clone(), p.color)).ok_or_else(|| bad_index(ed, l))?;
            ed.cr_open_part(&name, color);
            creator_list(ed)
        }
        "creator_list" => creator_list(ed),
        "creator_optimize_print" => {
            if let Some(t) = list(a, "indices") {
                ed.creator.sel = t.into_iter().filter(|i| *i < ed.creator.elems.len()).map(|i| (i, Piece::Whole)).collect();
            }
            let (blocks, kept, decals) = ed.cr_optimize_print();
            let mut v = creator_list(ed)?;
            v.insert(0, json!({ "type": "text", "text": json!({ "blocks": blocks, "connections_kept": kept, "decals_removed": decals }).to_string() }));
            Ok(v)
        }
        "creator_delete" => {
            let mut t = list(a, "indices").ok_or("indices is required")?;
            t.retain(|i| *i < ed.creator.elems.len());
            ed.creator.sel = t.iter().map(|i| (*i, Piece::Whole)).collect();
            ed.creator.delete_selection();
            creator_list(ed)
        }
        "creator_save" => {
            let p = PathBuf::from(need(a, "path")?);
            ed.cr_save_to(&p)?;
            ok(json!({ "saved": p }))
        }
        "creator_export" => {
            if ed.creator.elems.is_empty() {
                return Err("the design is empty".into());
            }
            let f = &mut ed.creator.export;
            f.file = need(a, "file")?.to_string();
            f.name = text(a, "name").unwrap_or("").to_string();
            f.overwrite = flag(a, "overwrite").unwrap_or(false);
            f.to_studio = flag(a, "to_studio").unwrap_or(false);
            f.selected_only = false;
            let file = ed.cr_export()?;
            ok(json!({ "part": file, "use": format!("place_part with part={file}") }))
        }
        _ => Err(format!("unknown tool {name}")),
    }
}

fn set_refimg(r: &mut crate::refimg::RefImage, a: &Value) {
    if ["x", "y", "z"].iter().any(|k| a.get(*k).is_some()) {
        let l = ldu(a);
        let get = |k: &str, cur: f32, per: f32| num(a, k).map(|v| if l { v } else { v * per }).unwrap_or(cur);
        r.pos = Vec3::new(get("x", r.pos.x, 20.0), if l { get("y", r.pos.y, 1.0) } else { num(a, "y").map(|v| -v * 8.0).unwrap_or(r.pos.y) }, get("z", r.pos.z, 20.0));
    }
    if let Some(w) = num(a, "width") {
        let k = r.size[1] / r.size[0];
        let w = if ldu(a) { w } else { w * 20.0 };
        r.size = [w, w * k];
    }
    if let Some(f) = text(a, "facing").and_then(crate::refimg::Facing::parse) {
        r.facing = f;
    }
    if let Some(o) = num(a, "opacity") {
        r.opacity = o;
    }
    if let Some(h) = flag(a, "hidden") {
        r.hidden = h;
    }
    if let Some(l) = flag(a, "locked") {
        r.locked = l;
    }
}

fn refimg_row(ed: &Editor, k: usize) -> Value {
    let r = &ed.refimgs.list[k];
    json!({ "index": k + 1, "name": r.name, "centre": { "x": r.pos.x / 20.0, "y": -r.pos.y / 8.0, "z": r.pos.z / 20.0 }, "w_studs": r.size[0] / 20.0, "h_studs": r.size[1] / 20.0, "facing": r.facing.name(), "opacity": r.opacity, "hidden": r.hidden, "locked": r.locked })
}

fn page_arg(a: &Value) -> Result<usize, String> {
    let p = num(a, "page").ok_or("page is required (1 = the first page)")?;
    if p < 1.0 {
        return Err("pages count from 1".into());
    }
    Ok(p as usize - 1)
}

fn hex_colour(s: Option<&str>) -> [u8; 3] {
    let h = s.unwrap_or("#000000").trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).unwrap_or(0);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

fn page_list(ed: &Editor) -> Result<Vec<Value>, String> {
    use crate::ins::{ItemKind, SlotKind};
    let steps = crate::ins::flat_steps(&ed.doc);
    let setup = ed.ins.setup();
    let r4 = |r: [f32; 4]| json!({ "x": (r[0] * 10.0).round() / 10.0, "y": (r[1] * 10.0).round() / 10.0, "w": (r[2] * 10.0).round() / 10.0, "h": (r[3] * 10.0).round() / 10.0 });
    let pages: Vec<Value> = ed
        .pages()
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let slots: Vec<Value> = p
                .slots
                .iter()
                .map(|s| match &s.kind {
                    SlotKind::Step(Some(k)) => {
                        let b = crate::ins::step_boxes(s, &steps[*k]);
                        json!({ "step": k + 1, "picture": b.picture.map(r4), "parts": b.parts.map(r4), "callout": b.callout.map(r4), "number": b.number.map(r4) })
                    }
                    SlotKind::Step(None) => json!({ "step": null }),
                    SlotKind::Bom => json!({ "parts_list_page": true }),
                    SlotKind::Cover => json!({ "cover": true }),
                    SlotKind::Free => json!({ "free": true }),
                })
                .collect();
            let items: Vec<Value> = p
                .items
                .iter()
                .map(|it| {
                    let (kind, extra) = match &it.kind {
                        ItemKind::Text { text, .. } => ("text", json!(text)),
                        ItemKind::Arrow { pts, .. } => ("arrow", json!(pts)),
                        ItemKind::Image { path } => ("picture", json!(path)),
                        ItemKind::SizeGuide { part, label, len, .. } => ("size_guide", json!({ "part": part, "studs": label, "length_mm": len })),
                        ItemKind::Flip => ("flip", Value::Null),
                        ItemKind::ColorGuide { colours } => ("color_guide", json!(colours.iter().map(|c| &c.1).collect::<Vec<_>>())),
                    };
                    json!({ "id": it.id, "kind": kind, "box": r4(it.rect), "content": extra })
                })
                .collect();
            json!({ "page": i + 1, "template": p.template, "made_by_brickcraft": p.generated, "locked": p.locked, "own_style": p.own_style, "style": p.style.to_json(), "slots": slots, "items": items })
        })
        .collect();
    ok(json!({ "paper": setup.paper, "w_mm": setup.w, "h_mm": setup.h, "margins_mm": setup.margins, "edited": ed.ins.edited, "pages": pages }))
}

/// A part's connectors in world space (LDU).
/// Why a part isn't connected: the nearest connector of another part that would fit one of
/// its own, and how far off it is (LDU, LDraw axes: y down).
fn near_miss(ed: &mut Editor, line: usize) -> Value {
    let Ok(mine) = part_conns(ed, line) else { return Value::Null };
    let others: Vec<usize> = ed.instances.iter().map(|i| i.line).filter(|l| *l != line).collect();
    let mut best: Option<(f32, usize, usize, usize, Conn, Conn)> = None;
    for o in others {
        let Ok(theirs) = part_conns(ed, o) else { continue };
        for (i, c) in mine.iter().enumerate() {
            for (j, t) in theirs.iter().enumerate() {
                if c.kind.mates(t.kind) {
                    let d = c.pos.distance(t.pos);
                    if best.as_ref().is_none_or(|b| d < b.0) {
                        best = Some((d, i, o, j, *c, *t));
                    }
                }
            }
        }
    }
    match best {
        None => json!({ "text": "none of its connectors fits any connector of the other parts" }),
        Some((d, i, o, j, _, _)) if d < 0.5 => json!({
            "text": format!("its connector {i} is on connector {j} of part {o}, but that group isn't joined to the rest of the model yet; it counts once the group is"),
            "connector": i, "onto": o, "to": j, "distance": d, "move_ldu": [0.0, 0.0, 0.0],
        }),
        Some((d, i, o, j, c, t)) => {
            let off = t.pos - c.pos;
            json!({
                "text": format!("no connector meets another: nearest fit is its connector {i} ({:?}) and connector {j} ({:?}) of part {o}, {:.1} LDU apart; move it by [{:.1}, {:.1}, {:.1}] LDU (y down) or use connect", c.kind, t.kind, d, off.x, off.y, off.z),
                "connector": i, "onto": o, "to": j, "distance": d, "move_ldu": [off.x, off.y, off.z],
            })
        }
    }
}

/// What the assistant hears of a flexible part: its length along the way it takes, and what it goes through.
fn flex_row(ed: &mut Editor, line: usize, s: &crate::flex::FlexSpec) -> Value {
    let i = ed.instances.iter().find(|i| i.line == line).cloned();
    let way = i.as_ref().and_then(|i| ed.laid(i)).map_or_else(|| crate::flex::centre_line(s), |l| l.1);
    let len = crate::flex::length(&way, s.kind == crate::flex::FlexKind::Band) / 20.0;
    let through = ed.in_the_way(line);
    let names: Vec<Value> = through.iter().map(|l| {
        let name = ed.instances.iter().find(|i| i.line == *l).map(|i| i.name.clone()).unwrap_or_default();
        json!({ "index": l, "description": ed.lib.description(&name) })
    }).collect();
    json!({ "index": line, "part": i.map(|i| i.name), "length_studs": (len * 10.0).round() / 10.0, "falls": s.falls, "clear": names.is_empty(), "through": names })
}

/// What a connection's kind is called in answers.
fn kind_name(k: ConnKind) -> String {
    match k {
        ConnKind::Rim(..) | ConnKind::Tyre(..) => crate::spots::name(k).into(),
        _ => k.mark().or(k.own_name()).map_or_else(|| format!("{k:?}"), str::to_string),
    }
}

fn part_conns(ed: &mut Editor, line: usize) -> Result<Vec<Conn>, String> {
    // (of a submodel all its parts)
    let all: Vec<crate::ldraw::Instance> = ed.instances.iter().filter(|i| i.line == line).cloned().collect();
    if all.is_empty() {
        return Err(bad_index(ed, line));
    }
    Ok(all.iter().flat_map(|i| crate::spots::with_mouths(&mut ed.lib, i)).collect())
}

/// Part indices are the part's line in the model file (they don't start at 0), so say which
/// ones exist.
fn bad_index(ed: &Editor, line: usize) -> String {
    let some: Vec<String> = steps_of(ed).into_keys().take(8).map(|l| l.to_string()).collect();
    if some.is_empty() {
        return format!("{line} is not a part index: the model has no parts yet");
    }
    format!("{line} is not a part index. Indices are the part's line in the file, not a count from 0; this model's are {}{} (see list_parts)", some.join(", "), if steps_of(ed).len() > 8 { ", ..." } else { "" })
}

fn need_selection(ed: &Editor) -> Result<usize, String> {
    let n = ed.selection.iter().filter(|l| ed.doc.part(**l).is_some()).count();
    if n == 0 { Err("nothing is selected (use select)".into()) } else { Ok(n) }
}

fn model_info(ed: &mut Editor) -> Result<Vec<Value>, String> {
    let mut bb = Aabb::empty();
    for i in ed.instances.clone() {
        let b = ed.lib.part(&i.name).body().transformed(&i.m);
        bb.add(b.min);
        bb.add(b.max);
    }
    let size = if bb.is_empty() { json!(null) } else { json!({ "w_studs": (bb.max.x - bb.min.x) / 20.0, "d_studs": (bb.max.z - bb.min.z) / 20.0, "h_plates": (bb.max.y - bb.min.y) / 8.0 }) };
    let mut kinds: std::collections::BTreeMap<&str, usize> = Default::default();
    for w in &ed.warnings {
        *kinds.entry(w.kind).or_default() += 1;
    }
    let sm = ed.sm();
    ok(json!({
        "title": ed.title,
        "path": ed.path,
        "unsaved_changes": ed.dirty,
        "parts": ed.instances.len(),
        "part_lines": ed.doc.parts_with_steps(&sm).len(),
        "steps": ed.step_count(),
        "current_step": ed.step + 1,
        "all_steps": ed.all_steps,
        "editing": if sm.name.is_empty() { "Main Model".to_string() } else { sm.name.clone() },
        "submodels": ed.doc.submodels().len(),
        "selection": ed.selection,
        "size": size,
        "warnings": kinds,
        "current_color": ed.cur_color,
        "library": ed.lib.root.as_ref().map(|r| r.display().to_string()).unwrap_or_else(|| "built-in starter parts".into()),
    }))
}

fn elem_row(ed: &Editor, i: usize) -> Value {
    let e = &ed.creator.elems[i];
    let s = e.size();
    json!({
        "index": i,
        "component": e.label(),
        "kind": format!("{:?}", e.kind),
        "color": fmt_color(e.color),
        "corner": { "x": e.min.x / 20.0, "z": e.min.z / 20.0, "y": -e.max.y / 8.0 },
        "size": { "w_studs": s.x / 20.0, "d_studs": s.z / 20.0, "h_plates": s.y / 8.0 },
    })
}

fn creator_list(ed: &Editor) -> Result<Vec<Value>, String> {
    let rows: Vec<Value> = (0..ed.creator.elems.len()).map(|i| elem_row(ed, i)).collect();
    ok(json!({ "components": rows }))
}

/// The place a Brick Creator tool is asked to work at: the point, the way its face looks, the component.
fn creator_spot(ed: &Editor, a: &Value) -> Result<(Vec3, Vec3, Option<usize>), String> {
    let (x, y, z) = (num(a, "x").unwrap_or(0.0) * 20.0, -num(a, "y").unwrap_or(0.0) * 8.0, num(a, "z").unwrap_or(0.0) * 20.0);
    let face = text(a, "face").unwrap_or("top");
    let n = match face {
        "top" => Vec3::NEG_Y,
        "bottom" => Vec3::Y,
        "front" => Vec3::NEG_Z,
        "back" => Vec3::Z,
        "left" => Vec3::NEG_X,
        "right" => Vec3::X,
        f => return Err(format!("unknown face {f}")),
    };
    let ax = if n.x != 0.0 { 0 } else if n.y != 0.0 { 1 } else { 2 };
    let p = Vec3::new(x, y, z);
    // The component: the one asked for, else one whose face holds the point.
    let inside = |e: &crate::creator::Elem| (0..3).all(|k| k == ax || (p[k] >= e.min[k] - 1e-3 && p[k] <= e.max[k] + 1e-3));
    let hit = match a.get("element").and_then(Value::as_u64) {
        Some(i) if (i as usize) < ed.creator.elems.len() => Some(i as usize),
        Some(i) => return Err(format!("there is no component {i}")),
        None => ed.creator.elems.iter().enumerate().rev().find(|(_, e)| matches!(e.kind, Kind::Body { .. } | Kind::Import(_)) && inside(e)).map(|(i, _)| i),
    };
    let mut at = p;
    match hit {
        Some(i) => {
            let e = &ed.creator.elems[i];
            at[ax] = if n[ax] < 0.0 { e.min[ax] } else { e.max[ax] };
        }
        None if face == "top" => at.y = 0.0,
        None => return Err(format!("no component has a {face} face at that point (see creator_list)")),
    }
    Ok((ed.cr_anchor(at, n), n, hit))
}

/// One click of the current Brick Creator tool on a face, as the mouse would.
fn creator_click(ed: &mut Editor, a: &Value, drag: bool) -> Result<Vec<Value>, String> {
    let (start, n, hit) = creator_spot(ed, a)?;
    let i = ed.cr_draw_at(start, n, hit, drag).ok_or("the tool made nothing there")?;
    ok(elem_row(ed, i))
}

/// How a driving ring stands. `part`: what tells which part that is.
fn in_gear(g: &crate::motion::shift::InGear, mut part: impl FnMut(usize) -> Value) -> Value {
    json!({ "ring": part(g.ring), "in": g.now.map(&mut part), "gears": g.gears.iter().map(|k| part(*k)).collect::<Vec<_>>(), "pushed_by": g.by.iter().map(|k| part(*k)).collect::<Vec<_>>() })
}

/// Gives the car of this player the keys that `said` (`controls`) tells. `line`: the index of each part.
fn bind(p: &mut crate::play::Play, line: &[usize], said: Option<&Value>) -> Result<(), String> {
    use crate::play::keys::{Input, LetGo, Own, Spot, SLOWEST, SPOTS, WAYS};
    let two = p.who() == 1;
    let keys = |v: &Value| -> Result<Vec<Input>, String> {
        v.as_array().ok_or("a list of keys, e.g. [\"key:I\", \"pad:up\"]")?.iter().map(|k| Input::parse(k.as_str().unwrap_or("")).ok_or(format!("there is no {k}: e.g. key:W, key:ArrowUp, mouse:left, pad:r2, pad:lx+"))).collect()
    };
    for (k, x) in said.and_then(Value::as_object).into_iter().flatten() {
        // (what is said of the second player's car itself is always about them)
        if let Some(who) = ["car", "car2"].iter().position(|c| k == c).map(|w| w.max(p.who())) {
            for (way, v) in x.as_object().into_iter().flatten() {
                let at = WAYS.iter().position(|w| w == way).ok_or(format!("{k}: ahead, back, left, right, brake or clutch, not {way}"))?;
                p.drive.of_mut(who)[at] = keys(v)?;
            }
            continue;
        }
        let (n, side) = k.split_once(' ').map_or((k.as_str(), None), |(n, s)| (n, Some(s)));
        let c = p.controls.iter_mut().find(|c| n.parse() == Ok(line[c.part]) && side.is_none_or(|s| c.side() == Some(s))).ok_or(format!("no motor {k}"))?;
        let old = c.own.clone();
        // (a motor that drives the car must first get keys of its own)
        let own = flag(x, "own_keys").unwrap_or(old.own);
        let far = |k: &str, was: Option<f64>| x.get(k).map_or(was, Value::as_f64);
        let by = |k: &str, was: &Option<Vec<Input>>| x.get(k).map_or(Ok(was.clone()), |v| keys(v).map(Some));
        c.own = Own {
            own,
            by: if two { old.by } else { [by("one_way", &old.by[0])?, by("other_way", &old.by[1])?] },
            second: [by(if two { "one_way" } else { "one_way2" }, &old.second[0])?, by(if two { "other_way" } else { "other_way2" }, &old.second[1])?],
            speed: far("speed", Some(old.speed)).unwrap_or(1.0).clamp(SLOWEST, 1.0),
            turned: flag(x, "turned").unwrap_or(old.turned),
            let_go: match text(x, "let_go") {
                None => old.let_go,
                Some("stays") => LetGo::Stays,
                Some("back") => LetGo::Back,
                Some("goes_on") => LetGo::GoesOn,
                Some(l) => return Err(format!("let_go: stays, back or goes_on, not {l}")),
            },
            from: far("from", old.from),
            to: far("to", old.to),
            spots: match x.get("angles").and_then(Value::as_array) {
                None => old.spots,
                Some(all) => {
                    let own = |s: &Value, k: &str| s.get(k).map_or(Ok(vec![]), &keys);
                    let one = |s: &Value| Ok::<_, String>(Spot { at: s["at"].as_f64().ok_or("angles: each has at (degrees) and keys")?, by: if two { vec![] } else { own(s, "keys")? }, second: own(s, if two { "keys" } else { "keys2" })? });
                    all.iter().take(SPOTS).map(one).collect::<Result<_, _>>()?
                }
            },
        };
    }
    Ok(())
}

/// The motors of this player's car: what each does and what turns it.
/// How fast and strong a motor is, or what gears make of it.
fn does(d: &crate::motion::drive::Does) -> Value {
    let round = |x: f64, by: f64| (x * by).round() / by;
    json!({ "rpm": round(d.rpm, 10.0), "torque_ncm": round(d.ncm, 100.0), "watts": round(d.watts(), 100.0), "measured": d.known })
}

fn motors(p: &crate::play::Play, line: &[usize]) -> Value {
    use crate::motion::drive::Job;
    use crate::play::keys::{Input, LetGo};
    let Some(c) = &p.car else { return json!([]) };
    let round = |x: f64, by: f64| (x * by).round() / by;
    let named = |b: &[Input]| b.iter().map(Input::text).collect::<Vec<_>>();
    let motors = c.motors();
    let one = |(k, x): (usize, &crate::play::Control)| {
        let dead = p.dead.iter().find(|d| d.0 == k);
        let does = match x.job() {
            Job::Drives { .. } => "drives",
            Job::Steers { .. } => "steers",
            Job::Other => "turns something else",
            Job::Nothing => "turns nothing",
        };
        let mut v = json!({ "index": line[x.part], "name": x.name, "kind": if motors[k].servo { "servo" } else { "motor" }, "does": does, "speed": x.own.speed });
        let w = c.works(k);
        v["now"] = json!({ "rpm": round(w.rpm, 10.0), "torque_ncm": round(w.ncm, 100.0), "watts": round(crate::motion::drive::watts(w.rpm, w.ncm), 100.0) });
        v["most"] = self::does(&w.most);
        if let Some((_, why)) = dead {
            v["no_power"] = json!(why);
        }
        if x.job() == Job::Other {
            v["keys"] = json!({ "one_way": named(&x.by[0]), "other_way": named(&x.by[1]) });
            v["let_go"] = json!(match x.own.let_go {
                LetGo::Stays => "stays",
                LetGo::Back => "back",
                LetGo::GoesOn => "goes_on",
            });
            if !x.stops.is_empty() {
                v["gears"] = x.stops.iter().map(|(at, g)| json!({ "at": round(*at, 1.0), "gears": g.iter().map(|k| line[*k]).collect::<Vec<_>>() })).collect();
            }
            if !x.own.spots.is_empty() {
                v["angles"] = x.own.spots.iter().map(|s| json!({ "at": s.at, "keys": named(&s.by) })).collect();
            }
            if motors[k].servo {
                let [from, to] = x.reach(&motors[k]);
                v["turns"] = json!({ "from": round(from, 1.0), "to": round(to, 1.0), "now": round(motors[k].built + motors[k].angle.to_degrees(), 1.0) });
            }
        }
        v
    };
    p.controls.iter().enumerate().map(one).collect()
}

fn play(ed: &mut Editor, a: &Value) -> Result<Vec<Value>, String> {
    use crate::play::keys::{Drive, Now, Own, WAYS};
    use crate::play::sound::{Mixer, RATE, wav};
    let line: Vec<usize> = ed.instances.iter().map(|i| i.line).collect();
    let p = ed.play();
    bind(p, &line, a.get("controls"))?;
    if flag(a, "first_controls") == Some(true) {
        (p.drive.by, p.drive.second) = (Drive::default().by, Drive::default().second);
        p.controls.iter_mut().for_each(|c| c.own = Own::default());
    }
    p.assign();
    p.tell_mate();
    use crate::play::floor::{Do, Item, Kind, Owner};
    use crate::play::track::LAYOUTS;
    let nobody = json!({});
    let second = a.get("second").filter(|s| !s.is_null()).unwrap_or(&nobody);
    if !second.is_object() {
        return Err("second: an object, e.g. {\"ahead\": 1}".into());
    }
    let two = match a.get("players") {
        Some(n) => Some(n.as_u64().filter(|n| (1..=2).contains(n)).ok_or("players: 1 or 2")? == 2),
        None => second.as_object().is_some_and(|s| !s.is_empty()).then_some(true),
    };
    let model = text(second, "model");
    if let Some(two) = two {
        if ed.play().car.is_none() && two {
            return Err("There is no car for two players yet: build one, or run_command bc:ExampleCar.".into());
        }
        use crate::play::two::Second;
        match model {
            Some(_) if !two => return Err("second: a model is only for two players".into()),
            Some(m) => ed
                .second_car(match m {
                    "same" => Second::Same,
                    "example" => Second::Example,
                    file => Second::File(file.into()),
                })
                .map_err(|e| format!("second: {e}"))?,
            None => ed.two_players(two),
        }
    }
    // (the parts of another model have their own places in their file)
    let line2 = ed.play().guest().map_or(line.clone(), |o| o.lines.clone());
    ed.take_seat(1);
    let p = ed.play();
    if p.who() == 1 {
        let keyed = second.get("controls").is_some();
        let told = bind(p, &line2, second.get("controls"));
        if keyed {
            p.assign();
            p.tell_mate();
        }
        if flag(second, "turn_round").is_some_and(|f| f != p.flipped) {
            p.flip();
        }
        if let Err(e) = told {
            return seat_back(ed, format!("second: {e}"));
        }
    }
    ed.take_seat(0);
    for (who, a) in [a, second].into_iter().enumerate() {
        ed.take_seat(who);
        let p = ed.play();
        if p.who() != who {
            break;
        }
        match text(a, "again") {
            Some("start") => p.restart(),
            Some("upright") => p.upright(),
            Some(x) => return seat_back(ed, format!("again: start or upright, not {x}")),
            None => {}
        }
        if let Some(s) = num(a, "rewind") {
            p.rewind(s as f64);
        }
    }
    ed.take_seat(0);
    if flag(a, "clear_floor") == Some(true) {
        ed.floor(Do::Clear)?;
        ed.floor(Do::NoTrack)?;
    }
    if flag(a, "playground") == Some(true) {
        ed.floor(Do::Playground)?;
    }
    // (the track first: it takes away what stood there)
    let way = match text(a, "layout") {
        Some(w) => Some(LAYOUTS.iter().position(|l| l.0.eq_ignore_ascii_case(w)).ok_or_else(|| format!("layout is one of {}, not {w}", LAYOUTS.map(|l| l.0.to_lowercase()).join(", ")))?),
        None => None,
    };
    match a.get("track") {
        Some(Value::Bool(false)) => ed.floor(Do::NoTrack)?,
        Some(x) => ed.floor(Do::Track(x.as_u64().ok_or("track: 0, 1 or 2 for its size, or false")? as usize))?,
        None => {}
    }
    if let Some(w) = way {
        ed.floor(Do::Way(w))?;
    }
    match a.get("offroad") {
        Some(Value::Bool(false)) => ed.floor(Do::NoTrack)?,
        Some(x) => ed.floor(Do::Put(Box::new(Item::new(Kind::Land, x.as_u64().ok_or("offroad: 0, 1 or 2 for its size, or false")? as usize))))?,
        None => {}
    }
    for x in a.get("things").and_then(Value::as_array).into_iter().flatten() {
        let mut item = ed.thing_of(x)?;
        let kind = item.kind;
        let at: Option<Vec<f64>> = x.get("at").and_then(Value::as_array).map(|v| v.iter().filter_map(Value::as_f64).collect());
        let turn = num(x, "turn").unwrap_or(0.0) as f64;
        match at.as_deref() {
            Some([ahead, right]) => {
                (item.at, item.turn) = ed.play().spot(ahead * 20.0, right * 20.0, turn);
                ed.floor(Do::Put(Box::new(item)))?;
            }
            Some(_) => return Err("things: at is [ahead, right] in studs".into()),
            None if kind == Kind::Model => ed.floor(Do::Model(text(x, "file").unwrap().into()))?,
            None => ed.floor(Do::Add(kind))?,
        }
    }
    turn_to(ed.play(), &line, a)?;
    ed.take_seat(1);
    if ed.play().who() == 1 {
        if let Err(e) = turn_to(ed.play(), &line2, second) {
            return seat_back(ed, format!("second: {e}"));
        }
    }
    ed.take_seat(0);
    if let Some(w) = text(a, "visit") {
        let p = ed.play();
        let there = |c: &crate::motion::drive::Car| c.world.machines.iter().position(|m| m.kind.word() == w);
        p.car.as_ref().and_then(there).and_then(|k| p.visit(k)).ok_or_else(|| format!("there is no {w} here; the stress test map has the machines (make_playground, example stress-test), the derby arena the rivals (example derby)"))?;
    }
    if let Some(real) = flag(a, "realistic") {
        ed.play().make_real(real);
    }
    ed.play().ground.picked = None;
    ed.keep_controls();
    let mut p = ed.play();
    p.brittle = flag(a, "break_off").unwrap_or(p.brittle);
    if let Some(s) = text(a, "sky") {
        p.sky = crate::play::sky::Sky::read(s).ok_or_else(|| format!("sky is one of {}, not {s}", crate::play::sky::Sky::ALL.map(|s| s.name().to_lowercase()).join(", ")))?;
    }
    if let Some(x) = num(a, "power") {
        p.power = (x as f64).clamp(*crate::play::POWER.start(), *crate::play::POWER.end());
    }
    if let (Some(on), Some(c)) = (flag(a, "engine"), &mut p.car)
        && c.engine().is_some_and(|e| (e.state != crate::motion::engine::State::Off) != on)
    {
        c.turn_key();
    }
    if flag(a, "turn_round").is_some_and(|f| f != p.flipped) {
        p.flip();
    }
    let first = Does::read(p, &line, a)?;
    ed.take_seat(1);
    let other = Does::read(ed.play(), &line2, second);
    ed.take_seat(0);
    let does = [first, other.map_err(|e| format!("second: {e}"))?];
    p = ed.play();
    let seconds = num(a, "seconds").map_or(0.0, |s| (s as f64).clamp(0.0, 30.0));
    // (what the car did before isn't heard now)
    let mut mixer = Mixer::default();
    let mut samples = Vec::new();
    let mut listen = |p: &mut crate::play::Play, long: f64| {
        let (heard, ring) = p.hear_all();
        heard.iter().for_each(|h| mixer.hear(h));
        ring.into_iter().for_each(|r| mixer.ring(r));
        let from = samples.len();
        samples.resize(from + (RATE as f64 * long) as usize * 2, 0.0f32);
        mixer.fill(&mut samples[from..]);
    };
    let sound = text(a, "sound");
    if sound.is_some() {
        p.hear_all();
    }
    for _ in 0..(seconds * 60.0).round() as usize {
        let one = does[0].wish(p);
        ed.take_seat(1);
        let p1 = ed.play();
        let other = if p1.who() == 1 { does[1].wish(p1) } else { Default::default() };
        ed.take_seat(0);
        ed.drive_both(1.0 / 60.0, [&one, &other]);
        p = ed.play();
        if sound.is_some() {
            listen(p, 1.0 / 60.0);
        }
    }
    // (all is let go)
    for who in [1, 0] {
        ed.take_seat(who);
        ed.play().wish(&Now::default());
    }
    p = ed.play();
    let round = |x: f64, by: f64| (x * by).round() / by;
    let named = |b: &[crate::play::keys::Input]| b.iter().map(|i| i.text()).collect::<Vec<_>>();
    let mut out = json!({ "drives": p.drives, "steers": p.steers(), "trouble": p.notes(), "power": p.power, "realistic": p.drive.real });
    if let Some(e) = p.car.as_ref().and_then(|c| c.engine()) {
        use crate::motion::engine::{Gear, State};
        let state = match e.state {
            State::Off => "off",
            State::Cranks(_) => "starting",
            State::Runs => "runs",
        };
        let gear = e.gears.map(|_| match e.named() {
            Gear::Ahead => "forward",
            Gear::Back => "reverse",
            Gear::Neutral => "neutral",
        });
        out["engine"] = json!({ "is": state, "rpm": e.rpm.round(), "throttle": (e.throttle * 100.0).round() / 100.0, "gear": gear, "lacks": p.starves });
    }
    if let Some(f) = sound {
        // (until the last of it has died away)
        listen(p, 0.6);
        std::fs::write(f, wav(&samples)).map_err(|e| format!("{f}: {e}"))?;
        let loudest = samples.iter().fold(0.0f32, |a, x| a.max(x.abs())) as f64;
        out["sound"] = json!({ "saved": f, "seconds": round(samples.len() as f64 / 2.0 / RATE as f64, 100.0), "loudest": round(loudest, 100.0) });
    }
    if let Some(c) = &p.car {
        if c.brakes() > 0 {
            out["brake_discs"] = json!(c.brakes());
        }
        out["keys"] = WAYS.iter().zip(&p.drive.by).map(|(w, b)| (w.to_string(), json!(named(b)))).collect::<serde_json::Map<_, _>>().into();
        let [ahead, right, looks] = p.gone();
        let [front, rear, body] = c.balance();
        out["motors"] = motors(p, &line);
        let rings = c.in_gear();
        if !rings.is_empty() {
            out["driving_rings"] = rings.iter().map(|g| in_gear(g, |k| p.teeth.get(&k).map_or(json!({ "index": line[k] }), |n| json!({ "index": line[k], "teeth": n })))).collect();
        }
        out["speed"] = json!(round(c.speed(), 1000.0));
        out["place"] = json!({ "ahead": round(ahead / 20.0, 10.0), "right": round(right / 20.0, 10.0), "looks": round(looks, 10.0) });
        out["stands"] = json!(c.stands());
        if let (Some(o), Some([ahead, right, looks])) = (p.players().get(1), p.other_gone()) {
            let car = o.car.as_ref().unwrap();
            let mut v = json!({
                "speed": round(car.speed(), 1000.0), "place": { "ahead": round(ahead / 20.0, 10.0), "right": round(right / 20.0, 10.0), "looks": round(looks, 10.0) },
                "stands": car.stands(), "studs_between_the_cars": round(p.apart().unwrap_or(0.0) / 20.0, 10.0),
                "keys": WAYS.iter().zip(o.drive.of(1)).map(|(w, b)| (w.to_string(), json!(named(b)))).collect::<serde_json::Map<_, _>>(),
            });
            if p.brittle {
                v["fell_off"] = o.lost.iter().map(|k| json!(line2[*k])).collect();
            }
            if let Some(m) = &o.other {
                v["model"] = json!(m.name);
                (v["drives"], v["steers"], v["trouble"], v["motors"]) = (json!(o.drives), json!(o.steers()), json!(o.notes()), motors(o, &line2));
                v["grams"] = json!(round(car.weight().0, 1.0));
                v["realistic"] = json!(o.drive.real && !o.plain);
            }
            if p.ground.course.is_some() {
                v["laps"] = o.race.laps.iter().map(|x| round(*x, 100.0)).collect();
                v["now"] = json!(o.race.now().map(|x| round(x, 100.0)));
            }
            out["second"] = v;
        }
        if p.brittle {
            out["fell_off"] = p.lost.iter().map(|k| json!(line[*k])).collect();
        }
        let things = p.ground.items.iter().enumerate().map(|(n, i)| (Owner::Item(n), i.kind.word().to_string(), i.turn));
        let apart = p.ground.apart.iter().enumerate().map(|(n, x)| (Owner::Apart(n), format!("{} parts of the model beside the car", x.parts), x.turn));
        out["floor"] = (things.chain(apart))
            .map(|(o, kind, turn)| {
                let [ahead, right, turn] = p.from_start(p.middle(o), turn);
                json!({ "kind": kind, "at": [round(ahead / 20.0, 10.0), round(right / 20.0, 10.0)], "up": round(p.lifted(o) / 20.0, 10.0), "turn": round(turn, 1.0) % 360.0, "upset": p.upset(o) })
            })
            .collect();
        if let (Some(c), Some(i)) = (&p.ground.course, p.ground.under()) {
            let place = |at: glam::DVec3| p.from_start([at.x, at.z], 0.0)[..2].iter().map(|x| round(x / 20.0, 10.0)).collect::<Vec<_>>();
            let hundredth = |x: f64| round(x, 100.0);
            out["track"] = json!({
                "size": i.size, "layout": if i.kind == Kind::Track { LAYOUTS[i.layout].0.to_lowercase() } else { i.called() }, "metres": round(c.long(), 10.0), "laps": p.race.laps.iter().map(|x| hundredth(*x)).collect::<Vec<_>>(),
                "now": p.race.now().map(hundredth), "checkpoint": p.race.next, "checkpoints": c.checks(), "missed": p.race.missed, "best": i.best(p.power),
            });
            if flag(a, "line") == Some(true) || ["track", "layout", "offroad"].iter().any(|k| a.get(*k).is_some()) {
                out["track"]["line"] = c.way(4).map(place).collect();
            }
        }
        // How well its tyres grip: 1 is as much sideways as it weighs.
        let tyre = |x: crate::motion::drive::Tyre| {
            let [_, grass, road, loose, wet, ice] = x.grips.map(|g| round(g, 100.0));
            json!({ "tread": crate::motion::tread::kind(x.open), "grooves": round(x.open, 100.0), "wide_mm": round(x.wide, 10.0), "each_carries": round(x.load, 1.0), "width": x.width, "road": road, "grass": grass, "loose": loose, "wet": wet, "ice": ice })
        };
        out["tyres"] = json!(c.tyres().into_iter().map(tyre).collect::<Vec<_>>());
        out["grams"] = json!({ "all": round(c.weight().0, 1.0), "front_wheels": round(front, 1.0), "rear_wheels": round(rear, 1.0), "left_wheels": round(c.sides()[0], 1.0), "right_wheels": round(c.sides()[1], 1.0), "dragging": round(body, 1.0), "from_size_only": p.guessed });
        if !c.world.machines.is_empty() {
            let one = |m: &crate::motion::machines::Machine| {
                let [ahead, right, turn] = p.from_start([m.at.x, m.at.z], m.turn.to_euler(glam::EulerRot::YXZ).0.to_degrees());
                let mut out = json!({ "machine": m.kind.word(), "at": [round(ahead / 20.0, 10.0), round(right / 20.0, 10.0)], "turn": round(turn, 1.0) % 360.0, "shows": round(m.state.reads, 10.0), "in": m.kind.unit(), "does": m.does() });
                if m.kind == crate::motion::machines::Kind::Rivals {
                    // (where each is, and how much it still holds)
                    let car = |(k, n): (usize, &usize)| {
                        let t = &c.world.things[*n];
                        let q = t.at.1 * glam::DVec3::NEG_Z;
                        let [ahead, right, turn] = p.from_start([t.at.0.x, t.at.0.z], (-q.x).atan2(-q.z).to_degrees());
                        let mind = &m.state.minds[k];
                        if mind.lost > 2 { json!({ "number": k + 1, "out": true }) } else { json!({ "number": k + 1, "at": [round(ahead / 20.0, 1.0), round(right / 20.0, 1.0)], "turn": round(turn, 1.0) % 360.0, "holds": round(100.0 * (1.0 - mind.hurt), 1.0) }) }
                    };
                    out["cars"] = m.parts.iter().enumerate().map(car).collect();
                }
                out
            };
            out["machines"] = c.world.machines.iter().map(one).collect();
        }
        out["skid_marks"] = json!(round(p.skids.long() / 20.0, 1.0));
    }
    let mut r = Vec::new();
    for (who, a) in [a, second].into_iter().enumerate() {
        ed.take_seat(who);
        let p = ed.play();
        if let Some(e) = a.get("camera").and_then(Value::as_str).filter(|_| p.who() == who) {
            if p.see(e, num(a, "far").map(|f| f * 20.0)).is_none() {
                return seat_back(ed, "camera: behind, beside, above, or minifig when one sits in the car".into());
            }
        }
    }
    ed.take_seat(0);
    let p = ed.play();
    if let Some([ahead, right]) = a.get("look_at").and_then(Value::as_array).map(|v| v.iter().filter_map(Value::as_f64).collect::<Vec<_>>()).as_deref() {
        let (at, turn) = p.spot(ahead * 20.0, right * 20.0, num(a, "look_turn").unwrap_or(0.0) as f64);
        let at = glam::DVec3::new(at[0], -10.0, at[1]);
        p.glance = Some((at - glam::DVec3::Y * p.ground.high(at), turn.to_radians() as f32));
    }
    if flag(a, "picture") == Some(true) && p.car.is_some() {
        let mut png = Vec::new();
        let size = a.get("picture_size").and_then(Value::as_array).map(|v| v.iter().filter_map(Value::as_u64).collect::<Vec<_>>());
        let size = if let Some([w, h]) = size.as_deref() { [w, h].map(|x| (*x).clamp(16, 4096) as u32) } else { [900, 600] };
        let img = if flag(a, "photoreal") == Some(true) {
            let mut set = crate::pathtrace::settings_from(a, size[0], size[1]);
            if text(a, "lighting").is_none() {
                set.lighting = ed.play().light();
            }
            let (img, device) = ed.play_photo(set);
            out["photoreal"] = json!({ "lighting": set.lighting.label(), "samples": set.samples, "device": device });
            img
        } else {
            ed.play_picture(size)?
        };
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        if let Some(p) = text(a, "path") {
            std::fs::write(p, &png).map_err(|e| format!("{p}: {e}"))?;
            out["saved"] = json!(p);
        }
        r.push(json!({ "type": "image", "data": base64(&png), "mimeType": "image/png" }));
    }
    r.push(json!({ "type": "text", "text": out.to_string() }));
    Ok(r)
}

/// The first player is the one that `play` gives again, whatever went wrong.
fn seat_back(ed: &mut Editor, e: String) -> Result<Vec<Value>, String> {
    ed.take_seat(0);
    Err(e)
}

/// Turns the servos of one player to these angles.
fn turn_to(p: &mut crate::play::Play, line: &[usize], a: &Value) -> Result<(), String> {
    for (k, x) in a.get("turn_to").and_then(Value::as_object).into_iter().flatten() {
        let (n, side) = k.split_once(' ').map_or((k.as_str(), None), |(n, s)| (n, Some(s)));
        let at = x.as_f64().ok_or("turn_to: degrees, e.g. {\"12\": 45}")?;
        let c = p.controls.iter_mut().find(|c| n.parse() == Ok(line[c.part]) && side.is_none_or(|s| c.side() == Some(s))).ok_or(format!("no motor {k}"))?;
        if c.job() != crate::motion::drive::Job::Other {
            return Err(format!("motor {k} drives or steers the car: give it own_keys in controls first"));
        }
        c.turn_to(at);
    }
    Ok(())
}

/// What one player does all the time while `play` drives.
struct Does {
    ahead: Option<f64>,
    right: Option<f64>,
    brake: bool,
    clutch: f64,
    pressed: crate::play::keys::Now,
    other: Vec<(usize, f64)>,
}

impl Does {
    fn read(p: &crate::play::Play, line: &[usize], a: &Value) -> Result<Does, String> {
        let mut other = Vec::new();
        for (k, x) in a.get("motors").and_then(Value::as_object).into_iter().flatten() {
            let at = p.controls.iter().position(|c| k.parse() == Ok(line[c.part]) && c.job() == crate::motion::drive::Job::Other).ok_or(format!("no motor {k} with keys of its own"))?;
            other.push((at, x.as_f64().unwrap_or(0.0).clamp(-1.0, 1.0)));
        }
        let mut pressed = crate::play::keys::Now::default();
        for (k, x) in a.get("press").and_then(Value::as_object).into_iter().flatten() {
            pressed.add(crate::play::keys::Input::parse(k).ok_or(format!("there is no {k} to press"))?, x.as_f64().unwrap_or(1.0));
        }
        let to = |k: &str| num(a, k).map(|x| (x as f64).clamp(-1.0, 1.0));
        Ok(Does { ahead: to("ahead"), right: to("right"), brake: flag(a, "brake") == Some(true), clutch: num(a, "clutch").map_or(0.0, |x| (x as f64).clamp(0.0, 1.0)), pressed, other })
    }

    fn wish(&self, p: &mut crate::play::Play) -> crate::play::Wish {
        let mut wish = p.wish(&self.pressed);
        wish.ahead = self.ahead.unwrap_or(wish.ahead);
        wish.right = self.right.unwrap_or(wish.right);
        wish.brake |= self.brake;
        wish.clutch = wish.clutch.max(self.clutch);
        wish.other.retain(|o| !self.other.iter().any(|x| x.0 == o.0));
        wish.other.extend(&self.other);
        wish
    }
}

/// Lays a place for Play as it is described, and tells and shows what came of it.
fn make_playground(ed: &mut Editor, a: &Value) -> Result<Vec<Value>, String> {
    use crate::play::land::{self, Land};
    let mut whole = flag(a, "describe") == Some(true);
    let mut lay = true;
    let mut v = if let Some(p) = a.get("playground").filter(|p| !p.is_null()) {
        // (some send it as a text)
        p.as_str().map_or(Ok(p.clone()), |s| serde_json::from_str(s).map_err(|e| format!("playground: {e}")))?
    } else if let Some(e) = text(a, "example") {
        whole = true;
        let own = land::OWN.iter().find(|o| o.0 == e).ok_or_else(|| format!("example: {}", land::OWN.map(|o| o.0).join(" or ")))?;
        serde_json::from_str(own.3).map_err(|e| e.to_string())?
    } else if let Some(name) = text(a, "open") {
        whole = true;
        let all = land::folder().map(|f| land::kept(&f)).unwrap_or_default();
        let file = all.iter().find(|k| k.0.eq_ignore_ascii_case(name)).map(|k| k.1.clone()).or_else(|| Some(PathBuf::from(name)).filter(|p| p.is_file()));
        land::open(&file.ok_or_else(|| format!("open: there is no {name:?}. Saved are: {}", if all.is_empty() { "none".into() } else { all.iter().map(|k| k.0.as_str()).collect::<Vec<_>>().join(", ") }))?)?
    } else {
        lay = false;
        whole |= a.get("change").is_none();
        ed.playground().ok_or("No playground lies there yet. Describe one with `playground` (playground_guide tells how), or begin with an `example`.")?
    };
    if let Some(c) = a.get("change").and_then(Value::as_object) {
        lay = true;
        if let Some(k) = c.keys().find(|k| !["name", "ground", "replace", "remove", "add", "things"].contains(&k.as_str())) {
            return Err(format!("change has no {k:?}: name, ground, replace, remove, add or things"));
        }
        let mut build: Vec<Option<Value>> = v["build"].as_array().cloned().unwrap_or_default().into_iter().map(Some).collect();
        let n = build.len();
        let there = |k: Option<usize>, said: &str| k.filter(|k| *k < n).ok_or_else(|| format!("change: there is no {said} in build; it has 0 to {}", n.saturating_sub(1)));
        for (k, x) in c.get("replace").and_then(Value::as_object).into_iter().flatten() {
            build[there(k.parse().ok(), k)?] = Some(x.clone());
        }
        for k in c.get("remove").and_then(Value::as_array).into_iter().flatten() {
            build[there(k.as_u64().map(|k| k as usize), &k.to_string())?] = None;
        }
        build.extend(c.get("add").and_then(Value::as_array).into_iter().flatten().cloned().map(Some));
        v["build"] = build.into_iter().flatten().collect();
        for (k, x) in c.get("ground").and_then(Value::as_object).into_iter().flatten() {
            v["ground"][k] = x.clone();
        }
        for k in ["name", "things"] {
            if let Some(x) = c.get(k) {
                v[k] = x.clone();
            }
        }
    }
    if lay {
        ed.lay_playground(&v)?;
        ed.keep_controls();
    }
    let made = std::sync::Arc::new(Land::read(&v)?);
    let made = land::Made::of(&made, None);
    let mut out = made.report();
    out["name"] = v["name"].clone();
    let mut look: Vec<Value> = out["look_at_this"].as_array().cloned().unwrap_or_default();
    for p in made.parts() {
        if ed.lib.part(p).missing {
            look.push(format!("There is no part {p}.").into());
        }
    }
    let p = ed.play();
    if lay && p.car.as_ref().is_some_and(|c| c.in_the_way()) {
        look.push("The car can't stand at its start: something is in its way there.".into());
    }
    out["look_at_this"] = look.into();
    if whole {
        out["description"] = v.clone();
    }
    if flag(a, "save") == Some(true) {
        let folder = land::folder().ok_or("save: there is no folder for it here")?;
        out["saved"] = json!(land::keep(&folder, &v, flag(a, "replace_saved") == Some(true))?.display().to_string());
    }
    let mut r = Vec::new();
    // (its own places are from its middle, which lies in the middle of the floor)
    let mut picture = |ed: &mut Editor, eye: &str, at: [f64; 2], turn: f64, far: f64, size: [u32; 2]| -> Result<(), String> {
        let p = ed.play();
        let before = p.seen_from();
        p.see(eye, Some(far as f32 * 20.0)).ok_or("no such camera")?;
        let at = glam::DVec3::new(-at[1] * 20.0, -10.0, -at[0] * 20.0);
        p.glance = Some((at - glam::DVec3::Y * p.ground.high(at), turn.to_radians() as f32));
        let mut png = Vec::new();
        let made = ed.play_picture(size);
        ed.play().look_again(before);
        made?.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        r.push(json!({ "type": "image", "data": base64(&png), "mimeType": "image/png" }));
        Ok(())
    };
    if flag(a, "picture") != Some(false) {
        let (deep, wide) = (made.grid.deep as f64, made.grid.wide as f64);
        let shape = (wide / deep).clamp(0.6, 1.7);
        let size = [(900.0 * shape.sqrt()) as u32, (900.0 / shape.sqrt()) as u32];
        picture(ed, "above", [0.0; 2], 0.0, (deep / 0.7).max(wide / 0.7 / shape), size)?;
    }
    for w in a.get("views").and_then(Value::as_array).into_iter().flatten().take(6) {
        let n: Vec<f64> = w.as_array().into_iter().flatten().filter_map(Value::as_f64).collect();
        let [ahead, right, turn, far] = n[..] else { return Err("views: each is [ahead, right, which way it looks, how far away]".into()) };
        picture(ed, "behind", [ahead, right], turn, far.clamp(10.0, 2000.0), [900, 600])?;
    }
    r.push(json!({ "type": "text", "text": out.to_string() }));
    Ok(r)
}

fn render_view(ed: &mut Editor, a: &Value) -> Result<Vec<Value>, String> {
    let w = a.get("width").and_then(Value::as_u64).unwrap_or(800).clamp(16, 4096) as u32;
    let h = a.get("height").and_then(Value::as_u64).unwrap_or(600).clamp(16, 4096) as u32;
    let saved = (ed.cam, ed.step, ed.all_steps, ed.view_rect);
    let view = text(a, "view").unwrap_or("iso");
    let preset = match view {
        "front" => Some(ViewPreset::Front),
        "back" => Some(ViewPreset::Back),
        "left" => Some(ViewPreset::Left),
        "right" => Some(ViewPreset::Right),
        "top" => Some(ViewPreset::Top),
        "bottom" => Some(ViewPreset::Bottom),
        "current" => None,
        _ => Some(ViewPreset::Iso),
    };
    if let Some(v) = preset {
        ed.set_view(v);
    }
    if let Some(y) = num(a, "yaw") {
        ed.cam.yaw = y.to_radians();
    }
    if let Some(p) = num(a, "pitch") {
        ed.cam.pitch = p.to_radians().clamp(-1.55, 1.55);
    }
    match a.get("step").and_then(Value::as_u64) {
        Some(s) => {
            ed.all_steps = false;
            ed.step = (s.max(1) as usize - 1).min(ed.step_count().saturating_sub(1));
        }
        None => ed.all_steps = true,
    }
    ed.view_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32, h as f32));
    if flag(a, "fit").unwrap_or(true) {
        ed.fit_view();
    }
    let drawn = ed.instances.iter().filter(|i| ed.visible(i)).count();
    let mut renderer_device = String::new();
    let (img, how) = if flag(a, "photoreal") == Some(true) {
        let mut set = crate::pathtrace::settings_from(a, w, h);
        use crate::pathtrace::env::{self, Surround};
        let colour = |or: [u8; 3]| {
            text(a, "surroundings_color").map(|h| h.trim_start_matches('#')).filter(|h| h.len() == 6).and_then(|h| {
                let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
                Some([c(0)?, c(2)?, c(4)?])
            }).unwrap_or(or)
        };
        let surround = match text(a, "surroundings") {
            Some("showroom") => Surround::Showroom,
            Some("studs") => Surround::Studs(colour(env::STUD_GREEN)),
            Some("technic") => Surround::Technic(colour(env::TECHNIC_GREY)),
            Some("forest") => Surround::Forest(false),
            Some("forest_night") => Surround::Forest(true),
            Some(p) if p.to_lowercase().ends_with(".obj") => Surround::Custom(p.into(), num(a, "surroundings_size").unwrap_or(1.0)),
            _ => Surround::None,
        };
        if let Some(f) = num(a, "focus") {
            set.focus = Some(f);
        }
        let (img, device) = ed.photoreal_in(set, &surround);
        renderer_device = device;
        (img, "photoreal")
    } else if flag(a, "cartoon") == Some(true) {
        (ed.cartoon(w, h, &crate::cartoon::CartoonSettings::from_json(a)), "cartoon")
    } else {
        ed.picture(w, h, [237, 240, 245, 255])
    };
    (ed.cam, ed.step, ed.all_steps, ed.view_rect) = saved;
    ed.mesh_dirty = true;
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    let mut note = json!({ "width": img.width(), "height": img.height(), "renderer": how, "parts_drawn": drawn });
    if !renderer_device.is_empty() {
        note["device"] = json!(renderer_device);
    }
    if let Some(p) = text(a, "path") {
        std::fs::write(p, &png).map_err(|e| e.to_string())?;
        note["saved"] = json!(p);
    }
    Ok(vec![json!({ "type": "image", "data": base64(&png), "mimeType": "image/png" }), json!({ "type": "text", "text": note.to_string() })])
}

pub fn base64(b: &[u8]) -> String {
    crate::b64::encode(b)
}

// ------------------------------------------------------------ JSON-RPC

pub(crate) fn tool_call(ed: &mut Editor, params: &Value) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(ed, name, &args)));
    let (content, err) = match r {
        Ok(Ok(c)) => (c, false),
        Ok(Err(e)) => (vec![json!({ "type": "text", "text": e })], true),
        Err(p) => {
            let m = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            (vec![json!({ "type": "text", "text": format!("BrickCraft hit an internal error in {name}: {m}") })], true)
        }
    };
    json!({ "content": content, "isError": err })
}

/// One JSON-RPC message in, its reply out (none for notifications).
/// How to make clear building instructions with these tools, for connected AI agents: the
/// `make_instructions` prompt and the `instructions_guide` tool (for clients without prompts).
const INSTRUCTIONS_GUIDE: &str = include_str!("../assets/instructions-guide.md");
const GUIDE_TITLE: &str = "How to make clear building instructions with BrickCraft: steps, views, pages, checks";
/// How to make a place for Play: the `make_playground` prompt and the `playground_guide` tool.
const PLAYGROUND_GUIDE: &str = include_str!("../assets/playground-guide.md");
const PLAYGROUND_TITLE: &str = "How to make playgrounds, off-road courses and showrooms for BrickCraft's Play";

pub fn handle(ed: &mut Editor, msg: &Value) -> Option<Value> {
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let result: Result<Value, (i64, String)> = match method {
        "initialize" => Ok(json!({
            "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL),
            "capabilities": { "tools": {}, "prompts": {} },
            "serverInfo": { "name": "brickcraft", "version": env!("CARGO_PKG_VERSION") },
            "instructions": format!("BrickCraft builds brick models and designs custom parts. {UNITS} Use search_palette to find parts, place_part to add them, list_parts and model_info to look, render_view to see the model, save_model to keep it. creator_* tools design a new part; creator_export makes it placeable. Before making building instructions, read instructions_guide (or the make_instructions prompt)."),
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_list() })),
        "tools/call" => Ok(tool_call(ed, &params)),
        "prompts/list" => Ok(json!({ "prompts": [{ "name": "make_instructions", "description": GUIDE_TITLE }, { "name": "make_playground", "description": PLAYGROUND_TITLE }] })),
        "prompts/get" => match params.get("name").and_then(Value::as_str) {
            Some("make_instructions") => Ok(json!({ "description": GUIDE_TITLE, "messages": [{ "role": "user", "content": { "type": "text", "text": INSTRUCTIONS_GUIDE } }] })),
            Some("make_playground") => Ok(json!({ "description": PLAYGROUND_TITLE, "messages": [{ "role": "user", "content": { "type": "text", "text": PLAYGROUND_GUIDE } }] })),
            other => Err((-32602, format!("no prompt named {}", other.unwrap_or("(none)")))),
        },
        m if msg.get("id").is_none() || m.starts_with("notifications/") => return None,
        m => Err((-32601, format!("method not found: {m}"))),
    };
    let id = msg.get("id")?.clone();
    Some(match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err((code, m)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": m } }),
    })
}

fn parse_error(e: serde_json::Error) -> Value {
    json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("parse error: {e}") } })
}

fn write_line(out: &mut impl Write, v: &Value) -> bool {
    writeln!(out, "{v}").and_then(|_| out.flush()).is_ok()
}

/// `--mcp`: serve on stdin / stdout until stdin closes.
pub fn serve(mut ed: Editor) {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&mut ed, &msg),
            Err(e) => Some(parse_error(e)),
        };
        if let Some(r) = reply {
            if !write_line(&mut out, &r) {
                break;
            }
        }
    }
}

/// A message from the stdin thread and where its reply goes.
pub type Request = (Value, mpsc::Sender<Option<Value>>);

/// `--mcp --window`: a thread reads stdin and hands each message to the window's frame loop,
/// which answers it with `handle` on the window's own Editor.
pub fn listen(ctx: egui::Context) -> mpsc::Receiver<Request> {
    let (tx, rx) = mpsc::channel::<Request>();
    std::thread::spawn(move || {
        let mut out = std::io::stdout().lock();
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            let reply = match serde_json::from_str::<Value>(&line) {
                Ok(msg) => {
                    let (rtx, rrx) = mpsc::channel();
                    if tx.send((msg, rtx)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                    rrx.recv().ok().flatten()
                }
                Err(e) => Some(parse_error(e)),
            };
            if let Some(r) = reply {
                if !write_line(&mut out, &r) {
                    break;
                }
            }
        }
    });
    rx
}

// ------------------------------------------------------------ in-window HTTP server
//
// `--mcp` needs its client to launch BrickCraft (the client owns stdin/stdout). The GUI's
// Help > Connect AI Assistants starts this instead: a Streamable-HTTP MCP endpoint on
// 127.0.0.1 that the running window answers, so a client can attach and detach without a
// restart. Every request still goes through `handle`, on the window's own Editor.

/// The server started from the window. One JSON-RPC message per `POST /mcp`; replies are
/// JSON (no server-sent events), which the MCP Streamable-HTTP clients accept.
pub struct HttpServer {
    pub port: u16,
    pub url: String,
    rx: mpsc::Receiver<Request>,
    stop: Arc<AtomicBool>,
    wake: SocketAddr,
}

impl HttpServer {
    /// Messages waiting for the frame loop (it answers them with `handle`).
    pub fn try_requests(&self) -> Vec<Request> {
        self.rx.try_iter().collect()
    }

    /// Stops accepting. Requests already handed to the window finish normally.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        // The accept loop is inside `incoming`; one connection wakes it to see the flag.
        let _ = TcpStream::connect(self.wake);
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Starts the in-window MCP server on 127.0.0.1:`port` (0 picks a free port).
pub fn http_listen(port: u16, ctx: egui::Context) -> Result<HttpServer, String> {
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("port {port}: {e}"))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel::<Request>();
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let session = format!("brickcraft-{}", std::process::id());
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            if stop2.load(Ordering::SeqCst) {
                break;
            }
            let Ok(stream) = conn else { continue };
            let (tx, ctx, session) = (tx.clone(), ctx.clone(), session.clone());
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
                serve_http(stream, tx, &ctx, &session);
            });
        }
    });
    Ok(HttpServer { port: addr.port(), url: format!("http://127.0.0.1:{}/mcp", addr.port()), rx, stop, wake: addr })
}

struct HttpRequest {
    method: String,
    path: String,
    body: Vec<u8>,
    /// `Origin` and `Host` headers, kept so a web page (or a rebound DNS name) cannot drive the window.
    origin: Option<String>,
    host: Option<String>,
}

/// Whether `host` (a bare host name or `host:port`) is this computer's loopback.
fn is_loopback_host(host: &str) -> bool {
    let h = host.trim();
    let name = if let Some(rest) = h.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        h.rsplit_once(':').map_or(h, |(n, _)| n)
    };
    matches!(name.to_ascii_lowercase().as_str(), "127.0.0.1" | "localhost" | "::1")
}

/// Whether an `Origin` header names a page served from this computer (`null` and other sites are refused).
fn is_loopback_origin(origin: &str) -> bool {
    let o = origin.trim();
    let rest = o.strip_prefix("http://").or_else(|| o.strip_prefix("https://"));
    rest.is_some_and(|r| is_loopback_host(r.split('/').next().unwrap_or("")))
}

/// A request is accepted when its Host is loopback and any Origin it carries is loopback too.
/// Programs that are not browsers (opencode, Claude Code, mcp-remote) send no Origin.
fn request_allowed(req: &HttpRequest) -> bool {
    req.host.as_deref().is_some_and(is_loopback_host) && req.origin.as_deref().map_or(true, is_loopback_origin)
}

fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// One HTTP/1.1 request (headers and Content-Length body). The server closes after the reply.
fn read_http(s: &mut TcpStream) -> Option<HttpRequest> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = find_bytes(&buf, b"\r\n\r\n") {
            break i;
        }
        if buf.len() > 64 * 1024 {
            return None;
        }
        let n = s.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]);
    let mut lines = head.split("\r\n");
    let mut request = lines.next()?.split_whitespace();
    let method = request.next()?.to_string();
    let path = request.next()?.to_string();
    let mut length = 0usize;
    let (mut origin, mut host) = (None, None);
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim();
            if k.eq_ignore_ascii_case("content-length") {
                length = v.trim().parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("origin") {
                origin = Some(v.trim().to_string());
            } else if k.eq_ignore_ascii_case("host") {
                host = Some(v.trim().to_string());
            }
        }
    }
    if length > 16 * 1024 * 1024 {
        return None;
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < length {
        let n = s.read(&mut tmp).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(length);
    Some(HttpRequest { method, path, body, origin, host })
}

fn http_reply(s: &mut TcpStream, status: &str, ctype: &str, body: &[u8], session: &str) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nMcp-Session-Id: {session}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body);
    let _ = s.flush();
    let _ = s.shutdown(std::net::Shutdown::Both);
}

fn serve_http(mut s: TcpStream, tx: mpsc::Sender<Request>, ctx: &egui::Context, session: &str) {
    let Some(req) = read_http(&mut s) else { return };
    // No CORS headers are sent, and a request from another site or a rebound name is refused,
    // so a web page the owner visits cannot call the window's tools.
    if !request_allowed(&req) {
        http_reply(&mut s, "403 Forbidden", "text/plain", b"BrickCraft MCP only answers this computer", session);
        return;
    }
    let path = req.path.split('?').next().unwrap_or("");
    match (req.method.as_str(), path) {
        ("OPTIONS", _) => http_reply(&mut s, "405 Method Not Allowed", "text/plain", b"", session),
        ("GET", "/health") => http_reply(&mut s, "200 OK", "text/plain", b"ok", session),
        ("GET" | "DELETE", "/mcp") => http_reply(&mut s, "405 Method Not Allowed", "text/plain", b"POST JSON-RPC to /mcp", session),
        ("POST", "/mcp") => {
            let Ok(msg) = serde_json::from_slice::<Value>(&req.body) else {
                let e = json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "parse error" } });
                http_reply(&mut s, "400 Bad Request", "application/json", e.to_string().as_bytes(), session);
                return;
            };
            let batch = msg.is_array();
            let msgs = match msg {
                Value::Array(v) => v,
                one => vec![one],
            };
            let mut out = Vec::new();
            for m in msgs {
                let (rtx, rrx) = mpsc::channel();
                if tx.send((m, rtx)).is_err() {
                    http_reply(&mut s, "503 Service Unavailable", "text/plain", b"BrickCraft is closing", session);
                    return;
                }
                ctx.request_repaint();
                match rrx.recv_timeout(Duration::from_secs(120)) {
                    Ok(Some(v)) => out.push(v),
                    Ok(None) => {}
                    Err(_) => {
                        http_reply(&mut s, "504 Gateway Timeout", "text/plain", b"the window did not answer", session);
                        return;
                    }
                }
            }
            // Notifications only: 202 with no body, as Streamable HTTP asks.
            if out.is_empty() {
                http_reply(&mut s, "202 Accepted", "text/plain", b"", session);
            } else if batch {
                let body = Value::Array(out).to_string();
                http_reply(&mut s, "200 OK", "application/json", body.as_bytes(), session);
            } else {
                let body = out[0].to_string();
                http_reply(&mut s, "200 OK", "application/json", body.as_bytes(), session);
            }
        }
        _ => http_reply(&mut s, "404 Not Found", "text/plain", b"BrickCraft MCP is at /mcp", session),
    }
}

// ------------------------------------------------------------ client setup text

/// One ready-to-paste setup shown in Help > Connect AI Assistants.
pub struct ClientSetup {
    pub client: &'static str,
    pub transport: &'static str,
    pub hint: &'static str,
    pub text: String,
}

/// The setup text for the clients BrickCraft knows: opencode, Claude Code and Claude Desktop,
/// each over stdio (`--mcp --window`) and, when `http_url` is given, over the in-window server.
pub fn client_setups(exe: &Path, http_url: Option<&str>) -> Vec<ClientSetup> {
    let exe = exe.to_string_lossy().to_string();
    let local = json!({
        "$schema": "https://opencode.ai/config.json",
        "mcp": { "brickcraft": { "type": "local", "command": [exe, "--mcp", "--window"], "enabled": true } }
    });
    let mut out = vec![ClientSetup {
        client: "opencode",
        transport: "stdio",
        hint: "Put this in opencode.json (the project's, or ~/.config/opencode/opencode.json). Each session opens its own BrickCraft window.",
        text: serde_json::to_string_pretty(&local).unwrap_or_default(),
    }];
    if let Some(url) = http_url {
        let remote = json!({
            "$schema": "https://opencode.ai/config.json",
            "mcp": { "brickcraft": { "type": "remote", "url": url, "enabled": true } }
        });
        out.push(ClientSetup {
            client: "opencode",
            transport: "HTTP",
            hint: "Put this in opencode.json while the in-app server runs: it drives the window you have open.",
            text: serde_json::to_string_pretty(&remote).unwrap_or_default(),
        });
    }
    out.push(ClientSetup {
        client: "Claude Code",
        transport: "stdio",
        hint: "Run in a terminal, then use /mcp in Claude Code. Every session opens its own BrickCraft window.",
        text: format!("claude mcp add brickcraft -- \"{exe}\" --mcp --window"),
    });
    if let Some(url) = http_url {
        out.push(ClientSetup {
            client: "Claude Code",
            transport: "HTTP",
            hint: "Run in a terminal, then use /mcp in Claude Code: it drives this window.",
            text: format!("claude mcp add --transport http brickcraft {url}"),
        });
    }
    let desktop = json!({
        "mcpServers": { "brickcraft": { "command": exe, "args": ["--mcp", "--window"] } }
    });
    out.push(ClientSetup {
        client: "Claude Desktop",
        transport: "stdio",
        hint: "Merge into %APPDATA%\\Claude\\claude_desktop_config.json, then restart Claude Desktop.",
        text: serde_json::to_string_pretty(&desktop).unwrap_or_default(),
    });
    if let Some(url) = http_url {
        let bridge = json!({
            "mcpServers": { "brickcraft": { "command": "npx", "args": ["-y", "mcp-remote", url] } }
        });
        out.push(ClientSetup {
            client: "Claude Desktop",
            transport: "HTTP",
            hint: "Needs Node.js: mcp-remote bridges the in-app server into Claude Desktop.",
            text: serde_json::to_string_pretty(&bridge).unwrap_or_default(),
        });
    }
    out
}

/// `--headless script.json`: runs `[{"tool": ..., "args": {...}}, ...]` in order and prints each
/// result; the exit code is 1 at the first failing step.
pub fn run_script(path: &Path) -> i32 {
    let steps: Value = match std::fs::read(path).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string())) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            return 2;
        }
    };
    let Some(steps) = steps.as_array() else {
        eprintln!("{}: expected a list of {{\"tool\": ..., \"args\": {{...}}}}", path.display());
        return 2;
    };
    let mut ed = Editor::headless();
    for (k, s) in steps.iter().enumerate() {
        let name = s.get("tool").and_then(Value::as_str).unwrap_or("");
        let args = s.get("args").cloned().unwrap_or(json!({}));
        let r = tool_call(&mut ed, &json!({ "name": name, "arguments": args }));
        for c in r["content"].as_array().into_iter().flatten() {
            match c["type"].as_str() {
                Some("image") => println!("[{}] {name}: picture ({} bytes of base64 PNG)", k + 1, c["data"].as_str().map(str::len).unwrap_or(0)),
                _ => println!("[{}] {name}: {}", k + 1, c["text"].as_str().unwrap_or("")),
            }
        }
        if r["isError"] == json!(true) {
            eprintln!("step {} ({name}) failed", k + 1);
            return 1;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard_alphabet() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(base64(b""), "");
    }

    #[test]
    fn tool_names_and_schemas_follow_the_protocol() {
        let re_ok = |n: &str| !n.is_empty() && n.len() <= 64 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        for t in tool_list() {
            assert!(re_ok(t["name"].as_str().unwrap()), "{}", t["name"]);
            assert_eq!(t["inputSchema"]["type"], "object");
        }
    }

    /// What tells an AI assistant how to make playgrounds names only tools and commands that there are, and its
    /// example can be laid.
    #[test]
    fn the_guide_to_playgrounds_is_true() {
        let names: Vec<String> = tool_list().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
        let skill = include_str!("../skills/brickcraft-playgrounds/SKILL.md");
        for (text, tools) in [(PLAYGROUND_GUIDE, vec!["make_playground", "play", "open_model", "run_command", "list_colors"]), (skill, vec!["make_playground", "playground_guide", "play", "open_model", "run_command"])] {
            for t in tools {
                assert!(text.contains(&format!("`{t}`")) && names.iter().any(|n| n == t), "{t}");
            }
        }
        assert!(crate::commands::COMMANDS.iter().any(|c| c.handler == "bc:ExampleCar"));
        for text in [PLAYGROUND_GUIDE, skill] {
            assert!(text.contains("bc:ExampleCar"));
        }
        let json = PLAYGROUND_GUIDE.split("```json").nth(1).unwrap().split("```").next().unwrap();
        let v: Value = serde_json::from_str(json).unwrap();
        let land = crate::play::land::Land::read(&v).unwrap();
        let report = crate::play::land::Made::of(&std::sync::Arc::new(land), None).report();
        assert_eq!(report["look_at_this"], json!([]), "{report}");
        // Every paint and piece the guide speaks of can be used.
        for paint in "grass dry earth dirt sand gravel rock mud water snow ice lava asphalt concrete wood marble black".split(' ') {
            assert!(PLAYGROUND_GUIDE.contains(&format!("`{paint}`")), "{paint}");
            crate::play::land::Land::read(&json!({ "name": "x", "ground": { "size": [20, 20], "paint": paint }, "build": [] })).unwrap();
        }
    }

    #[test]
    fn an_assistant_makes_and_changes_a_playground() {
        let mut ed = crate::play::tests::opened();
        let mut ask = |a: Value| -> Result<Value, String> { call(&mut ed, "make_playground", &a).map(|r| serde_json::from_str(r.last().unwrap()["text"].as_str().unwrap()).unwrap()) };
        assert!(ask(json!({ "picture": false })).unwrap_err().contains("No playground lies there yet"));
        let pad = json!({ "name": "Pad", "ground": { "size": [120, 80], "high": 3, "paint": "grass" }, "build": [
            { "what": "hill", "at": [40, 0], "size": [30, 30], "high": 12 }, { "what": "tree", "at": [0, 30] }] });
        let r = ask(json!({ "playground": pad, "picture": false })).unwrap();
        assert_eq!((&r["name"], &r["built"]["tree"], &r["look_at_this"]), (&json!("Pad"), &json!(1), &json!([])), "{r}");
        assert!(r.get("description").is_none());
        // The same as a text; then a change of only a part of it.
        ask(json!({ "playground": pad.to_string(), "picture": false })).unwrap();
        let r = ask(json!({ "change": { "name": "Pad 2", "ground": { "paint": "sand" }, "remove": [1], "replace": { "0": { "what": "stone", "at": [40, 0] } }, "add": [{ "what": "lamp", "at": [0, -30] }] }, "describe": true, "picture": false })).unwrap();
        assert_eq!((&r["name"], &r["built"], &r["description"]["ground"]["paint"]), (&json!("Pad 2"), &json!({ "stone": 1, "lamp": 1 }), &json!("sand")), "{r}");
        // What is wrong is told, and what lies there stays.
        for (bad, says) in [
            (json!({ "change": { "remove": [9] } }), "0 to 1"),
            (json!({ "change": { "trees": [] } }), "change has no"),
            (json!({ "example": "moon" }), "off-road or showroom"),
            (json!({ "open": "nowhere" }), "there is no"),
            (json!({ "playground": { "name": "x", "ground": {}, "build": [{ "what": "castle" }] } }), "castle"),
        ] {
            let e = ask(bad).unwrap_err();
            assert!(e.contains(says), "{e}");
        }
        assert_eq!(ask(json!({ "picture": false })).unwrap()["description"]["name"], "Pad 2");
    }

    /// Every finished or partly finished command of the original is reachable over MCP:
    /// through run_command (and it really runs without a window), or a named tool, or it is a
    /// window-only dialog listed with its reason.
    #[test]
    fn every_done_command_maps_to_mcp() {
        use crate::commands::{Status, COMMANDS, WINDOW_ONLY};
        let names: Vec<String> = tool_list().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
        for w in WINDOW_ONLY {
            assert!(w.1 == "window" || names.iter().any(|n| n == w.1), "{} maps to unknown tool {}", w.0, w.1);
        }
        let runnable = command_handlers();
        // They really run, the one that switches and saves the seams too. The person's own settings
        // and the tests that measure pictures beside this one must not notice.
        assert_eq!(crate::settings_path(), crate::data_dir().map(|d| d.join("settings.json")));
        for c in COMMANDS.iter().filter(|c| matches!(c.status, Status::Done | Status::Partial) && c.handler != "-") {
            let listed = WINDOW_ONLY.iter().any(|w| w.0 == c.handler);
            assert!(listed || runnable.contains(&c.handler), "{} ({}) is not reachable over MCP", c.label, c.handler);
            if !listed {
                let mut ed = Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
                ed.load_demo();
                assert!(ed.exec(c.handler), "{} ({}) is offered to run_command but needs the window", c.label, c.handler);
            }
        }
        assert!(crate::render::seams_on());
    }

    /// "following" gives every later step slot the camera (needs a Studio file with several pages; skipped without one).
    #[test]
    fn step_view_following_reaches_every_later_step() {
        let Some(path) = std::env::var_os("BRICKCRAFT_TEST_IO") else { return };
        let mut ed = Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        call(&mut ed, "open_model", &json!({ "path": path.to_string_lossy() })).unwrap();
        call(&mut ed, "page_step_view", &json!({ "page": 1, "yaw": 77.0, "following": true })).unwrap();
        let views: Vec<_> = ed.pages().iter().flat_map(|p| p.slots.iter()).filter(|s| matches!(s.kind, crate::ins::SlotKind::Step(Some(_)))).map(|s| s.view.map(|v| v.yaw)).collect();
        assert!(views.len() > 1 && views.iter().all(|v| *v == Some(77.0)), "{views:?}");
    }

    /// How far a servo can turn, and what stops it, with the parts' own numbers.
    /// Two models of one part each are as long as each other, but not the same.
    #[test]
    fn movement_is_that_of_the_model_that_is_open() {
        let mut ed = Editor::headless();
        for (n, l) in [("4255", "~Cylinder\n3 16 0 -10 0 10 0 0 0 58 0"), ("4254", "~Rod\n3 16 0 10 0 10 0 0 0 -80 0"), ("73129", "Shock\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 4255.dat\n1 16 0 110 0 1 0 0 0 1 0 0 0 1 4254.dat"), ("3005", "Brick\n3 16 0 0 0 10 0 0 0 24 0")] {
            ed.lib.put_virtual(&format!("{n}.dat"), format!("0 {l}\n").into_bytes());
        }
        let mut springs = |part: &str| {
            for (name, a) in [("new_model", json!({})), ("place_part", json!({ "part": part }))] {
                handle(&mut ed, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": a } })).unwrap();
            }
            let r = handle(&mut ed, &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "movement", "arguments": {} } })).unwrap();
            let r: serde_json::Value = serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
            r["springs"].clone()
        };
        assert_eq!(springs("73129.dat")[0]["travel_mm"], 8.0);
        assert!(springs("3005.dat").is_null());
        assert_eq!(springs("73129.dat")[0]["travel_mm"], 8.0);
    }

    #[test]
    fn two_players_drive_at_once() {
        let (lib, parts, weights) = crate::motion::drive::tests::robot();
        let mut ed = Editor::new(lib, None, crate::creator::Creator::new(None, None));
        ed.clutch_weights = Some(std::sync::Arc::new(weights));
        parts.iter().for_each(|i| drop(ed.add_part(&i.name, i.m, 4)));
        let mut ask = |a: Value| {
            let r = handle(&mut ed, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "play", "arguments": a } })).unwrap();
            let text = r["result"]["content"][0]["text"].as_str().unwrap().to_string();
            serde_json::from_str::<Value>(&text).unwrap_or(json!(text))
        };
        assert!(ask(json!({}))["second"].is_null());
        let v = ask(json!({ "players": 2 }));
        let s = &v["second"];
        let beside = s["place"]["right"].as_f64().unwrap();
        assert!(s["place"]["ahead"].as_f64().unwrap().abs() < 0.5 && beside.abs() > 2.0 && s["studs_between_the_cars"].as_f64().unwrap() > 2.0, "{v}");
        // Each does what they are told.
        let v = ask(json!({ "seconds": 1.5, "ahead": 1, "second": { "ahead": -1 } }));
        let far = |v: &Value| v["place"]["ahead"].as_f64().unwrap();
        assert!(far(&v) > 15.0 && far(&v["second"]) < -5.0 && v["second"]["stands"] == true, "{v}");
        let v = ask(json!({ "seconds": 1, "again": "start", "press": { "key:W": 1 }, "second": { "press": { "key:ArrowUp": 1 } } }));
        assert!(far(&v) > 5.0 && far(&v["second"]) > 5.0, "{v}");
        let (one, other) = (far(&v), far(&v["second"]));
        let v = ask(json!({ "second": { "rewind": 0.6 } }));
        assert!((far(&v) - one).abs() < 0.5 && far(&v["second"]) < other - 2.0, "{v}");
        // Keys of the second player, and nonsense.
        let v = ask(json!({ "controls": { "car2": { "ahead": ["key:Home"] } } }));
        assert!(v["second"]["keys"]["ahead"] == json!(["key:Home"]) && v["keys"]["ahead"][0] == "key:W", "{v}");
        assert!(ask(json!({ "second": { "again": "never" } })).as_str().is_some_and(|s| s.contains("upright")));
        assert!(ask(json!({ "players": 3 })).as_str().is_some_and(|s| s.contains("1 or 2")));
        let v = ask(json!({ "players": 1, "track": 0 }));
        assert!(v["second"].is_null() && v["track"].is_object(), "{v}");
        let v = ask(json!({ "players": 2, "seconds": 4, "ahead": 1, "second": { "ahead": 1 } }));
        assert!(v["second"]["now"].is_number() && v["track"]["now"].is_number(), "{v}");
    }

    /// The second player in another model, with the keys and the indices of its own parts.
    #[test]
    fn two_players_drive_different_cars() {
        let (lib, parts, weights) = crate::motion::drive::tests::robot();
        let mut ed = Editor::new(lib, None, crate::creator::Creator::new(None, None));
        ed.clutch_weights = Some(std::sync::Arc::new(weights));
        parts.iter().for_each(|i| drop(ed.add_part(&i.name, i.m, 4)));
        let file = crate::play::two::tests::file("mcp", &crate::motion::drive::tests::model(40).1);
        let before = ed.doc.serialize();
        let mut ask = |a: Value| {
            let r = handle(&mut ed, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "play", "arguments": a } })).unwrap();
            let text = r["result"]["content"][0]["text"].as_str().unwrap().to_string();
            serde_json::from_str::<Value>(&text).unwrap_or(json!(text))
        };
        let v = ask(json!({ "second": { "model": file } }));
        let s = &v["second"];
        assert!(s["model"] == "mcp" && s["drives"] == true && s["steers"] == false && v["steers"] == true && s["trouble"] == json!([]), "{v}");
        assert!(v["motors"].as_array().unwrap().len() == 2 && s["motors"].as_array().unwrap().len() == 1, "{v}");
        // (the motor is the second part of that file, below its title)
        assert_eq!((&s["motors"][0]["index"], &s["motors"][0]["does"]), (&json!(2), &json!("drives")), "{v}");
        let v = ask(json!({ "seconds": 1.5, "ahead": -1, "second": { "ahead": 1 } }));
        assert!(v["place"]["ahead"].as_f64().unwrap() < -5.0 && v["second"]["place"]["ahead"].as_f64().unwrap() > 5.0, "{v}");
        let v = ask(json!({ "second": { "controls": { "2": { "own_keys": true, "one_way": ["key:Home"], "speed": 0.5 }, "car": { "brake": ["key:End"] } } } }));
        let m = &v["second"]["motors"][0];
        assert!(m["does"] == "turns something else" && m["keys"]["one_way"] == json!(["key:Home"]) && m["speed"] == 0.5 && v["second"]["keys"]["brake"] == json!(["key:End"]), "{v}");
        assert!(v["motors"][0]["speed"] == 1.0 && v["motors"][0]["does"] == "drives", "{v}");
        // That is nowhere in the open model.
        assert!(ask(json!({ "second": { "controls": { "77": {} } } })).as_str().is_some_and(|s| s.contains("no motor 77")));
        assert!(ask(json!({ "second": { "model": "nowhere.io" } })).is_string() && ask(json!({}))["second"]["model"] == "mcp");
        let v = ask(json!({ "second": { "model": "same" } }));
        assert!(v["second"]["model"].is_null() && v["second"]["stands"] == true, "{v}");
        assert!(ask(json!({ "players": 1, "second": { "model": "same" } })).is_string());
        assert_eq!(ed.doc.serialize(), before);
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn play_drives_the_model_and_tells_where_it_is() {
        let (lib, parts, weights) = crate::motion::drive::tests::robot();
        let mut ed = Editor::new(lib, None, crate::creator::Creator::new(None, None));
        ed.clutch_weights = Some(std::sync::Arc::new(weights));
        parts.iter().for_each(|i| drop(ed.add_part(&i.name, i.m, 4)));
        let mut ask = |a: Value| {
            let r = handle(&mut ed, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "play", "arguments": a } })).unwrap();
            serde_json::from_str::<Value>(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
        };
        let v = ask(json!({}));
        assert!(v["drives"] == true && v["steers"] == true && v["stands"] == true && v["place"]["ahead"] == 0.0, "{v}");
        assert_eq!((v["motors"].as_array().unwrap().len(), &v["motors"][0]["does"]), (2, &json!("drives")), "{v}");
        let v = ask(json!({ "seconds": 1.5, "ahead": 1 }));
        assert!(v["speed"].as_f64().unwrap() > 0.1 && v["place"]["ahead"].as_f64().unwrap() > 15.0, "{v}");
        let (far, v) = (v["place"]["ahead"].as_f64().unwrap(), ask(json!({ "rewind": 0.7 })));
        assert!((1.0..far - 3.0).contains(&v["place"]["ahead"].as_f64().unwrap()) && v["stands"] == true && v["speed"].as_f64().unwrap().abs() < 0.02, "{far} {v}");
        let v = ask(json!({ "seconds": 0.6, "right": 1, "again": "start" }));
        assert!((20.0..180.0).contains(&v["place"]["looks"].as_f64().unwrap()), "{v}");
        // Things on the floor: where it is told, as seen from the start, and what became of them.
        let v = ask(json!({ "again": "start", "things": [{ "kind": "cone", "at": [15, 0], "turn": 45, "size": 1 }, { "kind": "wall", "at": [60, 0] }] }));
        let f = &v["floor"];
        assert!(f[0]["at"] == json!([15.0, 0.0]) && f[0]["turn"] == 45.0 && f[1]["kind"] == "wall" && f[0]["upset"] == false, "{v}");
        let v = ask(json!({ "seconds": 6, "ahead": 1 }));
        assert!(v["floor"][0]["upset"] == true && v["floor"][1]["upset"] == false && (40.0..60.0).contains(&v["place"]["ahead"].as_f64().unwrap()), "{v}");
        let v = ask(json!({ "clear_floor": true, "playground": true }));
        assert!(v["floor"].as_array().unwrap().len() > 10, "{v}");
        assert_eq!(ask(json!({ "clear_floor": true }))["floor"], json!([]));
        // A track with its clock.
        let v = ask(json!({ "track": 0, "layout": "inner", "break_off": true, "seconds": 3, "ahead": 1 }));
        let t = &v["track"];
        assert!(t["layout"] == "inner" && t["checkpoints"].as_u64().unwrap() > 5 && t["line"].as_array().unwrap().len() > 50 && t["now"].is_number(), "{t}");
        assert_eq!(v["fell_off"], json!([]));
        assert!(ask(json!({ "track": false, "break_off": false }))["track"].is_null());
        let r = handle(&mut ed, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "play", "arguments": { "things": [{ "kind": "tree" }] } } })).unwrap();
        assert!(r["result"]["isError"] == true && r.to_string().contains("ramp"), "{r}");
    }

    #[test]
    fn movement_tells_how_far_a_servo_can_turn() {
        let (lib, parts) = crate::motion::tests::arm_between_posts();
        let mut ed = Editor::new(lib, None, crate::creator::Creator::new(None, None));
        let lines: Vec<usize> = parts.iter().map(|i| ed.add_part(&i.name, i.m, 4)).collect();
        let r = handle(&mut ed, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "movement", "arguments": {} } })).unwrap();
        let v: Value = serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        let m = &v["motors"][0];
        assert_eq!((v["motors"].as_array().unwrap().len(), &m["kind"], &m["index"], &v["moving_parts"]), (1, &json!("servo"), &json!(lines[0]), &json!(2)), "{v}");
        let turn = m["clear"]["to"].as_f64().unwrap() - m["clear"]["from"].as_f64().unwrap();
        assert!((turn - 87.3).abs() < 2.0, "{v}");
        let mut stops = [&m["stops"]["from"]["index"], &m["stops"]["to"]["index"]].map(|x| x.as_u64().unwrap() as usize);
        stops.sort();
        assert_eq!(stops, [lines[3], lines[4]]);
    }

    #[test]
    fn notifications_get_no_reply_and_unknown_methods_an_error() {
        let mut ed = Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        assert!(handle(&mut ed, &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let r = handle(&mut ed, &json!({ "jsonrpc": "2.0", "id": 7, "method": "nope" })).unwrap();
        assert_eq!(r["error"]["code"], -32601);
        let r = handle(&mut ed, &json!({ "jsonrpc": "2.0", "id": 8, "method": "tools/call", "params": { "name": "place_part", "arguments": { "part": "no-such-part" } } })).unwrap();
        assert_eq!(r["result"]["isError"], true);
    }

    /// The instructions guide reaches agents as a prompt and as a tool, and every tool it
    /// names is a real one.
    #[test]
    fn instructions_guide_is_served_and_names_real_tools() {
        let mut ed = Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        let r = handle(&mut ed, &json!({ "jsonrpc": "2.0", "id": 1, "method": "prompts/list" })).unwrap();
        assert_eq!(r["result"]["prompts"][0]["name"], "make_instructions");
        let r = handle(&mut ed, &json!({ "jsonrpc": "2.0", "id": 2, "method": "prompts/get", "params": { "name": "make_instructions" } })).unwrap();
        assert!(r["result"]["messages"][0]["content"]["text"].as_str().unwrap().contains("Bill of Materials"));
        assert!(call(&mut ed, "instructions_guide", &json!({})).unwrap()[0]["text"].as_str().unwrap().contains("check_model"));
        let names: Vec<String> = tool_list().iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect();
        for word in INSTRUCTIONS_GUIDE.split('`').skip(1).step_by(2) {
            let word = word.split_whitespace().next().unwrap_or("");
            if word.contains('_') && !word.contains(':') {
                assert!(names.iter().any(|n| n == word), "the guide names {word}, which is not a tool");
            }
        }
    }

    /// Found by a blind test: a quarter turn lifted a part off an off-grid build, the only part
    /// claimed `connected`, index 0 gave no hint, and "wedo" found nothing.
    #[test]
    fn first_part_turns_in_place_and_bad_indices_explain_themselves() {
        let mut ed = Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        call(&mut ed, "new_model", &json!({})).unwrap();
        let row = &call(&mut ed, "place_part", &json!({ "part": "3001", "y": 0.5 })).unwrap()[0];
        let row: Value = serde_json::from_str(row["text"].as_str().unwrap()).unwrap();
        assert!(row["connected"].is_null(), "{row}");
        let line = row["index"].as_u64().unwrap();
        call(&mut ed, "select", &json!({ "indices": [line] })).unwrap();
        call(&mut ed, "rotate_selection", &json!({ "degrees": 90 })).unwrap();
        let p = ed.doc.part(line as usize).cloned().unwrap();
        let bottom = -ed.lib.part(&p.name).body().transformed(&p.m).max.y / 8.0;
        assert!((bottom - 0.5).abs() < 1e-4, "height after the turn: {bottom}");
        let e = call(&mut ed, "list_connectors", &json!({ "index": 0 })).unwrap_err();
        assert!(e.contains(&format!("are {line}")), "{e}");
        let hub = ("19071c01.dat".to_string(), "Electric Power Functions 2.0 Hub with Battery Box".to_string(), "Electric".to_string());
        assert!(crate::catalogue_match(&hub, "wedo hub") && crate::catalogue_match(&hub, "45301"));
        assert!(crate::catalogue_match(&("mb.dat".into(), "BBC micro:bit".into(), "Custom".into()), "microbit"));
    }

    /// A pin's tip is listed as a stud too, and means the pin there. "joined" is only said when the two
    /// went together.
    #[test]
    fn connect_takes_a_pin_by_its_tip_and_says_what_does_not_fit() {
        let mut ed = Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.lib.put_virtual("peg.dat", b"0 peg\n4 16 0 -5 0 20 -5 0 20 5 0 0 5 0\n0 !BC_CONN Pin 0 0 0 1 0 0 0 20\n0 !BC_CONN Stud 16 0 0 1 0 0\n".to_vec());
        ed.lib.put_virtual("beam.dat", b"0 beam\n4 16 0 -9 -9 20 -9 -9 20 9 -9 0 9 -9\n0 !BC_CONN PinHole 0 0 0 1 0 0 0 20\n0 !BC_CONN Stud 10 -9 0 0 -1 0\n".to_vec());
        let beam = ed.add_part("beam.dat", Mat4::IDENTITY, 15);
        let away = Mat4::from_translation(Vec3::new(100.0, 0.0, 40.0));
        let peg = ed.add_part("peg.dat", away, 15);
        let mut join = |from: usize, to: usize| {
            ed.doc.part_mut(peg).unwrap().m = away;
            ed.changed();
            let said = call(&mut ed, "connect", &json!({ "index": peg, "from": from, "onto": beam, "to": to }));
            (said, ed.doc.part(peg).unwrap().m)
        };
        let (by_pin, in_hole) = join(0, 0);
        assert!(by_pin.is_ok_and(|v| v[0]["text"].as_str().unwrap().contains("\"connected\": true")) && in_hole != away, "{in_hole}");
        let (by_tip, m) = join(1, 0);
        assert!(by_tip.is_ok() && m.abs_diff_eq(in_hole, 0.01), "{by_tip:?} {m}");
        for (from, what) in [(0, "a Pin doesn't fit a Stud"), (1, "a Stud doesn't fit a Stud")] {
            let (said, m) = join(from, 1);
            assert!(said.as_ref().is_err_and(|e| e == what) && m == away, "{said:?} {m}");
        }
    }

    #[test]
    fn an_assistant_lays_chains_round_gears() {
        let mut ed = Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        for (n, t) in crate::chain::tests::parts().custom {
            ed.lib.put_virtual(&n, t);
        }
        let ask = |ed: &mut Editor, tool: &str, a: Value| call(ed, tool, &a).map(|v| serde_json::from_str::<Value>(v[0]["text"].as_str().unwrap()).unwrap());
        // Two on each side of something, as on a tank.
        let gears = [(0.0, 0.0), (160.0, 0.0), (0.0, 100.0), (160.0, 100.0)].map(|(x, z)| ed.add_part("gear24.dat", Mat4::from_translation(Vec3::new(x, 0.0, z)), 7));
        let undone = ed.undo.len();
        assert!(ask(&mut ed, "chain_round", json!({ "indices": gears[..1] })).unwrap_err().contains("two or more gears"));
        assert!(ask(&mut ed, "chain_round", json!({ "indices": gears[..3] })).unwrap_err().contains("one line"));
        assert!(ask(&mut ed, "chain_round", json!({ "indices": gears, "part": "gear24" })).unwrap_err().contains("not a link"));
        assert_eq!(ed.undo.len(), undone, "nothing was changed");
        let r = ask(&mut ed, "chain_round", json!({ "indices": gears })).unwrap();
        assert_eq!((r["links"].clone(), r["part"].clone(), ed.selection.len()), (json!(64), json!("3711.dat"), 64));
        assert_eq!(crate::chain::loops(&ed.instances).len(), 2);
        let (roots, _) = crate::ldraw::connectivity(&mut ed.lib, &ed.instances.clone());
        assert_eq!(roots.iter().collect::<std::collections::HashSet<_>>().len(), 2, "each chain hangs together with its two gears");
        assert!(ask(&mut ed, "chain_round", json!({ "indices": gears })).unwrap_err().contains("already"));
        ed.undo();
        assert_eq!(ed.instances.len(), 4, "one step back takes all of it away");
        ed.selection = gears.to_vec();
        assert!(ed.cmd_enabled("bc:Chain") && ed.exec("bc:Chain") && ed.instances.len() == 68, "{}", ed.status);
    }

    #[test]
    fn an_assistant_glues_parts_and_lets_them_go() {
        let mut ed = Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.lib.put_virtual("peg.dat", b"0 peg\n4 16 0 -5 0 20 -5 0 20 5 0 0 5 0\n0 !BC_CONN Pin 0 0 0 1 0 0 0 20\n".to_vec());
        ed.lib.put_virtual("beam.dat", b"0 beam\n4 16 0 -9 -9 20 -9 -9 20 9 -9 0 9 -9\n0 !BC_CONN PinHole 0 0 0 1 0 0 0 20\n".to_vec());
        let [beam, peg, sign] = [("beam.dat", 0.0), ("peg.dat", 100.0), ("beam.dat", 300.0)].map(|(n, x)| ed.add_part(n, Mat4::from_translation(Vec3::X * x), 15));
        let ask = |ed: &mut Editor, tool: &str, a: Value| call(ed, tool, &a).map(|v| serde_json::from_str::<Value>(v[0]["text"].as_str().unwrap()).unwrap());
        assert_eq!(ask(&mut ed, "glue_parts", json!({ "indices": [peg, sign] })).unwrap()["one_piece"], json!([peg, sign]));
        assert_eq!(ask(&mut ed, "list_parts", json!({})).unwrap()["parts"][1]["glued_to"], json!([sign]));
        // Connecting one brings the other along.
        let apart = |ed: &Editor| ed.doc.part(peg).unwrap().m.inverse() * ed.doc.part(sign).unwrap().m;
        let (was, before) = (apart(&ed), ed.doc.part(sign).unwrap().m);
        let to = json!({ "index": peg, "from": 0, "onto": beam, "to": 0 });
        assert_eq!(ask(&mut ed, "connect", to.clone()).unwrap()["connected"], true);
        assert!(apart(&ed).abs_diff_eq(was, 1e-3) && ed.doc.part(sign).unwrap().m != before);
        assert!(ask(&mut ed, "glue_parts", json!({ "indices": [peg] })).is_ok_and(|v| v["one_piece"].as_array().unwrap().len() == 2));
        ask(&mut ed, "glue_parts", json!({ "indices": [peg, beam] })).unwrap();
        assert!(ask(&mut ed, "connect", to).unwrap_err().contains("glued"), "one can't move against the other");
        assert_eq!(ask(&mut ed, "glue_parts", json!({ "indices": [beam, peg, sign], "off": true })).unwrap()["unglued"], 3);
        assert!(ask(&mut ed, "glue_parts", json!({ "indices": [peg] })).is_err() && ask(&mut ed, "glue_parts", json!({ "indices": [peg, 999] })).is_err());
    }

    /// The in-window HTTP transport really speaks MCP: initialize and tools/list over TCP, on
    /// the same `handle` the window uses.
    #[test]
    fn http_transport_answers_mcp_requests() {
        use std::io::{Read, Write};
        let srv = http_listen(0, egui::Context::default()).expect("listen");
        let port = srv.port;
        let responder = std::thread::spawn(move || {
            let mut ed = Editor::new(crate::ldraw::Library::new(None), None, crate::creator::Creator::new(None, None));
            for _ in 0..2 {
                let Ok((msg, reply)) = srv.rx.recv_timeout(Duration::from_secs(15)) else { return };
                let _ = reply.send(handle(&mut ed, &msg));
            }
        });
        let post = |body: Value| -> Value {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            let text = body.to_string();
            write!(
                s,
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                text.len(),
                text
            )
            .unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            assert!(out.starts_with("HTTP/1.1 200"), "{out}");
            assert!(out.to_ascii_lowercase().contains("mcp-session-id: brickcraft-"), "{out}");
            let (_, body) = out.split_once("\r\n\r\n").unwrap();
            serde_json::from_str(body).unwrap()
        };
        let r = post(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": PROTOCOL, "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } } }));
        assert_eq!(r["result"]["serverInfo"]["name"], "brickcraft");
        let r = post(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
        assert!(r["result"]["tools"].as_array().unwrap().len() > 10);
        responder.join().unwrap();
    }

    /// A web page (foreign Origin) or a rebound DNS name (foreign Host) must not reach the window.
    #[test]
    fn http_transport_refuses_web_pages_and_rebound_hosts() {
        use std::io::{Read, Write};
        let req = |host: Option<&str>, origin: Option<&str>| HttpRequest {
            method: "POST".into(),
            path: "/mcp".into(),
            body: Vec::new(),
            origin: origin.map(String::from),
            host: host.map(String::from),
        };
        assert!(request_allowed(&req(Some("127.0.0.1:8765"), None)));
        assert!(request_allowed(&req(Some("localhost:8765"), Some("http://localhost:3000"))));
        assert!(request_allowed(&req(Some("[::1]:8765"), Some("http://[::1]:8765"))));
        assert!(!request_allowed(&req(Some("127.0.0.1:8765"), Some("https://evil.example"))));
        assert!(!request_allowed(&req(Some("127.0.0.1:8765"), Some("null"))));
        assert!(!request_allowed(&req(Some("127.0.0.1:8765"), Some("http://127.0.0.1.evil.example"))));
        assert!(!request_allowed(&req(Some("evil.example:8765"), None)));
        assert!(!request_allowed(&req(None, None)));

        let srv = http_listen(0, egui::Context::default()).expect("listen");
        for (host, origin) in [("127.0.0.1", Some("https://evil.example")), ("rebind.evil.example", None)] {
            let mut s = TcpStream::connect(("127.0.0.1", srv.port)).unwrap();
            let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
            let origin_line = origin.map(|o| format!("Origin: {o}\r\n")).unwrap_or_default();
            write!(s, "POST /mcp HTTP/1.1\r\nHost: {host}\r\n{origin_line}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            assert!(out.starts_with("HTTP/1.1 403"), "{out}");
            assert!(!out.to_ascii_lowercase().contains("access-control-allow-origin"), "{out}");
        }
        assert!(srv.try_requests().is_empty(), "a refused request reached the window");
    }

    #[test]
    fn client_setups_are_valid_json_and_cover_every_client() {
        for (url, n) in [(None, 3), (Some("http://127.0.0.1:8765/mcp"), 6)] {
            let setups = client_setups(Path::new(r"C:\Apps\brickcraft.exe"), url);
            assert_eq!(setups.len(), n);
            for s in &setups {
                if s.text.trim_start().starts_with('{') {
                    serde_json::from_str::<Value>(&s.text).unwrap_or_else(|e| panic!("{} {}: {e}", s.client, s.transport));
                }
            }
            assert!(setups.iter().any(|s| s.client == "opencode"));
            assert!(setups.iter().any(|s| s.client == "Claude Code"));
            assert!(setups.iter().any(|s| s.client == "Claude Desktop"));
        }
    }
}
