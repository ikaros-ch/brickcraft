//! Help > Check for Updates: the newest GitHub release of BrickCraft, and replacing the running
//! program with its `brickcraft.exe`.
//!
//! The GitHub CLI (`gh`, with its own login) is asked first, then `curl` (with a token from
//! `GH_TOKEN` / `GITHUB_TOKEN` when one is set; a public repository needs none). Nothing else
//! is sent anywhere.
//! A running Windows program can't be overwritten but can be renamed: the old one becomes
//! `brickcraft-old.exe` beside it (removed at the next start) and the new one takes its name.

use crate::bundle::Newest;
use eframe::egui;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const REPO: &str = "ikaros-ch/brickcraft";
pub const ASSET: &str = "brickcraft.exe";
/// The version as people see it: Cargo's `0.3.10+1` is release 0.3.10.1.
pub fn shown() -> String {
    env!("CARGO_PKG_VERSION").replace('+', ".")
}

/// This program's version; `BRICKCRAFT_PRETEND_VERSION` stands in for it in update tests.
pub fn current() -> String {
    std::env::var("BRICKCRAFT_PRETEND_VERSION").unwrap_or_else(|_| shown())
}

#[derive(Clone, Debug)]
pub struct Release {
    pub tag: String,
    /// "0.3.4" (the tag without its "v").
    pub version: String,
    pub notes: String,
    /// The program's API address for curl (gh finds it by name).
    pub asset_api: Option<String>,
    /// How GitHub was reached: "gh" or "curl".
    pub via: &'static str,
}

impl Release {
    pub fn is_newer(&self) -> bool {
        newer(&self.version, &current())
    }
}

/// Whether version `a` is later than `b` ("0.3.10" > "0.3.9"; a leading "v" is ignored).
pub fn newer(a: &str, b: &str) -> bool {
    let parts = |s: &str| s.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (mut x, mut y) = (parts(a), parts(b));
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x > y
}

fn quiet(mut c: Command) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashing up from the windowed program.
        c.creation_flags(0x0800_0000);
    }
    c.stdin(std::process::Stdio::null());
    c
}

pub fn run(c: Command) -> Result<Vec<u8>, String> {
    let mut c = quiet(c);
    let out = c.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().lines().last().unwrap_or("failed").to_string())
    }
}

fn token() -> Option<String> {
    ["GH_TOKEN", "GITHUB_TOKEN"].iter().find_map(|k| std::env::var(k).ok().filter(|t| !t.trim().is_empty()))
}

fn curl(url: &str, accept: &str) -> Command {
    let mut c = Command::new("curl");
    c.args(["-sSfL", "--max-time", "120", "-H", &format!("Accept: {accept}"), "-H", "User-Agent: BrickCraft-updater"]);
    if let Some(t) = token() {
        c.args(["-H", &format!("Authorization: Bearer {}", t.trim())]);
    }
    c.arg(url);
    c
}

/// The newest release on GitHub.
pub fn latest() -> Result<Release, String> {
    let mut gh = Command::new("gh");
    gh.args(["release", "view", "--repo", REPO, "--json", "tagName,body,assets"]);
    let gh_err = match run(gh).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string())) {
        Ok(v) => return Ok(Release { version: v["tagName"].as_str().unwrap_or("").trim_start_matches('v').to_string(), tag: v["tagName"].as_str().unwrap_or("").to_string(), notes: v["body"].as_str().unwrap_or("").to_string(), asset_api: None, via: "gh" }),
        Err(e) => e,
    };
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    match run(curl(&url, "application/vnd.github+json")).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string())) {
        Ok(v) if v["tag_name"].is_string() => {
            let tag = v["tag_name"].as_str().unwrap_or("").to_string();
            let asset_api = v["assets"].as_array().into_iter().flatten().find(|a| a["name"] == ASSET).and_then(|a| a["url"].as_str()).map(String::from);
            Ok(Release { version: tag.trim_start_matches('v').to_string(), tag, notes: v["body"].as_str().unwrap_or("").to_string(), asset_api, via: "curl" })
        }
        Ok(_) => Err("GitHub's answer had no release in it".into()),
        Err(e) => Err(format!(
            "Couldn't reach BrickCraft's releases on GitHub. Check the internet connection (a private copy of the repository needs the GitHub CLI signed in, or GH_TOKEN). (gh: {gh_err}; curl: {e})"
        )),
    }
}

