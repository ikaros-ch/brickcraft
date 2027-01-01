//! LDraw documents (exact round-trip), the parts library, geometry flattening and
//! connection points derived from LDraw primitives. Line parsing is done by `weldr`.

use crate::lamp::{Lamp, Lights, Lit, PartLamp};
use crate::meshsimplify::ray_tri;
use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// ---------------------------------------------------------------- document

#[derive(Clone, Debug)]
pub struct PartLine {
    pub color: u32,
    pub m: Mat4,
    pub name: String,
    /// Original text; written back verbatim while the part is untouched.
    pub orig: Option<String>,
    /// Hidden in the editor only (never written to files); travels with the line through
    /// edits and undo.
    pub hidden: bool,
    /// Gives off light (right-click > Emit Light): shown bright in the build view and lighting
    /// its surroundings in the photo-real render. Saved as a `0 !BRICKCRAFT LIGHT` line before
    /// the part, which other programs read as a comment.
    pub glow: Option<Arc<Lights>>,
    /// Which parts of the same model it is glued to: those with the same number (`glue.rs`).
    pub glue: Option<u32>,
    /// What drives its motors in Play, as it is written there (`play/keys.rs`).
    pub play: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    pub color: [u8; 3],
    /// How bright: 1 a soft glow, 10 a strong lamp.
    pub strength: f32,
}

impl Glow {
    pub fn meta(&self) -> String {
        format!("0 !BRICKCRAFT LIGHT {} {} {} {}", self.color[0], self.color[1], self.color[2], fmt_num(self.strength))
    }

    pub fn parse(raw: &str) -> Option<Glow> {
        let t: Vec<&str> = raw.split_whitespace().collect();
        if t.len() == 7 && t[0] == "0" && t[1] == "!BRICKCRAFT" && t[2] == "LIGHT" {
            Some(Glow { color: [t[3].parse().ok()?, t[4].parse().ok()?, t[5].parse().ok()?], strength: t[6].parse().ok()? })
        } else {
            None
        }
    }
}

#[derive(Clone, Debug)]
pub enum Line {
    Part(PartLine),
    Raw(String),
}

#[derive(Clone, Debug, Default)]
pub struct Document {
    pub lines: Vec<Line>,
    pub bom: bool,
    pub crlf: bool,
    pub final_eol: bool,
    pub latin1: bool,
}

/// A submodel = a range of lines (one `0 FILE` section, or the whole file).
#[derive(Clone, Debug)]
pub struct SubModel {
    pub name: String,
    pub start: usize,
    pub end: usize,
}

fn mat_from_weldr(r: &weldr::SubFileRefCmd) -> Mat4 {
    Mat4::from_cols(
        Vec4::new(r.row0.x, r.row1.x, r.row2.x, 0.0),
        Vec4::new(r.row0.y, r.row1.y, r.row2.y, 0.0),
        Vec4::new(r.row0.z, r.row1.z, r.row2.z, 0.0),
        Vec4::new(r.pos.x, r.pos.y, r.pos.z, 1.0),
    )
}

pub fn v3(v: &weldr::Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

pub fn parse_color(tok: &str) -> Option<u32> {
    if let Some(h) = tok.strip_prefix("0x").or_else(|| tok.strip_prefix("0X")) {
        u32::from_str_radix(h, 16).ok()
    } else if let Some(h) = tok.strip_prefix('#') {
        u32::from_str_radix(h, 16).ok()
    } else {
        tok.parse().ok()
    }
}

/// Text after the first `n` whitespace-separated tokens (file names may contain spaces).
fn rest_after_tokens(s: &str, n: usize) -> &str {
    let mut rest = s.trim_start();
    for _ in 0..n {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        rest = rest[end..].trim_start();
    }
    rest
}

/// Stand-in for '_' in sub-file names while weldr parses them (see `Library::commands`).
const UNDERSCORE: &str = "-x5f-";

pub fn parse_line(s: &str) -> Line {
    let t = s.trim();
    let toks: Vec<&str> = t.split_whitespace().collect();
    if toks.len() >= 15 && toks[0] == "1" {
        let name = rest_after_tokens(t, 14).to_string();
        // weldr parses the numbers; colour codes like 0x2RRGGBB and file names with
        // spaces/underscores are outside its grammar, so they are swapped for safe tokens.
        let probe = format!("1 16 {} x.dat\n", toks[2..14].join(" "));
        if let (Some(color), Ok(cmds)) = (parse_color(toks[1]), weldr::parse_raw(probe.as_bytes())) {
            if let Some(weldr::Command::SubFileRef(r)) = cmds.first() {
                return Line::Part(PartLine { color, m: mat_from_weldr(r), name, orig: Some(s.to_string()), hidden: false, glow: None, glue: None, play: None });
            }
        }
    }
    Line::Raw(s.to_string())
}

pub fn fmt_num(v: f32) -> String {
    let r = (v as f64 * 1e6).round() / 1e6;
    if r == 0.0 {
        return "0".into();
    }
    let mut s = format!("{r:.6}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

pub fn fmt_color(c: u32) -> String {
    if c >= 0x0200_0000 { format!("0x{c:07X}") } else { c.to_string() }
}

impl PartLine {
    pub fn text(&self) -> String {
        if let Some(o) = &self.orig {
            return o.clone();
        }
        let m = &self.m;
        let nums = [
            m.w_axis.x, m.w_axis.y, m.w_axis.z,
            m.x_axis.x, m.y_axis.x, m.z_axis.x,
            m.x_axis.y, m.y_axis.y, m.z_axis.y,
            m.x_axis.z, m.y_axis.z, m.z_axis.z,
        ];
        let nums: Vec<String> = nums.iter().map(|v| fmt_num(*v)).collect();
        format!("1 {} {} {}", fmt_color(self.color), nums.join(" "), self.name)
    }
}

pub fn is_step(raw: &str) -> bool {
    let mut it = raw.split_whitespace();
    it.next() == Some("0") && matches!(it.next(), Some("STEP") | Some("ROTSTEP"))
}

fn meta_file_name(raw: &str) -> Option<String> {
    let t = raw.trim();
    let mut it = t.split_whitespace();
    if it.next() == Some("0") && it.next() == Some("FILE") {
        return Some(rest_after_tokens(t, 2).to_string());
    }
    None
}

pub fn norm_name(n: &str) -> String {
    n.trim().replace('\\', "/").to_lowercase()
}

impl Document {
    pub fn parse(bytes: &[u8]) -> Document {
        let (bom, body) = match bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
            Some(b) => (true, b),
            None => (false, bytes),
        };
        // Older LDraw files are often Latin-1; decode byte-for-char so they write back exactly.
        let (text, latin1) = match std::str::from_utf8(body) {
            Ok(t) => (t.to_string(), false),
            Err(_) => (body.iter().map(|&b| b as char).collect::<String>(), true),
        };
        let lf = text.matches('\n').count();
        let crlf_n = text.matches("\r\n").count();
        // Mixed line endings: keep each '\r' inside its line so nothing changes on save.
        let crlf = crlf_n > 0 && crlf_n == lf;
        let final_eol = text.ends_with('\n');
        let mut lines: Vec<Line> = Vec::new();
        let mut parts: Vec<&str> = text.split('\n').collect();
        if final_eol {
            parts.pop();
        }
        // Light lines belong to the part right after them, and so do a glue line before these and first of all
        // the note on what drives a motor (`play/keys.rs`).
        let mut held: Vec<&str> = Vec::new();
        fn note<'a>(held: &[&'a str]) -> Option<&'a str> {
            held.first().and_then(|l| l.strip_prefix(crate::play::keys::MOTOR))
        }
        let plain = |held: &mut Vec<&str>, lines: &mut Vec<Line>| lines.extend(held.drain(..).map(|l| Line::Raw(l.to_string())));
        for l in parts {
            let l = if crlf { l.strip_suffix('\r').unwrap_or(l) } else { l };
            if l.starts_with(crate::play::keys::MOTOR) {
                plain(&mut held, &mut lines);
                held.push(l);
                continue;
            }
            if crate::glue::parse(l).is_some() {
                if held.len() > note(&held).is_some() as usize {
                    plain(&mut held, &mut lines);
                }
                held.push(l);
                continue;
            }
            let whole = Glow::parse(l).is_some();
            if whole || Lit::parse(l).is_some() {
                // The whole part's light is the last of them.
                if held.last().is_some_and(|h| Glow::parse(h).is_some()) {
                    plain(&mut held, &mut lines);
                }
                held.push(l);
                continue;
            }
            let mut line = parse_line(l);
            match &mut line {
                Line::Part(p) => {
                    p.play = note(&held).map(str::to_string);
                    held.drain(..p.play.is_some() as usize);
                    p.glue = held.first().and_then(|h| crate::glue::parse(h));
                    p.glow = Lights::read(&held.split_off(p.glue.is_some() as usize));
                    held.clear();
                }
                Line::Raw(_) => plain(&mut held, &mut lines),
            }
            lines.push(line);
        }
        plain(&mut held, &mut lines);
        Document { lines, bom, crlf, final_eol, latin1 }
    }

    pub fn serialize(&self) -> Vec<u8> {
        let eol = if self.crlf { "\r\n" } else { "\n" };
        let mut s = String::new();
        for (i, l) in self.lines.iter().enumerate() {
            if i > 0 {
                s.push_str(eol);
            }
            match l {
                Line::Part(p) => {
                    let note = p.play.as_ref().map(|n| format!("{}{n}", crate::play::keys::MOTOR));
                    for l in note.into_iter().chain(p.glue.map(crate::glue::meta)).chain(p.glow.iter().flat_map(|g| g.lines())) {
                        s.push_str(&l);
                        s.push_str(eol);
                    }
                    s.push_str(&p.text())
                }
                Line::Raw(r) => s.push_str(r),
            }
        }
        if self.final_eol {
            s.push_str(eol);
        }
        let mut out = Vec::new();
        if self.bom {
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        }
        if self.latin1 {
            out.extend(s.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }));
        } else {
            out.extend_from_slice(s.as_bytes());
        }
        out
    }

    pub fn new_empty(name: &str) -> Document {
        let mut d = Document { crlf: true, final_eol: true, ..Default::default() };
        d.lines.push(Line::Raw(format!("0 {name}")));
        d.lines.push(Line::Raw(format!("0 Name: {name}.ldr")));
        d.lines.push(Line::Raw("0 Author: ".into()));
        d
    }

    pub fn submodels(&self) -> Vec<SubModel> {
        let mut out: Vec<SubModel> = Vec::new();
        for (i, l) in self.lines.iter().enumerate() {
            if let Line::Raw(r) = l {
                if let Some(n) = meta_file_name(r) {
                    if let Some(last) = out.last_mut() {
                        last.end = i;
                    } else if i > 0 && self.lines[..i].iter().any(|l| matches!(l, Line::Part(_))) {
                        out.push(SubModel { name: String::new(), start: 0, end: i });
                    }
                    out.push(SubModel { name: n, start: i, end: self.lines.len() });
                }
            }
        }
        if out.is_empty() {
            out.push(SubModel { name: String::new(), start: 0, end: self.lines.len() });
        }
        out
    }

    pub fn find_submodel(&self, name: &str) -> Option<SubModel> {
        let n = norm_name(name);
        self.submodels().into_iter().find(|s| !s.name.is_empty() && norm_name(&s.name) == n)
    }

    /// (line index, step) of every part line in a submodel.
    pub fn parts_with_steps(&self, sm: &SubModel) -> Vec<(usize, usize)> {
        let mut step = 0;
        let mut out = Vec::new();
        for i in sm.start..sm.end {
            match &self.lines[i] {
                Line::Raw(r) if is_step(r) => step += 1,
                Line::Part(_) => out.push((i, step)),
                _ => {}
            }
        }
        out
    }

    /// Steps that hold parts (a trailing STEP closes the last step, it doesn't open one).
    pub fn step_count(&self, sm: &SubModel) -> usize {
        self.parts_with_steps(sm).last().map(|p| p.1 + 1).unwrap_or(1)
    }

    fn step_lines(&self, sm: &SubModel) -> usize {
        self.lines[sm.start..sm.end].iter().filter(|l| matches!(l, Line::Raw(r) if is_step(r))).count()
    }

    /// Insert a part into `step` (adding STEP lines if that step doesn't exist yet).
    /// Returns the new line index; later line indices shift by the returned count.
    pub fn insert_part(&mut self, sm: &SubModel, step: usize, p: PartLine) -> (usize, usize) {
        let have = self.step_lines(sm);
        if have < step {
            let at = self.insert_index(sm, usize::MAX);
            let add = step - have;
            for k in 0..add {
                self.lines.insert(at + k, Line::Raw("0 STEP".into()));
            }
            self.lines.insert(at + add, Line::Part(p));
            (at + add, add + 1)
        } else {
            let at = self.insert_index(sm, step);
            self.lines.insert(at, Line::Part(p));
            (at, 1)
        }
    }

    /// Where a new part for `step` goes: just before the STEP line that closes it.
    pub fn insert_index(&self, sm: &SubModel, step: usize) -> usize {
        let mut s = 0;
        for i in sm.start..sm.end {
            if let Line::Raw(r) = &self.lines[i] {
                if is_step(r) {
                    if s == step {
                        return i;
                    }
                    s += 1;
                }
            }
        }
        let mut i = sm.end;
        while i > sm.start {
            match &self.lines[i - 1] {
                Line::Raw(r) if r.trim().is_empty() || r.trim() == "0 NOFILE" => i -= 1,
                _ => break,
            }
        }
        i
    }

    pub fn part(&self, i: usize) -> Option<&PartLine> {
        match self.lines.get(i) {
            Some(Line::Part(p)) => Some(p),
            _ => None,
        }
    }

    pub fn part_mut(&mut self, i: usize) -> Option<&mut PartLine> {
        match self.lines.get_mut(i) {
            Some(Line::Part(p)) => {
                p.orig = None;
                Some(p)
            }
            _ => None,
        }
    }
}

// ---------------------------------------------------------------- colours

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Colour {
    pub rgba: [u8; 4],
    pub edge: [u8; 3],
}

#[derive(Clone, PartialEq)]
pub struct ColourTable {
    pub map: HashMap<u32, (String, Colour)>,
}

const BUILTIN_COLOURS: &[(u32, &str, u32, u8)] = &[
    (0, "Black", 0x1B2A34, 255), (1, "Blue", 0x1E5AA8, 255), (2, "Green", 0x00852B, 255),
    (3, "Dark Turquoise", 0x069D9F, 255), (4, "Red", 0xB40000, 255), (5, "Dark Pink", 0xD3359D, 255),
    (6, "Brown", 0x543324, 255), (7, "Light Grey", 0x8A928D, 255), (8, "Dark Grey", 0x545955, 255),
    (9, "Light Blue", 0x97CBD9, 255), (10, "Bright Green", 0x58AB41, 255), (11, "Light Turquoise", 0x00AAA4, 255),
    (12, "Salmon", 0xF06D61, 255), (13, "Pink", 0xF6A9BB, 255), (14, "Yellow", 0xFAC80A, 255),
    (15, "White", 0xF4F4F4, 255), (17, "Light Green", 0xADD9A8, 255), (18, "Light Yellow", 0xFFD67F, 255),
    (19, "Tan", 0xD7BA8C, 255), (22, "Purple", 0x81007B, 255), (25, "Orange", 0xD67923, 255),
    (26, "Magenta", 0x901F76, 255), (27, "Lime", 0xA5CA18, 255), (28, "Dark Tan", 0x897D62, 255),
    (70, "Reddish Brown", 0x5F3109, 255), (71, "Light Bluish Grey", 0xA0A5A9, 255),
    (72, "Dark Bluish Grey", 0x6C6E68, 255), (73, "Medium Blue", 0x7396C8, 255),
    (84, "Medium Nougat", 0xAA7D55, 255), (85, "Dark Purple", 0x441A91, 255),
    (191, "Bright Light Orange", 0xFCAC00, 255), (226, "Bright Light Yellow", 0xFFEC6C, 255),
    (272, "Dark Blue", 0x19325A, 255), (288, "Dark Green", 0x00451A, 255), (308, "Dark Brown", 0x352100, 255),
    (320, "Dark Red", 0x720012, 255), (33, "Trans Dark Blue", 0x0020A0, 128), (34, "Trans Green", 0x237841, 128),
    (36, "Trans Red", 0xC91A09, 128), (43, "Trans Light Blue", 0xAEE9EF, 128), (46, "Trans Yellow", 0xF5CD2F, 128),
    (47, "Trans Clear", 0xFCFCFC, 128),
];

impl ColourTable {
    pub fn builtin() -> ColourTable {
        let mut map = HashMap::new();
        for &(code, name, rgb, a) in BUILTIN_COLOURS {
            let c = Colour {
                rgba: [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, a],
                edge: if code == 0 { [0x59, 0x59, 0x59] } else { [0x33, 0x33, 0x33] },
            };
            map.insert(code, (name.to_string(), c));
        }
        ColourTable { map }
    }

    /// Overlay the colours from LDConfig.ldr (parsed with weldr).
    pub fn load_ldconfig(&mut self, bytes: &[u8]) {
        for line in String::from_utf8_lossy(bytes).lines() {
            if !line.contains("!COLOUR") {
                continue;
            }
            if let Ok(cmds) = weldr::parse_raw(format!("{}\n", line.trim()).as_bytes()) {
                for c in cmds {
                    if let weldr::Command::Colour(c) = c {
                        let v = c.value;
                        let e = c.edge;
                        self.map.insert(c.code, (c.name.replace('_', " "), Colour {
                            rgba: [v.red, v.green, v.blue, c.alpha.unwrap_or(255)],
                            edge: [e.red, e.green, e.blue],
                        }));
                    }
                }
            }
        }
    }

    pub fn get(&self, code: u32) -> Colour {
        if code >= 0x0200_0000 {
            let rgb = code & 0xFFFFFF;
            return Colour { rgba: [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255], edge: [0x33; 3] };
        }
        self.map.get(&code).map(|c| c.1).unwrap_or(Colour { rgba: [0xA0, 0xA5, 0xA9, 255], edge: [0x33; 3] })
    }

    /// The colour called `name` (any case, spaces or underscores, grey or gray).
    pub fn code_by_name(&self, name: &str) -> Option<u32> {
        let norm = |s: &str| s.to_lowercase().replace(['_', '-'], " ").replace("grey", "gray").split_whitespace().collect::<Vec<_>>().join(" ");
        let want = norm(name);
        self.map.iter().filter(|(_, (n, _))| norm(n) == want).map(|(c, _)| *c).min()
    }

    pub fn name(&self, code: u32) -> String {
        if code >= 0x0200_0000 {
            return format!("#{:06X}", code & 0xFFFFFF);
        }
        self.map.get(&code).map(|c| c.0.clone()).unwrap_or_else(|| format!("Colour {code}"))
    }

    pub fn palette(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.map.keys().copied().filter(|c| *c != 16 && *c != 24 && *c < 10000).collect();
        v.sort();
        v
    }
}

// ---------------------------------------------------------------- connections

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConnKind {
    Stud,
    AntiStud,
    Pin,
    PinHole,
    Axle,
    AxleHole,
    /// A hinge point (bump5000, e.g. 4592/4593's lever pivot): two parts' hinge points at one
    /// spot on parallel axes form a joint that turns about that axis.
    Hinge,
    /// A bar (Studio axial subtype 13: 30374, a clip's handle) and a clip that holds one
    /// (subtype 12: 4085, a minifig hand). A bar also fits a pin hole.
    Bar,
    Clip,
    /// One side of one of Studio's paired joints (its connectivity types 1 ball joints, 4, 6
    /// hinges, minifig arms and hands, turntables, and 8): (type, subtype). Two sides meet at
    /// one spot when their types match and their subtypes are a pair (2k and 2k+1), e.g. a
    /// minifig arm (6, 8) and hand (6, 9), hinge plates 2429 (6, 60) and 2430 (6, 61).
    Joint(i16, i16),
    /// A rim and the tyre round it (`tyres`), at the middle of the stretch where they touch: how far from the
    /// axis the rim's edge is at the end the axis comes from and at the other, and how far apart those two
    /// are, in tenths of a unit.
    Rim([u16; 2], u16),
    Tyre([u16; 2], u16),
}

impl ConnKind {
    pub fn axial(self) -> bool {
        matches!(self, ConnKind::Pin | ConnKind::PinHole | ConnKind::Axle | ConnKind::AxleHole | ConnKind::Bar | ConnKind::Clip)
    }

    /// Pins, axles and bars go into holes and clips.
    pub fn male(self) -> bool {
        matches!(self, ConnKind::Pin | ConnKind::Axle | ConnKind::Bar)
    }

    /// Studio's ball joints (its type 1): the ball turns any way in its socket.
    pub fn ball(self) -> bool {
        matches!(self, ConnKind::Joint(1, _))
    }

    /// The ball and the cup of a joint that bends and passes the turn of its axle on.
    pub fn drives_on(self) -> bool {
        matches!(self, ConnKind::Joint(6, 122 | 123 | 284 | 285))
    }

    /// Joints whose parts may turn about the meeting point (they sit inside each other).
    pub fn pivot(self) -> bool {
        matches!(self, ConnKind::Hinge | ConnKind::Joint(..))
    }

    /// A rim or a tyre.
    pub fn rolls(self) -> bool {
        matches!(self, ConnKind::Rim(..) | ConnKind::Tyre(..))
    }

    /// Which ways round a tyre goes on a rim, if it fits (`tyres::ways`).
    pub fn tyre_ways(self, other: ConnKind) -> Option<[bool; 2]> {
        match (self, other) {
            (ConnKind::Rim(a, w), ConnKind::Tyre(b, v)) | (ConnKind::Tyre(a, w), ConnKind::Rim(b, v)) => crate::tyres::ways((a, w), (b, v)),
            _ => None,
        }
    }

    /// The `!BC_CONN` name of a place a cable plugs into or leaves from. These never join each
    /// other; a flexible cable runs between them.
    pub fn wire_end(self) -> Option<&'static str> {
        self.mark_of().filter(|m| m.1.is_none()).map(|m| m.0)
    }

    /// The `!BC_CONN` name of a connection Studio doesn't have: a cable's end, a plug or its socket.
    pub fn mark(self) -> Option<&'static str> {
        let (name, socket) = self.mark_of()?;
        if matches!(self, ConnKind::Joint(_, 0)) { Some(name) } else { socket }
    }

    /// A plug or socket that goes together one way round only (`flex::plug_turn`).
    pub fn keyed(self) -> bool {
        self.mark_of().is_some_and(|m| m.1.is_some()) || self.in_diff()
    }

    /// A plug or socket of a whole part (an engine on its mount), not one of a differential's places.
    pub fn plug(self) -> bool {
        self.keyed() && !self.in_diff()
    }

    /// What a differential is put together by: its small gears and their places in the case, or the
    /// large gear that closes a case and the end that it goes on.
    pub fn in_diff(self) -> bool {
        matches!(self, ConnKind::Joint(DIFF_GEAR | DIFF_CROWN, _))
    }

    /// One of the small gears or their places: that gear turns there.
    pub fn diff_gear(self) -> bool {
        matches!(self, ConnKind::Joint(DIFF_GEAR, _))
    }

    /// The place in a case where one of the small gears goes.
    pub fn diff_seat(self) -> bool {
        self == ConnKind::Joint(DIFF_GEAR, 1)
    }

    /// The `!BC_CONN` name of one of BrickCraft's own pairs.
    pub fn own_name(self) -> Option<&'static str> {
        let ConnKind::Joint(t, side) = self else { return None };
        OWN_PAIRS.iter().find(|p| p.0 == t).map(|p| p.1[side as usize & 1])
    }

    fn mark_of(self) -> Option<Mark> {
        let ConnKind::Joint(t, _) = self else { return None };
        MARKS.read().unwrap().get(usize::try_from(t - FIRST_MARK).ok()?).copied()
    }

    pub fn mates(self, other: ConnKind) -> bool {
        use ConnKind::*;
        matches!(
            (self, other),
            (Stud, AntiStud) | (AntiStud, Stud) | (Pin, PinHole) | (PinHole, Pin) | (Axle, AxleHole)
                | (AxleHole, Axle) | (Axle, PinHole) | (PinHole, Axle) | (Hinge, Hinge) | (Bar, Clip) | (Clip, Bar)
                | (Bar, PinHole) | (PinHole, Bar)
        ) || matches!((self, other), (Joint(t, a), Joint(u, b)) if t == u && a == (b ^ 1))
            || self.tyre_ways(other).is_some()
    }
}

/// Whether a connectivity file has the newer layout, which Studio reads inside an .io only: it starts
/// with a 32-bit type that no older record type has.
pub fn conns_for_io(b: &[u8]) -> bool {
    b.len() >= 8 && !matches!(i16::from_le_bytes([b[0], b[1]]), 0..=4 | 6 | 8)
}

/// Connections from Studio's own connectivity file (its older binary layout, which most of its
/// library uses): per record a 16-bit type and subtype, a 3 x 4 transform as 12 floats (columns,
/// then position; LDraw units and axes), then the type's data. Type 3 is a stud grid and 2 a
/// receptacle grid (cells 10 LDU apart, value 10 at a stud's centre); type 0 an axial connection
/// (subtype 2 pin hole, 3 pin, 6 axle hole, 7 axle, 12 clip, 13 bar; its length is a float at
/// byte 2 of 8; 10 a round hole and 11 a post, of which only necks and what goes on one are read:
/// `figures::NECK`). Types 1, 4, 6 and 8 are paired joints (`ConnKind::Joint`); others are skipped.
pub fn studio_conns(b: &[u8]) -> Vec<Conn> {
    if conns_for_io(b) {
        return studio_conns_v1(b);
    }
    let size = |t: i16| -> Option<Option<usize>> {
        match t {
            2 | 3 => Some(None),
            0 => Some(Some(8)),
            1 => Some(Some(0)),
            4 => Some(Some(2)),
            6 => Some(Some(17)),
            8 => Some(Some(7)),
            _ => None,
        }
    };
    let f = |i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let h = |i: usize| i16::from_le_bytes([b[i], b[i + 1]]);
    let mut out = Vec::new();
    let mut i = 0;
    while i + 52 <= b.len() {
        let (t, sub) = (h(i), h(i + 2));
        let m: Vec<f32> = (0..12).map(|k| f(i + 4 + 4 * k)).collect();
        let (xc, yc, zc, pos) = (Vec3::new(m[0], m[1], m[2]), Vec3::new(m[3], m[4], m[5]), Vec3::new(m[6], m[7], m[8]), Vec3::new(m[9], m[10], m[11]));
        i += 52;
        let axis = -yc.normalize_or_zero();
        match size(t) {
            Some(None) => {
                if i + 4 > b.len() {
                    break;
                }
                let (rows, cols) = (h(i).max(0) as usize, h(i + 2).max(0) as usize);
                i += 4;
                let n = (rows + 1) * (cols + 1);
                if i + 4 * n > b.len() {
                    break;
                }
                for r in 0..=rows {
                    for c in 0..=cols {
                        if h(i + 4 * (r * (cols + 1) + c)) == 10 {
                            let p = pos + xc * (10.0 * c as f32) - zc * (10.0 * r as f32);
                            // Both grids point their y column up; a receptacle faces down, as
                            // the ones found in the part's shape do.
                            let (kind, axis) = if t == 3 { (ConnKind::Stud, axis) } else { (ConnKind::AntiStud, -axis) };
                            out.push(Conn { kind, pos: p, axis, lo: 0.0, hi: 0.0 });
                        }
                    }
                }
                i += 4 * n;
            }
            Some(Some(n)) => {
                if t == 0 && i + 6 <= b.len() {
                    let kind = match sub {
                        2 => Some(ConnKind::PinHole),
                        3 => Some(ConnKind::Pin),
                        6 => Some(ConnKind::AxleHole),
                        7 => Some(ConnKind::Axle),
                        12 => Some(ConnKind::Clip),
                        13 => Some(ConnKind::Bar),
                        _ => None,
                    };
                    if let Some(kind) = kind {
                        out.push(studio_axial(kind, pos, axis, &b[i..]));
                    }
                    // A neck is 12 long; what goes on it is closed at the end, or thin.
                    let long = f(i + 2);
                    if sub == 11 && (long - 12.0).abs() < 0.1 || sub == 10 && (b[i + 1] == 1 || long < 3.6) {
                        out.push(Conn { kind: ConnKind::Joint(0, sub), pos, axis, lo: 0.0, hi: 0.0 });
                    }
                } else if matches!(t, 1 | 4 | 6 | 8) {
                    out.push(Conn { kind: ConnKind::Joint(t, sub), pos, axis, lo: 0.0, hi: 0.0 });
                }
                i += n;
            }
            None => break,
        }
    }
    out
}

/// The same connections in the newer layout, which is what Studio reads inside an .io; its parts
/// folders hold the older one, and each of its readers chokes on the other's (2.26.11 hangs on a
/// newer file in the custom parts folder). Checked with parts that Studio 2.2.8 and 2.24 both
/// saved: the same numbers in the same order, only the header and the flags are wider.
/// A file with anything else in it stays as it is: better unread by Studio than a connection lost.
/// ponytail: pins, axles, clips, bars, their holes, studs and stud sockets; no file seen here shows how
/// the newer layout has the other older records (joints).
pub fn studio_conns_for_io(b: &[u8]) -> Vec<u8> {
    let h = |i: usize| i16::from_le_bytes([b[i], b[i + 1]]);
    let (mut out, mut i) = (Vec::new(), 0);
    while i + 56 <= b.len() {
        let grid = 4 + 4 * (h(i + 52).max(0) as usize + 1) * (h(i + 54).max(0) as usize + 1);
        let (kind, sub, size): (i32, i32, usize) = match (h(i), h(i + 2)) {
            (0, 2) => (16, 64, 8),
            (0, 3) => (16, 256, 8),
            (0, 6) => (16, 4096, 8),
            (0, 7) => (16, 16384, 8),
            (0, 12) => (16, 4194304, 8),
            (0, 13) => (16, 16777216, 8),
            (2, 1) => (1024, 262144, grid),
            (3, 23) => (8192, 23, grid),
            _ => break,
        };
        let Some(data) = b.get(i + 52..i + 52 + size) else { break };
        out.extend(kind.to_le_bytes());
        out.extend(sub.to_le_bytes());
        out.extend(&b[i + 4..i + 52]);
        if kind == 16 {
            out.extend(data);
            if sub == 4194304 {
                // Studio marks every clip of a custom part as one that grips.
                let n = out.len();
                out[n - 2] = 1;
            }
        } else {
            // A grid's cells hold the same two numbers, in 32 bits each instead of 16.
            out.extend(&data[..4]);
            out.extend(data[4..].chunks_exact(2).flat_map(|v| (i16::from_le_bytes([v[0], v[1]]) as i32).to_le_bytes()));
        }
        out.push(0);
        i += 52 + size;
    }
    if i == b.len() { out } else { b.to_vec() }
}

/// Studio's newer connectivity layout, read from the files it writes for custom parts (decoded
/// from the person's own files): per record a 32-bit type and subtype, the
/// same 3 x 4 transform, then the type's data. Type 16 is axial with 9 bytes (length a float at
/// byte 2) and subtype flags 64 pin hole, 256 pin, 4096 axle hole, 16384 axle, 2^22 clip, 2^24 bar; types 8192 (stud)
/// and 1024 (receptacle) are grids: 16-bit rows and columns, then 8 bytes per cell (value 10 at
/// a stud's centre) and one more byte. Records of other types end the reading.
fn studio_conns_v1(b: &[u8]) -> Vec<Conn> {
    let f = |i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let w = |i: usize| i32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let h = |i: usize| i16::from_le_bytes([b[i], b[i + 1]]);
    let mut out = Vec::new();
    let mut i = 0;
    while i + 56 <= b.len() {
        let (t, sub) = (w(i), w(i + 4));
        let m: Vec<f32> = (0..12).map(|k| f(i + 8 + 4 * k)).collect();
        let (xc, yc, zc, pos) = (Vec3::new(m[0], m[1], m[2]), Vec3::new(m[3], m[4], m[5]), Vec3::new(m[6], m[7], m[8]), Vec3::new(m[9], m[10], m[11]));
        let axis = -yc.normalize_or_zero();
        i += 56;
        match t {
            16 if i + 9 <= b.len() => {
                let kind = match sub {
                    64 => Some(ConnKind::PinHole),
                    256 => Some(ConnKind::Pin),
                    4096 => Some(ConnKind::AxleHole),
                    16384 => Some(ConnKind::Axle),
                    4194304 => Some(ConnKind::Clip),
                    16777216 => Some(ConnKind::Bar),
                    _ => None,
                };
                if let Some(kind) = kind {
                    out.push(studio_axial(kind, pos, axis, &b[i..]));
                }
                i += 9;
            }
            1024 | 8192 if i + 4 <= b.len() => {
                let (rows, cols) = (h(i).max(0) as usize, h(i + 2).max(0) as usize);
                i += 4;
                let n = (rows + 1) * (cols + 1);
                if i + 8 * n > b.len() {
                    break;
                }
                for r in 0..=rows {
                    for c in 0..=cols {
                        if w(i + 8 * (r * (cols + 1) + c)) == 10 {
                            let p = pos + xc * (10.0 * c as f32) - zc * (10.0 * r as f32);
                            let (kind, axis) = if t == 8192 { (ConnKind::Stud, axis) } else { (ConnKind::AntiStud, -axis) };
                            out.push(Conn { kind, pos: p, axis, lo: 0.0, hi: 0.0 });
                        }
                    }
                }
                i += 8 * n + 1;
            }
            _ => break,
        }
    }
    out
}

