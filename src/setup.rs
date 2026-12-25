//! BrickCraft Setup: the same program, started as `BrickCraft-Setup.exe` (or with `--setup`),
//! installs itself. The person picks the install folder and the parts library: the official
//! LDraw library downloaded from library.ldraw.org (no Studio needed), one already on the
//! computer, or Studio's. It adds Start menu / desktop shortcuts and an entry in Windows'
//! installed apps whose Uninstall runs `brickcraft.exe --uninstall`.
//!
//! Window-free: `--install <folder> [--library <folder>] [--download-library] [--custom-parts
//! <folder>] [--portable]` and `--download-library <folder>`.

use eframe::egui;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

/// The official LDraw parts library, complete (about 137 MB, CC BY 4.0).
pub const LDRAW_ZIP: &str = "https://library.ldraw.org/library/updates/complete.zip";
const LDRAW_MB: f32 = 137.0;
const UNINSTALL_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\BrickCraft";

fn local() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

/// Where BrickCraft goes by default (the folder install.ps1 and MCP clients use).
pub fn default_dir() -> PathBuf {
    local().join("BrickCraft")
}

pub fn default_library() -> PathBuf {
    local().join("BrickCraft").join("ldraw")
}

fn quiet(mut c: Command) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.stdin(std::process::Stdio::null());
    c
}

pub struct Plan {
    pub dir: PathBuf,
    pub library: Option<PathBuf>,
    pub download: bool,
    pub custom: Option<PathBuf>,
    /// BrickLink Studio's install folder: its connection and collision data is read from there.
    pub studio: Option<PathBuf>,
    /// Start menu and desktop shortcuts, and the installed-apps entry.
    pub shortcuts: bool,
    pub desktop: bool,
}

/// Whether `dir` holds an LDraw library.
pub fn has_library(dir: &Path) -> bool {
    dir.join("parts").join("3001.dat").is_file()
}

/// Downloads the official LDraw library into `dir` (skipped when one is already there).
pub fn download_library(dir: &Path, say: &dyn Fn(String, Option<f32>)) -> Result<(), String> {
    if has_library(dir) {
        say(format!("The LDraw library is already in {}", dir.display()), Some(1.0));
        return Ok(());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("couldn't make {}: {e}", dir.display()))?;
    let zip = std::env::temp_dir().join(format!("brickcraft-ldraw-{}.zip", std::process::id()));
    let mut c = Command::new("curl");
    c.args(["-sSfL", "--max-time", "3600", "-A", "BrickCraft-setup", "-o"]).arg(&zip).arg(LDRAW_ZIP);
    let mut child = quiet(c).stderr(std::process::Stdio::piped()).spawn().map_err(|e| format!("couldn't start curl to download the library: {e}"))?;
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        let mb = std::fs::metadata(&zip).map(|m| m.len() as f32 / 1e6).unwrap_or(0.0);
        say(format!("Downloading the official LDraw parts library: {mb:.0} of about {LDRAW_MB:.0} MB"), Some((mb / LDRAW_MB).min(0.99) * 0.7));
        std::thread::sleep(std::time::Duration::from_millis(250));
    };
    if !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut e, &mut err);
        }
        let _ = std::fs::remove_file(&zip);
        return Err(format!("the download from library.ldraw.org failed: {}", err.trim()));
    }
    let done = unpack_library(&zip, dir, say);
    let _ = std::fs::remove_file(&zip);
    done?;
    if !has_library(dir) {
        return Err("the downloaded file didn't hold the LDraw parts".into());
    }
    say(format!("The LDraw library is in {}", dir.display()), Some(1.0));
    Ok(())
}

/// Unpacks complete.zip (whose files sit under `ldraw/`) into `dir`.
fn unpack_library(zip: &Path, dir: &Path, say: &dyn Fn(String, Option<f32>)) -> Result<(), String> {
    let f = std::fs::File::open(zip).map_err(|e| e.to_string())?;
    let mut za = zip::ZipArchive::new(f).map_err(|e| format!("the download is not a zip file: {e}"))?;
    let n = za.len();
    for i in 0..n {
        let mut e = za.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = e.enclosed_name() else { continue };
        let rel = rel.strip_prefix("ldraw").map(Path::to_path_buf).unwrap_or(rel);
        let out = dir.join(&rel);
        if e.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let mut w = std::fs::File::create(&out).map_err(|e| format!("couldn't write {}: {e}", out.display()))?;
        std::io::copy(&mut e, &mut w).map_err(|e| e.to_string())?;
        if i % 500 == 0 {
            say(format!("Unpacking the library: {} of {n} files", i + 1), Some(0.7 + 0.3 * i as f32 / n as f32));
        }
    }
    Ok(())
}

