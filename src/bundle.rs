//! `.brick` bundles: a zip with a set of parts and what BrickCraft has to know about them
//! (docs/bundles.md has the format).
//!
//! Its parts go into the person's custom parts folder, where Studio finds them too. The rest (names,
//! sockets, kinds of cable, palettes) stays in `bundles/<id>/` beside BrickCraft's settings, with a
//! list of the files that were put there, so a bundle can be updated or removed without touching
//! anything else.
//! The person's own sockets and cables are kept the same way, in `bundles/mine/`.

use crate::flex::{hash, FlexDef};
use eframe::egui;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::mpsc;
use std::time::SystemTime;

/// The bundle folder of the person's own sockets and cables.
pub const MINE: &str = "mine";
/// BrickCraft's own list of bundles, and the copy built in for when GitHub can't be reached.
const LIST: &str = "https://raw.githubusercontent.com/ikaros-ch/brickcraft/main/BUNDLES.md";
const LIST_HERE: &str = include_str!("../BUNDLES.md");

/// The folders that go into the custom parts folder, and what may be in them.
const PARTS: [(&str, &str); 4] = [("parts", "dat"), ("p", "dat"), ("connectivity", "conn"), ("collider", "col")];
const MAX_FILE: u64 = 256 << 20;
const MAX_ALL: u64 = 2 << 30;
const MAX_FILES: usize = 50_000;

/// Counts what came and went, so an open window or a running assistant takes it in.
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// What a bundle's bundle.json says.
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub about: String,
    pub page: String,
}

impl Info {
    fn read(v: &Value) -> Result<Info, String> {
        let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
        let newer = |what: String| format!("it was made for a newer BrickCraft ({what}). Use Help > Check for Updates, then install it again");
        match v.get("format").and_then(Value::as_u64) {
            Some(1) => {}
            Some(n) => return Err(newer(format!("bundle format {n}"))),
            None => return Err("its bundle.json has no \"format\": 1".into()),
        }
        let i = Info { id: text("id"), name: text("name"), version: text("version"), author: text("author"), about: text("about"), page: text("page") };
        if !good_id(&i.id) || i.id == MINE {
            return Err(format!("{:?} can't be a bundle's id: small letters (a-z), digits and - only, 40 at most, and not \"mine\"", i.id));
        }
        if i.name.is_empty() || i.version.is_empty() {
            return Err("its bundle.json needs a name and a version".into());
        }
        if crate::update::newer(&text("brickcraft"), &crate::update::shown()) {
            return Err(newer(format!("{} or later; this is {}", text("brickcraft"), crate::update::shown())));
        }
        Ok(i)
    }
}

fn good_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && !id.starts_with('-') && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Whether Windows can have a file of this name, and it stays inside the folder it is put in.
fn safe(name: &str) -> bool {
    name.split('/').all(|p| {
        let stem = p.split('.').next().unwrap_or("").trim().to_lowercase();
        let device = ["con", "prn", "aux", "nul"].contains(&stem.as_str()) || stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && stem.ends_with(|c: char| c.is_ascii_digit());
        !p.is_empty() && p.len() <= 150 && !p.starts_with(' ') && !p.ends_with(['.', ' ']) && !device && !p.chars().any(|c| c.is_control() || "<>:\"|?*\\".contains(c))
    })
}

/// Whether a file of a bundle goes into the custom parts folder (true) or into BrickCraft's own
/// folder for the bundle (false); None: BrickCraft has no use for it.
fn place(name: &str) -> Option<bool> {
    let ext = name.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase());
    let (top, rest) = name.split_once('/').unwrap_or(("", name));
    if PARTS.iter().any(|(d, e)| *d == top && *e == ext) && rest.matches('/').count() <= 2 {
        return Some(true);
    }
    let own = match top {
        "" => name == "bundle.json" || ext == "txt" || ext == "md" || name == "LICENSE",
        "flexible" => !rest.contains('/') && (ext == "json" || ext == "dat"),
        // Named as the palette, with no ending, like Studio's.
        "palettes" => !rest.contains('/'),
        _ => false,
    };
    own.then_some(false)
}

enum Source {
    Zip(Box<zip::ZipArchive<std::fs::File>>),
    Folder(Vec<PathBuf>),
}

/// A `.brick` file, or a folder to make one from, opened and checked.
pub struct Package {
    pub info: Info,
    src: Source,
    /// The files BrickCraft uses, by their name in the bundle, and where they are in the source.
    files: BTreeMap<String, usize>,
    /// What it doesn't know and leaves out.
    pub left_out: Vec<String>,
}

impl Package {
    pub fn open(path: &Path) -> Result<Package, String> {
        let mut names: Vec<String> = Vec::new();
        let src = if path.is_dir() {
            let mut found = Vec::new();
            let mut dirs = vec![path.to_path_buf()];
            while let Some(d) = dirs.pop() {
                for e in std::fs::read_dir(&d).map_err(|e| format!("couldn't read {}: {e}", d.display()))?.flatten() {
                    let p = e.path();
                    if e.file_name().to_string_lossy().starts_with('.') {
                        continue;
                    }
                    if p.is_dir() {
                        dirs.push(p);
                    } else if let Ok(rel) = p.strip_prefix(path) {
                        names.push(rel.to_string_lossy().to_string());
                        found.push(p.clone());
                    }
                }
            }
            Source::Folder(found)
        } else {
            let f = std::fs::File::open(path).map_err(|e| format!("couldn't open {}: {e}", path.display()))?;
            let mut za = zip::ZipArchive::new(f).map_err(|e| format!("it is not a .brick file (a zip): {e}"))?;
            let mut all = 0u64;
            for i in 0..za.len().min(MAX_FILES + 1) {
                let e = za.by_index(i).map_err(|e| e.to_string())?;
                all = all.saturating_add(e.size());
                names.push(e.name().map_err(|e| e.to_string())?.to_string());
            }
            if all > MAX_ALL {
                return Err("it unpacks to more than 2 GB".into());
            }
            Source::Zip(Box::new(za))
        };
        if names.len() > MAX_FILES {
            return Err(format!("it has more than {MAX_FILES} files"));
        }
        names.iter_mut().for_each(|n| *n = n.replace('\\', "/"));
        // Zipping a folder often puts everything under that folder's name.
        let top = names.iter().filter(|n| n.as_str() == "bundle.json" || n.ends_with("/bundle.json") && n.matches('/').count() == 1).min_by_key(|n| n.len());
        let top = top.ok_or("it has no bundle.json, so it isn't a BrickCraft bundle")?.trim_end_matches("bundle.json").to_string();
        let mut p = Package { info: Info::default(), src, files: BTreeMap::new(), left_out: Vec::new() };
        let mut seen = HashSet::new();
        for (i, n) in names.iter().enumerate() {
            let Some(n) = n.strip_prefix(&top).filter(|n| !n.ends_with('/') && !n.split('/').any(|p| p.starts_with('.') && p.trim_matches('.') != "")) else { continue };
            if !safe(n) {
                return Err(format!("it has a file whose name isn't allowed: {n:?}"));
            }
            let n = n.split_once('/').map_or(n.to_string(), |(d, r)| format!("{}/{r}", d.to_lowercase()));
            if !seen.insert(n.to_lowercase()) {
                return Err(format!("it has {n} twice"));
            }
            match place(&n) {
                Some(_) => drop(p.files.insert(n, i)),
                None => p.left_out.push(n),
            }
        }
        p.check()?;
        Ok(p)
    }