/// One of Studio's axial records: a byte for each end that is closed, then its length from `pos`.
/// A pin is closed at its collar.
fn studio_axial(kind: ConnKind, pos: Vec3, axis: Vec3, data: &[u8]) -> Conn {
    let len = f32::from_le_bytes([data[2], data[3], data[4], data[5]]).max(0.0);
    if kind == ConnKind::Pin && data[0] == 0 && data[1] != 0 {
        Conn { kind, pos, axis: -axis, lo: -len, hi: 0.0 }
    } else {
        Conn { kind, pos, axis, lo: 0.0, hi: len }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Conn {
    pub kind: ConnKind,
    pub pos: Vec3,
    pub axis: Vec3,
    /// Pins, axles and holes run from `pos + lo*axis` to `pos + hi*axis` (0, 0 for studs), a pin
    /// from its collar to its tip.
    pub lo: f32,
    pub hi: f32,
}

impl Conn {
    /// Interval this connection covers along direction `d` (assumed parallel to its axis).
    pub fn span_along(&self, d: Vec3) -> (f32, f32) {
        let (a, s) = (self.pos.dot(d), self.axis.dot(d).signum());
        let (p, q) = (a + s * self.lo, a + s * self.hi);
        (p.min(q), p.max(q))
    }

    /// A pin/axle and a hole join when they lie on one axis line and their lengths overlap;
    /// an axle therefore joins every hole or bush it passes through.
    pub fn joins_axially(&self, o: &Conn) -> bool {
        if !self.kind.mates(o.kind) || self.axis.dot(o.axis).abs() < AXIAL_PARALLEL {
            return false;
        }
        let off = o.pos - self.pos;
        if (off - self.axis * off.dot(self.axis)).length() > AXIAL_SIDE_TOLERANCE {
            return false;
        }
        let (a0, a1) = self.span_along(self.axis);
        let (b0, b1) = o.span_along(self.axis);
        let overlap = a1.min(b1) - a0.max(b0);
        let point = a1 - a0 < 0.1 || b1 - b0 < 0.1;
        overlap > 0.1 || point && overlap > -0.5
    }

    /// Whether this pin, axle or hole runs along `d` and has `p` within its length.
    pub fn covers(&self, p: Vec3, d: Vec3) -> bool {
        let off = p - self.pos;
        let at = off.dot(self.axis);
        self.axis.dot(d).abs() > AXIAL_PARALLEL && (off - self.axis * at).length() < AXIAL_SIDE_TOLERANCE && at > self.lo - 0.5 && at < self.hi + 0.5
    }

    /// A pin's tip is listed as a stud too, and a pin hole's mouth as an anti-stud: whether `stud`
    /// is that point of this pin or hole (whose last 2 LDU, a rim, may not be listed).
    pub fn holds(&self, stud: &Conn) -> bool {
        let (off, way) = (stud.pos - self.pos, stud.axis.dot(self.axis));
        let at = off.dot(self.axis);
        matches!(stud.kind, ConnKind::Stud | ConnKind::AntiStud)
            && (self.kind == ConnKind::Pin && way > 0.9 || self.kind == ConnKind::PinHole && way.abs() > 0.9)
            && (off - self.axis * at).length() < AXIAL_SIDE_TOLERANCE
            && at > self.lo - 2.5
            && at < self.hi + 2.5
    }

    /// How far this pin or axle must slide along its own axis to pass through `hole`, when the
    /// two are on one line (their connection points already meet) but only touch end to face:
    /// a shaft's connection point is its end, so a shaft pointing away from the hole would sit
    /// outside it. It is pushed in until its end is flush with the hole's far face. 0 when it
    /// already passes through, or when the two do not belong together.
    pub fn insertion_shift(&self, hole: &Conn) -> f32 {
        if !self.kind.mates(hole.kind) || self.axis.dot(hole.axis).abs() < AXIAL_PARALLEL || self.joins_axially(hole) {
            return 0.0;
        }
        let off = hole.pos - self.pos;
        if (off - self.axis * off.dot(self.axis)).length() > AXIAL_SIDE_TOLERANCE {
            return 0.0;
        }
        let (m0, m1) = self.span_along(self.axis);
        let (h0, h1) = hole.span_along(self.axis);
        if m1 <= h0 + 0.5 {
            h1 - m1
        } else if m0 >= h1 - 0.5 {
            h0 - m0
        } else {
            0.0
        }
    }
}

/// The extra move for a part just put with its connector `o` on `target` (`placed` are all of
/// its connectors in that pose): a pin or axle (or the part with the hole) that is not yet
/// through the hole slides along it until it is. `Vec3::ZERO` when any connector of the part
/// already joins `target`: a pin has several, and the one used to place it may sit on the face.
fn insertion_slide(placed: &[Conn], o: &Conn, target: &Conn) -> Vec3 {
    let shaft_moves = o.kind.male();
    let through = |c: &Conn| if shaft_moves { c.joins_axially(target) } else { target.joins_axially(c) };
    if placed.iter().any(through) {
        Vec3::ZERO
    } else if shaft_moves {
        o.axis * o.insertion_shift(target)
    } else {
        -target.axis * target.insertion_shift(o)
    }
}

/// Which LDraw primitive names mark a connection point. Studs are `stud*.dat` except the
/// underside tubes (`stud3*`, `stud4*`), which mark where anti-studs are.
///
/// Pins, axles and holes are told apart by the primitive's own LDraw description, because
/// names overlap: `axlehol8.dat` ("Technic Axle Perimeter") is the body of an axle.
// ponytail: a few parts (e.g. bricks with an axle hole) use the axle perimeter shape for a
// hole and get read as an axle; tell them apart by surrounding geometry if that matters.
/// A connection of BrickCraft's own: where a cable plugs in or starts (a name alone), or a plug and
/// the socket it pushes into.
type Mark = (&'static str, Option<&'static str>);

/// They come from part files, the extras below and bundles, by any name. Each gets a joint type of
/// its own as it turns up, far above Studio's.
static MARKS: std::sync::RwLock<Vec<Mark>> = std::sync::RwLock::new(Vec::new());
const FIRST_MARK: i16 = 1000;
/// The type of joint between a driving ring and the joiner it slides on, which Studio has several of for the same.
const RING: i16 = 900;
/// A small gear of a differential and its place in the case, and the gear that closes a case and its end.
/// Studio has pairs for the same (`STUDIO_DIFF`), but not in every differential, and half a unit further out.
const DIFF_GEAR: i16 = 901;
const DIFF_CROWN: i16 = 902;
const OWN_PAIRS: [(i16, [&str; 2]); 3] = [(RING, ["DrivingRing", "RingJoiner"]), (DIFF_GEAR, ["DiffGear", "DiffSeat"]), (DIFF_CROWN, ["DiffCrown", "DiffCase"])];
const STUDIO_DIFF: [(i16, i16); 4] = [(6, 118), (6, 119), (4, 230), (4, 231)];

/// Whether `n` can name a connection of BrickCraft's own.
pub fn mark_name(n: &str) -> bool {
    let known = ["Stud", "AntiStud", "Pin", "PinHole", "Axle", "AxleHole", "Bar", "Clip", "Hinge", "Joint"].contains(&n) || OWN_PAIRS.iter().any(|p| p.1.contains(&n));
    !known && n.len() <= 40 && n.starts_with(|c: char| c.is_ascii_alphabetic()) && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn mark_joint(name: &str) -> Option<ConnKind> {
    let find = |v: &[Mark]| v.iter().enumerate().find_map(|(i, m)| {
        let side = if m.0 == name { 0 } else if m.1 == Some(name) { 1 } else { return None };
        Some(ConnKind::Joint(FIRST_MARK + i as i16, side))
    });
    let known = find(&MARKS.read().unwrap());
    if known.is_some() || !mark_name(name) {
        return known;
    }
    let mut v = MARKS.write().unwrap();
    find(&v).or_else(|| (v.len() < 20_000).then(|| {
        v.push((name.to_string().leak(), None));
        ConnKind::Joint(FIRST_MARK + v.len() as i16 - 1, 0)
    }))
}

/// Makes `plug` push into `socket`, one way round only.
fn pair_marks(plug: &str, socket: &str) {
    let mut v = MARKS.write().unwrap();
    if !mark_name(plug) || !mark_name(socket) || plug == socket || v.iter().any(|m| *m == (plug, Some(socket))) {
        return;
    }
    // What they were before (each alone, in a part read before this line) is no more.
    for m in v.iter_mut().filter(|m| [Some(m.0), m.1].iter().flatten().any(|n| *n == plug || *n == socket)) {
        *m = ("", None);
    }
    v.push((plug.to_string().leak(), Some(socket.to_string().leak())));
}

/// English names, extra connections and colours for custom parts, by description or file name:
/// BrickCraft's own (assets/part-extras.txt), then each bundle's and the person's.
#[derive(Default)]
pub struct PartExtra {
    pub name: Option<String>,
    pub conns: Vec<String>,
    /// Colours for the pieces of the part that lie in a box (its two corners).
    pub colors: Vec<(u32, Vec3, Vec3)>,
    /// Its spots that can light up.
    pub lamps: Vec<Lamp>,
    /// Its rings of teeth, or the lines a motor's outputs turn about.
    pub turns: Vec<crate::motion::Ring>,
    /// How fast and strong the motor is: for each of its outputs in the order of `turns`, or once for all.
    pub motors: Vec<crate::motion::Strength>,
    /// What it does in a gearbox.
    pub shifts: Vec<crate::motion::shift::Shift>,
    /// Its own wheels, each with a motor, and the balls it rolls on: of a robot that is a single part.
    pub wheels: Vec<OwnWheel>,
    pub balls: Vec<(Vec3, f32)>,
    /// A petrol engine, and what it drives through; and what of the part is seen to turn with it.
    pub engine: Option<crate::motion::engine::Engine>,
    pub clutch: Option<crate::motion::engine::Clutch>,
    pub gears: Option<crate::motion::engine::Gears>,
    /// A brake disc, or a caliper.
    pub brake: Option<crate::motion::engine::Brake>,
    pub moves: crate::motion::engine::Moves,
    /// The sockets of an engine that must lead to something: to "power" ("start": without it the starter
    /// doesn't turn either), to what `gives` that, or ("-") just to anything;
    /// and what is said when one doesn't.
    pub needs: Vec<[String; 3]>,
    /// What it gives through its sockets, such as fuel.
    pub gives: Option<String>,
    /// What it weighs.
    pub grams: Option<f32>,
    /// The socket that must have something in it for it to run, and what belongs there; or "yes" or "no", if it always
    /// or never gives power (`wiring`).
    pub power: Option<(String, String)>,
}

/// A wheel that is drawn in a part, with a motor of its own: its middle and its axis (about which it turns clockwise,
/// seen along it, when it goes ahead), how far and how wide around that the part's faces belong to it, and the motor's
/// turns a minute and strength (newton centimetres).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct OwnWheel {
    pub at: Vec3,
    pub axis: Vec3,
    pub radius: f32,
    pub width: f32,
    pub motor: [f32; 2],
}

impl OwnWheel {
    /// `-58 -77 -135  0 0 1  80 62  160 8`; the last two may be left out.
    fn read(text: &str) -> Option<OwnWheel> {
        let f: Vec<f32> = text.split_whitespace().map(|v| v.parse().ok().filter(|v: &f32| v.is_finite())).collect::<Option<_>>()?;
        let motor = match f.len() {
            8 => [150.0, 8.0],
            10 => [f[8], f[9]],
            _ => return None,
        };
        let axis = Vec3::from_slice(&f[3..]).try_normalize()?;
        [f[6], f[7], motor[0], motor[1]].iter().all(|x| *x > 0.0).then(|| OwnWheel { at: Vec3::from_slice(&f), axis, radius: f[6], width: f[7], motor })
    }

    fn moved(self, m: &Mat4) -> OwnWheel {
        OwnWheel { at: m.transform_point3(self.at), axis: m.transform_vector3(self.axis), ..self }
    }

    fn holds(&self, points: &[Vec3]) -> bool {
        points.iter().map(|p| *p - self.at).all(|d| {
            let along = d.dot(self.axis);
            along.abs() <= self.width / 2.0 && (d - self.axis * along).length() <= self.radius
        })
    }
}

/// How the pieces of a part with wheels of its own are called: this, 0 for all but its wheels or the number of one, a
/// slash and the part.
pub const OWN_PIECE: &str = "bc-piece/";

pub type Extras = HashMap<String, PartExtra>;
static EXTRAS: std::sync::RwLock<Option<&'static Extras>> = std::sync::RwLock::new(None);

pub fn part_extras() -> &'static Extras {
    let now = *EXTRAS.read().unwrap();
    now.unwrap_or_else(reload_extras)
}

/// The name a part is shown and found by: the extras' English one, with its own behind it when that
/// is in another script.
pub fn shown_name(file: &str, desc: &str) -> String {
    let own = desc.trim();
    match [file.trim_end_matches(".dat"), own].iter().find_map(|k| part_extras().get(*k)?.name.as_ref()) {
        Some(en) if own.is_ascii() => en.clone(),
        Some(en) => format!("{en} ({own})"),
        None => desc.to_string(),
    }
}

/// Reads them again, after a bundle came or went (parts already loaded keep what they had).
pub fn reload_extras() -> &'static Extras {
    let mut m = Extras::new();
    read_extras(include_str!("../assets/part-extras.txt"), Some(&mut m));
    #[cfg(test)]
    read_extras(crate::motion::engine::TESTED, Some(&mut m));
    for t in crate::bundle::texts("part-extras.txt") {
        read_extras(&t, Some(&mut m));
    }
    let m: &'static Extras = Box::leak(Box::new(m));
    *EXTRAS.write().unwrap() = Some(m);
    m
}

/// Adds the lines of a part-extras.txt to `into` (None: only looks at them); returns those that say
/// nothing BrickCraft knows.
pub fn read_extras(text: &str, into: Option<&mut Extras>) -> Vec<String> {
    let mut odd = Vec::new();
    let real = into.is_some();
    let mut none = Extras::new();
    let m = into.unwrap_or(&mut none);
    for l in text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let line = l.split_once(' ').and_then(|(k, r)| r.split_once(" = ").map(|(d, v)| (k, d.trim(), v.trim())));
        let ok = match line {
            Some(("plug", plug, socket)) => {
                if real {
                    pair_marks(plug, socket);
                }
                mark_name(plug) && mark_name(socket)
            }
            Some(("name", desc, v)) => {
                m.entry(desc.to_string()).or_default().name = Some(v.to_string());
                true
            }
            Some(("conn", desc, v)) => {
                let c = format!("!BC_CONN {v}");
                let ok = bc_conn_line(&c, &Mat4::IDENTITY).is_some();
                let x = m.entry(desc.to_string()).or_default();
                // Two bundles may both bring the same part.
                if ok && !x.conns.contains(&c) {
                    x.conns.push(c);
                }
                ok
            }
            Some(("lamp", desc, v)) => {
                let l = Lamp::read(v);
                let ok = l.is_some();
                if let Some(l) = l {
                    crate::lamp::put(&mut m.entry(desc.to_string()).or_default().lamps, l);
                }
                ok
            }
            Some(("turn", desc, v)) => {
                let r = crate::motion::Ring::read(v);
                let x = m.entry(desc.to_string()).or_default();
                x.turns.extend(r.filter(|r| !x.turns.contains(r)));
                r.is_some()
            }
            Some(("motor", desc, v)) => {
                let n = crate::motion::Strength::read(v);
                let x = m.entry(desc.to_string()).or_default();
                x.motors.extend(n.filter(|n| !x.motors.contains(n)));
                n.is_some()
            }
            Some(("shift", desc, v)) => {
                let s = crate::motion::shift::Shift::read(v);
                let ok = s.is_some();
                let x = m.entry(desc.to_string()).or_default();
                x.shifts.extend(s.filter(|s| !x.shifts.contains(s)));
                ok
            }
            Some(("wheel", desc, v)) => {
                let w = OwnWheel::read(v);
                let x = m.entry(desc.to_string()).or_default();
                x.wheels.extend(w.filter(|w| !x.wheels.contains(w)));
                w.is_some()
            }
            Some(("ball", desc, v)) => {
                let f: Option<Vec<f32>> = v.split_whitespace().map(|v| v.parse().ok()).collect();
                let b = f.filter(|f| f.len() == 4 && f[3] > 0.0).map(|f| (Vec3::from_slice(&f), f[3]));
                let x = m.entry(desc.to_string()).or_default();
                x.balls.extend(b.filter(|b| !x.balls.contains(b)));
                b.is_some()
            }
            Some(("power", desc, v)) => {
                let (slot, what) = v.split_once(' ').unwrap_or((v, ""));
                let ok = mark_name(slot);
                if ok {
                    m.entry(desc.to_string()).or_default().power = Some((slot.to_string(), what.trim().to_string()));
                }
                ok
            }
            Some(("needs", desc, v)) => {
                let mut f = v.splitn(3, ' ').map(|w| w.trim().to_string());
                let need = [(); 3].map(|_| f.next().unwrap_or_default());
                let ok = mark_name(&need[0]) && !need[1].is_empty() && !need[2].is_empty();
                let x = m.entry(desc.to_string()).or_default();
                x.needs.extend(Some(need).filter(|n| ok && !x.needs.contains(n)));
                ok
            }
            Some(("gives", desc, v)) => {
                let ok = !v.is_empty() && !v.contains(' ');
                if ok {
                    m.entry(desc.to_string()).or_default().gives = Some(v.to_string());
                }
                ok
            }
            Some(("engine", desc, v)) => {
                let x = crate::motion::engine::Engine::read(v);
                if x.is_some() {
                    m.entry(desc.to_string()).or_default().engine = x;
                }
                x.is_some()
            }
            Some(("clutch", desc, v)) => {
                let x = crate::motion::engine::Clutch::read(v);
                if x.is_some() {
                    m.entry(desc.to_string()).or_default().clutch = x;
                }
                x.is_some()
            }
            Some(("gears", desc, v)) => {
                let x = crate::motion::engine::Gears::read(v);
                if x.is_some() {
                    m.entry(desc.to_string()).or_default().gears = x;
                }
                x.is_some()
            }
            Some(("brake", desc, v)) => {
                let x = crate::motion::engine::Brake::read(v);
                if x.is_some() {
                    m.entry(desc.to_string()).or_default().brake = x;
                }
                x.is_some()
            }
            Some(("spin", desc, v)) => {
                let x = crate::motion::engine::Spin::read(v);
                let (ok, all) = (x.is_some(), &mut m.entry(desc.to_string()).or_default().moves.spins);
                all.extend(x.filter(|x| !all.contains(x)).into_iter().collect::<Vec<_>>());
                ok
            }
            Some(("belt", desc, v)) => {
                let x = crate::motion::engine::Loop::read(v);
                let (ok, all) = (x.is_some(), &mut m.entry(desc.to_string()).or_default().moves.loops);
                all.extend(x.filter(|x| !all.contains(x)).into_iter().collect::<Vec<_>>());
                ok
            }
            Some(("tread", desc, v)) => {
                let x = crate::motion::engine::Loop::read_tread(v);
                let (ok, all) = (x.is_some(), &mut m.entry(desc.to_string()).or_default().moves.loops);
                all.extend(x.filter(|x| !all.contains(x)).into_iter().collect::<Vec<_>>());
                ok
            }
            Some(("grams", desc, v)) => {
                let g = v.parse().ok().filter(|g: &f32| *g > 0.0 && g.is_finite());
                if g.is_some() {
                    m.entry(desc.to_string()).or_default().grams = g;
                }
                g.is_some()
            }
            Some(("color", desc, v)) => {
                let mut t = v.split_whitespace();
                let c = t.next().and_then(parse_color);
                let f: Vec<f32> = t.filter_map(|v| v.parse().ok()).collect();
                if let (Some(c), 6) = (c, f.len()) {
                    m.entry(desc.to_string()).or_default().colors.push((c, Vec3::from_slice(&f), Vec3::from_slice(&f[3..])));
                }
                c.is_some() && f.len() == 6
            }
            _ => false,
        };
        if !ok {
            odd.push(l.to_string());
        }
    }
    odd
}

#[cfg(test)]
#[test]
fn a_motors_numbers_are_read() {
    let mut m = Extras::new();
    let bad = ["motor x = 0 5", "motor x = 160", "motor x = 160 -7", "motor x = 160 7 1", "motor x = 71 16 160 0", "motor x = fast 7", "motor x = inf 7"];
    let odd = read_extras(&format!("motor A Motor = 160 7\nmotor b = 1730 6\nmotor b = 1250 13.5\nmotor b = 1730 6\nmotor c = 71 16  160 7\n{}", bad.join("\n")), Some(&mut m));
    assert_eq!(odd, bad);
    let of = |n: &str, servo: bool| m[n].motors.iter().map(|s| s.of(servo)).collect::<Vec<_>>();
    assert_eq!((of("A Motor", false), of("b", false)), (vec![[160.0, 7.0]], vec![[1730.0, 6.0], [1250.0, 13.5]]));
    assert_eq!((of("c", true), of("c", false)), (vec![[71.0, 16.0]], vec![[160.0, 7.0]]), "a servo, and one that drives wheels");
}

/// A Brick Creator connection marker (`!BC_CONN Clip 0 -8 0 0 -1 0 0 8`), placed by `m`.
pub fn bc_conn_line(text: &str, m: &Mat4) -> Option<Conn> {
    let rest = text.trim().strip_prefix("!BC_CONN ")?;
    let t: Vec<&str> = rest.split_whitespace().collect();
    let kind = match *t.first()? {
        "Clip" => ConnKind::Clip,
        "Bar" => ConnKind::Bar,
        "Pin" => ConnKind::Pin,
        "PinHole" => ConnKind::PinHole,
        "Axle" => ConnKind::Axle,
        "AxleHole" => ConnKind::AxleHole,
        "Stud" => ConnKind::Stud,
        "AntiStud" => ConnKind::AntiStud,
        n => match OWN_PAIRS.iter().find_map(|p| Some(ConnKind::Joint(p.0, p.1.iter().position(|w| *w == n)? as i16))) {
            Some(k) => k,
            None => mark_joint(n)?,
        },
    };
    let f: Vec<f32> = t[1..].iter().filter_map(|v| v.parse().ok()).collect();
    if f.len() < 6 {
        return None;
    }
    let pos = m.transform_point3(Vec3::new(f[0], f[1], f[2]));
    let axis = m.transform_vector3(Vec3::new(f[3], f[4], f[5])).normalize_or_zero();
    Some(Conn { kind, pos, axis, lo: f.get(6).copied().unwrap_or(0.0), hi: f.get(7).copied().unwrap_or(0.0) })
}

pub fn classify_primitive(name: &str, desc: &str) -> Option<ConnKind> {
    let base = name.rsplit('/').next().unwrap_or(name);
    let base = base.strip_suffix(".dat").unwrap_or(base);
    let d = desc.to_lowercase();
    if base.starts_with("stud3") || base.starts_with("stud4") {
        return Some(ConnKind::AntiStud);
    }
    if base == "bump5000" {
        return Some(ConnKind::Hinge);
    }
    // Only primitives mark connections: not whole parts (numbered) nor subparts.
    // ponytail: gears like 3648b build their axle hole from unmarked subpart slices, so they
    // get no hole; derive bores from geometry if gear trains must check as connected.
    if base.starts_with(|c: char| c.is_ascii_digit()) || name.contains("s/") || d.starts_with('~') {
        return None;
    }
    // The surface between two peg holes ("Peg Hole Negative") or round one's corner is no hole.
    if base.starts_with("npeghol") || base.starts_with("dnpeghol") {
        return None;
    }
    if !d.is_empty() && !base.starts_with("stud") {
        return if ["peg hole", "connector hole", "beam hole", "pin hole", "wheel hole"].iter().any(|w| d.contains(w)) {
            Some(ConnKind::PinHole)
        } else if d.contains("axle hole") {
            Some(ConnKind::AxleHole)
        } else if d.contains("technic axle") || d.trim() == "axle" {
            // Studio 2.26's p/axle.dat is described as plain "Axle"; older libraries say "Technic Axle".
            Some(ConnKind::Axle)
        } else if ["pin 1.0", "pin 0.5", "pin 2.0", "pin middle"].iter().any(|w| d.contains(w)) {
            Some(ConnKind::Pin)
        } else {
            None
        };
    }
    if base.contains("axlehol") || base.starts_with("axl") && base.contains("hol") {
        Some(ConnKind::AxleHole)
    } else if ["peghole", "connhole", "connhol", "beamhole", "pinhole"].iter().any(|p| base.starts_with(p)) {
        Some(ConnKind::PinHole)
    } else if base.starts_with("axle") {
        Some(ConnKind::Axle)
    } else if base.starts_with("connect") || base.starts_with("confric") {
        Some(ConnKind::Pin)
    } else if base.starts_with("stud3") || base.starts_with("stud4") {
        Some(ConnKind::AntiStud) // tube marker; turned into receptacles below
    } else if base.starts_with("stud") && !base.starts_with("studline") {
        Some(ConnKind::Stud)
    } else {
        None
    }
}

// ---------------------------------------------------------------- part geometry

#[derive(Clone, Copy, Debug)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn empty() -> Aabb {
        Aabb { min: Vec3::splat(f32::MAX), max: Vec3::splat(f32::MIN) }
    }
    pub fn add(&mut self, p: Vec3) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }
    pub fn is_empty(&self) -> bool {
        self.min.x > self.max.x
    }
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
    pub fn corners(&self) -> [Vec3; 8] {
        let (a, b) = (self.min, self.max);
        [
            Vec3::new(a.x, a.y, a.z), Vec3::new(b.x, a.y, a.z), Vec3::new(a.x, b.y, a.z), Vec3::new(b.x, b.y, a.z),
            Vec3::new(a.x, a.y, b.z), Vec3::new(b.x, a.y, b.z), Vec3::new(a.x, b.y, b.z), Vec3::new(b.x, b.y, b.z),
        ]
    }
    pub fn transformed(&self, m: &Mat4) -> Aabb {
        let mut o = Aabb::empty();
        for c in self.corners() {
            o.add(m.transform_point3(c));
        }
        o
    }
}

#[derive(Debug, Default, Clone)]
pub struct PartGeom {
    /// Triangles with LDraw colour code (16 = the part's own colour).
    pub tris: Vec<([Vec3; 3], u32)>,
    pub edges: Vec<[Vec3; 2]>,
    pub conns: Vec<Conn>,
    /// Clips, bars and joints the shape shows (`shapes`), until it is known whether Studio lists them.
    pub drawn: Vec<Conn>,
    /// Where walls of a bar's radius go part of the way round, for `shapes::clips`; empty once that is done.
    pub walls: Vec<Conn>,
    /// Its round pieces, for `rounds`; empty once that is done.
    pub rounds: Vec<crate::rounds::Round>,
    /// Holes as long as Studio has them where `conns` has the drawing's, which may lack a rim: for `put_on`.
    pub holes: Vec<Conn>,
    pub bbox: Option<Aabb>,
    /// Bounding box without studs: used for collisions and resting on the ground.
    pub body: Option<Aabb>,
    pub desc: String,
    pub missing: bool,
    /// Studio's collider boxes for the part (centre, half size, axes), when its library has
    /// them: collisions are judged on these, which follow hollow and L-shaped parts closely.
    pub colliders: Vec<(Vec3, Vec3, [Vec3; 3])>,
    /// Studio's library has an empty collider file for the part: it never collides (gears,
    /// tyres, stickers...).
    pub no_collision: bool,
    /// Its spots that can light up.
    pub lamps: Vec<PartLamp>,
    /// Where it connects, as the Connect tool shows it (worked out when first asked for).
    pub spots: std::sync::OnceLock<Vec<crate::spots::Spot>>,
    /// See `spots::mouths`.
    pub mouths: std::sync::OnceLock<Vec<Conn>>,
    /// Points all over its faces, for the cables that go round it (worked out when first asked for).
    pub skin: std::sync::OnceLock<Vec<Vec3>>,
    /// How it goes round its wheels, if it is a rubber tread in one piece.
    pub tread: Option<&'static crate::motion::engine::Loop>,
    /// See `near`.
    pub groups: std::sync::OnceLock<Vec<(Aabb, Vec<u32>)>>,
}

impl PartGeom {
    /// Whether it is a screw. Its bar runs from the underside of its head to its tip, and what it holds
    /// lies against the head. By its name, as a minifig's tools have heads too.
    pub fn screw(&self) -> bool {
        self.desc.split(|c: char| !c.is_alphanumeric()).any(|w| w.eq_ignore_ascii_case("screw")) && self.conns.iter().any(|c| c.kind == ConnKind::Bar)
    }

    /// Points all over its faces (`lay::skin`).
    pub fn skin(&self) -> &[Vec3] {
        self.skin.get_or_init(|| crate::lay::skin(&self.tris))
    }

    /// The faces that may reach into the box `lo..hi` (its own frame). They lie in small groups, each with its
    /// box, so that a part of 80,000 faces isn't gone through for a corner of it.
    fn near(&self, lo: Vec3, hi: Vec3) -> impl Iterator<Item = &[Vec3; 3]> {
        const TOGETHER: usize = 32;
        let groups = self.groups.get_or_init(|| {
            let b = self.bbox();
            let size = (b.max - b.min).max(Vec3::splat(1e-3));
            // Along a line that winds through the part, so that neighbours come together.
            let mut order: Vec<(u32, u32)> = (0..self.tris.len() as u32)
                .map(|k| {
                    let t = &self.tris[k as usize].0;
                    let c = (((t[0] + t[1] + t[2]) / 3.0 - b.min) / size * 1023.0).clamp(Vec3::ZERO, Vec3::splat(1023.0)).as_uvec3();
                    ((0..10).map(|i| ((c.x >> i & 1) << (3 * i)) | ((c.y >> i & 1) << (3 * i + 1)) | ((c.z >> i & 1) << (3 * i + 2))).sum(), k)
                })
                .collect();
            order.sort_unstable();
            order
                .chunks(TOGETHER)
                .map(|c| {
                    let mut b = Aabb::empty();
                    c.iter().flat_map(|(_, k)| self.tris[*k as usize].0).for_each(|p| b.add(p));
                    (b, c.iter().map(|x| x.1).collect())
                })
                .collect()
        });
        groups.iter().filter(move |(b, _)| b.min.cmple(hi).all() && b.max.cmpge(lo).all()).flat_map(|(_, g)| g.iter().map(|k| &self.tris[*k as usize].0))
    }

    /// Whether a ray meets any of its faces.
    pub fn meets(&self, o: Vec3, d: Vec3) -> bool {
        let b = self.bbox();
        let (near, far) = ((b.min - o) / d, (b.max - o) / d);
        let (from, to) = (near.min(far).max_element().max(0.0), near.max(far).min_element());
        from <= to && self.tris.iter().any(|(t, _)| ray_tri(o, d, t).is_some_and(|s| s > 0.0))
    }

    /// The nearest face a ray meets: how many times `d` it is away, and its number.
    pub fn face_at(&self, o: Vec3, d: Vec3) -> Option<(f32, u32)> {
        let mut best: Option<(f32, u32)> = None;
        for (i, (t, _)) in self.tris.iter().enumerate() {
            let n = (t[1] - t[0]).cross(t[2] - t[0]);
            let k = n.dot(d);
            let s = n.dot(t[0] - o) / k;
            let p = o + d * s;
            let inside = || (0..3).all(|e| (t[(e + 1) % 3] - t[e]).cross(p - t[e]).dot(n) >= -1e-4 * n.length_squared());
            if k != 0.0 && s > 0.0 && best.is_none_or(|b| s < b.0) && inside() {
                best = Some((s, i as u32));
            }
        }
        best
    }
}

/// Studio's collider file: one box per line, `9 0` then a 3 x 3 rotation, the centre and the
/// half sizes (LDU, the part's own frame), sometimes a trailing name.
pub fn studio_colliders(text: &str) -> Vec<(Vec3, Vec3, [Vec3; 3])> {
    text.lines()
        .filter_map(|l| {
            let v: Vec<f32> = l.split_whitespace().take(17).filter_map(|t| t.parse().ok()).collect();
            if v.len() < 17 || v[0] != 9.0 {
                return None;
            }
            let r = &v[2..11];
            let axes = [Vec3::new(r[0], r[3], r[6]), Vec3::new(r[1], r[4], r[7]), Vec3::new(r[2], r[5], r[8])];
            Some((Vec3::new(v[11], v[12], v[13]), Vec3::new(v[14], v[15], v[16]).abs(), axes))
        })
        .collect()
}

