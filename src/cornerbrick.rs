//! The small brick at the top right of the 3D view. It turns with the model, the names of the
//! sides are printed on it, and a click on a side looks at the model from there. It is drawn
//! with the window's own shapes, so it needs neither the parts library nor the graphics card.

use crate::features::ViewPreset;
use crate::i18n::t;
use crate::look;
use crate::render::Camera;
use eframe::egui::{self, epaint, Color32, ColorImage, FontId, Mesh, Pos2, Sense, Shape, Stroke, Vec2};
use glam::Vec3;

/// The sides: view, outward direction (LDraw's y points down), what is printed on it, tip.
const SIDES: [(ViewPreset, Vec3, &str, &str); 6] = [
    (ViewPreset::Front, Vec3::NEG_Z, "Front", "Look from the front"),
    (ViewPreset::Back, Vec3::Z, "Back", "Look from the back"),
    (ViewPreset::Left, Vec3::NEG_X, "Left", "Look from the left"),
    (ViewPreset::Right, Vec3::X, "Right", "Look from the right"),
    (ViewPreset::Top, Vec3::NEG_Y, "", "Look from the top"),
    (ViewPreset::Bottom, Vec3::Y, "", "Look from below"),
];
const TOP: usize = 4;
const BOTTOM: usize = 5;
/// A brick 2 x 4 in LDraw units, its middle at the origin: half its size, and its studs.
const HALF: Vec3 = Vec3::new(40.0, 12.0, 20.0);
const STUD_R: f32 = 6.0;
const STUD_H: f32 = 4.0;
/// Points per LDraw unit, the radius of the disc behind it, and where the arrows are.
const SCALE: f32 = 1.05;
pub const DISC: f32 = 56.0;
const ARROW: f32 = 48.0;
const RED: Vec3 = Vec3::new(208.0, 26.0, 18.0);
const EDGE: Color32 = Color32::from_rgb(62, 6, 6);
/// Corners of a round thing.
const ROUND: usize = 24;

/// The brick as the camera sees it: only the camera's turn counts, not its distance or the
/// perspective.
struct Seen {
    centre: Pos2,
    right: Vec3,
    up: Vec3,
    eye: Vec3,
}

impl Seen {
    fn new(cam: &Camera, centre: Pos2) -> Seen {
        let eye = cam.dir();
        let right = Vec3::NEG_Y.cross(eye).normalize_or_zero();
        Seen { centre, right, up: eye.cross(right), eye }
    }
    fn at(&self, p: Vec3) -> Pos2 {
        self.centre + Vec2::new(self.right.dot(p), -self.up.dot(p)) * SCALE
    }
    fn facing(&self, side: usize) -> f32 {
        self.eye.dot(SIDES[side].1)
    }
    fn round(&self, mid: Vec3, r: f32) -> Vec<Pos2> {
        ring(r).map(|d| self.at(mid + d)).collect()
    }
    /// The colour of a surface that faces `n`, lit from above the viewer's left shoulder.
    fn red(&self, n: Vec3, lit: bool) -> Color32 {
        let light = (self.up * 0.75 - self.right * 0.4 + self.eye * 0.65).normalize();
        let c = RED * (0.5 + 0.55 * n.dot(light).max(0.0)) + if lit { Vec3::splat(38.0) } else { Vec3::ZERO };
        Color32::from_rgb(c.x as u8, c.y as u8, c.z as u8)
    }
    /// The side the view is exactly on: only that one shows.
    fn straight_on(&self) -> Option<usize> {
        (0..6).find(|&k| self.facing(k) > 0.999)
    }
    /// What lies past the right, the left, the top and the bottom edge of a side seen straight on.
    fn arrows(&self) -> Vec<(Vec2, usize)> {
        if self.straight_on().is_none() {
            return vec![];
        }
        let past = |d: Vec3| (0..6).max_by(|&a, &b| SIDES[a].1.dot(d).total_cmp(&SIDES[b].1.dot(d))).unwrap();
        vec![(Vec2::RIGHT, past(self.right)), (Vec2::LEFT, past(-self.right)), (Vec2::UP, past(self.up)), (Vec2::DOWN, past(-self.up))]
    }
    /// The side to look from after a click at `p`: the one drawn there, or the one behind it if
    /// the view is there already.
    fn pick(&self, p: Pos2) -> Option<usize> {
        if let Some((_, k)) = self.arrows().into_iter().find(|(d, _)| (self.centre + *d * ARROW).distance(p) <= 9.0) {
            return Some(k);
        }
        let shown = (0..6).find(|&k| self.facing(k) > 0.0 && inside(&corners(k).map(|c| self.at(c)), p));
        let side = shown.or_else(|| studs().any(|s| inside(&self.stud_outline(s), p)).then_some(TOP))?;
        Some(if self.facing(side) > 0.999 { side ^ 1 } else { side })
    }
    /// The outline of the stud that stands on `foot`.
    fn stud_outline(&self, foot: Vec3) -> Vec<Pos2> {
        let across = self.eye.cross(Vec3::Y).normalize_or(self.right) * STUD_R;
        let towards = across.cross(Vec3::Y);
        let half = |mid: Vec3, way: f32| (0..=ROUND / 2).map(move |i| (std::f32::consts::PI * i as f32 / (ROUND / 2) as f32).sin_cos()).map(move |(s, c)| mid + across * c * way + towards * s * way);
        // The far half of whichever end is drawn higher, then the near half of the other one.
        let (one, other) = (foot + Vec3::NEG_Y * STUD_H, foot);
        let far = if self.at(one + towards).y < self.at(one - towards).y { 1.0 } else { -1.0 };
        half(one, far).chain(half(other, -far)).map(|p| self.at(p)).collect()
    }
}