fn powershell(script: &str, env: &[(&str, &Path)]) -> Result<(), String> {
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    for (k, v) in env {
        c.env(k, v);
    }
    let out = quiet(c).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

fn reg(args: &[&str]) -> Result<(), String> {
    let mut c = Command::new("reg");
    c.args(args);
    let out = quiet(c).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

/// A key's default value; None when there is none.
fn reg_value(key: &str) -> Option<String> {
    let mut c = Command::new("reg");
    c.args(["query", key, "/ve"]);
    let out = quiet(c).output().ok().filter(|o| o.status.success())?;
    let v = String::from_utf8_lossy(&out.stdout).split_once("REG_SZ")?.1.trim().to_string();
    // "(value not set)", in the language of this Windows.
    (!v.is_empty() && !v.starts_with('(')).then_some(v)
}

/// Where Windows keeps what opens which files, for this person only.
const CLASSES: &str = r"HKCU\Software\Classes";
/// BrickCraft's name for bundles there.
const BRICK: &str = "BrickCraft.brick";

/// Makes Windows open `.brick` files in the BrickCraft at `exe`, unless another copy that is still
/// there does already. A program that has them already keeps them; "Open with" then offers BrickCraft.
fn open_brick_files(root: &str, exe: &Path) -> Result<(), String> {
    let (kind, ext) = (format!(r"{root}\{BRICK}"), format!(r"{root}\.brick"));
    let command = format!(r"{kind}\shell\open\command");
    if reg_value(&command).and_then(|c| Some(Path::new(c.split('"').nth(1)?).is_file())) == Some(true) {
        return Ok(());
    }
    let set = |key: &str, v: &str| reg(&["add", key, "/ve", "/t", "REG_SZ", "/d", v, "/f"]);
    set(&kind, "Bundle of parts for BrickCraft")?;
    set(&format!(r"{kind}\DefaultIcon"), &format!("\"{}\",0", exe.display()))?;
    set(&command, &format!("\"{}\" \"%1\"", exe.display()))?;
    reg(&["add", &format!(r"{ext}\OpenWithProgids"), "/v", BRICK, "/t", "REG_SZ", "/f"])?;
    if reg_value(&ext).is_none_or(|v| v == BRICK) {
        set(&ext, BRICK)?;
    }
    #[cfg(windows)]
    {
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn SHChangeNotify(event: i32, flags: u32, a: *const u8, b: *const u8);
        }
        // SHCNE_ASSOCCHANGED: Explorer shows the icon at once.
        unsafe { SHChangeNotify(0x0800_0000, 0, std::ptr::null(), std::ptr::null()) };
    }
    Ok(())
}

/// At the start of the person's own BrickCraft, so a copy that was only updated opens them too.
pub fn brick_files_at_start() {
    std::thread::spawn(|| {
        // Not a copy that was just built.
        if let Some(exe) = std::env::current_exe().ok().filter(|e| !e.iter().any(|p| p == "target")) {
            let _ = open_brick_files(CLASSES, &exe);
        }
    });
}

const SHORTCUTS_PS: &str = r#"$w = New-Object -ComObject WScript.Shell
foreach ($d in @([Environment]::GetFolderPath('Programs')) + $(if ($env:BC_DESKTOP) { @([Environment]::GetFolderPath('Desktop')) } else { @() })) {
  $s = $w.CreateShortcut((Join-Path $d 'BrickCraft.lnk')); $s.TargetPath = $env:BC_EXE; $s.WorkingDirectory = $env:BC_DIR; $s.IconLocation = $env:BC_EXE; $s.Save()
}"#;

const REMOVE_SHORTCUTS_PS: &str = r#"foreach ($d in [Environment]::GetFolderPath('Programs'), [Environment]::GetFolderPath('Desktop')) { Remove-Item -LiteralPath (Join-Path $d 'BrickCraft.lnk') -ErrorAction SilentlyContinue }"#;

/// Installs BrickCraft as `plan` says; returns the installed program.
pub fn install(plan: &Plan, say: &dyn Fn(String, Option<f32>)) -> Result<PathBuf, String> {
    say(format!("Copying BrickCraft to {}", plan.dir.display()), Some(0.0));
    std::fs::create_dir_all(&plan.dir).map_err(|e| format!("couldn't make {}: {e}", plan.dir.display()))?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = plan.dir.join("brickcraft.exe");
    let same = std::fs::canonicalize(&me).ok().zip(std::fs::canonicalize(&exe).ok()).is_some_and(|(a, b)| a == b);
    if !same {
        if exe.exists() {
            // A running copy can't be overwritten, only moved aside.
            crate::update::replace(&exe, &me)?;
        } else {
            std::fs::copy(&me, &exe).map_err(|e| format!("couldn't copy the program: {e}"))?;
        }
    }
    if let Some(lib) = &plan.library {
        if plan.download {
            download_library(lib, say)?;
        } else if !has_library(lib) {
            return Err(format!("{} holds no LDraw library (no parts\\3001.dat)", lib.display()));
        }
    }
    let mut s = crate::load_settings();
    if let Some(lib) = &plan.library {
        s["ldraw"] = lib.display().to_string().into();
        if plan.download {
            s["ldraw_downloaded"] = lib.display().to_string().into();
        }
    }
    if let Some(c) = &plan.custom {
        s["custom_parts"] = c.display().to_string().into();
    }
    if let Some(d) = &plan.studio {
        if !crate::ldraw::is_studio(d) {
            return Err(format!("{} is not a BrickLink Studio folder (no ldraw\\parts inside)", d.display()));
        }
        s["studio_dir"] = d.display().to_string().into();
    }
    s["install_dir"] = plan.dir.display().to_string().into();
    crate::save_settings(&s);
    if plan.shortcuts {
        say("Adding shortcuts".into(), None);
        let desk = if plan.desktop { Path::new("1") } else { Path::new("") };
        powershell(SHORTCUTS_PS, &[("BC_EXE", &exe), ("BC_DIR", &plan.dir), ("BC_DESKTOP", desk)]).map_err(|e| format!("couldn't add the shortcuts: {e}"))?;
        let (e, d) = (exe.display().to_string(), plan.dir.display().to_string());
        let un = format!("\"{e}\" --uninstall");
        let ver = crate::update::shown();
        for (k, v) in [("DisplayName", "BrickCraft"), ("DisplayVersion", ver.as_str()), ("Publisher", "BrickCraft"), ("DisplayIcon", e.as_str()), ("InstallLocation", d.as_str()), ("UninstallString", un.as_str())] {
            reg(&["add", UNINSTALL_KEY, "/v", k, "/t", "REG_SZ", "/d", v, "/f"])?;
        }
        for k in ["NoModify", "NoRepair"] {
            reg(&["add", UNINSTALL_KEY, "/v", k, "/t", "REG_DWORD", "/d", "1", "/f"])?;
        }
    }
    if plan.shortcuts {
        open_brick_files(CLASSES, &exe)?;
    }
    say("BrickCraft is installed.".into(), Some(1.0));
    Ok(exe)
}

/// `--uninstall`: asks, then removes the shortcuts, the installed-apps entry and the program
/// (after this process ends), and the downloaded library if the person says so.
fn uninstall() -> i32 {
    use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
    let ask = |t: &str| MessageDialog::new().set_title("Uninstall BrickCraft").set_description(t).set_level(MessageLevel::Info).set_buttons(MessageButtons::YesNo).show() == MessageDialogResult::Yes;
    if !ask("Remove BrickCraft from this computer? Your models are not touched.") {
        return 1;
    }
    let s = crate::load_settings();
    let lib = s.get("ldraw_downloaded").and_then(|v| v.as_str()).map(PathBuf::from).filter(|p| p.is_dir());
    let drop_lib = lib.as_ref().is_some_and(|l| ask(&format!("Also delete the parts library BrickCraft downloaded ({})?", l.display())));
    let _ = powershell(REMOVE_SHORTCUTS_PS, &[]);
    let _ = reg(&["delete", UNINSTALL_KEY, "/f"]);
    let _ = reg(&["delete", &format!(r"{CLASSES}\{BRICK}"), "/f"]);
    let _ = reg(&["delete", &format!(r"{CLASSES}\.brick\OpenWithProgids"), "/v", BRICK, "/f"]);
    if reg_value(&format!(r"{CLASSES}\.brick")).as_deref() == Some(BRICK) {
        let _ = reg(&["delete", &format!(r"{CLASSES}\.brick"), "/ve", "/f"]);
    }
    let Ok(exe) = std::env::current_exe() else { return 1 };
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    // This program is running: a separate shell removes it once it has closed.
    let mut script = format!("ping -n 3 127.0.0.1 >nul & del /f /q \"{}\" \"{}\\brickcraft-old*.exe\"", exe.display(), dir.display());
    if drop_lib {
        script += &format!(" & rmdir /s /q \"{}\"", lib.unwrap().display());
    }
    script += &format!(" & rmdir \"{}\"", dir.display());
    let mut c = Command::new("cmd");
    c.args(["/c", &script]);
    let _ = quiet(c).spawn();
    0
}

/// Handles the setup start options; `Some(exit code)` when one ran.
pub fn from_args(args: &[String]) -> Option<i32> {
    let has = |f: &str| args.iter().any(|a| a == f);
    let after = |f: &str| args.iter().position(|a| a == f).and_then(|k| args.get(k + 1)).filter(|v| !v.starts_with("--")).map(PathBuf::from);
    let say = |t: String, _: Option<f32>| println!("{t}");
    if has("--uninstall") {
        return Some(uninstall());
    }
    if let Some(dir) = after("--install") {
        let library = after("--library").or_else(|| has("--download-library").then(default_library));
        let plan = Plan { dir, download: has("--download-library"), library, custom: after("--custom-parts"), studio: after("--studio").or_else(crate::ldraw::find_studio), shortcuts: !has("--portable"), desktop: !has("--portable") };
        return Some(match install(&plan, &say) {
            Ok(exe) => {
                println!("installed {}", exe.display());
                0
            }
            Err(e) => {
                eprintln!("{e}");
                1
            }
        });
    }
    if let Some(dir) = after("--download-library") {
        return Some(match download_library(&dir, &say) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("{e}");
                1
            }
        });
    }
    let named_setup = std::env::current_exe().ok().and_then(|e| e.file_stem().map(|s| s.to_string_lossy().to_lowercase())).is_some_and(|s| s.contains("setup"));
    if has("--setup") || named_setup {
        let opts = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([620.0, LOW]).with_resizable(true).with_title("BrickCraft Setup").with_icon(Arc::new(crate::icon_data())),
            ..Default::default()
        };
        let _ = eframe::run_native("BrickCraft Setup", opts, Box::new(|_| Ok(Box::new(SetupApp::new()))));
        return Some(0);
    }
    None
}

