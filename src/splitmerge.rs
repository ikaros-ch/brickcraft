//! Split and Merge, the 3D view's right-click commands for plain bricks, plates and tiles.
//!
//! In the original they are `KeyboardShortCutManager.HandleSplit` / `HandleMerge`, which call
//! `SplitMergeManager.Split()` and `Merge(bool)`; that manager reads Studio's
//! `data/SplitMerge/*.csv` (per-part grid masks and unit part names). When the person has Studio
//! installed BrickCraft reads that table where it is (`splittable.rs`, never copied) and uses it
//! first, which covers corners, round parts, slopes and brick-to-plates. Otherwise, or for a part
//! the table doesn't list, a block is
//! recognised from the part's own LDraw description ("Brick  2 x  4") and its geometry (the body
//! is that many studs wide on the 20 LDU grid and the only connections are studs and
//! anti-studs); the 1 x 1 unit, or the merged part, is found the same way among the palette's
//! parts. Like the original, a merge needs every part to share one up direction, and each Split
//! or Merge is one undo step.

use crate::editor::Editor;
use crate::ldraw::{Aabb, ConnKind, Line, PartGeom, PartLine};
use crate::splittable::{self, allowed, Row, Table, Turns};
use glam::{Mat3, Mat4, Vec3};
use std::collections::HashMap;
use std::sync::Arc;
use std::f32::consts::FRAC_PI_2;

const STUD: f32 = 20.0;
/// How far a body may be off the stud grid (LDU) and still count as on it.
const TOL: f32 = 0.6;

/// "Brick  2 x  4" is ("brick", 2, 4); "Tile  1 x  2 with Groove" is ("tile with groove", 1, 2).
/// Only `<name> A x B`, optionally followed by "with Groove", counts: other endings ("Corner",
/// "with Pin Hole", "Round") are other shapes, and a family never mixes with another.
pub fn block_desc(desc: &str) -> Option<(String, u32, u32)> {
    let w: Vec<&str> = desc.split_whitespace().collect();
    let i = (1..w.len().saturating_sub(2)).find(|&i| w[i + 1].eq_ignore_ascii_case("x") && w[i].parse::<u32>().is_ok() && w[i + 2].parse::<u32>().is_ok())?;
    let (a, b): (u32, u32) = (w[i].parse().ok()?, w[i + 2].parse().ok()?);
    let tail = w[i + 3..].join(" ").to_lowercase();
    if a == 0 || b == 0 || !(tail.is_empty() || tail == "with groove") {
        return None;
    }
    let mut family = w[..i].join(" ").to_lowercase();
    if !tail.is_empty() {
        family = format!("{family} {tail}");
    }
    Some((family, a, b))
}

/// A plain block read from a part's geometry.
#[derive(Clone, Debug)]
pub struct Block {
    pub family: String,
    /// Studs across x and along z in the part's own frame.
    pub w: u32,
    pub l: u32,
    pub studs: bool,
    /// The body without studs (own frame).
    pub body: Aabb,
}

/// `Some` for a part whose description is "<family> A x B" and that really is an A x B block
/// with nothing but studs and anti-studs; `None` for pins, axles, slopes, odd shapes and anything missing.
pub fn block_of(g: &PartGeom) -> Option<Block> {
    if g.missing || g.body.is_none() {
        return None;
    }
    let (family, a, b) = block_desc(&g.desc)?;
    if g.conns.iter().any(|c| !matches!(c.kind, ConnKind::Stud | ConnKind::AntiStud)) {
        return None;
    }
    let body = g.body();
    let (dx, dz) = (body.max.x - body.min.x, body.max.z - body.min.z);
    let (w, l) = ((dx / STUD).round(), (dz / STUD).round());
    if w < 1.0 || l < 1.0 || (dx - w * STUD).abs() > TOL || (dz - l * STUD).abs() > TOL {
        return None;
    }
    let (w, l) = (w as u32, l as u32);
    if !(a == w && b == l || a == l && b == w) {
        return None;
    }
    let studs = g.conns.iter().filter(|c| c.kind == ConnKind::Stud).count() as u32;
    if studs != 0 && studs != w * l {
        return None;
    }
    Some(Block { family, w, l, studs: studs > 0, body })
}

type BlockKey = (String, u32, u32);
fn key(family: &str, a: u32, b: u32) -> BlockKey {
    (family.to_string(), a.min(b), a.max(b))
}

/// What a Merge of the current selection would do.
struct MergePlan {
    keep: usize,
    remove: Vec<usize>,
    name: String,
    m: Mat4,
    color: u32,
    label: String,
}