fn ring(r: f32) -> impl Iterator<Item = Vec3> {
    (0..ROUND).map(move |i| (std::f32::consts::TAU * i as f32 / ROUND as f32).sin_cos()).map(move |(s, c)| Vec3::new(c, 0.0, s) * r)
}

/// Where the eight studs stand.
fn studs() -> impl Iterator<Item = Vec3> {
    (0..8).map(|i| Vec3::new(-30.0 + 20.0 * (i % 4) as f32, -HALF.y, if i < 4 { -10.0 } else { 10.0 }))
}

/// The directions along a side as one who stands before it sees them: to the right and down.
fn along(side: usize) -> (Vec3, Vec3) {
    match side {
        TOP => (Vec3::X, Vec3::NEG_Z),
        BOTTOM => (Vec3::X, Vec3::Z),
        k => (Vec3::NEG_Y.cross(SIDES[k].1), Vec3::Y),
    }
}

fn corners(side: usize) -> [Vec3; 4] {
    let (n, (r, d)) = (SIDES[side].1, along(side));
    [-r - d, r - d, r + d, d - r].map(|c| (n + c) * HALF)
}

/// Whether `p` lies in a convex outline, whichever way round it goes.
fn inside(outline: &[Pos2], p: Pos2) -> bool {
    let turns = |k: usize| {
        let (a, b) = (outline[k], outline[(k + 1) % outline.len()]);
        (b - a).x * (p - a).y - (b - a).y * (p - a).x
    };
    (0..outline.len()).all(|k| turns(k) >= -1e-3) || (0..outline.len()).all(|k| turns(k) <= 1e-3)
}

/// `text` as a picture of its own, twice as large as it is shown: slanted letters straight from
/// the window's font look torn. Kept until the language or the size of the window's points changes.
fn printed(ctx: &egui::Context, text: &str) -> egui::TextureHandle {
    let dots = ctx.pixels_per_point();
    let id = egui::Id::unique(("corner-brick", text, dots.to_bits()));
    if let Some(pic) = ctx.data(|m| m.get_temp::<egui::TextureHandle>(id)) {
        return pic;
    }
    let (g, sheet) = ctx.fonts_mut(|f| (f.layout_no_wrap(text.to_string(), FontId::proportional(24.0), Color32::WHITE), f.image()));
    let [w, h] = [g.size().x, g.size().y].map(|v| (v * dots).ceil() as usize + 2);
    let mut pic = ColorImage::filled([w, h], Color32::TRANSPARENT);
    for (row, glyph) in g.rows.iter().flat_map(|r| r.row.visuals.mesh.vertices.chunks_exact(4).map(move |q| (r, q))) {
        let least = |f: fn(&epaint::Vertex) -> Pos2| glyph.iter().map(f).fold(Pos2::new(f32::MAX, f32::MAX), Pos2::min);
        let most = glyph.iter().map(|v| v.uv).fold(Pos2::ZERO, Pos2::max);
        let (to, from) = ((row.pos + least(|v| v.pos).to_vec2()).to_vec2() * dots, least(|v| v.uv));
        for y in 0..(most.y - from.y).round() as usize {
            for x in 0..(most.x - from.x).round() as usize {
                let (px, py) = (to.x.round() as usize + 1 + x, to.y.round() as usize + 1 + y);
                if px < w && py < h {
                    let c = sheet[(from.x.round() as usize + x, from.y.round() as usize + y)];
                    let was = &mut pic[(px, py)];
                    *was = Color32::from_white_alpha(was.a().max(c.a()));
                }
            }
        }
    }
    let pic = ctx.load_texture("corner brick", pic, egui::TextureOptions::LINEAR);
    ctx.data_mut(|m| m.insert_temp(id, pic.clone()));
    pic
}

