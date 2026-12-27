//! Studio's part palette, read at runtime from the person's install (nothing is copied):
//! categories from `<Studio>/data/StudioPartDefinition2.txt` and `CategoryIndex.txt`
//! (Shapes = its "XP" main/sub categories, BL Categories = BrickLink's), and the palettes from
//! `%LOCALAPPDATA%/Stud.io` (Contest/palettes, Buckets/Folders) and `<Studio>/data/newparts.txt`.
//!
//! Palette file: a header line (`~*Name`, `~+Name`, `- Name`), a count, `-1`, then records of
//! `0 <file.dat>`, `1 <description>`, `2 <LDraw colour>`, `4 <quantity>`, each starting at `0`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Where one part sits in Studio's catalogue.
#[derive(Clone, Debug, Default)]
pub struct PartInfo {
    pub desc: String,
    /// Shapes tab: main category, its order, sub category (may be empty), its order.
    pub shape: String,
    pub shape_order: i32,
    pub sub: String,
    pub sub_order: i32,
    /// BL Categories tab: the BrickLink category and its order.
    pub bl: String,
    pub bl_order: i32,
}

/// Studio's categories by LDraw file name (lower case, e.g. "3001.dat").
#[derive(Default)]
pub struct Catalog {
    pub parts: HashMap<String, PartInfo>,
}

/// Studio's text sometimes has non-breaking spaces and the "fi" ligature in names.
fn clean(s: &str) -> String {
    s.replace('\u{fb01}', "fi").split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Catalog {
    pub fn load(data: Option<&Path>) -> Catalog {
        let Some(d) = data else { return Catalog::default() };
        let (Ok(defs), Ok(index)) = (std::fs::read_to_string(d.join("StudioPartDefinition2.txt")), std::fs::read_to_string(d.join("CategoryIndex.txt"))) else {
            return Catalog::default();
        };
        Catalog::parse(&defs, &index)
    }

    pub fn parse(defs: &str, index: &str) -> Catalog {
        let num = |s: &str| s.trim().parse::<i32>().ok();
        let (mut main, mut sub, mut bl): (HashMap<i32, String>, HashMap<i32, String>, HashMap<(i32, i32), (String, i32)>) = Default::default();
        for line in index.lines().skip(1) {
            let c: Vec<&str> = line.split('\t').collect();
            if c.len() < 11 {
                continue;
            }
            if let (Some(i), n) = (num(c[7]), clean(c[2])) {
                if !n.is_empty() {
                    main.entry(i).or_insert(n);
                }
            }
            if let (Some(i), n) = (num(c[8]), clean(c[3])) {
                if !n.is_empty() {
                    sub.entry(i).or_insert(n);
                }
            }
            if let (Some(i), Some(s)) = (num(c[4]), num(c[5])) {
                bl.insert((i, s), (clean(c[0]), num(c[10]).unwrap_or(i * 100 + s)));
            }
        }
        let mut parts = HashMap::new();
        for line in defs.lines().skip(1) {
            let c: Vec<&str> = line.split('\t').collect();
            if c.len() < 16 || c[4].is_empty() {
                continue;
            }
            let (bi, bs) = (num(c[8]).unwrap_or(0), num(c[9]).unwrap_or(0));
            let xi = num(c[14]).filter(|i| *i > 0);
            // Rows with no category at all ("fromldraw" stand-ins) say nothing; the part keeps
            // its LDraw category (3023.dat has only such a row; 3068b.dat has one before its real one).
            if bi <= 0 && xi.is_none() {
                continue;
            }
            let (bl_name, bl_order) = bl.get(&(bi, bs)).or_else(|| bl.get(&(bi, 0))).or_else(|| bl.get(&(bi, -1))).cloned().unwrap_or(("Other".into(), i32::MAX));
            let xs = num(c[15]);
            let shape = xi.and_then(|i| main.get(&i)).cloned().unwrap_or_else(|| bl_name.clone());
            let sub_name = xs.and_then(|i| sub.get(&i)).cloned().unwrap_or_default();
            parts.entry(c[4].to_lowercase()).or_insert(PartInfo {
                desc: clean(c[6]),
                shape,
                shape_order: xi.unwrap_or(i32::MAX),
                sub: if sub_name.is_empty() { String::new() } else { sub_name },
                sub_order: xs.unwrap_or(0),
                bl: bl_name,
                bl_order,
            });
        }
        Catalog { parts }
    }

    pub fn get(&self, name: &str) -> Option<&PartInfo> {
        self.parts.get(&name.to_lowercase())
    }
}

/// One tile of a palette: a part, and for set and contest palettes its colour and count.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub part: String,
    pub desc: String,
    pub colour: Option<u32>,
    pub qty: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Studio's New Parts list.
    New,
    /// Contest palettes (Stud.io/Contest/palettes).
    Contest,
    /// Set palettes the person made (Stud.io/Buckets/Folders).
    Set,
}