/// Rotation part of a part matrix with its axes made unit length.
fn rotation(m: &Mat4) -> Mat3 {
    Mat3::from_cols(m.x_axis.truncate().normalize_or_zero(), m.y_axis.truncate().normalize_or_zero(), m.z_axis.truncate().normalize_or_zero())
}

/// The source part matrix `S` for which `layout` (units in the part's frame) lands on `parts`,
/// one to one: same names, unit centres within 1 LDU, each part turned about its up only as
/// `turns` allows. Tried from the first part placed as each unit of its name, turned by every
/// quarter turn (Studio's PartGrid::CompareTo tries 0/90/180/270).
fn match_layout(layout: &[(String, Mat4)], parts: &[PartLine], names: &[String], centres: &HashMap<String, Vec3>, turns: Turns) -> Option<Mat4> {
    let c0 = centres[&names[0]];
    let up0 = rotation(&parts[0].m).y_axis;
    if parts.iter().any(|p| (rotation(&p.m).y_axis - up0).length() > 1e-3) {
        return None;
    }
    for (e, (en, em)) in layout.iter().enumerate() {
        if *en != names[0] {
            continue;
        }
        for q in [0.0f32, 90.0, 180.0, 270.0] {
            let s = parts[0].m * splittable::about_centre(c0, q).inverse() * em.inverse();
            let mut used = vec![false; parts.len()];
            used[0] = true;
            let mut ok = allowed(rotation(&(s * *em)).transpose() * rotation(&parts[0].m), turns);
            for (k, (kn, km)) in layout.iter().enumerate() {
                if !ok {
                    break;
                }
                if k == e {
                    continue;
                }
                let want = s * *km;
                let c = centres.get(kn).copied().unwrap_or(Vec3::ZERO);
                let at = want.transform_point3(c);
                let hit = (0..parts.len()).find(|&j| {
                    !used[j] && names[j] == *kn && (parts[j].m.transform_point3(c) - at).length() < 1.0 && allowed(rotation(&want).transpose() * rotation(&parts[j].m), turns)
                });
                match hit {
                    Some(j) => used[j] = true,
                    None => ok = false,
                }
            }
            if ok && used.iter().all(|u| *u) {
                return Some(s);
            }
        }
    }
    None
}

impl Editor {
    /// Part names by (family, smaller side, larger side) from the palette's descriptions.
    fn block_names(&mut self, k: &BlockKey) -> Vec<String> {
        let stale = self.block_index.as_ref().is_none_or(|(n, _)| *n != self.catalogue.len());
        if stale {
            let mut idx: HashMap<BlockKey, Vec<String>> = HashMap::new();
            for (name, desc, _) in &self.catalogue {
                if let Some((f, a, b)) = block_desc(desc) {
                    idx.entry(key(&f, a, b)).or_default().push(name.clone());
                }
            }
            for v in idx.values_mut() {
                v.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
            }
            self.block_index = Some((self.catalogue.len(), idx));
        }
        self.block_index.as_ref().and_then(|(_, m)| m.get(k)).cloned().unwrap_or_default()
    }

    /// A part of the same family with `w x l` studs whose body is as tall as `like`'s, from the
    /// palette. Candidates are checked against their geometry, not only their description.
    fn find_block(&mut self, like: &Block, w: u32, l: u32) -> Option<(String, Block)> {
        for name in self.block_names(&key(&like.family, w, l)) {
            let g = self.lib.part(&name);
            let Some(b) = block_of(&g) else { continue };
            let same_size = b.w * b.l == w * l && (b.w == w || b.w == l);
            let same_height = (b.body.min.y - like.body.min.y).abs() <= TOL && (b.body.max.y - like.body.max.y).abs() <= TOL;
            if same_size && same_height && b.studs == like.studs && b.family == like.family {
                return Some((name, b));
            }
        }
        None
    }

    fn selected_part_lines(&self) -> Vec<usize> {
        let mut sel: Vec<usize> = self.selection.iter().copied().filter(|l| self.doc.part(*l).is_some()).collect();
        sel.sort_unstable();
        sel.dedup();
        sel
    }

    /// Studio's Split/Merge table from the person's install, read on first use.
    fn split_table(&mut self) -> Arc<Table> {
        if self.split_table.is_none() {
            let dir = splittable::find_dir(self.lib.root.as_deref());
            self.split_table = Some(Arc::new(Table::load(dir)));
        }
        self.split_table.clone().unwrap()
    }

    /// A unit's bounding-box centre in its own frame (table cells turn about it).
    fn unit_centre(&mut self, name: &str) -> Vec3 {
        self.lib.part(name).bbox().center()
    }