impl PartGeom {
    pub fn bbox(&self) -> Aabb {
        self.bbox.unwrap_or(Aabb { min: Vec3::splat(-10.0), max: Vec3::splat(10.0) })
    }
    /// How far along (in lengths of `d`, nearer than `limit`) a line from `o` meets the part, in its own frame.
    pub fn met(&self, o: Vec3, d: Vec3, limit: f32) -> Option<f32> {
        let b = self.bbox();
        let (p, q) = ((b.min - o) / d, (b.max - o) / d);
        // (a line along a side of the box gives no number there)
        let span = (0..3).filter(|k| d[*k].abs() > 1e-9).fold((0.0f32, limit), |s, k| (s.0.max(p[k].min(q[k])), s.1.min(p[k].max(q[k]))));
        let beside = (0..3).any(|k| d[k].abs() <= 1e-9 && !(b.min[k]..=b.max[k]).contains(&o[k]));
        if beside || span.0 > span.1 {
            return None;
        }
        let near = self.tris.iter().filter_map(|(t, _)| crate::meshsimplify::ray_tri(o, d, t)).fold(limit, f32::min);
        (near < limit).then_some(near)
    }

    pub fn body(&self) -> Aabb {
        self.body.or(self.bbox).unwrap_or(Aabb { min: Vec3::splat(-10.0), max: Vec3::splat(10.0) })
    }
}

/// Whose places the parts of a model are in. Stud.io keeps some parts in another place than the LDraw
/// library does, shifted or turned, so a line in its .io puts them elsewhere than the same line in an .ldr.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Places {
    #[default]
    Studio,
    LDraw,
}

impl Places {
    /// Those of a model that is, or will be, in this file.
    pub fn of(path: &Path) -> Places {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ["ldr", "mpd", "dat"].contains(&ext.as_str()) { Places::LDraw } else { Places::Studio }
    }

    /// Where the drawing of `part` that lies in these places goes in those of `to`.
    pub fn to(self, to: Places, part: &str) -> Mat4 {
        static MOVED: std::sync::OnceLock<HashMap<&'static str, Mat4>> = std::sync::OnceLock::new();
        if self == to {
            return Mat4::IDENTITY;
        }
        let moved = MOVED.get_or_init(|| {
            include_str!("../assets/moved-parts.txt").lines().filter(|l| !l.starts_with('#')).filter_map(|l| {
                let (name, at) = l.trim().split_once(' ')?;
                let v: Vec<f32> = at.split(' ').filter_map(|v| v.parse().ok()).collect();
                let r = if v.len() == 12 { [v[3], v[4], v[5], v[6], v[7], v[8], v[9], v[10], v[11]] } else { [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] };
                Some((name, Mat4::from_cols_array(&[r[0], r[3], r[6], 0.0, r[1], r[4], r[7], 0.0, r[2], r[5], r[8], 0.0, *v.first()?, *v.get(1)?, *v.get(2)?, 1.0])))
            }).collect()
        });
        match moved.get(norm_name(part).trim_end_matches(".dat")) {
            Some(m) if to == Places::Studio => *m,
            Some(m) => m.inverse(),
            None => Mat4::IDENTITY,
        }
    }

    /// The same model with its parts in the places of `to`: it looks alike there.
    pub fn changed(self, to: Places, doc: &mut Document) {
        if self == to {
            return;
        }
        let own: std::collections::HashSet<String> = doc.submodels().iter().map(|s| norm_name(&s.name)).collect();
        for l in doc.lines.iter_mut() {
            match l {
                Line::Part(p) if !own.contains(&norm_name(&p.name)) => self.changed_part(to, p),
                // (another model that stands on Play's floor)
                Line::Raw(r) if r.starts_with(crate::play::floor::PART) => *r = crate::play::floor::moved(r, self, to).unwrap_or(std::mem::take(r)),
                _ => {}
            }
        }
    }

    pub fn changed_part(self, to: Places, p: &mut PartLine) {
        let back = to.to(self, &p.name);
        if back != Mat4::IDENTITY {
            (p.m, p.orig) = (p.m * back, None);
        }
    }
}

/// A part file as it is read, and whose places its parts are in.
struct Drawing {
    cmds: Vec<weldr::Command>,
    places: Places,
}

pub struct Library {
    pub root: Option<PathBuf>,
    /// Parts shipped inside an .io file's CustomParts folder, keyed by LDraw reference name.
    pub custom: HashMap<String, Vec<u8>>,
    /// A folder of the person's own parts (laid out like an LDraw folder: parts/, p/),
    /// read where it is at runtime.
    pub custom_root: Option<PathBuf>,
    /// The part files there that an installed bundle brought, with what they hold (`flex::hash`).
    pub bundled: Arc<HashMap<String, u64>>,
    /// Parts made in the Brick Creator (searched before everything but the open file's own).
    pub designer_root: Option<PathBuf>,
    pub colours: ColourTable,
    /// Whose places the open model is in: its parts are drawn, and connect, where they are there.
    places: Places,
    cmds: HashMap<String, Option<Arc<Drawing>>>,
    parts: HashMap<String, Arc<PartGeom>>,
}

impl Library {
    pub fn new(root: Option<PathBuf>) -> Library {
        let mut colours = ColourTable::builtin();
        if let Some(r) = &root {
            if let Ok(b) = std::fs::read(r.join("LDConfig.ldr")) {
                colours.load_ldconfig(&b);
            }
        }
        Library { root, custom: HashMap::new(), custom_root: None, bundled: Default::default(), designer_root: None, colours, places: Places::default(), cmds: HashMap::new(), parts: HashMap::new() }
    }

    /// A part that exists only in memory (Brick Creator preview).
    pub fn put_virtual(&mut self, name: &str, bytes: Vec<u8>) {
        let n = norm_name(name);
        self.custom.insert(n.clone(), bytes);
        self.parts.remove(&n);
        self.cmds.remove(&n);
    }

    /// A copy to work with beside this one: with the parts that were used, and of the open file's own files only
    /// those that are `wanted` or weren't used yet. All of them can be many megabytes.
    pub fn copy_with(&self, wanted: impl Fn(&str) -> bool) -> Library {
        Library {
            root: self.root.clone(),
            custom: self.custom.iter().filter(|(k, _)| wanted(k) || !self.parts.contains_key(*k)).map(|(k, v)| (k.clone(), v.clone())).collect(),
            custom_root: self.custom_root.clone(),
            bundled: self.bundled.clone(),
            designer_root: self.designer_root.clone(),
            colours: self.colours.clone(),
            places: self.places,
            cmds: self.cmds.clone(),
            parts: self.parts.clone(),
        }
    }

    /// A part that was made with a copy of this library, ready to be shown.
    pub fn put_made(&mut self, name: &str, bytes: Vec<u8>, shape: Arc<PartGeom>) {
        self.put_virtual(name, bytes);
        self.parts.insert(norm_name(name), shape);
    }

    /// Drops the in-memory parts whose names start with `prefix` (Brick Creator regenerates them).
    pub fn forget_prefix(&mut self, prefix: &str) {
        self.custom.retain(|k, _| !k.starts_with(prefix));
        self.parts.retain(|k, _| !k.starts_with(prefix));
        self.cmds.retain(|k, _| !k.starts_with(prefix));
    }

    /// Forget loaded parts so files written since (Brick Creator) are read again.
    pub fn clear_cache(&mut self) {
        self.parts.clear();
        self.cmds.clear();
    }

    pub fn set_custom_root(&mut self, dir: Option<PathBuf>) {
        self.bundled = Arc::new(dir.as_deref().map(crate::bundle::parts_in).unwrap_or_default());
        self.custom_root = dir;
        self.parts.clear();
        self.cmds.clear();
    }

    pub fn set_custom(&mut self, custom: HashMap<String, Vec<u8>>) {
        self.custom = custom;
        self.parts.clear();
        self.cmds.clear();
    }

    pub fn places(&self) -> Places {
        self.places
    }

    pub fn set_places(&mut self, places: Places) {
        if self.places != places {
            self.places = places;
            self.clear_cache();
        }
    }

    /// A part's Studio side file (`connectivity/<part>.conn` or `collider/<part>.col`), looked
    /// up like the part itself: the open .io's custom parts, Brick Creator's folder, the custom
    /// parts folder (Studio's own keeps them there), Studio's library, then the parts library. Empty files say
    /// nothing and are skipped.
    pub fn side_file(&self, part: &str, folder: &str, ext: &str) -> Option<Vec<u8>> {
        let file = format!("{}.{ext}", norm_name(part).trim_end_matches(".dat").trim_end_matches(".ldr"));
        if let Some(b) = self.installed_side(part, folder, ext) {
            return Some(b).filter(|b| !b.is_empty());
        }
        let from_disk = |root: &Option<PathBuf>| root.as_ref().and_then(|r| std::fs::read(r.join(folder).join(&file)).ok());
        self.custom
            .get(&format!("{folder}/{file}"))
            .cloned()
            .filter(|b| !b.is_empty())
            .or_else(|| from_disk(&self.designer_root).filter(|b| !b.is_empty()))
            .or_else(|| from_disk(&self.custom_root).filter(|b| !b.is_empty()))
            // Studio's own files, also when the parts library is another (the LDraw download).
            .or_else(|| from_disk(&studio_ldraw()).filter(|b| !b.is_empty()))
            .or_else(|| from_disk(&self.root).filter(|b| !b.is_empty()))
    }

    /// The connection or collider file of a part that the open model brings along, as the custom parts folder
    /// has it for the very same part or for a bundle's. The model's is from when it was saved; this one may have
    /// been put right since.
    pub fn installed_side(&self, part: &str, folder: &str, ext: &str) -> Option<Vec<u8>> {
        let n = norm_name(part);
        let (own, root) = (self.custom.get(&n)?, self.custom_root.as_ref()?);
        let side = std::fs::read(root.join(folder).join(n.trim_end_matches(".dat")).with_added_extension(ext)).ok();
        if self.from_bundle(&n).is_some() {
            return Some(side.unwrap_or_default());
        }
        std::fs::read(root.join("parts").join(&n)).ok().filter(|b| b == own)?;
        side
    }

    /// A part that the open model brings along, as an installed bundle has it: that one is shown, as the model's is
    /// from when it was saved and the bundle's may have been drawn anew since. Not if the file was changed after
    /// the bundle came.
    pub fn from_bundle(&self, name: &str) -> Option<Vec<u8>> {
        let n = norm_name(name);
        let (hash, root) = (self.bundled.get(&n)?, self.custom_root.as_ref()?);
        std::fs::read(root.join("parts").join(&n)).ok().filter(|b| crate::flex::hash(b) == *hash)
    }

    /// A part file that isn't the parts library's: the open file's own, the Brick Creator's or
    /// the custom parts folder's.
    pub fn own_file(&self, name: &str) -> Option<Vec<u8>> {
        let n = norm_name(name);
        if let Some(b) = self.custom.get(&n) {
            return Some(self.from_bundle(&n).unwrap_or_else(|| b.clone()));
        }
        if let Some(root) = &self.designer_root {
            if let Ok(b) = std::fs::read(root.join("parts").join(&n)) {
                return Some(b);
            }
        }
        if let Some(root) = &self.custom_root {
            for dir in ["parts", "p", ""] {
                if let Ok(b) = std::fs::read(root.join(dir).join(&n)) {
                    return Some(b);
                }
            }
        }
        None
    }

    pub fn read_file(&self, name: &str) -> Option<Vec<u8>> {
        self.find_file(name).map(|f| f.0)
    }

    /// A part file, and whose places it is in: Stud.io's also for the person's own parts.
    fn find_file(&self, name: &str) -> Option<(Vec<u8>, Places)> {
        let n = norm_name(name);
        if let Some(b) = self.own_file(&n) {
            return Some((b, Places::Studio));
        }
        // The parts library, then Studio's for the parts only it has (the WeDo 2.0 hub), when the
        // library is another one such as the LDraw download.
        let studio = self.root.as_ref().and_then(|_| studio_ldraw());
        for root in self.root.iter().chain(&studio) {
            for dir in ["parts", "p", "models", "unofficial/parts", "unofficial/p", "UnOfficial/parts", "UnOfficial/p"] {
                // (only Studio's library has these beside its parts)
                let whose = || if root.join("connectivity").is_dir() { Places::Studio } else { Places::LDraw };
                let p = root.join(dir).join(&n);
                if let Ok(b) = std::fs::read(&p) {
                    return Some((b, whose()));
                }
                // Case-sensitive file systems: try the name as written.
                let p2 = root.join(dir).join(name.replace('\\', "/"));
                if let Ok(b) = std::fs::read(&p2) {
                    return Some((b, whose()));
                }
            }
        }
        self.ldraw_twin(&n).or_else(|| crate::builtin::part_text(&n).map(|s| s.into_bytes())).map(|b| (b, Places::LDraw))
    }

    /// Stud.io's numbers for parts the LDraw library has under its own: a stand-in that draws
    /// LDraw's part where Stud.io's would sit, for when neither has the file asked for.
    fn ldraw_twin(&self, name: &str) -> Option<Vec<u8>> {
        // Stud.io's number, LDraw's, and the turn and shift from one to the other (measured
        // against Stud.io's own files).
        const TWINS: [(&str, &str, &str, &str); 6] = [
            ("19071c01.dat", "19071.dat", "0 0 0 1 0 0 0 1 0 0 0 1", "Electric Power Functions 2.0 Hub with Battery Box"),
            ("57909b.dat", "57909.dat", "16.375 -24 0 -1 0 0 0 1 0 0 0 -1", "Brick 2 x 2 with Ball Joint and Axlehole"),
            // (under BrickLink's number, with the same rim in the same place)
            ("bl_56145c01.dat", "56145c01.dat", "0 0 0 1 0 0 0 1 0 0 0 1", "Wheel 20 x 30 with Tyre 43.2 x 26"),
            ("62821b.dat", "62821.dat", "0 -36.25 0 0 -1 0 1 0 0 0 0 1", "Technic Differential with One Gear 28 Tooth Bevel"),
            ("57029c01.dat", "57796ac01.dat", "-40 0 -20 0 0 1 0 1 0 -1 0 0", "Technic Competition Cannon with Flat Bottom"),
            ("65151c01.dat", "65151c01-f2.dat", "0 0 0 1 0 0 0 1 0 0 0 1", "Technic Shock Absorber 11L with Internal Spring"),
        ];
        let &(_, twin, at, what) = TWINS.iter().find(|t| t.0 == name)?;
        self.read_file(twin)?;
        Some(format!("0 {what}\n1 16 {at} {twin}\n").into_bytes())
    }

    fn commands(&mut self, name: &str) -> Option<Arc<Drawing>> {
        let n = norm_name(name);
        if let Some(c) = self.cmds.get(&n) {
            return c.clone();
        }
        let parsed = self.find_file(&n).map(|(bytes, places)| {
            let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
            let mut text = String::from_utf8_lossy(body).replace("\r\n", "\n");
            if !text.ends_with('\n') {
                text.push('\n');
            }
            // weldr's file names allow only letters, digits and / \ . - ; references to names
            // with '_' (PartDesigner's pieces, some LDraw parts) are escaped here and restored
            // in `flatten`.
            if text.contains('_') {
                text = text.lines().map(|l| if l.trim_start().starts_with("1 ") { l.replace('_', UNDERSCORE) } else { l.to_string() } + "\n").collect();
            }
            // Newer Stud.io parts say after a surface's corners where its print goes (six more
            // numbers). weldr would skip the whole surface: leave them out.
            let known = |l: &str| match l.trim_start().as_bytes().first() {
                Some(b'3') => Some(11),
                Some(b'4') => Some(14),
                _ => None,
            };
            if text.lines().any(|l| known(l).is_some_and(|n| l.split_whitespace().nth(n).is_some())) {
                text = text
                    .lines()
                    .map(|l| known(l).map_or(l.to_string(), |n| l.split_whitespace().take(n).collect::<Vec<_>>().join(" ")) + "\n")
                    .collect();
            }
            // Direct colours (0x2RRGGBB, decals) are outside weldr's grammar: give them as numbers.
            if text.contains("0x") || text.contains("0X") {
                text = text
                    .lines()
                    .map(|l| {
                        let t: Vec<&str> = l.split_whitespace().collect();
                        match (t.first(), t.get(1).and_then(|c| if c.starts_with("0x") || c.starts_with("0X") { parse_color(c) } else { None })) {
                            (Some(k), Some(c)) if matches!(*k, "1" | "2" | "3" | "4" | "5") => format!("{k} {c} {}\n", t[2..].join(" ")),
                            _ => format!("{l}\n"),
                        }
                    })
                    .collect();
            }
            let by_line = || -> Vec<weldr::Command> {
                text.lines()
                    .filter_map(|l| weldr::parse_raw(format!("{}\n", l.trim()).as_bytes()).ok())
                    .flatten()
                    .collect()
            };
            // One odd line must not lose the whole part: parse line by line when the parser
            // fails, or when it stops early and drops shape lines (some PartDesigner lines
            // make it stop without an error).
            let shape_lines = text.lines().filter(|l| matches!(l.trim_start().as_bytes().first(), Some(b'1'..=b'5'))).count();
            let cmds = match weldr::parse_raw(text.as_bytes()) {
                Ok(c) if c.iter().filter(|c| !matches!(c, weldr::Command::Comment(_))).count() >= shape_lines => c,
                _ => by_line(),
            };
            Arc::new(Drawing { cmds, places })
        });
        self.cmds.insert(n, parsed.clone());
        parsed
    }

    pub fn description(&mut self, name: &str) -> String {
        let d = self.part(name).desc.clone();
        // An old number LDraw renamed ("~Moved to 4287a") reads as the part it became.
        if let Some(to) = d.strip_prefix("~Moved to ") {
            let to = to.trim();
            if !to.is_empty() && !norm_name(to).eq_ignore_ascii_case(&norm_name(name)) {
                let t = self.part(&format!("{to}.dat")).desc.clone();
                if !t.is_empty() && !t.starts_with('~') && !t.starts_with("Missing part") {
                    return t;
                }
            }
        }
        d
    }

    /// The file and the description of the part that a number so described ("~Moved to 32198a") was renamed to.
    fn became(&mut self, desc: &str) -> Option<(String, String)> {
        let (mut n, mut d) = (String::new(), desc.to_string());
        for _ in 0..4 {
            let Some(to) = d.strip_prefix("~Moved to ").map(str::trim).filter(|to| !to.is_empty()) else { break };
            n = norm_name(&format!("{}.dat", to.trim_end_matches(".dat")));
            d = description_of(&self.commands(&n)?.cmds);
        }
        (!n.is_empty() && !d.is_empty()).then_some((n, d))
    }

    /// The file a part is in now: LDraw leaves "~Moved to 32198a" under an old number.
    pub fn now_called(&mut self, name: &str) -> String {
        let mut n = norm_name(name);
        for _ in 0..4 {
            let d = self.part(&n).desc.clone();
            match d.strip_prefix("~Moved to ").map(str::trim).filter(|to| !to.is_empty()) {
                Some(to) => n = norm_name(&format!("{}.dat", to.trim_end_matches(".dat"))),
                None => break,
            }
        }
        n
    }

    /// The same, and where that file's part lies in this one: the old one may have had another middle or another front.
    pub fn moved_to(&mut self, name: &str) -> (String, Mat4) {
        let (mut n, mut at) = (norm_name(name), Mat4::IDENTITY);
        for _ in 0..4 {
            if !self.part(&n).desc.starts_with("~Moved to ") {
                break;
            }
            let [p] = &self.pieces(&n)[..] else { return (self.now_called(name), at) };
            (n, at) = (norm_name(&p.name), at * p.m);
        }
        (n, at)
    }

    /// What the extras say about part `name`, if that `has` what is asked for.
    pub fn extra(&mut self, name: &str, has: impl Fn(&PartExtra) -> bool) -> Option<&'static PartExtra> {
        let n = self.now_called(name);
        // By its file name or its own description, not the name it is shown by.
        let own = self.commands(&n).map(|f| description_of(&f.cmds)).unwrap_or_default();
        [n.trim_end_matches(".dat"), own.trim()].iter().filter_map(|k| part_extras().get(*k)).find(|x| has(x))
    }

    /// The wheels with motors that part `name` has of its own, and the balls it rolls on.
    pub fn own_wheels(&mut self, name: &str) -> (Vec<OwnWheel>, Vec<(Vec3, f32)>) {
        let Some(x) = self.extra(name, |x| !x.wheels.is_empty()) else { return (vec![], vec![]) };
        let there = Places::Studio.to(self.places, &norm_name(name));
        (x.wheels.iter().map(|w| w.moved(&there)).collect(), x.balls.iter().map(|b| (there.transform_point3(b.0), b.1)).collect())
    }

    /// What of part `name` is seen to turn with an engine.
    pub fn own_moves(&mut self, name: &str) -> Option<&'static crate::motion::engine::Moves> {
        self.extra(name, |x| !x.moves.is_empty()).map(|x| &x.moves)
    }

    /// The pieces of a part that turns with an engine, all at once: there are many.
    fn own_moving(&mut self, k: usize, whole: &str, moves: &crate::motion::engine::Moves) -> PartGeom {
        let g = self.part(whole);
        let mut all: Vec<PartGeom> = (0..moves.len()).map(|k| PartGeom { desc: if k == 0 { g.desc.clone() } else { "Moving Piece".into() }, no_collision: g.no_collision, ..PartGeom::default() }).collect();
        g.tris.iter().for_each(|t| all[moves.piece(&t.0)].tris.push(*t));
        g.edges.iter().for_each(|e| all[moves.piece(&e[..])].edges.push(*e));
        for g in &mut all {
            let mut b = Aabb::empty();
            g.tris.iter().flat_map(|t| t.0).for_each(|p| b.add(p));
            if !b.is_empty() {
                (g.bbox, g.body) = (Some(b), Some(b));
            }
        }
        let mut own = PartGeom::default();
        for (n, g) in all.into_iter().enumerate() {
            if n == k {
                own = g;
            } else {
                self.parts.insert(format!("{OWN_PIECE}{n}/{whole}"), Arc::new(g));
            }
        }
        own
    }

    /// Piece `k` of a part with wheels of its own: see `OWN_PIECE`.
    fn own_piece(&mut self, k: usize, whole: &str) -> PartGeom {
        if let Some(m) = self.own_moves(whole) {
            return self.own_moving(k, whole, m);
        }
        let g = self.part(whole);
        let wheels = self.own_wheels(whole).0;
        let mine = |p: &[Vec3]| wheels.iter().position(|w| w.holds(p)).map_or(0, |n| n + 1) == k;
        let mut out = PartGeom {
            tris: g.tris.iter().filter(|t| mine(&t.0)).copied().collect(),
            edges: g.edges.iter().filter(|e| mine(&e[..])).copied().collect(),
            desc: if k == 0 { g.desc.clone() } else { "Wheel with Tyre".into() },
            no_collision: g.no_collision,
            ..PartGeom::default()
        };
        let mut b = Aabb::empty();
        out.tris.iter().flat_map(|t| t.0).for_each(|p| b.add(p));
        if !b.is_empty() {
            (out.bbox, out.body) = (Some(b), Some(b));
        }
        out
    }

    /// The files that part `name` is put together from.
    pub fn pieces(&mut self, name: &str) -> Vec<crate::jointed::Piece> {
        let Some(file) = self.commands(name) else { return vec![] };
        let (own, model) = (file.places, self.places);
        let at = own.to(model, name);
        file.cmds
            .iter()
            .filter_map(|c| match c {
                weldr::Command::SubFileRef(r) => match &r.file {
                    weldr::SubFileRef::UnresolvedRef(s) => {
                        let name = s.replace(UNDERSCORE, "_");
                        Some(crate::jointed::Piece { color: r.color, m: at * mat_from_weldr(r) * model.to(own, &name), name })
                    }
                    weldr::SubFileRef::ResolvedRef(_) => None,
                },
                _ => None,
            })
            .collect()
    }

    pub fn part(&mut self, name: &str) -> Arc<PartGeom> {
        let n = norm_name(name);
        if let Some(p) = self.parts.get(&n) {
            return p.clone();
        }
        if let Some((k, whole)) = n.strip_prefix(OWN_PIECE).and_then(|r| r.split_once('/')).and_then(|(k, w)| Some((k.parse().ok()?, w))) {
            let g = Arc::new(self.own_piece(k, whole));
            self.parts.insert(n.clone(), g.clone());
            return g;
        }
        let mut g = PartGeom::default();
        let mut bbox = Aabb::empty();
        let mut body = Aabb::empty();
        let mut tubes: Vec<Conn> = Vec::new();
        let mut pictures: Vec<String> = Vec::new();
        if let Some(file) = self.commands(&n) {
            g.desc = description_of(&file.cmds);
            pictures.extend(file.cmds.iter().filter_map(|c| match c {
                weldr::Command::Comment(c) if c.text.trim_start().starts_with("PE_TEX_INFO ") => Some(c.text.to_string()),
                _ => None,
            }));
            self.flatten(&n, &file, file.places.to(self.places, &n), 16, false, false, Some(false), 0, &mut g, &mut bbox, &mut body, &mut tubes);
        }
        if g.tris.is_empty() && g.edges.is_empty() {
            g.missing = true;
            g.desc = format!("Missing part {name}");
            let b = Aabb { min: Vec3::new(-10.0, 0.0, -10.0), max: Vec3::new(10.0, 24.0, 10.0) };
            crate::builtin::box_tris(b, &mut g);
            bbox = b;
            body = b;
        }
        if !bbox.is_empty() {
            g.bbox = Some(bbox);
        }
        if !body.is_empty() {
            g.body = Some(body);
        }
        // What an old number is called tells nothing ("~Moved to 3648b"): what it became does.
        let own_desc = std::mem::take(&mut g.desc);
        let (now, desc) = self.became(&own_desc).unwrap_or_else(|| (n.clone(), own_desc.clone()));
        g.desc = desc;
        // A plain cylinder inside an axle hole is the round bore its cross is drawn in, and a shallow
        // one next to it is its rim: neither takes a pin. Other shallow ones are pieces of a deeper
        // pin hole or a hose's rings, or on their own no hole at all.
        let (plain, tubes): (Vec<Conn>, Vec<Conn>) = tubes.into_iter().partition(|c| c.kind == ConnKind::PinHole);
        let (pegs, tubes): (Vec<Conn>, Vec<Conn>) = tubes.into_iter().partition(|c| c.kind != ConnKind::AntiStud);
        let all = g.conns.clone();
        g.conns.retain_mut(|c| {
            if !plain.iter().any(|p| (p.kind, p.pos, p.axis, p.lo, p.hi) == (c.kind, c.pos, c.axis, c.lo, c.hi)) {
                return true;
            }
            let (c0, c1) = c.span_along(c.axis);
            let on_line = |kind: ConnKind| -> Vec<(f32, f32)> {
                let beside = |h: &Conn| (h.pos - c.pos - c.axis * (h.pos - c.pos).dot(c.axis)).length();
                all.iter().filter(|h| h.kind == kind && h.axis.dot(c.axis).abs() > AXIAL_PARALLEL && beside(h) < 0.5).map(|h| h.span_along(c.axis)).collect()
            };
            let (pins, axles) = (on_line(ConnKind::PinHole), on_line(ConnKind::AxleHole));
            let goes_on = |l: &[(f32, f32)]| l.iter().any(|&(h0, h1)| h0 < c1 + 3.0 && h1 > c0 - 3.0 && c1.max(h1) - c0.min(h0) > RIM);
            let inside = axles.iter().any(|&(h0, h1)| h0 < c0 + 1.0 && h1 > c1 - 1.0);
            // A ribbed hose is a row of rings: a pin goes in at its first and its last.
            let row_end = axles.is_empty() && pins.len() > 4 && (pins.iter().all(|h| h.0 > c0 - 0.1) || pins.iter().all(|h| h.1 < c1 + 0.1));
            if !inside && (c1 - c0 >= RIM || goes_on(&pins) || row_end) {
                return true;
            }
            c.kind = ConnKind::AxleHole;
            inside || goes_on(&axles)
        });
        // What the shape alone tells counts where Studio has no file for one of the library's parts.
        let side = self.side_file(&n, "connectivity", "conn");
        // (a part kept under a second number is all another one, or that one's second number)
        // (these are measured on LDraw's drawings)
        let mut known: Vec<Conn> = crate::shapes::of_part(&n, Places::LDraw.to(self.places, &n)).collect();
        let mut as_part = n.clone();
        let mut turned = self.commands(&n).map_or(Mat4::IDENTITY, |f| f.places.to(self.places, &n));
        for _ in 0..4 {
            let Some((whose, (of, m))) = self.commands(&as_part).filter(|_| known.is_empty()).and_then(|f| Some((f.places, only_piece(&f.cmds)?))) else { break };
            known.extend(crate::shapes::of_part(&of, turned * m * Places::LDraw.to(whose, &of)));
            turned = turned * m * self.commands(&of).map_or(Mat4::IDENTITY, |f| f.places.to(whose, &of));
            as_part = of;
        }
        let drawn: Vec<Conn> = std::mem::take(&mut g.drawn).into_iter().chain(known).collect();
        let walls = std::mem::take(&mut g.walls);
        let rounds = std::mem::take(&mut g.rounds);
        let unlisted = side.is_none() && !g.missing && self.own_file(&n).is_none();
        derive_antistuds(&mut g, &tubes, unlisted);
        if unlisted {
            for c in crate::sockets::below(&g.tris) {
                // (the mouth of a pin hole takes a stud as it is)
                if !g.conns.iter().any(|k| k.kind == ConnKind::AntiStud && k.pos.distance(c.pos) < 5.0 || k.holds(&c) || k.kind == ConnKind::AxleHole && k.covers(c.pos - c.axis * 2.0, c.axis)) {
                    g.conns.push(c);
                }
            }
            // (a socket is drawn with the same piece several times)
            for mut c in drawn {
                // A ball turns every way: parts stay upright when one goes in.
                if matches!(c.kind, ConnKind::Joint(1, 2..=5)) {
                    c.axis = Vec3::NEG_Y;
                }
                if !g.conns.iter().any(|k| k.kind == c.kind && k.pos.distance(c.pos) < 0.5) {
                    g.conns.push(c);
                }
            }
            for c in crate::rounds::hub(&g, &rounds) {
                g.conns.push(c);
            }
            for c in crate::shapes::clips(&g, &walls).into_iter().chain(crate::rounds::bars(&g, &rounds)) {
                let same = Conn { kind: if c.kind == ConnKind::Clip { ConnKind::Bar } else { ConnKind::Clip }, ..c };
                // (a wheel pin is as thick as a bar)
                let pin = |k: &Conn| k.kind == ConnKind::Joint(6, 3) && c.kind == ConnKind::Bar && c.covers(k.pos, k.axis);
                if !g.conns.iter().any(|k| k.kind == c.kind && k.joins_axially(&same) || pin(k)) {
                    g.conns.push(c);
                }
            }
            for c in crate::figures::joints(&g) {
                if !g.conns.iter().any(|k| k.kind == c.kind && k.pos.distance(c.pos) < 2.0) {
                    g.conns.push(c);
                }
            }
            for c in crate::rounds::balls(&rounds) {
                if !g.conns.iter().any(|k| (k.kind == c.kind || k.kind.mates(c.kind)) && k.pos.distance(c.pos) < 2.0) {
                    g.conns.push(c);
                }
            }
        }
        derive_gear_bore(&mut g);
        // A cable's plug keeps its studs and the port on top of it. Its underside is in a socket, and
        // the piece of wire some plugs come with is where this cable goes on.
        if crate::flex::is_flex(&n) {
            g.conns.retain(|c| c.kind == ConnKind::Stud || c.kind.wire_end().is_some_and(|w| w.ends_with("Port")));
        }
        // A wire drawn in two pieces where it bends (the Power Functions train motor's) is loose
        // at its last end only.
        let ends = g.conns.clone();
        g.conns.retain(|c| {
            let wire = c.kind.wire_end().is_some_and(|w| w.ends_with("Wire"));
            !wire || !ends.iter().any(|e| e.kind == c.kind && e.pos.distance(c.pos) < 10.0 && (e.pos - c.pos).dot(c.axis) > 0.5)
        });
        // Studio snaps parts with its own connectivity files, beside its parts library (read where
        // it is installed). Connections they list that the geometry didn't show (parts drawn
        // without stud, tube, pin or axle primitives, e.g. 19071c01 the WeDo 2.0 hub, or 44728's
        // underside) are added; ones the geometry already has are kept as they are.
        let from_studio = Places::Studio.to(self.places, &n);
        if !g.missing {
            if let Some(c) = side {
                let figure = crate::figures::is_one(&g.desc);
                for sc in placed(&studio_conns(&c), &from_studio) {
                    if sc.kind == crate::figures::NECK[1] && !figure {
                        continue;
                    }
                    // A Studio joint where the shape already has a hinge point is that hinge.
                    let same = |k: &Conn| k.kind == sc.kind || k.kind == ConnKind::Hinge && matches!(sc.kind, ConnKind::Joint(..));
                    if !g.conns.iter().any(|k| same(k) && k.pos.distance(sc.pos) < 2.0) {
                        g.conns.push(sc);
                    } else if matches!(sc.kind, ConnKind::PinHole | ConnKind::AxleHole) {
                        g.holes.push(sc);
                    }
                }
            }
        }
        if !g.missing {
            if let Some(t) = self.side_file(&n, "collider", "col") {
                g.colliders = studio_colliders(&String::from_utf8_lossy(&t));
                for (mid, _, axes) in &mut g.colliders {
                    (*mid, *axes) = (from_studio.transform_point3(*mid), axes.map(|a| from_studio.transform_vector3(a)));
                }
            } else {
                g.no_collision = studio_ldraw().is_some_and(|r| std::fs::metadata(r.join("collider").join(format!("{}.col", n.trim_end_matches(".dat").trim_end_matches(".ldr")))).is_ok_and(|m| m.len() == 0));
            }
        }
        // Known custom parts: an English name and the connections their own files lack.
        let by_file = [&n, &now].iter().find_map(|n| part_extras().get(n.trim_end_matches(".dat")));
        let by_desc = part_extras().get(g.desc.trim()).filter(|x| !by_file.is_some_and(|f| std::ptr::eq(f, *x)));
        for x in [by_desc, by_file].into_iter().flatten() {
            for (v, col) in g.tris.iter_mut().filter(|t| t.1 == 16) {
                if let Some(c) = x.colors.iter().find(|c| v.iter().all(|p| p.cmpge(c.1).all() && p.cmple(c.2).all())) {
                    *col = c.0;
                }
            }
            for c in &x.conns {
                if let Some(k) = bc_conn_line(c, &from_studio) {
                    g.conns.push(k);
                }
            }
        }
        // The pieces of a universal joint hold on to each other: nothing else goes on where they do.
        let jointed = crate::ujoint::conns(&n);
        if !jointed.is_empty() && !g.missing {
            let own = placed(&jointed, &Places::LDraw.to(self.places, &n));
            g.conns.retain(|c| !matches!(c.kind, crate::ujoint::FORK | crate::ujoint::PEGS) && (c.kind.axial() || own.iter().all(|o| o.pos.distance(c.pos) > 6.0)));
            g.conns.extend(own);
        }
        if g.conns.iter().any(|c| c.kind.in_diff()) {
            g.conns.retain(|c| !matches!(c.kind, ConnKind::Joint(t, s) if STUDIO_DIFF.contains(&(t, s))));
        }
        // Studio lists the mouths of an axle hole as anti-studs too (32271's ends). No stud goes in there,
        // but a pin's tip, which it lists as a stud, would.
        let crosses: Vec<Conn> = g.conns.iter().filter(|c| c.kind == ConnKind::AxleHole).copied().collect();
        g.conns.retain(|c| c.kind != ConnKind::AntiStud || !crosses.iter().any(|h| h.covers(c.pos - c.axis * 2.0, c.axis)));
        // No pin goes into a peg or a stud, but a bar does if it is hollow (11203, the pin 32556b).
        for bore in pegs.iter().filter(|c| c.kind == ConnKind::Bar) {
            if !g.conns.iter().any(|c| c.joins_axially(bore)) {
                g.conns.extend(pegs.iter().filter(|c| c.joins_axially(bore)));
            }
        }
        if !g.missing {
            if let Some(seat) = crate::tyres::seat(n.trim_end_matches(".dat"), &g) {
                crate::tyres::along(&mut g.conns, &seat);
                g.conns.push(seat);
            }
        }
        // Wheels go in a rubber tread as in a tyre, each in its place. (Studio takes some of its ridges for studs.)
        if let Some(t) = [by_file, by_desc].into_iter().flatten().flat_map(|x| &x.moves.loops).find(|l| l.rims.is_some()) {
            g.conns.clear();
            g.holes.clear();
            g.conns.extend(crate::tyres::in_tread(t));
            g.tread = Some(t);
        }
        g.desc = shown_name(&n, &own_desc);
        for p in &pictures {
            crate::partpic::paint(&mut g, p);
        }
        dedupe_conns(&mut g.conns);
        // A collision box drawn up over the part's studs (some custom parts' Studio files) would
        // hit everything set on them: its top comes down to the studs' base.
        for (c, h, ax) in g.colliders.iter_mut() {
            if ax[1].y.abs() < 0.999 {
                continue; // only upright boxes
            }
            let top = c.y - h.y;
            if let Some(base) = g.conns.iter().filter(|k| k.kind == ConnKind::Stud && k.axis.y < -0.99 && (k.pos.x - c.x).abs() < h.x.abs() && (k.pos.z - c.z).abs() < h.z.abs()).map(|k| k.pos.y).find(|b| top < b - 0.1 && top > b - 5.0) {
                let bottom = c.y + h.y;
                h.y = (bottom - base) * 0.5;
                c.y = (bottom + base) * 0.5;
            }
        }
        let a = Arc::new(g);
        self.parts.insert(n, a.clone());
        a
    }

    #[allow(clippy::too_many_arguments)]
    fn flatten(
        &mut self,
        file: &str,
        &Drawing { ref cmds, places }: &Drawing,
        m: Mat4,
        color: u32,
        in_stud: bool,
        in_conn: bool,
        // Whether surfaces are seen from their back, as the wall of a bore is (None: not known).
        inside: Option<bool>,
        depth: u32,
        g: &mut PartGeom,
        bbox: &mut Aabb,
        body: &mut Aabb,
        tubes: &mut Vec<Conn>,
    ) {
        if depth > 32 {
            return;
        }
        let res = |c: u32| if c == 16 { color } else { c };
        let (first_face, mut lamps) = (g.tris.len(), Vec::new());
        let bfc = |c: &weldr::Command, s: &str| matches!(c, weldr::Command::Comment(t) if t.text.trim_start().starts_with(s));
        // Only certified files say which way their surfaces face.
        let inside = inside.filter(|_| cmds.iter().any(|c| bfc(c, "BFC CERTIFY")));
        let mut flip = false;
        for c in cmds {
            let flipped = std::mem::replace(&mut flip, bfc(c, "BFC INVERTNEXT"));
            match c {
                weldr::Command::SubFileRef(r) => {
                    let inside = inside.map(|i| i ^ flipped);
                    let name = match &r.file {
                        weldr::SubFileRef::UnresolvedRef(s) => s.replace(UNDERSCORE, "_"),
                        weldr::SubFileRef::ResolvedRef(_) => continue,
                    };
                    let sub = self.commands(&name);
                    let cm = m * mat_from_weldr(r) * sub.as_ref().map_or(Mat4::IDENTITY, |s| s.places.to(places, &name));
                    // A piece with a socket or a wire's end (LEGO's electric parts share a few).
                    for l in part_extras().get(norm_name(&name).trim_end_matches(".dat")).iter().flat_map(|x| &x.conns) {
                        if let Some(mut c) = bc_conn_line(l, &cm).filter(|c| c.kind.wire_end().is_some()) {
                            c.lo = crate::flex::quarter_turns(&c, crate::flex::plug_up(&cm, &c));
                            g.conns.push(c);
                        }
                    }
                    let desc = sub.as_ref().map(|s| description_of(&s.cmds)).unwrap_or_default();
                    // The outermost connection primitive decides; the pieces it is built from don't.
                    let kind = if in_conn { None } else { classify_primitive(&norm_name(&name), &desc) };
                    // An axle turned inside out is a hole of that shape.
                    let kind = if kind == Some(ConnKind::Axle) && inside == Some(true) { Some(ConnKind::AxleHole) } else { kind };
                    let named = kind.is_some();
                    // Some parts (e.g. Technic plates) draw their holes as plain cylinders of
                    // Technic-hole size; read those as pin holes. One seen from outside is a peg,
                    // a stud or a stop ring instead (Clip), which holds a bar if there is a bore of
                    // that size in it (Bar): `part` puts the two together.
                    let kind = kind.or_else(|| {
                        let base = norm_name(&name);
                        let round = |r: f32| [cm.x_axis, cm.z_axis].iter().all(|a| (a.truncate().length() - r).abs() < 0.35);
                        if in_conn || in_stud || base.rsplit('/').next() != Some("4-4cyli.dat") {
                            None
                        } else if round(6.0) {
                            Some(if inside == Some(false) { ConnKind::Clip } else { ConnKind::PinHole })
                        } else {
                            (round(4.0) && inside == Some(true)).then_some(ConnKind::Bar)
                        }
                    });
                    if !in_conn && !named {
                        g.drawn.extend(crate::shapes::of_piece(&norm_name(&name), &cm));
                        if let Some(inside) = inside.filter(|_| !in_stud) {
                            g.rounds.extend(crate::rounds::of_piece(&norm_name(&name), &cm, inside));
                        }
                        if inside == Some(true) && !in_stud {
                            g.walls.extend(crate::shapes::round_wall(&norm_name(&name), &cm));
                        }
                    }
                    let first_tri = g.tris.len();
                    if let Some(sub) = sub {
                        let stud = in_stud || kind == Some(ConnKind::Stud);
                        let conn = in_conn || kind.is_some();
                        self.flatten(&norm_name(&name), &sub, cm, res(r.color), stud, conn, inside, depth + 1, g, bbox, body, tubes);
                    }
                    if let Some(k) = kind {
                        let axis = cm.transform_vector3(Vec3::NEG_Y).normalize_or_zero();
                        // A stud is 4 LDU tall (top at its y -4) and what sits on it rests 4 LDU
                        // below its top. Studs stretched along their axis (3660's front row is
                        // stud2a at y 4 scaled 2: base lowered to the slope, top level with the
                        // others) are measured from the top, not from their lowered base.
                        let pos = if k == ConnKind::Stud {
                            cm.transform_point3(Vec3::new(0.0, -4.0, 0.0)) - axis * 4.0
                        } else {
                            cm.transform_point3(Vec3::ZERO)
                        };
                        // How far the pin / axle / hole runs along its axis, from its own geometry.
                        let (mut lo, mut hi) = (0.0f32, 0.0f32);
                        // (and an underside tube, drawn 4 long)
                        if k == ConnKind::AntiStud {
                            hi = cm.transform_vector3(Vec3::Y * 4.0).length();
                        } else if k.axial() {
                            for (v, _) in &g.tris[first_tri..] {
                                for p in v {
                                    let t = (*p - pos).dot(axis);
                                    lo = lo.min(t);
                                    hi = hi.max(t);
                                }
                            }
                        }
                        let conn = Conn { kind: k, pos, axis, lo, hi };
                        // (`part` sees to the plain cylinders once it has all holes)
                        if k == ConnKind::AntiStud || !named {
                            tubes.push(conn);
                        }
                        if !matches!(k, ConnKind::AntiStud | ConnKind::Clip | ConnKind::Bar) {
                            g.conns.push(conn);
                        }
                    }
                }
                weldr::Command::Triangle(t) => {
                    let v = t.vertices.map(|p| m.transform_point3(v3(&p)));
                    add_tri(g, v, res(t.color), in_stud, bbox, body);
                }
                weldr::Command::Quad(q) => {
                    let v = q.vertices.map(|p| m.transform_point3(v3(&p)));
                    add_tri(g, [v[0], v[1], v[2]], res(q.color), in_stud, bbox, body);
                    add_tri(g, [v[0], v[2], v[3]], res(q.color), in_stud, bbox, body);
                }
                weldr::Command::Line(l) => {
                    g.edges.push(l.vertices.map(|p| m.transform_point3(v3(&p))));
                }
                // A connection with no LDraw primitive (clips, bars, handles), written by the
                // Brick Creator: `0 !BC_CONN <Kind> x y z ax ay az lo hi`. A light: `0 !BC_LAMP`.
                weldr::Command::Comment(c) => {
                    if let Some(l) = c.text.trim().strip_prefix("!BC_LAMP ") {
                        lamps.extend(Lamp::read(l));
                    } else if let Some(conn) = bc_conn_line(&c.text, &m).filter(|_| !in_conn) {
                        g.conns.push(conn);
                    }
                }
                _ => {}
            }
        }
        let lamps = crate::lamp::of_file(lamps, file, &description_of(cmds), part_extras());
        if !lamps.is_empty() {
            crate::lamp::find(g, first_face, lamps, &m, color);
        }
    }
}

