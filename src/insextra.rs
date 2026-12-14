//! The Instruction Maker's Insert menu items that need the parts library: Size Guide (a part at
//! its real size), Color Guide (a page's colours) and Flip. Window-free: the page designer and
//! the MCP tools both come here.

use crate::editor::Editor;
use crate::ins::{self, GuideShape, ItemKind, SlotKind};

/// What a size guide can show (Studio: tiles, bars and Technic axles; BrickCraft also beams,
/// liftarms, pins, plates and bricks), by the part's name.
fn guide_shape(desc: &str) -> Option<GuideShape> {
    let d = desc.to_lowercase();
    let words: Vec<&str> = d.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |w: &str| words.contains(&w);
    if has("beam") || has("liftarm") {
        Some(GuideShape::Beam)
    } else if has("axle") || has("pin") || has("bar") {
        Some(GuideShape::Rod)
    } else if has("tile") || has("plate") || has("brick") {
        Some(GuideShape::Block)
    } else {
        None
    }
}

impl Editor {
    /// The flat steps a page shows.
    fn page_steps(&mut self, page: usize) -> Result<Vec<usize>, String> {
        let pages = self.pages();
        let p = pages.get(page).ok_or_else(|| format!("there is no page {}", page + 1))?;
        Ok(p.slots.iter().filter_map(|s| if let SlotKind::Step(Some(k)) = s.kind { Some(k) } else { None }).collect())
    }

    /// Parts on a page that a size guide can show: (part, colour, description), each once.
    pub fn size_guide_candidates(&mut self, page: usize) -> Result<Vec<(String, u32, String)>, String> {
        let steps = ins::flat_steps(&self.doc);
        let mut out: Vec<(String, u32, String)> = Vec::new();
        for k in self.page_steps(page)? {
            for (name, colour, _) in &steps[k].parts {
                let desc = self.lib.description(name);
                if guide_shape(&desc).is_some() && self.size_guide_item(name, *colour).is_some() && !out.iter().any(|o| o.0 == *name && o.1 == *colour) {
                    out.push((name.clone(), *colour, desc));
                }
            }
        }
        Ok(out)
    }

    /// A size guide for a part: its length and thickness from its shape, at 1:1 (0.4 mm per LDU).
    pub fn size_guide_item(&mut self, part: &str, colour: u32) -> Option<ItemKind> {
        let desc = self.lib.description(part);
        let shape = guide_shape(&desc)?;
        let g = self.lib.part(part);
        let b = g.body();
        if b.is_empty() {
            return None;
        }
        let d = b.max - b.min;
        let mut dims = [d.x, d.y, d.z];
        dims.sort_by(f32::total_cmp);
        let len_ldu = dims[2];
        if len_ldu < 30.0 {
            return None;
        }
        // A block is seen from the side: its height, unless it stands upright.
        let thick_ldu = match shape {
            GuideShape::Block if d.y < len_ldu - 0.5 => d.y,
            _ => dims[1],
        };
        let studs = (len_ldu / 20.0).round().max(1.0) as u32;
        let straight = !["bent", "triangle", "frame", "x 3 x", "thin 1 x 2 - axle"].iter().any(|w| desc.to_lowercase().contains(w));
        let holes = if shape == GuideShape::Beam && straight { studs } else { 0 };
        let c = self.lib.colours.get(colour).rgba;
        Some(ItemKind::SizeGuide { part: part.to_string(), label: studs.to_string(), len: len_ldu * 0.4, thick: (thick_ldu * 0.4).max(1.5), shape, holes, color: [c[0], c[1], c[2]] })
    }

