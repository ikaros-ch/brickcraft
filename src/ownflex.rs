//! The person's own cables, hoses, sockets and lights (lamp.rs), made in a window or by an assistant.
//! They are kept the way a bundle has them (`bundles/mine/`, docs/bundles.md), so a `.brick` can be made of them too.

use crate::bundle;
use crate::flex::{FlexDef, FlexEnd, FlexKind};
use crate::lamp::Lamp;
use crate::ldraw::{fmt_color, fmt_num, mark_name, norm_name, parse_color, Instance, Library};
use eframe::egui;
use glam::{Mat3, Mat4, Vec3};
use serde_json::{json, Value};
use std::path::Path;

/// LDraw units in a millimetre.
const MM: f32 = 2.5;

/// The sides of a part its cable can leave from, as the window and the tool name them.
const SIDES: [(&str, Vec3); 6] = [("z", Vec3::Z), ("-z", Vec3::NEG_Z), ("x", Vec3::X), ("-x", Vec3::NEG_X), ("-y", Vec3::NEG_Y), ("y", Vec3::Y)];

/// A socket on a part, in the part's own coordinates: a `conn` line of part-extras.txt.
#[derive(Clone, Debug, PartialEq)]
pub struct Socket {
    pub name: String,
    pub pos: Vec3,
    /// The way it opens.
    pub axis: Vec3,
    /// Quarter turns that bring its top up.
    pub turn: f32,
    /// How far behind it its dot shows.
    pub dot: f32,
}

impl Socket {
    fn read(v: &str) -> Option<Socket> {
        let mut t = v.split_whitespace();
        let name = t.next()?.to_string();
        let f: Vec<f32> = t.filter_map(|n| n.parse().ok()).collect();
        (f.len() >= 6).then(|| Socket { name, pos: Vec3::from_slice(&f), axis: Vec3::from_slice(&f[3..]), turn: f.get(6).copied().unwrap_or(0.0), dot: f.get(7).copied().unwrap_or(0.0) })
    }

    fn text(&self) -> String {
        let v = |p: Vec3| format!("{} {} {}", fmt_num(p.x), fmt_num(p.y), fmt_num(p.z));
        format!("{} {}  {}  {} {}", self.name, v(self.pos), v(self.axis), fmt_num(self.turn), fmt_num(self.dot))
    }
}

fn stem(part: &str) -> String {
    norm_name(part).trim_end_matches(".dat").to_string()
}

/// What the person's own lines of a kind (`conn`, `lamp`) say about a part; `dir` is their bundle folder.
fn own_lines<T>(dir: &Path, kind: &str, part: &str, read: impl Fn(&str) -> Option<T>) -> Vec<T> {
    let head = format!("{kind} {} = ", stem(part));
    let text = std::fs::read_to_string(dir.join("part-extras.txt")).unwrap_or_default();
    text.lines().filter_map(|l| read(l.trim().strip_prefix(&head)?)).collect()
}

/// Puts others in the place of those lines. The rest of the file stays as it is.
fn set_own_lines(dir: &Path, kind: &str, part: &str, list: &[String]) -> Result<(), String> {
    let head = format!("{kind} {} = ", stem(part));
    let at = dir.join("part-extras.txt");
    let old = match std::fs::read_to_string(&at) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "# Your own sockets and lights; BrickCraft's docs/bundles.md says what the lines mean.\n".into(),
        // Never a fresh start over a file that is there but can't be read.
        r => r.map_err(|e| format!("Couldn't read {}: {e}", at.display()))?,
    };
    let kept = old.lines().filter(|l| !l.trim().starts_with(&head)).map(String::from);
    let text: String = kept.chain(list.iter().map(|l| format!("{head}{l}"))).map(|l| l + "\n").collect();
    bundle::put(&at, text.as_bytes())
}

/// The person's own sockets on a part.
fn sockets_in(dir: &Path, part: &str) -> Vec<Socket> {
    own_lines(dir, "conn", part, Socket::read)
}