#[derive(Clone, Debug)]
pub struct Palette {
    pub name: String,
    pub kind: Kind,
    pub items: Vec<Item>,
    pub file: PathBuf,
}

/// Reads one palette file: its name (from the header) and its tiles.
pub fn parse_palette(text: &str) -> (String, Vec<Item>) {
    let mut lines = text.lines().map(str::trim);
    let name = lines.next().unwrap_or("").trim_start_matches(['~', '*', '+', '-']).trim().to_string();
    let mut items: Vec<Item> = Vec::new();
    for l in lines {
        let (tag, rest) = l.split_once(' ').unwrap_or((l, ""));
        match tag {
            "0" if rest.to_lowercase().ends_with(".dat") => items.push(Item { part: rest.to_string(), desc: String::new(), colour: None, qty: None }),
            "1" => {
                if let Some(it) = items.last_mut() {
                    it.desc = clean(rest);
                }
            }
            "2" => {
                if let Some(it) = items.last_mut() {
                    it.colour = rest.trim().parse().ok();
                }
            }
            "4" => {
                if let Some(it) = items.last_mut() {
                    it.qty = rest.trim().parse().ok();
                }
            }
            _ => {}
        }
    }
    (name, items)
}

fn read_dir_palettes(dir: &Path, kind: Kind) -> Vec<Palette> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|p| {
            // Studio lists a palette by its file name ("BDP Assembly Palette" holds "BDP Sub-assembly Palette").
            let (_, items) = parse_palette(&std::fs::read_to_string(&p).ok()?);
            Some(Palette { name: p.file_name()?.to_string_lossy().into_owned(), kind, items, file: p })
        })
        .collect()
}

/// Studio's palettes on this computer: New Parts, then contest palettes, then set palettes.
pub fn load_palettes(data: Option<&Path>, studio_user: Option<&Path>) -> Vec<Palette> {
    let mut out = Vec::new();
    if let Some((file, t)) = data.map(|d| d.join("newparts.txt")).and_then(|f| std::fs::read_to_string(&f).ok().map(|t| (f, t))) {
        let (_, items) = parse_palette(&t);
        if !items.is_empty() {
            out.push(Palette { name: "New Parts".into(), kind: Kind::New, items, file });
        }
    }
    if let Some(u) = studio_user {
        out.extend(read_dir_palettes(&u.join("Contest").join("palettes"), Kind::Contest));
        out.extend(read_dir_palettes(&u.join("Buckets").join("Folders"), Kind::Set));
    }
    out
}

/// `%LOCALAPPDATA%/Stud.io`, when it is there.
pub fn studio_user_dir() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var("LOCALAPPDATA").ok()?).join("Stud.io");
    d.is_dir().then_some(d)
}

/// One heading of the palette grid ("Brick (12)") with its sub categories and tiles.
#[derive(Clone, Debug)]
pub struct Group {
    pub name: String,
    pub order: i32,
    /// Sub categories in order: name, tile count, Studio's order.
    pub subs: Vec<(String, usize, i32)>,
    /// The tiles, each with its sub category (empty when it has none).
    pub items: Vec<(Item, String)>,
}

/// The palettes the dropdown lists that aren't Studio files.
pub const MAIN: &str = "Main";
pub const CUSTOM: &str = "Custom Parts";
pub const FOLDER: &str = "Folder: ";

impl crate::editor::Editor {
    /// Studio's categories, read from the install on first use (empty without one).
    pub fn studio_catalog(&mut self) -> std::sync::Arc<Catalog> {
        let root = self.lib.root.clone();
        self.studio_cat.get_or_insert_with(|| std::sync::Arc::new(Catalog::load(crate::clutch::studio_data_dir(root.as_deref()).as_deref()))).clone()
    }

