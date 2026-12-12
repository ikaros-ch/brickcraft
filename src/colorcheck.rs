//! Color Validator: which parts in the model aren't made in the colour they have, from the
//! person's Studio install, read at runtime (nothing is copied):
//! `<Studio>/data/elementInfoList.json` (every LEGO element: BrickLink item and colour),
//! `StudioPartDefinition2.txt` (LDraw file -> BrickLink item) and `StudioColorDefinition.txt`
//! (BrickLink colour -> LDraw colour, with Studio's colour category and colour group).

use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Default)]
pub struct Avail {
    /// BrickLink item -> LDraw colours it is made in.
    by_item: HashMap<String, HashSet<u32>>,
    /// LDraw file name (lower case) -> BrickLink item.
    item_of: HashMap<String, String>,
    /// LDraw colour -> (Studio's category such as "Solid Colors", colour group index).
    pub colour_info: HashMap<u32, (String, i32)>,
}

impl Avail {
    pub fn load(data: Option<&Path>) -> Avail {
        let Some(d) = data else { return Avail::default() };
        let read = |f: &str| std::fs::read_to_string(d.join(f)).unwrap_or_default();
        Avail::parse(&read("StudioColorDefinition.txt"), &read("StudioPartDefinition2.txt"), &read("elementInfoList.json"))
    }

    pub fn parse(colours: &str, parts: &str, elements: &str) -> Avail {
        let mut a = Avail::default();
        let mut bl_to_ldraw: HashMap<String, u32> = HashMap::new();
        for line in colours.lines().skip(1) {
            let c: Vec<&str> = line.split('\t').collect();
            if c.len() < 12 {
                continue;
            }
            let Ok(ld) = c[2].trim().parse::<u32>() else { continue };
            if !c[1].trim().is_empty() {
                bl_to_ldraw.entry(c[1].trim().to_string()).or_insert(ld);
            }
            a.colour_info.entry(ld).or_insert((c[10].trim().to_string(), c[11].trim().parse().unwrap_or(-1)));
        }
        for line in parts.lines().skip(1) {
            let c: Vec<&str> = line.split('\t').collect();
            if c.len() > 4 && !c[2].trim().is_empty() && !c[4].trim().is_empty() {
                a.item_of.entry(c[4].trim().to_lowercase()).or_insert_with(|| c[2].trim().to_string());
            }
        }
        if let Ok(serde_json::Value::Array(rows)) = serde_json::from_str::<serde_json::Value>(elements) {
            for r in rows {
                let (Some(item), Some(col)) = (r.get("blItemNo").and_then(|v| v.as_str()), r.get("blColorCode").and_then(|v| v.as_str())) else { continue };
                if let Some(&ld) = bl_to_ldraw.get(col) {
                    a.by_item.entry(item.to_string()).or_default().insert(ld);
                }
            }
        }
        a
    }

    /// The LDraw colours a part is made in, when Studio's list knows the part.
    pub fn colours(&self, part: &str) -> Option<&HashSet<u32>> {
        let n = part.to_lowercase();
        let n = if n.ends_with(".dat") { n } else { format!("{n}.dat") };
        self.item_of.get(&n).and_then(|i| self.by_item.get(i))
    }

    pub fn is_loaded(&self) -> bool {
        !self.by_item.is_empty()
    }
}

/// Parts of one kind in one colour that LEGO doesn't make, with colours it does.
#[derive(Clone, Debug)]
pub struct Problem {
    pub part: String,
    pub colour: u32,
    pub lines: Vec<usize>,
    /// Colours the part is made in, nearest to its colour first.
    pub suggestions: Vec<u32>,
}

impl crate::editor::Editor {
    pub fn colour_avail(&mut self) -> std::sync::Arc<Avail> {
        let root = self.lib.root.clone();
        self.colour_avail.get_or_insert_with(|| std::sync::Arc::new(Avail::load(crate::clutch::studio_data_dir(root.as_deref()).as_deref()))).clone()
    }

    /// The colours every given part is made in (None when no part is known).
    pub fn made_in(&mut self, parts: &[String]) -> Option<HashSet<u32>> {
        let a = self.colour_avail();
        let mut out: Option<HashSet<u32>> = None;
        for p in parts {
            if let Some(c) = a.colours(p) {
                out = Some(match out {
                    Some(o) => o.intersection(c).copied().collect(),
                    None => c.clone(),
                });
            }
        }
        out
    }

    /// Color Validator over the current submodel's parts: the problems, and how many parts
    /// couldn't be checked (custom parts, or parts Studio's list doesn't have).
    pub fn colour_problems(&mut self) -> (Vec<Problem>, usize) {
        let a = self.colour_avail();
        let sm = self.sm();
        let mut groups: HashMap<(String, u32), Vec<usize>> = HashMap::new();
        let mut unknown = 0;
        for (line, _) in self.doc.parts_with_steps(&sm) {
            let Some(p) = self.doc.part(line) else { continue };
            match a.colours(&p.name) {
                Some(c) if !c.contains(&p.color) => groups.entry((p.name.to_lowercase(), p.color)).or_default().push(line),
                Some(_) => {}
                None => unknown += 1,
            }
        }
        let rgb = |ed: &Self, c: u32| {
            let v = ed.lib.colours.get(c).rgba;
            [v[0] as f32, v[1] as f32, v[2] as f32]
        };
        let mut out: Vec<Problem> = groups
            .into_iter()
            .map(|((part, colour), lines)| {
                let here = rgb(self, colour);
                let mut s: Vec<u32> = a.colours(&part).map(|c| c.iter().copied().collect()).unwrap_or_default();
                s.sort_by(|x, y| {
                    let d = |c: u32| rgb(self, c).iter().zip(here).map(|(p, q)| (p - q) * (p - q)).sum::<f32>();
                    d(*x).total_cmp(&d(*y)).then(x.cmp(y))
                });
                s.truncate(6);
                Problem { part, colour, lines, suggestions: s }
            })
            .collect();
        out.sort_by(|x, y| x.lines[0].cmp(&y.lines[0]));
        (out, unknown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_elements_by_ldraw_colour() {
        let colours = "h\n11\t11\t0\t26\tBlack\tBlack\tBlack\tBlack\t#04121C\t1\tSolid Colors\t-1\to\t\t\n5\t5\t4\t21\tRed\tRed\tRed\tRed\t#C91A09\t1\tSolid Colors\t3\to\t\t\n";
        let parts = "h\n264\t264\t3001\t264\t3001.dat\t3001\tBrick 2 x 4\to\t13\t1\t1\tFalse\t\tFalse\t5001\t\n";
        let elements = r#"[{"blItemNo":"3001","blColorCode":"11"},{"blItemNo":"3001","blColorCode":"99"}]"#;
        let a = Avail::parse(colours, parts, elements);
        assert_eq!(a.colours("3001.dat").map(|c| c.iter().copied().collect::<Vec<_>>()), Some(vec![0]));
        assert!(a.colours("3001").is_some());
        assert!(a.colours("9999.dat").is_none());
        assert_eq!(a.colour_info.get(&4), Some(&("Solid Colors".to_string(), 3)));
    }

    /// With Studio installed: a 2 x 4 brick is made in red and black.
    #[test]
    fn studio_install_availability() {
        let Some(d) = crate::clutch::studio_data_dir(None) else { return };
        let a = Avail::load(Some(&d));
        let c = a.colours("3001.dat").expect("3001 is listed");
        assert!(c.contains(&4) && c.contains(&0));
    }
}
