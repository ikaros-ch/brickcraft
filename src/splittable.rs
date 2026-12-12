//! Studio's Split/Merge table, read at runtime from the person's own Studio install
//! (`<Studio>/data/SplitMerge/*.csv`). Nothing from it is copied into BrickCraft; without an
//! install, Split and Merge fall back to the geometry rules in `splitmerge.rs`.
//!
//! Each row describes one part as a grid of X x Y x Z unit parts (columns X, Y, Z,
//! LDrawModelName, Args, CanMerge, Mask, RotationMask, Offset, UnitPart, UnitPartSize).
//! Studio places the units in its Unity frame: x starts at -XU/2*(X-1) and steps +XU, z the same
//! with ZU, y starts at +YU/2*(Y-1) and steps -YU; Offset is subtracted on each axis, and a
//! non-zero RotationMask cell turns that unit about its own centre. In the part's LDraw frame
//! the table's z is negated (checked on 2357 / 14719, whose blank cell is LDraw +x +z) and y is
//! taken as is (14716, 2453b and 49311 stack their 3005s from the part's origin that way), and the
//! cell turn is `+rot` about LDraw Y (checked on 1748 and 6957, whose halves are 25269 / 76797
//! turned 90 degrees about their centres).

use glam::{Mat3, Mat4, Vec3};
use std::path::{Path, PathBuf};

/// The order Studio lists the files in its install.
const FILES: [&str; 10] = ["brick", "brick_round", "plate", "tile", "tile_round", "slope", "slope_curved", "panel", "bracket", "others"];

/// How a merge may turn each unit relative to where the table puts it (Studio's
/// IsValidRotation: 90 degrees by default, FORWARD_BACKWARD 180, FORWARD none, RADIAL any).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turns {
    Quarter,
    Half,
    None,
    Any,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub x: usize,
    pub y: usize,
    pub z: usize,
    /// Lower-case file name, e.g. "2357.dat".
    pub name: String,
    pub turns: Turns,
    pub can_merge: bool,
    /// One per cell, key y*Z*X + z*X + x; `None` is a blank cell.
    pub cells: Vec<Option<String>>,
    /// Degrees per cell.
    pub rot: Vec<f32>,
    pub offset: Vec3,
    pub unit_size: Vec3,
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub rows: Vec<Row>,
    pub dir: Option<PathBuf>,
}

pub fn norm(name: &str) -> String {
    let n = name.trim().replace('\\', "/").to_lowercase();
    n.rsplit('/').next().unwrap_or(&n).to_string()
}

/// Comma split that keeps quoted commas (Studio's LoadFromCsv splits with a quote-aware regex).
fn split_csv(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut q) = (Vec::new(), String::new(), false);
    for ch in line.chars() {
        match ch {
            '"' => q = !q,
            ',' if !q => out.push(std::mem::take(&mut cur)),
            _ => cur.push(ch),
        }
    }
    out.push(cur);
    out
}

fn vec3(s: &str, default: Vec3) -> Vec3 {
    let mut v = default;
    for (i, p) in s.split(';').take(3).enumerate() {
        if let Ok(f) = p.trim().parse::<f32>() {
            v[i] = f;
        }
    }
    v
}

/// Rows (';') of cells (':') for a Y*Z by X grid; missing rows and cells are `None`.
fn grid(s: &str, x: usize, rows: usize) -> Vec<Option<String>> {
    let mut out = vec![None; x * rows];
    if s.trim().is_empty() {
        return out;
    }
    for (r, row) in s.split(';').take(rows).enumerate() {
        for (i, c) in row.split(':').take(x).enumerate() {
            out[r * x + i] = Some(c.trim().to_string());
        }
    }
    out
}