    fn bytes(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let i = *self.files.get(name).ok_or_else(|| format!("{name} is missing"))?;
        let mut b = Vec::new();
        let r = match &mut self.src {
            Source::Folder(at) => std::fs::File::open(&at[i]).and_then(|f| f.take(MAX_FILE + 1).read_to_end(&mut b)),
            Source::Zip(z) => z.by_index(i).map_err(|e| format!("{name}: {e}"))?.take(MAX_FILE + 1).read_to_end(&mut b),
        };
        r.map_err(|e| format!("{name}: {e}"))?;
        if b.len() as u64 > MAX_FILE {
            return Err(format!("{name} is bigger than {} MB", MAX_FILE >> 20));
        }
        Ok(b)
    }

    fn names(&self, folder: &str, ext: &str) -> Vec<String> {
        self.files.keys().filter(|n| n.starts_with(folder) && n.to_lowercase().ends_with(ext)).cloned().collect()
    }

    pub fn parts(&self) -> usize {
        self.names("parts/", ".dat").len()
    }

    /// How many parts and palettes it has, in words.
    fn count(&self) -> String {
        let n = self.names("palettes/", "").len();
        format!("{} parts{}", self.parts(), if n > 0 { format!(", {n} palettes") } else { String::new() })
    }

    /// Everything that can be wrong with it is found here, before a file is written.
    fn check(&mut self) -> Result<(), String> {
        let b = self.bytes("bundle.json")?;
        let v: Value = serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)).map_err(|e| format!("its bundle.json can't be read: {e}"))?;
        self.info = Info::read(&v)?;
        if self.files.contains_key("part-extras.txt") {
            let t = String::from_utf8_lossy(&self.bytes("part-extras.txt")?).to_string();
            // In a .brick, a kind of line this BrickCraft doesn't know comes from a newer one and is
            // skipped; in a folder a bundle is made from, it is a slip.
            let making = matches!(self.src, Source::Folder(_));
            let known = |l: &str| matches!(l.split_whitespace().next(), Some("name" | "conn" | "color" | "plug" | "lamp"));
            if let Some(l) = crate::ldraw::read_extras(&t, None).iter().find(|l| making || known(l)) {
                return Err(format!("its part-extras.txt has a line BrickCraft can't read: {l}"));
            }
        }
        self.kinds()?;
        for n in self.names("palettes/", "") {
            if std::str::from_utf8(&self.bytes(&n)?).map_or(true, |t| crate::studiopal::parse_palette(t).1.is_empty()) {
                return Err(format!("its {n} isn't a palette: no part is listed in it"));
            }
        }
        for n in self.names("connectivity/", ".conn") {
            if crate::ldraw::conns_for_io(&self.bytes(&n)?) {
                return Err(format!("its {n} was taken from an .io file. Stud.io's custom parts folder needs the older layout, and Stud.io stops responding with this one"));
            }
        }
        Ok(())
    }

    fn kinds(&mut self) -> Result<Vec<FlexDef>, String> {
        let mut plugs = HashMap::new();
        for n in self.names("flexible/", ".dat") {
            plugs.insert(n["flexible/".len()..].to_lowercase(), String::from_utf8_lossy(&self.bytes(&n)?).to_string());
        }
        let mut out = Vec::new();
        for n in self.names("flexible/", ".json") {
            let id = n["flexible/".len()..n.len() - ".json".len()].to_string();
            let v: Value = serde_json::from_slice(&self.bytes(&n)?).map_err(|e| format!("its {n} can't be read: {e}"))?;
            out.push(FlexDef::read(&id, &v, &|f| plugs.get(&f.to_lowercase()).cloned()).map_err(|e| format!("its {n}: {e}"))?);
        }
        Ok(out)
    }
}

/// A file a bundle put into the custom parts folder: its content then, and what was there before:
/// "" nothing, "=" the very same file, else the name it is kept under in `replaced/`.
#[derive(Clone, Debug, PartialEq)]
struct Put {
    hash: u64,
    before: String,
}

/// The files a bundle put into the custom parts folder (`installed.json` in its own folder).
#[derive(Default)]
struct Record {
    root: PathBuf,
    files: BTreeMap<String, Put>,
}

impl Record {
    fn read(own: &Path) -> Option<Record> {
        let v: Value = serde_json::from_slice(&std::fs::read(own.join("installed.json")).ok()?).ok()?;
        let files = v["files"].as_object()?.iter().filter_map(|(n, p)| Some((n.clone(), Put { hash: u64::from_str_radix(p[0].as_str()?, 16).ok()?, before: p[1].as_str()?.to_string() })));
        // The file is only a list; what it names still has to lie inside the folder.
        Some(Record { root: PathBuf::from(v["parts_folder"].as_str()?), files: files.filter(|(n, p)| safe(n) && place(n) == Some(true) && (p.before.is_empty() || safe(&p.before))).collect() })
    }

    fn write(&self, own: &Path) -> Result<(), String> {
        let files: serde_json::Map<String, Value> = self.files.iter().map(|(n, p)| (n.clone(), json!([format!("{:016x}", p.hash), p.before]))).collect();
        put(&own.join("installed.json"), &serde_json::to_vec_pretty(&json!({ "parts_folder": self.root.to_string_lossy(), "files": files })).unwrap_or_default())
    }

    /// Puts back what was there before `name` came, unless the file was changed since or another
    /// bundle has it too.
    fn undo(&self, own: &Path, name: &str) -> Result<(), String> {
        let (at, p) = (self.root.join(name), &self.files[name]);
        for other in std::fs::read_dir(own.parent().unwrap_or(own)).into_iter().flatten().flatten().map(|e| e.path()).filter(|d| d != own) {
            if let Some(mut r) = Record::read(&other).filter(|r| r.root == self.root && r.files.contains_key(name)) {
                if let Some(q) = r.files.get_mut(name).filter(|q| q.before == "=" && p.before.is_empty()) {
                    q.before.clear();
                    r.write(&other)?;
                }
                return Ok(());
            }
        }
        if p.before == "=" || std::fs::read(&at).map(|b| hash(&b)).ok() != Some(p.hash) {
            return Ok(());
        }
        let kept = own.join("replaced").join(&p.before);
        let r = if p.before.is_empty() { std::fs::remove_file(&at) } else { std::fs::read(&kept).and_then(|b| std::fs::write(&at, b)).and_then(|_| std::fs::remove_file(&kept)) };
        r.map_err(|e| format!("couldn't put {} back as it was: {e}", at.display()))
    }
}