fn add_tri(g: &mut PartGeom, v: [Vec3; 3], color: u32, in_stud: bool, bbox: &mut Aabb, body: &mut Aabb) {
    for p in v {
        bbox.add(p);
        if !in_stud {
            body.add(p);
        }
    }
    g.tris.push((v, color));
}

/// Anti-studs come from the part's own geometry: if it has top studs or underside tubes
/// (stud3/stud4 primitives) and its footprint is a whole number of studs, every stud-grid
/// position on the bottom face is a receptacle.
/// `unlisted`: Studio has nothing on the part, so its underside is looked at more closely. A groove round
/// the bottom edge (tiles, jumpers) doesn't make it narrower, and a part with neither studs nor tubes
/// (the 1 x 1 tile) takes a stud where its walls stand round one.
fn derive_antistuds(g: &mut PartGeom, tubes: &[Conn], unlisted: bool) {
    let has_studs = g.conns.iter().any(|c| c.kind == ConnKind::Stud);
    let Some(b) = g.body else { return };
    let bare = !has_studs && tubes.is_empty();
    if bare && !unlisted {
        return;
    }
    // The underside's own outline: the points at the bottom face's height (a handle or arm
    // sticking out higher up doesn't widen it), else the whole body.
    let mut foot = Aabb::empty();
    for (v, _) in &g.tris {
        for p in v {
            if (p.y - b.max.y).abs() < 0.5 && (0..3).all(|k| p[k] >= b.min[k] - 0.01 && p[k] <= b.max[k] + 0.01) {
                foot.add(*p);
            }
        }
    }
    let whole = |v: f32| (v / 20.0).round() >= 1.0 && (v - (v / 20.0).round() * 20.0).abs() < 1.5;
    if unlisted && !foot.is_empty() {
        for k in [0, 2] {
            let (full, cut) = (b.max[k] - b.min[k], foot.max[k] - foot.min[k]);
            if whole(full) && full - cut < GROOVE {
                (foot.min[k], foot.max[k]) = (b.min[k], b.max[k]);
            }
        }
    }
    let b = if foot.is_empty() { b } else { Aabb { min: Vec3::new(foot.min.x, b.min.y, foot.min.z), max: Vec3::new(foot.max.x, b.max.y, foot.max.z) } };
    let (w, d) = (b.max.x - b.min.x, b.max.z - b.min.z);
    if !whole(w) || !whole(d) {
        // Narrower than one stud (4592's 16 LDU round base is stud4a turned upside down): each
        // upright tube is a receptacle at the body's bottom, under the tube. In hair or a hat, which hang
        // down round it, it is one where the tube ends.
        if w < 20.0 && d < 20.0 {
            for t in tubes.iter().filter(|t| t.axis.y.abs() > 0.99) {
                let end = t.pos.y + (t.axis.y * t.hi).max(0.0);
                let y = if b.max.y - end > TUBE_SHORT { end } else { b.max.y };
                g.conns.push(Conn { kind: ConnKind::AntiStud, pos: Vec3::new(t.pos.x, y, t.pos.z), axis: Vec3::Y, lo: 0.0, hi: 0.0 });
            }
        }
        return;
    }
    let (nx, nz) = ((w / 20.0).round() as i32, (d / 20.0).round() as i32);
    if nx * nz > 400 {
        return;
    }
    // Round the middle: a figure's legs are a little narrower than the two studs they stand on. What is only
    // that much off the half-stud grid of the library's parts (a sticker, a rounded end) is on it.
    let on_grid = |v: f32| if (v - (v / 10.0).round() * 10.0).abs() < 0.6 { (v / 10.0).round() * 10.0 } else { v };
    let (x0, z0) = (on_grid(b.center().x - 10.0 * (nx - 1) as f32), on_grid(b.center().z - 10.0 * (nz - 1) as f32));
    for i in 0..nx {
        for k in 0..nz {
            let pos = Vec3::new(x0 + 20.0 * i as f32, b.max.y, z0 + 20.0 * k as f32);
            if !bare || walls_round_stud(g, pos) {
                g.conns.push(Conn { kind: ConnKind::AntiStud, pos, axis: Vec3::Y, lo: 0.0, hi: 0.0 });
            }
        }
    }
}

/// A tube may end this much above the bottom of the part and still stand on the stud's brick.
const TUBE_SHORT: f32 = 4.5;

/// A groove round a tile's bottom edge takes this much off its width, both sides together.
const GROOVE: f32 = 2.5;

/// Whether a stud at `p` on the underside finds room (it is 4 high and 6 in radius) and walls on at least
/// three sides that hold it.
fn walls_round_stud(g: &PartGeom, p: Vec3) -> bool {
    let free = |o: Vec3, d: Vec3| g.face_at(o, d).map_or(f32::MAX, |f| f.0);
    let inside = p - Vec3::Y * 2.0;
    let sides = [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z].map(|d| free(inside, d));
    free(p + Vec3::Y, Vec3::NEG_Y) > 4.5 && sides.iter().all(|s| *s > 5.0) && sides.iter().filter(|s| **s < 7.0).count() >= 3
}

/// The one piece a file consists of, and how it lies in it; `None` when there is more to it.
fn only_piece(cmds: &[weldr::Command]) -> Option<(String, Mat4)> {
    use weldr::Command::{Line, OptLine, Quad, SubFileRef, Triangle};
    let mut drawn = cmds.iter().filter(|c| matches!(c, SubFileRef(_) | Line(_) | Triangle(_) | Quad(_) | OptLine(_)));
    match (drawn.next(), drawn.next()) {
        (Some(weldr::Command::SubFileRef(r)), None) => match &r.file {
            weldr::SubFileRef::UnresolvedRef(s) => Some((norm_name(&s.replace(UNDERSCORE, "_")), mat_from_weldr(r))),
            weldr::SubFileRef::ResolvedRef(_) => None,
        },
        _ => None,
    }
}

/// A part file's description: its first comment. A file that sits inside a model (an .io's
/// CustomParts: Studio embeds its own copies of primitives there) starts with `0 FILE name`
/// first, which is skipped; "Hi-Res " (Studio's high-resolution primitives) is dropped so the
/// copy reads like the library's own.
fn description_of(cmds: &[weldr::Command]) -> String {
    for c in cmds {
        let weldr::Command::Comment(c) = c else { break };
        let t = c.text.trim();
        if t.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("FILE ")) {
            continue;
        }
        return t.strip_prefix("Hi-Res ").unwrap_or(t).to_string();
    }
    String::new()
}

/// The axis of a flat round part (gear, wheel, tyre): the thin way through its body box, as
/// (local axis, thickness, longest side across). `None` when the part is not disc-shaped.
fn disc_axis(g: &PartGeom) -> Option<(Vec3, f32, f32)> {
    let b = g.body?;
    let ext = b.max - b.min;
    let mut order = [0usize, 1, 2];
    order.sort_by(|&p, &q| ext[p].total_cmp(&ext[q]));
    let (thin, mid, wide) = (ext[order[0]], ext[order[1]], ext[order[2]]);
    // Two sides of nearly one length and a clearly shorter third: a disc, turning about the third.
    if thin > 0.9 * mid || wide - mid > 0.15 * wide {
        return None;
    }
    let mut axis = Vec3::ZERO;
    axis[order[0]] = 1.0;
    Some((axis, thin, wide))
}

/// Whether a part is a tyre by itself, not a wheel with its tyre on ("Wheel Rim ... with Tyre ...").
pub fn is_tyre(desc: &str) -> bool {
    let d = desc.to_lowercase();
    d.split(" with ").next().is_some_and(|d| d.split(|c: char| !c.is_alphanumeric()).any(|w| w == "tyre" || w == "tire"))
}

/// The tyres in `inst`, each with the part it is pressed on. Tyres have no connection points; the wheel is
/// the widest round part on the same axis that fills at least half of the tyre's width.
pub fn tyres_on_wheels(lib: &mut Library, inst: &[Instance]) -> Vec<(usize, usize)> {
    struct Round {
        centre: Vec3,
        axis: Vec3,
        half: f32,
        across: f32,
    }
    let tyre: Vec<bool> = inst.iter().map(|i| is_tyre(&lib.description(&i.name))).collect();
    if !tyre.contains(&true) {
        return vec![];
    }
    // The ways each part is round: two sides of nearly one length, about the third.
    let round: Vec<Vec<Round>> = inst
        .iter()
        .map(|i| {
            let Some(b) = lib.part(&i.name).body else { return vec![] };
            let cols = [i.m.x_axis, i.m.y_axis, i.m.z_axis].map(|c| c.truncate());
            let size: [f32; 3] = std::array::from_fn(|k| (b.max - b.min)[k] * cols[k].length());
            (0..3)
                .filter_map(|k| {
                    let (p, q) = (size[(k + 1) % 3], size[(k + 2) % 3]);
                    ((p - q).abs() <= 0.15 * p.max(q)).then(|| Round { centre: i.m.transform_point3(b.center()), axis: cols[k].normalize_or_zero(), half: size[k] / 2.0, across: p.max(q) })
                })
                .collect()
        })
        .collect();
    let on = |t: &Round, w: &Round| {
        let off = w.centre - t.centre;
        let along = off.dot(t.axis);
        let shared = t.half.min(along + w.half) - (-t.half).max(along - w.half);
        // (a train wheel's flange is wider than its tyre)
        t.axis.dot(w.axis).abs() > 0.99 && (off - t.axis * along).length() < 2.0 && shared >= t.half && w.across < 1.4 * t.across
    };
    (0..inst.len())
        .filter(|t| tyre[*t])
        .filter_map(|t| {
            let wheels = (0..inst.len()).filter(|w| !tyre[*w]).flat_map(|w| round[w].iter().map(move |r| (w, r)));
            let best = wheels.filter(|(_, r)| round[t].iter().any(|t| on(t, r))).max_by(|a, b| a.1.across.total_cmp(&b.1.across));
            best.map(|(w, _)| (t, w))
        })
        .collect()
}

/// A few gears (3648a/b, 24505) build their centre bore from unmarked subparts, so no primitive
/// says "axle hole" even though the description does. Put the hole on the disc's own axis.
fn derive_gear_bore(g: &mut PartGeom) {
    let d = g.desc.to_lowercase();
    let says_hole = d.contains("axle hole") || d.contains("axlehole");
    if !says_hole || d.contains("without") || d.contains("axleholes") || d.contains("axle holes") || g.conns.iter().any(|c| c.kind == ConnKind::AxleHole) {
        return;
    }
    let (Some((axis, thick, _)), Some(b)) = (disc_axis(g), g.body) else { return };
    g.conns.push(Conn { kind: ConnKind::AxleHole, pos: b.center(), axis, lo: -thick / 2.0, hi: thick / 2.0 });
}

/// A plain cylinder less deep than this may be no more than a rim.
const RIM: f32 = 3.5;

fn dedupe_conns(c: &mut Vec<Conn>) {
    let mut out: Vec<Conn> = Vec::new();
    for x in c.drain(..) {
        // Same point, same direction: one connection covering both lengths.
        match out.iter_mut().find(|o| o.kind == x.kind && crate::ujoint::in_line(&o, &x) && o.pos.distance(x.pos) < 0.5 && (!x.kind.axial() || o.axis.dot(x.axis) > 0.99)) {
            Some(o) => {
                o.lo = o.lo.min(x.lo);
                o.hi = o.hi.max(x.hi);
            }
            None => out.push(x),
        }
    }
    *c = out;
}

// ---------------------------------------------------------------- instances & checks

/// One placed part after expanding submodels.
#[derive(Clone, Debug)]
pub struct Instance {
    /// Line in the edited submodel this instance belongs to.
    pub line: usize,
    pub step: usize,
    pub m: Mat4,
    pub color: u32,
    pub name: String,
    pub glow: Option<Arc<Lights>>,
    /// Instances with one of these in common are glued together (`glue::pairs`).
    pub glue: Option<Arc<Vec<u64>>>,
}

pub fn collect_instances(doc: &Document, sm: &SubModel) -> Vec<Instance> {
    collect(doc, sm).into_iter().map(|i| i.1).collect()
}

/// The line of each instance's own part, which for those of a submodel is in there.
pub fn own_lines(doc: &Document, sm: &SubModel) -> Vec<usize> {
    collect(doc, sm).into_iter().map(|i| i.0).collect()
}

fn collect(doc: &Document, sm: &SubModel) -> Vec<(usize, Instance)> {
    let subs: HashMap<String, Vec<usize>> = doc
        .submodels()
        .into_iter()
        .filter(|s| !s.name.is_empty())
        .map(|s| (norm_name(&s.name), doc.parts_with_steps(&s).into_iter().map(|p| p.0).collect()))
        .collect();
    let mut out = Vec::new();
    for (i, step) in doc.parts_with_steps(sm) {
        let p = doc.part(i).unwrap();
        expand(doc, &subs, p, p.m, p.color, None, (0, crate::glue::held(&None, 0, p.glue)), (i, i), step, 0, &mut out);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn expand(doc: &Document, subs: &HashMap<String, Vec<usize>>, p: &PartLine, m: Mat4, color: u32, light: Option<Glow>, (place, glue): (u64, Option<Arc<Vec<u64>>>), (line, own): (usize, usize), step: usize, depth: u32, out: &mut Vec<(usize, Instance)>) {
    let light = p.glow.as_ref().and_then(|g| g.whole).or(light);
    if depth < 16 {
        if let Some(sub) = subs.get(&norm_name(&p.name)) {
            let place = crate::glue::within(place, own);
            for &j in sub {
                let q = doc.part(j).unwrap();
                let c = if q.color == 16 { color } else { q.color };
                expand(doc, subs, q, m * q.m, c, light, (place, crate::glue::held(&glue, place, q.glue)), (line, j), step, depth + 1, out);
            }
            return;
        }
    }
    out.push((own, Instance { line, step, m, color, name: p.name.clone(), glow: Lights::inherit(p.glow.as_ref(), light), glue }));
}

#[derive(Clone, Debug)]
pub struct Warning {
    pub kind: &'static str,
    pub text: String,
    pub lines: Vec<usize>,
}

pub fn world_conns(lib: &mut Library, inst: &Instance) -> Vec<Conn> {
    placed(&lib.part(&inst.name).conns, &inst.m)
}

pub fn placed(conns: &[Conn], m: &Mat4) -> Vec<Conn> {
    conns.iter().map(|c| Conn { pos: m.transform_point3(c.pos), axis: m.transform_vector3(c.axis).normalize_or_zero(), ..*c }).collect()
}

/// The whole pin, axle or hole that `c` is a piece of: parts list them in pieces end to end (an
/// axle's with notches between). A pin's two halves point apart and stay two.
pub fn whole(conns: &[Conn], c: &Conn) -> Conn {
    let gap = if c.kind == ConnKind::Axle { 4.0 } else { 0.5 };
    let mut w = *c;
    loop {
        let was = (w.lo, w.hi);
        for k in conns.iter().filter(|k| k.kind == c.kind) {
            let (off, way) = (k.pos - c.pos, k.axis.dot(c.axis));
            let at = off.dot(c.axis);
            if (if c.kind == ConnKind::Pin { way } else { way.abs() }) < AXIAL_PARALLEL || (off - c.axis * at).length() > AXIAL_SIDE_TOLERANCE {
                continue;
            }
            let (p, q) = (at + way.signum() * k.lo, at + way.signum() * k.hi);
            if p.min(q) <= w.hi + gap && p.max(q) >= w.lo - gap {
                (w.lo, w.hi) = (w.lo.min(p.min(q)), w.hi.max(p.max(q)));
            }
        }
        if (w.lo, w.hi) == was {
            return w;
        }
    }
}

/// A part's connections in the world, its holes as deep as they really are.
pub fn deep_conns(lib: &mut Library, i: &Instance) -> Vec<Conn> {
    let g = lib.part(&i.name);
    [placed(&g.conns, &i.m), placed(&g.holes, &i.m)].concat()
}

/// How far the holes on the line of `s` reach from `from` along `d`, one against the other: what a screw
/// holds already, or what lies on the hole it goes into.
pub fn stacked(conns: &[Conn], s: &Conn, from: f32, d: Vec3) -> f32 {
    let on_line = |c: &&Conn| {
        let off = c.pos - s.pos;
        c.kind.axial() && !c.kind.male() && c.axis.dot(d).abs() > AXIAL_PARALLEL && (off - d * off.dot(d)).length() < AXIAL_SIDE_TOLERANCE
    };
    let mut spans: Vec<(f32, f32)> = conns.iter().filter(on_line).map(|c| c.span_along(d)).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    spans.iter().fold(from, |to, s| if s.0 < to + 0.5 { to.max(s.1) } else { to })
}

/// The way into hole `h` of part `i` and how deep it is, when it has only one: towards the end that a
/// wall of the part closes (in the library's parts within 3 LDU of the hole's end, or not for 4).
pub fn way_in(lib: &mut Library, i: &Instance, h: &Conn) -> Option<(Vec3, f32)> {
    let back = i.m.inverse();
    let own = Conn { pos: back.transform_point3(h.pos), axis: back.transform_vector3(h.axis).normalize_or_zero(), ..*h };
    closed_end(&lib.part(&i.name), &own).map(|(into, deep)| (i.m.transform_vector3(into).normalize_or_zero(), deep))
}

/// `way_in` for a hole of part `g` in the part's own frame.
pub fn closed_end(g: &PartGeom, h: &Conn) -> Option<(Vec3, f32)> {
    let (pos, axis) = (h.pos, h.axis);
    let (u, v) = axis.any_orthonormal_pair();
    // Seen from the hole, the part's faces that a shaft in it may meet.
    let faces: Vec<[Vec3; 3]> = g.tris.iter().map(|(t, _)| t.map(|p| p - pos)).filter(|t| [u, v].iter().all(|d| t.iter().any(|p| p.dot(*d) < 5.0) && t.iter().any(|p| p.dot(*d) > -5.0))).collect();
    let free = |o: Vec3, d: Vec3| faces.iter().filter_map(|t| ray_tri(o, d, t)).fold(f32::MAX, f32::min);
    // How far from `o` along `d` a shaft gets: by lines round the middle, where a part's shape often has a
    // seam, and by a ring of them, as the bore may go on too narrow for it (a cross leaves some of those free).
    let middle = |o: Vec3, d: Vec3| [(0.37, 0.21), (-0.41, 0.33), (0.29, -0.47)].map(|(x, y)| free(o + u * x + v * y, d)).into_iter().fold(f32::MAX, f32::min);
    let ring = |o: Vec3, d: Vec3| (0..16).map(|k| Vec2::from_angle(k as f32 * std::f32::consts::FRAC_PI_8 + 0.1) * 4.8).map(|p| free(o + u * p.x + v * p.y, d)).fold(0.0, f32::max);
    let (at_lo, at_hi) = (axis * (h.lo - 1.0), axis * (h.hi + 1.0));
    // Blocked at both ends the ring says nothing: the hole is only roughly drawn.
    let rough = ring(at_lo, axis).max(ring(at_hi, -axis)) < 4.0;
    let first = |o: Vec3, d: Vec3| if rough { middle(o, d) } else { middle(o, d).min(ring(o, d)) };
    // A wall inside it, short of the end that is listed: it is as deep as it is open from its mouth.
    let (a, b) = (first(at_lo, axis) - 1.0, first(at_hi, -axis) - 1.0);
    if a.max(b) < h.hi - h.lo - 1.0 && (a - b).abs() > 1.0 {
        return Some((if a > b { axis } else { -axis }, a.max(b)));
    }
    let wall = |out: Vec3, end: f32| Some(first(out * (end - 1.0), out) - 1.0).filter(|f| *f < 3.5);
    let (into, past) = match (wall(-axis, -h.lo), wall(axis, h.hi)) {
        (None, Some(past)) => (h.axis, past),
        (Some(past), None) => (-h.axis, past),
        _ => return None,
    };
    // Holes are whole or half studs deep; where only the drawing lists one its last 2 LDU, a rim, may
    // be missing.
    let len = h.hi - h.lo;
    Some((into, len.max(((len + past + 0.05) / 10.0).floor() * 10.0)))
}

/// The move that puts part `i` with its pin, axle, bar, clip or hole `a` on `b` of part `on`: turned by
/// the smaller turn (`over`: the other way round), then slid to where it stops. A pin goes in up to
/// its collar, and neither pin nor axle through a hole's closed end; where the parts show no such
/// stop `insertion_slide` says. `None` when it only goes in the other way round.
/// A screw goes in up to its head, or to what it holds already: for that `moving` and `staying` are all
/// connections of what moves (as it is held) and of what doesn't. A clip or a hand holds a bar over its
/// whole width, as far as the bar is long enough.
pub fn put_on(lib: &mut Library, (i, a, moving): (&Instance, &Conn, &[Conn]), (on, b, staying): (&Instance, &Conn, &[Conn]), over: bool) -> Option<Mat4> {
    let want = if (a.axis.dot(b.axis) >= 0.0) != over { b.axis } else { -b.axis };
    let turn = Mat4::from_quat(Quat::from_rotation_arc(a.axis.normalize(), want.normalize()));
    let t = Mat4::from_translation(b.pos) * turn * Mat4::from_translation(-a.pos);
    let (i, a) = (&Instance { m: t * i.m, ..i.clone() }, &Conn { pos: b.pos, axis: want, ..*a });
    let slide = insertion_slide(&world_conns(lib, i), a, b);
    let as_is = Some(Mat4::from_translation(slide) * t);
    let shaft_moves = a.kind.male();
    let (mine, other) = (whole(&deep_conns(lib, i), a), whole(&deep_conns(lib, on), b));
    let (s, h, shafted, holed) = if shaft_moves { (mine, other, i, on) } else { (other, mine, on, i) };
    let pin = s.kind == ConnKind::Pin;
    let screw = s.kind == ConnKind::Bar && lib.part(&shafted.name).screw();
    if s.kind == ConnKind::Bar && !screw {
        let side = if shaft_moves { 1.0 } else { -1.0 };
        let by = slide.dot(s.axis) * side;
        let ((s0, s1), (h0, h1)) = (s.span_along(s.axis), h.span_along(s.axis));
        // How far each end of the bar is out over the hole's.
        let (lo, hi) = (h0 - s0 - by, s1 + by - h1);
        let (short, long) = if s1 - s0 < h1 - h0 { (lo.max(0.0), hi.max(0.0)) } else { ((-hi).max(0.0), (-lo).max(0.0)) };
        return Some(Mat4::from_translation(slide + s.axis * (short - long) * side) * t);
    }
    if !pin && !screw && s.kind != ConnKind::Axle {
        return as_is;
    }
    // What closes a hole for a pin may have a narrower one in it that a screw goes on through.
    let conns = deep_conns(lib, holed);
    let on_through = |into: Vec3| screw && { let end = h.span_along(into).1; stacked(&conns, &h, end, into) > end + 0.5 };
    let closed = way_in(lib, holed, &h).filter(|c| !on_through(c.0));
    // Pieces shorter than a plate is thick are often no pin hole at all.
    if !screw && closed.is_none() && (!pin || h.hi - h.lo < 7.5) {
        return as_is;
    }
    let into = closed.map_or(s.axis, |c| c.0);
    let ((s0, s1), (h0, h1), at) = (s.span_along(into), h.span_along(into), b.pos.dot(into));
    let mut by = f32::INFINITY;
    if (pin || screw) && s.axis.dot(into) < 0.0 {
        return None;
    }
    if screw {
        let turned = placed(moving, &t);
        let (held, met) = if shaft_moves { (&turned[..], staying) } else { (staying, &turned[..]) };
        by = -stacked(met, &s, -h0, -into) - stacked(held, &s, s0, into);
    } else if pin {
        // On a pin that stays, as many holes' lengths out from the collar as the mouse is.
        let holes = |len: f32| (len / (h1 - h0) + 0.01).floor();
        by = h0 - s0 - if shaft_moves { 0.0 } else { holes(at - s0).min(holes(s1 - s0) - 1.0).max(0.0) * (h1 - h0) };
    } else {
        // An axle's end that its part goes on past (an axle pin's collar) is no tip.
        let (body, back) = (lib.part(&shafted.name).body(), shafted.m.inverse());
        let reach = |d: Vec3| {
            let l = back.transform_vector3(d);
            (body.min * l).max(body.max * l).element_sum() + shafted.m.w_axis.truncate().dot(d)
        };
        let (tip, far_tip) = (reach(into) < s1 + 1.0, reach(-into) < 1.0 - s0);
        if far_tip && (!tip || !shaft_moves && at - s0 < s1 - at) {
            return None;
        }
        if !tip {
            return as_is;
        }
    }
    if let Some((_, deep)) = closed {
        by = by.min(h0 + deep - s1);
    }
    Some(Mat4::from_translation(into * if shaft_moves { by } else { -by }) * t)
}

/// Whether the part with hole `y` is pushed over pin `x` past where the pin starts, into the part it
/// stands on. A pin that is a part of its own has only a collar there.
fn past_base(lib: &mut Library, (on, x): (&Instance, &Conn), (holed, y): (&Instance, &Conn)) -> bool {
    if x.kind != ConnKind::Pin || y.span_along(x.axis).0 > x.span_along(x.axis).0 - 4.0 {
        return false;
    }
    let far = |c: Vec3| { let off = on.m.transform_point3(c) - x.pos; (off - x.axis * off.dot(x.axis)).length() };
    lib.part(&on.name).body().corners().into_iter().map(far).fold(0.0, f32::max) > 16.0 && !lib.part(&holed.name).missing
}

/// How far apart (LDU) a stud and its anti-stud (or two hinge halves) may be and still join.
const POINT_TOLERANCE: f32 = 2.0;

fn point_cell(p: Vec3) -> (i32, i32, i32) {
    ((p.x / POINT_TOLERANCE).floor() as i32, (p.y / POINT_TOLERANCE).floor() as i32, (p.z / POINT_TOLERANCE).floor() as i32)
}

/// How far (LDU) a pin or axle may sit off a hole's centre line and still count as in it:
/// well under the 6 LDU hole radius, and 1/8 of the 20 LDU spacing between holes.
pub const AXIAL_SIDE_TOLERANCE: f32 = 2.5;

/// How deep (LDU) two parts threaded on one axle may sit inside each other's box.
const NEST_DEPTH: f32 = 6.0;

/// On one axle, a part whose radius is this many times smaller than the other's (a bush in a
/// rim) may sit anywhere inside it.
const NEST_RADII: f32 = 1.5;

/// A pin or axle joins a hole only when their axes are this close to parallel (cosine, ~5.7°).
const AXIAL_PARALLEL: f32 = 0.995;

/// Hole points are looked up in cells this wide, so a pin or axle on any line (not only along
/// an axis: wheels tilt, steering turns) finds the holes near it without comparing every pair.
const HOLE_CELL: f32 = 20.0;
/// How far past its own ends a pin or axle looks for a hole's point: the longest hole (a
/// hub or a bush) is about this long, and its point sits on one face.
const HOLE_REACH: f32 = 30.0;

fn hole_cell(p: Vec3) -> (i32, i32, i32) {
    ((p.x / HOLE_CELL).floor() as i32, (p.y / HOLE_CELL).floor() as i32, (p.z / HOLE_CELL).floor() as i32)
}

fn neighbour_cells() -> impl Iterator<Item = (i32, i32, i32)> {
    (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| (x, y, z))))
}