    fn studio_palette_list(&mut self) -> &Vec<Palette> {
        let root = self.lib.root.clone();
        self.studio_palettes.get_or_insert_with(|| {
            let mut v = load_palettes(crate::clutch::studio_data_dir(root.as_deref()).as_deref(), studio_user_dir().as_deref());
            // BrickCraft's own set palettes (Rebrickable downloads, palettes from models), then the
            // bundles', after Studio's. Of two with the same name the first is listed.
            for d in std::iter::once(crate::sets::dir()).chain(crate::bundle::palette_dirs()) {
                let have: Vec<String> = v.iter().map(|p| p.name.to_lowercase()).collect();
                v.extend(read_dir_palettes(&d, Kind::Set).into_iter().filter(|p| !have.contains(&p.name.to_lowercase())));
            }
            v
        })
    }

    /// Set palettes and palette folders, by their names in the dropdown, as files: what each is
    /// called and what is in it.
    pub fn palette_files(&mut self, names: &[String]) -> Result<Vec<(String, Vec<u8>)>, String> {
        let mut one = |name: &String| {
            if let Some(p) = self.studio_palette_list().iter().find(|p| p.name.eq_ignore_ascii_case(name)) {
                return Ok((p.name.clone(), std::fs::read(&p.file).map_err(|e| format!("{}: {e}", p.file.display()))?));
            }
            let folder = name.strip_prefix(FOLDER).unwrap_or(name);
            let folder = self.palette_folders.iter().find(|f| f.0.eq_ignore_ascii_case(folder)).ok_or_else(|| format!("there is no set palette or palette folder {name}"))?.0.clone();
            let items = self.palette_items(&format!("{FOLDER}{folder}"))?;
            Ok((crate::sets::file_name(&folder), crate::sets::palette_text(&folder, &items).into_bytes()))
        };
        names.iter().map(&mut one).collect()
    }

    /// The palette dropdown, in Studio's order: Main, New Parts, Custom Parts, contest
    /// palettes, set palettes, then BrickCraft's own palette folders. Each with its section
    /// (0 built in, 1 contest, 2 set, 3 folder); the dropdown draws a line between sections.
    pub fn palette_names(&mut self) -> Vec<(String, u8)> {
        let studio: Vec<(String, Kind)> = self.studio_palette_list().iter().map(|p| (p.name.clone(), p.kind)).collect();
        let of = |k: Kind, s: u8| studio.iter().filter(move |p| p.1 == k).map(move |p| (p.0.clone(), s));
        let mut out = vec![(MAIN.to_string(), 0)];
        out.extend(of(Kind::New, 0));
        out.push((CUSTOM.to_string(), 0));
        out.extend(of(Kind::Contest, 1));
        out.extend(of(Kind::Set, 2));
        out.extend(self.palette_folders.iter().map(|f| (format!("{FOLDER}{}", f.0), 3)));
        out
    }

    /// Where custom parts stand outside of a palette file: by part, the palette whose name is their sub category, which
    /// of those it is, and their place in it. Only palettes made of nothing but custom parts count; the first has a part.
    fn custom_places(&mut self, palette: &str) -> HashMap<String, (String, i32, usize)> {
        let own: std::collections::HashSet<String> = self.catalogue.iter().filter(|e| e.2 == CUSTOM_GROUP).map(|e| e.0.to_lowercase()).collect();
        let list = self.studio_palette_list();
        let mut out = HashMap::new();
        if list.iter().any(|p| p.name.eq_ignore_ascii_case(palette)) {
            return out;
        }
        let all_own = |p: &&Palette| p.kind == Kind::Set && !p.items.is_empty() && p.items.iter().all(|i| own.contains(&i.part.to_lowercase()));
        for (k, p) in list.iter().filter(all_own).enumerate() {
            for (n, i) in p.items.iter().enumerate() {
                out.entry(i.part.to_lowercase()).or_insert_with(|| (p.name.clone(), k as i32, n));
            }
        }
        out
    }