// ---------------------------------------------------------------- the window

#[derive(PartialEq, Clone, Copy)]
enum LibChoice {
    Download,
    Existing,
    Studio,
}

#[derive(Default)]
struct Progress {
    text: String,
    frac: Option<f32>,
    result: Option<Result<PathBuf, String>>,
}

struct SetupApp {
    dir: String,
    choice: LibChoice,
    download_to: String,
    existing: String,
    custom: String,
    studio: String,
    shortcuts: bool,
    desktop: bool,
    work: Option<Arc<Mutex<Progress>>>,
    /// Whether the folders are open and the window tall for them, and whether an error has opened them.
    tall: bool,
    shown: bool,
}

/// How tall the window is while the folders are closed.
const LOW: f32 = 300.0;

impl SetupApp {
    fn new() -> Self {
        let found = crate::ldraw::find_ldraw_dir(None, false);
        let studio_dir = crate::ldraw::find_studio();
        let choice = if found.is_some() { LibChoice::Existing } else if studio_dir.is_some() { LibChoice::Studio } else { LibChoice::Download };
        let custom = crate::ldraw::find_custom_parts_dir(None, true).map(|p| p.display().to_string()).unwrap_or_default();
        SetupApp {
            dir: default_dir().display().to_string(),
            choice,
            download_to: default_library().display().to_string(),
            existing: found.map(|p| p.display().to_string()).unwrap_or_default(),
            custom,
            studio: studio_dir.map(|p| p.display().to_string()).unwrap_or_default(),
            shortcuts: true,
            desktop: true,
            work: None,
            tall: false,
            shown: false,
        }
    }