    /// Insert > Size Guide: a part on the page drawn at 1:1, at the content's bottom right
    /// (above the guides already there). Without `part`, the first one the page has.
    pub fn add_size_guide(&mut self, page: usize, part: Option<(&str, u32)>) -> Result<String, String> {
        let (name, colour) = match part {
            Some((n, c)) => (n.to_string(), c),
            None => {
                let c = self.size_guide_candidates(page)?;
                let first = c.first().ok_or("no parts on this page can have a size guide (axles, beams, pins, bars, tiles, plates or bricks at least 2 studs long)")?;
                (first.0.clone(), first.1)
            }
        };
        let kind = self.size_guide_item(&name, colour).ok_or_else(|| format!("{name} can't have a size guide"))?;
        let ItemKind::SizeGuide { len, thick, .. } = &kind else { unreachable!() };
        let [w, h] = ins::size_guide_size(*len, *thick);
        let c = self.ins.setup().content();
        let below = self.pages().get(page).map(|p| p.items.iter().filter(|i| matches!(i.kind, ItemKind::SizeGuide { .. })).map(|i| i.rect[3] + 2.0).sum::<f32>()).unwrap_or(0.0);
        let r = [c[0] + c[2] - w, c[1] + c[3] - h - below, w, h];
        self.layout(|ins, n| ins.add_item(n, page, kind, r))
    }

    /// Insert > Color Guide: the colours of the page's parts (the whole model's on a page with
    /// no steps), at the content's bottom left.
    pub fn add_color_guide(&mut self, page: usize) -> Result<String, String> {
        let steps = ins::flat_steps(&self.doc);
        let on = self.page_steps(page)?;
        let mut codes: Vec<u32> = if on.is_empty() { self.instances.iter().map(|i| i.color).collect() } else { on.iter().flat_map(|k| steps[*k].parts.iter().map(|p| p.1)).collect() };
        codes.sort();
        codes.dedup();
        if codes.is_empty() {
            return Err("this page has no parts".into());
        }
        let colours: Vec<([u8; 3], String)> = codes.iter().map(|c| {
            let v = self.lib.colours.get(*c).rgba;
            ([v[0], v[1], v[2]], self.lib.colours.name(*c))
        }).collect();
        let c = self.ins.setup().content();
        let rows = colours.len().min(8);
        let cols = colours.len().div_ceil(8);
        let (w, h) = (cols as f32 * 36.0 + 4.0, rows as f32 * 6.0 + 4.0);
        let r = [c[0], c[1] + c[3] - h, w, h];
        self.layout(|ins, n| ins.add_item(n, page, ItemKind::ColorGuide { colours }, r))
    }

    /// Insert > Flip: the "turn the model over" sign, at the content's top right.
    pub fn add_flip(&mut self, page: usize) -> Result<String, String> {
        let c = self.ins.setup().content();
        let r = [c[0] + c[2] - 24.0, c[1], 22.0, 22.0];
        self.layout(|ins, n| ins.add_item(n, page, ItemKind::Flip, r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A step's camera is kept in its layout and read back (page 3 holds step 1 by default).
    #[test]
    fn step_view_kept() {
        let mut ins = ins::Ins::default();
        let v = ins::StepView { yaw: -40.0, pitch: 20.0, zoom: 1.5 };
        ins.set_step_view(2, 2, 0, Some(v)).unwrap();
        assert_eq!(ins.pages(2)[2].slots[0].view, Some(v));
        ins.set_step_view(2, 2, 0, None).unwrap();
        assert_eq!(ins.pages(2)[2].slots[0].view, None);
    }

    #[test]
    fn size_guide_kinds_by_name() {
        assert_eq!(guide_shape("Technic Axle  6"), Some(GuideShape::Rod));
        assert_eq!(guide_shape("Technic Beam  7"), Some(GuideShape::Beam));
        assert_eq!(guide_shape("Tile  1 x  4"), Some(GuideShape::Block));
        assert_eq!(guide_shape("Bar  4L"), Some(GuideShape::Rod));
        assert_eq!(guide_shape("Technic Gear 24 Tooth"), None);
        assert_eq!(guide_shape("Barrel"), None);
    }
}