    /// The tiles of one palette, with Studio's part names where it has them.
    pub fn palette_items(&mut self, name: &str) -> Result<Vec<Item>, String> {
        self.ensure_catalogue(true);
        let plain = |part: &String, desc: &String| Item { part: part.clone(), desc: desc.clone(), colour: None, qty: None };
        let mut items = if name.eq_ignore_ascii_case(MAIN) {
            self.catalogue.iter().map(|e| plain(&e.0, &e.1)).collect()
        } else if name.eq_ignore_ascii_case(CUSTOM) {
            self.designer.entries.iter().chain(&self.custom_entries).map(|e| plain(&e.0, &e.1)).collect()
        } else if let Some(f) = name.strip_prefix(FOLDER).and_then(|f| self.palette_folders.iter().find(|x| x.0.eq_ignore_ascii_case(f))).cloned() {
            f.1.iter().map(|n| plain(n, &String::new())).collect()
        } else {
            self.studio_palette_list().iter().find(|p| p.name.eq_ignore_ascii_case(name)).map(|p| p.items.clone()).ok_or_else(|| format!("there is no palette {name}"))?
        };
        let cat = self.studio_catalog();
        for it in &mut items {
            if let Some(p) = cat.get(&it.part) {
                it.desc = p.desc.clone();
            } else if it.desc.is_empty() {
                it.desc = self.lib.description(&it.part);
            }
        }
        Ok(items)
    }

    /// The tiles of palette `palette` grouped under Studio's headings: its Shapes categories, or BrickLink's (`bl`).
    /// Parts Studio doesn't list keep the palette's own category ("Custom", "Other"...). Under each heading they are
    /// sorted by name and size (`Place`). Custom parts are not: a palette file keeps them as somebody arranged them, and
    /// elsewhere they stand under the names of the palettes made of nothing else, arranged as there.
    pub fn group_palette(&mut self, palette: &str, items: &[Item], bl: bool) -> Vec<Group> {
        let cat = self.studio_catalog();
        let arranged = self.custom_places(palette);
        let own: HashMap<String, &str> = self.catalogue.iter().map(|e| (e.0.to_lowercase(), e.2.as_str())).collect();
        let mut groups: Vec<Group> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        for it in items {
            let (name, order, sub, sub_order) = match cat.get(&it.part) {
                Some(p) if bl => (p.bl.clone(), p.bl_order, String::new(), 0),
                Some(p) => (p.shape.clone(), p.shape_order, p.sub.clone(), p.sub_order),
                None => (own.get(&it.part.to_lowercase()).map(|s| s.to_string()).unwrap_or_else(|| "Other".into()), i32::MAX, String::new(), 0),
            };
            // Custom parts first, like the original's own parts.
            let order = if name == "Custom" || name == "Brick Creator" { i32::MIN } else { order };
            let k = *at.entry(name.clone()).or_insert_with(|| {
                groups.push(Group { name: name.clone(), order, subs: Vec::new(), items: Vec::new() });
                groups.len() - 1
            });
            let g = &mut groups[k];
            g.order = g.order.min(order);
            let (sub, sub_order) = match arranged.get(&it.part.to_lowercase()).filter(|_| name == CUSTOM_GROUP) {
                Some((s, nth, _)) => (s.clone(), *nth),
                None => (sub, sub_order),
            };
            if !sub.is_empty() {
                match g.subs.iter_mut().find(|s| s.0 == sub) {
                    Some(s) => s.1 += 1,
                    None => g.subs.push((sub.clone(), 1, sub_order)),
                }
            }
            g.items.push((it.clone(), sub));
        }
        // Gears get a heading of their own near the top (they stay in their own category too):
        // spur gears, bevels, worms, racks and differentials, sorted by tooth count.
        let gears: Vec<(Item, String)> = items.iter().filter(|it| is_gear_part(&it.desc)).map(|it| (it.clone(), String::new())).collect();
        if !gears.is_empty() {
            groups.push(Group { name: GEARS.to_string(), order: i32::MIN + 1, subs: Vec::new(), items: gears });
        }
        let file = self.studio_palette_list().iter().any(|p| p.name.eq_ignore_ascii_case(palette));
        for g in &mut groups {
            g.subs.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
            if g.name == CUSTOM_GROUP && file {
                continue;
            }
            // What has no sub category comes after those that do.
            let nth = |sub: &str| g.subs.iter().position(|s| s.0 == sub).unwrap_or(usize::MAX);
            g.items.sort_by_cached_key(|(it, sub)| {
                let at = arranged.get(&it.part.to_lowercase()).filter(|_| g.name == CUSTOM_GROUP).map_or(0, |a| a.2);
                (nth(sub), at, Place::of(it, if sub.is_empty() { &g.name } else { sub }))
            });
        }
        groups.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.name.cmp(&b.name)));
        groups
    }
}

