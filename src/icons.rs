//! The Brick Creator's tool icons, drawn here from simple shapes (white on clear, 48 px), so
//! no other program's pictures are built in.

use image::{Rgba, RgbaImage};

const SIZE: u32 = 48;

/// One shape on a canvas running from -1 to 1 each way (y down); widths in the same units.
#[derive(Clone, Copy)]
enum S {
    /// A line from one point to another.
    Seg(f32, f32, f32, f32, f32),
    /// A circle's outline: centre, radius, width.
    Ring(f32, f32, f32, f32),
    /// A filled circle.
    Disc(f32, f32, f32),
    /// A rectangle's outline: corners, width.
    Box(f32, f32, f32, f32, f32),
    /// A filled rectangle.
    Fill(f32, f32, f32, f32),
}

/// How far `p` is outside shape `s` (negative inside), in canvas units.
fn dist(s: S, x: f32, y: f32) -> f32 {
    match s {
        S::Seg(ax, ay, bx, by, w) => {
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(1e-9)).clamp(0.0, 1.0);
            ((x - ax - dx * t).powi(2) + (y - ay - dy * t).powi(2)).sqrt() - w / 2.0
        }
        S::Ring(cx, cy, r, w) => (((x - cx).powi(2) + (y - cy).powi(2)).sqrt() - r).abs() - w / 2.0,
        S::Disc(cx, cy, r) => ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() - r,
        S::Fill(x0, y0, x1, y1) => {
            let (qx, qy) = ((x - (x0 + x1) / 2.0).abs() - (x1 - x0).abs() / 2.0, (y - (y0 + y1) / 2.0).abs() - (y1 - y0).abs() / 2.0);
            qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0)
        }
        S::Box(x0, y0, x1, y1, w) => dist(S::Fill(x0, y0, x1, y1), x, y).abs() - w / 2.0,
    }
}

/// Lines joining the points (closed when `close`).
fn poly(pts: &[(f32, f32)], close: bool, w: f32) -> Vec<S> {
    let n = pts.len();
    (0..if close { n } else { n - 1 }).map(|k| S::Seg(pts[k].0, pts[k].1, pts[(k + 1) % n].0, pts[(k + 1) % n].1, w)).collect()
}

/// An arc as short lines: centre, radius, start and end angle (radians), width.
fn arc(cx: f32, cy: f32, r: f32, a0: f32, a1: f32, w: f32) -> Vec<S> {
    let pts: Vec<(f32, f32)> = (0..=16).map(|k| {
        let a = a0 + (a1 - a0) * k as f32 / 16.0;
        (cx + r * a.cos(), cy + r * a.sin())
    }).collect();
    poly(&pts, false, w)
}

fn arrow(x0: f32, y0: f32, x1: f32, y1: f32, w: f32) -> Vec<S> {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let l = (dx * dx + dy * dy).sqrt().max(1e-6);
    let (ux, uy) = (dx / l * 0.35, dy / l * 0.35);
    vec![S::Seg(x0, y0, x1, y1, w), S::Seg(x1, y1, x1 - ux - uy * 0.8, y1 - uy + ux * 0.8, w), S::Seg(x1, y1, x1 - ux + uy * 0.8, y1 - uy - ux * 0.8, w)]
}

const W: f32 = 0.11;

/// A brick seen from the side, `h` tall, with studs on top when `studs`.
fn brick(h: f32, studs: bool) -> Vec<S> {
    let top = 0.6 - h;
    let mut v = vec![S::Box(-0.8, top, 0.8, 0.6, W)];
    if studs {
        for x in [-0.4, 0.4] {
            v.push(S::Fill(x - 0.18, top - 0.2, x + 0.18, top));
        }
    }
    v
}

fn stud() -> Vec<S> {
    vec![S::Ring(0.0, 0.0, 0.6, W), S::Ring(0.0, 0.0, 0.25, W)]
}

