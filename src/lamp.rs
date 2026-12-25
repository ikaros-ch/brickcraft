//! Light: which spots of a part can light up (`lamp` lines), and what a placed part gives off, as a
//! whole (right-click > Emit Light) or from those spots.

use crate::ldraw::{fmt_color, norm_name, parse_color, Aabb, ColourTable, Extras, Glow, Line, PartGeom};
use crate::pathtrace::hull_xz;
use crate::{bundle, ownflex};
use eframe::egui;
use glam::{Mat4, Vec3};
use std::collections::HashMap;
use std::sync::Arc;

/// The faces a light is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Faces {
    All,
    /// Those of one LDraw colour; 16 is the colour the piece was given.
    Color(u32),
    /// A flat patch of its own, in the middle of the box across its thinnest side.
    Round,
    Square,
}

impl Faces {
    pub fn read(word: &str) -> Option<Faces> {
        Some(match word {
            "all" => Faces::All,
            "round" => Faces::Round,
            "square" => Faces::Square,
            c => Faces::Color(parse_color(c)?),
        })
    }

    pub fn text(self) -> String {
        match self {
            Faces::All => "all".into(),
            Faces::Color(c) => fmt_color(c),
            Faces::Round => "round".into(),
            Faces::Square => "square".into(),
        }
    }
}

/// A spot of a part that can light up: `lamp <part> = <this>` in a part-extras.txt, or
/// `0 !BC_LAMP <this>` in the part's file.
#[derive(Clone, Debug, PartialEq)]
pub struct Lamp {
    pub faces: Faces,
    /// Only the faces wholly inside this box, from its low corner to its high one.
    pub area: Option<(Vec3, Vec3)>,
    pub color: [u8; 3],
    /// As Emit Light's: 4 is normal.
    pub strength: f32,
    /// Lit when the part is placed.
    pub on: bool,
    pub name: String,
}

impl Lamp {
    /// `<faces> [x y z  x y z]  <r> <g> <b> <strength> [on] <Name>`
    pub fn read(text: &str) -> Option<Lamp> {
        let mut t = text.split_whitespace().peekable();
        let faces = Faces::read(t.next()?)?;
        // Numbers, up to the first word.
        let mut n: Vec<f32> = Vec::new();
        while let Some(v) = t.next_if(|w| !w.starts_with(char::is_alphabetic)) {
            n.push(v.parse().ok().filter(|v: &f32| v.is_finite())?);
        }
        let on = t.next_if_eq(&"on").is_some();
        let name = valid_name(&t.collect::<Vec<_>>().join(" "))?;
        let (at, light) = n.split_at_checked(n.len().checked_sub(4)?)?;
        let area = match *at {
            [] => None,
            [a, b, c, d, e, f] => {
                let (p, q) = (Vec3::new(a, b, c), Vec3::new(d, e, f));
                Some((p.min(q), p.max(q)))
            }
            _ => return None,
        };
        // A patch needs a box that isn't just a line.
        if matches!(faces, Faces::Round | Faces::Square) && area.is_none_or(|(a, b)| (b - a).cmpgt(Vec3::ZERO).bitmask().count_ones() < 2) {
            return None;
        }
        let strength = Some(light[3]).filter(|s| (0.1..=100.0).contains(s))?;
        Some(Lamp { faces, area, color: rgb(&light[..3])?, strength, on, name })
    }

    pub fn text(&self) -> String {
        let area = self.area.map(|(a, b)| [a.x, a.y, a.z, b.x, b.y, b.z].map(|v| format!(" {}", v + 0.0)).concat()).unwrap_or_default();
        let [r, g, b] = self.color;
        format!("{}{area} {r} {g} {b} {}{} {}", self.faces.text(), self.strength, if self.on { " on" } else { "" }, self.name)
    }

    /// The patch of a `round` or `square` light, as triangles.
    pub fn patch(&self) -> Vec<[Vec3; 3]> {
        let Some((a, b)) = self.area else { return Vec::new() };
        let (mid, half) = ((a + b) * 0.5, (b - a) * 0.5);
        let thin = (0..3).min_by(|i, j| half[*i].total_cmp(&half[*j])).unwrap();
        let side = |k: usize| Vec3::AXES[(thin + k) % 3] * half[(thin + k) % 3];
        let corners: Vec<Vec3> = match self.faces {
            Faces::Round => (0..16).map(|k| k as f32 * std::f32::consts::TAU / 16.0).map(|t| mid + side(1) * t.cos() + side(2) * t.sin()).collect(),
            Faces::Square => [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(u, v)| mid + side(1) * u + side(2) * v).to_vec(),
            _ => return Vec::new(),
        };
        corners[1..].windows(2).map(|w| [corners[0], w[0], w[1]]).collect()
    }
}

/// A light's name with single spaces, when it is one: it starts with a letter, and not with the word
/// "on", which has a meaning of its own in a line.
pub fn valid_name(name: &str) -> Option<String> {
    let n = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let ok = n.starts_with(char::is_alphabetic) && n.split(' ').next() != Some("on") && n.chars().count() <= 60 && !n.contains(char::is_control);
    ok.then_some(n)
}

pub const BAD_NAME: &str = "A light's name starts with a letter, and its first word is not \"on\".";

fn rgb(v: &[f32]) -> Option<[u8; 3]> {
    let c: Vec<u8> = v.iter().filter(|v| v.fract() == 0.0 && (0.0..=255.0).contains(*v)).map(|v| *v as u8).collect();
    c.try_into().ok()
}

/// A light that is on: `0 !BRICKCRAFT LAMP <r> <g> <b> <percent> <Name>`.
#[derive(Clone, Debug, PartialEq)]
pub struct Lit {
    pub name: String,
    pub color: [u8; 3],
    /// Of the light's strength, 1 to 100.
    pub percent: u8,
    /// Its line as it was read, written back while nothing about it changes.
    pub orig: Option<String>,
}

impl Lit {
    pub fn parse(raw: &str) -> Option<Lit> {
        let rest = raw.trim().strip_prefix("0")?.trim_start().strip_prefix("!BRICKCRAFT")?.trim_start().strip_prefix("LAMP ")?;
        let t: Vec<&str> = rest.split_whitespace().collect();
        let n: Vec<f32> = t.get(..4)?.iter().map_while(|v| v.parse().ok()).collect();
        let percent = n.get(3).copied().filter(|p| p.fract() == 0.0 && (1.0..=100.0).contains(p))? as u8;
        Some(Lit { name: valid_name(&t[4..].join(" "))?, color: rgb(&n[..3])?, percent, orig: Some(raw.to_string()) })
    }

    pub fn text(&self) -> String {
        let [r, g, b] = self.color;
        self.orig.clone().unwrap_or_else(|| format!("0 !BRICKCRAFT LAMP {r} {g} {b} {} {}", self.percent, self.name))
    }
}

/// How to switch a light: off, or on with a colour and brightness; those not given stay as they
/// were, or are the light's usual ones.
pub type Switch = Option<(Option<[u8; 3]>, Option<u8>)>;

/// A light of a part, and where it is: some of the part's faces, or a patch in front of them.
#[derive(Clone, Debug)]
pub struct PartLamp {
    pub lamp: Lamp,
    /// Numbers in `PartGeom::tris`.
    pub tris: Vec<u32>,
    pub patch: Vec<[Vec3; 3]>,
}

/// The lights of a part that `pick` chooses, switched on.
pub fn lit(g: &PartGeom, pick: impl Fn(&Lamp) -> bool) -> Option<Arc<Lights>> {
    let mut l = Lights::default();
    g.lamps.iter().filter(|p| pick(&p.lamp)).for_each(|p| l.switch(&p.lamp, Some((None, None))));
    (!l.lamps.is_empty()).then(|| Arc::new(l))
}

/// The lights of one part file: its `own`, then the extras' for its description, then those for its
/// file name. A later one takes the place of an earlier one with the same name.
pub fn of_file(mut own: Vec<Lamp>, file: &str, desc: &str, extras: &Extras) -> Vec<Lamp> {
    for key in [desc.trim(), file.trim_end_matches(".dat")] {
        for l in extras.get(key).iter().flat_map(|x| &x.lamps) {
            put(&mut own, l.clone());
        }
    }
    own
}

/// Adds a light, in the place of one with the same name.
pub fn put(lamps: &mut Vec<Lamp>, l: Lamp) {
    match lamps.iter_mut().find(|o| o.name == l.name) {
        Some(o) => *o = l,
        None => lamps.push(l),
    }
}

/// Adds the `lamps` of a piece to the part's. The piece's faces are those from `first` on, `m` is its
/// place in the part, and `color` the colour it was given.
pub fn find(g: &mut PartGeom, first: usize, lamps: Vec<Lamp>, m: &Mat4, color: u32) {
    // Boxes are in the piece's own coordinates.
    let inv = m.inverse();
    for mut lamp in lamps {
        let inside = |v: &[Vec3; 3]| lamp.area.is_none_or(|(a, b)| v.iter().map(|p| inv.transform_point3(*p)).all(|p| p.cmpge(a - 0.01).all() && p.cmple(b + 0.01).all()));
        let on = |c: u32| match lamp.faces {
            Faces::All => true,
            Faces::Color(16) => c == color,
            Faces::Color(k) => c == k,
            Faces::Round | Faces::Square => false,
        };
        let tris: Vec<u32> = (first..g.tris.len()).filter(|k| on(g.tris[*k].1) && inside(&g.tris[*k].0)).map(|k| k as u32).collect();
        let patch: Vec<[Vec3; 3]> = lamp.patch().iter().map(|t| t.map(|p| m.transform_point3(p))).collect();
        if tris.is_empty() && patch.is_empty() {
            continue;
        }
        // A piece used twice has "LED" and "LED 2". The same light found again (a part inside another
        // of the same description) takes the place of the first.
        let near = |a: &[[Vec3; 3]], b: &[[Vec3; 3]]| a.len() == b.len() && a.iter().flatten().zip(b.iter().flatten()).all(|(p, q)| p.distance(*q) < 0.01);
        let (base, mut k) = (lamp.name.clone(), 1);
        while g.lamps.iter().any(|o| o.lamp.name == lamp.name && !(o.tris == tris && near(&o.patch, &patch))) {
            k += 1;
            lamp.name = format!("{base} {k}");
        }
        let new = PartLamp { lamp, tris, patch };
        match g.lamps.iter_mut().find(|o| o.lamp.name == new.lamp.name) {
            Some(o) => *o = new,
            None => g.lamps.push(new),
        }
    }
}