/// Writes a file whole or not at all.
pub fn put(at: &Path, b: &[u8]) -> Result<(), String> {
    let tmp = at.with_extension("brick-tmp");
    let r = std::fs::create_dir_all(at.parent().unwrap_or(at)).and_then(|_| std::fs::write(&tmp, b)).and_then(|_| std::fs::rename(&tmp, at));
    r.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("couldn't write {}: {e}", at.display())
    })
}

/// Keeps a file that is about to be replaced; returns the name it has in `replaced/`.
fn keep(own: &Path, name: &str, b: &[u8]) -> Result<String, String> {
    for n in 1..10_000 {
        let as_ = if n == 1 { name.to_string() } else { format!("{name}.{n}") };
        let at = own.join("replaced").join(&as_);
        std::fs::create_dir_all(at.parent().unwrap_or(own)).map_err(|e| e.to_string())?;
        match std::fs::File::create_new(&at) {
            Ok(mut f) => return f.write_all(b).map(|_| as_).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("couldn't keep the file that was there: {e}")),
        }
    }
    Err(format!("{name} was replaced too often"))
}

/// Installs an opened bundle: its parts into `root`, the rest into its folder in `bundles`. Returns a
/// line that says what came.
fn install_into(p: &mut Package, bundles: &Path, root: &Path, say: &dyn Fn(String)) -> Result<String, String> {
    let own = bundles.join(&p.info.id);
    let mut old = Record::read(&own).unwrap_or_default();
    if old.root != root && !old.files.is_empty() {
        // The custom parts folder is another one now.
        old.files.keys().try_for_each(|n| old.undo(&own, n))?;
        old = Record::default();
    }
    let mut new = Record { root: root.to_path_buf(), files: old.files.clone() };
    let names: Vec<String> = p.files.keys().filter(|n| place(n) == Some(true)).cloned().collect();
    let mut kept = 0;
    let done = names.iter().enumerate().try_for_each(|(i, n)| {
        if i % 10 == 0 {
            say(format!("Installing {}: {} of {} files", p.info.name, i + 1, names.len()));
        }
        let b = p.bytes(n)?;
        let (at, h, had) = (root.join(n), hash(&b), old.files.get(n));
        let before = match std::fs::read(&at) {
            Ok(there) if there == b => had.map_or("=".into(), |p| p.before.clone()),
            Ok(there) => {
                let before = match had {
                    Some(p) if p.hash == hash(&there) => p.before.clone(),
                    _ => {
                        kept += 1;
                        let as_ = keep(&own, n, &there)?;
                        // What was there before the bundle first came is what goes back.
                        had.map_or(as_, |p| p.before.clone())
                    }
                };
                put(&at, &b)?;
                before
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                put(&at, &b)?;
                had.map_or(String::new(), |p| p.before.clone())
            }
            Err(e) => return Err(format!("couldn't read {}: {e}", at.display())),
        };
        new.files.insert(n.clone(), Put { hash: h, before });
        Ok(())
    });
    if done.is_ok() {
        // What the earlier version had and this one doesn't.
        for n in old.files.keys().filter(|n| !names.contains(n)) {
            old.undo(&own, n)?;
            new.files.remove(n);
        }
    }
    // Also when it stopped halfway: removing the bundle then puts back what it changed.
    std::fs::create_dir_all(&own).map_err(|e| format!("couldn't make {}: {e}", own.display()))?;
    new.write(&own)?;
    done?;
    for d in ["flexible", "palettes"] {
        let _ = std::fs::remove_dir_all(own.join(d));
    }
    let _ = std::fs::remove_file(own.join("part-extras.txt"));
    for n in p.files.keys().filter(|n| place(n) == Some(false)).cloned().collect::<Vec<_>>() {
        let b = p.bytes(&n)?;
        put(&own.join(&n), &b)?;
    }
    let mut said = format!("{} {} is installed: {}", p.info.name, p.info.version, p.count());
    let kinds: Vec<String> = p.kinds()?.into_iter().map(|k| k.name).collect();
    if !kinds.is_empty() {
        said += &format!(" and {} (Flexible tool)", kinds.join(", "));
    }
    if kept > 0 {
        said += &format!(". {kept} files of yours that differed are kept in {}", own.join("replaced").display());
    }
    Ok(said + ".")
}

fn remove_from(bundles: &Path, id: &str) -> Result<String, String> {
    let own = bundles.join(id);
    let info = read_info(&own).filter(|_| good_id(id) && id != MINE).ok_or_else(|| format!("no bundle called {id:?} is installed"))?;
    let rec = Record::read(&own).unwrap_or_default();
    rec.files.keys().try_for_each(|n| rec.undo(&own, n))?;
    for e in std::fs::read_dir(&own).map_err(|e| e.to_string())?.flatten() {
        if e.file_name() == "replaced" {
            continue;
        }
        let r = if e.path().is_dir() { std::fs::remove_dir_all(e.path()) } else { std::fs::remove_file(e.path()) };
        r.map_err(|e| e.to_string())?;
    }
    // Only when nothing of the person's is left in it.
    let left = files_in(&own.join("replaced"));
    if left == 0 {
        let _ = std::fs::remove_dir_all(&own);
    }
    Ok(format!("{} is removed.{}", info.name, if left > 0 { format!(" {left} files of yours it had replaced are in {}.", own.join("replaced").display()) } else { String::new() }))
}

fn files_in(dir: &Path) -> usize {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| if e.path().is_dir() { files_in(&e.path()) } else { 1 }).sum()
}

fn read_info(own: &Path) -> Option<Info> {
    Info::read(&serde_json::from_slice(&std::fs::read(own.join("bundle.json")).ok()?).ok()?).ok()
}

/// Where the bundles' own files are: beside BrickCraft's settings.
fn bundles_dir() -> Option<PathBuf> {
    Some(crate::settings_path()?.parent()?.join("bundles"))
}

/// The folder of the person's own sockets and cables.
pub fn mine() -> Result<PathBuf, String> {
    bundles_dir().map(|d| d.join(MINE)).ok_or("BrickCraft has no settings folder".into())
}

/// Every installed bundle's folder, by id, and the person's own last (it has the last word).
fn folders() -> Vec<PathBuf> {
    if cfg!(test) {
        return vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/robotic")];
    }
    let mut v: Vec<PathBuf> = bundles_dir().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    v.sort_by_key(|p| (p.ends_with(MINE), p.clone()));
    v
}

/// A text file of every installed bundle that has it.
pub fn texts(file: &str) -> Vec<String> {
    folders().iter().filter_map(|d| std::fs::read(d.join(file)).ok()).map(|b| String::from_utf8_lossy(&b).to_string()).collect()
}

/// The kinds of cable of a bundle's folder; one that can't be read is left out.
pub fn kinds_in(own: &Path) -> Vec<FlexDef> {
    let dir = own.join("flexible");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    let one = |p: &PathBuf| {
        let v: Value = serde_json::from_slice(&std::fs::read(p).ok()?).ok()?;
        let read = FlexDef::read(p.file_stem()?.to_str()?, &v, &|f| std::fs::read(dir.join(f)).ok().map(|b| String::from_utf8_lossy(&b).to_string()));
        read.inspect_err(|e| eprintln!("{}: {e}", p.display())).ok()
    };
    files.iter().filter_map(one).collect()
}

