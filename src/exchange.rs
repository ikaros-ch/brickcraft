//! The "brickcraft-exchange" file (*.bcpack.json): palette folders and custom parts moved
//! between this program and the Android companion. Unknown fields are ignored.

use crate::editor::Editor;
use serde_json::{json, Value};

pub const FORMAT: &str = "brickcraft-exchange";

pub struct CustomPart {
    pub file: String,
    pub name: String,
    pub dat: String,
    pub icon: Option<String>,
}

#[derive(Default)]
pub struct Pack {
    pub palettes: Vec<(String, Vec<String>)>,
    pub custom: Vec<CustomPart>,
}

/// A bare lowercase `*.dat` name: no folders, no odd characters.
fn clean_file(f: &str) -> Result<String, String> {
    let f = f.trim().to_lowercase();
    let stem = f.strip_suffix(".dat").unwrap_or("");
    if stem.is_empty() || !stem.chars().all(|c| c.is_alphanumeric() || "-_. ".contains(c)) || stem.starts_with('.') {
        return Err(format!("customParts file {f:?} must be a plain name ending in .dat"));
    }
    Ok(f)
}

pub fn parse(text: &str) -> Result<Pack, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    if v.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(format!("not a {FORMAT} file"));
    }
    let list = |k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut pack = Pack::default();
    for p in list("palettes") {
        let name = p.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).ok_or("a palette has no name")?;
        let parts = p.get("parts").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.get("part")?.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect()).unwrap_or_default();
        pack.palettes.push((name.to_string(), parts));
    }
    for c in list("customParts") {
        let s = |k: &str| c.get(k).and_then(Value::as_str);
        let file = clean_file(s("file").ok_or("a customPart has no file")?)?;
        let dat = s("dat").ok_or_else(|| format!("{file} has no dat"))?.to_string();
        pack.custom.push(CustomPart { name: s("name").unwrap_or("").to_string(), file, dat, icon: s("icon").map(String::from) });
    }
    Ok(pack)
}

pub fn serialise(p: &Pack) -> String {
    let palettes: Vec<Value> = p.palettes.iter().map(|(n, parts)| json!({ "name": n, "parts": parts.iter().map(|f| json!({ "part": f })).collect::<Vec<_>>() })).collect();
    let custom: Vec<Value> = p
        .custom
        .iter()
        .map(|c| {
            let mut o = json!({ "file": c.file, "name": c.name, "dat": c.dat });
            if let Some(i) = &c.icon {
                o["icon"] = json!(i);
            }
            o
        })
        .collect();
    serde_json::to_string_pretty(&json!({ "format": FORMAT, "version": 1, "palettes": palettes, "customParts": custom })).unwrap_or_default()
}

impl Editor {
    /// Imports a pack: custom parts are written first (so they are placeable), then each palette
    /// replaces the folder of the same name (any case). Returns a one-line summary.
    pub fn exchange_import(&mut self, path: &std::path::Path) -> Result<String, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let pack = parse(&text)?;
        for c in &pack.custom {
            self.designer_write(&c.file, &c.dat)?;
        }
        for (name, parts) in &pack.palettes {
            if self.palette_folders.iter().any(|f| f.0.eq_ignore_ascii_case(name)) {
                self.remove_from_folder(name, None)?;
            }
            if !parts.is_empty() {
                self.add_to_folder(name, parts)?;
            }
        }
        Ok(format!("Imported {} palette(s) and {} custom part(s)", pack.palettes.len(), pack.custom.len()))
    }

    /// Writes a pack of the named palette folders and custom part files (None = all of each).
    // ponytail: no icon (the creator has no cheap renderer for one); the field is optional in the format.
    pub fn exchange_export(&self, path: &std::path::Path, palettes: Option<&[String]>, custom: Option<&[String]>) -> Result<String, String> {
        let want = |l: Option<&[String]>, n: &str| l.is_none_or(|l| l.iter().any(|x| x.eq_ignore_ascii_case(n)));
        let mut pack = Pack { palettes: self.palette_folders.iter().filter(|f| want(palettes, &f.0)).cloned().collect(), custom: Vec::new() };
        if let Some(root) = &self.designer.root {
            for (file, desc, _) in &self.designer.entries {
                if want(custom, file) {
                    let dat = std::fs::read(root.join("parts").join(file)).map(|b| String::from_utf8_lossy(&b).to_string()).map_err(|e| format!("{file}: {e}"))?;
                    pack.custom.push(CustomPart { file: file.clone(), name: desc.clone(), dat, icon: None });
                }
            }
        }
        std::fs::write(path, serialise(&pack)).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(format!("Exported {} palette(s) and {} custom part(s)", pack.palettes.len(), pack.custom.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ldraw::Library;

    fn editor(dir: &std::path::Path) -> Editor {
        let mut ed = Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.designer.root = Some(dir.to_path_buf());
        ed
    }

    fn tmp(n: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("bcx-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn round_trip_and_replace_on_reimport() {
        let (da, db) = (tmp("a"), tmp("b"));
        let mut a = editor(&da);
        a.add_to_folder("Mine", &["3001.dat".into(), "3003.dat".into()]).unwrap();
        a.designer_write("bc-x.dat", "0 Custom X\n").unwrap();
        let f = da.join("p.bcpack.json");
        a.exchange_export(&f, None, None).unwrap();
        let mut b = editor(&db);
        b.add_to_folder("mine", &["old.dat".into()]).unwrap();
        b.exchange_import(&f).unwrap();
        assert_eq!(b.palette_folders, [("Mine".to_string(), vec!["3001.dat".to_string(), "3003.dat".to_string()])]);
        assert_eq!(std::fs::read_to_string(db.join("parts").join("bc-x.dat")).unwrap(), "0 Custom X\n");
        let p = parse(&std::fs::read_to_string(&f).unwrap()).unwrap();
        assert_eq!((p.palettes.len(), p.custom.len(), p.custom[0].name.as_str()), (1, 1, "Custom X"));
        a.exchange_export(&f, Some(&["nope".into()]), Some(&[])).unwrap();
        assert!(parse(&std::fs::read_to_string(&f).unwrap()).unwrap().palettes.is_empty());
    }

    #[test]
    fn rejects_bad_files() {
        let t = |file: &str| parse(&json!({ "format": FORMAT, "customParts": [{ "file": file, "dat": "" }] }).to_string());
        for bad in ["../x.dat", "a/b.dat", "a\\b.dat", "x.txt", ".dat", "c:x.dat"] {
            assert!(t(bad).is_err(), "{bad}");
        }
        assert!(t("ok-1.dat").is_ok());
        assert!(parse("{\"format\":\"other\"}").is_err());
    }
}
