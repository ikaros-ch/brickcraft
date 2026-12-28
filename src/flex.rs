//! Flexible parts: cables, ribbed hoses, strings and rubber bands, bent between two points.
//! Each one is made as its own LDraw part (`bc-flex-<hash>.dat`, colour 16 so it takes the
//! colour it is placed in) and travels inside the model's .io like a Brick Creator part.
//! LDraw axes: y points down, so a sagging cable bends towards +y.

use glam::{Mat4, Vec3};
use serde_json::{json, Value};
use std::sync::RwLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexKind {
    /// A round electric cable (about 4 mm thick).
    Cable,
    /// A ribbed Technic hose.
    Hose,
    /// A thin string or thread.
    String,
    /// A rubber band or belt looped round two axles or pulleys.
    Band,
    /// LEGO MINDSTORMS' flat cable with a plug on each end, between two EV3 or NXT sockets.
    Ev3,
    /// A WeDo 2.0 or SPIKE motor's or sensor's ribbon and plug (Powered Up), to a port on a hub.
    PoweredUp,
    /// A Power Functions motor's ribbon with its 2 x 2 plug, onto a port or another plug.
    PowerFunctions,
    /// A kind from a bundle or the person's own (`FlexDef`): its place in `KINDS`.
    Own(u16),
}

/// One end of a kind of cable: what it plugs into (`!BC_CONN` names), the plug there (a part file's
/// name and lines: x to the right, y down, z out of the socket, whose own place is at 0 0 0), and how
/// far that stands out of the socket: the cable starts there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlexEnd {
    pub sockets: Vec<String>,
    pub plug: Option<(String, String)>,
    pub sticks_out: f32,
}

/// A kind of cable or hose from a bundle, or the person's own: `flexible/<id>.json` in the bundle's
/// folder (docs/bundles.md). Without sockets it goes between any two connectors.
#[derive(Clone, Debug)]
pub struct FlexDef {
    pub id: String,
    pub name: String,
    pub hint: String,
    /// What to say when it doesn't go between the two that were picked.
    pub wrong: String,
    /// Other names for it.
    pub also: Vec<String>,
    /// Its name and hint in Greek.
    pub greek: Option<(String, String)>,
    pub ends: [FlexEnd; 2],
    /// Its wires' colours, from left to right as they come out of a plug with up on top (16: the
    /// colour it is placed in).
    pub wires: Vec<u32>,
    pub thickness: f32,
    /// How many times as wide as it is thick.
    pub flat: f32,
    /// From one wire to the next at a plug. Between the plugs they touch.
    pub pitch: f32,
    /// The length its wires go once round each other in; 0: they lie side by side.
    pub twist: f32,
    pub ribs: bool,
    prefix: String,
}

/// Colours in a kind's file: LDraw numbers, or "0x2RRGGBB" for any other.
fn wire_color(v: &Value) -> Option<u32> {
    v.as_u64().and_then(|n| u32::try_from(n).ok()).or_else(|| crate::ldraw::parse_color(v.as_str()?))
}

impl FlexDef {
    /// Whether a kind may have this id (it starts its cables' file names).
    pub fn check_id(id: &str) -> Result<(), String> {
        if id.is_empty() || id.len() > 30 || id.starts_with('-') || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
            return Err(format!("{id:?} can't be a kind's id: small letters (a-z), digits and - only, 30 at most"));
        }
        if FlexKind::built_in(id).is_some() || FlexKind::ALL.iter().any(|k| k.prefix() == format!("bc-flex-{id}-")) {
            return Err(format!("{id:?} is one of BrickCraft's own kinds; give yours another name"));
        }
        Ok(())
    }

    /// Reads a kind's file. `plug` gives the lines of a plug's file, which lies beside it.
    pub fn read(id: &str, v: &Value, plug: &dyn Fn(&str) -> Option<String>) -> Result<FlexDef, String> {
        FlexDef::check_id(id)?;
        let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        let list = |v: &Value, k: &str| -> Vec<String> { v.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(|s| s.as_str().map(|s| s.trim().to_string())).collect() };
        let num = |v: &Value, k: &str, or: f32, lo: f32, hi: f32| match v.get(k) {
            None | Some(Value::Null) => Ok(or),
            Some(n) => n.as_f64().map(|n| n as f32).filter(|n| (lo..=hi).contains(n)).ok_or(format!("{k} must be a number from {lo} to {hi}")),
        };
        let name = text(v, "name").filter(|n| n.chars().count() <= 60).ok_or("it needs a name (60 letters at most)")?;
        let end = |e: &Value| -> Result<FlexEnd, String> {
            let sockets = list(e, "sockets");
            if let Some(bad) = sockets.iter().find(|s| !crate::ldraw::mark_name(s)) {
                return Err(format!("{bad:?} can't be a socket's name: letters, digits, - and _ only, a letter first, and not one of Studio's (Stud, PinHole...)"));
            }
            let plug = match text(e, "plug") {
                Some(f) if sockets.is_empty() => return Err(format!("the plug {f} needs sockets to go into")),
                Some(f) => Some(plug(&f).map(|t| (f.clone(), t)).ok_or(format!("its plug {f} is missing"))?),
                None => None,
            };
            Ok(FlexEnd { sockets, plug, sticks_out: num(e, "sticks_out", 0.0, 0.0, 400.0)? })
        };
        let start = end(v.get("start").unwrap_or(&Value::Null))?;
        let last = v.get("end").filter(|e| !e.is_null()).map_or_else(|| Ok(start.clone()), end)?;
        if start.sockets.is_empty() != last.sockets.is_empty() {
            return Err("both its ends need sockets, or neither".into());
        }
        let thickness = num(v, "thickness", 4.0, 0.4, 80.0)?;
        let wires: Vec<u32> = match v.get("wires").and_then(Value::as_array) {
            Some(w) => w.iter().map(wire_color).collect::<Option<_>>().filter(|w: &Vec<u32>| (1..=40).contains(&w.len())).ok_or("wires are 1 to 40 colours: LDraw numbers, or \"0x2RRGGBB\"")?,
            None => vec![16],
        };
        let of = |e: &FlexEnd| e.sockets.join(" or ");
        let hint = match text(v, "hint") {
            Some(h) => h,
            None if start.sockets.is_empty() => FlexKind::Cable.hint().to_string(),
            None if start == last => format!("Click a {} socket (its mark), then the one at the other end.", of(&start)),
            None => format!("Click a {} socket (its mark), then a {} socket.", of(&start), of(&last)),
        };
        let greek = v.get("el").and_then(|g| Some((text(g, "name")?, text(g, "hint").unwrap_or_else(|| hint.clone()))));
        Ok(FlexDef {
            id: id.to_string(),
            wrong: text(v, "wrong").unwrap_or_else(|| format!("{name}: it runs from a {} socket to a {} socket", of(&start), of(&last))),
            also: list(v, "also"),
            greek,
            hint,
            wires,
            thickness,
            flat: num(v, "flat", 1.0, 1.0, 20.0)?,
            pitch: num(v, "pitch", thickness, 0.4, 80.0)?,
            twist: num(v, "twist", 0.0, 0.0, 10_000.0)?,
            ribs: v.get("ribs").and_then(Value::as_bool).unwrap_or(false),
            prefix: format!("bc-flex-{id}-"),
            name,
            ends: [start, last],
        })
    }

    /// The kind as its file has it.
    pub fn json(&self) -> Value {
        let end = |e: &FlexEnd| json!({ "sockets": e.sockets, "plug": e.plug.as_ref().map(|p| &p.0), "sticks_out": e.sticks_out });
        let mut v = json!({ "name": self.name, "hint": self.hint, "wrong": self.wrong, "also": self.also, "start": end(&self.ends[0]), "end": end(&self.ends[1]), "wires": self.wires,
            "thickness": self.thickness, "flat": self.flat, "pitch": self.pitch, "twist": self.twist, "ribs": self.ribs });
        if let Some((name, hint)) = &self.greek {
            v["el"] = json!({ "name": name, "hint": hint });
        }
        v
    }
}