    /// The units of a table row in the part's frame, if every unit is in the library and
    /// together they fill the part's box (within 8 LDU). The guard drops rows that don't match
    /// the library's part: against Studio's install 210 of 212 rows fit within 1 LDU, 66956 is
    /// 3 LDU off, and 49311's units come out upside down (its row's Offset has the opposite sign
    /// to every other multi-layer row).
    fn row_layout(&mut self, row: &Row) -> Option<Vec<(String, Mat4)>> {
        let l = self.row_layout_unchecked(row)?;
        let src = self.lib.part(&row.name);
        if src.missing {
            return None;
        }
        let mut u = Aabb::empty();
        for (n, m) in &l {
            let b = self.lib.part(n).bbox().transformed(m);
            u.add(b.min);
            u.add(b.max);
        }
        let s = src.bbox();
        let off = (u.min - s.min).abs().max((u.max - s.max).abs()).max_element();
        (off <= 8.0).then_some(l)
    }

    fn row_layout_unchecked(&mut self, row: &Row) -> Option<Vec<(String, Mat4)>> {
        let mut centres: HashMap<String, Vec3> = HashMap::new();
        for n in row.cells.iter().flatten() {
            if !centres.contains_key(n) {
                if self.lib.part(n).missing {
                    return None;
                }
                let c = self.unit_centre(n);
                centres.insert(n.clone(), c);
            }
        }
        Some(row.layout(|n| centres[n]))
    }

    /// The parts one part splits into, with their matrices: from Studio's table when it lists
    /// the part, otherwise 1 x 1 units per stud cell from the geometry.
    fn split_plan(&mut self, line: usize) -> Option<Vec<(String, Mat4)>> {
        let p = self.doc.part(line)?.clone();
        let table = self.split_table();
        if let Some(row) = table.row(&p.name) {
            if let Some(l) = self.row_layout(row) {
                if !l.is_empty() {
                    return Some(l.into_iter().map(|(n, m)| (n, p.m * m)).collect());
                }
            }
        }
        let b = block_of(&self.lib.part(&p.name))?;
        if b.w * b.l < 2 {
            return None;
        }
        let (unit, ub) = self.find_block(&b, 1, 1)?;
        let uc = ub.body.center();
        let mut out = Vec::new();
        for i in 0..b.w {
            for j in 0..b.l {
                let cx = b.body.min.x + STUD * (i as f32 + 0.5);
                let cz = b.body.min.z + STUD * (j as f32 + 0.5);
                out.push((unit.clone(), p.m * Mat4::from_translation(Vec3::new(cx - uc.x, b.body.min.y - ub.body.min.y, cz - uc.z))));
            }
        }
        Some(out)
    }

    /// Whether Split would do anything to the selection (the right-click menu greys it otherwise).
    pub fn can_split(&mut self) -> bool {
        self.selected_part_lines().into_iter().any(|l| self.split_plan(l).is_some())
    }

    /// Splits every selected block bigger than 1 x 1 into 1 x 1 parts of its kind and colour, one
    /// per stud; the new parts become the selection. Returns how many parts were split.
    pub fn split_selection(&mut self) -> usize {
        let sel = self.selected_part_lines();
        let plans: Vec<(usize, Vec<(String, Mat4)>)> = sel.iter().filter_map(|l| self.split_plan(*l).map(|p| (*l, p))).collect();
        if plans.is_empty() {
            self.status = "Split: select a part that splits (a brick, plate or tile larger than 1 x 1, or one Studio's split table lists)".into();
            return 0;
        }
        self.push_undo();
        let done: Vec<usize> = plans.iter().map(|(l, _)| *l).collect();
        let mut rest: Vec<usize> = sel.into_iter().filter(|l| !done.contains(l)).collect();
        let mut made: Vec<usize> = Vec::new();
        let (mut parts, mut units) = (0, 0);
        // From the last line to the first, so the lines still to do keep their numbers.
        for (line, units_of) in plans.into_iter().rev() {
            let (color, hidden, glue) = self.doc.part(line).map(|p| (p.color, p.hidden, p.glue)).unwrap_or((16, false, None));
            let k = units_of.len();
            self.doc.lines.remove(line);
            for (n, (unit, m)) in units_of.into_iter().enumerate() {
                self.doc.lines.insert(line + n, Line::Part(PartLine { color, m, name: unit, orig: None, hidden, glow: None, glue, play: None }));
            }
            for s in made.iter_mut().chain(rest.iter_mut()) {
                if *s > line {
                    *s += k - 1;
                }
            }
            made.extend(line..line + k);
            parts += 1;
            units += k;
        }
        made.extend(rest);
        made.sort_unstable();
        self.selection = made;
        self.status = format!("Split {parts} part(s) into {units}");
        self.changed();
        parts
    }