/// Their own lights on a part.
pub fn lamps_in(dir: &Path, part: &str) -> Vec<Lamp> {
    own_lines(dir, "lamp", part, Lamp::read)
}

pub fn set_lamps_in(dir: &Path, part: &str, list: &[Lamp]) -> Result<(), String> {
    set_own_lines(dir, "lamp", part, &list.iter().map(Lamp::text).collect::<Vec<_>>())
}

fn set_sockets_in(dir: &Path, part: &str, list: &[Socket]) -> Result<(), String> {
    if let Some(s) = list.iter().find(|s| !mark_name(&s.name)) {
        return Err(format!("{:?} can't be a socket's name: letters, digits, - and _ only, a letter first, and not one of Studio's (Stud, PinHole...)", s.name));
    }
    set_own_lines(dir, "conn", part, &list.iter().map(Socket::text).collect::<Vec<_>>())
}

/// A plug's file from a part: turned so the cable leaves its `side`, `turn` quarter turns about the
/// cable, and `depth` of it in the socket (half of it when not given). Also how far it stands out.
fn plug_of_part(lib: &mut Library, part: &str, color: u32, side: Vec3, turn: f32, depth: Option<f32>) -> Result<(String, f32), String> {
    let name = norm_name(part);
    if lib.read_file(&name).is_none() {
        return Err(format!("there is no part called {part:?} for the plug"));
    }
    // The part's top (or its front, when the cable leaves at the top or bottom) is the plug's top.
    let up = if side.y.abs() > 0.5 { Vec3::NEG_Z } else { Vec3::NEG_Y };
    let r = Mat3::from_rotation_z(turn * std::f32::consts::FRAC_PI_2) * Mat3::from_cols((-up).cross(side), -up, side).transpose();
    let b = lib.part(&name).bbox().transformed(&Mat4::from_mat3(r));
    let long = b.max.z - b.min.z;
    let depth = depth.unwrap_or(long * 0.5).clamp(0.0, long);
    let c = b.center();
    let m = Mat4::from_translation(Vec3::new(-c.x, -c.y, -depth - b.min.z)) * Mat4::from_mat3(r);
    let line = crate::ldraw::PartLine { color, m, name, orig: None, hidden: false, glow: None, glue: None, play: None }.text();
    Ok((format!("0 Plug\n{line}\n"), long - depth))
}

/// A kind's id from its name.
fn id_of(name: &str) -> String {
    let s: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let s = s.split('-').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { format!("own-{:08x}", crate::flex::hash(name.as_bytes()) as u32) } else { s.chars().take(30).collect() }
}

/// Saves a kind of cable or hose in the bundle folder `dir`; returns its id. `v` is what the kind's
/// file has (docs/bundles.md), but an end's plug may also be a part, or LDraw lines.
fn save_kind(dir: &Path, lib: &mut Library, v: &Value) -> Result<String, String> {
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let name = text(v, "name").ok_or("it needs a name")?;
    let id = text(v, "id").unwrap_or_else(|| id_of(&name));
    FlexDef::check_id(&id)?;
    let dir = dir.join("flexible");
    let mut kind = v.clone();
    let mut files: Vec<(String, String)> = Vec::new();
    for end in ["start", "end"] {
        let Some(e) = kind.get_mut(end).filter(|e| e.is_object()) else { continue };
        let Some(p) = e.get("plug").and_then(Value::as_str).filter(|p| !p.trim().is_empty()).map(String::from) else { continue };
        let file = format!("{id}-{end}.dat");
        let kept = (p == format!("{id}-start.dat") || p == format!("{id}-end.dat")).then(|| std::fs::read_to_string(dir.join(&p)).ok()).flatten();
        let lines = if let Some(t) = kept {
            t
        } else if p.contains('\n') || p.split_whitespace().count() > 7 {
            if crate::flex::moved_lines(&p, &Mat4::IDENTITY).is_empty() {
                return Err("the plug has no LDraw lines BrickCraft can draw (types 1 to 5)".into());
            }
            format!("0 Plug\n{p}\n")
        } else {
            let side = text(e, "cable_side").unwrap_or("z".into());
            let side = SIDES.iter().find(|s| s.0 == side.trim_start_matches('+')).ok_or("cable_side is x, -x, y, -y, z or -z")?.1;
            let color = e.get("color").and_then(|c| c.as_u64().map(|n| n as u32).or_else(|| parse_color(c.as_str()?))).unwrap_or(0);
            let num = |k: &str| e.get(k).and_then(Value::as_f64).map(|n| n as f32);
            let (t, out) = plug_of_part(lib, &p, color, side, num("turn").unwrap_or(0.0), num("depth"))?;
            if num("sticks_out").is_none() {
                e["sticks_out"] = json!(out);
            }
            t
        };
        e["plug"] = json!(file);
        files.push((file, lines));
    }
    let d = FlexDef::read(&id, &kind, &|f| files.iter().find(|x| x.0 == f).map(|x| x.1.clone()))?;
    for (f, t) in &files {
        bundle::put(&dir.join(f), t.as_bytes())?;
    }
    bundle::put(&dir.join(format!("{id}.json")), &serde_json::to_vec_pretty(&d.json()).unwrap_or_default())?;
    Ok(id)
}