    fn plan(&self) -> Result<Plan, String> {
        let library = match self.choice {
            LibChoice::Download => Some(PathBuf::from(self.download_to.trim())),
            LibChoice::Existing => Some(PathBuf::from(self.existing.trim())).filter(|p| has_library(p)).ok_or("That folder holds no LDraw library (it needs a parts folder with 3001.dat).")?.into(),
            LibChoice::Studio => Some(PathBuf::from(self.studio.trim()).join("ldraw")).filter(|p| has_library(p)).ok_or("Choose BrickLink Studio's folder below (the one with ldraw inside).")?.into(),
        };
        if self.dir.trim().is_empty() {
            return Err("Choose where to install BrickCraft.".into());
        }
        Ok(Plan { dir: PathBuf::from(self.dir.trim()), download: self.choice == LibChoice::Download, library, custom: Some(PathBuf::from(self.custom.trim())).filter(|p| !p.as_os_str().is_empty()), studio: Some(PathBuf::from(self.studio.trim())).filter(|p| crate::ldraw::is_studio(p)), shortcuts: self.shortcuts, desktop: self.shortcuts && self.desktop })
    }
}

fn folder_row(ui: &mut egui::Ui, label: &str, value: &mut String, enabled: bool) {
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal(|ui| {
            ui.label(label);
            ui.add(egui::TextEdit::singleline(value).desired_width(380.0));
            if ui.button(crate::i18n::t("Browse…")).clicked() {
                let mut d = rfd::FileDialog::new();
                if Path::new(value.as_str()).is_dir() {
                    d = d.set_directory(value.as_str());
                }
                if let Some(p) = d.pick_folder() {
                    *value = p.display().to_string();
                }
            }
        });
    });
}