/// The kinds of bundles and the person's own, each with whether it is there now. One keeps its place
/// when it changes or goes, so a `FlexKind` that names it still means it.
static KINDS: RwLock<Option<Vec<(bool, &'static FlexDef)>>> = RwLock::new(None);

fn kinds<T>(f: impl FnOnce(&[(bool, &'static FlexDef)]) -> T) -> T {
    if KINDS.read().unwrap().is_none() {
        reload_kinds();
    }
    f(KINDS.read().unwrap().as_deref().unwrap_or_default())
}

/// Reads them again, after a bundle or a kind came or went.
pub fn reload_kinds() {
    let found = crate::bundle::kinds();
    let mut all = KINDS.write().unwrap();
    let all = all.get_or_insert_with(Vec::new);
    all.iter_mut().for_each(|k| k.0 = false);
    for d in found {
        let d: &'static FlexDef = Box::leak(Box::new(d));
        match all.iter_mut().find(|k| k.1.id == d.id) {
            Some(k) => *k = (true, d),
            None => all.push((true, d)),
        }
    }
}

impl FlexKind {
    /// BrickCraft's own kinds.
    pub const ALL: [FlexKind; 7] = [FlexKind::Cable, FlexKind::Hose, FlexKind::String, FlexKind::Band, FlexKind::Ev3, FlexKind::PoweredUp, FlexKind::PowerFunctions];

    /// Every kind there is now: BrickCraft's own, then the others by name.
    pub fn all() -> Vec<FlexKind> {
        let mut own: Vec<(u16, &FlexDef)> = kinds(|k| k.iter().zip(0..).filter(|(k, _)| k.0).map(|(k, i)| (i, k.1)).collect());
        own.sort_by_key(|k| k.1.name.to_lowercase());
        FlexKind::ALL.into_iter().chain(own.into_iter().map(|k| FlexKind::Own(k.0))).collect()
    }

    /// What a bundle's or the person's own kind is.
    pub fn def(self) -> Option<&'static FlexDef> {
        let FlexKind::Own(i) = self else { return None };
        kinds(|k| k.get(i as usize).map(|k| k.1))
    }

    pub fn label(self) -> &'static str {
        match self {
            FlexKind::Cable => "Cable",
            FlexKind::Hose => "Hose",
            FlexKind::String => "String",
            FlexKind::Band => "Rubber band",
            FlexKind::Ev3 => "EV3 cable",
            FlexKind::PoweredUp => "WeDo 2.0 / SPIKE cable",
            FlexKind::PowerFunctions => "Power Functions cable",
            FlexKind::Own(_) => self.def().map_or("", |d| &d.name),
        }
    }

    /// Its name in the window's language.
    pub fn shown(self) -> &'static str {
        match self.def().and_then(|d| d.greek.as_ref()) {
            Some(g) if crate::i18n::greek() => &g.0,
            _ => crate::i18n::t(self.label()),
        }
    }

    /// The tube's radius (LDU).
    pub fn radius(self) -> f32 {
        match self {
            FlexKind::Cable => 5.0,
            FlexKind::Hose => 6.0,
            FlexKind::String => 1.2,
            FlexKind::Band => 1.6,
            FlexKind::Ev3 => 3.0,
            FlexKind::PoweredUp => 2.078,
            FlexKind::PowerFunctions => 1.75,
            FlexKind::Own(_) => self.def().map_or(2.0, |d| d.thickness * 0.5),
        }
    }

    /// Half as wide as the whole cable is between its plugs, and half as high as it lies.
    pub fn half_wide(self) -> f32 {
        let (r, d) = (self.radius(), self.radius() * std::f32::consts::FRAC_1_SQRT_2);
        match self {
            FlexKind::Ev3 => r + 5.0,
            FlexKind::PoweredUp => r + 5.0 * d,
            FlexKind::PowerFunctions => r + 3.0 * d,
            _ => self.def().map_or(r, |k| r * (k.flat + k.wires.len() as f32 - 1.0)),
        }
    }

    pub fn half_high(self) -> f32 {
        if self.def().is_some_and(|d| d.twist > 0.0) { self.half_wide() } else { self.radius() }
    }

    /// The connectors one of LEGO's cables runs between (`ConnKind::mark` names), its loose end's first.
    fn lego_ends(self) -> Option<(&'static str, &'static str)> {
        match self {
            FlexKind::Ev3 => Some(("Ev3", "Ev3")),
            FlexKind::PoweredUp => Some(("PoweredUpWire", "PoweredUpPort")),
            FlexKind::PowerFunctions => Some(("PowerFunctionsWire", "PowerFunctionsPort")),
            _ => None,
        }
    }

    /// What its two ends go to, for the assistant's list.
    pub fn json(self) -> Value {
        match (self.def(), self.lego_ends()) {
            (Some(d), _) => {
                let mut v = d.json();
                v["id"] = json!(d.id);
                v
            }
            (None, Some((a, b))) => json!({ "name": self.label(), "hint": self.hint(), "start": { "sockets": [a] }, "end": { "sockets": [b] }, "built_in": true }),
            _ => json!({ "name": self.label(), "hint": self.hint(), "built_in": true }),
        }
    }

    /// Whether it runs between sockets of its own; a flexible part that doesn't goes anywhere.
    pub fn plugged(self) -> bool {
        self.lego_ends().is_some() || self.def().is_some_and(|d| !d.ends[0].sockets.is_empty())
    }

    /// Whether one of its ends goes to a connection with this `ConnKind::mark` name.
    pub fn takes(self, mark: &str) -> bool {
        self.lego_ends().is_some_and(|e| e.0 == mark || e.1 == mark) || self.def().is_some_and(|d| d.ends.iter().any(|e| e.sockets.iter().any(|s| s == mark)))
    }

    /// Whether there is a plug at its start and at its end; a motor's own wires have none.
    fn plugs(self) -> (bool, bool) {
        match self.def() {
            Some(d) => (d.ends[0].plug.is_some(), d.ends[1].plug.is_some()),
            None => (self == FlexKind::Ev3, self.lego_ends().is_some()),
        }
    }

    /// What the Flexible tool asks for first.
    pub fn hint(self) -> &'static str {
        if let Some(d) = self.def() {
            return match &d.greek {
                Some(g) if crate::i18n::greek() => &g.1,
                _ => &d.hint,
            };
        }
        match self {
            FlexKind::Band => "Click the axle or pulley at one end (its mark), then the one at the other end.",
            FlexKind::Ev3 => "Click a socket (its mark) on the EV3 brick, a motor or a sensor, then the one at the other end.",
            FlexKind::PoweredUp => "Click the mark on the motor or sensor, then a port on the hub.",
            FlexKind::PowerFunctions => "Click the mark on the motor or receiver, then a port on a battery box, receiver, switch or another plug.",
            _ => "Click a mark where it starts, then one where it ends.",
        }
    }

    /// Whether it can run between these two connectors, and whether they are the wrong way
    /// round (a servo's or motor's cable starts at its loose end).
    pub fn check_ends(self, a: &crate::ldraw::Conn, b: &crate::ldraw::Conn) -> Result<bool, String> {
        if !self.plugged() {
            return Ok(false);
        }
        let fits = |last: bool, c: &crate::ldraw::Conn| c.kind.mark().is_some_and(|m| match (self.def(), self.lego_ends()) {
            (Some(d), _) => d.ends[last as usize].sockets.iter().any(|s| s == m),
            (None, Some((from, to))) => m == if last { to } else { from },
            _ => false,
        });
        let right = fits(false, a) && fits(true, b);
        if !right && !(fits(false, b) && fits(true, a)) {
            return Err(match self {
                FlexKind::Ev3 => "An EV3 cable runs between two EV3 or NXT sockets",
                FlexKind::PoweredUp => "A WeDo 2.0 or SPIKE cable runs from a motor or sensor to a port on a hub",
                FlexKind::PowerFunctions => "A Power Functions cable runs from a motor, receiver or switch to a port or another plug",
                _ => self.def().map_or("", |d| &d.wrong),
            }.into());
        }
        if a.pos.distance(b.pos) < 1.0 {
            return Err("That is the socket the cable starts from; pick another one".into());
        }
        Ok(!right)
    }

    /// How its part files start. A palette may hold a straight one (`bc-flex-servo-cable.dat`):
    /// picking it starts the Flexible tool instead of placing it.
    fn prefix(self) -> &'static str {
        match self {
            FlexKind::Own(_) => self.def().map_or("bc-flex-", |d| &d.prefix),
            FlexKind::Ev3 => "bc-flex-ev3-",
            FlexKind::PoweredUp => "bc-flex-powered-up-",
            FlexKind::PowerFunctions => "bc-flex-power-functions-",
            _ => "bc-flex-",
        }
    }

    /// How far from its socket the cable starts, and ends (LDU): where it comes out of its plug.
    pub fn stands_out(self) -> (f32, f32) {
        match self {
            FlexKind::Ev3 => (5.0, 5.0),
            FlexKind::PoweredUp => (0.0, 14.0),
            FlexKind::PowerFunctions => (0.0, 26.0),
            _ => self.def().map_or((0.0, 0.0), |d| (d.ends[0].sticks_out, d.ends[1].sticks_out)),
        }
    }

    fn built_in(s: &str) -> Option<FlexKind> {
        match s {
            "cable" | "wire" => Some(FlexKind::Cable),
            "hose" | "tube" => Some(FlexKind::Hose),
            "string" | "thread" | "rope" => Some(FlexKind::String),
            "band" | "rubber band" | "rubber_band" | "belt" => Some(FlexKind::Band),
            "ev3" | "ev3 cable" | "nxt" => Some(FlexKind::Ev3),
            "wedo" | "wedo 2.0" | "spike" | "powered up" | "wedo 2.0 / spike cable" => Some(FlexKind::PoweredUp),
            "power functions" | "power functions cable" => Some(FlexKind::PowerFunctions),
            _ => None,
        }
    }

    /// The kind an agent or a script names.
    pub fn parse(s: &str) -> Result<FlexKind, String> {
        let n = s.trim().to_lowercase();
        let all = FlexKind::all();
        let own = |k: &&FlexKind| k.def().is_some_and(|d| d.id == n || d.name.to_lowercase() == n || d.also.iter().any(|a| a.to_lowercase() == n));
        FlexKind::built_in(&n).or_else(|| all.iter().find(own).copied()).ok_or_else(|| {
            format!("there is no kind of flexible part called {s:?}; there are: {}. Others come with bundles (the bundles tool) or are made with the flexible_kind tool", all.iter().map(|k| k.label()).collect::<Vec<_>>().join(", "))
        })
    }
}

/// What to bend: from `a` (leaving along `da`) to `b` (arriving against `db`), with `slack`
/// (0 = as straight as the ends allow, 1 = hangs well down). A band loops round `a` and `b`
/// (centres of the axles or pulleys, `da` their axis) with radii `ra` and `rb`. A cable with
/// plugs keeps which way is up at each end (`ua`, `ub`): the side an RJ11 plug's latch is on.
/// One that `falls` hangs down from its ends and lies on the ground (`lay::lay` finds its way).
#[derive(Clone, Copy, Debug)]
pub struct FlexSpec {
    pub kind: FlexKind,
    pub a: Vec3,
    pub da: Vec3,
    pub b: Vec3,
    pub db: Vec3,
    pub slack: f32,
    pub ra: f32,
    pub rb: f32,
    pub ua: Vec3,
    pub ub: Vec3,
    pub falls: bool,
}

/// Which way is up for a plug in the socket `c` on a part placed by `m`: the part's own top, or
/// its -z side when the socket itself opens up or down, turned by the socket's quarter turns.
/// Looking the way `c` points with that side up, pin 1 (G) is on the left.
pub fn plug_up(m: &Mat4, c: &crate::ldraw::Conn) -> Vec3 {
    let up = m.transform_vector3(-Vec3::Y).normalize_or(-Vec3::Y);
    let up = if up.dot(c.axis).abs() > 0.9 { m.transform_vector3(-Vec3::Z).normalize_or(-Vec3::Z) } else { up };
    glam::Quat::from_axis_angle(c.axis.normalize_or(Vec3::X), c.lo * std::f32::consts::FRAC_PI_2) * up
}

/// The turn that lines a plug `a` up with its socket `b`: into its mouth and pin 1 to pin 1 (from
/// each one's `plug_up`; they face each other, so those are opposite), the one way round it fits.
pub fn plug_turn(a: &crate::ldraw::Conn, a_up: Vec3, b: &crate::ldraw::Conn, b_up: Vec3) -> glam::Quat {
    let frame = |d: Vec3, up: Vec3| {
        let (side, up, d) = end_frame(d, up);
        glam::Quat::from_mat3(&glam::Mat3::from_cols(-side, up, d))
    };
    frame(-b.axis, -b_up) * frame(a.axis, a_up).inverse()
}