fn remove_kind(dir: &Path, id: &str) -> Result<(), String> {
    let dir = dir.join("flexible");
    FlexDef::check_id(id)?;
    std::fs::remove_file(dir.join(format!("{id}.json"))).map_err(|_| format!("you have no cable of your own called {id:?}"))?;
    for end in ["start", "end"] {
        let _ = std::fs::remove_file(dir.join(format!("{id}-{end}.dat")));
    }
    Ok(())
}

impl crate::editor::Editor {
    pub fn own_changed(&mut self) {
        bundle::changed();
        self.take_bundles();
    }

    /// `flexible_kind` of the assistant's tools, and the window's Save.
    pub fn save_own_kind(&mut self, v: &Value) -> Result<String, String> {
        let id = save_kind(&bundle::mine()?, &mut self.lib, v)?;
        self.own_changed();
        Ok(id)
    }

    pub fn remove_own_kind(&mut self, id: &str) -> Result<(), String> {
        remove_kind(&bundle::mine()?, id)?;
        self.own_changed();
        Ok(())
    }

    pub fn own_sockets(&self, part: &str) -> Vec<Socket> {
        bundle::mine().map(|d| sockets_in(&d, part)).unwrap_or_default()
    }

    pub fn set_own_sockets(&mut self, part: &str, list: &[Socket]) -> Result<(), String> {
        if self.lib.read_file(&norm_name(part)).is_none() {
            return Err(format!("there is no part called {part:?}"));
        }
        set_sockets_in(&bundle::mine()?, part, list)?;
        self.own_changed();
        Ok(())
    }
}

// ---------------------------------------------------------------- the window

#[derive(Clone, PartialEq)]
enum Plug {
    None,
    /// The one it has already.
    Kept(String, f32),
    /// A part: its name and colour, side, quarter turns, and how much of it is in the socket (mm).
    Part(String, u32, usize, f32, f32),
}

#[derive(Clone)]
struct EndForm {
    sockets: String,
    plug: Plug,
}

/// A cable or hose being made; sizes in mm.
#[derive(Clone)]
struct Form {
    id: Option<String>,
    name: String,
    /// Between sockets with these names, or between any two connectors.
    sockets: bool,
    alike: bool,
    ends: [EndForm; 2],
    wires: Vec<u32>,
    thick: f32,
    flat: f32,
    pitch: f32,
    twist: f32,
    ribs: bool,
}