/// Pairs of instances that overlap on purpose, from `connectivity`.
#[derive(Default)]
pub struct Overlaps {
    /// A pin or axle sits inside the other part's hole: no collision at all.
    pub pinned: std::collections::HashSet<(usize, usize)>,
    /// Both are threaded on the same pin or axle (the pair maps to its direction): they may
    /// nest a little along it.
    pub nested: HashMap<(usize, usize), (Vec3, Vec3, bool)>,
    /// Every joined pair (lower index first) with the clutch weight of each connection
    /// between them (see `clutch_weight`); the clutch-power test reads these.
    pub links: HashMap<(usize, usize), Vec<f32>>,
    /// Pairs that only glue holds together (`glue::pairs`).
    pub glued: Vec<(usize, usize)>,
    /// Doors in their frames: a point of the hinge and its axis.
    pub hinged: HashMap<(usize, usize), (Vec3, Vec3)>,
}

/// How much one connection holds, on the scale of Studio's clutch-power test:
/// a stud in an anti-stud 1, a Technic pin in its hole 3, an axle in an axle hole strong when
/// it lies flat and 0.1 standing upright (it slides out), anything that turns freely 0.5.
/// `a` is the pin/axle side for axial pairs; the axis is in LDraw space (Y down).
pub fn clutch_weight(a: &Conn, b: &Conn) -> f32 {
    use ConnKind::*;
    match (a.kind, b.kind) {
        (Stud, AntiStud) | (AntiStud, Stud) => 1.0,
        (Pin, PinHole) | (PinHole, Pin) => 3.0,
        (Axle, AxleHole) | (AxleHole, Axle) => (400.0 * (1.0 - a.axis.normalize_or_zero().y.abs()).powi(4)).max(0.1),
        // Studio's ConnectivityType Hinge (262144) adds 1.
        (Hinge, Hinge) | (Joint(..), Joint(..)) => 1.0,
        _ => 0.5,
    }
}

/// Which connected group each instance belongs to (a representative index per group), and
/// the pairs that overlap on purpose (pinned, meshing, nested on one axle).
pub fn connectivity(lib: &mut Library, inst: &[Instance]) -> (Vec<usize>, Overlaps) {
    let n = inst.len();
    // Connections: union-find over matching connection points.
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], x: usize) -> usize {
        let mut r = x;
        while p[r] != r {
            r = p[r];
        }
        p[x] = r;
        r
    }
    // Studs meet anti-studs at the same point. Pins and axles meet holes on the same axis
    // line: real LDraw puts hole points on the hole faces and the pin point at its middle.
    let mut points: Vec<(usize, Conn)> = Vec::new();
    // Pins and axles, and holes bucketed by where their point is (cells of HOLE_CELL LDU).
    let mut males: Vec<(usize, Conn)> = Vec::new();
    let mut holes: HashMap<(i32, i32, i32), Vec<(usize, Conn)>> = HashMap::new();
    // The open ends of pin holes, which take a stud as well.
    let mut mouths: Vec<(usize, Conn)> = Vec::new();
    // Parts joined by a pin or axle sit inside each other's holes: not a collision.
    let mut pinned: std::collections::HashSet<(usize, usize)> = Default::default();
    // Parts threaded on the same pin or axle may nest (a bush in a rim's hub): they get more
    // room along it.
    let mut nested: HashMap<(usize, usize), (Vec3, Vec3, bool)> = HashMap::new();
    for (pi, i) in inst.iter().enumerate() {
        mouths.extend(placed(crate::spots::mouths(&lib.part(&i.name)), &i.m).into_iter().map(|c| (pi, c)));
        for c in world_conns(lib, i) {
            match c.kind {
                ConnKind::Pin | ConnKind::Axle | ConnKind::Bar => males.push((pi, c)),
                ConnKind::PinHole | ConnKind::AxleHole | ConnKind::Clip => holes.entry(hole_cell(c.pos)).or_default().push((pi, c)),
                _ => points.push((pi, c)),
            }
        }
    }
    let join = |parent: &mut Vec<usize>, a: usize, b: usize| {
        let (ra, rb) = (find(parent, a), find(parent, b));
        parent[ra] = rb;
    };
    let mut links: HashMap<(usize, usize), Vec<f32>> = HashMap::new();
    // Joints (hinges, minifig arms, ball joints...) often sit at half units (12.5, 9.5), where two
    // copies of one spot can round different ways: they meet by distance instead of by cell.
    let mut joint_pairs: std::collections::HashSet<(usize, usize)> = Default::default();
    let mut hinged: HashMap<(usize, usize), (Vec3, Vec3)> = HashMap::new();
    let (joints, points): (Vec<(usize, Conn)>, Vec<(usize, Conn)>) = points.into_iter().partition(|c| matches!(c.1.kind, ConnKind::Joint(..)));
    for a in 0..joints.len() {
        for b in a + 1..joints.len() {
            let ((pa, ca), (pb, cb)) = (joints[a], joints[b]);
            if pa != pb && ca.kind.mates(cb.kind) && crate::ujoint::in_line(&ca, &cb) && ca.pos.distance(cb.pos) < if ca.kind.ball() { crate::motion::BALL } else { 1.0 } {
                join(&mut parent, pa, pb);
                let pair = (pa.min(pb), pa.max(pb));
                pinned.insert(pair);
                joint_pairs.insert(pair);
                if matches!(ca.kind, ConnKind::Joint(6, 96 | 97)) {
                    hinged.entry(pair).or_insert((ca.pos, ca.axis));
                }
                links.entry(pair).or_default().push(clutch_weight(&ca, &cb));
            }
        }
    }
    // The two forks of a universal joint reach round each other.
    for a in joints.iter().filter(|j| j.1.kind == crate::ujoint::FORK) {
        for b in joints.iter().filter(|j| j.1.kind == crate::ujoint::FORK && j.0 > a.0 && j.1.pos.distance(a.1.pos) < 1.0) {
            pinned.insert((a.0, b.0));
        }
    }
    let slid = crate::motion::slide::find(lib, inst).into_iter().flat_map(|s| s.beside.into_iter().map(move |p| (s.rack, p)));
    for (a, b) in crate::chain::joined(lib, inst).into_iter().chain(slid) {
        join(&mut parent, a, b);
        pinned.insert((a.min(b), a.max(b)));
    }
    // Studs and the like meet when their points are within POINT_TOLERANCE of each other (Studio
    // lets a model sit a little off the grid), looked up in cells of that width.
    let flat = points;
    let mut cells: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
    for (k, (_, c)) in flat.iter().enumerate() {
        cells.entry(point_cell(c.pos)).or_default().push(k);
    }
    for (ka, (pa, ca)) in flat.iter().enumerate() {
        let (cx, cy, cz) = point_cell(ca.pos);
        for (dx, dy, dz) in neighbour_cells() {
            for &kb in cells.get(&(cx + dx, cy + dy, cz + dz)).into_iter().flatten() {
                let (pb, cb) = &flat[kb];
                if kb <= ka || pa == pb || ca.pos.distance(cb.pos) >= POINT_TOLERANCE {
                    continue;
                }
                let off_axis = (ca.kind == ConnKind::Hinge || ca.kind.rolls()) && ca.axis.dot(cb.axis).abs() < AXIAL_PARALLEL;
                if ca.kind.mates(cb.kind) && !off_axis {
                    join(&mut parent, *pa, *pb);
                    let pair = (*pa.min(pb), *pa.max(pb));
                    // A hinge's ball sits in the other part's socket, a rim in its tyre: not a collision.
                    if ca.kind.pivot() || ca.kind.rolls() {
                        pinned.insert(pair);
                    }
                    if !(ca.kind == ConnKind::Hinge && joint_pairs.contains(&pair)) {
                        links.entry(pair).or_default().push(clutch_weight(ca, cb));
                    }
                }
            }
        }
    }
    for (pa, m) in &mouths {
        let (cx, cy, cz) = point_cell(m.pos);
        for (dx, dy, dz) in neighbour_cells() {
            for &k in cells.get(&(cx + dx, cy + dy, cz + dz)).into_iter().flatten() {
                let (pb, c) = &flat[k];
                if pa == pb || c.kind != ConnKind::Stud || c.axis.dot(m.axis) > -AXIAL_PARALLEL || c.pos.distance(m.pos) >= POINT_TOLERANCE {
                    continue;
                }
                // A pin's tip is listed as a stud too: it only touches the hole beyond its own.
                let own = males.partition_point(|x| x.0 < *pb);
                if !males[own..].iter().take_while(|x| x.0 == *pb).any(|x| x.1.holds(c)) {
                    join(&mut parent, *pa, *pb);
                    links.entry((*pa.min(pb), *pa.max(pb))).or_default().push(clutch_weight(m, c));
                }
            }
        }
    }
    // Pins and axles look for holes on their line (a little sideways), along their whole length
    // and a hole's own length beyond it; the line may point any way, not only along an axis.
    // Pins and axles end to end in one hole part (an axle joiner): male parts per hole part.
    let mut through: HashMap<usize, Vec<(usize, Conn)>> = HashMap::new();
    for (pa, x) in &males {
        let (a0, a1) = x.span_along(x.axis);
        let here = x.pos.dot(x.axis);
        let mut cells: std::collections::HashSet<(i32, i32, i32)> = Default::default();
        let mut t = a0 - HOLE_REACH;
        while t <= a1 + HOLE_REACH + HOLE_CELL * 0.5 {
            let p = x.pos + x.axis * (t.min(a1 + HOLE_REACH) - here);
            let (cx, cy, cz) = hole_cell(p);
            for (dx, dy, dz) in neighbour_cells() {
                cells.insert((cx + dx, cy + dy, cz + dz));
            }
            t += HOLE_CELL * 0.5;
        }
        let mut threaded: Vec<usize> = Vec::new();
        for cell in cells {
            for (pb, y) in holes.get(&cell).into_iter().flatten() {
                if pa != pb && x.joins_axially(y) {
                    join(&mut parent, *pa, *pb);
                    if !past_base(lib, (&inst[*pa], x), (&inst[*pb], y)) {
                        pinned.insert((*pa.min(pb), *pa.max(pb)));
                    }
                    links.entry((*pa.min(pb), *pa.max(pb))).or_default().push(clutch_weight(x, y));
                    threaded.push(*pb);
                    through.entry(*pb).or_default().push((*pa, *x));
                }
            }
        }
        for (k, &p) in threaded.iter().enumerate() {
            for &q in &threaded[k + 1..] {
                if p != q {
                    nested.insert((p.min(q), p.max(q)), (x.axis, x.pos, x.kind != ConnKind::Bar));
                }
            }
        }
    }
    // Two axles meeting inside one joiner touch end to end on one line: not a collision.
    for ms in through.values() {
        for (k, (p, x)) in ms.iter().enumerate() {
            for (q, y) in &ms[k + 1..] {
                let off = y.pos - x.pos;
                if p != q && x.axis.dot(y.axis).abs() >= AXIAL_PARALLEL && (off - x.axis * off.dot(x.axis)).length() <= AXIAL_SIDE_TOLERANCE {
                    pinned.insert((*p.min(q), *p.max(q)));
                }
            }
        }
    }
    // Not every tyre lies on a rim of its size: one sits around whatever is on the same axis.
    // It joins any part that has a bore or axle on its axis inside its width; that part
    // lies within the tyre, which is not a collision. Meshing gears overlap by design.
    struct Disc {
        at: usize,
        centre: Vec3,
        axis: Vec3,
        half_width: f32,
        radius: f32,
        tyre: bool,
    }
    let mut discs: Vec<Disc> = Vec::new();
    for (pi, i) in inst.iter().enumerate() {
        let g = lib.part(&i.name);
        let d = g.desc.to_lowercase();
        let tyre = d.split(|c: char| !c.is_alphanumeric()).any(|w| w == "tyre" || w == "tire");
        if !(tyre || d.contains("gear") && !d.contains("rack")) {
            continue;
        }
        if let (Some((axis, thick, across)), Some(b)) = (disc_axis(&g), g.body) {
            let w = i.m.transform_vector3(axis);
            let scale = w.length().max(1e-6);
            discs.push(Disc { at: pi, centre: i.m.transform_point3(b.center()), axis: w / scale, half_width: thick * scale / 2.0, radius: across * scale / 2.0, tyre });
        }
    }
    for t in discs.iter().filter(|d| d.tyre) {
        let along = t.centre.dot(t.axis);
        for (pj, j) in inst.iter().enumerate().filter(|(pj, _)| *pj != t.at) {
            let on_axis = world_conns(lib, j).into_iter().any(|c| {
                let off = c.pos - t.centre;
                if !c.kind.axial() || c.axis.dot(t.axis).abs() < 0.95 || (off - t.axis * off.dot(t.axis)).length() > 3.0 {
                    return false;
                }
                let (c0, c1) = c.span_along(t.axis);
                c1.min(along + t.half_width) - c0.max(along - t.half_width) > 0.5 || c1 - c0 < 0.1 && (c0 - along).abs() <= t.half_width
            });
            if on_axis {
                join(&mut parent, t.at, pj);
                pinned.insert((t.at.min(pj), t.at.max(pj)));
                // A tyre pressed on a rim: Studio's "anything else" weight (its own rim has it already).
                links.entry((t.at.min(pj), t.at.max(pj))).or_insert_with(|| vec![0.5]);
            }
        }
    }
    let gears: Vec<&Disc> = discs.iter().filter(|d| !d.tyre).collect();
    for (a, ga) in gears.iter().enumerate() {
        for gb in &gears[a + 1..] {
            let off = gb.centre - ga.centre;
            let apart = (off - ga.axis * off.dot(ga.axis)).length();
            let reach = ga.radius + gb.radius;
            // Parallel axes, side by side at about the sum of the radii, in the same plane.
            if ga.axis.dot(gb.axis).abs() > 0.95 && apart >= 0.6 * reach && apart <= reach + 2.0 && off.dot(ga.axis).abs() < ga.half_width + gb.half_width {
                pinned.insert((ga.at.min(gb.at), ga.at.max(gb.at)));
            }
        }
    }
    let glued = crate::glue::pairs(inst);
    glued.iter().for_each(|&(a, b)| join(&mut parent, a, b));
    let roots = (0..n).map(|i| find(&mut parent, i)).collect();
    (roots, Overlaps { pinned, nested, links, glued, hinged })
}

/// A part's body box in the world, kept as turned (centre, half sizes, three unit axes).
struct Obb {
    c: Vec3,
    h: Vec3,
    a: [Vec3; 3],
}

impl Obb {
    /// The body box of `g` placed by `m`, each half size reduced by `shrink`.
    fn new(g: &PartGeom, m: &Mat4, shrink: f32) -> Obb {
        let b = g.body();
        let half = (b.max - b.min) * 0.5;
        let cols = [m.x_axis.truncate(), m.y_axis.truncate(), m.z_axis.truncate()];
        let len = cols.map(|v| v.length().max(1e-9));
        Obb {
            c: m.transform_point3(b.center()),
            h: (Vec3::new(half.x * len[0], half.y * len[1], half.z * len[2]) - Vec3::splat(shrink)).max(Vec3::ZERO),
            a: [cols[0] / len[0], cols[1] / len[1], cols[2] / len[2]],
        }
    }

    /// One of Studio's collider boxes placed by `m`, each half size reduced by `shrink`.
    fn from_box(b: &(Vec3, Vec3, [Vec3; 3]), m: &Mat4, shrink: f32) -> Obb {
        let a = b.2.map(|v| m.transform_vector3(v));
        let len = a.map(|v| v.length().max(1e-9));
        Obb {
            c: m.transform_point3(b.0),
            h: (Vec3::new(b.1.x * len[0], b.1.y * len[1], b.1.z * len[2]) - Vec3::splat(shrink)).max(Vec3::ZERO),
            a: [a[0] / len[0], a[1] / len[1], a[2] / len[2]],
        }
    }

    fn radius(&self, d: Vec3) -> f32 {
        (0..3).map(|k| self.h[k] * self.a[k].dot(d).abs()).sum()
    }

    /// Separating-axis test: the boxes overlap when no face or edge direction separates them.
    fn overlaps(&self, o: &Obb) -> bool {
        let t = o.c - self.c;
        // Too far apart to meet however they are turned: so are most of two parts' many boxes.
        if t.length() > self.h.length() + o.h.length() {
            return false;
        }
        // One after the other, as mostly one of the first already separates them.
        let edges = self.a.into_iter().flat_map(|p| o.a.into_iter().map(move |q| p.cross(q)));
        self.a.into_iter().chain(o.a).chain(edges).all(|d| {
            let l = d.length();
            l < 1e-4 || t.dot(d).abs() / l < (self.radius(d) + o.radius(d)) / l
        })
    }
}

/// Whether the surfaces of two placed parts cut through each other inside `lo..hi` (world):
/// an edge of one passes through a face of the other, both ends more than `DEPTH` LDU from
/// it, so faces that only touch or rest on each other don't count.
fn surfaces_cross(ga: &PartGeom, ma: &Mat4, gb: &PartGeom, mb: &Mat4, lo: Vec3, hi: Vec3) -> bool {
    surfaces_cross_by(ga, ma, gb, mb, lo, hi, 1.5)
}

/// Whether two parts are pushed into each other by more than `OWN_DEPTH`, by their shapes alone.
pub fn bodies_cross(ga: &PartGeom, ma: &Mat4, gb: &PartGeom, mb: &Mat4, lo: Vec3, hi: Vec3) -> bool {
    surfaces_cross_by(ga, ma, gb, mb, lo, hi, OWN_DEPTH) || in_line_cross(ga, ma, gb, mb)
}

/// Whether two moving parts have gone more than `depth` into each other. By their shapes, as a box that stands for
/// something round sticks out when it turns; Studio's boxes only add what shapes of tiny faces don't show.
pub fn moved_into(ga: &PartGeom, ma: &Mat4, gb: &PartGeom, mb: &Mat4, depth: f32) -> bool {
    let (x, y) = (ga.body().transformed(ma), gb.body().transformed(mb));
    let (lo, hi) = (x.min.max(y.min), x.max.min(y.max));
    if (hi - lo).min_element() <= depth || !Obb::new(ga, ma, depth / 2.0).overlaps(&Obb::new(gb, mb, depth / 2.0)) {
        return false;
    }
    let boxes = |g: &PartGeom, m: &Mat4| g.colliders.iter().map(|c| Obb::from_box(c, m, depth / 2.0)).collect::<Vec<_>>();
    let boxes_meet = || {
        let (pa, pb) = (boxes(ga, ma), boxes(gb, mb));
        pa.iter().any(|x| pb.iter().any(|y| x.overlaps(y)))
    };
    surfaces_cross_by(ga, ma, gb, mb, lo, hi, depth) || in_line_cross(ga, ma, gb, mb) || surfaces_cross_by(ga, ma, gb, mb, lo, hi, 0.4) && boxes_meet()
}