/// Downloads the release's program into a new temporary folder; returns its path.
pub fn download(r: &Release) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join(format!("brickcraft-update-{}-{}", r.version, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(ASSET);
    match (r.via, &r.asset_api) {
        ("curl", Some(api)) => {
            let mut c = curl(api, "application/octet-stream");
            // As long as something still comes: on a slow line two minutes are too few.
            c.args(["--max-time", "3600", "--speed-limit", "500", "--speed-time", "60", "-o"]).arg(&file);
            run(c)?;
        }
        ("curl", None) => return Err(format!("release {} has no {ASSET}", r.tag)),
        _ => {
            let mut c = Command::new("gh");
            c.args(["release", "download", &r.tag, "--repo", REPO, "--pattern", ASSET, "--clobber", "--dir"]).arg(&dir);
            run(c)?;
        }
    }
    check_program(&file)?;
    Ok(file)
}

/// A Windows program of a believable size, so a failed download never replaces BrickCraft.
fn check_program(p: &Path) -> Result<(), String> {
    let b = std::fs::read(p).map_err(|e| format!("the download is missing: {e}"))?;
    if b.len() < 1_000_000 || !b.starts_with(b"MZ") {
        return Err(format!("the download is not a Windows program ({} bytes)", b.len()));
    }
    Ok(())
}

/// Whether this program is one the updater may replace (not a build in a `target` folder).
pub fn installed_exe() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if exe.components().any(|c| c.as_os_str().eq_ignore_ascii_case("target")) {
        return Err(format!("{} is a development build; update it by building, not from GitHub", exe.display()));
    }
    Ok(exe)
}

/// Puts `new` in place of the program at `exe`: the running one is renamed aside first.
pub fn replace(exe: &Path, new: &Path) -> Result<(), String> {
    check_program(new)?;
    let dir = exe.parent().ok_or("the program has no folder")?;
    let mut old = dir.join("brickcraft-old.exe");
    if old.exists() && std::fs::remove_file(&old).is_err() {
        old = dir.join(format!("brickcraft-old-{}.exe", std::process::id()));
    }
    if let Err(e) = std::fs::rename(exe, &old) {
        // Access denied (a program in Program Files, say): ask Windows for administrator rights.
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            return replace_as_admin(exe, &old, new);
        }
        return Err(format!("couldn't move the old program aside: {e}"));
    }
    if let Err(e) = std::fs::copy(new, exe) {
        let _ = std::fs::rename(&old, exe);
        return Err(format!("couldn't put the new program in place: {e}"));
    }
    Ok(())
}

/// PowerShell text that moves `exe` to `old` and copies `new` in its place; paths are single-quoted.
fn admin_script(exe: &Path, old: &Path, new: &Path) -> String {
    let q = |p: &Path| format!("'{}'", p.display().to_string().replace('\'', "''"));
    format!("$ErrorActionPreference = 'Stop'\nMove-Item -LiteralPath {} -Destination {} -Force\nCopy-Item -LiteralPath {} -Destination {} -Force\n", q(exe), q(old), q(new), q(exe))
}

/// The same swap, run by an elevated PowerShell: Windows shows its permission prompt first.
fn replace_as_admin(exe: &Path, old: &Path, new: &Path) -> Result<(), String> {
    let script = std::env::temp_dir().join(format!("brickcraft-update-{}.ps1", std::process::id()));
    std::fs::write(&script, admin_script(exe, old, new)).map_err(|e| e.to_string())?;
    let launch = format!("try {{ Start-Process powershell -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File','\"{}\"' }} catch {{ exit 3 }}", script.display().to_string().replace('\'', "''"));
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-Command", &launch]);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    let status = c.status().map_err(|e| format!("couldn't ask for administrator rights: {e}"));
    let _ = std::fs::remove_file(&script);
    if !status?.success() {
        return Err("the update needs administrator rights and they weren't given".into());
    }
    // The elevated script gives no word back: look at the result.
    if old.exists() && std::fs::metadata(exe).map(|m| m.len()).ok() == std::fs::metadata(new).map(|m| m.len()).ok() {
        Ok(())
    } else {
        Err("the update didn't install, even with administrator rights".into())
    }
}