/// Where to show (and click) a connection: `hi` behind a port's own place, which may be well in
/// front of its pins, or (below 0) at a board's edge, clear of its ring holes.
pub fn dot(c: &crate::ldraw::Conn) -> Vec3 {
    if c.kind.mark().is_some() { c.pos - c.axis * c.hi } else { c.pos }
}

/// The quarter turns `c` needs on a part that stands as made for its `plug_up` to be `up`.
pub fn quarter_turns(c: &crate::ldraw::Conn, up: Vec3) -> f32 {
    let from = plug_up(&Mat4::IDENTITY, &crate::ldraw::Conn { lo: 0.0, ..*c });
    let across = |v: Vec3| v - c.axis * v.dot(c.axis);
    let (from, up) = (across(from), across(up));
    from.cross(up).dot(c.axis).atan2(from.dot(up)) / std::f32::consts::FRAC_PI_2
}

/// A frame at a cable's end: across it, up, and out along it.
fn end_frame(d: Vec3, up: Vec3) -> (Vec3, Vec3, Vec3) {
    let d = d.normalize_or(Vec3::X);
    let side = d.cross(up).normalize_or(d.any_orthonormal_vector());
    (side, side.cross(d), d)
}

/// The centre line (a closed loop for a band: the last point joins the first).
pub fn centre_line(s: &FlexSpec) -> Vec<Vec3> {
    if s.kind == FlexKind::Band {
        return band_loop(s);
    }
    let d = s.b - s.a;
    let len = d.length().max(1.0);
    // The ends leave along their connector's axis, turned to face the other end.
    let face = |dir: Vec3, towards: Vec3| {
        let dir = dir.normalize_or_zero();
        if dir == Vec3::ZERO { towards.normalize_or(Vec3::X) } else if dir.dot(towards) < 0.0 { -dir } else { dir }
    };
    let (ta, tb) = (face(s.da, d), face(s.db, -d));
    let k = len * 0.4;
    let sag = Vec3::Y * s.slack.clamp(0.0, 2.0) * len * 0.5;
    let (p0, p1, p2, p3) = if s.kind.plugged() {
        // A plug only leaves its socket outwards, wherever the other end is. The stiff cable
        // takes up slack in a wider bend, not by hanging through the module's foot. A servo's
        // or motor's wires start at the hole in its case, with no plug there.
        let (ta, tb) = (s.da.normalize_or(d), s.db.normalize_or(-d));
        let out = s.kind.stands_out();
        let (a, b) = (s.a + ta * out.0, s.b + tb * out.1);
        let k = (a.distance(b) * (0.35 + s.slack.clamp(0.0, 2.0) * 0.5)).max(30.0);
        (a, a + ta * k, b + tb * k, b)
    } else {
        (s.a, s.a + ta * k + sag, s.b + tb * k + sag, s.b)
    };
    let n = ((len / 3.0) as usize).clamp(16, 400);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            p0 * u * u * u + p1 * 3.0 * u * u * t + p2 * 3.0 * u * t * t + p3 * t * t * t
        })
        .collect()
}

/// A belt round two circles in the plane across the axis `da`: the back of the first circle,
/// a straight run, the front of the second, and back.
fn band_loop(s: &FlexSpec) -> Vec<Vec3> {
    let n = s.da.normalize_or(Vec3::Z);
    let d = s.b - s.a;
    let d = d - n * d.dot(n);
    let l = d.length().max(1e-3);
    let u = d / l;
    let v = n.cross(u);
    let (r1, r2) = (s.ra.max(0.5), s.rb.max(0.5));
    let phi = ((r1 - r2) / l).clamp(-0.99, 0.99).asin();
    let alpha = phi.cos().atan2(phi.sin());
    let at = |c: Vec3, r: f32, ang: f32| c + (u * ang.cos() + v * ang.sin()) * r;
    let steps = |r: f32, sweep: f32| ((r * sweep / 2.0) as usize).clamp(8, 160);
    let mut out = Vec::new();
    // First circle: from alpha round the far side to 2π - alpha.
    let (s1, e1) = (alpha, std::f32::consts::TAU - alpha);
    let k1 = steps(r1, e1 - s1);
    out.extend((0..=k1).map(|i| at(s.a, r1, s1 + (e1 - s1) * i as f32 / k1 as f32)));
    // Second circle: from -alpha round the near side to alpha.
    let (s2, e2) = (-alpha, alpha);
    let k2 = steps(r2, e2 - s2);
    out.extend((0..=k2).map(|i| at(s.b, r2, s2 + (e2 - s2) * i as f32 / k2 as f32)));
    out
}

/// The loop's or line's length (LDU).
pub fn length(points: &[Vec3], closed: bool) -> f32 {
    let open: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    if closed && points.len() > 1 { open + points[0].distance(points[points.len() - 1]) } else { open }
}

/// The tube round the centre line as triangles, with frames carried along the line so it
/// doesn't twist. A hose gets ribs (a ring every 4 LDU); open ends are capped.
pub fn tube(s: &FlexSpec, pts: &[Vec3]) -> Vec<[Vec3; 3]> {
    let closed = s.kind == FlexKind::Band;
    let sides = match s.kind {
        FlexKind::String | FlexKind::Band => 6,
        FlexKind::Cable => 10,
        _ => 12,
    };
    let r0 = s.kind.radius();
    let m = pts.len();
    if m < 2 {
        return Vec::new();
    }
    let tangent = |i: usize| -> Vec3 {
        let (p, q) = if closed { (pts[(i + m - 1) % m], pts[(i + 1) % m]) } else { (pts[i.saturating_sub(1)], pts[(i + 1).min(m - 1)]) };
        (q - p).normalize_or(Vec3::X)
    };
    let mut normal = tangent(0).any_orthonormal_vector();
    let mut along = 0.0f32;
    let mut rings: Vec<Vec<Vec3>> = Vec::with_capacity(m);
    for i in 0..m {
        let t = tangent(i);
        normal = (normal - t * normal.dot(t)).normalize_or(t.any_orthonormal_vector());
        let bin = t.cross(normal);
        if i > 0 {
            along += pts[i].distance(pts[i - 1]);
        }
        let r = if s.kind == FlexKind::Hose || s.kind.def().is_some_and(|d| d.ribs) { r0 * (1.0 + 0.1 * (along / 4.0 * std::f32::consts::TAU).cos()) } else { r0 };
        rings.push((0..sides).map(|k| {
            let a = k as f32 / sides as f32 * std::f32::consts::TAU;
            pts[i] + (normal * a.cos() + bin * a.sin()) * r
        }).collect());
    }
    let mut tris = Vec::new();
    let segs = if closed { m } else { m - 1 };
    for i in 0..segs {
        let (ra, rb) = (&rings[i], &rings[(i + 1) % m]);
        for k in 0..sides {
            let k2 = (k + 1) % sides;
            tris.push([ra[k], rb[k], rb[k2]]);
            tris.push([ra[k], rb[k2], ra[k2]]);
        }
    }
    if !closed {
        for (ring, c) in [(&rings[0], pts[0]), (&rings[m - 1], pts[m - 1])] {
            for k in 0..sides {
                tris.push([c, ring[(k + 1) % sides], ring[k]]);
            }
        }
    }
    tris
}