impl Form {
    fn of(d: Option<&FlexDef>) -> Form {
        let end = |e: &FlexEnd| EndForm { sockets: e.sockets.join(", "), plug: e.plug.as_ref().map_or(Plug::None, |p| Plug::Kept(p.0.clone(), e.sticks_out)) };
        match d {
            Some(d) => Form {
                id: Some(d.id.clone()),
                name: d.name.clone(),
                sockets: !d.ends[0].sockets.is_empty(),
                alike: d.ends[0] == d.ends[1],
                ends: [end(&d.ends[0]), end(&d.ends[1])],
                wires: d.wires.clone(),
                thick: d.thickness / MM,
                flat: d.flat,
                pitch: d.pitch / MM,
                twist: d.twist / MM,
                ribs: d.ribs,
            },
            None => {
                let e = EndForm { sockets: "MyPort".into(), plug: Plug::None };
                Form { id: None, name: String::new(), sockets: true, alike: true, ends: [e.clone(), e], wires: vec![16], thick: 1.6, flat: 1.0, pitch: 2.54, twist: 0.0, ribs: false }
            }
        }
    }

    fn json(&self) -> Value {
        let end = |e: &EndForm| {
            let mut v = json!({ "sockets": e.sockets.split([',', ' ']).filter(|s| !s.is_empty()).collect::<Vec<_>>() });
            match &e.plug {
                Plug::None => {}
                Plug::Kept(f, out) => {
                    v["plug"] = json!(f);
                    v["sticks_out"] = json!(out);
                }
                Plug::Part(p, color, side, turn, depth) => {
                    v["plug"] = json!(p);
                    v["color"] = json!(fmt_color(*color));
                    v["cable_side"] = json!(SIDES[*side].0);
                    v["turn"] = json!(turn);
                    v["depth"] = json!(depth * MM);
                }
            }
            v
        };
        let mut v = json!({ "name": self.name, "wires": self.wires.iter().map(|c| fmt_color(*c)).collect::<Vec<_>>(), "thickness": self.thick * MM, "flat": self.flat, "pitch": self.pitch * MM, "twist": self.twist * MM, "ribs": self.ribs });
        if let Some(id) = &self.id {
            v["id"] = json!(id);
        }
        if self.sockets {
            v["start"] = end(&self.ends[0]);
            if !self.alike {
                v["end"] = end(&self.ends[1]);
            }
        }
        v
    }
}

/// Flexible tool > My own: the person's cables, hoses and sockets.
pub struct OwnUi {
    pub open: bool,
    /// The next click on a part puts a socket there.
    pub picking: bool,
    /// The name new sockets get.
    socket: String,
    /// The part whose sockets are listed, and they.
    part: Option<(String, Vec<Socket>)>,
    unsaved: bool,
    form: Option<Form>,
    msg: String,
}

impl Default for OwnUi {
    fn default() -> OwnUi {
        OwnUi { open: false, picking: false, socket: "MyPort".into(), part: None, unsaved: false, form: None, msg: String::new() }
    }
}

impl crate::App {
    /// The face under a ray: its part and number, the place on it and the ray's way, in the part's own
    /// coordinates.
    pub fn face_at(&mut self, o: Vec3, d: Vec3) -> Option<(Instance, u32, Vec3, Vec3)> {
        let (mut near, mut best) = (f32::MAX, None);
        for i in self.visible_instances() {
            let inv = i.m.inverse();
            let (o, d) = (inv.transform_point3(o), inv.transform_vector3(d));
            if let Some((s, k)) = self.lib.part(&i.name).face_at(o, d).filter(|f| f.0 < near) {
                near = s;
                best = Some((i, k, o + d * s, d));
            }
        }
        best
    }

    /// A click while a socket is being placed.
    pub fn own_socket_click(&mut self, at: egui::Pos2) {
        let (o, d) = self.ray_at(at);
        let Some((Instance { name: part, .. }, k, pos, d)) = self.face_at(o, d) else {
            self.own.msg = "There is no part there.".into();
            return;
        };
        let [a, b, c] = self.lib.part(&part).tris[k as usize].0;
        let n = (b - a).cross(c - a);
        // A face that is only nearly straight is meant to be straight.
        let n = (-n * n.dot(d).signum()).normalize_or(Vec3::NEG_Y);
        let axis = SIDES.iter().map(|s| s.1).find(|s| s.dot(n) > 0.98).unwrap_or((n * 1000.0).round() / 1000.0);
        let mut list = self.own_sockets(&part);
        list.push(Socket { name: self.own.socket.trim().to_string(), pos: pos.round(), axis, turn: 0.0, dot: 0.0 });
        match self.set_own_sockets(&part, &list) {
            Ok(()) => {
                self.own.msg = format!("{} is on {part} now.", self.own.socket.trim());
                self.own.part = Some((part, list));
                self.own.picking = false;
            }
            Err(e) => self.own.msg = e,
        }
    }

