//! Set palettes without Studio: a LEGO set's parts, from Rebrickable's free database downloads
//! (its set list, inventories, inventory parts and colours, about 15 MB, kept for 30 days in
//! BrickCraft's folder), or the parts of a model file. Each is written in the palette format
//! Studio uses into BrickCraft's own `Palettes` folder, and the palette list shows them with
//! Studio's set palettes.

use crate::ldraw::{collect_instances, ColourTable, Document};
use crate::studiopal::Item;
use std::collections::BTreeMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};

const BASE: &str = "https://cdn.rebrickable.com/media/downloads/";
const FILES: [&str; 7] = ["sets", "inventories", "inventory_parts", "colors", "inventory_minifigs", "inventory_sets", "part_relationships"];
const KEEP_DAYS: u64 = 30;

fn root() -> PathBuf {
    crate::data_dir().unwrap_or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("BrickCraft"))
}

/// BrickCraft's own palettes.
pub fn dir() -> PathBuf {
    root().join("Palettes")
}

fn cache() -> PathBuf {
    root().join("Rebrickable")
}

/// Downloads Rebrickable's files that are missing or older than 30 days.
pub fn ensure_downloaded(say: &dyn Fn(String)) -> Result<PathBuf, String> {
    let d = cache();
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    for f in FILES {
        let path = d.join(format!("{f}.csv.gz"));
        let fresh = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() < KEEP_DAYS * 86400);
        if fresh {
            continue;
        }
        say(format!("Downloading Rebrickable's {f} list…"));
        let tmp = d.join(format!("{f}.csv.gz.part"));
        let mut c = std::process::Command::new("curl");
        c.args(["-sSfL", "--max-time", "600", "-A", "BrickCraft", "-o"]).arg(&tmp).arg(format!("{BASE}{f}.csv.gz"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000);
        }
        let out = c.stdin(std::process::Stdio::null()).output().map_err(|e| format!("couldn't start curl: {e}"))?;
        if !out.status.success() {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("the download from rebrickable.com failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    }
    Ok(d)
}

/// The lines of a gzipped CSV, header left out.
fn rows(path: &Path) -> Result<impl Iterator<Item = String>, String> {
    let f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(std::io::BufReader::new(flate2::read::GzDecoder::new(f)).lines().skip(1).map_while(Result::ok))
}

/// A CSV line's fields (quoted fields may hold commas and doubled quotes).
fn fields(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted, mut chars) = (Vec::new(), String::new(), false, line.chars().peekable());
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// A set's number as Rebrickable writes it: "45300" becomes "45300-1".
pub fn set_number(q: &str) -> String {
    let q = q.trim();
    if q.contains('-') { q.to_string() } else { format!("{q}-1") }
}

/// One set's parts: (Rebrickable part number, Rebrickable colour, how many), spares left out.
pub struct SetParts {
    pub number: String,
    pub name: String,
    pub parts: Vec<(String, i64, u32)>,
    /// Rebrickable colour number → its name.
    pub colours: BTreeMap<i64, String>,
    /// A part's plain or other-mould version (lower case), for parts LDraw spells differently.
    pub parent: BTreeMap<String, String>,
}

/// Looks the set up in the downloaded files: its own parts, the parts of its minifigures and of
/// any sets packed in it, each times how many there are.
pub fn find_set(cache: &Path, query: &str) -> Result<SetParts, String> {
    use std::collections::HashMap;
    let number = set_number(query);
    let mut name = None;
    for l in rows(&cache.join("sets.csv.gz"))? {
        let f = fields(&l);
        if f.first().is_some_and(|n| n.eq_ignore_ascii_case(&number)) {
            name = f.get(1).cloned();
            break;
        }
    }
    let name = name.ok_or_else(|| format!("Rebrickable has no set {number}"))?;
    // The newest inventory of every set and minifigure.
    let mut latest: HashMap<String, (u32, String)> = HashMap::new();
    for l in rows(&cache.join("inventories.csv.gz"))? {
        let f = fields(&l);
        if let (Some(id), Some(v), Some(n)) = (f.first(), f.get(1).and_then(|v| v.parse::<u32>().ok()), f.get(2)) {
            let e = latest.entry(n.to_lowercase()).or_insert((0, String::new()));
            if v >= e.0 {
                *e = (v, id.clone());
            }
        }
    }
    let id_of = |n: &str| latest.get(&n.to_lowercase()).map(|e| e.1.clone());
    let top = id_of(&number).ok_or_else(|| format!("Rebrickable has no part list for {number}"))?;
    // Inventories inside inventories (minifigures, sets in a box): inventory → [(number, count)].
    let mut inner: HashMap<String, Vec<(String, u32)>> = HashMap::new();
    for file in ["inventory_minifigs.csv.gz", "inventory_sets.csv.gz"] {
        for l in rows(&cache.join(file))? {
            let f = fields(&l);
            if let (Some(inv), Some(n), Some(q)) = (f.first(), f.get(1), f.get(2).and_then(|q| q.parse().ok())) {
                inner.entry(inv.clone()).or_default().push((n.clone(), q));
            }
        }
    }
    let mut times: HashMap<String, u32> = HashMap::new();
    let mut todo = vec![(top, 1u32, 0)];
    while let Some((id, k, depth)) = todo.pop() {
        *times.entry(id.clone()).or_default() += k;
        if depth < 4 {
            for (n, q) in inner.get(&id).into_iter().flatten() {
                if let Some(sub) = id_of(n) {
                    todo.push((sub, k * q, depth + 1));
                }
            }
        }
    }
    let mut sum: BTreeMap<(String, i64), u32> = BTreeMap::new();
    for l in rows(&cache.join("inventory_parts.csv.gz"))? {
        let Some(k) = l.split(',').next().and_then(|id| times.get(id)) else { continue };
        let f = fields(&l);
        if f.get(4).is_some_and(|s| s.eq_ignore_ascii_case("true") || s == "t") {
            continue;
        }
        let (Some(part), Some(colour), Some(qty)) = (f.get(1), f.get(2).and_then(|c| c.parse().ok()), f.get(3).and_then(|q| q.parse::<u32>().ok())) else { continue };
        *sum.entry((part.clone(), colour)).or_default() += qty * k;
    }
    if sum.is_empty() {
        return Err(format!("{number} has no parts listed"));
    }
    let mut colours = BTreeMap::new();
    for l in rows(&cache.join("colors.csv.gz"))? {
        let f = fields(&l);
        if let (Some(id), Some(n)) = (f.first().and_then(|i| i.parse().ok()), f.get(1)) {
            colours.insert(id, n.clone());
        }
    }
    // A printed part's plain one and a part's other moulds, for parts LDraw spells differently.
    let mut parent = BTreeMap::new();
    for l in rows(&cache.join("part_relationships.csv.gz"))? {
        let f = fields(&l);
        if let (Some(rel), Some(child), Some(par)) = (f.first(), f.get(1), f.get(2)) {
            if rel == "P" || rel == "M" || rel == "A" {
                parent.entry(child.to_lowercase()).or_insert_with(|| par.to_lowercase());
            }
        }
    }
    Ok(SetParts { number, name, parts: sum.into_iter().map(|((p, c), q)| (p, c, q)).collect(), colours, parent })
}

/// LDraw's colour for a Rebrickable one: the LDraw colour with the same name (Rebrickable's
/// numbers mostly come from LDraw's, but not all), else the same number. "Any colour" is 16.
fn ldraw_colour(table: &ColourTable, rb: i64, name: Option<&String>) -> u32 {
    if rb < 0 || rb == 9999 {
        return 16;
    }
    name.and_then(|n| table.code_by_name(n)).unwrap_or(rb as u32)
}
/// A palette file in Studio's format: the name, how many tiles, `-1`, then per tile its part,
/// name and, when it has them, colour and count.
pub fn palette_text(name: &str, items: &[Item]) -> String {
    let mut s = format!("~*{name}\n{}\n-1\n", items.len());
    for it in items {
        s += &format!("0 {}\n1 {}\n", it.part, it.desc);
        s.extend(it.colour.map(|c| format!("2 {c}\n")));
        s.extend(it.qty.map(|q| format!("4 {q}\n")));
    }
    s
}

/// The file a palette is kept in: its name, without what Windows doesn't allow.
pub fn file_name(name: &str) -> String {
    name.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect::<String>().trim().to_string()
}

/// Writes palette `name` into BrickCraft's palette folder; returns its file.
pub fn write_palette(name: &str, text: &str) -> Result<PathBuf, String> {
    let path = dir().join(file_name(name));
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(path)
}

impl crate::editor::Editor {
    /// Writes a set's palette from Rebrickable's lists; returns (palette name, kinds of part,
    /// how many of them the parts library doesn't have).
    pub fn set_palette_from(&mut self, s: &SetParts) -> Result<(String, usize, usize), String> {
        let name = format!("{} {}", s.number, s.name);
        let mut items = Vec::new();
        let mut missing = 0;
        for (part, colour, qty) in &s.parts {
            let file = self.ldraw_file(part, &s.parent);
            if self.lib.part(&file).missing {
                missing += 1;
            }
            let desc = self.lib.description(&file);
            items.push(Item { part: file, desc, colour: Some(ldraw_colour(&self.lib.colours, *colour, s.colours.get(colour))), qty: Some(*qty) });
        }
        write_palette(&name, &palette_text(&name, &items))?;
        self.studio_palettes = None;
        Ok((name, items.len(), missing))
    }

    /// The LDraw file for a Rebrickable part: its own name, the same with a mould letter (3709 is
    /// 3709b), or its plain / other-mould version; its own name when none is in the library.
    fn ldraw_file(&mut self, part: &str, parent: &BTreeMap<String, String>) -> String {
        let mut name = part.to_lowercase();
        for _ in 0..3 {
            for suffix in ["", "b", "a", "c", "d"] {
                let f = format!("{name}{suffix}.dat");
                if !self.lib.part(&f).missing {
                    return f;
                }
            }
            match parent.get(&name) {
                Some(p) => name = p.clone(),
                None => break,
            }
        }
        format!("{}.dat", part.to_lowercase())
    }

    /// Downloads (when needed) and adds a set palette: MCP's add_set_palette, and the window.
    pub fn add_set_palette(&mut self, query: &str) -> Result<(String, usize, usize), String> {
        let cache = ensure_downloaded(&|_| {})?;
        let s = find_set(&cache, query)?;
        self.set_palette_from(&s)
    }

    /// A palette of every part (in its colour, with how many) in a model file (.io, .ldr, .mpd).
    pub fn palette_from_model(&mut self, path: &Path) -> Result<(String, usize), String> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let (doc, custom) = if ext == "io" {
            let io = crate::iofile::IoFile::read(path)?;
            (Document::parse(io.get(io.primary_ldraw().ok_or("the file has no model inside")?).unwrap()), io.custom_parts())
        } else {
            crate::roundtrip::parse_ldraw(&std::fs::read(path).map_err(|e| e.to_string())?)
        };
        for (k, v) in custom {
            self.lib.custom.entry(k).or_insert(v);
        }
        let subs = doc.submodels();
        let mut sum: BTreeMap<(String, u32), u32> = BTreeMap::new();
        for i in collect_instances(&doc, &subs[0]) {
            *sum.entry((i.name.to_lowercase(), i.color)).or_default() += 1;
        }
        if sum.is_empty() {
            return Err(format!("{} has no parts", path.display()));
        }
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Model".into());
        let items: Vec<Item> = sum.into_iter().map(|((p, c), q)| Item { desc: self.lib.description(&p), part: p, colour: Some(c), qty: Some(q) }).collect();
        write_palette(&name, &palette_text(&name, &items))?;
        self.studio_palettes = None;
        Ok((name, items.len()))
    }
}

impl crate::App {
    /// File > Add Set Palette (and the palette list's "+ Add Set Palette…"): a set by its number,
    /// downloaded in the background, or a model file's parts.
    pub fn set_palette_window(&mut self, ctx: &eframe::egui::Context) {
        use eframe::egui;
        let Some((mut query, mut job)) = self.set_prompt.take() else { return };
        let finished = job.as_ref().and_then(|j| j.lock().unwrap().1.take());
        if let Some(r) = finished {
            job = None;
            match r.and_then(|s| self.ed.set_palette_from(&s)) {
                Ok((name, n, missing)) => {
                    self.status = if missing == 0 { format!("Added the palette {name}: {n} kinds of part") } else { format!("Added the palette {name}: {n} kinds of part, {missing} of them not in the parts library") };
                    self.pal.name = name;
                    self.pal.cat = None;
                    return;
                }
                Err(e) => self.status = e,
            }
        }
        let (mut open, mut go, mut from_model) = (true, false, false);
        egui::Window::new("Add Set Palette").open(&mut open).collapsible(false).resizable(true).default_width(380.0).show(ctx, |ui| {
            ui.label(crate::i18n::t("A LEGO set's parts as a palette, by the set's number (for example 45300 for the WeDo 2.0 Core Set)."));
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Set number"));
                let r = ui.add(egui::TextEdit::singleline(&mut query).desired_width(120.0));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                go = (ui.add_enabled(job.is_none() && !query.trim().is_empty(), egui::Button::new(crate::i18n::t("Add"))).clicked() || enter) && job.is_none() && !query.trim().is_empty();
            });
            if let Some(j) = &job {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(j.lock().unwrap().0.clone());
                });
            }
            ui.small("Part lists come from Rebrickable's free database downloads (about 15 MB the first time, then kept for 30 days). Spare parts and minifigures are left out.");
            ui.separator();
            from_model = ui.button(crate::i18n::t("From a model file…")).on_hover_text("Every part of an .io, .ldr or .mpd model, in its colour, with how many").clicked();
        });
        if go {
            let j = std::sync::Arc::new(std::sync::Mutex::new(("Looking up the set…".to_string(), None)));
            let (jj, q, ctx2) = (j.clone(), query.clone(), ctx.clone());
            std::thread::spawn(move || {
                let say = |t: String| {
                    jj.lock().unwrap().0 = t;
                    ctx2.request_repaint();
                };
                let r = ensure_downloaded(&say).and_then(|c| {
                    say("Finding the set's parts…".into());
                    find_set(&c, &q)
                });
                jj.lock().unwrap().1 = Some(r);
                ctx2.request_repaint();
            });
            job = Some(j);
        }
        if from_model {
            if let Some(p) = rfd::FileDialog::new().add_filter("Model", &["io", "ldr", "mpd"]).pick_file() {
                match self.ed.palette_from_model(&p) {
                    Ok((name, n)) => {
                        self.status = format!("Added the palette {name}: {n} kinds of part");
                        self.pal.name = name;
                        self.pal.cat = None;
                        return;
                    }
                    Err(e) => self.status = e,
                }
            }
        }
        if open {
            self.set_prompt = Some((query, job));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_fields_and_set_numbers() {
        assert_eq!(fields(r#"10179-1,"Millennium Falcon, UCS ""Ultimate""",2007"#), vec!["10179-1", r#"Millennium Falcon, UCS "Ultimate""#, "2007"]);
        assert_eq!(set_number(" 45300 "), "45300-1");
        assert_eq!(set_number("9686-2"), "9686-2");
        let text = palette_text("1-1 Test", &[Item { part: "3001.dat".into(), desc: "Brick 2 x 4".into(), colour: Some(4), qty: Some(2) }]);
        let (name, items) = crate::studiopal::parse_palette(&text);
        assert_eq!((name.as_str(), items[0].part.as_str(), items[0].colour, items[0].qty), ("1-1 Test", "3001.dat", Some(4), Some(2)));
    }
}