/// Prints `text` on a side: its picture's corners go where those spots of the side are seen.
fn print(ctx: &egui::Context, paint: &egui::Painter, seen: &Seen, side: usize, text: &str, ink: Color32) {
    let pic = printed(ctx, text);
    let (n, (r, d)) = (SIDES[side].1, along(side));
    let (size, room) = (pic.size_vec2(), Vec2::new((r * HALF).length() * 2.0 - 7.0, 15.0));
    let half = size * (room.x / size.x).min(room.y / size.y) / 2.0;
    let mut mesh = Mesh::with_texture(pic.id());
    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        let pos = seen.at(n * HALF + r * half.x * (2.0 * x - 1.0) + d * half.y * (2.0 * y - 1.0));
        mesh.vertices.push(epaint::Vertex { pos, uv: Pos2::new(x, y), color: ink });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    paint.add(Shape::mesh(mesh));
}

/// A flat surface with its edge. The lines have round ends: the pointed corners of a drawn
/// outline stand out as spikes where a side is seen from almost beside it.
fn plate(paint: &egui::Painter, around: [Pos2; 4], fill: Color32) {
    paint.add(Shape::convex_polygon(around.to_vec(), fill, Stroke::NONE));
    for k in 0..4 {
        paint.line_segment([around[k], around[(k + 1) % 4]], Stroke::new(1.2, EDGE));
        paint.circle_filled(around[k], 0.6, EDGE);
    }
}

fn draw_studs(paint: &egui::Painter, seen: &Seen, lit: bool) {
    let mut all: Vec<Vec3> = studs().collect();
    all.sort_by(|a, b| seen.eye.dot(*a).total_cmp(&seen.eye.dot(*b)));
    let line = Stroke::new(1.0, EDGE);
    for foot in all {
        // Its wall, brighter where it faces the light, then its outline and its flat top.
        let mut wall = Mesh::default();
        let rim: Vec<Vec3> = ring(STUD_R).collect();
        for k in 0..ROUND {
            let (a, b) = (rim[k], rim[(k + 1) % ROUND]);
            if seen.eye.dot(a + b) > 0.0 {
                let i = wall.vertices.len() as u32;
                for (p, n) in [(foot + a, a), (foot + b, b), (foot + b + Vec3::NEG_Y * STUD_H, b), (foot + a + Vec3::NEG_Y * STUD_H, a)] {
                    wall.colored_vertex(seen.at(p), seen.red(n / STUD_R, lit));
                }
                wall.add_triangle(i, i + 1, i + 2);
                wall.add_triangle(i, i + 2, i + 3);
            }
        }
        paint.add(Shape::mesh(wall));
        paint.add(Shape::closed_line(seen.stud_outline(foot), line));
        if seen.facing(TOP) > 0.0 {
            paint.add(Shape::convex_polygon(seen.round(foot + Vec3::NEG_Y * STUD_H, STUD_R), seen.red(Vec3::NEG_Y, lit), line));
        }
    }
}

fn draw(ctx: &egui::Context, paint: &egui::Painter, seen: &Seen, over: Option<usize>) {
    // The brick itself hides the feet of the studs when it is seen from below.
    let above = seen.facing(TOP) > 0.0;
    if !above {
        draw_studs(paint, seen, false);
    }
    for k in (0..6).filter(|&k| seen.facing(k) > 0.0) {
        let lit = over == Some(k) || (over == Some(k ^ 1) && seen.straight_on() == Some(k));
        plate(paint, corners(k).map(|c| seen.at(c)), seen.red(SIDES[k].1, lit));
        if k == BOTTOM {
            // Hollow, with three tubes.
            let floor = |x: f32, z: f32| seen.at(Vec3::new(x, HALF.y, z));
            let dark = seen.red(SIDES[k].1, lit).gamma_multiply(0.42).to_opaque();
            plate(paint, [floor(-36.0, -16.0), floor(36.0, -16.0), floor(36.0, 16.0), floor(-36.0, 16.0)], dark);
            for x in [-20.0, 0.0, 20.0] {
                let mid = Vec3::new(x, HALF.y, 0.0);
                paint.add(Shape::convex_polygon(seen.round(mid, 8.2), seen.red(SIDES[k].1, lit), Stroke::new(1.0, EDGE)));
                paint.add(Shape::convex_polygon(seen.round(mid, 5.8), dark, Stroke::new(1.0, EDGE)));
            }
        }
        // Too slanted to read: it fades.
        let ink = ((seen.facing(k) - 0.16) / 0.2).clamp(0.0, 1.0);
        if !SIDES[k].2.is_empty() && ink > 0.0 {
            print(ctx, paint, seen, k, t(SIDES[k].2), Color32::WHITE.gamma_multiply(ink));
        }
    }
    if above {
        draw_studs(paint, seen, over == Some(TOP) || (over == Some(BOTTOM) && seen.straight_on() == Some(TOP)));
    }
}