    /// Checks the selection can become one part and says which part and where: Studio's table
    /// first, then the geometry rules.
    fn merge_plan(&mut self) -> Result<MergePlan, String> {
        let sel = self.selected_part_lines();
        if sel.len() < 2 {
            return Err("Merge: select two or more bricks, plates or tiles".into());
        }
        if let Some(p) = self.table_merge_plan(&sel) {
            return Ok(p);
        }
        self.geometry_merge_plan(sel)
    }

    /// A table row whose split layout is exactly the selection (Studio's Merge): names and
    /// counts equal, every unit where the row puts it, each turned only as the row allows.
    fn table_merge_plan(&mut self, sel: &[usize]) -> Option<MergePlan> {
        let table = self.split_table();
        if table.rows.is_empty() {
            return None;
        }
        let parts: Vec<PartLine> = sel.iter().filter_map(|l| self.doc.part(*l).cloned()).collect();
        let names: Vec<String> = parts.iter().map(|p| splittable::norm(&p.name)).collect();
        let mut sorted = names.clone();
        sorted.sort();
        let mut centres: HashMap<String, Vec3> = HashMap::new();
        for n in &names {
            if !centres.contains_key(n) {
                let c = self.unit_centre(n);
                centres.insert(n.clone(), c);
            }
        }
        for row in table.rows.iter().filter(|r| r.can_merge) {
            let mut cells: Vec<&String> = row.cells.iter().flatten().collect();
            if cells.len() != parts.len() {
                continue;
            }
            cells.sort();
            if !cells.iter().zip(&sorted).all(|(a, b)| *a == b) {
                continue;
            }
            let Some(layout) = self.row_layout(row) else { continue };
            if self.lib.part(&row.name).missing {
                continue;
            }
            let Some(s) = match_layout(&layout, &parts, &names, &centres, row.turns) else { continue };
            // The most common colour (Studio's GetMergedColor); a 1 x 2 brick with any
            // transparent part becomes the transparent-friendly 3065.
            let mut count: Vec<(u32, usize)> = Vec::new();
            for p in &parts {
                match count.iter_mut().find(|(c, _)| *c == p.color) {
                    Some(e) => e.1 += 1,
                    None => count.push((p.color, 1)),
                }
            }
            let color = count.iter().fold((parts[0].color, 0), |b, &(c, n)| if n > b.1 { (c, n) } else { b }).0;
            let clear = parts.iter().any(|p| self.lib.colours.get(p.color).rgba[3] < 255);
            let name = if row.name == "3004.dat" && clear { "3065.dat".to_string() } else { row.name.clone() };
            let desc = self.lib.part(&name).desc.clone();
            return Some(MergePlan { keep: sel[0], remove: sel[1..].to_vec(), label: desc, name, m: s, color });
        }
        None
    }