/// `bodies_cross` for two parts that stand in line with each other.
fn in_line_cross(ga: &PartGeom, ma: &Mat4, gb: &PartGeom, mb: &Mat4) -> bool {
    // Bricks in line with each other: the edges of one run along the borders of the other's faces and
    // pass through none. How deep they are in each other shows once one is moved a little sideways.
    let back = ma.inverse() * *mb;
    let in_line = [back.x_axis, back.y_axis, back.z_axis].iter().all(|v| v.truncate().abs().max_element() > 0.9999);
    let (a, b) = (ga.body(), gb.body().transformed(&back));
    let deep = a.max.min(b.max) - a.min.max(b.min);
    if !in_line || deep.min_element() <= OWN_DEPTH {
        return false;
    }
    // One in the other's place: their faces lie on each other all round.
    let (low, high) = ((a.min - b.min).abs(), (a.max - b.max).abs());
    if low.max(high).max_element() < 1.0 {
        return true;
    }
    // Only along the sides that lie in one plane: along the others it would change how deep they are in.
    const ASIDE: f32 = 0.2;
    let aside = Vec3::select(low.min(high).cmplt(Vec3::splat(ASIDE)), Vec3::splat(ASIDE), Vec3::ZERO);
    // Only where an outer edge of one runs along the outer border of the other's side, in those planes.
    // Tight fits (a post in a hollow stud, a motor in a frame) lie on each other elsewhere.
    let in_planes = |p: Vec3| (0..3).all(|k| aside[k] == 0.0 || low[k] < ASIDE && (p[k] - a.min[k]).abs() < 0.5 || high[k] < ASIDE && (p[k] - a.max[k]).abs() < 0.5);
    let border = |p: Vec3, b: &Aabb| (0..3).filter(|k| (p[*k] - b.min[*k]).abs().min((p[*k] - b.max[*k]).abs()) < 0.5).count() >= 2;
    // Each with its box, and only where the two parts' boxes meet: nothing is pierced anywhere else.
    type Side = ([Vec3; 3], Vec3, Vec3);
    let (from, to) = (a.min.max(b.min) - 1.0, a.max.min(b.max) + 1.0);
    let sides = |g: &PartGeom, m: &Mat4, b: &Aabb| -> Vec<Side> {
        let on_side = |t: &[Vec3; 3]| (0..3).any(|k| [b.min[k], b.max[k]].iter().any(|s| t.iter().all(|p| (p[k] - s).abs() < 0.1)));
        let boxed = |t: [Vec3; 3]| (t, t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
        let own = Aabb { min: from, max: to }.transformed(&m.inverse());
        g.near(own.min - 0.1, own.max + 0.1).map(|t| t.map(|p| m.transform_point3(p))).filter(on_side).map(boxed).filter(|t| t.1.cmple(to).all() && t.2.cmpge(from).all()).collect()
    };
    let (ta, tb) = (sides(ga, &Mat4::IDENTITY, &a), sides(gb, &back, &b));
    let through = |edges: &[Side], faces: &[Side], by: Vec3| {
        edges.iter().any(|(e, e0, e1)| {
            let (e, e0, e1) = (e.map(|p| p + by), *e0 + by - 0.01, *e1 + by + 0.01);
            faces.iter().any(|(t, t0, t1)| e0.cmple(*t1).all() && t0.cmple(e1).all() && pierced(&e, t, OWN_DEPTH).is_some_and(|x| in_planes(x) && border(x, &a) && border(x, &b)))
        })
    };
    through(&tb, &ta, aside) || through(&ta, &tb, -aside)
}

/// Where an edge of `e` passes through triangle `t` (well inside its edges), reaching more than `depth`
/// past it on both sides.
fn pierced(e: &[Vec3; 3], t: &[Vec3; 3], depth: f32) -> Option<Vec3> {
    let n = (t[1] - t[0]).cross(t[2] - t[0]);
    let len = n.length();
    if len < 1e-6 {
        return None;
    }
    let n = n / len;
    (0..3).find_map(|k| {
        let (p, q) = (e[k], e[(k + 1) % 3]);
        let (dp, dq) = ((p - t[0]).dot(n), (q - t[0]).dot(n));
        if !(dp > depth && dq < -depth || dp < -depth && dq > depth) {
            return None;
        }
        let x = p + (q - p) * (dp / (dp - dq));
        (0..3).all(|j| (t[(j + 1) % 3] - t[j]).cross(x - t[j]).dot(n) > 0.01 * len.sqrt()).then_some(x)
    })
}

/// surfaces_cross with the depth an edge must reach past a face on both sides.
fn surfaces_cross_by(ga: &PartGeom, ma: &Mat4, gb: &PartGeom, mb: &Mat4, lo: Vec3, hi: Vec3, depth: f32) -> bool {
    // World triangles meeting the region, each with its box.
    let near = |g: &PartGeom, m: &Mat4| -> Vec<([Vec3; 3], Vec3, Vec3)> {
        let own = Aabb { min: lo, max: hi }.transformed(&m.inverse());
        g.near(own.min - 0.1, own.max + 0.1)
            .filter_map(|t| {
                let w = t.map(|v| m.transform_point3(v));
                let (a, b) = (w[0].min(w[1]).min(w[2]), w[0].max(w[1]).max(w[2]));
                (a.cmple(hi).all() && b.cmpge(lo).all()).then_some((w, a, b))
            })
            .collect()
    };
    let (ta, mut tb) = (near(ga, ma), near(gb, mb));
    // In order along the longest side of the region (parts that lie against each other are all at one place
    // across it), so that each of the one's triangles meets only those of the other beside it.
    let k = (hi - lo).max_position();
    tb.sort_by(|p, q| p.1[k].total_cmp(&q.1[k]));
    let widest = tb.iter().map(|t| t.2[k] - t.1[k]).fold(0.0, f32::max);
    let beside = |a: &([Vec3; 3], Vec3, Vec3)| &tb[tb.partition_point(|b| b.1[k] < a.1[k] - widest)..tb.partition_point(|b| b.1[k] <= a.2[k])];
    // An edge reaches past a face on both sides only when it is that long: with tiny faces few are.
    let long = |t: &([Vec3; 3], Vec3, Vec3)| (0..3).any(|j| t.0[j].distance_squared(t.0[(j + 1) % 3]) > 4.0 * depth * depth);
    let long_b: Vec<([Vec3; 3], Vec3, Vec3)> = tb.iter().filter(|t| long(t)).copied().collect();
    let widest_b = long_b.iter().map(|t| t.2[k] - t.1[k]).fold(0.0, f32::max);
    let beside_b = |a: &([Vec3; 3], Vec3, Vec3)| &long_b[long_b.partition_point(|b| b.1[k] < a.1[k] - widest_b)..long_b.partition_point(|b| b.1[k] <= a.2[k])];
    // Beside its own sides a part may be this far in the other: a brick that ends at a step in the part
    // below only touches it, although the step's edge comes up through the brick's rim.
    const BESIDE: f32 = 1.5;
    let side = |g: &PartGeom, m: &Mat4| {
        let b = g.body();
        let edge = ((b.max - b.min) / 4.0).min(Vec3::splat(BESIDE));
        (b.min + edge, b.max - edge, *m, m.inverse())
    };
    let (sa, sb) = (side(ga, ma), side(gb, mb));
    // The way from `x` to where the part's box, that much smaller, begins; not along the face's normal.
    let inward = |x: Vec3, n: Vec3, (low, high, m, back): &(Vec3, Vec3, Mat4, Mat4)| {
        let (p, n) = (back.transform_point3(x), back.transform_vector3(n).normalize_or_zero().abs());
        let d = p.clamp(*low, *high) - p;
        m.transform_vector3(Vec3::select(n.cmpgt(Vec3::splat(0.7)), Vec3::ZERO, d))
    };
    type Tri = ([Vec3; 3], Vec3, Vec3);
    let passes = |e: &[Vec3; 3], t: &[Vec3; 3], of: &(Vec3, Vec3, Mat4, Mat4)| {
        let n = (t[1] - t[0]).cross(t[2] - t[0]);
        pierced(e, t, depth).filter(|x| inward(*x, n, of).length() < 1e-3).map(|x| (x, n))
    };
    let through = |(e, e0, e1): &Tri, (t, t0, t1): &Tri, own: &(Vec3, Vec3, Mat4, Mat4), faces: &[Tri], of: &(Vec3, Vec3, Mat4, Mat4)| {
        e0.cmple(*t1).all()
            && t0.cmple(*e1).all()
            && passes(e, t, of).is_some_and(|(x, n)| {
                let by = inward(x, n, own);
                by.length() < 1e-3 || faces.iter().any(|f| passes(&e.map(|p| p + by), &f.0, of).is_some())
            })
    };
    ta.iter().any(|a| long(a) && beside(a).iter().any(|b| through(a, b, &sa, &tb, &sb)) || beside_b(a).iter().any(|b| through(b, a, &sb, &ta, &sa)))
}

/// One judged placement for `--compare-collisions`: the two parts, Studio's collider boxes'
/// verdict and BrickCraft's own (the parts' shapes alone).
pub struct Verdict {
    pub parts: (String, String),
    pub studio: bool,
    pub own: bool,
    /// BrickCraft's verdict at each depth of DEPTHS.
    pub own_at: Vec<bool>,
    /// As the model has it (not nudged).
    pub as_placed: bool,
}

/// How far parts may sink into each other when no Studio boxes judge them (see `DEPTHS`).
pub const OWN_DEPTH: f32 = 3.5;

/// Depths the comparison tries (LDU an edge must pass a face by on both sides).
pub const DEPTHS: [f32; 8] = [1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0];

/// For every pair of parts in `inst` close enough to touch, as placed and nudged 2 and 4 LDU
/// each way along each axis: whether Studio's collider boxes overlap, and whether BrickCraft's
/// shape test (`surfaces_cross`) says they collide. Pairs joined by a pin, axle or hinge, and
/// parts without Studio boxes, are left out. Studio's files are only read here, as the answer key.
pub fn compare_verdicts(lib: &mut Library, inst: &[Instance]) -> Vec<Verdict> {
    let (_, overlaps) = connectivity(lib, inst);
    let geoms: Vec<Arc<PartGeom>> = inst.iter().map(|i| lib.part(&i.name)).collect();
    let mut nudges = vec![Vec3::ZERO];
    for d in [2.0, -2.0, 4.0, -4.0] {
        nudges.extend([Vec3::X * d, Vec3::Y * d, Vec3::Z * d]);
    }
    let mut out = Vec::new();
    for a in 0..inst.len() {
        for b in a + 1..inst.len() {
            let (ga, gb) = (&geoms[a], &geoms[b]);
            if ga.colliders.is_empty() || gb.colliders.is_empty() || overlaps.pinned.contains(&(a, b)) || inst[a].line == inst[b].line {
                continue;
            }
            let (ba, bb) = (ga.body().transformed(&inst[a].m), gb.body().transformed(&inst[b].m));
            if ba.min.cmpgt(bb.max + Vec3::splat(6.0)).any() || bb.min.cmpgt(ba.max + Vec3::splat(6.0)).any() {
                continue;
            }
            let sa: Vec<Obb> = ga.colliders.iter().map(|c| Obb::from_box(c, &inst[a].m, 0.25)).collect();
            for n in &nudges {
                let mb = Mat4::from_translation(*n) * inst[b].m;
                if !Obb::new(ga, &inst[a].m, 1.5).overlaps(&Obb::new(gb, &mb, 1.5)) {
                    continue;
                }
                let sb: Vec<Obb> = gb.colliders.iter().map(|c| Obb::from_box(c, &mb, 0.25)).collect();
                let studio = sa.iter().any(|x| sb.iter().any(|y| x.overlaps(y)));
                let bb = gb.body().transformed(&mb);
                let own_at: Vec<bool> = DEPTHS.iter().map(|d| surfaces_cross_by(ga, &inst[a].m, gb, &mb, ba.min.max(bb.min), ba.max.min(bb.max), *d)).collect();
                out.push(Verdict { parts: (inst[a].name.clone(), inst[b].name.clone()), studio, own: own_at[4], own_at, as_placed: *n == Vec3::ZERO });
            }
        }
    }
    out
}

fn overlap(lib: &mut Library, a: &Instance, b: &Instance) -> Warning {
    Warning { kind: "Collision", text: format!("{} and {} overlap", lib.description(&a.name), lib.description(&b.name)), lines: vec![a.line, b.line] }
}

/// Whether door `b` is turned into the edge of its frame `a` on the hinge that joins them (a point and its
/// axis): they cut through each other as they are, but not at every turn.
fn turned_into(ga: &PartGeom, ma: &Mat4, gb: &PartGeom, mb: &Mat4, (at, axis): (Vec3, Vec3)) -> bool {
    let cross = |mb: &Mat4| {
        let (x, y) = (ga.body().transformed(ma), gb.body().transformed(mb));
        let (lo, hi) = (x.min.max(y.min), x.max.min(y.max));
        lo.cmplt(hi).all() && bodies_cross(ga, ma, gb, mb, lo, hi)
    };
    let turned = |eighths: i32| {
        let turn = Quat::from_axis_angle(axis.normalize(), eighths as f32 * std::f32::consts::FRAC_PI_4);
        Mat4::from_translation(at) * Mat4::from_quat(turn) * Mat4::from_translation(-at) * *mb
    };
    cross(mb) && (1..8).any(|k| !cross(&turned(k)))
}

/// Connectivity, collision and missing-part warnings for the given instances.
pub fn analyse(lib: &mut Library, inst: &[Instance]) -> Vec<Warning> {
    // Flexible parts (cables, hoses, bands) bend round and into other parts on purpose and
    // hold on by their ends: the checks leave them out.
    let kept: Vec<Instance> = inst.iter().filter(|i| !crate::flex::is_flex(&i.name)).cloned().collect();
    let inst = &kept[..];
    let mut w = Vec::new();
    let n = inst.len();
    for i in inst {
        if lib.part(&i.name).missing {
            w.push(Warning { kind: "Missing part", text: format!("{} is not in the parts library", i.name), lines: vec![i.line] });
        }
    }
    let (roots, overlaps) = connectivity(lib, inst);
    if n > 1 {
        let mut sizes: HashMap<usize, usize> = HashMap::new();
        for i in 0..n {
            *sizes.entry(roots[i]).or_default() += 1;
        }
        let main = sizes.iter().max_by_key(|(r, s)| (**s, usize::MAX - **r)).map(|(r, _)| *r).unwrap();
        for i in 0..n {
            if roots[i] != main {
                let d = lib.description(&inst[i].name);
                w.push(Warning {
                    kind: "Not connected",
                    text: format!("{} ({}) is not attached to the main model", d, inst[i].name),
                    lines: vec![inst[i].line],
                });
            }
        }
    }
    w.extend(collisions(lib, inst, &overlaps, None));
    w.extend(gear_gaps(lib, inst));
    w.extend(stud_pokes(lib, inst, &overlaps.pinned, None));
    w
}

/// Whether `moving` run into any of `others` where they are now: `analyse`'s verdict on those pairs alone,
/// quick enough to ask at every move of the mouse.
pub fn runs_into(lib: &mut Library, moving: &[Instance], others: &[Instance]) -> bool {
    let kept = |v: &[Instance]| v.iter().filter(|i| !crate::flex::is_flex(&i.name)).cloned().collect::<Vec<_>>();
    let moving = kept(moving);
    let inst = [&moving[..], &kept(others)[..]].concat();
    let overlaps = connectivity(lib, &inst).1;
    let moved = Some(moving.len());
    !collisions(lib, &inst, &overlaps, moved).is_empty() || !stud_pokes(lib, &inst, &overlaps.pinned, moved).is_empty()
}

/// Whether two parts are never said to overlap: a part that states no connections at all (a custom part: its
/// holes are unknown) and a pin or axle, which may well be threaded through it. Nor is a tyre.
pub fn excused(a: &PartGeom, b: &PartGeom) -> bool {
    let male = |g: &PartGeom| g.conns.iter().any(|c| c.kind.male());
    let unknown = |g: &PartGeom| !g.missing && g.conns.iter().all(|c| c.kind.rolls());
    male(a) && unknown(b) || male(b) && unknown(a) || a.no_collision || b.no_collision
}

/// Parts on one axle may sit a little inside each other along it (a bush in a rim's hub): whether these two do
/// no more than that. The axle's direction, a point on it, and whether it is one that has hubs on it.
pub fn nests((axis, on_line, hub): &(Vec3, Vec3, bool), parts: [(&PartGeom, &Mat4); 2]) -> bool {
    // (extent along the axle, farthest corner from it, round it: a wheel, a gear, a bush)
    let [ma, mb] = parts.map(|(g, m)| {
        let (mut lo, mut hi, mut reach) = (f32::MAX, f32::MIN, 0.0f32);
        for c in g.body().corners() {
            let p = m.transform_point3(c) - *on_line;
            let t = p.dot(*axis);
            lo = lo.min(t);
            hi = hi.max(t);
            reach = reach.max((p - *axis * t).length());
        }
        let mid = m.transform_point3(g.body().center()) - *on_line;
        (lo, hi, reach, (mid - *axis * mid.dot(*axis)).length() < 3.0)
    });
    let depth = ma.1.min(mb.1) - ma.0.max(mb.0);
    // A part much narrower than the other sits in its hub: any depth. Similar parts
    // on one axle may only touch, or nest a little, and so do those that a screw holds, and beams.
    depth <= NEST_DEPTH || *hub && ma.3 && mb.3 && ma.2.min(mb.2) * NEST_RADII <= ma.2.max(mb.2)
}

/// The parts that overlap; with `moved` only until one of the first so many overlaps one of the rest.
fn collisions(lib: &mut Library, inst: &[Instance], overlaps: &Overlaps, moved: Option<usize>) -> Vec<Warning> {
    let mut w = Vec::new();
    let n = inst.len();
    // Shrunken body boxes that still overlap. Sweep along X so only boxes whose X ranges meet are compared.
    let boxes: Vec<Aabb> = inst.iter().map(|i| lib.part(&i.name).body().transformed(&i.m)).collect();
    let geoms: Vec<Arc<PartGeom>> = inst.iter().map(|i| lib.part(&i.name)).collect();
    let tol = 1.5;
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|p, q| boxes[*p].min.x.total_cmp(&boxes[*q].min.x));
    for (k, &p) in order.iter().enumerate() {
        for &q in &order[k + 1..] {
            if boxes[q].min.x >= boxes[p].max.x - 2.0 * tol {
                break;
            }
            let (a, b) = (p.min(q), p.max(q));
            if moved.is_some_and(|k| a >= k || b < k) {
                continue;
            }
            if moved.is_some() && !w.is_empty() {
                return w;
            }
            if inst[a].line == inst[b].line && inst[a].m == inst[b].m {
                continue;
            }
            if overlaps.pinned.contains(&(a, b)) {
                let turned = overlaps.hinged.get(&(a, b)).filter(|_| inst[a].line != inst[b].line && !geoms[a].no_collision && !geoms[b].no_collision);
                if turned.is_some_and(|hinge| turned_into(&geoms[a], &inst[a].m, &geoms[b], &inst[b].m, *hinge)) {
                    w.push(overlap(lib, &inst[a], &inst[b]));
                }
                continue;
            }
            if excused(&geoms[a], &geoms[b]) {
                continue;
            }
            let (x, y) = (&boxes[a], &boxes[b]);
            let ov = (x.max.min(y.max) - x.min.max(y.min)) - Vec3::splat(2.0 * tol);
            let nests = overlaps.nested.get(&(a, b)).is_some_and(|line| nests(line, [(&geoms[a], &inst[a].m), (&geoms[b], &inst[b].m)]));
            // The boxes are tested in each part's own frame: a part turned 30° has a larger
            // world box than it fills.
            // Where Studio has collider boxes for both parts, they must meet too (Studio's own test).
            let studio = |k: usize| geoms[k].colliders.iter().map(|c| Obb::from_box(c, &inst[k].m, 0.25)).collect::<Vec<_>>();
            // Parts clicked together (studs in anti-studs) sink into each other by design, and the
            // library shapes don't always model the recess: Studio's boxes alone judge them.
            let linked = overlaps.links.contains_key(&(a, b));
            let walls_meet = || {
                if geoms[a].colliders.is_empty() || geoms[b].colliders.is_empty() {
                    // No Studio boxes: the parts' own surfaces decide, letting them sink in as far
                    // as Studio's boxes do (`--compare-collisions` picked the depth: closest to
                    // Studio's verdicts before real overlaps start to be missed).
                    return bodies_cross(&geoms[a], &inst[a].m, &geoms[b], &inst[b].m, x.min.max(y.min), x.max.min(y.max));
                }
                let (pa, pb) = (studio(a), studio(b));
                // Meshing gears and racks interleave their teeth: Studio's boxes alone decide.
                let gear = |k: usize| geoms[k].desc.to_lowercase().contains("gear");
                // Studio's boxes are thin walls with gaps (springs, piston rods, arm frames):
                // when they miss, the parts' own surfaces must not cut through each other.
                pa.iter().any(|x| pb.iter().any(|y| x.overlaps(y))) || !linked && !(gear(a) && gear(b)) && surfaces_cross(&geoms[a], &inst[a].m, &geoms[b], &inst[b].m, x.min.max(y.min), x.max.min(y.max))
            };
            if ov.x > 0.0 && ov.y > 0.0 && ov.z > 0.0 && inst[a].line != inst[b].line && !nests && Obb::new(&geoms[a], &inst[a].m, tol).overlaps(&Obb::new(&geoms[b], &inst[b].m, tol)) && walls_meet() {
                w.push(overlap(lib, &inst[a], &inst[b]));
            }
        }
    }
    w
}

/// Studs standing out sideways (from a SNOT brick or a Brick Creator side face), and the ends of pins, that go
/// into another part's wall with nothing there to take them (no anti-stud or hole at the
/// stud): they would push into that part. In the open middle of a frame they are in nothing. Upright studs are left to the shape test. So are parts on one
/// hinge (`pinned`): a door's handle, drawn as a stud, stands in the frame's opening. `moved` as in `collisions`.
fn stud_pokes(lib: &mut Library, inst: &[Instance], pinned: &std::collections::HashSet<(usize, usize)>, moved: Option<usize>) -> Vec<Warning> {
    let conns: Vec<Vec<Conn>> = inst.iter().map(|i| world_conns(lib, i)).collect();
    let bodies: Vec<(Mat4, Aabb)> = inst.iter().map(|i| (i.m.inverse(), lib.part(&i.name).body())).collect();
    let mut w = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (a, ca) in conns.iter().enumerate() {
        for s in ca.iter().filter(|c| c.kind == ConnKind::Stud && c.axis.y.abs() < 0.5) {
            let q = s.pos + s.axis * 2.0;
            for (b, (inv, body)) in bodies.iter().enumerate() {
                if a == b || moved.is_some_and(|k| (a < k) == (b < k)) || inst[a].line == inst[b].line || pinned.contains(&(a.min(b), a.max(b))) {
                    continue;
                }
                let lq = inv.transform_point3(q);
                let inside = (0..3).all(|k| lq[k] > body.min[k] + 1.0 && lq[k] < body.max[k] - 1.0) && goes_in(&lib.part(&inst[b].name), inv, s);
                // Taken: an anti-stud at the stud, or a hole whose line it lies on (a pin's
                // collar is built from stud shapes and sits in the hole it's pushed into).
                // The studs on a wheel's hub stand in the tyre's hole.
                let off_line = |c: &Conn| {
                    let d = s.pos - c.pos;
                    (d - c.axis * d.dot(c.axis)).length()
                };
                let taken = conns[b].iter().any(|c| match c.kind {
                    ConnKind::AntiStud => c.pos.distance(s.pos) < 4.0,
                    ConnKind::PinHole | ConnKind::AxleHole | ConnKind::Clip => off_line(c) < 6.0,
                    ConnKind::Tyre(edge, _) => off_line(c) < edge[0].min(edge[1]) as f32 / 10.0,
                    _ => false,
                });
                if inside && !taken && seen.insert((a.min(b), a.max(b) + inst.len())) {
                    w.push(Warning {
                        kind: "Collision",
                        text: format!("{} of {} pushes into {}", if ca.iter().any(|c| c.kind == ConnKind::Pin) { "the end" } else { "a side stud" }, lib.description(&inst[a].name), lib.description(&inst[b].name)),
                        lines: vec![inst[a].line, inst[b].line],
                    });
                }
            }
        }
    }
    w
}

/// Whether a stud goes through a face of the part that `inv` leads into: along its middle or its side, from a
/// little below its foot to where the part's wall would cover three quarters of it.
fn goes_in(g: &PartGeom, inv: &Mat4, s: &Conn) -> bool {
    let (x, y) = s.axis.any_orthonormal_pair();
    // Not straight along the part's own lines: there two faces meet, and a line between them is in neither.
    let spots = [(0.3f32, 0.5f32), (4.0, 0.4), (4.0, 1.97), (4.0, 3.54), (4.0, 5.11)];
    spots.iter().any(|(r, turn)| {
        let p = s.pos + (x * turn.cos() + y * turn.sin()) * *r;
        let line = [p - s.axis * 4.0, p + s.axis].map(|p| inv.transform_point3(p));
        let e = [line[0], line[1], line[0]];
        g.near(line[0].min(line[1]) - 0.1, line[0].max(line[1]) + 0.1).any(|t| pierced(&e, t, 0.0).is_some())
    })
}

/// A gear's teeth from its name ("Technic Gear 24 Tooth", "... 20 Tooth Double Bevel"); none for
/// worms, racks and single bevels (those mesh at right angles or along a line).
pub fn gear_teeth(desc: &str) -> Option<u32> {
    let d = desc.to_lowercase();
    if !d.contains("gear") || d.contains("worm") || d.contains("rack") || (d.contains("bevel") && !d.contains("double")) {
        return None;
    }
    let w: Vec<&str> = d.split_whitespace().collect();
    let i = w.iter().position(|x| x.starts_with("tooth"))?;
    w.get(i.checked_sub(1)?)?.parse().ok()
}

/// Every gear in `inst`: line, name, teeth, centre and axis (world).
fn find_gears(lib: &mut Library, inst: &[Instance]) -> Vec<(usize, String, u32, Vec3, Vec3)> {
    let mut gears = Vec::new();
    for i in inst {
        let desc = lib.description(&i.name);
        let Some(t) = gear_teeth(&desc) else { continue };
        let holes: Vec<Conn> = world_conns(lib, i).into_iter().filter(|c| matches!(c.kind, ConnKind::AxleHole | ConnKind::PinHole)).collect();
        let Some(first) = holes.first() else { continue };
        let centre = holes.iter().map(|c| c.pos).sum::<Vec3>() / holes.len() as f32;
        gears.push((i.line, desc, t, centre, first.axis.normalize_or_zero()));
    }
    gears
}

/// Gears side by side on parallel axles that don't mesh: LEGO gears mesh when their axles are
/// the sum of their pitch radii apart (1.25 LDU a tooth: 8 → 10, 16 → 20, 24 → 30, 40 → 50).
/// A pair a little further apart or closer than that looks built but would slip or jam.
pub fn gear_gaps(lib: &mut Library, inst: &[Instance]) -> Vec<Warning> {
    let gears = find_gears(lib, inst);
    let mut w = Vec::new();
    for (k, a) in gears.iter().enumerate() {
        for b in &gears[k + 1..] {
            if a.4.dot(b.4).abs() < 0.99 {
                continue;
            }
            let d = b.3 - a.3;
            let along = d.dot(a.4);
            if along.abs() > 8.0 {
                continue; // not side by side
            }
            let apart = (d - a.4 * along).length();
            let need = 1.25 * (a.2 + b.2) as f32;
            // Too far: the teeth miss or slip. Too close: the teeth jam (gears share an axle
            // when they're on top of each other, so that's left alone).
            if apart > 5.0 && (apart - need).abs() > 2.0 && apart < need + 15.0 {
                let how = if apart < need { "too close: the teeth jam" } else { "too far: the teeth miss" };
                w.push(Warning {
                    kind: "Gears don't mesh",
                    text: format!("{} and {} are {:.1} LDU apart but need {:.0} to mesh ({how})", a.1, b.1, apart, need),
                    lines: vec![a.0, b.0],
                });
            }
        }
    }
    w
}

#[cfg(test)]
mod extras_tests {
    use super::*;

    /// TPBot (its own connection file is empty) gets its 8 studs and 10 side pin holes.
    /// A brick that ends right at a step in the part below it: the step's edge comes up through the brick's
    /// rim, but only a hair in from its side. A stud further on the two are really in each other.
    #[test]
    fn a_brick_against_a_step_does_not_collide() {
        let mut lib = Library::new(None);
        let block = |x: [f32; 2], y: [f32; 2], z: [f32; 2]| {
            let q = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| format!("4 16 {}\n", [a, b, c, d].iter().flatten().map(|v| v.to_string()).collect::<Vec<_>>().join(" "));
            let p = |i: usize, j: usize, k: usize| [x[i], y[j], z[k]];
            [q(p(0, 0, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1)), q(p(0, 1, 0), p(1, 1, 0), p(1, 1, 1), p(0, 1, 1)), q(p(0, 0, 0), p(1, 0, 0), p(1, 1, 0), p(0, 1, 0)), q(p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1)), q(p(0, 0, 0), p(0, 0, 1), p(0, 1, 1), p(0, 1, 0)), q(p(1, 0, 0), p(1, 0, 1), p(1, 1, 1), p(1, 1, 0))].concat()
        };
        lib.put_virtual("stepped.dat", format!("0 stepped\n{}{}", block([-30.0, 30.0], [0.0, 56.0], [-20.0, 100.0]), block([-21.0, 21.0], [-4.0, 8.0], [19.0, 39.0])).into_bytes());
        lib.put_virtual("brick.dat", format!("0 brick\n{}", block([-40.0, 40.0], [0.0, 24.0], [-20.0, 20.0])).into_bytes());
        for (z, turn, crash) in [(0.0, 0.0, false), (-20.0, std::f32::consts::FRAC_PI_2, false), (20.0, 0.0, true), (0.0, std::f32::consts::FRAC_PI_2, true), (4.0, 0.0, true)] {
            let m = Mat4::from_translation(Vec3::new(0.0, -24.0, z)) * Mat4::from_rotation_y(turn);
            let i: Vec<Instance> = [("stepped.dat", Mat4::IDENTITY), ("brick.dat", m)].iter().enumerate().map(|(k, (n, m))| Instance { line: k, step: 0, m: *m, color: 0, name: n.to_string(), glow: None, glue: None }).collect();
            assert_eq!(analyse(&mut lib, &i).iter().any(|w| w.kind == "Collision"), crash, "at {z}, turned {turn}");
        }
    }

    /// Hair takes the head's stud where its tube ends, under the crown, not down at the tips of the hair. A
    /// small round foot takes one at its bottom, where its tube ends too.
    #[test]
    fn hair_takes_the_stud_where_its_tube_ends() {
        use crate::shapes::tests::{block, part};
        let tube = |y: f32| format!("1 16 0 {y} 0 1 0 0 0 -1 0 0 0 1 stud4.dat\n");
        let hair = block([-14.0, -9.0, -14.0], [14.0, -6.0, 14.0]) + &block([-7.0, -6.0, 8.0], [7.0, 17.0, 12.0]);
        for (name, body, at) in [("Hair test", hair + &tube(-4.0), 0.0), ("Foot test", block([-8.0, 0.0, -8.0], [8.0, 8.0, 8.0]) + &tube(4.0), 8.0)] {
            let g = part(name, &body, &["stud4"]);
            let anti: Vec<Vec3> = g.conns.iter().filter(|c| c.kind == ConnKind::AntiStud).map(|c| c.pos).collect();
            assert!(matches!(anti[..], [p] if p.distance(Vec3::Y * at) < 0.01), "{name}: {anti:?}");
        }
    }

    /// A door that is turned on its hinge into the frame's edge is an overlap, though the two are joined. One
    /// that is shut or opens to the side where there is room isn't. Other parts on a hinge sink into each other
    /// when they are as they should be: a shoulder at any turn, a leg when it stands, a visor when it is shut.
    #[test]
    fn a_door_turned_through_its_frame_collides() {
        use crate::shapes::tests::block;
        let mut lib = Library::new(None);
        let joint = |sub: i16| {
            let mut b = [6i16, sub].map(i16::to_le_bytes).concat();
            for v in [1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0f32] {
                b.extend(v.to_le_bytes());
            }
            b
        };
        // The hinge stands at the origin, the edge that stops the door in front of it, over and under it.
        let edge = |y: f32| block([-8.0, y, -15.0], [72.0, y + 8.0, -3.5]);
        let frame = [edge(-4.0), edge(136.0), block([-8.0, -4.0, -15.0], [-4.0, 144.0, 5.0]), block([68.0, -4.0, -15.0], [72.0, 144.0, 5.0])].concat();
        for (name, body, sub) in [
            ("frame", frame, 97),
            ("door", block([-3.0, 0.0, -3.0], [66.0, 140.0, 3.0]), 96),
            ("torso", block([-20.0, -20.0, -20.0], [20.0, 20.0, 20.0]), 11),
            ("arm", block([-9.0, -9.0, -9.0], [60.0, 9.0, 9.0]), 10),
            ("hips", block([35.0, -12.0, -14.0], [52.0, 5.0, -1.0]), 7),
            ("leg", block([-9.0, -4.0, -9.0], [60.0, 28.0, 9.0]), 6),
        ] {
            lib.put_virtual(&format!("{name}.dat"), format!("0 {name}\n{body}").into_bytes());
            lib.put_virtual(&format!("connectivity/{name}.conn"), joint(sub));
        }
        for (on, part, open, crash) in [("frame", "door", 0.0f32, false), ("frame", "door", -80.0, false), ("frame", "door", 30.0, true), ("frame", "door", 80.0, true), ("torso", "arm", 0.0, false), ("torso", "arm", 70.0, false), ("hips", "leg", 0.0, false), ("hips", "leg", 90.0, false)] {
            let of = |line: usize, name: &str, m: Mat4| Instance { line, step: 0, m, color: 0, name: format!("{name}.dat"), glow: None, glue: None };
            let two = [of(1, on, Mat4::IDENTITY), of(2, part, Mat4::from_rotation_y(open.to_radians()))];
            let w = analyse(&mut lib, &two);
            assert_eq!(w.iter().any(|w| w.kind == "Collision"), crash, "{part} at {open}: {w:?}");
            assert!(w.iter().all(|w| w.kind == "Collision"), "{part} at {open}: {w:?}");
        }
    }

    #[test]
    fn tpbot_gets_its_studs_and_pin_holes() {
        let mut lib = Library::new(None);
        lib.put_virtual("tp.dat", b"0 TPBOT
3 16 0 0 0 10 0 0 0 0 10
".to_vec());
        let c = lib.part("tp.dat").conns.clone();
        assert_eq!(c.iter().filter(|c| c.kind == ConnKind::Stud).count(), 8);
        assert_eq!(c.iter().filter(|c| c.kind == ConnKind::PinHole).count(), 10);
    }

    /// The Nezha board has 7 RJ11 sockets (the 8th slot is its USB) and each sensor one, facing out.
    #[test]
    fn nezha_and_its_sensors_have_rj11_sockets() {
        let mut lib = Library::new(None);
        for (i, (desc, n)) in [("哪吒扩展板V1", 7), ("电位器", 1), ("LED-黄", 1), ("LED-绿", 1), ("LED-红", 1), ("超声波", 1), ("碰撞传感器", 1), ("巡线传感器", 1), ("土壤", 1)].into_iter().enumerate() {
            let f = format!("rj{i}.dat");
            lib.put_virtual(&f, format!("0 {desc}\n4 16 -60 0 -50 60 0 -50 60 0 50 -60 0 50\n").into_bytes());
            let c: Vec<Conn> = lib.part(&f).conns.iter().filter(|c| c.kind.wire_end() == Some("Rj11")).copied().collect();
            assert_eq!(c.len(), n, "{desc}");
            assert!(c.iter().all(|c| c.pos.dot(c.axis) > 0.0), "{desc}: sockets open outwards");
            assert!(!c[0].kind.mates(c[0].kind));
        }
        // Every socket listed opens away from its part's middle; one lying on its side turns its plug.
        let all: Vec<Conn> = part_extras().values().flat_map(|x| &x.conns).filter_map(|c| bc_conn_line(c, &Mat4::IDENTITY)).filter(|c| c.kind.wire_end() == Some("Rj11")).collect();
        assert_eq!(all.len(), 7 + 8 + 24 + 4 + 12 + 4 + 8);
        assert!(all.iter().all(|c| c.pos.dot(c.axis) > 30.0));
        let up = |x: f32, turn: f32| crate::flex::plug_up(&Mat4::IDENTITY, &Conn { axis: Vec3::X * x, lo: turn, ..all[0] });
        assert!(up(1.0, 0.0).distance(-Vec3::Y) < 1e-5 && up(-1.0, 1.0).distance(Vec3::Z) < 1e-5 && up(1.0, 3.0).distance(Vec3::Z) < 1e-5);
        lib.put_virtual("me67ba613_2024626_090145.dat", b"0 Untitled Model\n3 16 0 0 0 10 0 0 0 0 10\n".to_vec());
        assert_eq!(lib.part("me67ba613_2024626_090145.dat").desc, "Nezha Pro Smart Motor");
        // Every board has all its ports: none is lost where they lie close together.
        for (i, (desc, rj11, three, motor, i2c)) in [("哪吒扩展板V1", 7, 4, 4, 0), ("wukong~2", 0, 16, 2, 1), ("TPBOT", 4, 4, 0, 0), ("Cutebot Pro", 0, 0, 0, 1), ("Cutebot Pro with Ports", 0, 8, 1, 1)].into_iter().enumerate() {
            let f = format!("board{i}.dat");
            lib.put_virtual(&f, format!("0 {desc}\n4 16 -60 0 -50 60 0 -50 60 0 50 -60 0 50\n").into_bytes());
            let g = lib.part(&f);
            let count = |k: &str| g.conns.iter().filter(|c| c.kind.mark() == Some(k)).count();
            assert_eq!((count("Rj11"), count("ThreePin"), count("MotorPort"), count("I2cPort"), count("EdgeSlot")), (rj11, three, motor, i2c, 1), "{desc}");
        }
    }

    /// Known custom parts get an English name and the micro:bit and Nezha board join at the slot.
    #[test]
    fn custom_parts_get_english_names_and_the_micro_bit_plugs_into_the_board() {
        let mut lib = Library::new(None);
        lib.put_virtual("mb.dat", b"0 microbit
4 16 -60 0 -50 60 0 -50 60 0 50 -60 0 50
".to_vec());
        lib.put_virtual("nz.dat", "0 哪吒扩展板V1
4 16 -70 0 -100 70 0 -100 70 0 100 -70 0 100
".as_bytes().to_vec());
        assert_eq!(lib.description("mb.dat"), "BBC micro:bit");
        assert_eq!(lib.description("nz.dat"), "Nezha Expansion Board V1 (哪吒扩展板V1)");
        let edge = lib.part("mb.dat").conns.iter().find(|c| c.kind.mark() == Some("Edge")).copied().expect("the micro:bit's edge");
        let slot = lib.part("nz.dat").conns.iter().find(|c| c.kind.mark() == Some("EdgeSlot")).copied().expect("the board's slot");
        assert!(edge.kind.mates(slot.kind));
        // Placed as in a model where it sits in the slot: they join, and their overlap is no collision.
        let board = Instance { line: 0, step: 0, m: Mat4::IDENTITY, color: 15, name: "nz.dat".into(), glow: None, glue: None };
        let mb = Instance { line: 1, step: 0, m: Mat4::from_translation(slot.pos - edge.pos), color: 15, name: "mb.dat".into(), glow: None, glue: None };
        let (roots, ov) = connectivity(&mut lib, &[board, mb]);
        assert_eq!(roots[0], roots[1], "joined at the slot");
        assert!(ov.pinned.contains(&(0, 1)));
    }
}

#[cfg(test)]
mod gear_tests {
    #[test]
    fn gear_teeth_come_from_names() {
        assert_eq!(super::gear_teeth("Technic Gear 24 Tooth with Single Axle Hole"), Some(24));
        assert_eq!(super::gear_teeth("Technic Gear 20 Tooth Double Bevel"), Some(20));
        assert_eq!(super::gear_teeth("Technic Gear 20 Tooth Bevel"), None);
        assert_eq!(super::gear_teeth("Technic Gear Worm Screw Long"), None);
        assert_eq!(super::gear_teeth("Technic Gear Rack 1 x 4"), None);
    }
}

// ---------------------------------------------------------------- library folder

/// Studio's bundled parts library where Studio installs by default (tests use it).
pub const STUDIO_LDRAW: &str = "C:/Program Files/Studio 2.0/ldraw";

/// Whether `dir` is a BrickLink Studio install (its parts library inside).
pub fn is_studio(dir: &Path) -> bool {
    dir.join("ldraw").join("parts").join("3001.dat").is_file()
}

/// Looks for BrickLink Studio: its default folder, the folders installed apps say they are in
/// (Windows' Uninstall entries), then "Program Files" and the drive root on every drive.
pub fn find_studio() -> Option<PathBuf> {
    let default = PathBuf::from(STUDIO_LDRAW).parent().map(Path::to_path_buf);
    if let Some(d) = default.filter(|d| is_studio(d)) {
        return Some(d);
    }
    let mut cands: Vec<PathBuf> = Vec::new();
    for key in [r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall", r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall"] {
        let mut c = std::process::Command::new("reg");
        c.args(["query", key, "/s"]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000);
        }
        let Ok(out) = c.stdin(std::process::Stdio::null()).output() else { continue };
        for l in String::from_utf8_lossy(&out.stdout).lines() {
            let l = l.trim();
            for name in ["InstallLocation", "DisplayIcon"] {
                if let Some(v) = l.strip_prefix(name).and_then(|r| r.trim_start().strip_prefix("REG_SZ")) {
                    let p = PathBuf::from(v.trim().trim_matches('"').split(',').next().unwrap_or(""));
                    if p.to_string_lossy().to_lowercase().contains("studio") {
                        cands.push(if p.extension().is_some() { p.parent().map(Path::to_path_buf).unwrap_or(p) } else { p });
                    }
                }
            }
        }
    }
    for d in b'C'..=b'Z' {
        let root = PathBuf::from(format!("{}:\\", d as char));
        for sub in ["Program Files\\Studio 2.0", "Program Files (x86)\\Studio 2.0", "Studio 2.0"] {
            cands.push(root.join(sub));
        }
    }
    cands.into_iter().find(|d| is_studio(d))
}

/// Studio's install folder: the `studio_dir` setting, else found on this computer. Looked up
/// once a run.
pub fn studio_dir() -> Option<PathBuf> {
    // For the checks: how BrickCraft works on a computer without Studio, tried on one that has it.
    if std::env::var_os("BRICKCRAFT_NO_STUDIO").is_some() {
        return None;
    }
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| crate::load_settings().get("studio_dir").and_then(|v| v.as_str()).map(PathBuf::from).filter(|d| is_studio(d)).or_else(find_studio)).clone()
}