/// The palette heading that gathers every gear, and the one of the custom parts.
pub const GEARS: &str = "Gears";
const CUSTOM_GROUP: &str = "Custom";

/// One word of a part's name, in the order they sort in: numbers by their value and before words ("Brick 1 x 2", "Brick
/// 1 x 10", "Brick Arch"), and "Modified" after the plain shapes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Word {
    /// In thousandths.
    Number(u64),
    Text(String),
    Modified,
}

fn words(name: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let s: Vec<char> = name.to_lowercase().replace('×', " x ").chars().collect();
    let number = |i: &mut usize| {
        let from = *i;
        while *i < s.len() && (s[*i].is_ascii_digit() || s[*i] == '.' && s.get(*i + 1).is_some_and(char::is_ascii_digit)) {
            *i += 1;
        }
        s[from..*i].iter().collect::<String>().parse::<f64>().unwrap_or(0.0)
    };
    let mut i = 0;
    while i < s.len() {
        if s[i].is_ascii_digit() {
            let mut n = number(&mut i);
            // 2/3 is less than one, and 1 1/3 more.
            if s.get(i) == Some(&'/') && s.get(i + 1).is_some_and(char::is_ascii_digit) {
                i += 1;
                n /= number(&mut i).max(1.0);
            }
            out.push(Word::Number((n * 1000.0).round() as u64));
        } else if s[i].is_alphabetic() {
            let from = i;
            while i < s.len() && s[i].is_alphabetic() {
                i += 1;
            }
            let w: String = s[from..i].iter().collect();
            out.push(if w == "modified" { Word::Modified } else { Word::Text(w) });
        } else {
            i += 1;
        }
    }
    out
}

/// Whether a part is a printed or stickered copy of a plain one, by its number (3005p01, 3005pb001) or its name.
fn is_printed(part: &str, desc: &str) -> bool {
    let stem = part.to_lowercase();
    let after = stem.trim_end_matches(".dat").trim_start_matches('x').trim_start_matches(|c: char| c.is_ascii_digit());
    let after = after.strip_prefix(|c: char| c.is_ascii_lowercase() && c != 'p').unwrap_or(after);
    let numbered = stem.starts_with(|c: char| c == 'x' || c.is_ascii_digit()) && after.strip_prefix('p').is_some_and(|p| p.len() > 1 && p.chars().all(|c| c.is_ascii_alphanumeric()));
    numbered || desc.to_lowercase().split(|c: char| !c.is_alphabetic()).any(|w| matches!(w, "pattern" | "print" | "printed" | "sticker"))
}

/// Where a part stands among the others under its heading: the plain ones of that kind first, by name and size; then what
/// else is there, the printed ones, and the big bricks for small children.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    big: bool,
    printed: bool,
    other: bool,
    teeth: u32,
    name: Vec<Word>,
    part: String,
    colour: Option<u32>,
}

impl Place {
    fn of(it: &Item, heading: &str) -> Place {
        let name = words(it.desc.trim_start_matches(['=', '~', '_', '|', ' ']));
        let first = |of: &[&str]| matches!(name.first(), Some(Word::Text(w)) if of.contains(&w.as_str()));
        let gears = heading == GEARS;
        let kind = if gears { words("Technic Gear") } else { words(heading) };
        Place {
            big: first(&["duplo", "quatro", "primo", "scala", "fabuland", "znap", "modulex", "clikits", "mursten"]),
            printed: is_printed(&it.part, &it.desc),
            other: !name.starts_with(&kind),
            teeth: if gears { crate::ldraw::gear_teeth(&it.desc).unwrap_or(999) as u32 } else { 0 },
            name,
            part: it.part.to_lowercase(),
            colour: it.colour,
        }
    }
}