fn bottom() -> Vec<S> {
    vec![S::Box(-0.85, -0.6, 0.85, 0.6, W), S::Ring(-0.38, 0.0, 0.26, W), S::Ring(0.38, 0.0, 0.26, W)]
}

fn pin() -> Vec<S> {
    vec![S::Seg(-0.8, 0.0, 0.8, 0.0, 0.42), S::Fill(-0.1, -0.32, 0.1, 0.32)]
}

/// A small mark for "with connection".
fn conn(mut v: Vec<S>) -> Vec<S> {
    v.push(S::Disc(0.68, 0.68, 0.24));
    v
}

fn eraser(mut extra: Vec<S>) -> Vec<S> {
    let mut v = poly(&[(-0.15, 0.85), (-0.85, 0.15), (-0.35, -0.35), (0.35, 0.35)], true, W);
    v.push(S::Seg(-0.5, -0.2, 0.2, 0.5, W));
    v.append(&mut extra);
    v
}

fn grid(n: usize) -> Vec<S> {
    (0..=n).flat_map(|k| {
        let t = -0.8 + 1.6 * k as f32 / n as f32;
        [S::Seg(t, -0.8, t, 0.8, 0.07), S::Seg(-0.8, t, 0.8, t, 0.07)]
    }).collect()
}