/// The kinds of cable of all installed bundles and the person's own.
pub fn kinds() -> Vec<FlexDef> {
    folders().iter().flat_map(|d| kinds_in(d)).collect()
}

/// The folders with the bundles' palettes.
pub fn palette_dirs() -> Vec<PathBuf> {
    folders().iter().map(|d| d.join("palettes")).collect()
}

/// The part files that the installed bundles put into this custom parts folder, with what they hold (`hash`).
pub fn parts_in(root: &Path) -> HashMap<String, u64> {
    parts_of(&folders(), root)
}

fn parts_of(folders: &[PathBuf], root: &Path) -> HashMap<String, u64> {
    let of = |own: &PathBuf| Record::read(own).filter(|r| r.root == root).map(|r| r.files).unwrap_or_default();
    folders.iter().flat_map(of).filter_map(|(n, p)| Some((crate::ldraw::norm_name(n.strip_prefix("parts/")?), p.hash))).collect()
}

/// An installed bundle, for the lists.
pub struct Installed {
    pub info: Info,
    pub parts: usize,
    pub kinds: Vec<String>,
    pub palettes: Vec<String>,
}

pub fn installed() -> Vec<Installed> {
    let count = |own: &Path| Record::read(own).map_or(0, |r| r.files.keys().filter(|n| n.starts_with("parts/")).count());
    let palettes = |own: &Path| {
        let mut v: Vec<String> = std::fs::read_dir(own.join("palettes")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    };
    folders().iter().filter_map(|d| Some(Installed { info: read_info(d)?, parts: count(d), kinds: kinds_in(d).into_iter().map(|k| k.name).collect(), palettes: palettes(d) })).collect()
}

/// The person's custom parts folder, made when there is none yet.
fn parts_folder() -> Result<PathBuf, String> {
    let mut s = crate::load_settings();
    let d = match (s.get("custom_parts").and_then(Value::as_str).filter(|d| !d.is_empty()), crate::data_dir()) {
        (Some(d), _) => PathBuf::from(d),
        // A copy with a data folder of its own keeps out of the person's real one.
        (None, Some(d)) => {
            let d = std::path::absolute(d.join("Stud.io").join("CustomParts")).map_err(|e| e.to_string())?;
            s["custom_parts"] = d.to_string_lossy().into();
            crate::save_settings(&s);
            d
        }
        (None, None) => PathBuf::from(std::env::var("LOCALAPPDATA").map_err(|_| "choose a custom parts folder first (Settings > Parts)")?).join("Stud.io").join("CustomParts"),
    };
    std::fs::create_dir_all(&d).map_err(|e| format!("couldn't make {}: {e}", d.display()))?;
    Ok(d)
}

/// Something came or went: this window, a running assistant and other open windows take it in.
pub fn changed() {
    CHANGES.fetch_add(1, SeqCst);
    if let Some(d) = bundles_dir() {
        let _ = std::fs::create_dir_all(&d).and_then(|_| std::fs::write(d.join("changed"), b""));
    }
}

fn stamp() -> Option<SystemTime> {
    std::fs::metadata(bundles_dir()?.join("changed")).ok()?.modified().ok()
}

/// Installs a `.brick` file, or brings an installed one up to date.
pub fn install(path: &Path, say: &dyn Fn(String)) -> Result<String, String> {
    say(format!("Opening {}", path.display()));
    let mut p = Package::open(path).map_err(|e| format!("Couldn't install {}: {e}", path.file_name().unwrap_or_default().to_string_lossy()))?;
    let r = parts_folder().and_then(|root| install_into(&mut p, &bundles_dir().ok_or("BrickCraft has no settings folder")?, &root, say));
    changed();
    r.map_err(|e| format!("{} isn't completely installed: {e}", p.info.name))
}

pub fn remove(id: &str) -> Result<String, String> {
    let r = remove_from(&bundles_dir().ok_or("BrickCraft has no settings folder")?, id);
    changed();
    r
}

/// Makes a `.brick` file from a folder laid out as docs/bundles.md says; without `out`, beside it.
/// `palettes` (file names and what is in them) are put into the folder first.
pub fn make(folder: &Path, out: Option<&Path>, palettes: &[(String, Vec<u8>)], say: &dyn Fn(String)) -> Result<(PathBuf, String), String> {
    if !folder.is_dir() {
        return Err(format!("{} is not a folder", folder.display()));
    }
    let folder = std::path::absolute(folder).map_err(|e| e.to_string())?;
    let open = || Package::open(&folder).map_err(|e| format!("Couldn't make a bundle of {}: {e}", folder.display()));
    let mut p = open()?;
    if !palettes.is_empty() {
        palettes.iter().try_for_each(|(n, b)| put(&folder.join("palettes").join(n), b))?;
        p = open()?;
    }
    let out = out.map(Path::to_path_buf).unwrap_or_else(|| folder.with_file_name(format!("{}.brick", p.info.id)));
    let tmp = out.with_extension("brick-tmp");
    let write = |p: &mut Package| -> Result<(), String> {
        let mut z = zip::ZipWriter::new(std::io::BufWriter::new(std::fs::File::create(&tmp).map_err(|e| format!("couldn't write {}: {e}", tmp.display()))?));
        let names: Vec<String> = p.files.keys().cloned().collect();
        for (i, n) in names.iter().enumerate() {
            if i % 10 == 0 {
                say(format!("Packing {} of {} files", i + 1, names.len()));
            }
            let b = p.bytes(n)?;
            z.start_file(n.as_str(), zip::write::SimpleFileOptions::default()).map_err(|e| e.to_string())?;
            z.write_all(&b).map_err(|e| e.to_string())?;
        }
        z.finish().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())
    };
    let r = write(&mut p).and_then(|_| std::fs::rename(&tmp, &out).map_err(|e| format!("couldn't write {}: {e}", out.display())));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r?;
    let kinds = p.kinds()?.len();
    let left = if p.left_out.is_empty() { String::new() } else { format!(" Left out: {}.", p.left_out.join(", ")) };
    Ok((out.clone(), format!("{} {} is in {}: {}, {} kinds of cable.{left}", p.info.name, p.info.version, out.display(), p.count(), kinds)))
}

// ---------------------------------------------------------------- the list on GitHub

/// A bundle in BUNDLES.md.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub about: String,
    pub url: String,
}

/// Whether it is a `.brick` of a GitHub release: nothing else is downloaded.
fn brick_url(u: &str) -> bool {
    let word = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && !s.starts_with('.');
    let p: Vec<&str> = u.strip_prefix("https://github.com/").unwrap_or("").split('/').collect();
    p.len() == 6 && p.iter().all(|s| word(s)) && p[2] == "releases" && (p[3] == "download" || p[3] == "latest" && p[4] == "download") && p[5].ends_with(".brick")
}

/// The version in a link to one release (`…/releases/download/v1.2.0/x.brick`: "1.2.0").
fn version_of(url: &str) -> Option<String> {
    let p: Vec<&str> = url.split('/').collect();
    // brick_url first: it says the address has exactly these pieces.
    (brick_url(url) && p[6] == "download").then(|| p[7].strip_prefix(['v', 'V']).unwrap_or(p[7]).to_string())
}

