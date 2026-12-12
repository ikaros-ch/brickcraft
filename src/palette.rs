//! Recently used parts and palette folders (Model > Add Selected Bricks to Recent / to Palette
//! Folder / to Submodel Folder, View > Recently Used Parts). Kept in the Editor and saved in
//! settings when it changes (real sessions only), so the window and MCP share them.

use crate::editor::Editor;
use crate::{load_settings, save_settings};

/// Most parts the recently used list keeps.
pub const RECENT_MAX: usize = 30;

impl Editor {
    /// Reads the lists from settings (real sessions and MCP; never automated checks).
    pub fn load_palette_lists(&mut self) {
        let s = load_settings();
        self.recent_parts = s.get("recent_parts").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
        self.palette_folders = s
            .get("palette_folders")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|f| {
                        let name = f.get("name")?.as_str()?.to_string();
                        let parts = f.get("parts")?.as_array()?.iter().filter_map(|p| p.as_str().map(String::from)).collect();
                        Some((name, parts))
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.remember = true;
    }

    fn save_palette_lists(&self) {
        if !self.remember {
            return;
        }
        let mut s = load_settings();
        s["recent_parts"] = serde_json::json!(self.recent_parts);
        s["palette_folders"] = serde_json::json!(self.palette_folders.iter().map(|(n, p)| serde_json::json!({ "name": n, "parts": p })).collect::<Vec<_>>());
        save_settings(&s);
    }

    /// Part files of the selected parts, each once, in selection order.
    pub fn selected_part_names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for l in &self.selection {
            if let Some(p) = self.doc.part(*l) {
                if !out.iter().any(|n| n.eq_ignore_ascii_case(&p.name)) {
                    out.push(p.name.clone());
                }
            }
        }
        out
    }

    /// Puts parts at the front of the recently used list.
    pub fn note_recent(&mut self, names: &[String]) {
        if names.is_empty() {
            return;
        }
        for n in names.iter().rev() {
            self.recent_parts.retain(|x| !x.eq_ignore_ascii_case(n));
            self.recent_parts.insert(0, n.clone());
        }
        self.recent_parts.truncate(RECENT_MAX);
        self.save_palette_lists();
    }

    /// Adds parts to a palette folder (made when new). Returns how many were new in it.
    pub fn add_to_folder(&mut self, folder: &str, names: &[String]) -> Result<usize, String> {
        let folder = folder.trim();
        if folder.is_empty() {
            return Err("the folder needs a name".into());
        }
        if names.is_empty() {
            return Err("nothing to add (select parts first)".into());
        }
        let k = match self.palette_folders.iter().position(|f| f.0.eq_ignore_ascii_case(folder)) {
            Some(k) => k,
            None => {
                self.palette_folders.push((folder.to_string(), Vec::new()));
                self.palette_folders.len() - 1
            }
        };
        let list = &mut self.palette_folders[k].1;
        let mut added = 0;
        for n in names {
            if !list.iter().any(|x| x.eq_ignore_ascii_case(n)) {
                list.push(n.clone());
                added += 1;
            }
        }
        self.save_palette_lists();
        Ok(added)
    }

    /// Removes a part from a folder, or the whole folder when `part` is None.
    pub fn remove_from_folder(&mut self, folder: &str, part: Option<&str>) -> Result<(), String> {
        let k = self.palette_folders.iter().position(|f| f.0.eq_ignore_ascii_case(folder)).ok_or_else(|| format!("there is no folder {folder}"))?;
        match part {
            Some(p) => self.palette_folders[k].1.retain(|x| !x.eq_ignore_ascii_case(p)),
            None => {
                self.palette_folders.remove(k);
            }
        }
        self.save_palette_lists();
        Ok(())
    }

    /// The folder Model > Add Selected Bricks to Submodel Folder fills: named after the model
    /// being edited.
    pub fn submodel_folder_name(&self) -> String {
        let sm = self.sm();
        let name = if sm.name.is_empty() { self.title.clone() } else { sm.name.trim_end_matches(".ldr").to_string() };
        format!("Submodel: {name}")
    }
}

#[cfg(test)]
mod tests {
    use crate::editor::Editor;
    use crate::ldraw::Library;

    #[test]
    fn recent_parts_and_folders() {
        let mut ed = Editor::new(Library::new(None), None, crate::creator::Creator::new(None, None));
        ed.note_recent(&["3001.dat".into(), "3003.dat".into()]);
        ed.note_recent(&["3003.dat".into()]);
        assert_eq!(ed.recent_parts, ["3003.dat", "3001.dat"]);
        assert_eq!(ed.add_to_folder("Wheels", &["3001.dat".into(), "3001.dat".into()]).unwrap(), 1);
        assert_eq!(ed.add_to_folder("wheels", &["3003.dat".into()]).unwrap(), 1, "the same folder, any case");
        assert_eq!(ed.palette_folders, [("Wheels".to_string(), vec!["3001.dat".to_string(), "3003.dat".to_string()])]);
        ed.remove_from_folder("Wheels", Some("3001.dat")).unwrap();
        ed.remove_from_folder("Wheels", None).unwrap();
        assert!(ed.palette_folders.is_empty());
        assert!(ed.add_to_folder("x", &[]).is_err());
    }
}