/// A cable's coloured faces, the library's parts in it, and its own plugs: their files' lines and
/// where they go.
#[derive(Default)]
struct Shape {
    quads: Vec<(u32, [Vec3; 4])>,
    parts: Vec<(u32, Mat4, &'static str)>,
    plugs: Vec<(Mat4, &'static str)>,
}

/// The colours of a cable's loose wires, across it.
fn wires(kind: FlexKind) -> &'static [u32] {
    kind.def().map_or(&[16], |d| &d.wires)
}

/// The lines each wire follows, and the cable's side direction along them. The side turns
/// evenly from how the first end lies to how the last one does; a flat cable that falls lies flat.
fn wire_paths(s: &FlexSpec, pts: &[Vec3]) -> (Vec<Vec<Vec3>>, Vec<Vec3>) {
    let m = pts.len();
    // Wires go straight into a plug, however sharply the cable bends behind it.
    let plugs = s.kind.plugged();
    let tangent = |i: usize| (match i {
        0 if plugs => s.da,
        i if plugs && i == m - 1 => -s.db,
        _ => pts[(i + 1).min(m - 1)] - pts[i.saturating_sub(1)],
    }).normalize_or(Vec3::X);
    let mut n = end_frame(s.da, s.ua).0;
    let mut sides = Vec::with_capacity(m);
    for i in 0..m {
        let t = tangent(i);
        n = (n - t * n.dot(t)).normalize_or(t.any_orthonormal_vector());
        sides.push(n);
    }
    let (t, want) = (tangent(m - 1), end_frame(s.db, s.ub).0);
    let mut turn = n.cross(want).dot(t).atan2(n.dot(want));
    // A flat cable is the same turned over; twisted wires cross now and then.
    if wires(s.kind).len() == 1 && turn.abs() > std::f32::consts::FRAC_PI_2 {
        turn -= std::f32::consts::PI * turn.signum();
    }
    let twist = s.kind.def().map_or(0.0, |d| d.twist);
    if twist > 0.0 {
        turn += std::f32::consts::TAU * (length(pts, false) / twist).round();
    }
    if !s.falls || twist > 0.0 {
        for (i, side) in sides.iter_mut().enumerate() {
            *side = glam::Quat::from_axis_angle(tangent(i), turn * i as f32 / (m - 1) as f32) * *side;
        }
    } else {
        // Where it lies its side is level; from one such point to the next it turns evenly.
        let mut turned = vec![(0, 0.0)];
        let low = pts.iter().map(|p| p.y).fold(f32::MIN, f32::max) - s.kind.half_wide() - 2.0;
        for i in 0..m {
            let (t, clear) = (tangent(i), pts[i].distance(pts[0]).min(pts[i].distance(pts[m - 1])) > 20.0);
            if clear && (t.y.abs() < 0.35 || pts[i].y > low && t.y.abs() < 0.9) {
                let (flat, last) = (t.cross(Vec3::Y).normalize_or(sides[i]), turned[turned.len() - 1].1);
                let a = sides[i].cross(flat).dot(t).atan2(sides[i].dot(flat));
                turned.push((i, a + ((last - a) / std::f32::consts::PI).round() * std::f32::consts::PI));
            }
        }
        let (whole, last) = (if wires(s.kind).len() == 1 { std::f32::consts::PI } else { std::f32::consts::TAU }, turned[turned.len() - 1].1);
        turned.push((m - 1, turn + ((last - turn) / whole).round() * whole));
        for w in turned.windows(2) {
            for i in w[0].0 + 1..=w[1].0 {
                let part = (i - w[0].0) as f32 / (w[1].0 - w[0].0) as f32;
                sides[i] = glam::Quat::from_axis_angle(tangent(i), w[0].1 + (w[1].1 - w[0].1) * part) * sides[i];
            }
        }
    }
    let count = wires(s.kind).len();
    let snug = 2.0 * s.kind.radius();
    let pitch = s.kind.def().map_or(snug, |d| d.pitch);
    let near = |p: Vec3, plug: bool, end: Vec3| if plug { end.distance(p) } else { f32::MAX };
    let paths = (0..count).map(|k| {
        (0..m).map(|i| {
            // The wires lie side by side and spread out to the pins at a plug.
            let left = near(pts[i], s.kind.plugs().0, pts[0]).min(near(pts[i], s.kind.plugs().1, pts[m - 1]));
            let gap = snug + (pitch - snug) * (1.0 - left / 30.0).max(0.0);
            pts[i] + sides[i] * (k as f32 - (count - 1) as f32 * 0.5) * gap
        }).collect()
    }).collect();
    (paths, sides)
}

/// The middles of the round strands that fill a cable along `line`: where it really is, however flat.
pub fn strands(s: &FlexSpec, line: &[Vec3]) -> Vec<Vec<Vec3>> {
    let (paths, sides) = wire_paths(s, line);
    let r = s.kind.radius();
    // From the middle of a wire to that of its outermost strand.
    let far = s.kind.half_wide() - r * paths.len() as f32;
    let n = (far / r).ceil() as i32;
    let across = |k: i32| if n == 0 { 0.0 } else { far * k as f32 / n as f32 };
    paths.iter().flat_map(|p| (-n..=n).map(|k| p.iter().zip(&sides).map(|(p, side)| *p + *side * across(k)).collect()).collect::<Vec<_>>()).collect()
}

/// The outline of a round wire, or of a cable `flat` times as wide as it is thick: across and up.
fn round(r: f32, flat: f32) -> Vec<(f32, f32)> {
    (0..10).map(|k| (k as f32 * std::f32::consts::TAU / 10.0).sin_cos()).map(|(y, x)| (x * r * flat, y * r)).collect()
}

/// The outline of a LEGO ribbon as the library draws it: `n` round wires, each partly in the next,
/// so a quarter of each shows above and below.
fn ribbon(n: usize, r: f32) -> Vec<(f32, f32)> {
    let d = r * std::f32::consts::FRAC_1_SQRT_2;
    // Right to left over the wires' tops and the grooves between them, then back underneath.
    let top = (0..=2 * n).map(|j| ((n as f32 - j as f32) * d, if j % 2 == 1 { r } else { d }));
    let end = (n as f32 - 1.0) * d + r;
    std::iter::once((end, 0.0)).chain(top.clone()).chain([(-end, 0.0)]).chain(top.rev().map(|(x, y)| (x, -y))).collect()
}

/// A wire along `pts` with the outline `o` (across it along `sides`, and up), closed at its ends.
fn wire(out: &mut Shape, colour: u32, pts: &[Vec3], sides: &[Vec3], o: &[(f32, f32)]) {
    let (m, n) = (pts.len(), o.len());
    let ring = |i: usize| -> Vec<Vec3> {
        // At an end, the way the bend starts there, so it meets a plug's or motor's own wire squarely.
        let t = match i {
            0 if m > 2 => pts[1] * 4.0 - pts[0] * 3.0 - pts[2],
            i if m > 2 && i == m - 1 => pts[i] * 3.0 - pts[i - 1] * 4.0 + pts[i - 2],
            _ => pts[(i + 1).min(m - 1)] - pts[i.saturating_sub(1)],
        }.normalize_or(Vec3::X);
        let side = (sides[i] - t * sides[i].dot(t)).normalize_or(t.any_orthonormal_vector());
        let up = t.cross(side);
        o.iter().map(|(x, y)| pts[i] + side * *x + up * *y).collect()
    };
    let rings: Vec<_> = (0..m).map(ring).collect();
    for w in rings.windows(2) {
        for k in 0..n {
            let j = (k + 1) % n;
            out.quads.push((colour, [w[0][k], w[1][k], w[1][j], w[0][j]]));
        }
    }
    for g in [&rings[0], &rings[m - 1]] {
        for k in 1..n / 2 {
            out.quads.push((colour, [g[k - 1], g[k], g[n - 1 - k], g[(n - k) % n]]));
        }
    }
}

/// LEGO's own plug on the end of a cable that leaves its socket at `p` along `d`: the library's
/// files, their colour and where they go. EV3's sits as 933c01's own example shows it in a motor.
fn lego_plug(kind: FlexKind, p: Vec3, d: Vec3, up: Vec3) -> Option<(&'static [&'static str], u32, Mat4)> {
    let (side, up, d) = end_frame(d, up);
    let (files, colour, x, y, z, at): (&[&str], _, _, _, _, _) = match kind {
        FlexKind::Ev3 => (&["933c01.dat"], 47, -side, up, d, p - d * 9.0),
        FlexKind::PoweredUp => (&["23816.dat"], 16, -side, -up, -d, p),
        // 58124c01 without its piece of wire.
        FlexKind::PowerFunctions => (&["58124.dat", "58125a.dat"], 16, d, -up, -side, p + up * 7.0),
        _ => return None,
    };
    Some((files, colour, Mat4::from_cols(x.extend(0.0), y.extend(0.0), z.extend(0.0), at.extend(1.0))))
}

/// Everything a cable with plugs is made of.
fn cable(s: &FlexSpec, pts: &[Vec3]) -> Shape {
    let mut out = plugs(s);
    let (paths, sides) = wire_paths(s, pts);
    let r = s.kind.radius();
    let outline = match s.kind {
        // Flat above and below, 16 wide.
        FlexKind::Ev3 => round(r, 1.0).into_iter().map(|(x, y)| (x + 5.0 * x.signum(), y)).collect(),
        FlexKind::PoweredUp => ribbon(6, r),
        FlexKind::PowerFunctions => ribbon(4, r),
        _ => round(r, s.kind.def().map_or(1.0, |d| d.flat)),
    };
    for (p, c) in paths.iter().zip(wires(s.kind)) {
        wire(&mut out, *c, p, &sides, &outline);
    }
    out
}

/// A cable's plugs alone.
fn plugs(s: &FlexSpec) -> Shape {
    let mut out = Shape::default();
    for (plug, p, d, u) in [(s.kind.plugs().0, s.a, s.da, s.ua), (s.kind.plugs().1, s.b, s.db, s.ub)] {
        if let Some((files, colour, m)) = lego_plug(s.kind, p, d, u).filter(|_| plug) {
            out.parts.extend(files.iter().map(|f| (colour, m, *f)));
        }
    }
    for (i, p, d, u) in [(0, s.a, s.da, s.ua), (1, s.b, s.db, s.ub)] {
        if let Some((_, text)) = s.kind.def().and_then(|k| k.ends[i].plug.as_ref()) {
            out.plugs.push((plug_place(p, d, u), text));
        }
    }
    out
}

/// How the names of the plugs that BrickCraft made begin.
const PLUG: &str = "bc-plug-";

pub fn is_plug(name: &str) -> bool {
    name.starts_with(PLUG)
}

/// The plugs of a cable, each with a part's name, its file when no library has it, and where it goes.
pub fn plug_parts(s: &FlexSpec) -> Vec<(String, Option<&'static str>, Mat4)> {
    let shape = plugs(s);
    let own = shape.plugs.iter().map(|(m, text)| (format!("{PLUG}{:016x}.dat", hash(text.as_bytes())), Some(*text), *m));
    shape.parts.iter().map(|(_, m, name)| (name.to_string(), None, *m)).chain(own).collect()
}

/// Where a plug's file goes in a socket at `p` that opens along `d`, with `up` on top.
pub fn plug_place(p: Vec3, d: Vec3, up: Vec3) -> Mat4 {
    let (side, up, out) = end_frame(d, up);
    Mat4::from_cols(side.extend(0.0), (-up).extend(0.0), out.extend(0.0), p.extend(1.0))
}

/// An LDraw file's shape lines moved by `m`.
pub fn moved_lines(text: &str, m: &Mat4) -> String {
    let mut out = String::new();
    for l in text.lines() {
        if let crate::ldraw::Line::Part(p) = crate::ldraw::parse_line(l) {
            out += &crate::ldraw::PartLine { m: *m * p.m, orig: None, ..p }.text();
            out.push('\n');
            continue;
        }
        let t: Vec<&str> = l.split_whitespace().collect();
        let points = match t.first() { Some(&"2") => 2, Some(&"3") => 3, Some(&"4" | &"5") => 4, _ => continue };
        let v: Option<Vec<f32>> = t.get(2..2 + 3 * points).and_then(|t| t.iter().map(|v| v.parse().ok()).collect());
        let Some(v) = v else { continue };
        out += &format!("{} {}", t[0], t[1]);
        for p in v.chunks(3) {
            let q = m.transform_point3(Vec3::from_slice(p));
            out += &format!(" {:.3} {:.3} {:.3}", q.x, q.y, q.z);
        }
        out.push('\n');
    }
    out
}

/// A number that tells one content from another (FNV-1a; not against anyone who tries to fool it).
pub fn hash(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3))
}

/// The part file for a flexible part placed at `s.a` (its points are relative to it): its
/// name, its bytes and its length in studs.
pub fn part_file(s: &FlexSpec) -> (String, Vec<u8>, f32) {
    part_file_on(s, None, 0.0)
}