/// A part's shapes: the faces of one colour that hang together by their corners.
pub fn shapes(g: &PartGeom) -> Vec<Vec<u32>> {
    // Each face points at one with a lower number that it hangs together with, or at itself.
    let mut to: Vec<u32> = (0..g.tris.len() as u32).collect();
    fn first(to: &mut [u32], mut k: u32) -> u32 {
        while to[k as usize] != k {
            to[k as usize] = to[to[k as usize] as usize];
            k = to[k as usize];
        }
        k
    }
    let mut corners = HashMap::new();
    for (k, (t, c)) in g.tris.iter().enumerate() {
        for p in t {
            let other = *corners.entry(((*p * 50.0).round().as_ivec3(), *c)).or_insert(k as u32);
            let (a, b) = (first(&mut to, other), first(&mut to, k as u32));
            to[a.max(b) as usize] = a.min(b);
        }
    }
    let (mut out, mut at): (Vec<Vec<u32>>, HashMap<u32, usize>) = Default::default();
    for k in 0..to.len() as u32 {
        let n = *at.entry(first(&mut to, k)).or_insert(out.len());
        if n == out.len() {
            out.push(Vec::new());
        }
        out[n].push(k);
    }
    out
}

/// The box round some of a part's faces.
pub fn bounds(g: &PartGeom, tris: &[u32]) -> Aabb {
    let mut b = Aabb::empty();
    tris.iter().flat_map(|t| g.tris[*t as usize].0).for_each(|p| b.add(p));
    b
}

/// The light a thing of colour `c` gives.
pub fn light_of(colours: &ColourTable, c: u32) -> [u8; 3] {
    let [r, g, b, _] = colours.get(c).rgba;
    // Black gives none, and neither does the colour each copy of a part has another of.
    if c == 16 || c == 24 || r.max(g).max(b) < 64 { [255; 3] } else { [r, g, b] }
}

fn new_lamp(colours: &ColourTable, c: u32, faces: Faces, area: (Vec3, Vec3)) -> Lamp {
    let color = light_of(colours, c);
    // Something as small as an LED (up to 12 across, 16.4 when turned) has to be strong to be seen on
    // what is around it.
    let strength = if (area.1 - area.0).max_element() < 17.0 { 30.0 } else { 6.0 };
    Lamp { faces, area: Some(area), color, strength, on: false, name: "Light".into() }
}

/// The shape a face belongs to.
pub fn shape_at(g: &PartGeom, k: u32) -> Vec<u32> {
    shapes(g).into_iter().find(|s| s.binary_search(&k).is_ok()).unwrap_or_default()
}

/// A shape that is much of the part, such as its body.
pub fn is_big(g: &PartGeom, shape: &[u32]) -> bool {
    let size = |t: &[Vec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]).length();
    shape.iter().map(|k| size(&g.tris[*k as usize].0)).sum::<f32>() * 4.0 > g.tris.iter().map(|t| size(&t.0)).sum()
}

/// The light a shape of a part would be.
pub fn of_shape(g: &PartGeom, colours: &ColourTable, shape: &[u32]) -> Lamp {
    let (b, c) = (bounds(g, shape), g.tris[shape[0] as usize].1);
    let area = (((b.min - 0.1) * 100.0).floor() / 100.0, ((b.max + 0.1) * 100.0).ceil() / 100.0);
    new_lamp(colours, c, Faces::Color(c), area)
}

/// Where a round or square light goes that is put on the face `k` at the spot `at`, seen along `d`: just
/// in front of the face, as straight as the side of the part it is on.
pub fn spot(g: &PartGeom, k: u32, at: Vec3, d: Vec3, size: f32) -> (Vec3, Vec3) {
    let t = g.tris[k as usize].0;
    let thin = (t[1] - t[0]).cross(t[2] - t[0]).abs().max_position();
    let (mut mid, mut half) = ((at * 2.0).round() / 2.0, Vec3::splat(size * 0.5));
    (mid[thin], half[thin]) = (((at[thin] - 0.1 * d[thin].signum()) * 100.0).round() / 100.0, 0.0);
    (mid - half, mid + half)
}

/// The light meant by a click on the face `k` of a part at the spot `at`, seen along `d`: the little
/// shape there, or on a big one a round spot.
pub fn at_face(g: &PartGeom, colours: &ColourTable, k: u32, at: Vec3, d: Vec3) -> Lamp {
    let shape = shape_at(g, k);
    if is_big(g, &shape) {
        new_lamp(colours, g.tris[k as usize].1, Faces::Round, spot(g, k, at, d, 8.0))
    } else {
        of_shape(g, colours, &shape)
    }
}

/// The outline of each of a part's lights as the side panel draws them: seen from the side of the part
/// they are on, with the last one to the right of the first and below it. None when some would cover
/// others there, or be seen from their edge.
pub fn map(g: &PartGeom) -> Option<Vec<Vec<egui::Pos2>>> {
    let (mut all, mut points, mut middles) = (Aabb::empty(), Vec::new(), Vec::new());
    for l in &g.lamps {
        let p: Vec<Vec3> = l.tris.iter().flat_map(|t| g.tris[*t as usize].0).chain(l.patch.iter().flatten().copied()).collect();
        let mut b = Aabb::empty();
        p.iter().for_each(|p| [&mut b, &mut all].iter_mut().for_each(|b| b.add(*p)));
        middles.push(b.center());
        points.push(p);
    }
    let way = *middles.last()? - middles[0];
    // Across the side they are on, they are all at much the same height.
    let thin = (all.max - all.min).min_position();
    let inward = Vec3::AXES[thin] * (g.bbox().center() - all.center())[thin].signum();
    let (u, v) = (Vec3::AXES[(thin + 1) % 3], Vec3::AXES[(thin + 2) % 3]);
    let along = |right: &Vec3| way.dot(*right + inward.cross(*right));
    let right = [u, v, -u, -v].into_iter().max_by(|a, b| along(a).total_cmp(&along(b)))?;
    let down = inward.cross(right);
    let flat = |p: &Vec3| Vec3::new(p.dot(right), 0.0, p.dot(down));
    let out: Vec<Vec<egui::Pos2>> = points.iter().map(|p| hull_xz(&p.iter().map(flat).collect::<Vec<_>>()).iter().map(|p| egui::pos2(p.x, p.z)).collect()).collect();
    let covers = |a: &[egui::Pos2], k: usize| middles.iter().enumerate().any(|(n, m)| n != k && inside(a, egui::pos2(m.dot(right), m.dot(down))));
    out.iter().enumerate().all(|(k, a)| a.len() > 2 && !covers(a, k)).then_some(out)
}

/// Whether `p` is inside a convex outline from `hull_xz`.
fn inside(outline: &[egui::Pos2], p: egui::Pos2) -> bool {
    let n = outline.len();
    n >= 3 && (0..n).all(|k| {
        let (a, b) = (outline[k], outline[(k + 1) % n]);
        (b.x - a.x) * (p.y - a.y) >= (b.y - a.y) * (p.x - a.x)
    })
}

/// The lights that a stroke from `a` to `b` touches.
fn stroke(map: &[Vec<egui::Pos2>], a: egui::Pos2, b: egui::Pos2) -> Vec<usize> {
    let n = ((b - a).length() * 2.0).ceil().max(1.0) as usize;
    (0..map.len()).filter(|k| (0..=n).any(|i| inside(&map[*k], a.lerp(b, i as f32 / n as f32)))).collect()
}

/// The fields every light has, in a panel or a bar.
pub fn fields(ui: &mut egui::Ui, l: &mut Lamp, name_width: f32) {
    use crate::i18n::t;
    ui.horizontal(|ui| {
        ui.label(t("Name"));
        let bad = valid_name(&l.name).is_none();
        let r = ui.add(egui::TextEdit::singleline(&mut l.name).desired_width(name_width).text_color_opt(bad.then_some(egui::Color32::from_rgb(235, 90, 80))));
        if bad {
            r.on_hover_text(BAD_NAME);
        }
    });
    ui.horizontal(|ui| {
        ui.label(t("Usual colour"));
        ui.color_edit_button_srgb(&mut l.color);
        ui.label(t("Strength"));
        ui.add(egui::DragValue::new(&mut l.strength).speed(0.2).range(0.1..=100.0).max_decimals(1)).on_hover_text(t("4 is normal; something as small as an LED needs about 30"));
    });
    ui.checkbox(&mut l.on, t("On when the part is placed"));
}