    pub fn own_window(&mut self, ctx: &egui::Context) {
        use crate::i18n::t;
        self.tools.all_sockets = self.own.open;
        if !self.own.open {
            self.own.picking = false;
            return;
        }
        // Numbers being dragged are saved when the mouse lets go.
        if self.own.unsaved && !ctx.input(|i| i.pointer.any_down()) {
            self.own.unsaved = false;
            if let Some((part, list)) = self.own.part.clone() {
                if let Err(e) = self.set_own_sockets(&part, &list) {
                    self.own.msg = e;
                }
            }
        }
        let mut open = true;
        let mine = bundle::mine().map(|d| bundle::kinds_in(&d)).unwrap_or_default();
        let selected = self.selection.first().and_then(|l| self.doc.part(*l)).map(|p| (p.name.clone(), p.color));
        let mut form = self.own.form.take();
        let (mut save, mut remove, mut close) = (false, None, false);
        egui::Window::new(t("My own cables and sockets")).open(&mut open).collapsible(true).resizable(true).default_width(430.0).vscroll(true).show(ctx, |ui| {
            ui.strong(t("Cables and hoses"));
            for k in &mine {
                ui.horizontal(|ui| {
                    ui.label(&k.name);
                    if ui.button(t("Change")).clicked() {
                        form = Some(Form::of(Some(k)));
                        self.own.msg.clear();
                    }
                    if ui.button(t("Remove")).on_hover_text(t("Cables already in a model stay in it.")).clicked() {
                        remove = Some(k.id.clone());
                    }
                });
            }
            match &mut form {
                None => {
                    if ui.button(t("Make a new one…")).clicked() {
                        form = Some(Form::of(None));
                        self.own.msg.clear();
                    }
                }
                Some(f) => {
                    ui.separator();
                    self.own_form(ui, f, selected.as_ref());
                    ui.horizontal_wrapped(|ui| {
                        save = ui.button(t("Save")).clicked();
                        close = ui.button(t("Cancel")).clicked();
                        // Here it is seen without scrolling.
                        ui.label(&self.own.msg);
                    });
                }
            }
            ui.separator();
            ui.strong(t("Sockets on parts"));
            ui.label(t("A cable with plugs runs between sockets. Give a socket the name your cable asks for."));
            ui.horizontal(|ui| {
                ui.label(t("Name"));
                ui.add(egui::TextEdit::singleline(&mut self.own.socket).desired_width(120.0));
                if ui.add(egui::Button::new(t("Click a part to put it there")).selected(self.own.picking)).clicked() {
                    self.own.picking = !self.own.picking;
                    if self.own.picking {
                        self.set_tool(crate::tools::Tool::Flex);
                    }
                }
            });
            if let Some((part, _)) = &selected {
                if self.own.part.as_ref().is_none_or(|p| p.0 != *part) && ui.button(format!("{} {part}", t("Show the sockets of"))).clicked() {
                    self.own.part = Some((part.clone(), self.own_sockets(part)));
                }
            }
            if let Some((part, list)) = &mut self.own.part {
                ui.label(format!("{part}:"));
                let mut gone = None;
                for (i, s) in list.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(&s.name);
                        let mut hit = false;
                        for (n, v) in ["x", "y", "z"].iter().zip([&mut s.pos.x, &mut s.pos.y, &mut s.pos.z]) {
                            hit |= ui.add(egui::DragValue::new(v).speed(0.5).prefix(format!("{n} "))).changed();
                        }
                        hit |= ui.add(egui::DragValue::new(&mut s.turn).speed(0.05).range(0.0..=3.0).fixed_decimals(0).prefix("↻ ")).on_hover_text(t("Quarter turns: which side of the plug is up")).changed();
                        self.own.unsaved |= hit;
                        if ui.button(t("Remove")).clicked() {
                            gone = Some(i);
                        }
                    });
                }
                if let Some(i) = gone {
                    list.remove(i);
                    self.own.unsaved = true;
                }
            }
            if form.is_none() && !self.own.msg.is_empty() {
                ui.separator();
                ui.label(&self.own.msg);
            }
        });
        if save {
            match self.save_own_kind(&form.as_ref().map_or(Value::Null, Form::json)) {
                Ok(id) => {
                    let kind = FlexKind::parse(&id).unwrap_or(FlexKind::Cable);
                    self.own.msg = format!("{} is in the Flexible tool now.", kind.label());
                    self.set_tool(crate::tools::Tool::Flex);
                    self.tools.flex_kind = kind;
                    self.tools.flex_first = None;
                    form = None;
                }
                Err(e) => self.own.msg = e,
            }
        }
        if let Some(id) = remove {
            self.own.msg = self.remove_own_kind(&id).err().unwrap_or_default();
            form = form.filter(|f| f.id.as_ref() != Some(&id));
        }
        self.own.form = form.filter(|_| !close);
        self.own.open = open;
    }

    fn own_form(&mut self, ui: &mut egui::Ui, f: &mut Form, selected: Option<&(String, u32)>) {
        use crate::i18n::t;
        let mm = |ui: &mut egui::Ui, label: &str, v: &mut f32, lo: f32, hi: f32| {
            ui.label(t(label));
            ui.add(egui::DragValue::new(v).speed(0.05).range(lo..=hi).max_decimals(2).suffix(" mm"));
        };
        ui.horizontal(|ui| {
            ui.label(t("Name"));
            ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(200.0));
        });
        ui.horizontal(|ui| {
            ui.label(t("Wires"));
            let mut gone = None;
            for (i, c) in f.wires.clone().into_iter().enumerate() {
                if self.swatch(ui, if c == 16 { self.cur_color } else { c }, 18.0).on_hover_text(t("Click to take it away")).clicked() {
                    gone = Some(i);
                }
            }
            if let Some(i) = gone.filter(|_| f.wires.len() > 1) {
                f.wires.remove(i);
            }
            if ui.button(t("+ in the current colour")).clicked() {
                f.wires.push(self.cur_color);
            }
            if ui.button(t("+ in any colour")).on_hover_text(t("It takes the colour chosen when the cable is placed")).clicked() {
                f.wires.push(16);
            }
        });
        ui.horizontal(|ui| {
            mm(ui, "Thick", &mut f.thick, 0.2, 30.0);
            ui.label(t("Flat"));
            ui.add(egui::DragValue::new(&mut f.flat).speed(0.05).range(1.0..=20.0).max_decimals(1).suffix(" x")).on_hover_text(t("How many times as wide as it is thick"));
            ui.checkbox(&mut f.ribs, t("Ribbed, like a hose"));
        });
        if f.wires.len() > 1 {
            ui.horizontal(|ui| {
                mm(ui, "From wire to wire at a plug", &mut f.pitch, 0.2, 30.0);
                mm(ui, "Once round each other every", &mut f.twist, 0.0, 2000.0);
            });
        }
        ui.horizontal(|ui| {
            ui.radio_value(&mut f.sockets, false, t("Between any two connectors"));
            ui.radio_value(&mut f.sockets, true, t("Between sockets"));
        });
        if !f.sockets {
            return;
        }
        for (i, title) in ["Start", "End"].into_iter().enumerate() {
            if i == 1 {
                ui.checkbox(&mut f.alike, t("Both ends are alike"));
                if f.alike {
                    break;
                }
            }
            let e = &mut f.ends[i];
            ui.horizontal(|ui| {
                ui.label(format!("{}: {}", t(title), t("sockets")));
                ui.add(egui::TextEdit::singleline(&mut e.sockets).desired_width(180.0)).on_hover_text(t("The names of the sockets it fits, with commas between them"));
            });
            ui.horizontal(|ui| {
                match &mut e.plug {
                    Plug::None => drop(ui.label(t("No plug"))),
                    Plug::Kept(..) => drop(ui.label(t("Its plug stays as it is"))),
                    Plug::Part(p, _, side, turn, depth) => {
                        ui.label(p.as_str());
                        egui::ComboBox::from_id_salt(("own-side", i)).width(50.0).selected_text(SIDES[*side].0).show_ui(ui, |ui| {
                            for (k, s) in SIDES.iter().enumerate() {
                                ui.selectable_value(side, k, s.0);
                            }
                        }).response.on_hover_text(t("The side of the part the cable leaves from"));
                        ui.add(egui::DragValue::new(turn).speed(0.05).range(0.0..=3.0).fixed_decimals(0).prefix("↻ ")).on_hover_text(t("Quarter turns: which side of the plug is up"));
                        mm(ui, "In the socket", depth, 0.0, 200.0);
                    }
                }
                if let Some((part, color)) = selected {
                    if ui.button(t("Use the selected part as its plug")).clicked() {
                        let b = self.lib.part(part).bbox();
                        e.plug = Plug::Part(part.clone(), *color, 0, 0.0, (b.max.z - b.min.z) * 0.5 / MM);
                    }
                }
                if e.plug != Plug::None && ui.button(t("No plug")).clicked() {
                    e.plug = Plug::None;
                }
            });
        }
        if selected.is_none() {
            ui.small(t("For a plug, select a part in the model first."));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cable_of_ones_own_is_saved_read_again_and_removed() {
        let d = std::env::temp_dir().join(format!("bc-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let mut lib = Library::new(None);
        // 20 wide, 10 high and 40 long, with its cable at the -x end.
        lib.put_virtual("plug.dat", b"0 Plug\n4 16 0 0 0 40 0 0 40 10 20 0 10 20\n4 16 0 0 0 0 10 0 0 10 20 0 0 20\n".to_vec());
        let v = json!({ "name": "Robot arm cable!", "start": { "sockets": ["MyPort"], "plug": "plug.dat", "cable_side": "-x", "depth": 15, "color": 4 },
            "end": { "sockets": ["OtherPort"], "plug": "4 16 0 0 0 1 0 0 1 1 0 0 1 0\n2 24 0 0 0 0 0 9", "sticks_out": 9 }, "wires": [0, "0x2FF8800", 16], "thickness": 3 });
        let id = save_kind(&d, &mut lib, &v).unwrap();
        assert_eq!(id, "robot-arm-cable");
        let k = &bundle::kinds_in(&d)[0];
        assert_eq!((k.name.as_str(), &k.wires[..], k.ends[0].sticks_out, k.ends[1].sticks_out), ("Robot arm cable!", &[0, 0x2FF8800, 16][..], 25.0, 9.0));
        // The part lies in the plug's frame: 15 into the socket, 25 out of it, its middle on the axis.
        let (name, text) = k.ends[0].plug.clone().unwrap();
        lib.put_virtual("placed.dat", text.into_bytes());
        let b = lib.part("placed.dat").bbox();
        assert_eq!(name, "robot-arm-cable-start.dat");
        assert!((b.min - Vec3::new(-10.0, -5.0, -15.0)).length() < 1e-3 && (b.max - Vec3::new(10.0, 5.0, 25.0)).length() < 1e-3, "{b:?}");
        // Saved again from the window's form, it stays the same.
        let again = Form::of(Some(k)).json();
        assert_eq!(save_kind(&d, &mut lib, &again).unwrap(), id);
        let k2 = &bundle::kinds_in(&d)[0];
        assert_eq!((&k2.ends, &k2.wires, k2.thickness), (&k.ends, &k.wires, k.thickness));
        for (bad, why) in [(json!({}), "needs a name"), (json!({ "name": "EV3" }), "own kinds"), (json!({ "name": "A", "start": { "sockets": ["Pin"] } }), "Studio's"), (json!({ "name": "A", "start": { "sockets": ["P"], "plug": "gone.dat" } }), "no part called")] {
            assert!(save_kind(&d, &mut lib, &bad).unwrap_err().contains(why), "{bad}");
        }
        remove_kind(&d, &id).unwrap();
        assert!(bundle::kinds_in(&d).is_empty() && std::fs::read_dir(d.join("flexible")).unwrap().next().is_none());
        assert!(remove_kind(&d, &id).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn sockets_and_lights_share_a_file() {
        let d = std::env::temp_dir().join(format!("bc-both-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let socket = Socket { name: "MyPort".into(), pos: Vec3::ZERO, axis: Vec3::Y, turn: 0.0, dot: 0.0 };
        let light = |t: &str| crate::lamp::Lamp::read(t).unwrap();
        set_sockets_in(&d, "3001.dat", &[socket.clone()]).unwrap();
        set_lamps_in(&d, "3001.dat", &[light("16 -6.1 -4.1 -6.1 6.1 0.1 6.1 1 2 3 30 on Eye"), light("all 1 2 3 4 Rest")]).unwrap();
        set_lamps_in(&d, "3005.dat", &[light("round -4 -0.1 -4 4 -0.1 4 9 8 7 6 Dot")]).unwrap();
        assert_eq!((sockets_in(&d, "3001.dat"), lamps_in(&d, "3001.DAT").len()), (vec![socket.clone()], 2));
        set_sockets_in(&d, "3001.dat", &[]).unwrap();
        assert_eq!(lamps_in(&d, "3001.dat").iter().map(|l| l.text()).collect::<Vec<_>>(), ["16 -6.1 -4.1 -6.1 6.1 0.1 6.1 1 2 3 30 on Eye", "all 1 2 3 4 Rest"]);
        set_sockets_in(&d, "3001.dat", &[socket.clone()]).unwrap();
        set_lamps_in(&d, "3001.dat", &[]).unwrap();
        assert_eq!((sockets_in(&d, "3001.dat"), lamps_in(&d, "3001.dat").len(), lamps_in(&d, "3005.dat").len()), (vec![socket], 0, 1));
        // BrickCraft reads the file as it reads a bundle's.
        assert!(crate::ldraw::read_extras(&std::fs::read_to_string(d.join("part-extras.txt")).unwrap(), None).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn sockets_are_kept_part_by_part() {
        let d = std::env::temp_dir().join(format!("bc-sock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let s = |n: &str, x: f32| Socket { name: n.into(), pos: Vec3::new(x, -8.0, 2.5), axis: Vec3::NEG_Y, turn: 1.0, dot: 0.0 };
        set_sockets_in(&d, "3001.dat", &[s("MyPort", 1.0), s("MyPort", 2.0)]).unwrap();
        set_sockets_in(&d, "S\\30.dat", &[s("Other", 3.0)]).unwrap();
        assert_eq!(sockets_in(&d, "3001.DAT"), [s("MyPort", 1.0), s("MyPort", 2.0)]);
        set_sockets_in(&d, "3001.dat", &[]).unwrap();
        assert!(sockets_in(&d, "3001.dat").is_empty());
        assert_eq!(sockets_in(&d, "s/30.dat"), [s("Other", 3.0)]);
        assert!(set_sockets_in(&d, "3001.dat", &[s("Pin Hole", 0.0)]).is_err());
        // BrickCraft reads the file as it reads a bundle's.
        assert!(crate::ldraw::read_extras(&std::fs::read_to_string(d.join("part-extras.txt")).unwrap(), None).is_empty());
        // One that can't be read is left as it is.
        let odd = b"\xff\xfeconn 3001 = MyPort";
        std::fs::write(d.join("part-extras.txt"), odd).unwrap();
        assert!(set_sockets_in(&d, "3001.dat", &[s("MyPort", 1.0)]).unwrap_err().contains("Couldn't read"));
        assert_eq!(std::fs::read(d.join("part-extras.txt")).unwrap(), odd);
        let _ = std::fs::remove_dir_all(&d);
    }
}