    fn geometry_merge_plan(&mut self, sel: Vec<usize>) -> Result<MergePlan, String> {
        let mut parts = Vec::new();
        for &l in &sel {
            let p = self.doc.part(l).unwrap().clone();
            let g = self.lib.part(&p.name);
            let b = block_of(&g).ok_or_else(|| format!("Merge: {} is not a plain brick, plate or tile", g.desc))?;
            parts.push((p, b));
        }
        let like = parts[0].1.clone();
        if parts.iter().any(|(p, b)| b.family != like.family || b.studs != like.studs || p.color != parts[0].0.color) {
            return Err("Merge: the parts must be the same kind and colour".into());
        }
        // One common frame: the first part's. Every part must stand the same way up in it and be
        // turned a whole number of quarter turns about it (the original compares the up vectors).
        let f = rotation(&parts[0].0.m);
        let to_frame = Mat4::from_mat3(f.transpose());
        let mut boxes = Vec::new();
        for (p, b) in &parts {
            let rel = f.transpose() * rotation(&p.m);
            let quarter = |v: Vec3| v.to_array().iter().all(|c| c.abs() < 1e-3 || (c.abs() - 1.0).abs() < 1e-3);
            if (rel.y_axis - Vec3::Y).length() > 1e-3 || !quarter(rel.x_axis) || !quarter(rel.z_axis) {
                return Err("Merge: the parts must face the same way up".into());
            }
            boxes.push(b.body.transformed(&(to_frame * p.m)));
        }
        let mut u = Aabb::empty();
        for b in &boxes {
            u.add(b.min);
            u.add(b.max);
        }
        let (uw, ul) = (((u.max.x - u.min.x) / STUD).round() as u32, ((u.max.z - u.min.z) / STUD).round() as u32);
        if uw == 0 || ul == 0 || uw * ul > 4096 {
            return Err("Merge: the parts are not in one block".into());
        }
        let mut grid = vec![false; (uw * ul) as usize];
        for b in &boxes {
            if (b.min.y - u.min.y).abs() > TOL || (b.max.y - u.max.y).abs() > TOL {
                return Err("Merge: the parts must be at one height".into());
            }
            let cell = |v: f32| (v / STUD).round();
            let (x0, z0) = (cell(b.min.x - u.min.x), cell(b.min.z - u.min.z));
            let (x1, z1) = (cell(b.max.x - u.min.x), cell(b.max.z - u.min.z));
            let off_grid = [(b.min.x - u.min.x, x0), (b.min.z - u.min.z, z0), (b.max.x - u.min.x, x1), (b.max.z - u.min.z, z1)].iter().any(|(v, c)| (v - c * STUD).abs() > TOL);
            if off_grid {
                return Err("Merge: the parts are not on one stud grid".into());
            }
            for x in x0 as u32..x1 as u32 {
                for z in z0 as u32..z1 as u32 {
                    let at = (x * ul + z) as usize;
                    if grid[at] {
                        return Err("Merge: two of the parts overlap".into());
                    }
                    grid[at] = true;
                }
            }
        }
        if grid.iter().any(|c| !c) {
            return Err("Merge: the parts must fill one whole rectangle, with no gaps".into());
        }
        let (name, tb) = self.find_block(&like, uw, ul).ok_or_else(|| format!("Merge: there is no {} {uw} x {ul} in the parts library", like.family))?;
        let ry = if (tb.w, tb.l) == (uw, ul) { Mat4::IDENTITY } else { Mat4::from_rotation_y(FRAC_PI_2) };
        let tbb = tb.body.transformed(&ry);
        let c = u.center();
        let off = Vec3::new(c.x - tbb.center().x, u.min.y - tbb.min.y, c.z - tbb.center().z);
        Ok(MergePlan {
            keep: sel[0],
            remove: sel[1..].to_vec(),
            name,
            m: Mat4::from_mat3(f) * Mat4::from_translation(off) * ry,
            color: parts[0].0.color,
            label: format!("{uw} x {ul}"),
        })
    }

    /// Whether Merge would work on the selection (the right-click menu greys it otherwise).
    pub fn can_merge(&mut self) -> bool {
        self.merge_plan().is_ok()
    }

    /// Why Merge cannot work on the selection, or `None` when it can.
    pub fn merge_problem(&mut self) -> Option<String> {
        self.merge_plan().err()
    }

    /// Joins the selected blocks into the one part that covers them, in their colour. Returns
    /// how many parts were joined.
    pub fn merge_selection(&mut self) -> Result<usize, String> {
        let plan = match self.merge_plan() {
            Ok(p) => p,
            Err(e) => {
                self.status = e.clone();
                return Err(e);
            }
        };
        self.push_undo();
        let joined = plan.remove.len() + 1;
        // What one of them is glued to, the new part is.
        let held: Vec<usize> = plan.remove.iter().copied().filter(|l| self.doc.part(*l).is_some_and(|p| p.glue.is_some())).chain([plan.keep]).collect();
        self.doc.glue(&held);
        if let Some(Line::Part(p)) = self.doc.lines.get_mut(plan.keep) {
            p.name = plan.name.clone();
            p.m = plan.m;
            p.color = plan.color;
            p.orig = None;
            p.hidden = false;
        }
        for l in plan.remove.iter().rev() {
            self.doc.lines.remove(*l);
        }
        self.selection = vec![plan.keep];
        self.status = format!("Merged {joined} parts into {} ({})", plan.name, plan.label);
        self.changed();
        Ok(joined)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_name_their_block() {
        assert_eq!(block_desc("Brick  2 x  4"), Some(("brick".into(), 2, 4)));
        assert_eq!(block_desc("Plate  1 x  1"), Some(("plate".into(), 1, 1)));
        assert_eq!(block_desc("Technic Brick  1 x  2"), Some(("technic brick".into(), 1, 2)));
        assert_eq!(block_desc("Tile  1 x  2 with Groove"), Some(("tile with groove".into(), 1, 2)));
        assert_eq!(block_desc("Brick  2 x  2 Corner"), None);
        assert_eq!(block_desc("Plate  2 x  2 with Pin Hole"), None);
        assert_eq!(block_desc("Plate  1 x  2 with Handle"), None);
        assert_eq!(block_desc("2 x 4"), None);
    }
}