pub fn parse_row(line: &str) -> Option<Row> {
    let c = split_csv(line);
    let col = |i: usize| c.get(i).map(|s| s.trim()).unwrap_or("");
    let (x, y, z) = (col(0).parse::<usize>().ok()?, col(1).parse::<usize>().ok()?, col(2).parse::<usize>().ok()?);
    let name = norm(col(3));
    if x == 0 || y == 0 || z == 0 || x * y * z > 4096 || name.is_empty() {
        return None;
    }
    let args: Vec<String> = col(4).split(';').map(|a| a.trim().to_lowercase()).collect();
    let turns = if args.iter().any(|a| a == "radial") {
        Turns::Any
    } else if args.iter().any(|a| a == "forward") {
        Turns::None
    } else if args.iter().any(|a| a == "forward_backward") {
        Turns::Half
    } else {
        Turns::Quarter
    };
    let units: Vec<String> = col(9).split(';').map(norm).filter(|u| !u.is_empty()).collect();
    let unit = units.first()?.clone();
    let cells = grid(col(6), x, y * z)
        .into_iter()
        .map(|c| match c.as_deref() {
            None | Some("") => Some(unit.clone()),
            Some(b) if b.eq_ignore_ascii_case("blank") => None,
            Some(n) => Some(norm(n)),
        })
        .collect();
    let rot = grid(col(7), x, y * z).into_iter().map(|c| c.and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0)).collect();
    Some(Row {
        x,
        y,
        z,
        name,
        turns,
        can_merge: !col(5).eq_ignore_ascii_case("false"),
        cells,
        rot,
        offset: vec3(col(8), Vec3::ZERO),
        unit_size: vec3(col(10), Vec3::new(20.0, 24.0, 20.0)),
    })
}

/// `<Studio>/data/SplitMerge` next to the LDraw folder in use, or in the default install.
pub fn find_dir(ldraw_root: Option<&Path>) -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    if let Some(r) = ldraw_root {
        if let Some(p) = r.parent() {
            c.push(p.join("data").join("SplitMerge"));
        }
    }
    if let Some(p) = crate::ldraw::studio_dir().as_deref() {
        c.push(p.join("data").join("SplitMerge"));
    }
    c.into_iter().find(|d| d.is_dir())
}

impl Table {
    pub fn load(dir: Option<PathBuf>) -> Table {
        let mut rows = Vec::new();
        if let Some(d) = &dir {
            for f in FILES {
                let Ok(text) = std::fs::read_to_string(d.join(format!("{f}.csv"))) else { continue };
                rows.extend(text.lines().skip(1).filter_map(parse_row));
            }
        }
        Table { rows, dir }
    }

    pub fn row(&self, name: &str) -> Option<&Row> {
        let n = norm(name);
        self.rows.iter().find(|r| r.name == n)
    }
}

impl Row {
    /// The units in the part's own LDraw frame: (name, matrix), in Studio's y, z, x order.
    /// `centre(name)` is the unit's bounding-box centre in its own frame (cells turn about it).
    pub fn layout(&self, mut centre: impl FnMut(&str) -> Vec3) -> Vec<(String, Mat4)> {
        let u = self.unit_size;
        let mut out = Vec::new();
        for yi in 0..self.y {
            for zi in 0..self.z {
                for xi in 0..self.x {
                    let k = yi * self.z * self.x + zi * self.x + xi;
                    let Some(name) = &self.cells[k] else { continue };
                    let xs = -u.x / 2.0 * (self.x as f32 - 1.0) + u.x * xi as f32 - self.offset.x;
                    let ys = u.y / 2.0 * (self.y as f32 - 1.0) - u.y * yi as f32 - self.offset.y;
                    let zs = -u.z / 2.0 * (self.z as f32 - 1.0) + u.z * zi as f32 - self.offset.z;
                    let mut m = Mat4::from_translation(Vec3::new(xs, ys, -zs));
                    let r = self.rot[k];
                    if r != 0.0 {
                        m *= about_centre(centre(name), r);
                    }
                    out.push((name.clone(), m));
                }
            }
        }
        out
    }
}

/// A turn of `deg` about LDraw Y through `c`.
pub fn about_centre(c: Vec3, deg: f32) -> Mat4 {
    let c = Vec3::new(c.x, 0.0, c.z);
    Mat4::from_translation(c) * Mat4::from_rotation_y(deg.to_radians()) * Mat4::from_translation(-c)
}