/// The same along another line than its own bend, with the ground at height `ground`.
pub fn part_file_on(s: &FlexSpec, way: Option<&[Vec3]>, ground: f32) -> (String, Vec<u8>, f32) {
    let closed = s.kind == FlexKind::Band;
    let bent = way.map_or_else(|| centre_line(s), <[Vec3]>::to_vec);
    let len = length(&bent, closed) / 20.0;
    let mut body = String::new();
    let mut add = |head: &str, p: &[Vec3]| {
        body.push_str(head);
        for q in p {
            let q = *q - s.a;
            body.push_str(&format!(" {:.3} {:.3} {:.3}", q.x, q.y, q.z));
        }
        body.push('\n');
    };
    if s.kind.plugged() || s.kind.def().is_some() {
        let shape = cable(s, &bent);
        if s.kind.def().is_some_and(|d| d.ribs) {
            let head = format!("3 {}", crate::ldraw::fmt_color(wires(s.kind)[0]));
            tube(s, &bent).iter().for_each(|t| add(&head, t));
        } else {
            for (c, q) in &shape.quads {
                add(&format!("4 {}", crate::ldraw::fmt_color(*c)), q);
            }
        }
        for (color, m, name) in shape.parts {
            let m = Mat4::from_translation(-s.a) * m;
            body.push_str(&crate::ldraw::PartLine { color, m, name: name.into(), orig: None, hidden: false, glow: None, glue: None, play: None }.text());
            body.push('\n');
        }
        for (m, text) in shape.plugs {
            body.push_str(&moved_lines(text, &(Mat4::from_translation(-s.a) * m)));
        }
        if s.kind.plugged() {
            // How it was bent, so it can be bent again when a module it plugs into moves.
            body.push_str(&format!("0 !BC_CABLE {}\n", asked(s)));
        }
    } else {
        for t in tube(s, &bent) {
            add("3 16", &t);
        }
    }
    // On lines of their own: BrickCraft 5.4.2 and older leave them alone and bend it by the one above.
    if let Some(way) = way {
        let fall = if s.falls { format!(" {}", ground - s.a.y) } else { String::new() };
        body.push_str(&format!("0 !BC_LAID {}{fall}\n", asked(s)));
        for p in way.chunks(8) {
            let p: Vec<String> = p.iter().map(|q| *q - s.a).map(|q| format!("{:.3} {:.3} {:.3}", q.x, q.y, q.z)).collect();
            body.push_str(&format!("0 !BC_WAY {}\n", p.join(" ")));
        }
    }
    let name = format!("{}{:016x}.dat", s.kind.prefix(), hash(body.as_bytes()));
    let desc = format!("Flexible {} {:.1} Studs", s.kind.label(), len);
    let text = format!("0 {desc}\n0 Name: {name}\n0 Author: BrickCraft\n0 !LDRAW_ORG Unofficial_Part\n0 BFC NOCERTIFY\n\n{body}");
    (name, text.into_bytes(), len)
}

/// What a flexible part was asked to do, as its file has it: its slack, then its ends from where it starts.
fn asked(s: &FlexSpec) -> String {
    let v: Vec<String> = [s.da, s.b - s.a, s.db, s.ua, s.ub].iter().map(|p| format!("{} {} {}", p.x, p.y, p.z)).collect();
    format!("{} {}", s.slack, v.join(" "))
}

/// Whether a part file is a flexible part BrickCraft made.
pub fn is_flex(name: &str) -> bool {
    name.to_lowercase().starts_with("bc-flex-")
}

/// What a flexible part weighs, by its length (`0 Flexible Hose 12.3 Studs`) and how thick it is. The box round one that
/// is bent is mostly air.
pub fn grams(name: &str, desc: &str) -> Option<f32> {
    let d = desc.strip_prefix("Flexible ").filter(|_| is_flex(name))?;
    let studs: f32 = d.strip_suffix(" Studs")?.rsplit(' ').next()?.parse().ok()?;
    let kind = FlexKind::all().into_iter().filter(|k| d.starts_with(&format!("{} ", k.label()))).max_by_key(|k| k.label().len())?;
    // (rubber and copper: 1.1 g a cubic centimetre, and a gram for its ends)
    Some(studs * 20.0 * std::f32::consts::PI * kind.radius().powi(2) * 7e-5 + if kind.plugged() { 1.0 } else { 0.0 })
}

/// Which cable with plugs a part file is (the palette's straight ones too).
pub fn cable_kind(name: &str) -> Option<FlexKind> {
    if !is_flex(name) {
        return None;
    }
    let n = name.to_lowercase();
    // One kind's id may start like another's: the longest is meant.
    FlexKind::all().into_iter().filter(|k| k.plugged() && n.starts_with(k.prefix())).max_by_key(|k| k.prefix().len())
}

/// How the part file of a cable with plugs was bent, placed by `m`.
pub fn cable_spec(name: &str, text: &str, m: &Mat4) -> Option<FlexSpec> {
    let kind = cable_kind(name)?;
    // `!BC_RJ11` is the first form: no up directions.
    let f = numbers(text, "0 !BC_CABLE ").or_else(|| numbers(text, "0 !BC_RJ11 "))?;
    (f.len() == 16 || f.len() == 10).then(|| spec_of(kind, &f, m))
}

/// The numbers on the lines of a part's file that start with `mark`.
fn numbers(text: &str, mark: &str) -> Option<Vec<f32>> {
    let f: Vec<f32> = text.lines().filter_map(|l| l.trim().strip_prefix(mark)).flat_map(str::split_whitespace).map(|v| v.parse().ok()).collect::<Option<_>>()?;
    (!f.is_empty()).then_some(f)
}

/// What `asked` wrote.
fn spec_of(kind: FlexKind, f: &[f32], m: &Mat4) -> FlexSpec {
    let v = |i: usize| f.get(i..i + 3).map_or(-Vec3::Y, Vec3::from_slice);
    let dir = |i: usize| m.transform_vector3(v(i)).normalize_or_zero();
    FlexSpec { kind, a: m.transform_point3(Vec3::ZERO), da: dir(1), b: m.transform_point3(v(4)), db: dir(7), slack: f[0], ra: 0.0, rb: 0.0, ua: dir(10), ub: dir(13), falls: false }
}

/// How a flexible part placed by `m` was laid: what was asked for, and the line it lies along. Nothing for
/// a rubber band, and for a kind that isn't there.
pub fn laid(name: &str, text: &str, m: &Mat4) -> Option<(FlexSpec, Vec<Vec3>)> {
    let kind = cable_kind(name).or_else(|| {
        // The other kinds go by their description: "0 Flexible Hose 12.3 Studs".
        let d = text.lines().find_map(|l| l.trim().strip_prefix("0 Flexible "))?;
        let k = FlexKind::all().into_iter().filter(|k| d.starts_with(&format!("{} ", k.label()))).max_by_key(|k| k.label().len())?;
        (is_flex(name) && k != FlexKind::Band).then_some(k)
    })?;
    if let (Some(f), Some(way)) = (numbers(text, "0 !BC_LAID ").filter(|f| f.len() == 16 || f.len() == 17), numbers(text, "0 !BC_WAY ").filter(|w| w.len() >= 6)) {
        let way = way.chunks_exact(3).map(|p| m.transform_point3(Vec3::from_slice(p))).collect();
        return Some((FlexSpec { falls: f.len() == 17, ..spec_of(kind, &f, m) }, way));
    }
    if kind.plugged() {
        return cable_spec(name, text, m).map(|s| (s, centre_line(&s)));
    }
    bend_of(kind, text, m)
}