/// What of a placed part is lit: faces by their number in `PartGeom::tris`, and patches in front of
/// them, each with its light and how strong that is at its brightest.
#[derive(Default)]
pub struct Shining<'a> {
    pub faces: HashMap<u32, (&'a Lit, f32)>,
    pub patches: Vec<([Vec3; 3], (&'a Lit, f32))>,
}

/// Lights the part doesn't have are left out: it may be another version of the part, or its bundle
/// isn't installed.
pub fn shining<'a>(g: &'a PartGeom, lights: Option<&'a Arc<Lights>>) -> Shining<'a> {
    let mut s = Shining::default();
    for l in lights.iter().flat_map(|l| &l.lamps) {
        if let Some(p) = g.lamps.iter().find(|p| p.lamp.name == l.name) {
            s.faces.extend(p.tris.iter().map(|t| (*t, (l, p.lamp.strength))));
            s.patches.extend(p.patch.iter().map(|t| (*t, (l, p.lamp.strength))));
        }
    }
    s
}

/// The light of a placed part, kept with its line. It goes along to every `Instance`, so a part inside
/// a submodel has it too.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lights {
    /// The whole part's: a `0 !BRICKCRAFT LIGHT` line.
    pub whole: Option<Glow>,
    /// Those of its lights that are on.
    pub lamps: Vec<Lit>,
}

impl Lights {
    /// Of the light lines right before a part.
    pub fn read(lines: &[&str]) -> Option<Arc<Lights>> {
        let l = Lights { whole: lines.last().and_then(|l| Glow::parse(l)), lamps: lines.iter().filter_map(|l| Lit::parse(l)).collect() };
        (l != Lights::default()).then(|| Arc::new(l))
    }

    /// Those lines, as they are written.
    pub fn lines(&self) -> Vec<String> {
        self.lamps.iter().map(Lit::text).chain(self.whole.iter().map(Glow::meta)).collect()
    }

    fn switch(&mut self, lamp: &Lamp, to: Switch) {
        let at = self.lamps.iter().position(|l| l.name == lamp.name);
        let Some((color, percent)) = to else {
            self.lamps.retain(|l| l.name != lamp.name);
            return;
        };
        let was = at.map(|k| (self.lamps[k].color, self.lamps[k].percent));
        let (c, p) = was.unwrap_or((lamp.color, 100));
        let now = (color.unwrap_or(c), percent.unwrap_or(p));
        if was != Some(now) {
            let l = Lit { name: lamp.name.clone(), color: now.0, percent: now.1, orig: None };
            match at {
                Some(k) => self.lamps[k] = l,
                None => self.lamps.push(l),
            }
        }
    }

    /// A part's own lights with `whole`, which may come from the submodel it is in.
    pub fn inherit(own: Option<&Arc<Lights>>, whole: Option<Glow>) -> Option<Arc<Lights>> {
        if own.and_then(|o| o.whole) == whole {
            return own.cloned();
        }
        Some(Arc::new(Lights { whole, ..own.map(|o| (**o).clone()).unwrap_or_default() }))
    }
}

impl crate::editor::Editor {
    /// Changes the light of the parts at `lines`; `step`: as an undo step. Returns how many changed.
    pub fn edit_lights(&mut self, lines: &[usize], step: bool, change: impl Fn(usize, &mut Lights)) -> usize {
        let new: Vec<(usize, Lights)> = lines
            .iter()
            .filter_map(|l| {
                let old = self.doc.part(*l)?.glow.as_deref().cloned().unwrap_or_default();
                let mut new = old.clone();
                change(*l, &mut new);
                (new != old).then_some((*l, new))
            })
            .collect();
        if new.is_empty() {
            return 0;
        }
        if step {
            self.push_undo();
        }
        let n = new.len();
        for (l, g) in new {
            // Not `part_mut`: the part's own line stays as it was written.
            if let Some(Line::Part(p)) = self.doc.lines.get_mut(l) {
                p.glow = (g != Lights::default()).then(|| Arc::new(g));
            }
        }
        self.dirty = true;
        self.collect();
        n
    }

    /// The lights the parts at `lines` have, by name, with how the first part that has it is set.
    pub fn lights_of(&mut self, lines: &[usize]) -> Vec<(Lamp, Option<Lit>)> {
        let mut out: Vec<(Lamp, Option<Lit>)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for p in lines.iter().filter_map(|l| self.doc.part(*l)).filter(|p| seen.insert(p.name.as_str())) {
            for l in &self.lib.part(&p.name).lamps {
                if out.iter().all(|o| o.0.name != l.lamp.name) {
                    let now = p.glow.iter().flat_map(|g| &g.lamps).find(|x| x.name == l.lamp.name);
                    out.push((l.lamp.clone(), now.cloned()));
                }
            }
        }
        out
    }

    /// Switches the lights that `pick` names, on every part at `lines` that has them.
    pub fn set_lamps(&mut self, lines: &[usize], pick: impl Fn(&str) -> bool, to: Switch, step: bool) -> usize {
        let has: HashMap<usize, Arc<PartGeom>> = lines.iter().filter_map(|l| Some((*l, self.lib.part(&self.doc.part(*l)?.name)))).collect();
        self.edit_lights(lines, step, |line, lights| {
            for l in has[&line].lamps.iter().map(|l| &l.lamp).filter(|l| pick(&l.name)) {
                lights.switch(l, to);
            }
        })
    }

    /// A light has a new name: the parts of the model on which it is lit follow.
    pub fn rename_lamp(&mut self, part: &str, from: &str, to: &str) {
        let part = norm_name(part);
        let at: Vec<usize> = (0..self.doc.lines.len()).filter(|l| self.doc.part(*l).is_some_and(|p| norm_name(&p.name) == part)).collect();
        self.edit_lights(&at, false, |_, g| {
            for l in g.lamps.iter_mut().filter(|l| l.name == from) {
                (l.name, l.orig) = (to.into(), None);
            }
        });
    }

    /// The person's own lights on a part.
    pub fn own_lamps(&self, part: &str) -> Vec<Lamp> {
        bundle::mine().map(|d| ownflex::lamps_in(&d, part)).unwrap_or_default()
    }

    /// Saves a light of the person's own on a part; `was`: the name it had, when it is there already.
    pub fn save_own_lamp(&mut self, part: &str, was: Option<&str>, l: Lamp) -> Result<(), String> {
        if valid_name(&l.name).as_ref() != Some(&l.name) {
            return Err(BAD_NAME.into());
        }
        if Lamp::read(&l.text()).is_none() {
            return Err("A round or square light needs a box with a width and a height.".into());
        }
        if self.lib.read_file(&norm_name(part)).is_none() {
            return Err(format!("There is no part called {part:?}."));
        }
        let g = self.lib.part(part);
        let mut only = PartGeom { tris: g.tris.clone(), ..Default::default() };
        find(&mut only, 0, vec![l.clone()], &Mat4::IDENTITY, 16);
        if only.lamps.is_empty() {
            return Err(format!("{part} has no such faces there."));
        }
        let (mut list, name) = (self.own_lamps(part), l.name.clone());
        let new = was.filter(|w| *w != name);
        if new.is_some() && g.lamps.iter().any(|o| o.lamp.name == name) {
            return Err(format!("{part} has a light called {name} already."));
        }
        // It keeps its place among them.
        if let Some(o) = list.iter_mut().find(|o| Some(o.name.as_str()) == new) {
            o.name = name.clone();
        }
        put(&mut list, l);
        ownflex::set_lamps_in(&bundle::mine()?, part, &list)?;
        self.own_changed();
        if let Some(was) = new {
            self.rename_lamp(part, was, &name);
        }
        Ok(())
    }

    pub fn remove_own_lamp(&mut self, part: &str, name: &str) -> Result<(), String> {
        let (mut list, n) = (self.own_lamps(part), self.own_lamps(part).len());
        list.retain(|l| l.name != name);
        if list.len() == n {
            return Err(format!("{part} has no light of your own called {name}"));
        }
        ownflex::set_lamps_in(&bundle::mine()?, part, &list)?;
        self.own_changed();
        Ok(())
    }

    /// The light the whole part at `line` gives off.
    pub fn whole_light(&self, line: usize) -> Option<Glow> {
        self.doc.part(line)?.glow.as_ref()?.whole
    }

    /// Emit Light: sets or clears the light of whole parts (one undo step).
    pub fn set_glow(&mut self, lines: &[(usize, Option<Glow>)]) -> usize {
        let at: Vec<usize> = lines.iter().map(|x| x.0).collect();
        let n = self.edit_lights(&at, true, |l, g| g.whole = lines.iter().find(|x| x.0 == l).and_then(|x| x.1));
        if n > 0 {
            self.status = format!("{n} part(s) {}", if lines.first().is_some_and(|x| x.1.is_some()) { "give off light" } else { "no longer give off light" });
        }
        n
    }
}

/// The side panel's lights.
#[derive(Default)]
pub struct LampUi {
    /// What a display's lights are drawn with: a colour and a brightness (none yet: their usual ones).
    pen: Option<([u8; 3], u8)>,
    /// The stroke being drawn switches lights on, or off.
    drawing: Option<bool>,
    /// The light it began on.
    last: String,
    /// A number is being dragged, or the colour picker is in use: all it changes is one undo step.
    pub drag: bool,
    /// The next click on a part makes a light there.
    pub picking: bool,
    /// The light of the person's own that is being changed: its part, the name it is saved with, and
    /// it as it will be.
    pub open: Option<(String, String, Lamp)>,
    unsaved: bool,
    msg: String,
    /// The names of the person's own lights on the part, and which part and state of the bundles that is.
    own: Option<((String, u64), Vec<String>)>,
    /// The display last selected, and its map.
    map: Option<(std::sync::Arc<PartGeom>, Option<Vec<Vec<egui::Pos2>>>)>,
}

impl LampUi {
    /// A display: its lights at their places. A click, or a stroke over several, lights them in the
    /// colour and brightness chosen above; starting on one that has those already switches them off.
    fn draw_on(&mut self, ui: &mut egui::Ui, lights: &[(Lamp, Option<Lit>)], map: &[Vec<egui::Pos2>]) -> Option<(Vec<usize>, Switch)> {
        use crate::i18n::t;
        let (mut c, mut p) = self.pen.unwrap_or((lights[0].0.color, 100));
        ui.horizontal(|ui| {
            ui.label(t("Draw with"));
            let color = ui.color_edit_button_srgb(&mut c).changed();
            if color | ui.add(egui::DragValue::new(&mut p).range(1..=100).suffix(" %")).on_hover_text(t("Brightness")).changed() {
                self.pen = Some((c, p));
            }
        });
        let all = egui::Rect::from_points(&map.concat());
        let frame = egui::Frame::new().fill(egui::Color32::from_gray(18)).corner_radius(4.0).inner_margin(6.0);
        let (area, r, k) = frame.show(ui, |ui| {
            let k = (ui.available_width() / all.width()).min(170.0 / all.height());
            let (area, r) = ui.allocate_exact_size(all.size() * k, egui::Sense::click_and_drag());
            for (dot, (_, now)) in map.iter().zip(lights) {
                let at = dot.iter().map(|p| area.min + (*p - all.min) * k).collect();
                // One that is off is grey, a dim one is on the way there.
                let grey = egui::Color32::from_gray(62);
                let col = now.as_ref().map_or(grey, |l| grey.lerp_to_gamma(egui::Color32::from_rgb(l.color[0], l.color[1], l.color[2]), 0.3 + 0.7 * l.percent as f32 / 100.0));
                ui.painter().add(egui::Shape::convex_polygon(at, col, egui::Stroke::NONE));
            }
            (area, r, k)
        }).inner;
        let at = |p: egui::Pos2| all.min + (p - area.min) / k;
        if let Some(n) = r.hover_pos().and_then(|p| stroke(map, at(p), at(p)).first().copied()) {
            r.clone().on_hover_text_at_pointer(&lights[n].0.name);
        }
        if !r.is_pointer_button_down_on() {
            self.drawing = None;
            return None;
        }
        let to = r.interact_pointer_pos()?;
        // From where the mouse was, so that a quick stroke jumps over none.
        let (moved, pressed) = ui.input(|i| (i.pointer.delta(), i.pointer.any_pressed()));
        let hit = stroke(map, at(if pressed { to } else { to - moved }), at(to));
        let (lamp, now) = &lights[*hit.first()?];
        let on = *self.drawing.get_or_insert_with(|| {
            self.last = lamp.name.clone();
            now.as_ref().is_none_or(|l| (l.color, l.percent) != (c, p))
        });
        Some((hit, on.then_some((Some(c), Some(p)))))
    }
}

impl crate::App {
    /// The next click makes a light on a part.
    pub fn pick_lamp(&mut self) {
        (self.placing, self.ghost, self.lamp_ui.picking, self.mesh_dirty) = (None, None, true, true);
    }

    pub fn own_lamp_click(&mut self, at: egui::Pos2) {
        let (o, d) = self.ray_at(at);
        let Some((i, k, at, d)) = self.face_at(o, d) else {
            self.status = "There is no part there.".into();
            return;
        };
        let g = self.lib.part(&i.name);
        let mut lamp = at_face(&g, &self.lib.colours, k, at, d);
        let mut n = 1;
        while g.lamps.iter().any(|l| l.lamp.name == lamp.name) {
            n += 1;
            lamp.name = format!("Light {n}");
        }
        match self.save_own_lamp(&i.name, None, lamp.clone()) {
            Ok(()) => {
                self.ed.set_lamps(&[i.line], |n| n == lamp.name, Some((None, None)), true);
                self.status = format!("Every {} can shine there now.", self.lib.description(&i.name));
                (self.selection, self.mesh_dirty) = (vec![i.line], true);
                let name = lamp.name.clone();
                self.lamp_ui = LampUi { open: Some((i.name, name, lamp)), ..Default::default() };
            }
            Err(e) => self.status = e,
        }
    }

    /// The fields of the light that is being changed.
    fn own_lamp_form(&mut self, ui: &mut egui::Ui) {
        use crate::i18n::t;
        let Some((part, mut was, mut l)) = self.lamp_ui.open.take() else { return };
        let (old, g) = (l.clone(), self.lib.part(&part));
        let (mut gone, mut close) = (false, false);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            fields(ui, &mut l, 190.0);
            let says = |f: Faces| match f {
                Faces::All => t("All faces there").to_string(),
                Faces::Color(c) => format!("{} {}", t("Faces in"), self.lib.colours.name(c)),
                Faces::Round => t("A round spot").into(),
                Faces::Square => t("A square spot").into(),
            };
            egui::ComboBox::from_id_salt("lamp-faces").width(ui.available_width() - 8.0).selected_text(says(l.faces)).show_ui(ui, |ui| {
                let there = |t: &[Vec3; 3]| l.area.is_none_or(|(a, b)| t.iter().all(|p| p.cmpge(a - 0.01).all() && p.cmple(b + 0.01).all()));
                let colours: std::collections::BTreeSet<u32> = g.tris.iter().filter(|t| there(&t.0)).map(|t| t.1).collect();
                for f in [Faces::All, Faces::Round, Faces::Square].into_iter().chain(colours.into_iter().map(Faces::Color)) {
                    ui.selectable_value(&mut l.faces, f, says(f));
                }
            });
            if let Some((a, b)) = l.area {
                let (mut mid, mut size, mut moved) = ((a + b) * 0.5, b - a, false);
                for (what, v, low) in [("Middle", &mut mid, -1e4), ("Size", &mut size, 0.0)] {
                    ui.horizontal(|ui| {
                        ui.label(t(what));
                        for (n, v) in ["x", "y", "z"].iter().zip(v.as_mut() as &mut [f32; 3]) {
                            moved |= ui.add(egui::DragValue::new(v).speed(0.1).range(low..=1e4).max_decimals(2).prefix(format!("{n} "))).changed();
                        }
                    });
                }
                if moved {
                    l.area = Some((mid - size * 0.5, mid + size * 0.5));
                }
            }
            ui.horizontal(|ui| {
                close = ui.button(t("Close")).clicked();
                gone = ui.button(t("Remove")).clicked();
            });
            if !self.lamp_ui.msg.is_empty() {
                ui.label(&self.lamp_ui.msg);
            }
        });
        if gone {
            self.status = self.remove_own_lamp(&part, &was).err().unwrap_or_default();
            self.lamp_ui.unsaved = false;
            return;
        }
        if l != old {
            self.lamp_ui.unsaved = true;
            self.lamp_ui.msg.clear();
        }
        // Numbers being dragged and names being typed are saved when that is done.
        if self.lamp_ui.unsaved && (close || !ui.input(|i| i.pointer.any_down()) && !ui.ctx().egui_wants_keyboard_input()) {
            self.lamp_ui.unsaved = false;
            match self.save_own_lamp(&part, Some(&was), l.clone()) {
                Ok(()) => was = l.name.clone(),
                Err(e) => (self.lamp_ui.msg, close) = (e, false),
            }
        }
        if !close {
            self.lamp_ui.open = Some((part, was, l));
        }
    }

    /// Closes the fields of a light on another part than `part`; what was typed there is saved.
    pub fn leave_lamp(&mut self, part: &str) {
        if let Some((of, was, l)) = self.lamp_ui.open.take_if(|o| o.0 != part).filter(|_| std::mem::take(&mut self.lamp_ui.unsaved)) {
            self.status = self.save_own_lamp(&of, Some(&was), l).err().unwrap_or_default();
        }
    }

    /// The lights of the selected parts, in the side panel: a switch, colour and brightness for each,
    /// and the person's own to change.
    pub fn light_list(&mut self, ui: &mut egui::Ui, sel: &[usize]) {
        let mut parts: Vec<String> = sel.iter().filter_map(|l| self.doc.part(*l)).map(|p| p.name.clone()).collect();
        parts.dedup();
        // Their own are changed on one kind of part at a time.
        let part = if parts.len() == 1 { parts.remove(0) } else { String::new() };
        self.leave_lamp(&part);
        let state = (part, self.bundles_seen);
        if self.lamp_ui.own.as_ref().is_none_or(|o| o.0 != state) {
            let names = self.own_lamps(&state.0).into_iter().map(|l| l.name).collect();
            self.lamp_ui.own = Some((state.clone(), names));
        }
        let own = self.lamp_ui.own.as_ref().map(|o| o.1.clone()).unwrap_or_default();
        let lights = self.ed.lights_of(sel);
        if ui.add(egui::Button::new(crate::i18n::t("Add a light to a part…")).selected(self.lamp_ui.picking)).on_hover_text(crate::i18n::t("Then click the spot that should light up. Every copy of the part has it.")).clicked() {
            if self.lamp_ui.picking {
                self.lamp_ui.picking = false;
            } else {
                self.pick_lamp();
            }
        }
        if lights.is_empty() {
            return self.own_lamp_form(ui);
        }
        ui.strong(crate::i18n::t("Lights"));
        // Many are drawn on; the one last clicked has its row too.
        let map = if lights.len() > 8 && !state.0.is_empty() {
            let g = self.lib.part(&state.0);
            if self.lamp_ui.map.as_ref().is_none_or(|m| !std::sync::Arc::ptr_eq(&m.0, &g)) {
                self.lamp_ui.map = Some((g.clone(), map(&g)));
            }
            self.lamp_ui.map.as_ref().and_then(|m| m.1.clone())
        } else {
            None
        };
        // Which lights to switch, and how.
        let mut change: Option<(Vec<usize>, Switch)> = map.as_ref().and_then(|m| self.lamp_ui.draw_on(ui, &lights, m));
        for (k, (lamp, now)) in lights.iter().enumerate().filter(|l| map.is_none() || l.1.0.name == self.lamp_ui.last) {
            ui.horizontal(|ui| {
                let mut on = now.is_some();
                let mine = own.contains(&lamp.name);
                // The name gets the room that the colour and brightness leave.
                let room = egui::vec2(ui.available_width() - if on { 106.0 } else { 0.0 } - if mine { 42.0 } else { 0.0 }, ui.spacing().interact_size.y);
                let name = ui.allocate_ui_with_layout(room, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.set_min_width(room.x);
                    ui.checkbox(&mut on, &lamp.name)
                });
                if name.inner.changed() {
                    change = Some((vec![k], on.then_some((None, None))));
                }
                if let Some(l) = now {
                    let (mut c, mut p) = (l.color, l.percent);
                    if ui.color_edit_button_srgb(&mut c).changed() {
                        change = Some((vec![k], Some((Some(c), None))));
                    }
                    if ui.add(egui::DragValue::new(&mut p).range(1..=100).suffix(" %")).on_hover_text(crate::i18n::t("Brightness")).changed() {
                        change = Some((vec![k], Some((None, Some(p)))));
                    }
                }
                let open = self.lamp_ui.open.as_ref().is_some_and(|o| o.1 == lamp.name);
                if mine && ui.add(egui::Button::new("…").small().selected(open)).on_hover_text(crate::i18n::t("Change this light")).clicked() {
                    self.lamp_ui.msg.clear();
                    self.lamp_ui.open = (!open).then(|| (state.0.clone(), lamp.name.clone(), lamp.clone()));
                }
            });
        }
        if lights.len() > 1 {
            ui.horizontal(|ui| {
                for (what, to) in [("All on", Some((None, None))), ("All off", None)] {
                    if ui.button(crate::i18n::t(what)).clicked() {
                        change = Some(((0..lights.len()).collect(), to));
                    }
                }
            });
        }
        // Dragging a number, in the colour picker or over a display is one undo step.
        let held = ui.input(|i| i.pointer.any_down());
        let step = !self.lamp_ui.drag;
        self.lamp_ui.drag = held && (self.lamp_ui.drag || change.is_some());
        if let Some((k, to)) = change {
            self.ed.set_lamps(sel, |n| k.iter().any(|k| lights[*k].0.name == n), to, step);
        }
        self.own_lamp_form(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ldraw::{collect_instances, Document, Library};

    const PLACE: &str = "0 0 0 1 0 0 0 1 0 0 0 1";

    fn editor(model: &str) -> crate::editor::Editor {
        let mut ed = crate::editor::Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.set_doc(Document::parse(model.as_bytes()), None, None, "t".into());
        ed
    }

    #[test]
    fn a_lamp_line_says_where_a_light_is() {
        for l in [
            "all 0 110 255 6 Light",
            "16 255 244 224 20 LED",
            "4 -15.1 -41.48 -11.35 7.6 -12.53 10.17 255 40 30 6 on LED 1",
            "round 44.48 -28.83 -52.9 49.27 -28.81 -48.1 255 50 40 30 x0 y0",
            "0x2FF8000 1 2 3 0.5 Κόκκινο φως",
        ] {
            assert_eq!(Lamp::read(l).map(|x| x.text()).as_deref(), Some(l));
        }
        let l = Lamp::read("all  4 -3 2  -4 3 -2   1 2 3 4  LED   1").unwrap();
        assert_eq!((l.area, l.name.as_str(), l.on), (Some((Vec3::new(-4.0, -3.0, -2.0), Vec3::new(4.0, 3.0, 2.0))), "LED 1", false));
        for bad in [
            "", "all", "all LED", "all 1 2 3 LED", "all 1 2 3 4", "all 1 2 3 4 5 LED", "all 1 2 3 4 on", "all 1 2 3 4 on on", "all 1 2 3 4 7 LED",
            "all 256 2 3 4 LED", "all 1.5 2 3 4 LED", "all -1 2 3 4 LED", "all 1 2 3 0 LED", "all 1 2 3 101 LED", "red 1 2 3 4 LED",
            "round 1 2 3 4 LED", "square 0 0 0 5 0 0 1 2 3 4 LED", "all 0 0 0 1e39 1 1 1 2 3 4 LED", "all 1 2 3 4 LED\u{7}",
        ] {
            assert_eq!(Lamp::read(bad), None, "{bad}");
        }
        assert!(Lamp::read(&format!("all 1 2 3 4 {}", "x".repeat(61))).is_none());
    }

    #[test]
    fn a_models_light_lines_come_back_as_they_were() {
        let part = format!("1 4 {PLACE} 3001.dat");
        let model = [
            "0 !BRICKCRAFT LAMP 255 40 30 60 LED0", "0 !BRICKCRAFT LAMP  40 255 60 100  LED  1 ", "0 !BRICKCRAFT LIGHT 1 2 3 4", &part,
            // Another line in between: they are nobody's.
            "0 !BRICKCRAFT LAMP 1 2 3 50 A", "0 a comment", &part,
            // The whole part's light is the last before the part.
            "0 !BRICKCRAFT LIGHT 1 2 3 4", "0 !BRICKCRAFT LAMP 1 2 3 50 B", &part,
            // No such lines.
            "0 !BRICKCRAFT LAMP 1 2 3 0 C", "0 !BRICKCRAFT LAMP 1 2 3 101 C", "0 !BRICKCRAFT LAMP 1 2 300 50 C", "0 !BRICKCRAFT LAMP 1 2 3 50", &part,
            "0 !BRICKCRAFT LAMP 1 2 3 50 D",
        ].join("\r\n");
        let doc = Document::parse(model.as_bytes());
        assert_eq!(String::from_utf8(doc.serialize()).unwrap(), model);
        let lights: Vec<(Vec<(&str, u8)>, bool)> = doc.lines.iter().filter_map(|l| match l {
            Line::Part(p) => Some(p.glow.as_ref().map_or((vec![], false), |g| (g.lamps.iter().map(|l| (l.name.as_str(), l.percent)).collect(), g.whole.is_some()))),
            _ => None,
        }).collect();
        assert_eq!(lights, [(vec![("LED0", 60), ("LED 1", 100)], true), (vec![], false), (vec![("B", 50)], false), (vec![], false)]);
    }

    /// A 8 x 8 square of colour `c`, facing up at height `y`.
    fn square(c: u32, y: f32) -> String {
        format!("4 {c} -4 {y} -4 4 {y} -4 4 {y} 4 -4 {y} 4\n")
    }

    #[test]
    fn a_light_is_on_the_faces_its_line_says() {
        // Two faces of the given colour (triangles 0 to 3), one above the other, and a red one.
        let lens = |lamp: &str| format!("0 Lens\n0 !BC_LAMP {lamp} 1 2 3 4 LED\n{}{}{}", square(16, 0.0), square(16, -8.0), square(4, -8.0));
        let mut lib = Library::new(None);
        let mut lamps = |name: &str, text: String| {
            lib.put_virtual(name, text.into_bytes());
            lib.part(name).lamps.clone()
        };
        for (line, want) in [
            ("all", vec![0, 1, 2, 3, 4, 5]),
            ("16", vec![0, 1, 2, 3]),
            ("4", vec![4, 5]),
            ("all -4 -8.1 -4 4 -7.9 4", vec![2, 3, 4, 5]),
            ("16 -4 -8 -4 4 -8 4", vec![2, 3]),
            // A box that cuts through the faces has none of them wholly inside.
            ("all -4 -8.1 -4 3 -7.9 4", vec![]),
        ] {
            let l = lamps("lens.dat", lens(line));
            assert_eq!(l.iter().flat_map(|l| l.tris.clone()).collect::<Vec<_>>(), want, "{line}");
            assert_eq!(l.len(), !want.is_empty() as usize);
        }
        // The piece twice in a part, blue, turned on its side and moved, after a face of the part's own.
        lamps("lens.dat", lens("16 -4 -8.1 -4 4 -7.9 4"));
        let twice = format!("0 Twice\n{}1 1 50 0 0 0 1 0 1 0 0 0 0 1 lens.dat\n1 1 90 5 0 0 1 0 1 0 0 0 0 1 lens.dat\n", square(16, 0.0));
        let l = lamps("twice.dat", twice);
        assert_eq!(l.iter().map(|l| (l.lamp.name.as_str(), l.tris.clone())).collect::<Vec<_>>(), [("LED", vec![4, 5]), ("LED 2", vec![10, 11])]);
        // A patch of its own lies across the box's thinnest side, and goes along with the piece.
        lamps("lens.dat", lens("round -4 -8.07 -4 4 -8.03 4"));
        let l = lamps("once.dat", "0 Once\n1 1 50 0 0 0 1 0 1 0 0 0 0 1 lens.dat\n".into());
        let points: Vec<Vec3> = l[0].patch.iter().flatten().copied().collect();
        assert!(l[0].tris.is_empty() && points.len() > 20);
        assert!(points.iter().all(|p| (p.x - 41.95).abs() < 0.001 && (Vec3::new(0.0, p.y, p.z).length() - 4.0).abs() < 0.001), "{points:?}");
        let l = lamps("lens.dat", lens("square -4 -8.07 -4 4 -8.03 2"));
        let area: f32 = l[0].patch.iter().map(|t| (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0).sum();
        assert!((area - 48.0).abs() < 0.01, "{area}");
    }

    #[test]
    fn a_later_line_takes_the_place_of_an_earlier_one() {
        let mut x = Extras::new();
        let odd = crate::ldraw::read_extras("lamp Lens = 4  1 0 0 4 A\nlamp lens = 16  2 0 0 4 A\nlamp Lens = all  3 0 0 4 B\nlamp lens = 16  4 0 0 4 on A\nlamp lens = all 1 2 3 LED", Some(&mut x));
        assert_eq!(odd, ["lamp lens = all 1 2 3 LED"]);
        let own = |t: &str| Lamp::read(t).unwrap();
        let l = of_file(vec![own("all 9 0 0 4 B"), own("all 9 0 0 4 C")], "lens.dat", " Lens ", &x);
        let names: Vec<_> = l.iter().map(|l| (l.name.as_str(), l.color[0])).collect();
        assert_eq!(names, [("B", 3), ("C", 9), ("A", 4)]);
        assert!(l[2].on && l[2].faces == Faces::Color(16));
    }

    #[test]
    fn a_picture_painted_over_a_light_belongs_to_it() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 90, 20, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        // The light's face, one beside it at the same height, and a picture over both.
        let part = format!(
            "0 Printed\n0 !BC_LAMP all -4 -1 -4 4 1 4 1 2 3 4 LED\n0 PE_TEX_INFO 4 0 0 16 0 0 0 2 0 0 0 8 -8 4 8 -4 {}\n{}4 16 4 0 -4 12 0 -4 12 0 4 4 0 4\n",
            crate::b64::encode(&png), square(16, 0.0),
        );
        let mut lib = Library::new(None);
        lib.put_virtual("printed.dat", part.into_bytes());
        let g = lib.part("printed.dat");
        let on_light = |k: &u32| g.tris[*k as usize].0.iter().all(|p| p.x < 4.3);
        let painted: Vec<u32> = (4..g.tris.len() as u32).collect();
        assert!(painted.iter().any(on_light) && !painted.iter().all(on_light), "painted on both faces");
        let want: Vec<u32> = [0, 1].into_iter().chain(painted.into_iter().filter(on_light)).collect();
        assert_eq!(g.lamps[0].tris, want);
    }

    /// A grey base with a clear lens above it: the lens is one light, a patch on it the other.
    fn lantern() -> Library {
        let mut lib = Library::new(None);
        let lamps = "0 !BC_LAMP 47 255 0 0 40 Lens\n0 !BC_LAMP round -2 -8.07 -2 2 -8.03 2 0 0 255 4 Dot\n";
        lib.put_virtual("lantern.dat", format!("0 Lantern\n{lamps}{}{}", square(16, 0.0), square(47, -8.0)).into_bytes());
        lib
    }

    fn lit(name: &str, color: [u8; 3], percent: u8) -> Lit {
        Lit { name: name.into(), color, percent, orig: None }
    }

    fn placed(name: &str, glow: Lights) -> crate::ldraw::Instance {
        crate::ldraw::Instance { line: 3, step: 0, m: Mat4::IDENTITY, color: 71, name: name.into(), glow: Some(Arc::new(glow)), glue: None }
    }

    #[test]
    fn only_the_lit_spot_of_a_part_looks_lit() {
        use crate::render::{build_mesh, Look, Mesh, Vertex, HIGHLIGHT};
        let mut lib = lantern();
        let mut mesh = |look: Look, whole: Option<Glow>, lamps: Vec<Lit>| -> Mesh { build_mesh(&mut lib, &[(placed("lantern.dat", Lights { whole, lamps }), look)], false) };
        let bright = |v: &[Vertex]| v.iter().filter(|v| Vec3::from(v.nrm).length() > 1.5).count();
        let bytes = |v: &[Vertex]| bytemuck::cast_slice::<Vertex, u8>(v).to_vec();
        let whole = Some(Glow { color: [0, 255, 0], strength: 4.0 });
        // As on an instruction page: no light, whatever is switched on. A light the part doesn't have is no matter.
        let dark = mesh(Look::Normal, whole, vec![lit("Lens", [255, 0, 0], 100), lit("Dot", [0, 0, 255], 100)]);
        assert_eq!((dark.opaque.len(), dark.trans.len(), bright(&dark.opaque) + bright(&dark.trans)), (6, 6, 0));
        let off = mesh(Look::Lit, None, vec![lit("Lamp", [255, 0, 0], 100)]);
        assert_eq!((bytes(&off.opaque), bytes(&off.trans)), (bytes(&dark.opaque), bytes(&dark.trans)));
        // The lens is on: solid and red. The base is as it was.
        let on = mesh(Look::Lit, None, vec![lit("Lens", [255, 0, 0], 100)]);
        assert_eq!((on.opaque.len(), bright(&on.opaque)), (12, 6));
        // Once more after everything clear, to shine through that.
        assert_eq!((on.trans.len(), bright(&on.trans), on.trans[0].pos, on.trans[0].col[3] < 1.0), (6, 6, on.opaque[6].pos, true));
        assert_eq!((bytes(&on.opaque[..6]), on.opaque[6].col), (bytes(&dark.opaque), [1.0, 0.0, 0.0, 1.0]));
        // Paler when it is turned down.
        let dim = mesh(Look::Lit, None, vec![lit("Lens", [255, 0, 0], 10)]).opaque[6].col;
        assert!(dim[1] > 0.3 && dim[1] < dark.trans[0].col[1] - 0.2 && dim[3] == 1.0, "{dim:?}");
        // The patch is there only while it is lit.
        let dot = mesh(Look::Lit, None, vec![lit("Dot", [0, 0, 255], 100)]);
        assert_eq!((dot.opaque.len(), dot.trans.len(), bright(&dot.opaque)), (6 + 14 * 3, 6 + 14 * 3, 14 * 3));
        // A selected part keeps its lights on; the rest of it is highlighted.
        let sel = mesh(Look::Selected, None, vec![lit("Lens", [255, 0, 0], 100)]);
        assert!(bright(&sel.opaque) == 6 && sel.opaque[0].col[2] > dark.opaque[0].col[2] + HIGHLIGHT[2] * 0.1);
        // The whole part: every face is bright, and what is clear stays clear. A light of its own wins on its faces.
        let all = mesh(Look::Lit, whole, vec![]);
        assert_eq!((bright(&all.opaque), bright(&all.trans)), (6, 6));
        assert!(all.opaque[0].col[1] == 1.0 && all.opaque[0].col[0] < 0.2);
        let both = mesh(Look::Lit, whole, vec![lit("Lens", [255, 0, 0], 100)]);
        assert_eq!((both.opaque[0].col[1], both.opaque[6].col), (1.0, [1.0, 0.0, 0.0, 1.0]));
    }

    #[test]
    fn pictures_show_light_with_and_without_a_graphics_card() {
        let mut ed = editor(&format!("0 !BRICKCRAFT LAMP 255 0 0 100 Lens\n1 71 {PLACE} lantern.dat\n"));
        ed.lib = lantern();
        ed.cam = crate::render::Camera { target: Vec3::new(0.0, -8.0, 0.0), yaw: 0.0, pitch: 1.5, dist: 60.0, ..Default::default() };
        // The shader's rule for a face that gives off light: a little brighter than its colour.
        let red = |img: image::RgbaImage| {
            let p = img.get_pixel(32, 32).0;
            assert!(p[0] == 255 && p[1].abs_diff(20) < 3 && p[2].abs_diff(20) < 3, "{p:?}");
        };
        red(ed.picture(64, 64, [255; 4]).0);
        let mesh = crate::render::build_mesh(&mut ed.lib, &[(ed.instances[0].clone(), crate::render::Look::Lit)], false);
        red(crate::export::raster_view(&mesh, 64, 64, ed.cam.view_proj(1.0), ed.cam.view(), [255; 4]));
        // It shines through a clear cover (the WeDo hub's window has one), and not through a solid one.
        for (colour, shines) in [(47, true), (15, false)] {
            let mut ed = editor(&format!("0 !BRICKCRAFT LAMP 255 0 0 100 Lens\n1 71 {PLACE} lantern.dat\n1 {colour} {PLACE} cover.dat\n"));
            ed.lib = lantern();
            ed.lib.put_virtual("cover.dat", format!("0 Cover\n{}{}", square(16, -12.0), square(16, -11.0)).into_bytes());
            ed.cam = crate::render::Camera { target: Vec3::new(0.0, -8.0, 0.0), yaw: 0.0, pitch: 1.5, dist: 60.0, ..Default::default() };
            let items: Vec<_> = ed.instances.iter().map(|i| (i.clone(), crate::render::Look::Lit)).collect();
            let mesh = crate::render::build_mesh(&mut ed.lib, &items, false);
            for img in [ed.picture(64, 64, [255; 4]).0, crate::export::raster_view(&mesh, 64, 64, ed.cam.view_proj(1.0), ed.cam.view(), [255; 4])] {
                let p = img.get_pixel(32, 32).0;
                assert_eq!(p[0] > 200 && p[1] < 90, shines, "behind colour {colour}: {p:?}");
            }
        }
    }

    /// Two lanterns with a brick between them.
    fn lanterns() -> crate::editor::Editor {
        let mut ed = editor(&format!("1 71 {PLACE} lantern.dat\n1 4 {PLACE} 3001.dat\n1 71 {PLACE} lantern.dat\n"));
        ed.lib = lantern();
        ed
    }

    /// The light lines of the model's parts.
    fn lines(ed: &crate::editor::Editor) -> Vec<Vec<String>> {
        ed.doc.lines.iter().filter_map(|l| if let Line::Part(p) = l { Some(p.glow.as_ref().map(|g| g.lines()).unwrap_or_default()) } else { None }).collect()
    }

    #[test]
    fn a_light_is_switched_on_every_part_that_has_it() {
        let mut ed = lanterns();
        let (all, lens) = ([1, 0, 2], |n: &str| n == "Lens");
        let state = |ed: &mut crate::editor::Editor| ed.lights_of(&all).into_iter().map(|(l, now)| (l.name, now.map(|n| (n.color, n.percent)))).collect::<Vec<_>>();
        assert_eq!(state(&mut ed), [("Lens".into(), None), ("Dot".into(), None)]);
        // On: its usual colour, at its brightest.
        assert_eq!(ed.set_lamps(&all, lens, Some((None, None)), true), 2);
        assert_eq!(lines(&ed), [vec!["0 !BRICKCRAFT LAMP 255 0 0 100 Lens"], vec![], vec!["0 !BRICKCRAFT LAMP 255 0 0 100 Lens"]]);
        // One thing at a time: the rest stays.
        ed.set_lamps(&[0], lens, Some((Some([1, 2, 3]), None)), true);
        ed.set_lamps(&[0], |_| true, Some((None, Some(40))), true);
        assert_eq!(lines(&ed)[0], ["0 !BRICKCRAFT LAMP 1 2 3 40 Lens", "0 !BRICKCRAFT LAMP 0 0 255 40 Dot"]);
        assert_eq!(state(&mut ed), [("Lens".into(), Some(([1, 2, 3], 40))), ("Dot".into(), Some(([0, 0, 255], 40)))]);
        // Nothing to change is no undo step, and neither is the rest of a slider's drag.
        assert_eq!((ed.undo.len(), ed.set_lamps(&all, lens, Some((None, None)), true), ed.undo.len()), (3, 0, 3));
        assert_eq!((ed.set_lamps(&[0], lens, Some((None, Some(41))), false), ed.undo.len()), (1, 3));
        // Off. The whole part's light and one the part doesn't have stay.
        ed.edit_lights(&[0], true, |_, g| {
            g.whole = Some(Glow { color: [9, 9, 9], strength: 1.0 });
            g.lamps.push(lit("Gone", [5, 5, 5], 5));
        });
        ed.set_lamps(&all, |_| true, None, true);
        assert_eq!(lines(&ed), [vec!["0 !BRICKCRAFT LAMP 5 5 5 5 Gone", "0 !BRICKCRAFT LIGHT 9 9 9 1"], vec![], vec![]]);
        ed.undo();
        assert_eq!(lines(&ed)[2].len(), 1);
    }

    #[test]
    fn a_light_marked_on_is_lit_when_its_part_is_placed() {
        let mut ed = editor("");
        ed.lib.put_virtual("a.dat", format!("0 A\n0 !BC_LAMP all 1 2 3 4 on One\n0 !BC_LAMP all 1 2 3 4 Two\n{}", square(16, 0.0)).into_bytes());
        ed.add_part("a.dat", Mat4::IDENTITY, 4);
        assert_eq!(lines(&ed), [["0 !BRICKCRAFT LAMP 1 2 3 100 One"]]);
    }

    #[test]
    fn an_assistant_finds_and_switches_lights() {
        use serde_json::{json, Value};
        let mut ed = lanterns();
        let mut call = |tool: &str, args: Value| crate::mcp::call(&mut ed, tool, &args).map(|c| serde_json::from_str::<Value>(c[0]["text"].as_str().unwrap()).unwrap());
        let l = call("part_lamp", json!({ "action": "list", "part": "lantern" })).unwrap();
        assert_eq!(l["lights"][0], json!({ "name": "Lens", "faces": "47", "box": null, "color": [255, 0, 0], "strength": 40.0, "on": false, "center": [0.0, -8.0, 0.0], "triangles": 2 }));
        assert_eq!((&l["lights"][1]["faces"], &l["lights"][1]["center"][1], l["lights"].as_array().unwrap().len()), (&json!("round"), &json!(-8.05), 2));
        assert!(call("part_lamp", json!({ "action": "list", "part": "nothing" })).unwrap_err().contains("not in the parts library"));
        let r = call("set_light", json!({ "indices": [0, 1, 2], "lamps": ["Lens"], "brightness": 60 })).unwrap();
        assert_eq!(r["parts"], 2);
        call("set_light", json!({ "indices": [0], "lamps": "all", "color": [1, 2, 3] })).unwrap();
        let parts = call("list_parts", json!({})).unwrap()["parts"].clone();
        assert_eq!(parts[0]["lights"], json!([{ "name": "Lens", "color": [1, 2, 3], "brightness": 60 }, { "name": "Dot", "color": [1, 2, 3], "brightness": 100 }]));
        assert_eq!((parts[1].get("lights"), &parts[2]["lights"][0]["brightness"]), (None, &json!(60)));
        // What can't be done says why.
        let e = call("set_light", json!({ "indices": [0, 1], "lamps": ["Lens", "Lamp"] })).unwrap_err();
        assert!(e.contains("Lamp") && e.contains("Lens, Dot"), "{e}");
        assert!(call("set_light", json!({ "indices": [1], "lamps": "all" })).unwrap_err().contains("no lights of their own"));
        assert!(call("set_light", json!({ "indices": [0], "lamps": "all", "strength": 9 })).unwrap_err().contains("brightness"));
        call("set_light", json!({ "indices": [0], "lamps": ["Dot"], "off": true })).unwrap();
        // The whole part's light, as before.
        call("set_light", json!({ "indices": [0] })).unwrap();
        let p = call("list_parts", json!({})).unwrap()["parts"][0].clone();
        assert_eq!((p["lights"].as_array().unwrap().len(), &p["light"]), (1, &json!({ "color": [255, 214, 160], "strength": 4.0 })));
    }

    /// A closed box of colour `c` between two corners.
    fn block(c: u32, a: [f32; 3], b: [f32; 3]) -> String {
        let p = |k: usize| format!("{} {} {}", [a, b][k & 1][0], [a, b][k >> 1 & 1][1], [a, b][k >> 2][2]);
        [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]].map(|q| format!("4 {c} {} {} {} {}\n", p(q[0]), p(q[1]), p(q[2]), p(q[3]))).concat()
    }

    /// A click takes the little shape under it; on a big face it makes a round spot.
    #[test]
    fn a_click_makes_a_light_of_what_is_there() {
        let mut lib = Library::new(None);
        // A base with two small red blocks on it and one of its own colour; one of the red ones turned.
        lib.put_virtual("red.dat", format!("0 Red\n{}", block(4, [-5.0, -8.0, -5.0], [5.0, 0.0, 5.0])).into_bytes());
        let board = format!("0 Board\n{}1 16 30 0 0 1 0 0 0 1 0 0 0 1 red.dat\n1 16 -30 0 0 0.8 0 0.6 0 1 0 -0.6 0 0.8 red.dat\n{}", block(16, [-60.0, 0.0, -60.0], [60.0, 8.0, 60.0]), block(16, [-3.0, -4.0, 20.0], [3.0, 0.0, 26.0]));
        lib.put_virtual("board.dat", board.into_bytes());
        let g = lib.part("board.dat");
        assert_eq!(shapes(&g).iter().map(|s| (s.len(), g.tris[s[0] as usize].1)).collect::<Vec<_>>(), [(12, 16), (12, 4), (12, 4), (12, 16)]);
        // Straight down at x, z.
        let mut click = |x: f32, z: f32| {
            let o = Vec3::new(x, -50.0, z);
            let (far, k) = g.face_at(o, Vec3::Y).unwrap();
            let lamp = at_face(&g, &lib.colours, k, o + Vec3::Y * far, Vec3::Y);
            // The line it is saved as finds the same faces, in the part as it is placed.
            lib.put_virtual("again.dat", format!("0 Again\n0 !BC_LAMP {}\n{}", lamp.text(), g.tris.iter().map(|(t, c)| format!("3 {c} {}\n", t.map(|p| format!("{} {} {}", p.x, p.y, p.z)).join(" "))).collect::<String>()).into_bytes());
            let again = lib.part("again.dat").lamps[0].clone();
            (lamp, again)
        };
        for (x, z, shape) in [(30.0, 0.0, 1), (-30.0, 0.0, 2), (0.0, 23.0, 3)] {
            let (lamp, again) = click(x, z);
            assert_eq!((again.tris, again.patch.len()), (shapes(&g)[shape].clone(), 0), "{}", lamp.text());
            // Its own colour is its light's; a part's changing colour gives white. A small one is strong.
            assert_eq!((lamp.color[0] > 150 && lamp.color[1] < 60, lamp.strength, lamp.on, lamp.name.as_str()), (shape < 3, 30.0, false, "Light"));
        }
        let (lamp, spot) = click(0.0, 0.0);
        assert_eq!((lamp.faces, spot.tris.len()), (Faces::Round, 0));
        let points: Vec<Vec3> = spot.patch.iter().flatten().copied().collect();
        assert!(points.iter().all(|p| p.y < -0.05 && p.y > -0.2 && Vec3::new(p.x, 0.0, p.z).length() < 6.1), "just over the face: {points:?}");
    }

    /// A display's lights as they are drawn in the side panel: seen from outside, the first one at the
    /// top left.
    #[test]
    fn a_display_is_a_map_of_its_lights() {
        // 4 x 3 lights on a block, named in reading order; `at` puts column and row somewhere.
        let part = |at: &dyn Fn(f32, f32) -> Vec3| {
            let mut t = String::from("0 Display\n3 16 -50 -50 -50 50 50 50 50 50 -50\n");
            for (r, c) in (0..12).map(|k| (k / 4, k % 4)) {
                let p = at(c as f32 * 10.0 - 15.0, r as f32 * 10.0 - 10.0);
                let half = Vec3::select(p.abs().cmpgt(Vec3::splat(50.0)), Vec3::ZERO, Vec3::splat(3.0));
                let (a, b) = (p - half, p + half);
                t += &format!("0 !BC_LAMP round {} {} {} {} {} {} 255 0 0 30 x{c} y{r}\n", a.x, a.y, a.z, b.x, b.y, b.z);
            }
            let mut lib = Library::new(None);
            lib.put_virtual("display.dat", t.into_bytes());
            lib.part("display.dat")
        };
        type At = fn(f32, f32) -> Vec3;
        let sides: [(&str, At); 5] = [
            ("on top, as the micro:bit", |x, y| Vec3::new(x, -50.1, -y)),
            ("on top, turned round, as the 8x16 matrix", |x, y| Vec3::new(-x, -50.1, y)),
            ("in front", |x, y| Vec3::new(x, y, -50.1)),
            ("on the right side", |x, y| Vec3::new(50.1, y, x)),
            ("below", |x, y| Vec3::new(x, 50.1, y)),
        ];
        for (what, at) in sides {
            let m: Vec<egui::Rect> = map(&part(&at)).unwrap_or_else(|| panic!("{what}: no map")).iter().map(|p| egui::Rect::from_points(p)).collect();
            for (k, r) in m.iter().enumerate() {
                let c = r.center() - m[0].center();
                assert!((c - egui::vec2((k % 4) as f32 * 10.0, (k / 4) as f32 * 10.0)).length() < 0.01, "{what}: light {k} is at {c:?}");
                assert!((r.size() - egui::vec2(6.0, 6.0)).length() < 0.01, "{what}: {r:?}");
            }
        }
        // Lights that would cover each other, here on two sides of the block, have no map.
        assert!(map(&part(&|x, y| if y > 5.0 { Vec3::new(x, 50.1, 0.0) } else { Vec3::new(x, -50.1, -y) })).is_none());
        // A quick stroke jumps over nothing.
        let m = map(&part(&sides[0].1)).unwrap();
        let at = |a: usize, b: usize| egui::Rect::from_points(&m[a]).center().lerp(egui::Rect::from_points(&m[b]).center(), 0.5);
        assert_eq!(stroke(&m, at(4, 4), at(7, 7)), [4, 5, 6, 7]);
        assert_eq!(stroke(&m, at(9, 9), at(9, 9)), [9]);
        assert_eq!(stroke(&m, at(0, 5), at(0, 5)), [0usize; 0], "between them");
    }

    /// With the mouse: a stroke lights what it passes, also when it is quick; one that starts on a light
    /// that is on already switches off.
    #[test]
    fn a_stroke_over_a_display_switches_its_lights() {
        use egui::{pos2, vec2, Event, PointerButton, Rect};
        // Ten tall bars side by side, in a panel 200 wide: 1.9 times as big as they are.
        let map: Vec<Vec<egui::Pos2>> = (0..10).map(|k| k as f32 * 10.0).map(|x| vec![pos2(x, 0.0), pos2(x + 6.0, 0.0), pos2(x + 6.0, 60.0), pos2(x, 60.0)]).collect();
        let mut lights: Vec<(Lamp, Option<Lit>)> = (0..10).map(|k| (Lamp::read(&format!("all 255 50 40 30 x{k}")).unwrap(), None)).collect();
        let (mut panel, ctx) = (LampUi::default(), egui::Context::default());
        // One picture after `mouse` moved over bar `k` and was pressed or let go; which lights are on then?
        let mut frame = |k: f32, mouse: Option<bool>| {
            let at = pos2(6.0 + (k * 10.0 + 3.0) * 188.0 / 96.0, 90.0);
            let button = mouse.map(|pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() });
            let events = [Event::PointerMoved(at)].into_iter().chain(button).collect();
            let input = egui::RawInput { events, screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 400.0))), ..Default::default() };
            let _ = ctx.run_ui(input, |ui| {
                if let Some((hit, to)) = panel.draw_on(ui, &lights, &map) {
                    for k in hit {
                        lights[k].1 = to.map(|(c, p)| Lit { name: lights[k].0.name.clone(), color: c.unwrap(), percent: p.unwrap(), orig: None });
                    }
                }
            });
            (0..10).filter(|k| lights[*k].1.is_some()).collect::<Vec<usize>>()
        };
        assert!(frame(2.0, None).is_empty());
        assert_eq!(frame(2.0, Some(true)), [2]);
        assert_eq!(frame(6.0, None), [2, 3, 4, 5, 6]);
        assert_eq!(frame(6.0, Some(false)), [2, 3, 4, 5, 6]);
        assert_eq!(frame(8.0, None), [2, 3, 4, 5, 6], "not while no button is held");
        assert_eq!(frame(4.0, Some(true)), [2, 3, 5, 6]);
        assert_eq!(frame(9.0, None), [2, 3], "off, also those that were off");
        frame(9.0, Some(false));
        assert_eq!(frame(4.0, Some(true)), [2, 3, 4]);
        assert_eq!(panel.last, "x4");
    }

    /// As many as the 8x16 matrix has, drawn on, saved and opened again.
    #[test]
    fn a_part_can_have_a_hundred_lights() {
        let dot = |(x, y): (i32, i32)| format!("0 !BC_LAMP round {} -0.1 {} {} -0.1 {} 255 50 40 30 x{x} y{y}\n", x * 6, y * 6, x * 6 + 4, y * 6 + 4);
        let t: String = (0..128).map(|k| dot((k % 16, k / 16))).collect();
        let mut ed = editor(&format!("0 M\n1 4 {PLACE} matrix.dat\n1 4 {PLACE} matrix.dat\n"));
        ed.lib.put_virtual("matrix.dat", format!("0 Matrix\n{t}4 16 0 0 0 96 0 0 96 0 48 0 0 48\n").into_bytes());
        let heart = |n: &str| ["x3 y1", "x5 y1", "x4 y2"].contains(&n);
        assert_eq!(ed.set_lamps(&[1, 2], |_| true, Some((None, Some(80))), true), 2);
        let at = ed.doc.lines.iter().rposition(|l| matches!(l, Line::Part(_))).unwrap();
        ed.set_lamps(&[at], |n| !heart(n), None, true);
        let text = String::from_utf8(ed.doc.serialize()).unwrap();
        assert_eq!(text.lines().filter(|l| l.contains("LAMP")).count(), 131);
        let doc = Document::parse(text.as_bytes());
        assert_eq!(doc.serialize(), text.as_bytes());
        let g = ed.lib.part("matrix.dat");
        let shows: Vec<usize> = collect_instances(&doc, &doc.submodels()[0]).iter().map(|i| shining(&g, i.glow.as_ref()).patches.len()).collect();
        assert_eq!(shows, [128 * 14, 3 * 14]);
        // An assistant gets them in few words.
        let l = crate::mcp::call(&mut ed, "part_lamp", &serde_json::json!({ "action": "list", "part": "matrix.dat" })).unwrap();
        let l: serde_json::Value = serde_json::from_str(l[0]["text"].as_str().unwrap()).unwrap();
        assert_eq!((l["lights"].as_array().unwrap().len(), l["lights"][1].to_string()), (128, r#"{"center":[8.0,-0.1,2.0],"name":"x1 y0"}"#.to_string()));
    }

    #[test]
    fn a_light_with_a_new_name_keeps_shining() {
        let mut ed = lanterns();
        ed.set_lamps(&[0, 1, 2], |n| n == "Lens", Some((Some([1, 2, 3]), Some(40))), true);
        ed.rename_lamp("LANTERN.dat", "Lens", "Eye");
        assert_eq!(lines(&ed), [vec!["0 !BRICKCRAFT LAMP 1 2 3 40 Eye"], vec![], vec!["0 !BRICKCRAFT LAMP 1 2 3 40 Eye"]]);
        // Only that part's, and only that light.
        ed.rename_lamp("3001.dat", "Eye", "No");
        ed.rename_lamp("lantern.dat", "Lens", "No");
        assert_eq!(lines(&ed)[0], ["0 !BRICKCRAFT LAMP 1 2 3 40 Eye"]);
    }

    /// The lights BrickCraft and the test bundle come with, on the real LEGO parts and by the names of
    /// the boards.
    #[test]
    fn ready_made_lights_are_found() {
        use crate::ldraw::{part_extras, studio_ldraw};
        for (board, lights) in [("哪吒扩展板V1", vec!["Power"]), ("wukong~2", vec!["LED0", "LED1", "LED2", "LED3"]), ("LED-红", vec!["LED"]), ("灯环", (1..=8).map(|k| ["", "LED 1", "LED 2", "LED 3", "LED 4", "LED 5", "LED 6", "LED 7", "LED 8"][k]).collect())] {
            let l = of_file(Vec::new(), "m1.dat", board, part_extras());
            assert_eq!(l.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), lights, "{board}");
        }
        // The displays, dot by dot.
        for (board, n, first, last) in [("microbit", 25, "x0 y0", "x4 y4"), ("7段4位数码管", 32, "Digit 1 A", "Digit 4 dot"), ("行星系列传感器8×16点阵屏", 128, "x0 y0", "x15 y7")] {
            let l = of_file(Vec::new(), "m1.dat", board, part_extras());
            assert_eq!((l.len(), l[0].name.as_str(), l[n - 1].name.as_str()), (n, first, last), "{board}");
        }
        if studio_ldraw().is_none_or(|r| !r.join("UnOfficial/parts/19071c01.dat").is_file()) {
            return;
        }
        let mut lib = Library::new(studio_ldraw());
        for (part, want) in [
            ("19071c01.dat", vec![("Light", 168)]),
            ("95646.dat", vec![("Status light", 1008)]),
            ("67718-bl.dat", vec![("Button ring", 128), ("Bluetooth ring", 128)]),
            ("67351-bl.dat", vec![("Light", 4)]),
            ("26910.dat", vec![("Light", 10)]),
            ("62503.dat", vec![("LED", 112)]),
            ("64897.dat", vec![("LED", 112)]),
            ("55972.dat", vec![("LED", 64)]),
        ] {
            let g = lib.part(part);
            assert_eq!(g.lamps.iter().map(|l| (l.lamp.name.as_str(), l.tris.len())).collect::<Vec<_>>(), want, "{part}");
            assert!(g.lamps.iter().all(|l| !l.lamp.on), "{part}: off until switched on");
        }
    }

    #[test]
    fn a_light_in_a_submodel_shines_in_the_model_around_it() {
        let light = |r: u8| format!("0 !BRICKCRAFT LIGHT {r} 0 0 4");
        // The main model has a plain reference and one with a light of its own (2). The submodel has a
        // part with a light (1), a plain one, and a submodel of its own.
        let model = [
            "0 FILE main.ldr".to_string(), format!("1 4 {PLACE} sub.ldr"), light(2), format!("1 4 {PLACE} sub.ldr"),
            "0 FILE sub.ldr".into(), light(1), format!("1 4 {PLACE} 3001.dat"), format!("1 4 {PLACE} 3005.dat"), format!("1 4 {PLACE} deep.ldr"),
            "0 FILE deep.ldr".into(), format!("1 4 {PLACE} 3003.dat"),
        ].join("\n");
        let doc = Document::parse(model.as_bytes());
        let red: Vec<_> = collect_instances(&doc, &doc.submodels()[0]).iter().map(|i| (i.name.clone(), i.glow.as_ref().and_then(|g| g.whole).map(|g| g.color[0]))).collect();
        let want = [("3001.dat", Some(1)), ("3005.dat", None), ("3003.dat", None), ("3001.dat", Some(1)), ("3005.dat", Some(2)), ("3003.dat", Some(2))];
        assert_eq!(red, want.map(|(n, c)| (n.to_string(), c)));
    }

    #[test]
    fn switching_a_light_changes_only_the_light_line() {
        // Numbers another program wrote: BrickCraft would write them shorter.
        let brick = "1 4 0.000 0.000 0.000 1.000 0 0 0 1.000 0 0 0 1.000 3001.dat\n";
        let mut ed = editor(brick);
        let (seen, glow) = (ed.changes, Glow { color: [1, 2, 3], strength: 4.0 });
        assert_eq!(ed.set_glow(&[(0, Some(glow))]), 1);
        assert_eq!(String::from_utf8(ed.doc.serialize()).unwrap(), format!("0 !BRICKCRAFT LIGHT 1 2 3 4\n{brick}"));
        assert_eq!(ed.instances[0].glow.as_ref().unwrap().whole, Some(glow), "the view draws it at once");
        assert!(ed.changes > seen && ed.mesh_dirty && ed.dirty);
        // The same again is no change; undo takes the light away, and whoever draws hears of it.
        assert_eq!((ed.set_glow(&[(0, Some(glow))]), ed.undo.len()), (0, 1));
        let seen = ed.changes;
        ed.undo();
        assert!(ed.instances[0].glow.is_none() && ed.changes > seen);
    }
}