/// Whether a part is a gear of some kind (by its name).
pub fn is_gear_part(desc: &str) -> bool {
    let d = desc.to_lowercase();
    (d.contains("gear") && !d.contains("landing gear") && !d.contains("gearbox")) || d.contains("worm") || d.contains("differential")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gears_are_recognised() {
        assert!(is_gear_part("Technic Gear 24 Tooth"));
        assert!(is_gear_part("Technic Gear Worm Screw, Long"));
        assert!(is_gear_part("Technic Gear Rack 1 x 4"));
        assert!(!is_gear_part("Brick 2 x 4"));
        assert!(!is_gear_part("Aircraft Landing Gear"));
    }

    #[test]
    fn reads_palette_and_categories() {
        let (name, items) = parse_palette("~*45300-1 WeDo 2.0 Core Set\r\n0\r\n-1\r\n0 2458.dat\r\n1 Brick, Modified 1 x 2 with Pin\r\n2 71\r\n4 4\r\n0 3001.dat\r\n1 Brick 2 x 4\r\n");
        assert_eq!(name, "45300-1 WeDo 2.0 Core Set");
        assert_eq!(items[0], Item { part: "2458.dat".into(), desc: "Brick, Modified 1 x 2 with Pin".into(), colour: Some(71), qty: Some(4) });
        assert_eq!((items[1].colour, items[1].qty), (None, None));

        let index = "h\nBrick\u{a0}\t\t\t\t13\t0\t\t\t\t\t1300\nBrick\u{a0}\tBrick\tBrick\u{a0}\t\t13\t1\t1\t5001\t\t300\t1301\nBrick, Round\u{a0}\tRound Brick\tBrick, Round\tBrick, Round\t13\t5\t2\t5002\t5002\t510\t1305\n";
        let defs = "h\n264\t264\t3001\t264\t3001.dat\t3001\tBrick 2 x 4\to\t13\t1\t1\tFalse\t\tFalse\t5001\t\n444\t444\t3062\t444\t3062b.dat\t3062\tBrick, Round  1 x 1\to\t13\t5\t2\tFalse\t\tFalse\t5002\t5002\n";
        let c = Catalog::parse(defs, index);
        let b = c.get("3001.DAT").unwrap();
        assert_eq!((b.shape.as_str(), b.sub.as_str(), b.bl.as_str(), b.shape_order), ("Brick", "", "Brick", 5001));
        let r = c.get("3062b.dat").unwrap();
        assert_eq!((r.shape.as_str(), r.sub.as_str(), r.desc.as_str(), r.bl_order), ("Brick, Round", "Brick, Round", "Brick, Round 1 x 1", 1305));
    }

    /// What a bundle brings is in the dropdown with Studio's set palettes.
    #[test]
    fn a_bundles_palettes_are_listed() {
        let mut ed = crate::editor::Editor::new(crate::ldraw::Library::new(None), None, crate::creator::Creator::new(None, None));
        let name = "Robotic test palette";
        assert!(ed.palette_names().contains(&(name.to_string(), 2)));
        let tiles = ed.palette_items(name).unwrap();
        assert_eq!((tiles.len(), tiles[1].part.as_str(), tiles[1].colour, tiles[1].qty), (2, "3001.dat", Some(4), Some(10)));
    }

    fn sorted(heading: &str, names: &[&str]) -> Vec<String> {
        let mut v: Vec<Item> = names.iter().map(|n| n.split_once(" = ").unwrap()).map(|(p, d)| Item { part: format!("{p}.dat"), desc: d.into(), colour: None, qty: None }).collect();
        v.sort_by_cached_key(|it| Place::of(it, heading));
        v.into_iter().map(|it| it.part.trim_end_matches(".dat").to_string()).collect()
    }

    /// Small before large by number, not by letter; plain before printed; the heading's own kind before strangers; and
    /// the big bricks for small children last.
    #[test]
    fn parts_are_sorted_by_kind_and_size() {
        let bricks = ["3437 = Duplo Brick  2 x  2", "3005pb001 = Brick 1 x 1 with Blue Number 0 Pattern", "3006 = Brick 2 x 10", "3001 = Brick 2 x  4", "3004 = Brick  1 x  2", "3007 = Brick 2 x 8", "3005 = Brick 1 x 1", "30145 = Brick 2 x 2 x 3", "3003 = Brick 2 x 2", "88 = Car Brick Holder"];
        assert_eq!(sorted("Brick", &bricks), ["3005", "3004", "3003", "30145", "3001", "3007", "3006", "88", "3005pb001", "3437"]);
        let beams = ["32525 = Technic, Liftarm Thick 1 x 11", "32140 = Technic, Liftarm, Modified Bent Thick L-Shape 2 x 4", "32523 = Technic, Liftarm Thick 1 x 3", "32316 = Technic, Liftarm Thick 1 x 5", "32449 = Technic, Liftarm Thin 1 x 4"];
        assert_eq!(sorted("Technic, Liftarm", &beams), ["32523", "32316", "32525", "32449", "32140"]);
        let slopes = ["a = Slope 30 1 x 1 x 2/3", "b = Slope 45 2 x 1", "c = Slope 30 1 x 2 x 2/3", "d = Slope 30 1 x 1 x 1 1/3"];
        assert_eq!(sorted("Slope", &slopes), ["a", "d", "c", "b"]);
        let gears = ["a = Plate, Round 2 x 2 Gear 6 Tooth", "b = Technic, Gear 40 Tooth", "c = Technic, Gear 8 Tooth", "d = Technic Gear 16 Tooth", "e = Technic, Gear Rack 1 x 4", "f = Duplo Axle 5 with Gear 8 Tooth"];
        assert_eq!(sorted(GEARS, &gears), ["c", "d", "b", "e", "a", "f"]);
    }

    #[test]
    fn printed_parts_are_told_from_plain_ones() {
        for (part, desc) in [("3005p01.dat", "Brick 1 x 1"), ("3626bpb0123.dat", "Minifigure, Head"), ("973pta.dat", "Torso"), ("1.dat", "Tile 1 x 1 with Clock Pattern"), ("2.dat", "Tile 1 x 2 (Sticker)")] {
            assert!(is_printed(part, desc), "{part}");
        }
        for (part, desc) in [("3005.dat", "Brick 1 x 1"), ("3626b.dat", "Minifigure, Head Plain"), ("32316.dat", "Technic Beam 5"), ("pump.dat", "Air Pump"), ("54696c01.dat", "Motor"), ("x346.dat", "Hose")] {
            assert!(!is_printed(part, desc), "{part}");
        }
    }

    /// A palette file keeps its custom parts as they were arranged, and sorts the rest.
    #[test]
    fn a_palette_is_sorted_but_its_custom_parts_stay_as_arranged() {
        let mut ed = crate::editor::Editor::new(crate::ldraw::Library::new(None), None, crate::creator::Creator::new(None, None));
        let own = |p: &str, d: &str| (p.to_string(), d.to_string(), CUSTOM_GROUP.to_string());
        ed.catalogue = vec![own("a.dat", "Zebra"), own("b.dat", "Antenna"), own("c.dat", "Motor 10"), own("d.dat", "Motor 9")];
        ed.studio_cat = Some(std::sync::Arc::new(Catalog::default()));
        let tile = |p: &str, d: &str| Item { part: p.into(), desc: d.into(), colour: None, qty: None };
        let set = Palette { name: "Animals".into(), kind: Kind::Set, items: vec![tile("a.dat", ""), tile("b.dat", "")], file: PathBuf::new() };
        let mixed = Palette { name: "Mixed".into(), kind: Kind::Set, items: vec![tile("c.dat", ""), tile("3001.dat", "")], file: PathBuf::new() };
        ed.studio_palettes = Some(vec![mixed, set]);
        let all: Vec<Item> = ed.catalogue.iter().map(|e| tile(&e.0, &e.1)).collect();
        let order = |g: &[Group]| g[0].items.iter().map(|(i, s)| format!("{}{s}", i.part)).collect::<Vec<_>>();
        // The palette of custom parts gives its name and its order; the one with a LEGO brick in it does not.
        assert_eq!(order(&ed.group_palette(MAIN, &all, false)), ["a.datAnimals", "b.datAnimals", "d.dat", "c.dat"]);
        assert_eq!(order(&ed.group_palette("Animals", &all[..2], false)), ["a.dat", "b.dat"]);
        assert_eq!(order(&ed.group_palette("Mixed", &[all[2].clone(), all[3].clone()], false)), ["c.dat", "d.dat"]);
    }

    /// The person's Studio install, when there is one: every Studio part gets a named category.
    #[test]
    fn studio_install_categories() {
        let Some(d) = crate::clutch::studio_data_dir(None) else { return };
        let c = Catalog::load(Some(&d));
        assert!(c.parts.len() > 10000);
        assert_eq!(c.get("3001.dat").map(|p| p.shape.as_str()), Some("Brick"));
        assert_eq!(c.get("3062b.dat").map(|p| p.shape.as_str()), Some("Brick, Round"));
        // A placeholder row before the real one, and a part with only a placeholder.
        assert_eq!(c.get("3068b.dat").map(|p| p.shape.as_str()), Some("Tile"));
        assert!(c.get("3023.dat").is_none());
        assert!(c.parts.values().all(|p| !p.shape.chars().next().is_some_and(|ch| ch.is_ascii_digit())));
    }
}