/// The bend of a cable, hose or string without plugs, worked out from its faces: its file doesn't say.
fn bend_of(kind: FlexKind, text: &str, m: &Mat4) -> Option<(FlexSpec, Vec<Vec3>)> {
    // Rings of so many corners, one after the other, and a cap at each end.
    let ribs = kind.def().is_some_and(|d| d.ribs);
    let (sides, wires, quads) = match kind {
        FlexKind::String => (6, 1, false),
        FlexKind::Cable => (10, 1, false),
        FlexKind::Hose => (12, 1, false),
        _ if ribs => (12, 1, false),
        _ => (10, wires(kind).len(), true),
    };
    let faces: Vec<Vec<Vec3>> = text.lines().filter_map(|l| {
        let l = l.trim().strip_prefix(if quads { "4 " } else { "3 " })?;
        let v: Vec<f32> = l.split_whitespace().skip(1).filter_map(|v| v.parse().ok()).collect();
        Some(v.chunks_exact(3).map(Vec3::from_slice).collect())
    }).collect();
    let (ring, caps) = if quads { (sides, 8) } else { (2 * sides, 2 * sides) };
    let n = (faces.len() / wires).checked_sub(caps)? / ring;
    if n < 4 || faces.len() != wires * (n * ring + caps) || faces.iter().any(|f| f.len() < 3) {
        return None;
    }
    let at = |i: usize| (0..wires).flat_map(|w| (0..sides).map(move |k| w * (n * ring + caps) + i * ring + k * (ring / sides))).map(|f| faces[f][0]).sum::<Vec3>() / (wires * sides) as f32;
    // The last ring's corners come second in the faces of the last stretch.
    let end = (0..wires).flat_map(|w| (0..sides).map(move |k| w * (n * ring + caps) + (n - 1) * ring + k * (ring / sides))).map(|f| faces[f][1]).sum::<Vec3>() / (wires * sides) as f32;
    // A cubic curve goes through these four points, at these times: its two middle handles.
    let (i, j) = (n / 3, n - n / 3);
    let (t, u) = (i as f32 / n as f32, j as f32 / n as f32);
    let part = |t: f32| (3.0 * (1.0 - t) * (1.0 - t) * t, 3.0 * (1.0 - t) * t * t, t * t * t);
    let ((a1, b1, c1), (a2, b2, c2)) = (part(t), part(u));
    let (p, q, det) = (at(i) - end * c1, at(j) - end * c2, a1 * b2 - a2 * b1);
    let (h1, h2) = ((p * b2 - q * b1) / det, (q * a1 - p * a2) / det);
    // Each handle is the end's way out, 0.4 of the distance long, and the sag: whatever is over.
    let len = end.length().max(1.0);
    let (v, w) = (h1 / (0.4 * len), (h2 - end) / (0.4 * len));
    let sag = |v: Vec3| { let r = (1.0 - v.x * v.x - v.z * v.z).max(0.0).sqrt(); [v.y - r, v.y + r] };
    let (_, z) = sag(v).into_iter().flat_map(|a| sag(w).map(|b| ((a - b).abs() + (-a).max(0.0), (a + b) * 0.5))).min_by(|a, b| a.0.total_cmp(&b.0))?;
    let dir = |v: Vec3| m.transform_vector3(v - Vec3::Y * z).normalize_or(-Vec3::Y);
    let (da, db) = (dir(v), dir(w));
    let up = |d: Vec3| if d.y.abs() > 0.9 { -Vec3::Z } else { -Vec3::Y };
    let line = (0..n).map(at).chain([end]).map(|p| m.transform_point3(p)).collect();
    Some((FlexSpec { kind, a: m.transform_point3(Vec3::ZERO), da, b: m.transform_point3(end), db, slack: (z / 1.25).clamp(0.0, 2.0), ra: 0.0, rb: 0.0, ua: up(da), ub: up(db), falls: false }, line))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From one pin to the next (0.1 inch).
    const PITCH: f32 = 6.35;

    /// A kind of the test bundle in tests/robotic.
    fn own(id: &str) -> FlexKind {
        FlexKind::parse(id).unwrap()
    }

    fn spec(kind: FlexKind, slack: f32) -> FlexSpec {
        FlexSpec { kind, a: Vec3::ZERO, da: Vec3::X, b: Vec3::new(200.0, 0.0, 0.0), db: -Vec3::X, slack, ra: 10.0, rb: 20.0, ua: -Vec3::Y, ub: -Vec3::Y, falls: false }
    }

    #[test]
    fn a_cable_runs_from_end_to_end_and_sags_with_slack() {
        let tight = centre_line(&spec(FlexKind::Cable, 0.0));
        assert!(tight[0].distance(Vec3::ZERO) < 1e-3 && tight.last().unwrap().distance(Vec3::new(200.0, 0.0, 0.0)) < 1e-3);
        let low = |p: &[Vec3]| p.iter().map(|q| q.y).fold(f32::MIN, f32::max);
        assert!(low(&tight) < 1.0, "no slack, no sag");
        let loose = centre_line(&spec(FlexKind::Cable, 0.6));
        assert!(low(&loose) > 30.0, "slack hangs down (y down): {}", low(&loose));
        assert!(length(&loose, false) > length(&tight, false));
    }

    #[test]
    fn an_rj11_cable_leaves_its_sockets_outwards_and_remembers_its_bend() {
        // The far end lies behind the first socket: the cable still comes out of its mouth.
        let s = FlexSpec { da: -Vec3::X, db: Vec3::Z, ..spec(own("rj11"), 0.25) };
        let p = centre_line(&s);
        assert!((p[1] - p[0]).normalize().dot(-Vec3::X) > 0.9);
        let n = p.len();
        assert!((p[n - 2] - p[n - 1]).normalize().dot(Vec3::Z) > 0.9);
        let (name, bytes, _) = part_file(&s);
        assert!(is_flex(&name) && cable_kind(&name) == Some(own("rj11")) && cable_kind("bc-flex-0123.dat").is_none());
        let t = cable_spec(&name, &String::from_utf8(bytes).unwrap(), &Mat4::from_translation(Vec3::splat(5.0))).unwrap();
        assert!(t.a.distance(Vec3::splat(5.0)) < 1e-3 && t.b.distance(s.b + Vec3::splat(5.0)) < 1e-3);
        assert!(t.da.distance(s.da) < 1e-3 && t.db.distance(s.db) < 1e-3 && t.slack == s.slack);
    }

    #[test]
    fn a_plugged_cable_follows_its_module_and_undo_brings_it_back() {
        use crate::ldraw::{world_conns, Conn, Library};
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.lib.put_virtual("led.dat", b"0 led\n0 !BC_CONN Rj11 0 -26 60 0 0 1\n4 16 -30 0 -60 30 0 -60 30 0 60 -30 0 60\n".to_vec());
        ed.add_part("led.dat", Mat4::IDENTITY, 15);
        ed.add_part("led.dat", Mat4::from_translation(Vec3::new(300.0, 0.0, 0.0)), 15);
        let socks = |ed: &mut crate::editor::Editor| -> Vec<(usize, Conn)> {
            let inst: Vec<_> = ed.instances.iter().filter(|i| !is_flex(&i.name)).cloned().collect();
            inst.iter().flat_map(|i| world_conns(&mut ed.lib, i).into_iter().map(|c| (i.line, c))).collect()
        };
        let c = socks(&mut ed);
        assert_eq!(c.len(), 2);
        let s = FlexSpec { kind: own("rj11"), a: c[0].1.pos, da: c[0].1.axis, b: c[1].1.pos, db: c[1].1.axis, slack: 0.25, ra: 0.0, rb: 0.0, ua: -Vec3::Y, ub: -Vec3::Y, falls: false };
        assert!(own("rj11").check_ends(&c[0].1, &c[1].1).is_ok() && own("rj11").check_ends(&c[0].1, &c[0].1).is_err());
        let cable = ed.add_flexible(&s, 0);
        let bend = |ed: &crate::editor::Editor| {
            let p = ed.doc.part(cable).unwrap();
            (p.name.clone(), cable_spec(&p.name, &String::from_utf8(ed.lib.read_file(&p.name).unwrap()).unwrap(), &p.m).unwrap())
        };
        let before = bend(&ed).0;
        // Turned and moved: the plug follows the socket's place and direction.
        ed.push_undo();
        ed.doc.part_mut(c[1].0).unwrap().m = Mat4::from_translation(Vec3::new(400.0, -48.0, 80.0)) * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2);
        ed.changed();
        let to = socks(&mut ed)[1].1;
        let (name, now) = bend(&ed);
        assert!(name != before && now.a.distance(s.a) < 1e-2);
        assert!(now.b.distance(to.pos) < 1e-2 && now.db.distance(to.axis) < 1e-3);
        ed.undo();
        assert_eq!(bend(&ed).0, before);
        // A cable the person pulled away stays where it was put.
        ed.push_undo();
        ed.doc.part_mut(cable).unwrap().m.w_axis.x += 50.0;
        ed.changed();
        ed.push_undo();
        ed.doc.part_mut(c[1].0).unwrap().m.w_axis.x += 50.0;
        ed.changed();
        assert_eq!(bend(&ed).0, before);
    }

    #[test]
    fn a_servo_cable_goes_from_the_servo_to_an_s_port_only() {
        use crate::ldraw::{bc_conn_line, Conn};
        let c = |l: &str| -> Conn { bc_conn_line(&format!("!BC_CONN {l}"), &Mat4::IDENTITY).unwrap() };
        let (sw, sp, mw, mp) = (c("ServoWire 0 0 0 0 0 1"), c("ThreePin 0 0 90 0 -1 0"), c("MotorWire 0 0 0 0 0 1"), c("MotorPort 0 0 90 0 -1 0"));
        assert_eq!(own("servo").check_ends(&sw, &sp), Ok(false));
        assert_eq!(own("servo").check_ends(&sp, &sw), Ok(true), "clicked the other way round");
        assert_eq!(own("motor").check_ends(&mw, &mp), Ok(false));
        let sensor = c("ThreePin 0 0 200 0 -1 0");
        assert_eq!(own("3pin").check_ends(&sensor, &sp), Ok(false));
        let (screen, header, pins) = (c("I2cPins 0 0 0 0 1 0"), c("I2cPort 0 0 90 0 -1 0"), c("I2cPins 0 0 200 0 -1 0"));
        assert_eq!(own("4pin").check_ends(&screen, &header), Ok(false));
        assert_eq!(own("4pin").check_ends(&header, &screen), Ok(false), "both its ends are alike");
        assert_eq!(own("4pin").check_ends(&screen, &pins), Ok(false), "pins at both ends");
        for (k, a, b) in [(own("4pin"), screen, sp), (own("4pin"), header, header), (own("3pin"), screen, header), (own("3pin"), sensor, mp), (own("3pin"), sp, sp), (own("servo"), sw, mp), (own("motor"), mw, sp), (own("servo"), sp, sp), (own("rj11"), sw, sp)] {
            assert!(k.check_ends(&a, &b).is_err());
        }
        assert!(!sw.kind.mates(sp.kind) && !mw.kind.mates(mp.kind), "a wire never snaps a motor onto the board");
    }

    /// On every board and sensor each wire ends over its own pin: yellow at the signal pin, red in
    /// the middle, brown or black at G. A motor's plug has its ribs at the port's lock. An I2C
    /// cable has black at G, then red, yellow and white at V, SCL and SDA.
    #[test]
    fn every_wire_meets_its_own_pin() {
        let mut lib = crate::ldraw::Library::new(None);
        let turned = Mat4::from_translation(Vec3::new(70.0, -8.0, 30.0)) * Mat4::from_rotation_y(0.9);
        let slant = |x: f32| Vec3::new(x * 20f32.to_radians().sin(), 0.0, 20f32.to_radians().cos());
        // The way from the middle to the yellow pin of each 3-pin port, to a motor port's red one and
        // to an I2C connection's SDA.
        let boards: [(&str, Vec<Vec3>, Vec<Vec3>, Vec<Vec3>); 9] = [
            ("哪吒扩展板V1", vec![Vec3::Z; 4], vec![Vec3::X; 4], vec![]),
            ("wukong~2", vec![Vec3::Z; 16], vec![Vec3::Z, -Vec3::Z], vec![Vec3::X]),
            ("TPBOT", vec![-Vec3::Y; 4], vec![], vec![]),
            ("Cutebot Pro with Ports", [vec![slant(1.0); 4], vec![slant(-1.0); 4]].concat(), vec![-Vec3::Z], vec![Vec3::Z, -Vec3::X]),
            ("Octopus Line-Following Sensor", vec![Vec3::Z, -Vec3::Z], vec![], vec![]),
            ("Octopus Water Level Sensor", vec![Vec3::Z], vec![], vec![]),
            ("Sonar:bit Ultrasonic Sensor", vec![Vec3::X], vec![], vec![]),
            ("Octopus OLED Display", vec![], vec![], vec![Vec3::X]),
            ("单个舵机模型", vec![], vec![], vec![]),
        ];
        for (i, (desc, signal, red, sda)) in boards.iter().enumerate() {
            let f = format!("b{i}.dat");
            lib.put_virtual(&f, format!("0 {desc}\n3 16 0 0 0 10 0 0 0 0 10\n").into_bytes());
            let part = lib.part(&f);
            let ports = |k: &str| part.conns.iter().filter(|c| c.kind.mark() == Some(k)).copied().collect::<Vec<_>>();
            let i2c = [ports("I2cPins"), ports("I2cPort")].concat();
            for (kind, ports, to) in [(own("servo"), ports("ThreePin"), signal), (own("3pin"), ports("ThreePin"), signal), (own("motor"), ports("MotorPort"), red), (own("4pin"), i2c, sda)] {
                assert_eq!(ports.len(), to.len(), "{desc} {kind:?}");
                for (c, to) in ports.iter().zip(to) {
                    for m in [Mat4::IDENTITY, turned] {
                        let (pos, axis) = (m.transform_point3(c.pos), m.transform_vector3(c.axis));
                        let up = plug_up(&m, &crate::ldraw::Conn { axis, ..*c });
                        let last = FlexSpec { b: pos, db: axis, ub: up, ..spec(kind, 0.25) };
                        let first = FlexSpec { a: pos, da: axis, ua: up, ..spec(kind, 0.25) };
                        let mut ends: Vec<Vec<Vec3>> = vec![wire_paths(&last, &centre_line(&last)).0.iter().map(|p| *p.last().unwrap()).collect()];
                        if kind.plugs().0 {
                            ends.push(wire_paths(&first, &centre_line(&first)).0.iter().map(|p| p[0]).collect());
                        }
                        // The wires are listed from the G (or black) side to the signal (or red) one.
                        let n = wires(kind).len() as f32;
                        for (wire, k) in ends.iter().flat_map(|e| e.iter().zip(0..)) {
                            let pin = m.transform_point3(c.pos + c.axis * kind.stands_out().1 + *to * PITCH * (k as f32 - (n - 1.0) / 2.0));
                            assert!(wire.distance(pin) < 0.2, "{desc} {kind:?} wire {k}: {wire} not at {pin}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn plugs_and_wires_have_their_own_colours_and_line_up() {
        // Ends turned a quarter against each other: the ribbon twists, the wires still meet the plug.
        let s = FlexSpec { ub: Vec3::Z, ..spec(own("servo"), 0.25) };
        let has = |s: &FlexSpec, colours: &[u32]| {
            let text = String::from_utf8(part_file(s).1).unwrap();
            for c in colours {
                assert!(text.lines().any(|l| l.starts_with(&format!("4 {c} "))), "{:?} colour {c}", s.kind);
            }
            assert!(!text.contains("NaN") && !text.contains("inf"));
        };
        has(&s, &[308, 4, 191, 0]);
        let (paths, _) = wire_paths(&s, &centre_line(&s));
        let (side, _, d) = end_frame(s.db, s.ub);
        for (i, p) in paths.iter().enumerate() {
            let want = s.b + d * s.kind.stands_out().1 + side * (i as f32 - 1.0) * PITCH;
            assert!(p.last().unwrap().distance(want) < 0.2, "wire {i}");
        }
        has(&spec(own("3pin"), 0.25), &[0, 4, 14]);
        has(&spec(own("4pin"), 0.25), &[0, 4, 14, 15]);
        has(&spec(own("motor"), 0.25), &[4, 0, 78]);
        has(&spec(own("rj11"), 0.25), &[16, 47, 1, 2, 14, 0, 82]);
    }

    /// A plug's file says x to the right, y down and z out of the socket, however that lies.
    #[test]
    fn a_plug_goes_into_its_socket_the_way_its_file_says() {
        let v = serde_json::json!({ "name": "Test", "start": { "sockets": ["Any"], "plug": "p.dat", "sticks_out": 3 } });
        let d = FlexDef::read("test", &v, &|f| (f == "p.dat").then(|| "0 Plug\n2 24 0 0 0 1 2 3\n1 4 1 2 3 1 0 0 0 1 0 0 0 1 3001.dat\n".into())).unwrap();
        assert_eq!(d.ends[0], d.ends[1], "both ends are alike when only the first is given");
        // A socket that opens to +x with up on +z: right of it (seen from the front) is d x up.
        let m = plug_place(Vec3::new(10.0, 0.0, 0.0), Vec3::X, Vec3::Z);
        assert_eq!(moved_lines(&d.ends[0].plug.as_ref().unwrap().1, &m), "2 24 10.000 0.000 0.000 13.000 -1.000 -2.000\n1 4 13 -1 -2 0 0 1 -1 0 0 0 -1 0 3001.dat\n");
        for bad in ["", "Robot", "ev3", "a b", "-x"] {
            assert!(FlexDef::check_id(bad).is_err(), "{bad:?}");
        }
        assert!(FlexKind::parse("rj12").unwrap_err().contains("RJ11 cable"), "it names the kinds there are");
    }

    /// The pieces LEGO's electric parts are built from, as far as a cable needs them.
    fn lego_pieces(lib: &mut crate::ldraw::Library) {
        let stud = |x: i32, z: i32| format!("1 16 {x} 0 {z} 1 0 0 0 1 0 0 0 1 stud.dat\n");
        let bodies = [
            ("s/58124s01.dat", stud(-10, -10) + &stud(-10, 10)),
            ("58124.dat", "1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\58124s01.dat\n".into()),
            ("58125a.dat", "1 16 0 16 0 1 0 0 0 1 0 0 0 1 stud4.dat\n4 16 -20 16 -20 20 16 -20 20 16 20 -20 16 20\n".into()),
            ("23816.dat", "1 256 0 0 -14 0 0 -1 -1 0 0 0 20 0 s\\23816s01.dat\n".into()),
        ];
        let plain = ["stud.dat", "stud4.dat", "s/58124s03.dat", "s/23816s01.dat", "u9320.dat", "23807.dat", "s/54732bs01.dat", "54732.dat", "933c01.dat"];
        for (n, body) in bodies.into_iter().chain(plain.map(|n| (n, String::new()))) {
            lib.put_virtual(n, format!("0 {n}\n3 16 0 0 0 1 0 0 0 0 1\n{body}").into_bytes());
        }
    }

    /// Where each plug goes in the piece that is its socket, worked out from the library's shapes
    /// (54732's is 933c01's own example with the NXT motor), however the piece sits in its part and
    /// the part in the model; and where the cable starts, which way, and what lies across it.
    #[test]
    fn lego_plugs_sit_in_their_sockets() {
        use crate::ldraw::{parse_line, Conn, Library, Line, PartLine};
        let mut lib = Library::new(None);
        lego_pieces(&mut lib);
        let v = Vec3::new;
        let rows = [
            ("s\\58124s01.dat", FlexKind::PowerFunctions, "58124.dat", "0 -16 0 1 0 0 0 1 0 0 0 1", v(26.0, -9.0, 0.0), Vec3::X, Vec3::Z),
            ("u9320.dat", FlexKind::PoweredUp, "23816.dat", "0 0 0 1 0 0 0 1 0 0 0 1", v(0.0, 0.0, -14.0), -Vec3::Z, Vec3::X),
            ("23807.dat", FlexKind::PoweredUp, "23816.dat", "0 0 0 1 0 0 0 1 0 0 0 1", v(0.0, 0.0, -14.0), -Vec3::Z, Vec3::X),
            ("54732.dat", FlexKind::Ev3, "933c01.dat", "0 13 -9 -1 0 0 0 1 0 0 0 -1", v(0.0, 13.0, -23.0), -Vec3::Z, Vec3::X),
            ("s\\54732bs01.dat", FlexKind::Ev3, "933c01.dat", "0 -17 9 1 0 0 0 -1 0 0 0 -1", v(0.0, -17.0, -5.0), -Vec3::Z, Vec3::X),
        ];
        let turned = Mat4::from_translation(v(70.0, -8.0, 30.0)) * Mat4::from_rotation_y(0.9) * Mat4::from_rotation_x(0.4);
        let on_end = Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
        for (piece, kind, file, seat, start, way, across) in rows {
            let Line::Part(seat) = parse_line(&format!("1 16 {seat} {file}")) else { panic!() };
            for (i, inner) in [Mat4::IDENTITY, on_end, turned].into_iter().enumerate() {
                let hub = format!("hub{i}.dat");
                let line = PartLine { color: 16, m: inner, name: piece.into(), orig: None, hidden: false, glow: None, glue: None, play: None }.text();
                lib.put_virtual(&hub, format!("0 Hub\n{line}\n").into_bytes());
                let conns = lib.part(&hub).conns.clone();
                let c = *conns.iter().find(|c| c.kind.wire_end() == kind.lego_ends().map(|e| e.1)).expect(piece);
                assert_eq!(conns.len(), if kind == FlexKind::PowerFunctions { 3 } else { 1 }, "{piece} keeps its studs");
                for outer in [Mat4::IDENTITY, turned] {
                    let m = outer * inner;
                    let c = Conn { pos: outer.transform_point3(c.pos), axis: outer.transform_vector3(c.axis), ..c };
                    let s = FlexSpec { b: c.pos, db: c.axis, ub: plug_up(&outer, &c), ..spec(kind, 0.25) };
                    let (_, got, _) = cable(&s, &centre_line(&s)).parts.into_iter().rev().find(|p| p.2 == file).unwrap();
                    assert!(got.abs_diff_eq(m * seat.m, 0.01), "{piece} {i}: {got}, not {}", m * seat.m);
                    let (line, sides) = (centre_line(&s), wire_paths(&s, &centre_line(&s)).1);
                    let n = line.len() - 1;
                    assert!(line[n].distance(m.transform_point3(start)) < 0.01, "{piece} {i}: starts at {}", line[n]);
                    assert!((line[n - 1] - line[n]).normalize().dot(m.transform_vector3(way)) > 0.95, "{piece} {i}");
                    assert!(sides[n].dot(m.transform_vector3(across)).abs() > 0.999, "{piece} {i}: the ribbon lies across the plug");
                }
            }
        }
    }

    /// The ribbon goes on flat from the motor's own short wire, in its colour. The train motor's is
    /// drawn in two pieces where it bends: only the last one is loose.
    #[test]
    fn a_lego_cable_goes_on_from_the_motors_own_wire() {
        use crate::ldraw::Library;
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        lego_pieces(&mut ed.lib);
        ed.lib.put_virtual("train.dat", b"0 Train Motor\n1 256 0 5.5 53 0 0 -1 0.71 4.24 0 0.71 -4.24 0 s\\58124s03.dat\n1 256 0 5.5 60 0 0 -1 1 0 0 0 -8 0 s\\58124s03.dat\n".to_vec());
        let c = ed.lib.part("train.dat").conns.clone();
        assert!(c.len() == 1 && c[0].pos.distance(Vec3::new(0.0, 5.5, 60.0)) < 1e-3 && c[0].axis.distance(Vec3::Z) < 1e-3, "{c:?}");
        ed.lib.put_virtual("motor.dat", b"0 Motor\n4 16 -20 0 60 20 0 60 20 0 0 -20 0 0\n1 511 0 0 64 0 0 1 -1 0 0 0 -8 0 s\\23816s01.dat\n".to_vec());
        ed.lib.put_virtual("hub.dat", b"0 Hub\n1 71 0 0 0 1 0 0 0 1 0 0 0 1 u9320.dat\n".to_vec());
        let m = Mat4::from_translation(Vec3::new(10.0, -30.0, 5.0)) * Mat4::from_rotation_z(0.7);
        let (motor, hub) = (ed.add_part("motor.dat", m, 15), ed.add_part("hub.dat", Mat4::from_translation(Vec3::X * 300.0), 15));
        let end = |ed: &mut crate::editor::Editor, line: usize| {
            let i = ed.instances.iter().find(|i| i.line == line).cloned().unwrap();
            (line, crate::ldraw::world_conns(&mut ed.lib, &i)[0])
        };
        let (a, b) = (end(&mut ed, motor), end(&mut ed, hub));
        let s = ed.flex_spec(FlexKind::PoweredUp, b, a, 0.25).expect("clicked the other way round");
        assert!(s.a.distance(m.transform_point3(Vec3::Z * 64.0)) < 1e-3 && s.da.distance(Vec3::Z) < 1e-3);
        assert!(wire_paths(&s, &centre_line(&s)).1[0].dot(m.transform_vector3(Vec3::X)).abs() > 0.999, "as flat as the motor's own wire");
        ed.cur_color = 4;
        assert_eq!(ed.flex_color(&s), 511);
        assert_eq!(ed.flex_color(&FlexSpec { kind: FlexKind::Ev3, ..s }), 0);
        assert_eq!(ed.flex_color(&FlexSpec { kind: own("rj11"), ..s }), 4);
        let cable = ed.add_flexible(&s, 511);
        let name = ed.doc.part(cable).unwrap().name.clone();
        assert!(ed.lib.part(&name).conns.is_empty(), "no other cable starts at its plug");
        for k in [FlexKind::Ev3, FlexKind::PowerFunctions, own("servo")] {
            assert!(ed.flex_spec(k, a, b, 0.25).is_err(), "{k:?}");
        }
        assert!(ed.flex_spec(FlexKind::PoweredUp, a, a, 0.25).is_err(), "not from a motor to a motor");
    }

    /// Power Functions plugs stack: a cable's plug has a port on top (and its two studs, and no
    /// other connection). When the battery box moves, both cables follow; undo brings them back.
    #[test]
    fn power_functions_plugs_stack_and_follow_the_battery_box() {
        use crate::editor::Editor;
        use crate::ldraw::{world_conns, Conn, ConnKind, Library};
        let mut ed = Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        lego_pieces(&mut ed.lib);
        ed.lib.put_virtual("box.dat", b"0 Box\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\58124s01.dat\n".to_vec());
        ed.lib.put_virtual("motor.dat", b"0 Motor\n1 0 0 0 0 0 0 1 -1 0 0 0 -8 0 s\\58124s03.dat\n".to_vec());
        let conns = |ed: &mut Editor, line: usize| -> Vec<Conn> {
            let i = ed.instances.iter().find(|i| i.line == line).cloned().unwrap();
            world_conns(&mut ed.lib, &i)
        };
        let port = |ed: &mut Editor, line: usize| conns(ed, line).into_iter().find(|c| c.kind.wire_end() == Some("PowerFunctionsPort")).unwrap();
        let run = |ed: &mut Editor, motor: usize, to: usize| {
            let (a, b) = (conns(ed, motor)[0], port(ed, to));
            let s = ed.flex_spec(FlexKind::PowerFunctions, (motor, a), (to, b), 0.25).unwrap();
            ed.add_flexible(&s, 0)
        };
        let on = ed.add_part("box.dat", Mat4::IDENTITY, 15);
        let motors = [0.0, 100.0].map(|z| ed.add_part("motor.dat", Mat4::from_translation(Vec3::new(200.0, 40.0, z)), 15));
        let first = run(&mut ed, motors[0], on);
        let second = run(&mut ed, motors[1], first);
        for (cable, y) in [(first, -25.0), (second, -41.0)] {
            assert!(port(&mut ed, cable).pos.distance(Vec3::Y * y) < 1e-2, "each plug is 16 tall");
            let c = conns(&mut ed, cable);
            assert!(c.len() == 3 && c.iter().filter(|c| c.kind == ConnKind::Stud).count() == 2, "{c:?}");
        }
        let names = |ed: &Editor| [first, second].map(|l| ed.doc.part(l).unwrap().name.clone());
        let before = names(&ed);
        let m = Mat4::from_translation(Vec3::new(-40.0, -24.0, 60.0)) * Mat4::from_rotation_y(0.8);
        ed.push_undo();
        ed.doc.part_mut(on).unwrap().m = m;
        ed.changed();
        for (cable, y) in [(first, -25.0), (second, -41.0)] {
            assert!(port(&mut ed, cable).pos.distance(m.transform_point3(Vec3::Y * y)) < 1e-2, "{:?}", port(&mut ed, cable));
        }
        ed.undo();
        assert_eq!(names(&ed), before);
    }

    /// Writes the straight cables a palette shows: `BC_CABLES=<folder> cargo test palette_cables -- --ignored`.
    #[test]
    #[ignore]
    fn palette_cables() {
        let to = std::path::PathBuf::from(std::env::var("BC_CABLES").unwrap());
        for (k, n, end, cm) in [(own("rj11"), "RJ11 Cable", "", 20.0), (own("rj11"), "RJ11 Cable 40 cm", "-400", 40.0), (own("servo"), "Servo Cable", "", 20.0), (own("motor"), "DC Motor Cable", "", 20.0), (own("3pin"), "3-Pin Cable", "", 20.0), (own("4pin"), "4-Pin I2C Cable", "", 20.0)] {
            // Their far plug lies the other way up, so the wires run straight.
            let ub = if k == own("3pin") || k == own("4pin") { Vec3::Y } else { -Vec3::Y };
            let s = FlexSpec { da: Vec3::Z, b: Vec3::Z * cm * 25.0, db: -Vec3::Z, ub, ..spec(k, 0.0) };
            let (name, bytes, _) = part_file(&s);
            let stem = format!("{}cable{end}", k.prefix());
            let text = String::from_utf8(bytes).unwrap().replace(&name, &format!("{stem}.dat"));
            let (_, rest) = text.split_once('\n').unwrap();
            std::fs::write(to.join(format!("{stem}.dat")), format!("0 {n}\n{rest}").replace('\n', "\r\n")).unwrap();
        }
    }

    /// A hose in an older model says nothing about how it was bent: its faces do.
    #[test]
    fn a_hoses_bend_is_read_from_its_faces() {
        let m = Mat4::from_translation(Vec3::new(5.0, -7.0, 9.0));
        for kind in [FlexKind::Cable, FlexKind::Hose, FlexKind::String] {
            for (da, db, slack) in [(-Vec3::Y, -Vec3::Y, 0.25), (Vec3::X, Vec3::new(-0.6, -0.8, 0.0), 0.0), (Vec3::new(0.0, 0.6, 0.8), -Vec3::X, 0.7)] {
                let s = FlexSpec { da, db, b: Vec3::new(180.0, 40.0, -30.0), ..spec(kind, slack) };
                let (name, bytes, _) = part_file(&s);
                let (t, line) = laid(&name, &String::from_utf8(bytes).unwrap(), &m).unwrap();
                assert!(t.kind == kind && (t.slack - slack).abs() < 0.01 && !t.falls, "{kind:?} {slack}: {t:?}");
                assert!(t.a.distance(Vec3::new(5.0, -7.0, 9.0)) < 0.01 && t.b.distance(Vec3::new(185.0, 33.0, -21.0)) < 0.01);
                assert!(t.da.dot(da).abs() > 0.999 && t.db.dot(db).abs() > 0.999, "{kind:?} {slack}: {t:?}");
                assert!(line.iter().zip(centre_line(&s)).all(|(p, q)| p.distance(m.transform_point3(q)) < 0.01));
            }
        }
        let band = part_file(&FlexSpec { da: Vec3::Z, ..spec(FlexKind::Band, 0.0) });
        assert!(laid(&band.0, &String::from_utf8(band.1).unwrap(), &m).is_none(), "a rubber band goes round its pulleys");
    }

    #[test]
    fn a_band_loops_round_both_pulleys() {
        let s = FlexSpec { da: Vec3::Z, ..spec(FlexKind::Band, 0.0) };
        let p = centre_line(&s);
        // Every point lies on one of the circles or the straight runs between them.
        assert!(p.iter().all(|q| q.z.abs() < 1e-3));
        let near_a = p.iter().filter(|q| (q.distance(s.a) - 10.0).abs() < 0.1).count();
        let near_b = p.iter().filter(|q| (q.distance(s.b) - 20.0).abs() < 0.1).count();
        assert!(near_a > 5 && near_b > 5);
        // Two straight runs (about 200 each) plus the arcs.
        let l = length(&p, true);
        assert!(l > 400.0 && l < 520.0, "{l}");
    }

    #[test]
    fn the_part_file_is_ldraw_and_named_by_its_shape() {
        let (name, bytes, len) = part_file(&spec(FlexKind::Hose, 0.3));
        let text = String::from_utf8(bytes).unwrap();
        assert!(is_flex(&name) && text.starts_with("0 Flexible Hose"));
        assert!(text.lines().filter(|l| l.starts_with("3 16 ")).count() > 100);
        assert!(len > 10.0);
        assert_eq!(part_file(&spec(FlexKind::Hose, 0.3)).0, name, "the same shape gets the same name");
        assert_ne!(part_file(&spec(FlexKind::Hose, 0.5)).0, name);
    }
}