/// Whether `rel` (an orthonormal rotation) is a turn about Y that `t` allows, within 2 degrees.
pub fn allowed(rel: Mat3, t: Turns) -> bool {
    if (rel.y_axis - Vec3::Y).length() > 1e-3 {
        return false;
    }
    let a = rel.x_axis.z.atan2(rel.x_axis.x).to_degrees().rem_euclid(360.0);
    let step = match t {
        Turns::Any => return true,
        Turns::Quarter => 90.0,
        Turns::Half => 180.0,
        Turns::None => 360.0,
    };
    let m = a.rem_euclid(step);
    m < 2.0 || step - m < 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_parse_masks_and_turns() {
        let r = parse_row("2,1,2,2357.dat,,,:blank;:,,-10;0;10,3005.dat,").unwrap();
        assert_eq!(r.cells, vec![Some("3005.dat".into()), None, Some("3005.dat".into()), Some("3005.dat".into())]);
        assert_eq!(r.turns, Turns::Quarter);
        assert!(r.can_merge);
        assert_eq!(r.unit_size, Vec3::new(20.0, 24.0, 20.0));
        // The blank cell is LDraw +x +z, where 2357 has no body.
        let l = r.layout(|_| Vec3::ZERO);
        let at: Vec<Vec3> = l.iter().map(|(_, m)| m.w_axis.truncate()).collect();
        assert_eq!(at, vec![Vec3::new(0.0, 0.0, 20.0), Vec3::new(0.0, 0.0, 0.0), Vec3::new(20.0, 0.0, 0.0)]);
        let r = parse_row("1,5,1,2453a.dat,,FALSE,,,0;-48;0,3005.dat,").unwrap();
        assert!(!r.can_merge);
        let ys: Vec<f32> = r.layout(|_| Vec3::ZERO).iter().map(|(_, m)| m.w_axis.y).collect();
        assert_eq!(ys, vec![96.0, 72.0, 48.0, 24.0, 0.0]);
        let r = parse_row("2,1,1,51739.dat,,,24307.dat:24299.dat,0:0,,24299.dat;24307.dat,40;8;40").unwrap();
        assert_eq!(r.cells, vec![Some("24307.dat".into()), Some("24299.dat".into())]);
        assert_eq!(parse_row("2,1,1,1748.dat,FORWARD,,,90:0,,25269.dat,").unwrap().turns, Turns::None);
        assert_eq!(parse_row("2,1,1,3043.dat,FORWARD_BACKWARD,,,,0;0;0,3044c.dat,").unwrap().turns, Turns::Half);
        assert!(parse_row("X,Y,Z,LDrawModelName,Args").is_none());
    }

    /// Against the person's Studio install (run with `--ignored --nocapture`): for every row,
    /// the units' boxes together should make the part's box. Prints the worst rows.
    #[test]
    #[ignore]
    fn table_rows_fill_their_parts() {
        let dir = find_dir(None).expect("no Studio install");
        let t = Table::load(Some(dir));
        let mut lib = crate::ldraw::Library::new(Some(std::path::PathBuf::from(crate::ldraw::STUDIO_LDRAW)));
        let (mut checked, mut bad) = (0, Vec::new());
        for row in &t.rows {
            let src = lib.part(&row.name);
            if src.missing || row.cells.iter().flatten().any(|n| lib.part(n).missing) {
                continue;
            }
            let layout = row.layout(|n| lib.part(n).bbox().center());
            let mut u = crate::ldraw::Aabb::empty();
            for (n, m) in &layout {
                let b = lib.part(n).bbox().transformed(m);
                u.add(b.min);
                u.add(b.max);
            }
            let s = src.bbox();
            let d = (u.min - s.min).abs().max((u.max - s.max).abs());
            checked += 1;
            if d.max_element() > 1.0 {
                bad.push(format!("{} ({} units): part {:?}..{:?} units {:?}..{:?}", row.name, layout.len(), s.min, s.max, u.min, u.max));
            }
        }
        println!("{checked} rows checked, {} off by more than 1 LDU", bad.len());
        for b in &bad {
            println!("  {b}");
        }
    }

    #[test]
    fn turns_are_checked_by_kind() {
        let q = Mat3::from_rotation_y(std::f32::consts::FRAC_PI_2);
        assert!(allowed(q, Turns::Quarter) && !allowed(q, Turns::Half) && !allowed(q, Turns::None) && allowed(q, Turns::Any));
        let h = Mat3::from_rotation_y(std::f32::consts::PI);
        assert!(allowed(h, Turns::Half) && !allowed(h, Turns::None));
        assert!(!allowed(Mat3::from_rotation_x(1.0), Turns::Any));
    }
}