/// Studio's parts library, with its connection and collider files.
pub fn studio_ldraw() -> Option<PathBuf> {
    studio_dir().map(|d| d.join("ldraw"))
}

/// The person's own custom parts folder: the configured one, else Studio's default
/// location under %LOCALAPPDATA% (only when `allow_studio`).
pub fn find_custom_parts_dir(configured: Option<&Path>, allow_studio: bool) -> Option<PathBuf> {
    if let Some(c) = configured {
        return c.is_dir().then(|| c.to_path_buf());
    }
    if !allow_studio {
        return None;
    }
    let d = PathBuf::from(std::env::var("LOCALAPPDATA").ok()?).join("Stud.io").join("CustomParts");
    d.is_dir().then_some(d)
}

pub fn find_ldraw_dir(configured: Option<&Path>, allow_studio: bool) -> Option<PathBuf> {
    find_own_ldraw_dir(configured).or_else(|| if allow_studio { studio_ldraw() } else { None })
}

fn find_own_ldraw_dir(configured: Option<&Path>) -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Some(c) = configured {
        cands.push(c.to_path_buf());
    }
    if let Ok(e) = std::env::var("LDRAWDIR") {
        cands.push(PathBuf::from(e));
    }
    cands.push(PathBuf::from("C:/LDraw"));
    if let Ok(h) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        cands.push(Path::new(&h).join("LDraw"));
        cands.push(Path::new(&h).join("ldraw"));
        cands.push(Path::new(&h).join("Documents").join("LDraw"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            cands.push(d.join("ldraw"));
        }
    }
    cands.into_iter().find(|c| c.join("parts").is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Newer Stud.io files end a surface with where its print goes; the surface must still be there.
    #[test]
    fn surfaces_with_print_places_are_read() {
        let mut lib = Library::new(None);
        lib.put_virtual(
            "printed.dat",
            b"0 Printed\n3 16 0 0 0 20 0 0 0 0 20 0.1 0.2 0.3 0.4 0.5 0.6\n4 16 0 0 0 20 0 0 20 0 20 0 0 20 0 0 1 0 1 1 0 1\n3 0x2FF0000 0 0 0 20 0 0 0 0 20 0 0 1 0 1 1\n3 16 0 8 0 20 8 0 0 8 20\n".to_vec(),
        );
        // Three triangles and a square of two.
        assert_eq!(lib.part("printed.dat").tris.len(), 5);
    }

    #[test]
    fn roundtrip_exact() {
        let src = "\u{feff}0 Test\r\n0 FILE main.ldr\r\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\r\n0 STEP\r\n1 0x2FF0000 10.5 -24 0 0 0 1 0 1 0 -1 0 0 my part_x.dat\r\n0 NOFILE\r\n";
        let d = Document::parse(src.as_bytes());
        assert_eq!(d.serialize(), src.as_bytes());
        assert_eq!(d.lines.iter().filter(|l| matches!(l, Line::Part(_))).count(), 2);
        if let Line::Part(p) = &d.lines[4] {
            assert_eq!(p.name, "my part_x.dat");
            assert_eq!(p.color, 0x2FF0000);
            let mut q = p.clone();
            q.orig = None;
            assert_eq!(q.text(), "1 0x2FF0000 10.5 -24 0 0 0 1 0 1 0 -1 0 0 my part_x.dat");
        } else {
            panic!()
        }
    }

    #[test]
    fn roundtrip_latin1_mixed_endings() {
        let mut src = b"0 Caf\xE9 model\r\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n0 STEP\r\n0 Author: J\xF6rg".to_vec();
        assert_eq!(Document::parse(&src).serialize(), src);
        src.extend_from_slice(b"\n");
        assert_eq!(Document::parse(&src).serialize(), src);
    }

    /// A stud stretched along its axis (3660's front row: stud2a at y 4 scaled 2) connects at
    /// its top less 4 LDU, level with the plain studs, not at its lowered base.
    #[test]
    fn stretched_stud_connects_from_its_top() {
        let mut lib = Library::new(None);
        lib.put_virtual("studtest.dat", b"0 Stud\n2 24 6 0 0 6 -4 0\n".to_vec());
        lib.put_virtual("tstep.dat", b"0 Test Step Top\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 studtest.dat\n1 16 0 4 20 1 0 0 0 2 0 0 0 1 studtest.dat\n4 16 -10 0 -10 10 0 -10 10 24 30 -10 24 30\n".to_vec());
        let g = lib.part("tstep.dat");
        let ys: Vec<f32> = g.conns.iter().filter(|c| c.kind == ConnKind::Stud).map(|c| c.pos.y).collect();
        assert_eq!(ys.len(), 2, "{:?}", g.conns);
        assert!(ys.iter().all(|y| y.abs() < 1e-4), "{ys:?}");
    }

    /// A parts library with 4185ac01, a wheel that Stud.io has 38 higher, 3536, which it has turned, and a part made of
    /// the wheel. `studio`: as Stud.io has them.
    fn moved_library(name: &str, studio: bool) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("brickcraft-moved-{name}-{studio}"));
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        let y = if studio { -38 } else { 0 };
        let turned = if studio { "3 16 0 0 30 0 0 -30 10 0 0" } else { "3 16 30 0 0 -30 0 0 0 0 -10" };
        let put = |n: &str, t: String| std::fs::write(dir.join("parts").join(n), t).unwrap();
        put("4185ac01.dat", format!("0 Wheel\n4 16 -38 {y} -5 38 {y} -5 38 {} 5 -38 {} 5\n", y + 4, y + 4));
        put("3536.dat", format!("0 Turned\n{turned}\n"));
        put("pair.dat", format!("0 Pair\n1 16 0 {} 0 1 0 0 0 1 0 0 0 1 4185ac01.dat\n", if studio { 138 } else { 100 }));
        if studio {
            std::fs::create_dir_all(dir.join("connectivity")).unwrap();
        }
        dir
    }

    /// A model from Stud.io has its parts where Stud.io's own library draws them, and one from an LDraw program where
    /// LDraw's does, whichever of the two libraries they are drawn from.
    #[test]
    fn a_part_that_stud_io_keeps_elsewhere_sits_where_the_model_has_it() {
        for (places, y, long) in [(Places::Studio, -38.0, Vec3::Z), (Places::LDraw, 0.0, Vec3::X)] {
            for studio in [false, true] {
                let mut lib = Library::new(Some(moved_library("sits", studio)));
                lib.set_places(places);
                let b = lib.part("4185ac01.dat").bbox.unwrap();
                assert!((b.min.y - y).abs() < 1e-3 && (b.max.y - y - 4.0).abs() < 1e-3, "{places:?}, Stud.io's library {studio}: {b:?}");
                let b = lib.part("3536.dat").bbox.unwrap();
                assert!(((b.max - b.min).dot(long) - 60.0).abs() < 1e-3, "{places:?}, Stud.io's library {studio}: {b:?}");
                // A part made of it is right as it is, and so are its pieces.
                let b = lib.part("pair.dat").bbox.unwrap();
                assert!((b.min.y - 100.0).abs() < 1e-3, "{places:?}, Stud.io's library {studio}: {b:?}");
                let p = &lib.pieces("pair.dat")[0];
                let b = lib.part(&p.name).bbox.unwrap().transformed(&p.m);
                assert!((b.min.y - 100.0).abs() < 1e-3, "{places:?}, Stud.io's library {studio}, its piece: {b:?}");
            }
        }
    }

    /// Stud.io's connection points and collision boxes of such a part go along to where the model has it.
    #[test]
    fn its_connections_go_along() {
        let dir = moved_library("conns", false);
        let mut lib = Library::new(Some(dir));
        lib.custom.insert("collider/4185ac01.col".into(), b"9 0 1 0 0 0 1 0 0 0 1 0 -38 0 38 4 5\n".to_vec());
        for (places, y) in [(Places::Studio, -38.0), (Places::LDraw, 0.0)] {
            lib.set_places(places);
            let g = lib.part("4185ac01.dat");
            assert!(g.colliders.len() == 1 && (g.colliders[0].0.y - y).abs() < 1e-3, "{places:?}: {:?}", g.colliders);
        }
    }

    /// The same model in the other places looks alike, and back again it is as it was. Only the lines of such parts change.
    #[test]
    fn a_model_changes_places_and_looks_alike() {
        let text = "0 A\n1 4 10 20 30 0 0 1 0 1 0 -1 0 0 3536.dat\n1 4 0.5 0 0 0 -1 0 1 0 0 0 0 1 4185ac01.dat\n1 4 1.50 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n";
        let mut lib = Library::new(Some(moved_library("doc", false)));
        let mut seen = |doc: &Document, places| -> Vec<Aabb> {
            lib.set_places(places);
            collect_instances(doc, &doc.submodels()[0]).iter().take(2).map(|i| lib.part(&i.name).bbox.unwrap().transformed(&i.m)).collect()
        };
        let mut doc = Document::parse(text.as_bytes());
        let was = seen(&doc, Places::LDraw);
        Places::LDraw.changed(Places::Studio, &mut doc);
        assert!(seen(&doc, Places::Studio).iter().zip(&was).all(|(a, b)| a.min.distance(b.min) < 1e-3 && a.max.distance(b.max) < 1e-3));
        let now = String::from_utf8(doc.serialize()).unwrap();
        assert!(now.lines().nth(1) != text.lines().nth(1) && now.lines().nth(2) != text.lines().nth(2), "{now}");
        assert_eq!(now.lines().nth(3), text.lines().nth(3));
        Places::Studio.changed(Places::LDraw, &mut doc);
        assert_eq!(String::from_utf8(doc.serialize()).unwrap(), text);
        // A submodel that is called like such a part is no such part.
        let mut own = Document::parse(b"0 FILE a.ldr\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3536.dat\n0 FILE 3536.dat\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n");
        let text = own.serialize();
        Places::LDraw.changed(Places::Studio, &mut own);
        assert!(own.serialize() == text);
    }

    /// Parts only Studio has (the WeDo 2.0 hub, the ball-joint brick) load when the parts library
    /// is another one, such as the LDraw download. Needs Studio's library.
    #[test]
    fn studio_only_parts_load_with_another_library() {
        if studio_ldraw().is_none_or(|r| !r.join("UnOfficial/parts/19071c01.dat").is_file()) {
            eprintln!("skipped: no Studio library");
            return;
        }
        let mut lib = Library::new(Some(std::env::temp_dir().join("brickcraft-no-such-library")));
        for part in ["19071c01.dat", "57909b.dat"] {
            assert!(!lib.part(part).missing, "{part}");
        }
    }

    /// With only the LDraw library, Stud.io's numbers for the WeDo hub and ball-joint brick draw
    /// LDraw's parts, where Stud.io's would sit.
    #[test]
    fn studio_numbers_stand_in_for_ldraw_parts() {
        assert!(Library::new(None).part("57909b.dat").missing, "nothing to stand in");
        let mut lib = Library::new(None);
        lib.put_virtual("57909.dat", b"0 Face\n4 16 -20 0 -20 20 0 -20 20 0 20 -20 0 20\n".to_vec());
        let g = lib.part("57909b.dat");
        let b = g.bbox.expect("drawn");
        assert!(!g.missing);
        assert!((b.min.x + 3.625).abs() < 1e-3 && (b.max.x - 36.375).abs() < 1e-3 && (b.min.y + 24.0).abs() < 1e-3, "{b:?}");
    }

    /// Where cables go on LEGO's electric parts, by number. Needs Studio's library.
    #[test]
    fn lego_electric_parts_have_their_sockets_and_wires() {
        let Some(root) = studio_ldraw().filter(|r| r.join("UnOfficial/parts/19071c01.dat").is_file()) else {
            eprintln!("skipped: no Studio library");
            return;
        };
        let mut lib = Library::new(Some(root));
        for (what, turn, parts) in [
            // WeDo 2.0's hub, motor, tilt and motion sensors; SPIKE's hubs, motors and sensors; the
            // same plug on BOOST, Powered Up and Control+.
            ("PoweredUpPort", 0.0, "19071c01 2, 67351-bl 2, bb1142c01 6, 67718-bl 6, 26910 2, bb892c01 2, 85824 4, 85825 2, bb0961c01 4, bb1165c01 2"),
            ("PoweredUpWire", 0.0, "21980 1, 20841 1, 20844 1, 54675 1, 54696 1, 68488c01-bl 1, 37308c01 1, 37312c01 1, 37316c01 1, 47592c01-bl 1, 26912 1, 26913 1, bb0959c01 1, bb0960c01 1"),
            ("PowerFunctionsPort", 0.0, "58123 2, 64228 1, 84599 1, 59510 1, bb0339c01 1, 58124c01 1"),
            ("PowerFunctionsWire", 0.0, "58120 1, 58121 1, 99499 1, 99498 1, 87577 1, 87574 1, 58123 1, bb0339c01 1"),
            ("Ev3", 0.0, "95646 8, 95658 1, 99455 1, 95648 1, 95650 1, 95652 1, 95654 1, 99380 1, 53788 7"),
            // The NXT motor's and sensors' sockets are upside down, as 933c01's own example shows.
            ("Ev3", 2.0, "53787 1, 53792 1, 53793 1, 55963 1, 55969 1, 64892 1"),
        ] {
            for row in parts.split(", ") {
                let (part, n) = row.split_once(' ').unwrap();
                let g = lib.part(&format!("{part}.dat"));
                let c: Vec<&Conn> = g.conns.iter().filter(|c| c.kind.wire_end() == Some(what)).collect();
                assert_eq!(c.len().to_string(), n, "{part} {what}: {c:?}");
                // A ribbon turned over is the same.
                let turned = |c: &Conn, t: f32| (c.lo.abs() - t).abs() < 0.01;
                assert!(c.iter().all(|c| turned(c, turn) || what.ends_with("Wire") && turned(c, 2.0)), "{part}: which way up: {c:?}");
            }
        }
    }

    /// Studio's tutorial snail (TutorialManager's stage-16 scene): the head brick sits on
    /// the 3660's two front studs and the whole body is one piece. Needs a parts library.
    #[test]
    fn studio_snail_body_and_head_connect() {
        let Some(root) = find_ldraw_dir(None, true).filter(|r| r.join("parts/3660.dat").is_file()) else {
            eprintln!("skipped: no parts library");
            return;
        };
        let mut lib = Library::new(Some(root));
        let inst: Vec<Instance> = crate::editor::Editor::tutorial_snail()
            .into_iter()
            .enumerate()
            .map(|(k, (n, c, m))| Instance { line: k, step: 0, m, color: c, name: n.to_string(), glow: None, glue: None })
            .collect();
        let (roots, ov) = connectivity(&mut lib, &inst);
        // Every part is in one group: 3004, 3021, 3660, 4286 x2, head 3004, 3298, and the
        // lever bases (7, 8: a 16 LDU stud4a tube each on the head) with their levers
        // (9, 10: bump5000 hinge points shared with the base).
        assert!((0..11).all(|k| roots[k] == roots[0]), "{roots:?}");
        assert_eq!(ov.links.get(&(5, 7)).map(|l| l.len()), Some(1));
        assert_eq!(ov.links.get(&(5, 8)).map(|l| l.len()), Some(1));
        assert_eq!(ov.links.get(&(7, 9)).map(|l| l.as_slice()), Some(&[1.0f32][..]));
        assert_eq!(ov.links.get(&(8, 10)).map(|l| l.as_slice()), Some(&[1.0f32][..]));
        assert_eq!(ov.links.get(&(2, 5)).map(|l| l.len()), Some(2));
        assert_eq!(ov.links.get(&(1, 3)).map(|l| l.len()), Some(1));
        assert_eq!(ov.links.get(&(1, 4)).map(|l| l.len()), Some(1));
        // A lever's ball sits in its base's socket: joined, so not a collision.
        assert!(ov.pinned.contains(&(7, 9)) && ov.pinned.contains(&(8, 10)));
        let w = analyse(&mut lib, &inst);
        assert!(w.is_empty(), "{w:?}");
    }

    /// The owner's picture: a pin whose end stood against the inside of an open frame turned red with it.
    #[test]
    fn a_pin_in_the_open_middle_of_a_frame_overlaps_nothing() {
        use crate::motion::tests::solid;
        let mut lib = Library::new(None);
        let beams = [([-70, -10, -110], [-50, 10, 110]), ([50, -10, -110], [70, 10, 110]), ([-50, -10, -110], [50, 10, -90]), ([-50, -10, 90], [50, 10, 110])];
        lib.put_virtual("frame.dat", format!("0 Frame\n{}", beams.map(|(a, b)| solid(a, b)).concat()).into_bytes());
        lib.put_virtual("wall.dat", format!("0 Wall\n{}{}", solid([0, -40, -40], [4, 40, 40]), solid([60, -40, -40], [64, 40, 40])).into_bytes());
        lib.put_virtual("pin.dat", format!("0 Pin\n{}0 !BC_CONN Pin 0 0 0 1 0 0 0 20\n0 !BC_CONN Stud 16 0 0 1 0 0\n", solid([0, -6, -6], [20, 6, 6])).into_bytes());
        let mut told = |other: &str, x: f32, z: f32| {
            let at = |line, name: &str, p: Vec3| Instance { line, name: name.into(), color: 4, m: Mat4::from_translation(p), step: 0, glow: None, glue: None };
            let v = [at(0, &format!("{other}.dat"), Vec3::ZERO), at(1, "pin.dat", Vec3::new(x, 0.0, z))];
            analyse(&mut lib, &v).into_iter().filter(|w| w.kind == "Collision").map(|w| w.text).collect::<Vec<_>>()
        };
        assert!(told("frame", 30.0, 5.0).is_empty(), "its end touches the frame's inside: {:?}", told("frame", 30.0, 5.0));
        assert!(told("frame", -20.0, 5.0).is_empty(), "it stands free in the middle");
        assert!(told("frame", 36.0, 5.0).iter().any(|t| t == "the end of Pin pushes into Frame"), "it goes into the beam: {:?}", told("frame", 36.0, 5.0));
        assert!(!told("wall", -16.0, 5.0).is_empty(), "its end is in a thin wall");
        assert!(told("wall", 30.0, 5.0).is_empty(), "between two walls");
    }

    /// A stud in a pin hole holds the two together, also where the holed part's collision box fills the hole.
    /// A pin's tip that only touches the next part's hole holds nothing, nor does a stud pointing out of one.
    #[test]
    fn a_stud_in_a_pin_hole_holds_and_a_pins_tip_beside_one_does_not() {
        let mut lib = Library::new(None);
        lib.put_virtual("sensor.dat", b"0 sensor\n4 16 -9 -16 -9 -9 0 -9 -9 0 9 -9 -16 9\n4 16 9 -16 -9 9 0 -9 9 0 9 9 -16 9\n0 !BC_CONN PinHole 0 -16 0 0 1 0 0 16\n".to_vec());
        lib.put_virtual("collider/sensor.col", b"9 0 1 0 0 0 1 0 0 0 1 0 -8 0 9 8 9 null\n".to_vec());
        lib.put_virtual("knob.dat", b"0 knob\n4 16 -9 0 -9 9 0 -9 9 0 9 -9 0 9\n4 16 -9 0 -9 9 0 -9 9 24 -9 -9 24 -9\n4 16 -4 0 -4 4 0 -4 4 -4 -4 -4 -4 -4\n0 !BC_CONN Stud 0 0 0 0 -1 0\n".to_vec());
        lib.put_virtual("collider/knob.col", b"9 0 1 0 0 0 1 0 0 0 1 0 10 0 9 14 9 null\n".to_vec());
        lib.put_virtual("peg.dat", b"0 peg\n4 16 -6 -16 0 6 -16 0 6 0 0 -6 0 0\n0 !BC_CONN Pin 0 -16 0 0 1 0 0 16\n0 !BC_CONN Stud 0 0 0 0 1 0\n".to_vec());
        let at = |name: &str, m: Mat4, line: usize| Instance { line, step: 0, m, color: 15, name: name.into(), glow: None, glue: None };
        let (up, over) = (|y: f32| Mat4::from_translation(Vec3::Y * y), Mat4::from_rotation_x(std::f32::consts::PI));
        let said = |lib: &mut Library, v: &[Instance]| analyse(lib, v).into_iter().map(|w| w.kind).collect::<Vec<_>>();
        let sensor = at("sensor.dat", Mat4::IDENTITY, 0);
        assert_eq!(said(&mut lib, &[sensor.clone(), at("knob.dat", Mat4::IDENTITY, 1)]), Vec::<&str>::new(), "from below");
        assert_eq!(said(&mut lib, &[sensor.clone(), at("knob.dat", up(-16.0) * over, 1)]), Vec::<&str>::new(), "from above");
        // The peg is in the first sensor's hole and ends where the second one's begins.
        let v = [sensor.clone(), at("peg.dat", Mat4::IDENTITY, 1), at("sensor.dat", up(16.0), 2)];
        assert_eq!(said(&mut lib, &v), ["Not connected"]);
        // The stud stands at the lower mouth, but points away from it.
        assert!(said(&mut lib, &[sensor, at("knob.dat", over, 1)]).contains(&"Not connected"));
    }

    #[test]
    fn studs_off_the_grid_still_connect() {
        // Studio lets a brick sit about 1.5 LDU off its neighbour (the WeDo 4WD car does).
        let mut lib = Library::new(None);
        let base = Instance { line: 0, step: 0, m: Mat4::from_translation(Vec3::new(0.0, 0.0, 0.0)), color: 2, name: "3020.dat".into(), glow: None, glue: None };
        let on = |z: f32| Instance { line: 1, step: 0, m: Mat4::from_translation(Vec3::new(0.0, -24.0, z)), color: 4, name: "3001.dat".into(), glow: None, glue: None };
        assert!(!analyse(&mut lib, &[base.clone(), on(1.5)]).iter().any(|w| w.kind == "Not connected"));
        assert!(analyse(&mut lib, &[base, on(10.0)]).iter().any(|w| w.kind == "Not connected"));
    }

    #[test]
    fn pin_in_technic_brick_connects() {
        let mut lib = Library::new(None);
        let brick = Instance { line: 0, step: 0, m: Mat4::from_translation(Vec3::new(0.0, -24.0, 0.0)), color: 4, name: "3700.dat".into(), glow: None, glue: None };
        let base = Instance { line: 1, step: 0, m: Mat4::from_translation(Vec3::new(0.0, 0.0, 10.0)), color: 2, name: "3020.dat".into(), glow: None, glue: None };
        // Pin turned to run along Z, its middle on the hole's front face.
        let pin = Instance { line: 2, step: 0, m: Mat4::from_translation(Vec3::new(0.0, -14.0, 10.0)) * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2), color: 0, name: "3673.dat".into(), glow: None, glue: None };
        let w = analyse(&mut lib, &[brick.clone(), base.clone(), pin.clone()]);
        assert!(w.is_empty(), "{w:?}");
        let far = Instance { m: Mat4::from_translation(Vec3::new(0.0, -14.0, 60.0)) * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2), ..pin };
        assert!(analyse(&mut lib, &[brick, base, far]).iter().any(|w| w.kind == "Not connected"));
    }

    #[test]
    fn primitives_are_told_apart_by_description() {
        use ConnKind::*;
        let k = |n: &str, d: &str| classify_primitive(n, d);
        // Studio 2.26 describes axle.dat as just "Axle"; older libraries say "Technic Axle".
        assert_eq!(k("axle.dat", "Axle"), Some(Axle));
        assert_eq!(k("axle.dat", "Technic Axle"), Some(Axle));
        assert_eq!(k("axlehole.dat", "Technic Axle Hole Closed"), Some(AxleHole));
        assert_eq!(k("axl2hole.dat", "Technic Axle Hole Reduced Closed"), Some(AxleHole));
        assert_eq!(k("peghole.dat", "Peg Hole End"), Some(PinHole));
        assert_eq!(k("connect.dat", "Technic Pin 1.0 with Base Collar"), Some(Pin));
        // Axle-shaped things that are not axles.
        assert_eq!(k("axlehols.dat", "Axle Sloped"), None);
        assert_eq!(k("axleend.dat", "Axle End Surface"), None);
        // The surface between two holes, or round a hole's corner, is not one more hole.
        for (n, d) in [
            ("npeghol2.dat", "Technic Peg Hole Negative with Top Surface Extensions"),
            ("npeghol12.dat", "Technic Peg Hole with Extended Perimeter (One Side) and Surface"),
            ("npeghol14.dat", "Technic Peg Hole Corner 0.25"),
            ("npeghole.dat", ""),
            ("dnpeghole.dat", "Duplo Peg Hole Negative"),
        ] {
            assert_eq!(k(n, d), None, "{n}");
        }
        assert_eq!(k("beamhole.dat", "Technic Beam Hole 1.0 with Adjacent Hole Negative"), Some(PinHole));
    }

    /// A tile with two holes, drawn as 32530 is: the cut-outs between them take no pin.
    #[test]
    fn cut_outs_between_pin_holes_are_not_holes() {
        let mut lib = Library::new(None);
        lib.put_virtual("connhole.dat", b"0 Technic Connector Hole Long\n4 16 6 -10 0 6 10 0 -6 10 0 -6 -10 0\n".to_vec());
        lib.put_virtual("npeghol2.dat", b"0 Technic Peg Hole Negative with Top Surface Extensions\n4 16 9 0 -10 9 0 10 6 1 3 6 1 -3\n".to_vec());
        lib.put_virtual("ttwoholes.dat", b"0 Test Tile with Two Holes\n1 16 0 -22 0 1 0 0 0 0 1 0 1 0 connhole.dat\n1 16 0 -12 10 1 0 0 0 0 1 0 -8 0 npeghol2.dat\n1 16 0 -12 -10 1 0 0 0 0 1 0 8 0 npeghol2.dat\n1 16 0 -2 0 1 0 0 0 0 1 0 -1 0 connhole.dat\n".to_vec());
        let g = lib.part("ttwoholes.dat");
        let ys: Vec<f32> = g.conns.iter().filter(|c| c.kind == ConnKind::PinHole).map(|c| c.pos.y).collect();
        assert_eq!(ys, [-22.0, -2.0], "{:?}", g.conns);
    }

    /// The stop ring of a bar (63965) is a cylinder of hole size as well, but one seen from outside.
    #[test]
    fn a_solid_ring_of_hole_size_is_not_a_hole() {
        let (ok, flip, ring) = ("0 BFC CERTIFY CCW\n", "0 BFC INVERTNEXT\n", "1 16 0 0 0 6 0 0 0 8 0 0 0 6 4-4cyli.dat\n");
        let sub = "1 16 0 0 0 1 0 0 0 1 0 0 0 1 s/tring.dat\n";
        for (what, piece, part, holes) in [
            ("a ring", String::new(), format!("{ok}{ring}"), 0),
            ("a bore", String::new(), format!("{ok}{flip}{ring}"), 1),
            ("a ring after a bore", String::new(), format!("{ok}{flip}{sub}{ring}"), 0),
            ("a ring in a subpart", format!("{ok}{ring}"), format!("{ok}{sub}"), 0),
            ("a bore in a subpart", format!("{ok}{flip}{ring}"), format!("{ok}{sub}"), 1),
            ("a ring in a subpart turned inside out", format!("{ok}{ring}"), format!("{ok}{flip}{sub}"), 1),
            ("a file that doesn't say which way it faces", String::new(), ring.to_string(), 1),
            ("a subpart that doesn't say", ring.to_string(), format!("{ok}{sub}"), 1),
        ] {
            let mut lib = Library::new(None);
            lib.put_virtual("4-4cyli.dat", b"0 Cylinder 1.0\n0 BFC CERTIFY CCW\n4 16 1 0 0 1 1 0 -1 1 0 -1 0 0\n".to_vec());
            lib.put_virtual("s/tring.dat", format!("0 ~Test Piece\n{piece}").into_bytes());
            lib.put_virtual("tpeg.dat", format!("0 Test Peg\n{part}").into_bytes());
            let g = lib.part("tpeg.dat");
            assert_eq!(g.conns.iter().filter(|c| c.kind == ConnKind::PinHole).count(), holes, "{what}: {:?}", g.conns);
        }
    }

    /// A hollow stud (11203) or pin (32556b) is a cylinder of hole size from outside too. No pin goes in, but a bar does.
    #[test]
    fn a_hollow_peg_takes_a_bar() {
        let (peg, bore) = ("1 16 0 0 0 6 0 0 0 8 0 0 0 6 4-4cyli.dat\n", "0 BFC INVERTNEXT\n1 16 0 0 0 4 0 0 0 8 0 0 0 4 4-4cyli.dat\n");
        for (what, more, holes) in [
            ("a hollow stud", bore, 1),
            ("a solid peg", "", 0),
            ("a peg with a bar on its end", "1 16 0 8 0 4 0 0 0 12 0 0 0 4 4-4cyli.dat\n", 0),
            ("a stop ring round a bar", "1 16 0 -6 0 4 0 0 0 20 0 0 0 4 4-4cyli.dat\n", 0),
            ("a hollow stud whose bar hole is known", "0 !BC_CONN Clip 0 0.5 0 0 -1 0 -8 0\n0 BFC INVERTNEXT\n1 16 0 0 0 4 0 0 0 8 0 0 0 4 4-4cyli.dat\n", 1),
        ] {
            let mut lib = Library::new(None);
            lib.put_virtual("4-4cyli.dat", b"0 Cylinder 1.0\n0 BFC CERTIFY CCW\n4 16 1 0 0 1 1 0 -1 1 0 -1 0 0\n".to_vec());
            lib.put_virtual("tstud.dat", format!("0 Test Stud\n0 BFC CERTIFY CCW\n{peg}{more}").into_bytes());
            let g = lib.part("tstud.dat");
            assert_eq!(g.conns.iter().map(|c| c.kind).collect::<Vec<_>>(), vec![ConnKind::Clip; holes], "{what}: {:?}", g.conns);
        }
    }

    /// An axle hole may be drawn as an axle turned inside out (10152, 99386).
    #[test]
    fn an_axle_seen_from_inside_is_an_axle_hole() {
        let mut lib = Library::new(None);
        lib.put_virtual("axle.dat", b"0 Technic Axle Section\n0 BFC CERTIFY CCW\n4 16 1 0 0 1 1 0 -1 1 0 -1 0 0\n".to_vec());
        for (what, flip, kind) in [("an axle", "", ConnKind::Axle), ("an axle's hole", "0 BFC INVERTNEXT\n", ConnKind::AxleHole)] {
            lib.put_virtual("hub.dat", format!("0 Test Hub\n0 BFC CERTIFY CCW\n{flip}1 16 0 0 0 1 0 0 0 20 0 0 0 1 axle.dat\n").into_bytes());
            assert_eq!(lib.part("hub.dat").conns.iter().map(|c| (c.kind, c.hi - c.lo)).collect::<Vec<_>>(), [(kind, 20.0)], "{what}");
        }
    }

    /// The hole of the axle joiner 18948 is listed 27.5 deep, past the wall that closes it at 19.5. Behind the
    /// one in the wheel rim 66727 a bore for a bar goes on, too narrow for a pin or an axle.
    #[test]
    fn a_wall_inside_a_listed_hole_ends_it() {
        let mut lib = Library::new(None);
        let wall = |z: f32| format!("4 16 -9 -9 {z} 9 -9 {z} 9 9 {z} -9 9 {z}\n");
        // A wall with a round opening.
        let ring = |z: f32, r: f32| -> String {
            let at = |k: i32, r: f32| ((k as f32 * std::f32::consts::FRAC_PI_4).cos() * r, (k as f32 * std::f32::consts::FRAC_PI_4).sin() * r);
            (0..8).map(|k| [at(k, r), at(k + 1, r), at(k + 1, 12.0), at(k, 12.0)]).map(|q| q.map(|(x, y)| format!("{x} {y} {z}")).join(" ")).map(|q| format!("4 16 {q}\n")).collect()
        };
        for (what, walls, want) in [
            ("a narrower bore that goes on", ring(27.5, 4.0), Some(27.5)),
            ("one that starts before the listed end", ring(19.5, 4.0) + &ring(29.5, 4.0), Some(19.5)),
            ("an opening as wide as the hole", ring(27.5, 6.5), None),
            ("a wall before the listed end", wall(19.5) + &wall(39.5), Some(19.5)),
            ("a wall at the end", wall(27.5), Some(27.5)),
            ("a hole right through", String::new(), None),
            ("a wall in the middle of a hole open at both ends", wall(13.75), None),
        ] {
            lib.put_virtual("a.dat", format!("0 a\n3 16 8 8 10 9 8 10 9 9 10\n{walls}").into_bytes());
            let hole = Conn { kind: ConnKind::AxleHole, pos: Vec3::ZERO, axis: Vec3::Z, lo: 0.0, hi: 27.5 };
            let deep = closed_end(&lib.part("a.dat"), &hole);
            assert_eq!(deep.map(|d| (d.0.z, (d.1 * 10.0).round() / 10.0)), want.map(|d| (1.0, d)), "{what}");
        }
    }

    /// Studio lists the mouths of an axle hole as anti-studs too (32271's ends), and a pin's tip as a stud:
    /// so a pin stayed in the axle hole. The opening under a brick is still one.
    #[test]
    fn an_axle_holes_mouth_is_no_anti_stud() {
        let mut lib = Library::new(None);
        let mouths = "0 !BC_CONN AntiStud 0 10 0 0 1 0\n0 !BC_CONN AntiStud 0 -10 0 0 -1 0\n0 !BC_CONN AntiStud 20 10 0 0 1 0\n";
        for (hole, left) in [("AxleHole", vec![20.0]), ("PinHole", vec![0.0, 0.0, 20.0])] {
            lib.put_virtual("a.dat", format!("0 a\n0 !BC_CONN {hole} 0 -10 0 0 1 0 0 20\n{mouths}").into_bytes());
            let anti: Vec<f32> = lib.part("a.dat").conns.iter().filter(|c| c.kind == ConnKind::AntiStud).map(|c| c.pos.x).collect();
            assert_eq!(anti, left, "{hole}");
        }
    }

    /// The rim of an axle hole (32013) is an open bore of hole size too, but far too shallow for a pin.
    #[test]
    fn a_shallow_rim_on_its_own_is_not_a_hole() {
        for (what, pieces, holes) in [
            ("a rim", &[(0, 1)][..], 0),
            ("a rim drawn twice", &[(0, 1), (0, 1)], 0),
            ("a rim at each end of a part", &[(0, 1), (19, 1)], 0),
            ("a hole and its rim", &[(0, 2), (2, 16)], 2),
            ("three rings that make a hole", &[(0, 1), (3, 2), (7, 2)], 3),
            ("a hole in a thin plate", &[(0, 4)], 1),
        ] {
            let mut lib = Library::new(None);
            lib.put_virtual("4-4cyli.dat", b"0 Cylinder 1.0\n4 16 1 0 0 1 1 0 -1 1 0 -1 0 0\n".to_vec());
            let part: String = pieces.iter().map(|(y, len)| format!("1 16 0 {y} 0 6 0 0 0 {len} 0 0 0 6 4-4cyli.dat\n")).collect();
            lib.put_virtual("trim.dat", format!("0 Test Connector\n{part}").into_bytes());
            let g = lib.part("trim.dat");
            assert_eq!(g.conns.iter().filter(|c| c.kind == ConnKind::PinHole).count(), holes, "{what}: {:?}", g.conns);
        }
        // A ribbed hose (72504) is a row of rings: a pin goes in at its first and its last.
        let mut lib = Library::new(None);
        lib.put_virtual("4-4cyli.dat", b"0 Cylinder 1.0\n4 16 1 0 0 1 1 0 -1 1 0 -1 0 0\n".to_vec());
        let ring = |y: &i32| format!("1 16 0 {y} 0 6 0 0 0 1 0 0 0 6 4-4cyli.dat\n");
        lib.put_virtual("those.dat", format!("0 Test Hose\n{}", [0, 4, 9, 13, 18, 22].iter().map(ring).collect::<String>()).into_bytes());
        let spans: Vec<_> = lib.part("those.dat").conns.iter().map(|c| (c.kind, c.span_along(Vec3::Y))).collect();
        assert_eq!(spans, [(0.0, 1.0), (22.0, 23.0)].map(|s| (ConnKind::PinHole, s)));
        // An axle hole's rims are its ends: an axle still sits flush with the part (41669).
        let mut lib = Library::new(None);
        lib.put_virtual("4-4cyli.dat", b"0 Cylinder 1.0\n4 16 1 0 0 1 1 0 -1 1 0 -1 0 0\n".to_vec());
        lib.put_virtual("axlehole.dat", b"0 Technic Axle Hole Closed\n4 16 2 0 2 2 1 2 -2 1 -2 -2 0 -2\n".to_vec());
        lib.put_virtual("ttooth.dat", b"0 Test Tooth with Axlehole\n1 16 0 0 0 6 0 0 0 2 0 0 0 6 4-4cyli.dat\n1 16 0 2 0 1 0 0 0 16 0 0 0 1 axlehole.dat\n1 16 0 18 0 6 0 0 0 2 0 0 0 6 4-4cyli.dat\n".to_vec());
        let g = lib.part("ttooth.dat");
        let spans: Vec<_> = g.conns.iter().map(|c| (c.kind, c.span_along(Vec3::Y))).collect();
        assert_eq!(spans, [(0.0, 2.0), (2.0, 18.0), (18.0, 20.0)].map(|s| (ConnKind::AxleHole, s)));
        // Nor does the round bore take a pin that some axle holes' crosses are drawn in (2994);
        // a round opening in front of an axle hole does (2825).
        lib.put_virtual("twheel.dat", b"0 Test Wheel with Axle Hole\n1 16 0 0 0 1 0 0 0 20 0 0 0 1 axlehole.dat\n1 16 0 0 0 6 0 0 0 20 0 0 0 6 4-4cyli.dat\n".to_vec());
        lib.put_virtual("tboss.dat", b"0 Test Beam with Boss\n1 16 0 0 0 1 0 0 0 10 0 0 0 1 axlehole.dat\n1 16 0 -10 0 6 0 0 0 10 0 0 0 6 4-4cyli.dat\n".to_vec());
        for (part, holes) in [("twheel.dat", vec![(ConnKind::AxleHole, (0.0, 20.0))]), ("tboss.dat", vec![(ConnKind::AxleHole, (0.0, 10.0)), (ConnKind::PinHole, (-10.0, 0.0))])] {
            let got: Vec<_> = lib.part(part).conns.iter().map(|c| (c.kind, c.span_along(Vec3::Y))).collect();
            assert_eq!(got, holes, "{part}");
        }
    }

    #[test]
    fn studs_from_geometry() {
        let mut lib = Library::new(None);
        let g = lib.part("3001.dat");
        let studs = g.conns.iter().filter(|c| c.kind == ConnKind::Stud).count();
        let anti = g.conns.iter().filter(|c| c.kind == ConnKind::AntiStud).count();
        assert_eq!((studs, anti), (8, 8));
    }
}