/// Where newer versions of a bundle come from: its row in the list, else its own GitHub page.
fn source(info: &Info, list: &[Listed]) -> Option<String> {
    if let Some(l) = list.iter().find(|l| l.id == info.id) {
        return Some(l.url.clone());
    }
    let page = info.page.trim_end_matches('/').trim_end_matches(".git");
    Some(format!("{page}/releases/latest/download/{}.brick", info.id)).filter(|u| brick_url(u))
}

/// The newest release of a bundle on GitHub.
#[derive(Clone, Debug, PartialEq)]
pub struct Newest {
    pub version: String,
    pub url: String,
}

/// What to install instead of a file of version `file`: only something newer than it.
fn newer_than(file: &str, newest: Result<Newest, String>) -> Option<Newest> {
    newest.ok().filter(|n| crate::update::newer(&n.version, file))
}

/// The version a link leads to now. GitHub is only asked where it goes: nothing is downloaded.
fn released(url: &str) -> Result<String, String> {
    if let Some(v) = version_of(url) {
        return Ok(v);
    }
    let nowhere = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut c = std::process::Command::new("curl");
    c.args(["-sSfI", "--proto", "=https", "-A", "BrickCraft", "--max-time", "10", "-o", nowhere, "-w", "%{redirect_url}", url]);
    let to = crate::update::run(c)?;
    version_of(String::from_utf8_lossy(&to).trim()).ok_or_else(|| format!("GitHub names no release for {url}"))
}

fn newest(url: String) -> Result<Newest, String> {
    released(&url).map(|version| Newest { version, url })
}

/// The newest release of every installed bundle that says, or is listed with, where it comes from.
pub fn newest_of_installed() -> Vec<(String, Result<Newest, String>)> {
    let have = installed();
    if have.is_empty() {
        return Vec::new();
    }
    let list = listed();
    have.into_iter().filter_map(|b| Some((b.info.id.clone(), newest(source(&b.info, &list)?)))).collect()
}

/// Installs a `.brick` file the person opened, or what GitHub has that is newer than it.
pub fn install_newest(path: &Path, say: &dyn Fn(String)) -> Result<String, String> {
    // A file that can't be opened gets its error from `install`.
    let newer = Package::open(path).ok().and_then(|p| {
        // The built-in list: GitHub is then asked only once.
        let url = source(&p.info, &read_list(LIST_HERE))?;
        say(format!("Looking on GitHub for a newer {}", p.info.name));
        newer_than(&p.info.version, newest(url))
    });
    match newer.and_then(|n| fetch(&n.url, say).ok()) {
        Some(said) => Ok(format!("{said} That is newer than the file you opened.")),
        None => install(path, say),
    }
}

/// The rows of a Markdown table that link to a `.brick`: name, what it is, links.
fn read_list(md: &str) -> Vec<Listed> {
    let plain = |s: &str| {
        let mut out = String::new();
        let mut rest = s;
        while let Some((a, b)) = rest.split_once('[').and_then(|(a, b)| Some((a, b.split_once("](")?))) {
            out += a;
            out += b.0;
            rest = b.1.split_once(')').map_or("", |r| r.1);
        }
        (out + rest).replace("**", "").trim().to_string()
    };
    md.lines()
        .filter_map(|l| {
            let cells: Vec<&str> = l.trim().strip_prefix('|')?.split('|').collect();
            let url = l.split("](").skip(1).filter_map(|r| r.split_once(')')).map(|r| r.0.trim()).find(|u| brick_url(u))?;
            let id = url.rsplit('/').next()?.strip_suffix(".brick")?;
            Some(Listed { id: id.to_string(), name: plain(cells.first()?), about: plain(cells.get(1)?), url: url.to_string() })
        })
        .collect()
}

fn curl(url: &str) -> std::process::Command {
    let mut c = std::process::Command::new("curl");
    c.args(["-sSfL", "--proto", "=https", "--proto-redir", "=https", "-A", "BrickCraft", url]);
    c
}

/// The bundles there are to install: the list on GitHub, or the one this BrickCraft came with.
pub fn listed() -> Vec<Listed> {
    let mut c = curl(LIST);
    c.args(["--max-time", "15"]);
    let now = crate::update::run(c).map(|b| read_list(&String::from_utf8_lossy(&b))).unwrap_or_default();
    if now.is_empty() { read_list(LIST_HERE) } else { now }
}