impl eframe::App for SetupApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

impl SetupApp {
    fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading(format!("Install BrickCraft {}", crate::update::shown()));
            ui.add_space(8.0);
            let busy = self.work.as_ref().is_some_and(|w| w.lock().unwrap().result.is_none());
            let done = self.work.as_ref().and_then(|w| w.lock().unwrap().result.clone());
            ui.add_enabled_ui(!busy && !matches!(done, Some(Ok(_))), |ui| {
                ui.label(match self.choice {
                    LibChoice::Download => crate::i18n::t("BrickCraft and all its parts. The parts (about 137 MB) are downloaded from library.ldraw.org. You need no other program.").to_string(),
                    _ => crate::i18n::t("BrickCraft, with the parts already on this computer.").to_string(),
                });
                ui.add_space(10.0);
                ui.checkbox(&mut self.shortcuts, crate::i18n::t("Start menu shortcut and an entry in Windows' installed apps (to uninstall)"));
                ui.add_enabled(self.shortcuts, egui::Checkbox::new(&mut self.desktop, "Desktop shortcut"));
                ui.add_space(10.0);
                // Closed at first: nobody has to choose anything here. A folder that is wrong opens it.
                let wrong = matches!(&done, Some(Err(_))) && !self.shown;
                self.shown |= wrong;
                let more = egui::CollapsingHeader::new(crate::i18n::t("Choose the folders and the parts library")).open(wrong.then_some(true)).show(ui, |ui| {
                    ui.strong(crate::i18n::t("Install folder"));
                    folder_row(ui, "", &mut self.dir, true);
                    ui.add_space(10.0);
                    ui.strong(crate::i18n::t("Parts library"));
                    ui.radio_value(&mut self.choice, LibChoice::Download, format!("Download the official LDraw library (about {LDRAW_MB:.0} MB, from library.ldraw.org)"));
                    folder_row(ui, "    into", &mut self.download_to, self.choice == LibChoice::Download);
                    ui.radio_value(&mut self.choice, LibChoice::Existing, "Use an LDraw library already on this computer");
                    folder_row(ui, "    folder", &mut self.existing, self.choice == LibChoice::Existing);
                    let studio = crate::ldraw::is_studio(Path::new(self.studio.trim()));
                    ui.add_enabled_ui(studio, |ui| {
                        ui.radio_value(&mut self.choice, LibChoice::Studio, "Use BrickLink Studio's library");
                    });
                    ui.add_space(10.0);
                    ui.strong(crate::i18n::t("BrickLink Studio"));
                    folder_row(ui, "", &mut self.studio, true);
                    if studio {
                        ui.small("Found. BrickCraft reads Studio's connection and collision data from here, whichever parts library you use.");
                    } else {
                        ui.small("Not found. If Studio is installed somewhere else, choose its folder (the one with ldraw inside); otherwise leave this empty.");
                    }
                    ui.add_space(10.0);
                    ui.strong(crate::i18n::t("Your own custom parts (optional)"));
                    folder_row(ui, "", &mut self.custom, true);
                    ui.add_space(6.0);
                    ui.small("The LDraw library is free (CC BY 4.0). Studio's connection and collision data only comes with Studio; without it BrickCraft works out connections from the parts' own shapes.");
                });
                if self.tall != more.fully_open() && (more.fully_open() || more.fully_closed()) {
                    self.tall = more.fully_open();
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(620.0, if self.tall { 680.0 } else { LOW })));
                }
            });
            ui.add_space(12.0);
            if let Some(w) = &self.work {
                let p = w.lock().unwrap();
                ui.label(&p.text);
                if busy {
                    match p.frac {
                        Some(f) => drop(ui.add(egui::ProgressBar::new(f).show_percentage())),
                        None => drop(ui.spinner()),
                    }
                }
                if let Some(Err(e)) = &p.result {
                    ui.colored_label(egui::Color32::from_rgb(200, 60, 40), e);
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| match &done {
                Some(Ok(exe)) => {
                    if ui.button(crate::i18n::t("Start BrickCraft")).clicked() {
                        let _ = Command::new(exe).current_dir(exe.parent().unwrap_or(Path::new("."))).spawn();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if ui.button(crate::i18n::t("Close")).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                _ => {
                    if ui.add_enabled(!busy, egui::Button::new(crate::i18n::t("Install"))).clicked() {
                        match self.plan() {
                            Ok(plan) => {
                                let w = Arc::new(Mutex::new(Progress::default()));
                                self.work = Some(w.clone());
                                let ctx = ctx.clone();
                                std::thread::spawn(move || {
                                    let say = |t: String, f: Option<f32>| {
                                        let mut g = w.lock().unwrap();
                                        g.text = t;
                                        g.frac = f;
                                        ctx.request_repaint();
                                    };
                                    let r = install(&plan, &say);
                                    let mut g = w.lock().unwrap();
                                    if let Err(e) = &r {
                                        g.text = "The install didn't finish.".into();
                                        let _ = e;
                                    }
                                    g.result = Some(r);
                                    ctx.request_repaint();
                                });
                            }
                            Err(e) => self.work = Some(Arc::new(Mutex::new(Progress { result: Some(Err(e)), ..Default::default() }))),
                        }
                    }
                    if ui.add_enabled(!busy, egui::Button::new(crate::i18n::t("Cancel"))).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The folders are closed at first and open with a click or when one is wrong; the window grows for them.
    #[test]
    fn the_folders_open_with_a_click_or_when_one_is_wrong() {
        let app = || SetupApp { dir: "C:/x".into(), choice: LibChoice::Download, download_to: "C:/x/ldraw".into(), existing: String::new(), custom: String::new(), studio: String::new(), shortcuts: true, desktop: true, work: None, tall: false, shown: false };
        // Frames of a third of a second; at each of `clicks` the word that holds this text is clicked.
        let run = |app: &mut SetupApp, clicks: &[&str]| {
            let ctx = egui::Context::default();
            let (mut texts, mut heights, mut time) = (Vec::<(String, egui::Rect)>::new(), Vec::new(), 0.0);
            for step in [None].into_iter().chain(clicks.iter().map(Some)) {
                let at = step.map(|w| texts.iter().find(|t| t.0.contains(*w)).unwrap_or_else(|| panic!("no {w} in {texts:?}")).1.center());
                for k in 0..6 {
                    time += 0.3;
                    let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(620.0, 700.0))), time: Some(time), ..Default::default() };
                    if let (Some(pos), true) = (at, k < 2) {
                        input.events = vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: k == 0, modifiers: Default::default() }];
                    }
                    let out = ctx.run_ui(input, |ui| app.show(ui));
                    heights.extend(out.viewport_output.values().flat_map(|v| &v.commands).filter_map(|c| if let egui::ViewportCommand::InnerSize(s) = c { Some(s.y) } else { None }));
                    texts = out.shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some((t.galley.text().to_string(), t.visual_bounding_rect())) } else { None }).collect();
                }
            }
            (texts.into_iter().map(|t| t.0).collect::<Vec<_>>().join("|"), heights)
        };
        let (closed, heights) = run(&mut app(), &[]);
        assert!(closed.contains("137 MB") && closed.contains("Install") && !closed.contains("Install folder") && heights.is_empty(), "{closed} {heights:?}");
        let (open, heights) = run(&mut app(), &["Choose the folders"]);
        assert!(open.contains("Install folder") && open.contains("BrickLink Studio") && open.contains("CC BY 4.0") && heights == [680.0], "{open} {heights:?}");
        let (shut, heights) = run(&mut app(), &["Choose the folders", "Choose the folders"]);
        assert!(!shut.contains("Install folder") && heights == [680.0, LOW], "{shut} {heights:?}");
        let mut wrong = SetupApp { choice: LibChoice::Existing, existing: "C:/nothing here".into(), ..app() };
        wrong.work = Some(Arc::new(Mutex::new(Progress { result: Some(Err(wrong.plan().err().expect("no such library"))), ..Default::default() })));
        let (said, heights) = run(&mut wrong, &[]);
        assert!(said.contains("Install folder") && said.contains("holds no LDraw library") && heights == [680.0], "{said} {heights:?}");
    }

    /// complete.zip keeps its files under `ldraw/`: they are unpacked straight into the folder.
    #[test]
    fn library_zip_unpacks_without_its_top_folder() {
        let d = std::env::temp_dir().join(format!("bc-setup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let zp = d.join("complete.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            z.add_directory("ldraw/parts/", o).unwrap();
            z.start_file("ldraw/parts/3001.dat", o).unwrap();
            std::io::Write::write_all(&mut z, b"0 Brick  2 x  4\n").unwrap();
            z.start_file("ldraw/LDConfig.ldr", o).unwrap();
            z.finish().unwrap();
        }
        let lib = d.join("lib");
        unpack_library(&zp, &lib, &|_, _| {}).unwrap();
        assert!(has_library(&lib) && lib.join("LDConfig.ldr").is_file());
        // Already there: nothing is downloaded.
        assert!(download_library(&lib, &|_, _| {}).is_ok());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(windows)]
    #[test]
    fn brick_files_open_in_the_copy_that_is_there() {
        // A key of its own, not the one Windows looks in.
        let root = format!(r"HKCU\Software\BrickCraft-test-{}", std::process::id());
        let dir = std::env::temp_dir().join(format!("bc assoc {}", std::process::id()));
        let copy = |n: &str| {
            let e = dir.join(n).join("brickcraft.exe");
            std::fs::create_dir_all(e.parent().unwrap()).and_then(|_| std::fs::write(&e, b"")).unwrap();
            e
        };
        let (a, b, c) = (copy("a"), copy("b"), copy("c"));
        let opens = |e: &Path| reg_value(&format!(r"{root}\{BRICK}\shell\open\command")) == Some(format!("\"{}\" \"%1\"", e.display()));
        let ext = format!(r"{root}\.brick");
        open_brick_files(&root, &a).unwrap();
        let first = (opens(&a), reg_value(&ext));
        open_brick_files(&root, &b).unwrap();
        let second = opens(&a);
        std::fs::remove_file(&a).unwrap();
        open_brick_files(&root, &b).unwrap();
        let third = opens(&b);
        // Another program has them.
        reg(&["add", &ext, "/ve", "/t", "REG_SZ", "/d", "Other.brick", "/f"]).unwrap();
        std::fs::remove_file(&b).unwrap();
        open_brick_files(&root, &c).unwrap();
        let fourth = (opens(&c), reg_value(&ext));
        reg(&["delete", &root, "/f"]).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(first, (true, Some(BRICK.to_string())));
        assert!(second, "a copy that is still there keeps them");
        assert!(third, "one that is gone does not");
        assert_eq!(fourth, (true, Some("Other.brick".to_string())));
    }
}