#[cfg(test)]
mod scale_tests {
    use super::*;

    #[test]
    fn three_thousand_parts_stay_fast() {
        let mut s = String::from("0 FILE main.ldr\n");
        for k in 0..1500 {
            let (x, z, y) = ((k % 30) * 40, ((k / 30) % 25) * 40, -24 * (k / 750) as i32);
            s += &format!("1 4 {x} {y} {z} 1 0 0 0 1 0 0 0 1 3003.dat\n");
            if k % 50 == 0 {
                s += "0 STEP\n";
            }
        }
        s += "1 16 0 -100 0 1 0 0 0 1 0 0 0 1 sub.ldr\n0 NOFILE\n0 FILE sub.ldr\n";
        for k in 0..1500 {
            s += &format!("1 1 {} 0 0 1 0 0 0 1 0 0 0 1 3024.dat\n", k * 20);
        }
        let d = Document::parse(s.as_bytes());
        let mut lib = Library::new(None);
        let t = std::time::Instant::now();
        let inst = collect_instances(&d, &d.submodels()[0]);
        let w = analyse(&mut lib, &inst);
        let ms = t.elapsed().as_millis();
        assert_eq!(inst.len(), 3000);
        assert!(ms < 3000, "collect + analyse took {ms} ms");
        println!("3000 parts: collect+analyse {ms} ms, {} warnings", w.len());
    }
}

#[cfg(test)]
mod real_library {
    use super::*;

    /// Technic combinations from real parts (see `TECHNIC_CASES`), when LDRAWDIR points at a
    /// library. The built-in parts describe their axle "Technic Axle", the real library just
    /// "Axle": a test on the built-in set alone passed while real axles stayed unconnected.
    #[test]
    fn technic_combinations_on_real_parts() {
        let Ok(dir) = std::env::var("LDRAWDIR") else { return };
        let mut lib = Library::new(Some(PathBuf::from(dir)));
        let bad: Vec<String> = TECHNIC_CASES
            .iter()
            .filter_map(|(name, clean, lines)| check_technic_case(&mut lib, *clean, lines).err().map(|e| format!("{name}: {e}")))
            .collect();
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    /// An old number connects like the part it was renamed to: the 24 tooth gear 3648 has 3648b's axle hole.
    #[test]
    fn renamed_parts_connect_like_what_they_became() {
        let Ok(dir) = std::env::var("LDRAWDIR") else { return };
        let mut lib = Library::new(Some(PathBuf::from(&dir)));
        let all = std::env::var("BC_ALL_RENAMED").is_ok();
        let mut old: Vec<String> = match all {
            true => std::fs::read_dir(Path::new(&dir).join("parts")).unwrap().filter_map(|e| e.ok()?.file_name().into_string().ok()).collect(),
            false => ["3648.dat", "32198.dat", "206.dat", "6538.dat"].map(String::from).to_vec(),
        };
        old.sort();
        let mut differ = vec![];
        for o in old {
            let Some(to) = lib.commands(&o).and_then(|f| Some(description_of(&f.cmds).strip_prefix("~Moved to ")?.trim().to_string())) else { continue };
            // (only where nothing but the number changed)
            let same = lib.commands(&o).and_then(|f| only_piece(&f.cmds)).is_some_and(|p| p.1 == Mat4::IDENTITY);
            let kinds = |c: &[Conn]| c.iter().map(|c| format!("{:?}", c.kind)).fold(std::collections::BTreeMap::new(), |mut m, k| { *m.entry(k).or_insert(0) += 1; m });
            let (a, b) = (kinds(&lib.part(&o).conns), kinds(&lib.part(&format!("{to}.dat")).conns));
            if same && a != b {
                differ.push(format!("{o} {a:?}, {to} {b:?}"));
            }
        }
        if all {
            return eprintln!("{} differ\n{}", differ.len(), differ.join("\n"));
        }
        assert!(differ.is_empty(), "{differ:#?}");
    }

    /// Runs against the official LDraw library when LDRAWDIR points at it.
    #[test]
    fn real_parts() {
        let Ok(dir) = std::env::var("LDRAWDIR") else { return };
        let mut lib = Library::new(Some(PathBuf::from(&dir)));
        // BC_SCAN=<words>: scan the library's parts whose description has one of the words
        // (comma separated) and list those whose connections look incomplete (diagnostics).
        if let Ok(words) = std::env::var("BC_SCAN") {
            let words: Vec<String> = words.split(',').map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect();
            let mut names: Vec<String> = std::fs::read_dir(PathBuf::from(&dir).join("parts"))
                .unwrap()
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.to_lowercase().ends_with(".dat"))
                .collect();
            names.sort();
            let (mut seen, mut no_axle_hole, mut no_pin_hole) = (0, 0, 0);
            for n in names {
                let head = std::fs::read(PathBuf::from(&dir).join("parts").join(&n)).ok().map(|b| String::from_utf8_lossy(&b).lines().next().unwrap_or("").to_lowercase());
                let Some(head) = head else { continue };
                if head.starts_with("0 ~") || !words.iter().any(|w| head.contains(w.as_str())) {
                    continue;
                }
                let g = lib.part(&n);
                seen += 1;
                let count = |k: ConnKind| g.conns.iter().filter(|c| c.kind == k).count();
                let (ah, ph, ax, pn) = (count(ConnKind::AxleHole), count(ConnKind::PinHole), count(ConnKind::Axle), count(ConnKind::Pin));
                let wants_axle_hole = head.contains("axle hole") || head.contains("axlehole");
                let wants_pin_hole = head.contains("pin hole") || head.contains("with holes") || head.contains("with hole");
                if wants_axle_hole && ah == 0 {
                    no_axle_hole += 1;
                    println!("NO-AXLEHOLE {n} '{}' pinholes {ph} axles {ax} pins {pn}", &head[2..]);
                }
                if wants_pin_hole && ph == 0 {
                    no_pin_hole += 1;
                    println!("NO-PINHOLE  {n} '{}' axleholes {ah} axles {ax} pins {pn}", &head[2..]);
                }
            }
            println!("scanned {seen} parts; wanting an axle hole but none {no_axle_hole}; wanting a pin hole but none {no_pin_hole}");
            return;
        }
        // BC_PARTS="3713.dat,3648b.dat": list these parts' connections instead (diagnostics).
        if let Ok(list) = std::env::var("BC_PARTS") {
            for p in list.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                let g = lib.part(p);
                let b = g.bbox();
                println!("{p} '{}' bbox {:?}..{:?}", g.desc, b.min, b.max);
                for c in g.conns.iter().filter(|c| !matches!(c.kind, ConnKind::Stud | ConnKind::AntiStud)) {
                    println!("    {:?} at {:?} axis {:?} lo {:.1} hi {:.1}", c.kind, c.pos, c.axis, c.lo, c.hi);
                }
                let studs = g.conns.iter().filter(|c| c.kind == ConnKind::Stud).count();
                let anti = g.conns.iter().filter(|c| c.kind == ConnKind::AntiStud).count();
                println!("    studs {studs} anti-studs {anti}");
            }
            return;
        }
        for p in ["3001.dat", "3700.dat", "3673.dat", "32523.dat", "3068b.dat", "3005.dat", "3062b.dat", "3039.dat"] {
            let t = std::time::Instant::now();
            let g = lib.part(p);
            let count = |k: ConnKind| g.conns.iter().filter(|c| c.kind == k).count();
            println!(
                "{p} '{}' tris {} | stud {} anti {} pin {} pinhole {} axle {} axlehole {} | {} ms",
                g.desc, g.tris.len(), count(ConnKind::Stud), count(ConnKind::AntiStud), count(ConnKind::Pin),
                count(ConnKind::PinHole), count(ConnKind::Axle), count(ConnKind::AxleHole), t.elapsed().as_millis()
            );
            for c in g.conns.iter().filter(|c| !matches!(c.kind, ConnKind::Stud | ConnKind::AntiStud)) {
                println!("    {:?} at {:?} axis {:?}", c.kind, c.pos, c.axis);
            }
        }
        let brick = Instance { line: 0, step: 0, m: Mat4::from_translation(Vec3::new(0.0, -24.0, 0.0)), color: 4, name: "3700.dat".into(), glow: None, glue: None };
        let base = Instance { line: 1, step: 0, m: Mat4::from_translation(Vec3::new(0.0, 0.0, 10.0)), color: 2, name: "3001.dat".into(), glow: None, glue: None };
        let pin = Instance { line: 2, step: 0, m: Mat4::from_translation(Vec3::new(0.0, -14.0, 10.0)) * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2), color: 0, name: "3673.dat".into(), glow: None, glue: None };
        let w = analyse(&mut lib, &[brick, base, pin]);
        assert!(w.is_empty(), "real pin in real Technic brick: {w:?}");
        let w = analyse(&mut lib, &axle_through_two_beams(-10.0));
        assert!(w.is_empty(), "real axle 8 through two real beams: {w:?}");
    }
}

/// Two 3-hole beams stacked, with an axle 8 standing in the end hole; `axle_y` is its middle.
/// Used by the unit tests and the in-app self-test.
pub fn axle_through_two_beams(axle_y: f32) -> Vec<Instance> {
    let at = |line, m: Mat4, name: &str| Instance { line, step: 0, m, color: 0, name: name.into(), glow: None, glue: None };
    vec![
        at(0, Mat4::IDENTITY, "32523.dat"),
        at(1, Mat4::from_translation(Vec3::new(0.0, -20.0, 0.0)), "32523.dat"),
        // Axle 8 runs along X; turned upright to go through the vertical holes at z = 20.
        at(2, Mat4::from_translation(Vec3::new(0.0, axle_y, 20.0)) * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2), "3707.dat"),
    ]
}

/// Technic combinations built from real library parts (the LDraw / Studio `parts` folder, not
/// the few built-in ones): (name, joins cleanly, part lines). A clean case must give no
/// warning at all; the others are deliberately wrong and must report a loose part. Each pair
/// of numbers in a line is the usual LDraw matrix; pins and axles stand upright (Y) or along Z.
/// Used by the unit test (when LDRAWDIR is set) and by the in-app self-test.
pub const TECHNIC_CASES: &[(&str, bool, &[&str])] = &[
    ("pin in a beam", true, &["1 4 0 0 0 1 0 0 0 1 0 0 0 1 32523.dat", "1 1 0 0 0 0 -1 0 1 0 0 0 0 1 3673.dat"]),
    (
        "pin through two stacked beams",
        true,
        &["1 4 0 0 0 1 0 0 0 1 0 0 0 1 32523.dat", "1 14 0 20 0 1 0 0 0 1 0 0 0 1 32523.dat", "1 1 0 10 0 0 -1 0 1 0 0 0 0 1 3673.dat"],
    ),
    (
        "two beams crossed, one pin",
        true,
        &["1 4 0 0 0 1 0 0 0 1 0 0 0 1 32523.dat", "1 14 0 20 0 0 0 1 0 1 0 -1 0 0 32523.dat", "1 1 0 10 0 0 -1 0 1 0 0 0 0 1 3673.dat"],
    ),
    ("pin 6 LDU off the hole", false, &["1 4 0 0 0 1 0 0 0 1 0 0 0 1 32523.dat", "1 1 6 0 0 0 -1 0 1 0 0 0 0 1 3673.dat"]),
    (
        "axle 6 through two beams and a bush",
        true,
        &[
            "1 4 0 0 0 1 0 0 0 1 0 0 0 1 32523.dat",
            "1 14 0 20 0 1 0 0 0 1 0 0 0 1 32523.dat",
            "1 7 0 40 0 1 0 0 0 0 -1 0 1 0 3713.dat",
            "1 1 0 20 0 0 -1 0 1 0 0 0 0 1 3706.dat",
        ],
    ),
    (
        "axle 6 not reaching the third beam",
        false,
        &[
            "1 4 0 0 0 1 0 0 0 1 0 0 0 1 32523.dat",
            "1 14 0 20 0 1 0 0 0 1 0 0 0 1 32523.dat",
            "1 7 0 100 0 1 0 0 0 1 0 0 0 1 32523.dat",
            "1 1 0 20 0 0 -1 0 1 0 0 0 0 1 3706.dat",
        ],
    ),
    (
        "8 and 24 tooth gears meshing on axles in a beam",
        true,
        &[
            "1 4 0 0 0 1 0 0 0 1 0 0 0 1 32316.dat",
            "1 1 0 0 -20 0 -1 0 1 0 0 0 0 1 3706.dat",
            "1 1 0 0 20 0 -1 0 1 0 0 0 0 1 3706.dat",
            "1 14 0 -20 -20 1 0 0 0 0 -1 0 1 0 3647.dat",
            "1 7 0 -20 20 1 0 0 0 0 -1 0 1 0 3648b.dat",
        ],
    ),
    (
        "cross block, pin and beam",
        true,
        &["1 7 0 0 0 1 0 0 0 1 0 0 0 1 6536.dat", "1 4 0 20 20 0 0 1 1 0 0 0 1 0 32523.dat", "1 1 0 20 10 0 0 1 0 1 0 -1 0 0 3673.dat"],
    ),
    (
        "pin through a Technic brick into a beam",
        true,
        &["1 4 0 0 0 1 0 0 0 1 0 0 0 1 3701.dat", "1 1 0 10 0 0 0 1 0 1 0 -1 0 0 3673.dat", "1 14 20 10 20 0 0 1 1 0 0 0 1 0 32523.dat"],
    ),
    (
        "axle pin: pin end in a beam, axle end in a cross block",
        true,
        &["1 4 -10 0 0 0 -1 0 1 0 0 0 0 1 32523.dat", "1 1 0 0 0 1 0 0 0 1 0 0 0 1 43093.dat", "1 7 10 0 0 1 0 0 0 1 0 0 0 1 6536.dat"],
    ),
];

/// Placed parts from LDraw part lines (line numbers are the positions in `lines`).
pub fn instances_from_lines(lines: &[&str]) -> Vec<Instance> {
    lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| match parse_line(l) {
            Line::Part(p) => Some(Instance { line: i, step: 0, m: p.m, color: p.color, name: p.name, glow: None, glue: None }),
            Line::Raw(_) => None,
        })
        .collect()
}

/// Runs one `TECHNIC_CASES` entry: `Ok(())` when it behaves as stated, else what went wrong.
/// `Err` also when a part is missing from the library (the case cannot be judged then).
pub fn check_technic_case(lib: &mut Library, clean: bool, lines: &[&str]) -> Result<(), String> {
    let inst = instances_from_lines(lines);
    if let Some(i) = inst.iter().find(|i| lib.part(&i.name).missing) {
        return Err(format!("{} is not in the parts library", i.name));
    }
    let w = analyse(lib, &inst);
    let texts: Vec<String> = w.iter().map(|w| format!("{}: {}", w.kind, w.text)).collect();
    if clean && !w.is_empty() {
        return Err(format!("should join cleanly but warns: {}", texts.join("; ")));
    }
    if !clean && !w.iter().any(|w| w.kind == "Not connected") {
        return Err("should leave a part loose but reports no Not connected".into());
    }
    Ok(())
}

#[cfg(test)]
mod axle_tests {
    use super::*;

    /// A shaft's connection point is its end. Meeting a hole's face with the shaft pointing away
    /// leaves it outside the hole; `insertion_shift` pushes it in, and leaves the rest alone.
    #[test]
    fn shaft_pointing_away_from_a_hole_is_pushed_in() {
        // A bush 20 LDU long: its hole point is on one face, its axis points out of the bush.
        let hole = Conn { kind: ConnKind::AxleHole, pos: Vec3::new(0.0, 0.0, -10.0), axis: Vec3::NEG_Z, lo: -20.0, hi: 0.0 };
        let pointing_in = Conn { kind: ConnKind::Axle, pos: hole.pos, axis: Vec3::NEG_Z, lo: -120.0, hi: 0.0 };
        let pointing_away = Conn { axis: Vec3::Z, ..pointing_in };
        assert!(pointing_in.joins_axially(&hole) && pointing_in.insertion_shift(&hole) == 0.0);
        assert!(!pointing_away.joins_axially(&hole), "touching the face is not a connection");
        let slide = pointing_away.insertion_shift(&hole);
        assert!((slide - 20.0).abs() < 1e-3, "pushed in by the bush's length, got {slide}");
        let pushed = Conn { pos: pointing_away.pos + pointing_away.axis * slide, ..pointing_away };
        assert!(pushed.joins_axially(&hole) && pushed.insertion_shift(&hole) == 0.0);
        // Same from the other face: the shaft lies beyond the far face (its body runs 0..120
        // ahead of its end) and is pulled back through.
        let far = Conn { pos: Vec3::new(0.0, 0.0, 10.0), axis: Vec3::Z, lo: 0.0, hi: 120.0, ..pointing_in };
        assert!(!far.joins_axially(&hole));
        let slide = far.insertion_shift(&hole);
        assert!((slide + 20.0).abs() < 1e-3, "pulled back by the bush's length, got {slide}");
        let pulled = Conn { pos: far.pos + far.axis * slide, ..far };
        assert!(pulled.joins_axially(&hole) && pulled.insertion_shift(&hole) == 0.0);
        // A pin that does not belong (wrong kind) or sits off the line stays where it is.
        assert_eq!(Conn { kind: ConnKind::Pin, ..pointing_away }.insertion_shift(&hole), 0.0);
        assert_eq!(Conn { pos: pointing_away.pos + Vec3::X * 12.0, ..pointing_away }.insertion_shift(&hole), 0.0);
    }

    #[test]
    fn axle_through_two_beams_connects_without_collisions() {
        let mut lib = Library::new(None);
        // Both axle ends are 60+ LDU from every hole face: only the whole length can join them.
        let w = analyse(&mut lib, &axle_through_two_beams(-10.0));
        assert!(w.is_empty(), "{w:?}");
        // Stopping short of the beams, the axle is loose.
        let w = analyse(&mut lib, &axle_through_two_beams(-120.0));
        assert!(w.iter().any(|w| w.kind == "Not connected"), "{w:?}");
        // Same axle moved past the end of the beams: loose again.
        let mut v = axle_through_two_beams(-10.0);
        v[2].m.w_axis.z = 50.0;
        assert!(analyse(&mut lib, &v).iter().any(|w| w.kind == "Not connected"));
    }
}

#[cfg(test)]
mod studio_files_tests {
    use super::*;

    #[test]
    fn studio_connectivity_and_collider_files_read() {
        // One stud grid (2 x 2 half cells: a single stud at the centre cell) and a pin hole 20 long.
        let mut b = Vec::new();
        let rec = |b: &mut Vec<u8>, t: i16, sub: i16, pos: [f32; 3], axis_y: [f32; 3]| {
            b.extend(t.to_le_bytes());
            b.extend(sub.to_le_bytes());
            for v in [1.0f32, 0.0, 0.0, axis_y[0], axis_y[1], axis_y[2], 0.0, 0.0, 1.0, pos[0], pos[1], pos[2]] {
                b.extend(v.to_le_bytes());
            }
        };
        rec(&mut b, 3, 23, [-10.0, 0.0, 10.0], [0.0, 1.0, 0.0]);
        b.extend(2i16.to_le_bytes());
        b.extend(2i16.to_le_bytes());
        for k in 0..9 {
            b.extend((if k == 4 { 10i16 } else { 0 }).to_le_bytes());
            b.extend(4i16.to_le_bytes());
        }
        rec(&mut b, 0, 2, [0.0, 10.0, -10.0], [0.0, 0.0, -1.0]);
        b.extend([0u8, 0]);
        b.extend(20.0f32.to_le_bytes());
        b.extend([0u8, 0]);
        let c = studio_conns(&b);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].kind, c[0].pos, c[0].axis), (ConnKind::Stud, Vec3::new(0.0, 0.0, 0.0), Vec3::NEG_Y));
        assert_eq!((c[1].kind, c[1].hi, c[1].axis), (ConnKind::PinHole, 20.0, Vec3::Z));
        // For an .io, in Studio's newer layout: a stud and a stud socket (133 bytes each for
        // 3 x 3 cells), then six axial ones (65 each). Nothing may get lost on the way.
        let grid = b[..92].to_vec();
        b.splice(92..92, [&[2u8, 0, 1, 0][..], &grid[4..]].concat());
        for (sub, len) in [(3, 19.4f32), (6, 22.0), (7, 40.0), (13, 6.0), (12, 7.0)] {
            rec(&mut b, 0, sub, [1.0, 2.0, 3.0], [0.0, 1.0, 0.0]);
            b.extend([0u8, 0]);
            b.extend(len.to_le_bytes());
            b.extend([0u8, 0]);
        }
        let new = studio_conns_for_io(&b);
        assert_eq!((new.len(), &new[266..274], &new[322..331]), (2 * 133 + 6 * 65, &[16u8, 0, 0, 0, 64, 0, 0, 0][..], &[0u8, 0, 0, 0, 0xa0, 0x41, 0, 0, 0][..]));
        assert_eq!((studio_conns(&new).len(), format!("{:?}", studio_conns(&new))), (8, format!("{:?}", studio_conns(&b))));
        // A bar and a clip as Studio 2.26 itself wrote them for a part with these two.
        let (bar, clip) = new[new.len() - 130..].split_at(65);
        assert_eq!((&bar[..8], &bar[56..]), (&[16u8, 0, 0, 0, 0, 0, 0, 1][..], &[0u8, 0, 0, 0, 0xc0, 0x40, 0, 0, 0][..]));
        assert_eq!((&clip[..8], &clip[56..]), (&[16u8, 0, 0, 0, 0, 0, 64, 0][..], &[0u8, 0, 0, 0, 0xe0, 0x40, 1, 0, 0][..]));
        // An empty file, one that has that layout already, one with a connection of another kind
        // (a joint) and a hinge as Studio writes it (its type's low half is 0) stay as they are.
        rec(&mut b, 4, 1, [0.0; 3], [0.0, 1.0, 0.0]);
        b.extend([0u8; 2]);
        let hinge = [&262144i32.to_le_bytes()[..], &[0; 136]].concat();
        for same in [&new[..], b"", &b, &hinge] {
            assert_eq!(studio_conns_for_io(same), same);
        }
        let boxes = studio_colliders("9 0 1.0000 0.0000 0.0000 0.0000 1.0000 0.0000 0.0000 0.0000 1.0000 0.0 2.0 0.0 38.5 0.5 18.5 null\nnot a box\n");
        assert_eq!(boxes.len(), 1);
        assert_eq!((boxes[0].0, boxes[0].1), (Vec3::new(0.0, 2.0, 0.0), Vec3::new(38.5, 0.5, 18.5)));
    }

    /// Shock absorbers and suspension arms with a brick, a beam, an axle or a pin pushed
    /// through their material must be reported as colliding. Needs a parts library.
    #[test]
    fn suspension_parts_collide_with_what_goes_through_them() {
        let Some(root) = find_ldraw_dir(None, true).filter(|r| r.join("parts/73129.dat").is_file()) else {
            eprintln!("skipped: no parts library");
            return;
        };
        let mut lib = Library::new(Some(root));
        let parts = ["73129.dat", "76138.dat", "76537.dat", "41838.dat", "48912c01.dat", "48912c04.dat", "32181c05.dat", "2909c01.dat", "74741-f1.dat", "75348-f1.dat", "47373-f1.dat", "32294.dat", "57515.dat", "2738.dat", "32195b.dat", "15459.dat", "6572.dat"];
        let mut missed = Vec::new();
        for p in parts {
            let g = lib.part(p);
            if g.missing {
                continue;
            }
            // A point on the part's own surface near the middle of its body.
            let c = g.body().center();
            let on = g.tris.iter().map(|(t, _)| (t[0] + t[1] + t[2]) / 3.0).min_by(|a, b| a.distance(c).total_cmp(&b.distance(c))).unwrap();
            for other in ["3005.dat", "3702.dat", "3706.dat", "2780.dat"] {
                let o = lib.part(other);
                let m = Mat4::from_translation(on - o.body().center());
                let inst = vec![
                    Instance { line: 0, step: 0, m: Mat4::IDENTITY, color: 4, name: p.into(), glow: None, glue: None },
                    Instance { line: 1, step: 0, m, color: 1, name: other.into(), glow: None, glue: None },
                ];
                let w = analyse(&mut lib, &inst);
                if !w.iter().any(|w| w.kind == "Collision") {
                    let ob = Obb::new(&o, &m, 1.5);
                    let inside = g.tris.iter().flat_map(|(t, _)| t.iter()).filter(|v| (0..3).all(|k| (**v - ob.c).dot(ob.a[k]).abs() < ob.h[k])).count();
                    if inside > 0 {
                    missed.push(format!("{p} ({}) through {other}: {:?}; conns {}, colliders {}, own vertices inside the probe {inside}", g.desc, w.iter().map(|w| w.kind).collect::<Vec<_>>(), g.conns.len(), g.colliders.len()));
                    }
                }
            }
        }
        assert!(missed.is_empty(), "no collision reported:\n{}", missed.join("\n"));
    }
}