fn shapes(name: &str) -> Option<Vec<S>> {
    use std::f32::consts::PI;
    Some(match name {
        "tool-select" => poly(&[(-0.5, -0.85), (-0.5, 0.6), (-0.15, 0.25), (0.1, 0.85), (0.32, 0.74), (0.08, 0.15), (0.55, 0.15)], true, W),
        "tool-element" | "main-shape" => {
            let mut v = poly(&[(-0.75, -0.35), (0.0, -0.75), (0.75, -0.35), (0.75, 0.45), (0.0, 0.85), (-0.75, 0.45)], true, W);
            v.extend(poly(&[(-0.75, -0.35), (0.0, 0.05), (0.75, -0.35)], false, W));
            v.push(S::Seg(0.0, 0.05, 0.0, 0.85, W));
            v
        }
        "tool-brick" | "br-brick" => brick(1.0, true),
        "br-plate" => brick(0.45, true),
        "br-tile" => brick(0.45, false),
        "tool-stud" | "elm-stud" | "stud-regular" => vec![S::Ring(0.0, 0.0, 0.6, W)],
        "stud-hollow" => stud(),
        "tool-stud-conn" => conn(vec![S::Ring(0.0, 0.0, 0.6, W)]),
        "tool-bottom" | "elm-bottom" => bottom(),
        "tool-bottom-conn" => conn(bottom()),
        "tool-acc" | "elm-acc" | "acc-pin" => pin(),
        "tool-acc-conn" => conn(pin()),
        "tool-hole" | "hole-pin" => vec![S::Ring(0.0, 0.0, 0.55, W)],
        "tool-hole-conn" => conn(vec![S::Ring(0.0, 0.0, 0.55, W)]),
        "tool-eraser" => eraser(vec![]),
        "tool-decal" => {
            let mut v = vec![S::Box(-0.8, -0.6, 0.8, 0.6, W), S::Disc(0.35, -0.2, 0.15)];
            v.extend(poly(&[(-0.7, 0.5), (-0.2, -0.05), (0.15, 0.3), (0.35, 0.15), (0.7, 0.5)], false, W));
            v
        }
        "tool-light" => {
            let mut v = arc(0.0, -0.15, 0.42, 0.75 * PI, 2.25 * PI, W);
            v.extend([S::Seg(-0.3, 0.15, -0.18, 0.45, W), S::Seg(0.3, 0.15, 0.18, 0.45, W), S::Seg(-0.18, 0.45, 0.18, 0.45, W), S::Seg(-0.13, 0.7, 0.13, 0.7, W)]);
            v.extend([(-0.9, -0.15, -0.68, -0.15), (0.68, -0.15, 0.9, -0.15), (0.0, -0.95, 0.0, -0.75), (-0.62, -0.75, -0.48, -0.6), (0.62, -0.75, 0.48, -0.6)].map(|(a, b, c, d)| S::Seg(a, b, c, d, 0.09)));
            v
        }
        "bot-tube" => vec![S::Ring(0.0, 0.0, 0.55, 0.16)],
        "bot-post" => vec![S::Disc(0.0, 0.0, 0.3)],
        "bot-tooth" => vec![S::Fill(-0.12, -0.55, 0.12, 0.55)],
        "bot-empty" => vec![S::Box(-0.6, -0.6, 0.6, 0.6, W), S::Seg(-0.6, 0.6, 0.6, -0.6, W)],
        "acc-axle" | "hole-axle-x" => vec![S::Seg(-0.6, 0.0, 0.6, 0.0, 0.3), S::Seg(0.0, -0.6, 0.0, 0.6, 0.3)],
        "acc-clip" => {
            let mut v = arc(0.0, 0.0, 0.5, 0.6, 2.0 * PI - 0.6, 0.18);
            v.push(S::Seg(-0.5, 0.0, -0.9, 0.0, 0.18));
            v
        }
        "acc-handle" => vec![S::Seg(-0.8, 0.0, 0.5, 0.0, 0.16), S::Disc(0.6, 0.0, 0.25)],
        "acc-more" => vec![S::Disc(-0.55, 0.0, 0.14), S::Disc(0.0, 0.0, 0.14), S::Disc(0.55, 0.0, 0.14)],
        "hole-axle" => vec![S::Ring(0.0, 0.0, 0.7, W), S::Seg(-0.45, 0.0, 0.45, 0.0, 0.2), S::Seg(0.0, -0.45, 0.0, 0.45, 0.2)],
        "hole-bar" => vec![S::Ring(0.0, 0.0, 0.3, W)],
        "hole-tech-pin" => vec![S::Ring(0.0, 0.0, 0.7, W), S::Ring(0.0, 0.0, 0.42, W)],
        "hole-tech-pin-wo-end" => {
            let mut v = vec![S::Ring(0.0, 0.0, 0.42, W)];
            v.extend(arc(0.0, 0.0, 0.7, PI, 2.0 * PI, W));
            v
        }
        "era-shape" => eraser(vec![S::Fill(0.35, -0.85, 0.85, -0.35)]),
        "era-outline" => eraser(vec![S::Box(0.35, -0.85, 0.85, -0.35, 0.08)]),
        "era-texture" => eraser(vec![S::Seg(0.35, -0.5, 0.65, -0.85, 0.08), S::Seg(0.5, -0.35, 0.85, -0.7, 0.08)]),
        "sel-union" => vec![S::Fill(-0.8, -0.8, 0.25, 0.25), S::Fill(-0.25, -0.25, 0.8, 0.8)],
        "sel-subtract" => vec![S::Fill(-0.8, -0.8, 0.25, -0.25), S::Fill(-0.8, -0.25, -0.25, 0.25), S::Box(-0.25, -0.25, 0.8, 0.8, 0.08)],
        "sel-intersect" => vec![S::Box(-0.8, -0.8, 0.25, 0.25, 0.08), S::Box(-0.25, -0.25, 0.8, 0.8, 0.08), S::Fill(-0.25, -0.25, 0.25, 0.25)],
        "sel-difference" => vec![S::Fill(-0.8, -0.8, 0.25, -0.25), S::Fill(-0.8, -0.25, -0.25, 0.25), S::Fill(0.25, -0.25, 0.8, 0.8), S::Fill(-0.25, 0.25, 0.25, 0.8)],
        "sel-grid-coarse" => grid(2),
        "sel-grid-medium" => grid(3),
        "sel-grid-fine" => grid(5),
        "sel-snap" => {
            let mut v = arc(0.0, 0.0, 0.5, 0.0, PI, 0.28);
            v.extend([S::Seg(-0.5, 0.0, -0.5, -0.7, 0.28), S::Seg(0.5, 0.0, 0.5, -0.7, 0.28)]);
            v
        }
        "sel-free-scale" => {
            let mut v = arrow(-0.6, 0.6, 0.65, -0.65, W);
            v.extend(arrow(0.6, -0.6, -0.65, 0.65, W));
            v
        }
        "main-connectivity" => vec![S::Ring(-0.45, 0.45, 0.3, W), S::Disc(0.45, -0.45, 0.3), S::Seg(-0.25, 0.25, 0.25, -0.25, W)],
        "main-export" => {
            let mut v = poly(&[(0.2, -0.75), (-0.75, -0.75), (-0.75, 0.75), (0.75, 0.75), (0.75, -0.2)], false, W);
            v.extend(arrow(-0.1, 0.1, 0.75, -0.75, W));
            v
        }
        "main-import" | "welcome-import" => {
            let mut v = poly(&[(-0.75, -0.2), (-0.75, 0.75), (0.75, 0.75), (0.75, -0.2)], false, W);
            v.extend(arrow(0.0, -0.85, 0.0, 0.4, W));
            v
        }
        "welcome-create-new" => vec![S::Seg(-0.6, 0.0, 0.6, 0.0, 0.16), S::Seg(0.0, -0.6, 0.0, 0.6, 0.16)],
        "welcome-open" => poly(&[(-0.85, -0.55), (-0.3, -0.55), (-0.15, -0.35), (0.85, -0.35), (0.85, 0.65), (-0.85, 0.65)], true, W),
        _ => return None,
    })
}