/// Download and install a newer release; returns the version now installed.
pub fn install(r: &Release) -> Result<String, String> {
    let exe = installed_exe()?;
    let file = download(r)?;
    let done = replace(&exe, &file);
    let _ = std::fs::remove_dir_all(file.parent().unwrap_or(&file));
    done.map(|_| r.version.clone())
}

/// Removes the programs an earlier update moved aside (they were still running then).
pub fn clean_old() {
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(dir) = exe.parent() else { return };
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().to_lowercase();
        if n.starts_with("brickcraft-old") && n.ends_with(".exe") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Start the program again after the window closes (set by "Restart now").
pub static RESTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn restart_if_asked() {
    if RESTART.load(std::sync::atomic::Ordering::SeqCst) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = Command::new(exe).spawn();
        }
    }
}

// ---------------------------------------------------------------- the window

pub enum Msg {
    Checked(Result<Release, String>, bool),
    Installed(Result<String, String>),
    /// The newest release of each installed bundle, and whether this was the check at start.
    Bundles(Vec<(String, Result<Newest, String>)>, bool),
}

/// Help > Check for Updates: what was found, and the work going on in the background.
#[derive(Default)]
pub struct UpdateUi {
    pub open: bool,
    /// Start a check at the next frame (the menu command has no egui context).
    pub check_now: bool,
    pub busy: Option<&'static str>,
    pub msg: String,
    pub found: Option<Release>,
    pub installed: Option<String>,
    /// The bundles' newest releases; None while GitHub is being asked.
    bundles: Option<Vec<(String, Result<Newest, String>)>>,
    /// One channel for all the threads, so that no answer gets lost when another one starts.
    chan: Option<(std::sync::mpsc::Sender<Msg>, std::sync::mpsc::Receiver<Msg>)>,
}