/// The brick around `centre`. A click on a side looks from there (from the opposite side if the
/// view is there already), a drag anywhere on the disc orbits. Seen straight on, four arrows lead
/// to the sides beside it. Returns the view to turn to and the orbit drag.
pub fn show(ctx: &egui::Context, centre: Pos2, cam: &Camera) -> (Option<ViewPreset>, Vec2) {
    let look = look::current(ctx);
    let seen = Seen::new(cam, centre);
    let size = Vec2::splat(2.0 * DISC);
    egui::Area::new(egui::Id::NULL.with("compass")).order(egui::Order::Background).fixed_pos(centre - size / 2.0).show(ctx, |ui| {
        let (_, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let over = resp.hover_pos().and_then(|p| seen.pick(p));
        let paint = ui.painter();
        paint.circle_filled(centre, DISC - 2.0, look.panel.gamma_multiply(if resp.hovered() { 0.85 } else { 0.55 }));
        draw(ctx, paint, &seen, over);
        for (d, k) in seen.arrows() {
            let (tip, wide) = (centre + d * (ARROW + 4.0), d.rot90() * 5.0);
            let foot = centre + d * (ARROW - 2.0);
            let ink = if over == Some(k) { look.accent } else { look.text.gamma_multiply(0.7) };
            paint.add(epaint::PathShape::convex_polygon(vec![tip, foot + wide, foot - wide], ink, Stroke::NONE));
        }
        let clicked = if resp.clicked() { resp.interact_pointer_pos().and_then(|p| seen.pick(p)) } else { None };
        let turn = if resp.dragged_by(egui::PointerButton::Primary) || resp.dragged_by(egui::PointerButton::Secondary) { resp.drag_delta() } else { Vec2::ZERO };
        resp.on_hover_text_at_pointer(t(over.map_or("Drag to turn the view", |k| SIDES[k].3)));
        (clicked.map(|k| SIDES[k].0), turn)
    }).inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Rect;

    const CENTRE: Pos2 = Pos2::new(300.0, 100.0);

    fn side(v: ViewPreset) -> usize {
        SIDES.iter().position(|s| s.0 == v).unwrap()
    }
    fn from(v: ViewPreset) -> Camera {
        let (yaw, pitch) = v.angles();
        Camera { yaw, pitch, ..Default::default() }
    }

    /// Moves the mouse to `from`, presses, moves by `drag` and lets go, one event a frame as in
    /// the window, with the 3D view under the brick. Returns what the brick and the view got.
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
                let (l, d) = show(ui.ctx(), CENTRE, cam);
                look = look.or(l);
                turn += d;
            });
            out.drop_without_applying_deltas();
        }
        (look, turn, view)
    }

    #[test]
    fn a_click_on_a_side_looks_from_there() {
        // From above and from below, all the way round, near and far.
        let mut found = std::collections::HashSet::new();
        for (yaw, pitch, dist) in (0..8).flat_map(|i| [(0.4 + 0.785 * i as f32, 0.5, 500.0), (0.4 + 0.785 * i as f32, -0.6, 20000.0)]) {
            let cam = Camera { yaw, pitch, dist, ..Default::default() };
            let seen = Seen::new(&cam, CENTRE);
            for k in (0..6).filter(|&k| seen.facing(k) > 0.2) {
                let (at, view) = (seen.at(SIDES[k].1 * HALF), SIDES[k].0);
                assert_eq!(mouse(&cam, at, Vec2::ZERO), (Some(view), Vec2::ZERO, false), "{view:?} at {yaw} {pitch}");
                assert_eq!(mouse(&cam, at, Vec2::new(2.0, 1.0)).0, Some(view), "a hand that shakes a little");
                assert!(from(view).dir().dot(SIDES[k].1) > 0.999, "{view:?} is looked at from its own side");
                found.insert(k);
            }
        }
        assert_eq!(found.len(), 6);
        // A stud that stands out over the edge is the top too.
        let cam = Camera { pitch: 0.05, ..from(ViewPreset::Front) };
        let stud = Seen::new(&cam, CENTRE).at(Vec3::new(-30.0, -HALF.y - 2.0, -10.0));
        assert_eq!(mouse(&cam, stud, Vec2::ZERO).0, Some(ViewPreset::Top));
    }

    #[test]
    fn seen_straight_on_it_leads_to_all_the_others() {
        use ViewPreset::*;
        for (v, behind, [right, left, up, down]) in [
            (Front, Back, [Right, Left, Top, Bottom]),
            (Back, Front, [Left, Right, Top, Bottom]),
            (Left, Right, [Front, Back, Top, Bottom]),
            (Right, Left, [Back, Front, Top, Bottom]),
            (Top, Bottom, [Right, Left, Back, Front]),
            (Bottom, Top, [Right, Left, Front, Back]),
        ] {
            let cam = from(v);
            assert_eq!(mouse(&cam, CENTRE, Vec2::ZERO).0, Some(behind), "the middle of {v:?}");
            for (d, to) in [(Vec2::RIGHT, right), (Vec2::LEFT, left), (Vec2::UP, up), (Vec2::DOWN, down)] {
                assert_eq!(mouse(&cam, CENTRE + d * ARROW, Vec2::ZERO).0, Some(to), "{d:?} of {v:?}");
            }
        }
    }

    #[test]
    fn a_drag_turns_the_view_and_the_empty_part_does_nothing() {
        let cam = Camera::default();
        let empty = CENTRE + Vec2::new(-34.0, -38.0);
        assert_eq!(mouse(&cam, empty, Vec2::ZERO), (None, Vec2::ZERO, false));
        for at in [empty, CENTRE, CENTRE + Vec2::new(20.0, 5.0)] {
            assert_eq!(mouse(&cam, at, Vec2::new(30.0, 12.0)), (None, Vec2::new(30.0, 12.0), false));
        }
    }

    /// It is turned exactly as the model is, and stays on its disc.
    #[test]
    fn it_turns_with_the_model() {
        for (yaw, pitch) in [(0.6, 0.5), (3.9, 0.52), (2.0, -0.7), (std::f32::consts::PI, 1.55), (5.5, 0.0)] {
            let cam = Camera { yaw, pitch, ortho: true, ..Default::default() };
            let (seen, vp) = (Seen::new(&cam, Pos2::ZERO), cam.view_proj(1.0));
            let full = 1.0 / (cam.dist * (cam.fov * 0.5).tan());
            for p in (0..6).flat_map(corners).chain(studs().flat_map(|s| ring(STUD_R).map(move |r| s + r + Vec3::NEG_Y * STUD_H))) {
                let (model, brick) = (vp.project_point3(cam.target + p), seen.at(p).to_vec2());
                let want = Vec2::new(model.x, -model.y) / full * SCALE;
                assert!((want - brick).length() < 0.02, "{p} at {yaw} {pitch}: {want:?} {brick:?}");
                assert!(brick.length() < DISC - 2.0, "{p} sticks out");
            }
        }
    }

    /// The names read from left to right and stay on their sides, in English and in Greek.
    #[test]
    fn the_names_can_be_read() {
        for v in [ViewPreset::Front, ViewPreset::Back, ViewPreset::Left, ViewPreset::Right] {
            let (cam, k) = (from(v), side(v));
            let seen = Seen::new(&cam, CENTRE);
            let (r, d) = along(k);
            assert!(seen.at(r).x > CENTRE.x + 0.9 && seen.at(d).y > CENTRE.y + 0.9, "{v:?} is not mirrored");
            let ctx = egui::Context::default();
            let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(400.0))), ..Default::default() };
            ctx.run_ui(input(), |_| ()).drop_without_applying_deltas();
            for text in [SIDES[k].2, "Αριστερά", "Μπροστά"] {
                let out = ctx.run_ui(input(), |ui| print(ui.ctx(), ui.painter(), &seen, k, text, Color32::WHITE));
                let room = Rect::from_points(&corners(k).map(|c| seen.at(c)));
                let drawn = out.shapes.iter().map(|s| s.shape.visual_bounding_rect()).fold(Rect::NOTHING, |a, b| a.union(b));
                assert!(drawn.is_positive() && room.contains_rect(drawn) && drawn.height() > 5.0, "{text} on {v:?}: {drawn:?} in {room:?}");
                out.drop_without_applying_deltas();
            }
        }
    }
}