/// The icon called `name` (white on clear), or `None` for a name it doesn't know.
pub fn creator_icon(name: &str) -> Option<RgbaImage> {
    let sh = shapes(name)?;
    let px = 2.0 / SIZE as f32;
    Some(RgbaImage::from_fn(SIZE, SIZE, |ix, iy| {
        let (x, y) = ((ix as f32 + 0.5) * px - 1.0, (iy as f32 + 0.5) * px - 1.0);
        let d = sh.iter().map(|s| dist(*s, x, y)).fold(f32::MAX, f32::min);
        let a = (0.5 - d / px).clamp(0.0, 1.0);
        Rgba([255, 255, 255, (a * 255.0) as u8])
    }))
}

#[cfg(test)]
mod tests {
    /// Every icon the Brick Creator asks for is drawn, and none is empty.
    #[test]
    fn every_creator_icon_is_drawn() {
        for n in super::NAMES {
            let img = super::creator_icon(n).unwrap_or_else(|| panic!("no icon {n}"));
            assert!(img.pixels().filter(|p| p[3] > 128).count() > 20, "{n} is empty");
        }
    }
}

/// The names the Brick Creator uses.
#[cfg(test)]
const NAMES: [&str; 56] = [
    "tool-select", "tool-element", "tool-brick", "tool-stud", "tool-stud-conn", "tool-bottom", "tool-bottom-conn", "tool-acc", "tool-acc-conn", "tool-hole", "tool-hole-conn", "tool-eraser", "tool-decal", "tool-light",
    "br-brick", "br-plate", "br-tile", "stud-regular", "stud-hollow", "bot-tube", "bot-post", "bot-tooth", "bot-empty", "acc-axle", "acc-clip", "acc-handle", "acc-pin", "acc-more",
    "hole-axle", "hole-axle-x", "hole-bar", "hole-pin", "hole-tech-pin", "hole-tech-pin-wo-end", "era-shape", "era-outline", "era-texture", "elm-stud", "elm-bottom", "elm-acc",
    "sel-union", "sel-subtract", "sel-intersect", "sel-difference", "sel-grid-coarse", "sel-grid-medium", "sel-grid-fine", "sel-snap", "sel-free-scale",
    "main-shape", "main-connectivity", "main-export", "main-import", "welcome-create-new", "welcome-import", "welcome-open",
];