/// Downloads a bundle and installs it.
pub fn fetch(url: &str, say: &dyn Fn(String)) -> Result<String, String> {
    if !brick_url(url) {
        return Err(format!("{url:?} is not the address of a .brick file in a GitHub release"));
    }
    let dir = std::env::temp_dir().join(format!("brickcraft-bundle-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(url.rsplit('/').next().unwrap_or("bundle.brick"));
    let mut c = curl(url);
    c.args(["--max-time", "3600", "--max-filesize", &MAX_ALL.to_string(), "-o"]).arg(&file);
    let got = std::thread::scope(|s| {
        let work = s.spawn(|| crate::update::run(c));
        // Millions of bytes that came so far: on a slow line this takes minutes.
        let mut said = None;
        while !work.is_finished() {
            let mb = std::fs::metadata(&file).map_or(0, |m| m.len() / 1_000_000);
            if said != Some(mb) {
                said = Some(mb);
                say(format!("{} {}: {mb} MB", crate::i18n::t("Downloading"), file.file_name().unwrap_or_default().to_string_lossy()));
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        work.join().unwrap_or_else(|_| Err("it stopped".into()))
    });
    let r = got.map_err(|e| format!("The download failed: {e}")).and_then(|_| install(&file, say));
    let _ = std::fs::remove_dir_all(&dir);
    r
}

// ---------------------------------------------------------------- taking it in, and the window

impl crate::editor::Editor {
    /// Takes in what `changed` told of: names, sockets, kinds of cable and the parts themselves.
    pub fn take_bundles(&mut self) {
        let now = CHANGES.load(SeqCst);
        if self.bundles_seen == now {
            return;
        }
        self.bundles_seen = now;
        self.studio_palettes = None;
        crate::ldraw::reload_extras();
        crate::flex::reload_kinds();
        if !crate::flex::FlexKind::all().contains(&self.tools.flex_kind) {
            self.tools.flex_kind = crate::flex::FlexKind::Cable;
        }
        let set = crate::load_settings().get("custom_parts").and_then(Value::as_str).map(PathBuf::from);
        self.lib.set_custom_root(crate::ldraw::find_custom_parts_dir(set.as_deref(), true));
        self.rescan_custom();
        self.refresh();
    }
}

enum Msg {
    Say(String),
    Done(Result<String, String>),
    List(Vec<Listed>),
}

/// File > Bundles.
#[derive(Default)]
pub struct BundleUi {
    pub open: bool,
    /// A `.brick` file that was opened: the next frame installs it.
    pub wanted: Option<PathBuf>,
    /// The palettes ticked for the next `.brick` that is made.
    palettes: HashSet<String>,
    /// Also shown by Check for Updates, which updates bundles too.
    pub busy: bool,
    pub msg: String,
    list: Option<Vec<Listed>>,
    asked: bool,
    rx: Option<mpsc::Receiver<Msg>>,
    seen: u64,
    stamp: Option<SystemTime>,
    focused: bool,
}

impl crate::App {
    /// Does `work` on a thread of its own; what it says is kept for the window to show.
    pub fn bundle_work(&mut self, ctx: &egui::Context, work: impl FnOnce(&dyn Fn(String)) -> Result<String, String> + Send + 'static) {
        if self.bundles.busy {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let say = |s: String| {
                let _ = tx.send(Msg::Say(s));
                ctx.request_repaint();
            };
            let r = work(&say);
            let _ = tx.send(Msg::Done(r));
            ctx.request_repaint();
        });
        self.bundles.rx = Some(rx);
        self.bundles.busy = true;
    }

    /// Each frame: a `.brick` file to install, and a bundle that came or went, here or in another
    /// BrickCraft window.
    pub fn bundle_changes(&mut self, ctx: &egui::Context) {
        if let Some(p) = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).find(|p| crate::is_brick(p))) {
            self.bundles.wanted = Some(p);
        }
        if !self.bundles.busy {
            if let Some(p) = self.bundles.wanted.take() {
                self.bundle_work(ctx, move |say| install_newest(&p, say));
                self.bundles.open = true;
            }
        }
        let focused = ctx.input(|i| i.focused);
        if focused && !self.bundles.focused {
            let now = stamp();
            if self.frames > 1 && now != self.bundles.stamp && self.bundles.seen == CHANGES.load(SeqCst) {
                CHANGES.fetch_add(1, SeqCst);
            }
            self.bundles.stamp = now;
        }
        self.bundles.focused = focused;
        if self.bundles.seen != CHANGES.load(SeqCst) {
            self.bundles.seen = CHANGES.load(SeqCst);
            self.bundles.stamp = stamp();
            self.ed.take_bundles();
            self.thumbs.clear();
        }
        self.ed.ensure_catalogue(false);
        if self.ed.catalogue_job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }

    pub fn bundle_window(&mut self, ctx: &egui::Context) {
        use crate::i18n::t;
        let msgs: Vec<Msg> = self.bundles.rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for m in msgs {
            match m {
                Msg::Say(s) => self.bundles.msg = s,
                Msg::List(l) => self.bundles.list = Some(l),
                Msg::Done(r) => {
                    self.bundles.busy = false;
                    // The list, when this took the place of waiting for it.
                    self.bundles.asked = self.bundles.list.is_some();
                    self.bundles.msg = r.unwrap_or_else(|e| e);
                    self.status = self.bundles.msg.clone();
                }
            }
        }
        if !self.bundles.open {
            return;
        }
        if !self.bundles.asked && !self.bundles.busy {
            // The list once per session, when the window is first looked at.
            self.bundles.asked = true;
            let (tx, rx) = mpsc::channel();
            let c = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Msg::List(listed()));
                c.request_repaint();
            });
            self.bundles.rx = Some(rx);
        }
        let mut open = true;
        enum Do {
            Fetch(String),
            Remove(String),
            Open,
            Make,
        }
        let mut act = None;
        let have = installed();
        // Set palettes and palette folders.
        let palettes: Vec<String> = self.ed.palette_names().into_iter().filter(|p| p.1 >= 2).map(|p| p.0).collect();
        egui::Window::new(t("Bundles")).open(&mut open).collapsible(false).resizable(true).default_width(460.0).show(ctx, |ui| {
            ui.label(t("A bundle adds a set of parts, with their sockets, cables and palettes. Its parts are in the palette under Custom."));
            ui.add_space(6.0);
            let free = !self.bundles.busy;
            for b in &have {
                ui.horizontal(|ui| {
                    ui.strong(&b.info.name);
                    let palettes = if b.palettes.is_empty() { String::new() } else { format!(" · {} {}", b.palettes.len(), t("palettes")) };
                    ui.label(format!("{}{} · {} {}{palettes}", b.info.version, if b.info.author.is_empty() { String::new() } else { format!(" · {}", b.info.author) }, b.parts, t("parts")));
                    if let Some(l) = self.bundles.list.iter().flatten().find(|l| l.id == b.info.id) {
                        if ui.add_enabled(free, egui::Button::new(t("Update"))).on_hover_text(&l.url).clicked() {
                            act = Some(Do::Fetch(l.url.clone()));
                        }
                    }
                    if ui.add_enabled(free, egui::Button::new(t("Remove"))).on_hover_text(t("Takes its parts and cables away again. Parts already in a saved model stay in it.")).clicked() {
                        act = Some(Do::Remove(b.info.id.clone()));
                    }
                });
                ui.small(&b.info.about);
            }
            match &self.bundles.list {
                // (only once what it is doing now is done: that says so itself, below)
                None if !free => {}
                None => drop(ui.horizontal(|ui| (ui.spinner(), ui.label(t("Looking for bundles…"))))),
                Some(l) => {
                    for l in l.iter().filter(|l| !have.iter().any(|b| b.info.id == l.id)) {
                        ui.horizontal(|ui| {
                            ui.strong(&l.name);
                            if ui.add_enabled(free, egui::Button::new(t("Install"))).on_hover_text(&l.url).clicked() {
                                act = Some(Do::Fetch(l.url.clone()));
                            }
                        });
                        ui.small(&l.about);
                    }
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.add_enabled(free, egui::Button::new(t("Install a .brick file…"))).clicked() {
                    act = Some(Do::Open);
                }
                if ui.add_enabled(free, egui::Button::new(t("Make a .brick file…"))).on_hover_text(t("From a folder laid out as BrickCraft's docs/bundles.md says")).clicked() {
                    act = Some(Do::Make);
                }
            });
            self.bundles.palettes.retain(|p| palettes.contains(p));
            if !palettes.is_empty() {
                let title = format!("{} ({})", t("Palettes to put in the .brick file you make"), self.bundles.palettes.len());
                egui::CollapsingHeader::new(title).id_salt("bundle-palettes").show(ui, |ui| {
                    for p in &palettes {
                        let mut on = self.bundles.palettes.contains(p);
                        if ui.checkbox(&mut on, p).changed() {
                            if on { self.bundles.palettes.insert(p.clone()) } else { self.bundles.palettes.remove(p) };
                        }
                    }
                });
            }
            if self.bundles.busy {
                ui.horizontal(|ui| (ui.spinner(), ui.label(&self.bundles.msg)));
            } else {
                ui.label(&self.bundles.msg);
            }
        });
        self.bundles.open = open;
        match act {
            Some(Do::Fetch(url)) => self.bundle_work(ctx, move |say| fetch(&url, say)),
            Some(Do::Remove(id)) => self.bundle_work(ctx, move |_| remove(&id)),
            Some(Do::Open) => self.bundles.wanted = rfd::FileDialog::new().add_filter("BrickCraft bundle", &["brick"]).pick_file(),
            Some(Do::Make) => {
                if let Some(p) = rfd::FileDialog::new().set_title("The bundle's folder").pick_folder() {
                    let ticked: Vec<String> = self.bundles.palettes.iter().cloned().collect();
                    match self.ed.palette_files(&ticked) {
                        Ok(files) => self.bundle_work(ctx, move |say| make(&p, None, &files, say).map(|m| m.1)),
                        Err(e) => self.bundles.msg = e,
                    }
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bc-bundle-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(at: PathBuf, text: &str) {
        put(&at, text.as_bytes()).unwrap();
    }

    fn zip_of(at: &Path, files: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(at).unwrap());
        for (n, b) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap();
    }

    const INFO: &str = r#"{"format":1,"id":"demo","name":"Demo","version":"1.0"}"#;

    #[test]
    fn a_bundle_comes_and_goes_without_touching_the_persons_files() {
        let t = temp("round");
        let (src, bundles, root) = (t.join("src"), t.join("bundles"), t.join("root"));
        write(src.join("bundle.json"), INFO);
        write(src.join("parts/new.dat"), "0 New");
        write(src.join("parts/same.dat"), "0 Same");
        write(src.join("parts/mine.dat"), "0 Theirs");
        write(src.join("notes/idea.doc"), "x");
        write(root.join("parts/same.dat"), "0 Same");
        write(root.join("parts/mine.dat"), "0 Mine");
        write(root.join("parts/other.dat"), "0 Other");
        let (brick, said) = make(&src, None, &[], &|_| {}).unwrap();
        assert!(brick.ends_with("demo.brick") && said.contains("Left out: notes/idea.doc"), "{said}");
        let install = || install_into(&mut Package::open(&brick).unwrap(), &bundles, &root, &|_| {}).unwrap();
        assert!(install().contains("1 files of yours"));
        let read = |n: &str| std::fs::read_to_string(root.join(n)).ok();
        assert_eq!(read("parts/mine.dat").as_deref(), Some("0 Theirs"));
        // Again: nothing more to keep, and it still knows what was there first.
        assert!(!install().contains("of yours"));
        // It is known which parts there are its own, and what it brought.
        let known = parts_of(&[bundles.join("demo")], &root);
        let own = known.iter().map(|(n, h)| (n.as_str(), *h)).collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(own, [("mine.dat", hash(b"0 Theirs")), ("new.dat", hash(b"0 New")), ("same.dat", hash(b"0 Same"))].into());
        assert!(parts_of(&[bundles.join("demo")], &t.join("elsewhere")).is_empty());
        // A newer version without a part takes it away, and keeps what the person changed since.
        std::fs::remove_file(src.join("parts/new.dat")).unwrap();
        write(src.join("parts/mine.dat"), "0 Theirs, newer");
        write(root.join("parts/same.dat"), "0 Same, changed by the person");
        make(&src, None, &[], &|_| {}).unwrap();
        install();
        assert_eq!((read("parts/new.dat"), read("parts/mine.dat").as_deref()), (None, Some("0 Theirs, newer")));
        let said = remove_from(&bundles, "demo").unwrap();
        assert_eq!(read("parts/mine.dat").as_deref(), Some("0 Mine"));
        assert_eq!(read("parts/other.dat").as_deref(), Some("0 Other"));
        // The changed file was kept, and the bundle's folder with it.
        assert!(said.contains("1 files of yours"), "{said}");
        assert_eq!(std::fs::read_to_string(bundles.join("demo/replaced/parts/same.dat")).unwrap(), "0 Same, changed by the person");
        assert!(remove_from(&bundles, "demo").is_err());
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn palettes_come_and_go_with_their_bundle() {
        let t = temp("palettes");
        let (src, bundles, root) = (t.join("src"), t.join("bundles"), t.join("root"));
        let kit = "~*Kit\r\n2\r\n-1\r\n0 3001.dat\r\n1 Brick 2 x 4\r\n2 4\r\n4 10\r\n0 new.dat\r\n1 New\r\n";
        write(src.join("bundle.json"), INFO);
        write(src.join("parts/new.dat"), "0 New");
        write(src.join("palettes/Kit v1.2"), kit);
        let made = || make(&src, None, &[], &|_| {}).unwrap();
        let (brick, said) = made();
        assert!(said.contains("1 parts, 1 palettes"), "{said}");
        let install = || install_into(&mut Package::open(&brick).unwrap(), &bundles, &root, &|_| {}).unwrap();
        let said = install();
        assert!(said.contains("1 parts, 1 palettes"), "{said}");
        let there = bundles.join("demo/palettes/Kit v1.2");
        assert_eq!(std::fs::read_to_string(&there).unwrap(), kit);
        assert!(!root.join("palettes").exists());
        // A newer version without it takes it away.
        std::fs::remove_dir_all(src.join("palettes")).unwrap();
        made();
        assert!(!install().contains("palettes") && !there.exists());
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn a_part_two_bundles_have_goes_with_the_last_of_them() {
        let t = temp("two");
        let (bundles, root) = (t.join("bundles"), t.join("root"));
        for id in ["one", "two"] {
            write(t.join(id).join("bundle.json"), &INFO.replace("demo", id));
            write(t.join(id).join("parts/both.dat"), "0 Both");
            install_into(&mut Package::open(&t.join(id)).unwrap(), &bundles, &root, &|_| {}).unwrap();
        }
        remove_from(&bundles, "one").unwrap();
        assert!(root.join("parts/both.dat").exists());
        remove_from(&bundles, "two").unwrap();
        assert!(!root.join("parts/both.dat").exists() && !bundles.join("two").exists());
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn a_bad_bundle_is_refused_before_anything_is_written() {
        let t = temp("bad");
        let at = t.join("x.brick");
        let open = |files: &[(&str, &[u8])]| {
            zip_of(&at, files);
            Package::open(&at).err()
        };
        let info = ("bundle.json", INFO.as_bytes());
        for n in ["../evil.dat", "parts/../../evil.dat", "parts/..\\..\\evil.dat", "/evil.dat", "C:/evil.dat", "parts/con.dat", "parts/a.dat:b", "parts/x.dat."] {
            assert!(open(&[info, (n, b"0 x")]).is_some_and(|e| e.contains("isn't allowed")), "{n}");
        }
        assert!(open(&[info, ("parts/a.dat", b"0 x"), ("PARTS/A.dat", b"0 y")]).unwrap().contains("twice"));
        assert!(open(&[("parts/a.dat", b"0 x")]).unwrap().contains("no bundle.json"));
        assert!(open(&[("bundle.json", INFO.replace(":1,", ":2,").as_bytes())]).unwrap().contains("newer BrickCraft"));
        assert!(open(&[("bundle.json", INFO.replace("\"version\"", "\"brickcraft\":\"999.0\",\"version\"").as_bytes())]).unwrap().contains("999.0 or later"));
        assert!(open(&[("bundle.json", INFO.replace("demo", "mine").as_bytes())]).unwrap().contains("can't be a bundle's id"));
        // A connectivity file for an .io makes Studio hang from the folder.
        assert!(open(&[info, ("connectivity/a.conn", &[1, 0, 0, 0, 5, 0, 0, 0])]).is_none());
        assert!(open(&[info, ("connectivity/a.conn", &[9, 0, 0, 0, 5, 0, 0, 0])]).unwrap().contains("taken from an .io"));
        assert!(open(&[info, ("part-extras.txt", b"conn x = Rj11 0 0")]).unwrap().contains("can't read: conn x"));
        assert!(open(&[info, ("part-extras.txt", b"lamp x = all 0 0 255 LED")]).unwrap().contains("can't read: lamp x"));
        for bad in [&b"only words"[..], b"~*Kit\n1\n-1\n0 3001.dat\n1 \xff\n"] {
            assert!(open(&[info, ("palettes/Kit", bad)]).is_some_and(|e| e.contains("isn't a palette")));
        }
        // A newer BrickCraft's kind of line doesn't stop an install, but is a slip in one's own folder.
        let later = "later x = 1 2 3";
        assert!(open(&[info, ("part-extras.txt", later.as_bytes())]).is_none());
        let folder = at.with_extension("folder");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("bundle.json"), INFO).unwrap();
        std::fs::write(folder.join("part-extras.txt"), later).unwrap();
        assert!(Package::open(&folder).err().unwrap().contains("can't read: later x"));
        assert!(open(&[info, ("flexible/a.json", br#"{"name":"A","start":{"sockets":["X"],"plug":"no.dat"}}"#)]).unwrap().contains("no.dat is missing"));
        std::fs::write(&at, b"not a zip").unwrap();
        assert!(Package::open(&at).err().unwrap().contains("not a .brick"));
        // A zipped folder, with Windows' own slashes and macOS' extras, is fine.
        assert!(open(&[("demo\\bundle.json", INFO.as_bytes()), ("demo\\parts\\a.dat", b"0 x"), ("__MACOSX/._a", b""), ("demo/.DS_Store", b"")]).is_none());
        assert_eq!(Package::open(&at).unwrap().parts(), 1);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn the_built_in_list_can_be_read_and_only_github_releases_are_downloaded() {
        let l = read_list(LIST_HERE);
        assert!(l.iter().any(|b| b.id == "robotic-bricks" && !b.name.is_empty() && !b.about.is_empty()), "{l:?}");
        assert!(brick_url("https://github.com/a/b/releases/download/v1/x.brick") && brick_url("https://github.com/a/b/releases/latest/download/x.brick"));
        for u in ["http://github.com/a/b/releases/download/v1/x.brick", "https://github.com.evil.com/a/b/releases/download/v1/x.brick", "https://github.com/a/b/releases/download/v1/x.exe", "https://github.com/a/b/releases/download/v1/..", "https://github.com/a/b/raw/main/x/x.brick"] {
            assert!(!brick_url(u), "{u}");
        }
    }

    #[test]
    fn a_link_to_one_release_says_its_version() {
        let v = |u: &str| version_of(u);
        assert_eq!(v("https://github.com/o/r/releases/download/v1.2.0/x.brick").as_deref(), Some("1.2.0"));
        assert_eq!(v("https://github.com/o/r/releases/download/1.3/x.brick").as_deref(), Some("1.3"));
        assert_eq!(v("https://github.com/o/r/releases/latest/download/x.brick"), None);
        assert_eq!(v("https://github.com.evil.com/o/r/releases/download/v1/x.brick"), None);
        assert_eq!(v(""), None);
    }

    #[test]
    fn newer_versions_come_from_the_list_or_the_bundles_own_page() {
        let info = |page: &str| Info { id: "demo".into(), page: page.into(), ..Default::default() };
        let row = Listed { id: "demo".into(), name: "Demo".into(), about: String::new(), url: "https://github.com/a/b/releases/latest/download/demo.brick".into() };
        assert_eq!(source(&info("https://github.com/o/r"), std::slice::from_ref(&row)), Some(row.url.clone()));
        let own = Some("https://github.com/o/r/releases/latest/download/demo.brick".to_string());
        for page in ["https://github.com/o/r", "https://github.com/o/r/", "https://github.com/o/r.git"] {
            assert_eq!(source(&info(page), &[]), own, "{page}");
        }
        for page in ["", "https://example.com/o/r", "https://github.com/o", "https://github.com/o/r/wiki", "http://github.com/o/r"] {
            assert_eq!(source(&info(page), &[]), None, "{page}");
        }
    }

    #[test]
    fn a_file_is_passed_over_only_for_something_newer() {
        let n = |v: &str| Newest { version: v.into(), url: "u".into() };
        assert_eq!(newer_than("1.1.1", Ok(n("1.2.0"))), Some(n("1.2.0")));
        for same_or_older in ["1.1.1", "1.0"] {
            assert_eq!(newer_than("1.1.1", Ok(n(same_or_older))), None);
        }
        assert_eq!(newer_than("1.1.1", Err("no internet".into())), None);
    }

    #[test]
    fn the_test_bundle_has_the_five_robotic_cables() {
        let own = &folders()[0];
        let kinds = kinds_in(own);
        assert_eq!(kinds.iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), ["3pin", "4pin", "motor", "rj11", "servo"]);
        // A kind's file and what is written from it say the same.
        for k in kinds {
            let plug = |f: &str| k.ends.iter().flat_map(|e| &e.plug).find(|p| p.0 == f).map(|p| p.1.clone());
            assert_eq!(FlexDef::read(&k.id, &k.json(), &plug).unwrap().json(), k.json());
        }
        Package::open(own).unwrap();
        assert_eq!(installed()[0].palettes, ["Robotic test palette"]);
    }

    /// The page that says how to make a bundle: its examples make one, and it names every field.
    #[test]
    fn the_documented_examples_make_a_bundle() {
        let doc = include_str!("../docs/bundles.md").replace("\r\n", "\n");
        let json: Vec<&str> = doc.split("```json\n").skip(1).filter_map(|b| b.split("```").next()).collect();
        let at = temp("doc").join("robot-lamps.brick");
        let kit = &doc[doc.find("~*Lamp kit").unwrap()..];
        let kit = kit.split("```").next().unwrap();
        zip_of(&at, &[("palettes/Lamp kit", kit.as_bytes()), ("bundle.json", json[0].as_bytes()), ("flexible/lamp-lead.json", json[1].as_bytes()), ("flexible/lamp-plug.dat", b"0 Plug\n4 16 -4 -4 0 4 -4 0 4 4 0 -4 4 0\n"), ("part-extras.txt", b"conn 3001 = LampPort 0 12 -20  0 0 -1")]);
        let mut p = Package::open(&at).unwrap();
        let kind = p.kinds().unwrap().remove(0);
        assert_eq!((p.info.id.as_str(), kind.id.as_str(), kind.wires.len(), kind.ends[0].sticks_out), ("robot-lamps", "lamp-lead", 2, 12.0));
        for k in kind.json().as_object().unwrap().keys() {
            assert!(doc.contains(&format!("| `{k}`")) || k == "end", "docs/bundles.md doesn't say what {k} is");
        }
        let _ = std::fs::remove_dir_all(at.parent().unwrap());
    }
}