fn setting(key: &str, default: bool) -> bool {
    crate::load_settings().get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn set_setting(key: &str, v: Value) {
    let mut s = crate::load_settings();
    s[key] = v;
    crate::save_settings(&s);
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl crate::App {
    /// At start (real sessions): clear old programs, and check at most once a day unless the
    /// person turned checking off.
    pub fn startup_update_check(&mut self) {
        clean_old();
        if !setting("update_check", true) {
            return;
        }
        let last = crate::load_settings().get("update_last_check").and_then(Value::as_u64).unwrap_or(0);
        if now().saturating_sub(last) >= 20 * 3600 {
            self.upd.busy = Some("check");
            self.upd.check_now = true;
        }
    }

    fn spawn_update(&mut self, ctx: &egui::Context, install_this: Option<Release>, auto: bool) {
        let tx = self.upd.chan.get_or_insert_with(std::sync::mpsc::channel).0.clone();
        let ctx = ctx.clone();
        let auto_install = auto && setting("update_auto", false) && installed_exe().is_ok();
        self.upd.busy = Some(if install_this.is_some() { "install" } else { "check" });
        if install_this.is_none() {
            self.upd.bundles = None;
            if !self.bundles.busy {
                self.bundles.msg.clear();
            }
            let (tx, ctx) = (tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::Bundles(crate::bundle::newest_of_installed(), auto));
                ctx.request_repaint();
            });
        }
        std::thread::spawn(move || {
            match install_this {
                Some(r) => drop(tx.send(Msg::Installed(install(&r)))),
                None => {
                    let r = latest();
                    let go = r.as_ref().ok().filter(|r| auto_install && r.is_newer()).cloned();
                    let _ = tx.send(Msg::Checked(r, auto));
                    if let Some(r) = go {
                        let _ = tx.send(Msg::Installed(install(&r)));
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    pub fn update_window(&mut self, ctx: &egui::Context) {
        if self.upd.check_now {
            self.upd.check_now = false;
            let auto = !self.upd.open;
            if auto {
                set_setting("update_last_check", Value::from(now()));
            }
            self.spawn_update(ctx, None, auto);
        }
        let msgs: Vec<Msg> = self.upd.chan.as_ref().map(|c| c.1.try_iter().collect()).unwrap_or_default();
        for m in msgs {
            match m {
                Msg::Checked(Ok(r), auto) => {
                    self.upd.busy = None;
                    if r.is_newer() {
                        self.upd.msg = format!("BrickCraft {} is available.", r.version);
                        if auto {
                            self.status = format!("BrickCraft {} is available: Help > Check for Updates", r.version);
                            self.upd.open = true;
                        }
                        self.upd.found = Some(r);
                    } else {
                        self.upd.msg = format!("You have the newest version ({}).", current());
                        self.upd.found = None;
                    }
                }
                Msg::Checked(Err(e), _) => {
                    self.upd.busy = None;
                    self.upd.msg = e;
                }
                Msg::Installed(Ok(v)) => {
                    self.upd.busy = None;
                    self.upd.msg = format!("BrickCraft {v} is installed. Restart to use it.");
                    self.status = self.upd.msg.clone();
                    self.upd.installed = Some(v);
                    self.upd.open = true;
                }
                Msg::Installed(Err(e)) => {
                    self.upd.busy = None;
                    self.upd.msg = format!("The update didn't install: {e}");
                }
                Msg::Bundles(found, auto) => {
                    let first = crate::bundle::installed().iter().find_map(|b| {
                        let n = found.iter().find(|f| f.0 == b.info.id)?.1.as_ref().ok()?;
                        newer(&n.version, &b.info.version).then(|| format!("{} {}", b.info.name, n.version))
                    });
                    if let Some(what) = first.filter(|_| auto) {
                        // A newer BrickCraft keeps the status line.
                        if self.upd.found.is_none() {
                            self.status = format!("{what} is available: Help > Check for Updates");
                        }
                        self.upd.open = true;
                    }
                    self.upd.bundles = Some(found);
                }
            }
        }
        if !self.upd.open {
            return;
        }
        let mut open = true;
        let mut action: Option<&str> = None;
        let mut fetch: Vec<String> = Vec::new();
        egui::Window::new("Check for Updates").open(&mut open).collapsible(false).resizable(true).default_width(380.0).show(ctx, |ui| {
            ui.label(format!("You have BrickCraft {}.", current()));
            if let Some(what) = self.upd.busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if what == "install" { "Downloading and installing…" } else { "Checking GitHub…" });
                });
            } else if !self.upd.msg.is_empty() {
                ui.label(&self.upd.msg);
            }
            if let (Some(r), None) = (&self.upd.found, &self.upd.installed) {
                if !r.notes.trim().is_empty() {
                    // The notes are Markdown; show them as plain text.
                    let plain: String = r.notes.replace("**", "").replace('`', "").lines().map(|l| l.trim_start_matches('#').trim()).filter(|l| !l.is_empty()).map(|l| if l.starts_with("- ") { format!("\n• {}", &l[2..]) } else { format!(" {l}") }).collect();
                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| ui.label(plain.trim()));
                }
                match installed_exe() {
                    Ok(_) => {
                        if ui.add_enabled(self.upd.busy.is_none(), egui::Button::new(format!("Update to {} now", r.version))).clicked() {
                            action = Some("install");
                        }
                    }
                    Err(e) => drop(ui.label(e)),
                }
            }
            if self.upd.installed.is_some() && ui.button(crate::i18n::t("Restart now")).on_hover_text("Closes BrickCraft (asking about unsaved changes) and starts the new version").clicked() {
                action = Some("restart");
            }
            if ui.add_enabled(self.upd.busy.is_none(), egui::Button::new(crate::i18n::t("Check again"))).clicked() {
                action = Some("check");
            }
            let have = crate::bundle::installed();
            if !have.is_empty() {
                use crate::i18n::t;
                ui.separator();
                ui.heading(t("Bundles"));
                let free = !self.bundles.busy;
                let mut all = Vec::new();
                for b in &have {
                    ui.horizontal(|ui| {
                        ui.strong(&b.info.name);
                        ui.label(&b.info.version);
                        match self.upd.bundles.as_ref().map(|l| l.iter().find(|f| f.0 == b.info.id)) {
                            None => drop(ui.spinner()),
                            Some(Some((_, Ok(n)))) if newer(&n.version, &b.info.version) => {
                                ui.label(format!("→ {}", n.version));
                                if ui.add_enabled(free, egui::Button::new(t("Update"))).on_hover_text(&n.url).clicked() {
                                    fetch = vec![n.url.clone()];
                                }
                                all.push(n.url.clone());
                            }
                            Some(Some((_, Ok(_)))) => drop(ui.label(t("newest version"))),
                            Some(Some((_, Err(e)))) => drop(ui.label(t("couldn't look on GitHub")).on_hover_text(e)),
                            // It doesn't say where it comes from.
                            Some(None) => {}
                        }
                    });
                }
                if all.len() > 1 && ui.add_enabled(free, egui::Button::new(t("Update all"))).clicked() {
                    fetch = all;
                }
                if self.bundles.busy {
                    ui.horizontal(|ui| (ui.spinner(), ui.label(&self.bundles.msg)));
                } else if !self.bundles.msg.is_empty() {
                    ui.label(&self.bundles.msg);
                }
            }
            ui.separator();
            ui.small("Checking at start and installing by itself: Settings (the gear at the top) > Updates.");
        });
        self.upd.open = open;
        if !fetch.is_empty() {
            // One after the other; one that fails doesn't stop the rest.
            self.bundle_work(ctx, move |say| Ok(fetch.iter().map(|u| crate::bundle::fetch(u, say).unwrap_or_else(|e| e)).collect::<Vec<_>>().join(" ")));
        }
        match action {
            Some("install") => {
                let r = self.upd.found.clone();
                self.spawn_update(ctx, r, false);
            }
            Some("check") => self.spawn_update(ctx, None, false),
            Some("restart") => {
                RESTART.store(true, std::sync::atomic::Ordering::SeqCst);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            _ => {}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("v0.3.10", "0.3.9"));
        assert!(newer("0.4.0", "0.3.3"));
        assert!(!newer("v0.3.3", "0.3.3"));
        assert!(!newer("0.3.2", "0.3.3"));
        assert!(newer("1.0", "0.9.9"));
        assert!(newer("v0.3.10.1", "0.3.10") && !newer("v0.3.10.1", "0.3.10+1") && newer("0.3.11", "0.3.10+1"));
    }

    #[test]
    fn admin_script_quotes_paths() {
        let s = admin_script(Path::new(r"C:\Program Files\Brick's\brickcraft.exe"), Path::new(r"C:\x\old.exe"), Path::new(r"C:\t\new.exe"));
        assert!(s.contains(r"Move-Item -LiteralPath 'C:\Program Files\Brick''s\brickcraft.exe' -Destination 'C:\x\old.exe' -Force"));
        assert!(s.contains(r"Copy-Item -LiteralPath 'C:\t\new.exe' -Destination 'C:\Program Files\Brick''s\brickcraft.exe' -Force"));
    }

    #[test]
    fn replace_moves_the_old_program_aside() {
        let d = std::env::temp_dir().join(format!("bc-upd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (exe, new) = (d.join("brickcraft.exe"), d.join("new.exe"));
        let mut prog = b"MZ".to_vec();
        prog.resize(1_200_000, 1);
        std::fs::write(&exe, b"MZ old").unwrap();
        std::fs::write(&new, &prog).unwrap();
        replace(&exe, &new).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap().len(), 1_200_000);
        assert_eq!(std::fs::read(d.join("brickcraft-old.exe")).unwrap(), b"MZ old");
        // A broken download is refused and changes nothing.
        std::fs::write(&new, b"<html>not found</html>").unwrap();
        assert!(replace(&exe, &new).is_err());
        assert_eq!(std::fs::read(&exe).unwrap().len(), 1_200_000);
        let _ = std::fs::remove_dir_all(&d);
    }
}
