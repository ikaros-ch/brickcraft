//! The in-app assistant chat. Like Craft Anything, it finds the AI already on this computer and
//! talks to the one you pick, giving it BrickCraft's own tools over the in-app MCP server.
//! Coding agents (Claude Code, OpenCode, Codex, Gemini CLI) are run with their own sign-in;
//! local model servers (Ollama, LM Studio) stay on this computer. BrickCraft holds no accounts or keys.
//! Every agent is limited to BrickCraft's tools; "Allow internet" adds only web search and fetch.

use eframe::egui;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SYSTEM: &str = "You are the assistant inside BrickCraft, a brick (LEGO-style) CAD and instruction editor. \
Use the brickcraft tools to look at, build and change the model and its instruction pages; do the task rather than describe how. \
Look at the model first (model_info, list_parts) when it matters. Keep replies short and plain, and say what you changed.";

// ---------------------------------------------------------------- finding services

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cli {
    Claude,
    OpenCode,
    Codex,
    Gemini,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A coding agent program, run with its own sign-in.
    Cli(Cli, PathBuf),
    /// A local server speaking the OpenAI chat protocol (Ollama, LM Studio): its address.
    Local(String),
    /// Found on this computer but not connected yet.
    Found,
}

#[derive(Clone, Debug)]
pub struct Provider {
    pub label: String,
    pub kind: Kind,
    pub note: String,
    /// Models to pick from (empty: type a name; blank = the program's own default).
    pub models: Vec<String>,
    /// Reasoning effort levels it understands (empty: no such setting).
    pub efforts: &'static [&'static str],
}

fn which(name: &str) -> Option<PathBuf> {
    let exts: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat"] } else { &[""] };
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|d| exts.iter().map(|e| d.join(format!("{name}{e}"))).find(|p| p.is_file()))
}

fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(cmd, 0x0800_0000);
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Runs a program and returns its output, or None if it fails or takes longer than `secs`.
fn capture(exe: &Path, args: &[&str], secs: u64) -> Option<String> {
    let mut cmd = Command::new(exe);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    hide_window(&mut cmd);
    let mut child = cmd.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out.read_to_string(&mut s);
        let _ = tx.send(s);
    });
    match rx.recv_timeout(Duration::from_secs(secs)) {
        Ok(s) => {
            let _ = child.wait();
            Some(s)
        }
        Err(_) => {
            let _ = child.kill();
            None
        }
    }
}

fn opencode_exe() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    which("opencode")
        .or_else(|| which("opencode-cli"))
        .or_else(|| local.map(|l| l.join("Programs/ai.opencode.desktop/resources/opencode-cli.exe")).filter(|p| p.is_file()))
        .or_else(|| home.map(|h| h.join(".opencode/bin/opencode.exe")).filter(|p| p.is_file()))
}

/// Everything usable on this computer. Slow (it asks local servers and OpenCode), so call it from a thread.
pub fn detect() -> Vec<Provider> {
    let mut out = Vec::new();
    if let Some(p) = which("claude") {
        out.push(Provider {
            label: "Claude Code".into(),
            kind: Kind::Cli(Cli::Claude, p),
            note: "your own Claude Code sign-in; messages go to Anthropic".into(),
            models: ["opus", "sonnet", "haiku"].map(String::from).to_vec(),
            efforts: &["low", "medium", "high", "xhigh", "max"],
        });
    }
    if let Some(p) = opencode_exe() {
        let mut models = capture(&p, &["models"], 45).map(|t| t.lines().map(str::trim).filter(|l| l.contains('/') && !l.contains(' ')).map(String::from).collect::<Vec<String>>()).unwrap_or_default();
        models.sort_by_key(|m| (!m.ends_with("-free"), m.clone()));
        out.push(Provider { label: "OpenCode".into(), kind: Kind::Cli(Cli::OpenCode, p), note: "your own OpenCode providers; its free models need no account".into(), models, efforts: &["low", "medium", "high"] });
    }
    if let Some(p) = which("codex") {
        out.push(Provider { label: "Codex".into(), kind: Kind::Cli(Cli::Codex, p), note: "your own Codex sign-in (not tried on this computer yet)".into(), models: Vec::new(), efforts: &["minimal", "low", "medium", "high"] });
    }
    if let Some(p) = which("gemini") {
        out.push(Provider { label: "Gemini CLI".into(), kind: Kind::Cli(Cli::Gemini, p), note: "your own Gemini sign-in (not tried on this computer yet)".into(), models: ["pro", "flash", "flash-lite"].map(String::from).to_vec(), efforts: &[] });
    }
    for (name, addr, path) in [("Ollama", "127.0.0.1:11434", "/api/tags"), ("LM Studio", "127.0.0.1:1234", "/v1/models")] {
        let body = http(addr, "GET", path, None, 2).ok().and_then(|b| serde_json::from_str::<Value>(&b).ok());
        let models: Vec<String> = body
            .map(|v| {
                let list = v.get("models").or(v.get("data")).and_then(Value::as_array).cloned().unwrap_or_default();
                list.iter().filter_map(|m| m.get("name").or(m.get("id")).and_then(Value::as_str).map(String::from)).collect()
            })
            .unwrap_or_default();
        if !models.is_empty() {
            let online = models.iter().any(|m| m.ends_with("-cloud"));
            let note = if online { "models on this computer stay here; *-cloud models run online through your Ollama sign-in" } else { "runs on this computer; nothing is sent out" };
            out.push(Provider { label: name.into(), kind: Kind::Local(addr.into()), note: note.into(), models, efforts: &["low", "medium", "high"] });
        } else if name == "Ollama" && which("ollama").is_some() {
            out.push(Provider { label: "Ollama".into(), kind: Kind::Found, note: "installed but not running, or no model yet: start Ollama and pull a model, then Rescan".into(), models: Vec::new(), efforts: &[] });
        }
    }
    if which("copilot").is_some() {
        out.push(Provider { label: "GitHub Copilot CLI".into(), kind: Kind::Found, note: "found; not connected yet (use Help > Connect AI Assistants)".into(), models: Vec::new(), efforts: &[] });
    }
    out
}

// ---------------------------------------------------------------- tiny HTTP (loopback only)

fn http(addr: &str, method: &str, path: &str, body: Option<&str>, secs: u64) -> Result<String, String> {
    let sa: SocketAddr = addr.parse().map_err(|e| format!("{e}"))?;
    let mut s = TcpStream::connect_timeout(&sa, Duration::from_millis(800)).map_err(|e| e.to_string())?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(secs)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(30)));
    let b = body.unwrap_or("");
    let req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len());
    s.write_all(req.as_bytes()).and_then(|_| s.write_all(b.as_bytes())).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let at = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("no reply")?;
    let head = String::from_utf8_lossy(&raw[..at]).to_ascii_lowercase();
    let status: u16 = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let mut body = raw[at + 4..].to_vec();
    if head.contains("transfer-encoding: chunked") {
        let (mut out, mut rest) = (Vec::new(), &body[..]);
        while let Some(p) = rest.windows(2).position(|w| w == b"\r\n") {
            let n = usize::from_str_radix(String::from_utf8_lossy(&rest[..p]).split(';').next().unwrap_or("").trim(), 16).unwrap_or(0);
            if n == 0 || rest.len() < p + 2 + n {
                break;
            }
            out.extend_from_slice(&rest[p + 2..p + 2 + n]);
            rest = rest.get(p + 2 + n + 2..).unwrap_or(&[]);
        }
        body = out;
    }
    let text = String::from_utf8_lossy(&body).into_owned();
    if status / 100 != 2 {
        // Servers explain in JSON ({"error":{"message":..}}); show just that.
        let msg = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["error"]["message"].as_str().or(v["error"].as_str()).map(String::from));
        return Err(msg.unwrap_or_else(|| format!("HTTP {status}: {}", text.chars().take(300).collect::<String>())));
    }
    Ok(text)
}

// ---------------------------------------------------------------- pictures

/// A picture attached to a message, shrunk and turned into a JPEG (what every service accepts).
#[derive(Clone)]
pub struct Img {
    pub name: String,
    pub jpeg: Vec<u8>,
    /// A file copy for programs that take a path.
    pub path: PathBuf,
}

impl Img {
    fn b64(&self) -> String {
        crate::mcp::base64(&self.jpeg)
    }
}

pub fn prepare_image(bytes: &[u8], name: &str) -> Result<Img, String> {
    let img = image::load_from_memory(bytes).map_err(|e| format!("{name}: not a picture ({e})"))?;
    let img = if img.width().max(img.height()) > 1568 { img.resize(1568, 1568, image::imageops::FilterType::Triangle) } else { img };
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85).encode_image(&img.to_rgb8()).map_err(|e| e.to_string())?;
    static N: AtomicU32 = AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!("brickcraft-chat-{}-{}.jpg", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    std::fs::write(&path, &jpeg).map_err(|e| e.to_string())?;
    Ok(Img { name: name.to_string(), jpeg, path })
}

// ---------------------------------------------------------------- running a turn

enum Ev {
    Text(String),
    Tool(String),
    Session(String),
    History(Vec<Value>),
    Done,
    Fail(String),
}

/// Everything one message needs.
#[derive(Clone)]
struct Turn {
    text: String,
    imgs: Vec<Img>,
    model: String,
    effort: String,
    internet: bool,
    /// The in-app MCP server.
    url: String,
    session: Option<String>,
    /// The last exchanges, for programs that don't keep a session of their own.
    recap: String,
}

fn temp_file(name: &str, content: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("brickcraft-chat-{}-{name}", std::process::id()));
    let _ = std::fs::write(&p, content);
    p
}

/// Starts the program and feeds its output lines to `on_line` (true = it said it finished).
/// `exit_ok_done`: a clean exit also counts as finished (programs with no final event).
fn stream(mut cmd: Command, stdin: Option<Vec<u8>>, pid: &AtomicU32, tx: &Sender<Ev>, name: &str, exit_ok_done: bool, mut on_line: impl FnMut(&Value, &Sender<Ev>) -> bool) {
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if cmd.get_current_dir().is_none() {
        cmd.current_dir(std::env::temp_dir());
    }
    hide_window(&mut cmd);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return drop(tx.send(Ev::Fail(format!("could not start {name}: {e}")))),
    };
    pid.store(child.id(), Ordering::SeqCst);
    let err = Arc::new(Mutex::new(String::new()));
    if let Some(mut e) = child.stderr.take() {
        let err = err.clone();
        std::thread::spawn(move || {
            let mut b = [0u8; 4096];
            while let Ok(n) = e.read(&mut b) {
                if n == 0 {
                    break;
                }
                let mut s = err.lock().unwrap();
                if s.len() < 4000 {
                    s.push_str(&String::from_utf8_lossy(&b[..n]));
                }
            }
        });
    }
    if let Some(mut si) = child.stdin.take() {
        let _ = si.write_all(&stdin.unwrap_or_default());
    }
    let mut finished = false;
    for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
        if let Ok(v) = serde_json::from_str::<Value>(&line) {
            finished |= on_line(&v, tx);
        }
    }
    let ok = child.wait().map(|s| s.success()).unwrap_or(false);
    pid.store(0, Ordering::SeqCst);
    if finished {
        return;
    }
    if ok && exit_ok_done {
        let _ = tx.send(Ev::Done);
    } else {
        let why = err.lock().unwrap().trim().lines().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" ");
        let _ = tx.send(Ev::Fail(if why.is_empty() { format!("{name} stopped without an answer (is it signed in? run it once in a terminal)") } else { format!("{name}: {why}") }));
    }
}

// ---- Claude Code

fn claude_args(t: &Turn, cfg: &Path) -> Vec<String> {
    let mut a: Vec<String> = ["-p", "--output-format", "stream-json", "--verbose", "--input-format", "stream-json"].map(String::from).to_vec();
    let mut allow = vec!["mcp__brickcraft__*".to_string()];
    a.push("--tools".into());
    if t.internet {
        a.push("WebSearch,WebFetch".into());
        allow.extend(["WebSearch".into(), "WebFetch".into()]);
    } else {
        a.push(String::new());
    }
    a.push("--allowedTools".into());
    a.extend(allow);
    a.extend(["--strict-mcp-config".into(), "--mcp-config".into(), cfg.display().to_string(), "--append-system-prompt".into(), SYSTEM.into()]);
    for (flag, v) in [("--model", &t.model), ("--effort", &t.effort)] {
        if !v.is_empty() {
            a.extend([flag.into(), v.clone()]);
        }
    }
    if let Some(s) = &t.session {
        a.extend(["--resume".into(), s.clone()]);
    }
    a
}

fn claude_input(t: &Turn) -> Vec<u8> {
    let mut content: Vec<Value> = t.imgs.iter().map(|i| json!({ "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": i.b64() } })).collect();
    content.push(json!({ "type": "text", "text": t.text }));
    format!("{}\n", json!({ "type": "user", "message": { "role": "user", "content": content } })).into_bytes()
}

fn claude_error(v: &Value) -> String {
    let errs = v["errors"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("; ")).unwrap_or_default();
    [v["result"].as_str().unwrap_or(""), errs.as_str(), v["subtype"].as_str().unwrap_or("")].into_iter().find(|s| !s.is_empty()).map_or("Claude Code reported an error".into(), |s| format!("Claude Code: {s}"))
}

fn claude_line(v: &Value, tx: &Sender<Ev>) -> bool {
    match v["type"].as_str() {
        Some("assistant") => {
            for c in v["message"]["content"].as_array().into_iter().flatten() {
                match c["type"].as_str() {
                    Some("text") => drop(tx.send(Ev::Text(c["text"].as_str().unwrap_or("").to_string()))),
                    Some("tool_use") => drop(tx.send(Ev::Tool(c["name"].as_str().unwrap_or("").trim_start_matches("mcp__brickcraft__").to_string()))),
                    _ => {}
                }
            }
            false
        }
        Some("result") => {
            if let Some(s) = v["session_id"].as_str() {
                let _ = tx.send(Ev::Session(s.to_string()));
            }
            let _ = tx.send(if v["is_error"].as_bool() == Some(true) { Ev::Fail(claude_error(v)) } else { Ev::Done });
            true
        }
        _ => false,
    }
}

fn run_claude(exe: PathBuf, t: Turn, tx: Sender<Ev>, pid: Arc<AtomicU32>) {
    let cfg = temp_file("claude-mcp.json", &json!({ "mcpServers": { "brickcraft": { "type": "http", "url": t.url } } }).to_string());
    let mut cmd = Command::new(exe);
    cmd.args(claude_args(&t, &cfg));
    stream(cmd, Some(claude_input(&t)), &pid, &tx, "Claude Code", false, claude_line);
}

// ---- OpenCode

fn opencode_config(t: &Turn) -> Value {
    // Each built-in tool is denied by name: a blanket "*": "deny" leaves a model with no tools
    // at all, which OpenCode's free models refuse ("free usage limit reached").
    let mut perm = json!({ "brickcraft_*": "allow" });
    for tool in ["bash", "edit", "write", "patch", "read", "glob", "grep", "list", "task", "todowrite", "todoread", "skill", "webfetch", "websearch", "external_directory"] {
        perm[tool] = json!(if t.internet && tool.starts_with("web") { "allow" } else { "deny" });
    }
    json!({ "mcp": { "brickcraft": { "type": "remote", "url": t.url, "enabled": true } }, "permission": perm })
}

fn opencode_line(v: &Value, tx: &Sender<Ev>) -> bool {
    if let Some(s) = v["sessionID"].as_str() {
        let _ = tx.send(Ev::Session(s.to_string()));
    }
    let part = &v["part"];
    match v["type"].as_str() {
        Some("text") => {
            if let Some(t) = part["text"].as_str().filter(|t| !t.trim().is_empty()) {
                let _ = tx.send(Ev::Text(t.to_string()));
            }
        }
        Some("tool_use") | Some("tool") => {
            // OpenCode reports a call once, when it has finished (or failed).
            let st = part["state"]["status"].as_str().unwrap_or("");
            if st == "completed" || st == "error" {
                let n = part["tool"].as_str().unwrap_or("tool");
                let _ = tx.send(Ev::Tool(n.trim_start_matches("brickcraft_").to_string()));
            }
        }
        Some("error") => {
            let m = v["error"]["data"]["message"].as_str().or(v["error"]["message"].as_str()).or(v["error"]["name"].as_str()).unwrap_or("OpenCode reported an error");
            let hint = if m.to_lowercase().contains("limit") { " (Pick another model in the Model box: each model ending in -free has its own limit.)" } else { "" };
            let _ = tx.send(Ev::Fail(format!("{m}{hint}")));
            return true;
        }
        _ => {}
    }
    false
}

fn opencode_args(t: &Turn) -> Vec<String> {
    // --standalone: its own server, so the config below applies (the background service has its own).
    let mut a: Vec<String> = ["--standalone", "run", "--format", "json"].map(String::from).to_vec();
    if !t.model.is_empty() {
        let m = if t.effort.is_empty() { t.model.clone() } else { format!("{}#{}", t.model, t.effort) };
        a.extend(["-m".into(), m]);
    }
    if let Some(s) = &t.session {
        a.extend(["-s".into(), s.clone()]);
    }
    for i in &t.imgs {
        a.extend(["-f".into(), i.path.display().to_string()]);
    }
    // OpenCode has no system-prompt switch here: the first message of a chat carries it.
    a.push(if t.session.is_none() { format!("{SYSTEM}

{}{}", t.recap, t.text) } else { t.text.clone() });
    a
}

fn run_opencode(exe: PathBuf, t: Turn, tx: Sender<Ev>, pid: Arc<AtomicU32>) {
    let cfg = temp_file("opencode.json", &opencode_config(&t).to_string());
    let mut cmd = Command::new(exe);
    cmd.args(opencode_args(&t)).env("OPENCODE_CONFIG", cfg);
    stream(cmd, None, &pid, &tx, "OpenCode", true, opencode_line);
}

// ---- Codex (documented flags; not tried here)

fn codex_args(t: &Turn) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    if t.internet {
        a.push("--search".into());
    }
    a.extend(["exec", "--json", "--skip-git-repo-check", "-s", "read-only"].map(String::from));
    if !t.model.is_empty() {
        a.extend(["-m".into(), t.model.clone()]);
    }
    if !t.effort.is_empty() {
        a.extend(["-c".into(), format!("model_reasoning_effort=\"{}\"", t.effort)]);
    }
    a.extend(["-c".into(), format!("mcp_servers.brickcraft.url=\"{}\"", t.url)]);
    for i in &t.imgs {
        a.extend(["-i".into(), i.path.display().to_string()]);
    }
    a.push("-".into());
    a
}

fn codex_line(v: &Value, tx: &Sender<Ev>) -> bool {
    let item = &v["item"];
    match v["type"].as_str() {
        Some("thread.started") => {
            if let Some(s) = v["thread_id"].as_str() {
                let _ = tx.send(Ev::Session(s.to_string()));
            }
        }
        Some("item.completed") if item["type"] == "agent_message" => {
            let _ = tx.send(Ev::Text(item["text"].as_str().unwrap_or("").to_string()));
        }
        Some("item.started") if item["type"] == "mcp_tool_call" => {
            let _ = tx.send(Ev::Tool(item["tool"].as_str().unwrap_or("tool").to_string()));
        }
        Some("turn.completed") => {
            let _ = tx.send(Ev::Done);
            return true;
        }
        Some("turn.failed") | Some("error") => {
            let m = v["error"]["message"].as_str().or(v["message"].as_str()).unwrap_or("Codex reported an error");
            let _ = tx.send(Ev::Fail(m.to_string()));
            return true;
        }
        _ => {}
    }
    false
}

fn run_codex(exe: PathBuf, t: Turn, tx: Sender<Ev>, pid: Arc<AtomicU32>) {
    let mut cmd = Command::new(exe);
    cmd.args(codex_args(&t));
    let prompt = format!("{SYSTEM}\n\n{}{}", t.recap, t.text);
    stream(cmd, Some(prompt.into_bytes()), &pid, &tx, "Codex", true, codex_line);
}

// ---- Gemini CLI (documented flags; not tried here)

fn gemini_settings(t: &Turn) -> Value {
    let mut off = vec!["run_shell_command", "write_file", "replace", "read_file", "read_many_files", "glob", "grep_search", "list_directory", "ask_user", "write_todos", "activate_skill"];
    if !t.internet {
        off.extend(["google_web_search", "web_fetch"]);
    }
    json!({ "mcpServers": { "brickcraft": { "httpUrl": t.url, "trust": true } }, "tools": { "exclude": off } })
}

fn gemini_line(v: &Value, tx: &Sender<Ev>) -> bool {
    match v["type"].as_str() {
        Some("init") => {
            if let Some(s) = v["session_id"].as_str() {
                let _ = tx.send(Ev::Session(s.to_string()));
            }
        }
        Some("message") if v["role"] == "assistant" => {
            if let Some(t) = v["content"].as_str().filter(|t| !t.is_empty()) {
                let _ = tx.send(Ev::Text(t.to_string()));
            }
        }
        Some("tool_use") => {
            let n = v["tool_name"].as_str().or(v["name"].as_str()).unwrap_or("tool");
            let _ = tx.send(Ev::Tool(n.trim_start_matches("mcp_brickcraft_").to_string()));
        }
        Some("result") => {
            let bad = v["status"].as_str().is_some_and(|s| s != "success");
            let _ = tx.send(if bad { Ev::Fail(v["error"]["message"].as_str().unwrap_or("Gemini CLI reported an error").to_string()) } else { Ev::Done });
            return true;
        }
        _ => {}
    }
    false
}

fn run_gemini(exe: PathBuf, t: Turn, tx: Sender<Ev>, pid: Arc<AtomicU32>) {
    // Its project settings (the tool list above) are read from the folder it runs in.
    let dir = std::env::temp_dir().join(format!("brickcraft-gemini-{}", std::process::id()));
    let _ = std::fs::create_dir_all(dir.join(".gemini"));
    let _ = std::fs::write(dir.join(".gemini/settings.json"), gemini_settings(&t).to_string());
    let mut prompt = format!("{SYSTEM}\n\n{}{}", t.recap, t.text);
    for i in &t.imgs {
        prompt.push_str(&format!(" @{}", i.path.display()));
    }
    let mut cmd = Command::new(exe);
    cmd.args(["-p", &prompt, "--output-format", "stream-json", "--approval-mode", "default"]).current_dir(&dir);
    if !t.model.is_empty() {
        cmd.args(["-m", &t.model]);
    }
    stream(cmd, None, &pid, &tx, "Gemini CLI", true, gemini_line);
}

// ---- Local OpenAI-style servers

fn strip_tags(html: &str) -> String {
    let (mut out, mut in_tag, mut skip) = (String::new(), false, false);
    let lower = html.to_ascii_lowercase();
    let b = html.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !in_tag && b[i] == b'<' {
            skip = lower[i..].starts_with("<script") || lower[i..].starts_with("<style") || (skip && !(lower[i..].starts_with("</script") || lower[i..].starts_with("</style")));
            in_tag = true;
            out.push(' ');
        } else if in_tag && b[i] == b'>' {
            in_tag = false;
        } else if !in_tag && !skip {
            out.push(b[i] as char);
        }
        i += 1;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn curl(url: &str) -> Result<String, String> {
    let exe = which("curl").ok_or("curl is not installed")?;
    capture(&exe, &["-sL", "--max-time", "20", "-A", "Mozilla/5.0", url], 25).ok_or_else(|| "the page did not load".to_string())
}

fn web_fetch(url: &str) -> String {
    match curl(url) {
        Ok(h) => strip_tags(&h).chars().take(6000).collect(),
        Err(e) => format!("web_fetch failed: {e}"),
    }
}

fn brave_key() -> String {
    std::env::var("BRAVE_API_KEY").ok().filter(|k| !k.is_empty()).unwrap_or_else(|| crate::load_settings()["chat"]["brave_key"].as_str().unwrap_or("").trim().to_string())
}

/// (title, link) pairs from a Brave Search API reply.
fn parse_results(json: &str) -> Vec<(String, String)> {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    if let Some(w) = v["query"]["search"].as_array() {
        return w.iter().take(8).filter_map(|r| r["title"].as_str()).map(|t| (t.to_string(), format!("https://en.wikipedia.org/wiki/{}", t.replace(' ', "_")))).collect();
    }
    v["web"]["results"].as_array().into_iter().flatten().take(8).filter_map(|r| Some((r["title"].as_str()?.to_string(), r["url"].as_str()?.to_string()))).collect()
}

fn web_search(q: &str) -> String {
    let key = brave_key();
    let enc: String = q.bytes().map(|c| if c.is_ascii_alphanumeric() { (c as char).to_string() } else { format!("%{c:02X}") }).collect();
    let Some(exe) = which("curl") else { return "web_search failed: curl is not installed".into() };
    let (url, h) = if key.is_empty() {
        // ponytail: no key = Wikipedia only (open API); a Brave key gives the whole web
        (format!("https://en.wikipedia.org/w/api.php?action=query&list=search&srlimit=8&format=json&srsearch={enc}"), "Accept: application/json".to_string())
    } else {
        (format!("https://api.search.brave.com/res/v1/web/search?count=8&q={enc}"), format!("X-Subscription-Token: {key}"))
    };
    match capture(&exe, &["-sL", "--max-time", "20", "-A", "BrickCraft (brick CAD app)", "-H", "Accept: application/json", "-H", &h, &url], 25) {
        Some(body) => {
            let r = parse_results(&body);
            if r.is_empty() {
                format!("no results ({})", body.chars().take(160).collect::<String>())
            } else {
                r.iter().map(|(t, l)| format!("{t}
{l}")).collect::<Vec<_>>().join("

")
            }
        }
        None => "web_search failed: no answer".into(),
    }
}

fn web_tools() -> Vec<Value> {
    vec![
        json!({ "type": "function", "function": { "name": "web_search", "description": "Search the web; returns result titles and links.", "parameters": { "type": "object", "properties": { "query": { "type": "string" } }, "required": ["query"] } } }),
        json!({ "type": "function", "function": { "name": "web_fetch", "description": "Fetch a web page and return its text.", "parameters": { "type": "object", "properties": { "url": { "type": "string" } }, "required": ["url"] } } }),
    ]
}

fn user_message(t: &Turn) -> Value {
    if t.imgs.is_empty() {
        return json!({ "role": "user", "content": t.text });
    }
    let mut parts: Vec<Value> = t.imgs.iter().map(|i| json!({ "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{}", i.b64()) } })).collect();
    parts.push(json!({ "type": "text", "text": t.text }));
    json!({ "role": "user", "content": parts })
}

fn run_local(base: String, t: Turn, mut history: Vec<Value>, tx: Sender<Ev>, stop: Arc<AtomicBool>) {
    let mcp_addr = t.url.trim_start_matches("http://").split('/').next().unwrap_or("").to_string();
    let mut tools: Vec<Value> = crate::mcp::tool_list()
        .into_iter()
        .map(|x| {
            let d: String = x["description"].as_str().unwrap_or("").chars().take(300).collect();
            json!({ "type": "function", "function": { "name": x["name"], "description": d, "parameters": x["inputSchema"] } })
        })
        .collect();
    if t.internet {
        tools.extend(web_tools());
    }
    history.push(user_message(&t));
    for _ in 0..12 {
        if stop.load(Ordering::SeqCst) {
            return drop(tx.send(Ev::Done));
        }
        let mut msgs = vec![json!({ "role": "system", "content": SYSTEM })];
        msgs.extend(history.iter().cloned());
        let mut body = json!({ "model": t.model, "messages": msgs, "tools": tools, "stream": false });
        if !t.effort.is_empty() {
            body["reasoning_effort"] = json!(t.effort);
        }
        let reply = match http(&base, "POST", "/v1/chat/completions", Some(&body.to_string()), 900).and_then(|x| serde_json::from_str::<Value>(&x).map_err(|e| e.to_string())) {
            Ok(v) => v,
            Err(e) => return drop(tx.send(Ev::Fail(e))),
        };
        let m = reply["choices"][0]["message"].clone();
        if let Some(x) = m["content"].as_str().filter(|x| !x.trim().is_empty()) {
            let _ = tx.send(Ev::Text(x.to_string()));
        }
        let calls = m["tool_calls"].as_array().cloned().unwrap_or_default();
        let mut am = json!({ "role": "assistant", "content": m["content"] });
        if !calls.is_empty() {
            am["tool_calls"] = json!(calls);
        }
        history.push(am);
        if calls.is_empty() {
            let _ = tx.send(Ev::History(history));
            return drop(tx.send(Ev::Done));
        }
        for c in calls {
            let name = c["function"]["name"].as_str().unwrap_or("").to_string();
            let _ = tx.send(Ev::Tool(name.clone()));
            let args = match &c["function"]["arguments"] {
                Value::String(s) => serde_json::from_str(s).unwrap_or(json!({})),
                v => v.clone(),
            };
            let out = match name.as_str() {
                "web_search" if t.internet => web_search(args["query"].as_str().unwrap_or("")),
                "web_fetch" if t.internet => web_fetch(args["url"].as_str().unwrap_or("")),
                _ => {
                    let rpc = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } });
                    match http(&mcp_addr, "POST", "/mcp", Some(&rpc.to_string()), 600).and_then(|x| serde_json::from_str::<Value>(&x).map_err(|e| e.to_string())) {
                        Ok(v) => {
                            let text: Vec<&str> = v["result"]["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
                            let s = if text.is_empty() { v["error"]["message"].as_str().unwrap_or("done").to_string() } else { text.join("\n") };
                            s.chars().take(6000).collect::<String>()
                        }
                        Err(e) => format!("tool call failed: {e}"),
                    }
                }
            };
            history.push(json!({ "role": "tool", "tool_call_id": c["id"], "content": out }));
        }
    }
    let _ = tx.send(Ev::History(history));
    let _ = tx.send(Ev::Fail("stopped after 12 tool rounds".into()));
}

// ---------------------------------------------------------------- the window

#[derive(Clone, Copy, PartialEq)]
enum Who {
    You,
    Bot,
    Tool,
    Err,
}

struct Entry {
    who: Who,
    text: String,
    thumbs: Vec<egui::TextureHandle>,
}

struct Run {
    rx: Receiver<Ev>,
    stop: Arc<AtomicBool>,
    pid: Arc<AtomicU32>,
}

#[derive(Default)]
pub struct Chat {
    pub open: bool,
    providers: Vec<Provider>,
    scan: Option<Receiver<Vec<Provider>>>,
    sel: usize,
    model: String,
    effort: String,
    internet: bool,
    brave_key: String,
    log: Vec<Entry>,
    input: String,
    pending: Vec<(Img, egui::TextureHandle)>,
    run: Option<Run>,
    session: Option<String>,
    history: Vec<Value>,
    loaded: bool,
}

fn thumb(ctx: &egui::Context, img: &Img) -> Option<egui::TextureHandle> {
    let t = image::load_from_memory(&img.jpeg).ok()?.thumbnail(96, 96).to_rgba8();
    let ci = egui::ColorImage::from_rgba_unmultiplied([t.width() as usize, t.height() as usize], t.as_raw());
    Some(ctx.load_texture(&img.name, ci, egui::TextureOptions::LINEAR))
}

impl Chat {
    fn rescan(&mut self) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(detect());
        });
        self.scan = Some(rx);
    }

    fn save_choice(&self) {
        let mut s = crate::load_settings();
        s["chat"] = json!({ "provider": self.providers.get(self.sel).map(|p| p.label.clone()), "model": self.model, "effort": self.effort, "internet": self.internet, "brave_key": self.brave_key });
        crate::save_settings(&s);
    }

    fn stop(&mut self) {
        if let Some(r) = &self.run {
            r.stop.store(true, Ordering::SeqCst);
            let pid = r.pid.load(Ordering::SeqCst);
            if pid != 0 {
                #[cfg(windows)]
                {
                    let mut kill = Command::new("taskkill");
                    kill.args(["/PID", &pid.to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null());
                    hide_window(&mut kill);
                    let _ = kill.spawn();
                }
                #[cfg(not(windows))]
                let _ = Command::new("kill").arg(pid.to_string()).spawn();
            }
        }
    }

    fn new_chat(&mut self) {
        self.stop();
        self.run = None;
        self.log.clear();
        self.session = None;
        self.history.clear();
    }

    fn push(&mut self, who: Who, text: String) {
        self.log.push(Entry { who, text, thumbs: Vec::new() });
    }

    fn add_picture(&mut self, ctx: &egui::Context, bytes: &[u8], name: &str) {
        if self.pending.len() >= 6 {
            return self.push(Who::Err, "At most 6 pictures per message.".into());
        }
        match prepare_image(bytes, name) {
            Ok(img) => {
                if let Some(t) = thumb(ctx, &img) {
                    self.pending.push((img, t));
                }
            }
            Err(e) => self.push(Who::Err, e),
        }
    }

    fn add_file(&mut self, ctx: &egui::Context, p: &Path) {
        match std::fs::read(p) {
            Ok(b) => self.add_picture(ctx, &b, p.file_name().and_then(|n| n.to_str()).unwrap_or("picture")),
            Err(e) => self.push(Who::Err, format!("{}: {e}", p.display())),
        }
    }

    fn send(&mut self, url: &str) {
        let text = self.input.trim().to_string();
        let Some(p) = self.providers.get(self.sel).cloned() else { return };
        if (text.is_empty() && self.pending.is_empty()) || self.run.is_some() || p.kind == Kind::Found {
            return;
        }
        let text = if text.is_empty() { "Look at the attached picture(s).".to_string() } else { text };
        let last: Vec<&Entry> = self.log.iter().filter(|e| matches!(e.who, Who::You | Who::Bot)).rev().take(6).collect();
        let recap = if last.is_empty() {
            String::new()
        } else {
            format!("Earlier in this chat:\n{}\n\nNow: ", last.iter().rev().map(|e| format!("{}: {}", if e.who == Who::You { "User" } else { "You" }, e.text)).collect::<Vec<_>>().join("\n"))
        };
        let (imgs, thumbs): (Vec<Img>, Vec<egui::TextureHandle>) = std::mem::take(&mut self.pending).into_iter().unzip();
        let turn = Turn { text: text.clone(), imgs, model: self.model.trim().to_string(), effort: self.effort.clone(), internet: self.internet, url: url.to_string(), session: self.session.clone(), recap };
        let (tx, rx) = mpsc::channel();
        let (stop, pid) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
        let pid2 = pid.clone();
        match p.kind {
            Kind::Cli(c, exe) => {
                std::thread::spawn(move || match c {
                    Cli::Claude => run_claude(exe, turn, tx, pid2),
                    Cli::OpenCode => run_opencode(exe, turn, tx, pid2),
                    Cli::Codex => run_codex(exe, turn, tx, pid2),
                    Cli::Gemini => run_gemini(exe, turn, tx, pid2),
                });
            }
            Kind::Local(base) => {
                let (h, stop2) = (self.history.clone(), stop.clone());
                std::thread::spawn(move || run_local(base, turn, h, tx, stop2));
            }
            Kind::Found => return,
        }
        self.log.push(Entry { who: Who::You, text, thumbs });
        self.input.clear();
        self.run = Some(Run { rx, stop, pid });
        self.save_choice();
    }

    fn pick(&mut self, i: usize) {
        if i != self.sel {
            // A session id from one program means nothing to another.
            self.session = None;
            self.history.clear();
        }
        self.sel = i;
        self.model.clear();
        self.effort.clear();
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.scan {
            if let Ok(list) = rx.try_recv() {
                let saved = crate::load_settings()["chat"].clone();
                let want = self.providers.get(self.sel).map(|p| p.label.clone()).or_else(|| saved["provider"].as_str().map(String::from));
                let first = !self.loaded;
                self.providers = list;
                self.scan = None;
                self.loaded = true;
                self.sel = want.and_then(|k| self.providers.iter().position(|p| p.label == k)).or_else(|| self.providers.iter().position(|p| p.kind != Kind::Found)).unwrap_or(0);
                if first {
                    self.model = saved["model"].as_str().unwrap_or("").to_string();
                    self.effort = saved["effort"].as_str().unwrap_or("").to_string();
                    self.internet = saved["internet"].as_bool().unwrap_or(false);
                    self.brave_key = saved["brave_key"].as_str().unwrap_or("").to_string();
                }
            }
        }
        let Some(run) = &self.run else { return };
        let (mut done, mut hist) = (false, None);
        for ev in run.rx.try_iter().collect::<Vec<_>>() {
            match ev {
                Ev::Text(t) => self.push(Who::Bot, t),
                Ev::Tool(t) => self.push(Who::Tool, t),
                Ev::Session(s) => self.session = Some(s),
                Ev::History(h) => hist = Some(h),
                Ev::Done => done = true,
                Ev::Fail(e) => {
                    self.push(Who::Err, e);
                    done = true;
                }
            }
        }
        if let Some(h) = hist {
            self.history = h;
        }
        if done {
            self.run = None;
        }
    }

    /// The chat window. `url` is the in-app MCP server (None while it isn't running).
    pub fn window(&mut self, ctx: &egui::Context, url: Option<&str>) {
        if !self.open {
            return;
        }
        if !self.loaded && self.scan.is_none() {
            self.rescan();
        }
        self.poll();
        if self.run.is_some() || self.scan.is_some() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        // Pictures dropped on the window.
        for f in ctx.input(|i| i.raw.dropped_files.clone()).into_iter().filter(|f| !crate::is_brick(f.path())) {
            match f.bytes() {
                Ok(b) => self.add_picture(ctx, &b, f.path().file_name().and_then(|n| n.to_str()).unwrap_or("picture")),
                Err(e) => self.push(Who::Err, e),
            }
        }
        let mut open = true;
        let (mut send, mut stop, mut fresh, mut rescan, mut attach, mut changed) = (false, false, false, false, false, false);
        let prov = self.providers.get(self.sel).cloned();
        egui::Window::new("Assistant").open(&mut open).default_size([480.0, 600.0]).resizable(true).show(ctx, |ui| {
            ui.horizontal(|ui| {
                let label = prov.as_ref().map_or("No assistant found".to_string(), |p| p.label.clone());
                egui::ComboBox::from_id_salt("chat-provider").width(200.0).selected_text(label).show_ui(ui, |ui| {
                    for i in 0..self.providers.len() {
                        let p = self.providers[i].clone();
                        if ui.selectable_label(self.sel == i, &p.label).on_hover_text(&p.note).clicked() {
                            self.pick(i);
                            changed = true;
                        }
                    }
                });
                rescan = ui.button("Rescan").on_hover_text("Look again for AI programs and local model servers on this computer").clicked();
                fresh = ui.button("New chat").clicked();
            });
            if let Some(p) = &prov {
                if p.kind != Kind::Found {
                    ui.horizontal(|ui| {
                        ui.label("Model");
                        if p.models.is_empty() {
                            changed |= ui.add(egui::TextEdit::singleline(&mut self.model).desired_width(150.0).hint_text("default")).changed();
                        } else {
                            let shown = if self.model.is_empty() { "default".to_string() } else { self.model.clone() };
                            egui::ComboBox::from_id_salt("chat-model").width(190.0).selected_text(shown).show_ui(ui, |ui| {
                                changed |= ui.selectable_value(&mut self.model, String::new(), "default").changed();
                                for m in &p.models {
                                    changed |= ui.selectable_value(&mut self.model, m.clone(), m).changed();
                                }
                            });
                        }
                        if !p.efforts.is_empty() {
                            ui.label("Effort");
                            let shown = if self.effort.is_empty() { "default" } else { self.effort.as_str() };
                            egui::ComboBox::from_id_salt("chat-effort").width(80.0).selected_text(shown).show_ui(ui, |ui| {
                                changed |= ui.selectable_value(&mut self.effort, String::new(), "default").changed();
                                for e in p.efforts {
                                    changed |= ui.selectable_value(&mut self.effort, e.to_string(), *e).changed();
                                }
                            });
                        }
                    });
                    changed |= ui.checkbox(&mut self.internet, "Allow internet (web search and fetch)").on_hover_text("Off: the assistant can only use BrickCraft's tools. On: it may also search the web and read pages.").changed();
                    if self.internet && matches!(p.kind, Kind::Local(_)) {
                        ui.horizontal(|ui| {
                            ui.label("Brave Search key");
                            changed |= ui.add(egui::TextEdit::singleline(&mut self.brave_key).password(true).desired_width(180.0).hint_text("optional; empty = Wikipedia only")).changed();
                        });
                    }
                }
                ui.weak(&p.note);
            } else if self.scan.is_some() {
                ui.weak("Looking for AI programs on this computer…");
            } else {
                ui.weak("Install Claude Code, OpenCode, Codex or Gemini CLI, or start Ollama or LM Studio with a model, then press Rescan.");
            }
            ui.separator();
            let h = (ui.available_height() - 140.0).max(80.0);
            egui::ScrollArea::vertical().max_height(h).min_scrolled_height(h).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                if self.log.is_empty() {
                    ui.weak("Ask for something to build or change, attach a picture to copy, or try:");
                    for s in ["Build a small red house with a door and a roof", "Check my model for loose or colliding parts", "Make instruction pages for this model"] {
                        if ui.button(s).clicked() {
                            self.input = s.to_string();
                        }
                    }
                }
                for e in &self.log {
                    match e.who {
                        Who::You => {
                            ui.add_space(4.0);
                            ui.label(egui::RichText::new("You").strong().color(egui::Color32::from_rgb(110, 170, 255)));
                            ui.horizontal_wrapped(|ui| {
                                for t in &e.thumbs {
                                    ui.add(egui::Image::new((t.id(), t.size_vec2() * 0.6)));
                                }
                            });
                            ui.add(egui::Label::new(&e.text).wrap().selectable(true));
                        }
                        Who::Bot => {
                            ui.add_space(4.0);
                            ui.label(egui::RichText::new("Assistant").strong().color(egui::Color32::from_rgb(240, 190, 90)));
                            ui.add(egui::Label::new(&e.text).wrap().selectable(true));
                        }
                        Who::Tool => {
                            ui.weak(format!("› {}", e.text));
                        }
                        Who::Err => {
                            ui.colored_label(egui::Color32::from_rgb(235, 100, 100), &e.text);
                        }
                    }
                }
                if self.run.is_some() {
                    ui.weak("Working…");
                }
            });
            ui.separator();
            if !self.pending.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    let mut drop_at = None;
                    for (i, (img, t)) in self.pending.iter().enumerate() {
                        ui.add(egui::Image::new((t.id(), t.size_vec2() * 0.6)));
                        if ui.small_button("×").on_hover_text(format!("Remove {}", img.name)).clicked() {
                            drop_at = Some(i);
                        }
                    }
                    if let Some(i) = drop_at {
                        let _ = self.pending.remove(i);
                    }
                });
            }
            let edit = ui.add(egui::TextEdit::multiline(&mut self.input).desired_rows(2).desired_width(f32::INFINITY).hint_text("Message (Enter sends, Shift+Enter for a new line; drop pictures here)"));
            // As in other programs' text boxes. The box has to have the keyboard when it arrives.
            edit.context_menu(|ui| {
                use egui::ViewportCommand as V;
                for (name, what) in [("Cut", V::RequestCut), ("Copy", V::RequestCopy), ("Paste", V::RequestPaste)] {
                    if ui.button(crate::i18n::t(name)).clicked() {
                        edit.request_focus();
                        ui.ctx().send_viewport_cmd(what);
                        ui.close();
                    }
                }
            });
            if edit.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift) {
                self.input = self.input.trim_end_matches('\n').to_string();
                send = true;
            }
            ui.horizontal(|ui| {
                let ready = prov.as_ref().is_some_and(|p| p.kind != Kind::Found) && url.is_some() && !(self.input.trim().is_empty() && self.pending.is_empty());
                if self.run.is_some() {
                    stop = ui.button("Stop").clicked();
                } else {
                    send |= ui.add_enabled(ready, egui::Button::new("Send")).clicked();
                }
                attach = ui.button("Picture…").on_hover_text("Attach a picture (or drop files on this window)").clicked();
                if url.is_none() {
                    ui.weak("starting the tool server…");
                }
            });
        });
        if attach {
            if let Some(files) = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg", "gif", "bmp"]).pick_files() {
                for p in files {
                    self.add_file(ctx, &p);
                }
            }
        }
        if changed {
            self.save_choice();
        }
        if rescan {
            self.rescan();
        }
        if fresh {
            self.new_chat();
        }
        if stop {
            self.stop();
        }
        if send {
            if let Some(u) = url {
                self.send(u);
            }
        }
        self.open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn() -> Turn {
        Turn { text: "hi".into(), imgs: Vec::new(), model: String::new(), effort: String::new(), internet: false, url: "http://127.0.0.1:9/mcp".into(), session: None, recap: String::new() }
    }

    fn lines(f: fn(&Value, &Sender<Ev>) -> bool, input: &[&str]) -> (Vec<String>, bool) {
        let (tx, rx) = mpsc::channel();
        let fin = input.iter().fold(false, |a, l| a | f(&serde_json::from_str(l).unwrap(), &tx));
        let out = rx.try_iter().map(|e| match e {
            Ev::Text(t) => format!("text:{t}"),
            Ev::Tool(t) => format!("tool:{t}"),
            Ev::Session(s) => format!("session:{s}"),
            Ev::Done => "done".into(),
            Ev::Fail(e) => format!("fail:{e}"),
            Ev::History(_) => "history".into(),
        });
        (out.collect(), fin)
    }

    fn red_png() -> Vec<u8> {
        let mut b = Vec::new();
        image::RgbImage::from_pixel(64, 64, image::Rgb([220, 20, 20])).write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png).unwrap();
        b
    }

    /// The program is built so that its window reaches the system clipboard: up to 7.1.0 it wasn't,
    /// and only text copied in BrickCraft itself could be pasted.
    #[test]
    fn the_window_is_built_with_the_system_clipboard() {
        let line = include_str!("../Cargo.toml").lines().find(|l| l.starts_with("eframe")).unwrap();
        assert!(line.contains("\"clipboard\""), "{line}");
    }

    /// The same, for real. It writes to nobody's clipboard: `station.py` starts it beside a separate
    /// one, with the text to expect in BRICKCRAFT_CLIPBOARD_TEST.
    #[test]
    #[ignore = "needs a clipboard of its own"]
    fn text_from_another_program_can_be_pasted() {
        let want = std::env::var("BRICKCRAFT_CLIPBOARD_TEST").unwrap();
        let mut clip = unsafe { egui_winit::clipboard::Clipboard::new(None) }; // (no Wayland display)
        assert_eq!(clip.get(), Some(want));
        clip.set_text("from BrickCraft".into());
    }

    /// A click into the message box and Ctrl+V, and the right mouse button's menu with Paste.
    #[test]
    fn text_can_be_pasted_into_the_message() {
        for menu in [false, true] {
            let (ctx, mut chat) = (egui::Context::default(), Chat { open: true, loaded: true, ..Default::default() });
            let mut n = 0;
            let mut frame = |chat: &mut Chat, events: Vec<egui::Event>| {
                n += 1;
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(900.0, 800.0))), time: Some(n as f64 / 30.0), focused: true, events, ..Default::default() };
                let out = ctx.run_ui(input, |ui| chat.window(ui.ctx(), Some("http://127.0.0.1:9/mcp")));
                let mut words = Vec::new();
                fn collect(s: &egui::Shape, to: &mut Vec<(String, egui::Pos2)>) {
                    match s {
                        egui::Shape::Text(t) => to.push((t.galley.text().to_string(), t.visual_bounding_rect().center())),
                        egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, to)),
                        _ => {}
                    }
                }
                out.shapes.iter().for_each(|s| collect(&s.shape, &mut words));
                let asked = out.viewport_output.values().flat_map(|v| v.commands.clone()).any(|c| c == egui::ViewportCommand::RequestPaste);
                out.drop_without_applying_deltas();
                (words, asked)
            };
            let find = |words: &[(String, egui::Pos2)], what: &str| words.iter().find(|w| w.0.starts_with(what)).unwrap_or_else(|| panic!("{what} is not there: {words:?}")).1;
            let click = |p: egui::Pos2, button| {
                let press = |pressed| egui::Event::PointerButton { pos: p, button, pressed, modifiers: egui::Modifiers::NONE };
                [vec![egui::Event::PointerMoved(p)], vec![press(true)], vec![press(false)], vec![], vec![]]
            };
            for _ in 0..3 {
                frame(&mut chat, vec![]);
            }
            let (words, _) = frame(&mut chat, vec![]);
            let at = find(&words, "Message (Enter");
            if menu {
                let mut words = words;
                for e in click(at, egui::PointerButton::Secondary) {
                    words = frame(&mut chat, e).0;
                }
                let paste = find(&words, "Paste");
                let asked: Vec<bool> = click(paste, egui::PointerButton::Primary).into_iter().map(|e| frame(&mut chat, e).1).collect();
                assert_eq!(asked.iter().filter(|a| **a).count(), 1, "the window is asked for the clipboard once");
            } else {
                for e in click(at, egui::PointerButton::Primary) {
                    frame(&mut chat, e);
                }
            }
            frame(&mut chat, vec![egui::Event::Paste("Make me a volcano\nto drive on".into())]);
            frame(&mut chat, vec![]);
            assert_eq!(chat.input, "Make me a volcano\nto drive on", "menu: {menu}");
        }
    }

    #[test]
    fn claude_internet_switch_changes_the_tool_list() {
        let cfg = Path::new("c.json");
        let off = claude_args(&turn(), cfg);
        let at = off.iter().position(|a| a == "--tools").unwrap();
        assert_eq!(off[at + 1], "", "no built-in tools");
        assert!(!off.iter().any(|a| a.contains("Web")));
        let on = claude_args(&Turn { internet: true, model: "opus".into(), effort: "high".into(), ..turn() }, cfg);
        assert!(on.contains(&"WebSearch,WebFetch".to_string()) && on.contains(&"WebFetch".to_string()));
        let m = on.iter().position(|a| a == "--model").unwrap();
        assert_eq!(on[m + 1], "opus");
        let e = on.iter().position(|a| a == "--effort").unwrap();
        assert_eq!(on[e + 1], "high");
    }

    #[test]
    fn pictures_go_to_every_kind_of_client() {
        let img = prepare_image(&red_png(), "red.png").unwrap();
        assert!(img.path.is_file() && img.jpeg.starts_with(&[0xFF, 0xD8]));
        let t = Turn { imgs: vec![img.clone()], ..turn() };
        let c: Value = serde_json::from_slice(&claude_input(&t)).unwrap();
        assert_eq!(c["message"]["content"][0]["source"]["media_type"], "image/jpeg");
        assert_eq!(c["message"]["content"][1]["text"], "hi");
        assert!(opencode_args(&t).windows(2).any(|w| w[0] == "-f" && w[1] == img.path.display().to_string()));
        assert!(codex_args(&t).windows(2).any(|w| w[0] == "-i"));
        assert!(user_message(&t)["content"][0]["image_url"]["url"].as_str().unwrap().starts_with("data:image/jpeg;base64,"));
    }

    #[test]
    fn opencode_is_limited_to_brickcraft_unless_internet_is_on() {
        let off = opencode_config(&turn());
        assert_eq!(off["permission"]["bash"], "deny");
        assert!(off["permission"].get("*").is_none(), "a blanket deny leaves no tools and free models refuse");
        assert_eq!(off["permission"]["webfetch"], "deny");
        let on = opencode_config(&Turn { internet: true, ..turn() });
        assert_eq!(on["permission"]["webfetch"], "allow");
        let a = opencode_args(&Turn { model: "opencode/big-pickle".into(), effort: "high".into(), ..turn() });
        assert!(a.contains(&"opencode/big-pickle#high".to_string()));
    }

    #[test]
    fn gemini_and_codex_settings_follow_the_switch() {
        let g = gemini_settings(&turn());
        assert!(g["tools"]["exclude"].as_array().unwrap().iter().any(|x| x == "web_fetch"));
        assert!(!gemini_settings(&Turn { internet: true, ..turn() })["tools"]["exclude"].as_array().unwrap().iter().any(|x| x == "web_fetch"));
        assert!(!codex_args(&turn()).contains(&"--search".to_string()));
        assert_eq!(codex_args(&Turn { internet: true, ..turn() })[0], "--search");
    }

    #[test]
    fn agent_output_lines_are_understood() {
        let (o, f) = lines(claude_line, &[r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"mcp__brickcraft__model_info"},{"type":"text","text":"ok"}]}}"#, r#"{"type":"result","session_id":"s1","is_error":false}"#]);
        assert_eq!(o, ["tool:model_info", "text:ok", "session:s1", "done"]);
        assert!(f);
        let (o, _) = lines(codex_line, &[r#"{"type":"thread.started","thread_id":"t"}"#, r#"{"type":"item.started","item":{"type":"mcp_tool_call","server":"brickcraft","tool":"list_parts"}}"#, r#"{"type":"item.completed","item":{"type":"agent_message","text":"done it"}}"#, r#"{"type":"turn.completed"}"#]);
        assert_eq!(o, ["session:t", "tool:list_parts", "text:done it", "done"]);
        let (o, f) = lines(gemini_line, &[r#"{"type":"init","session_id":"g"}"#, r#"{"type":"message","role":"assistant","content":"hello"}"#, r#"{"type":"tool_use","tool_name":"mcp_brickcraft_model_info"}"#, r#"{"type":"result","status":"success"}"#]);
        assert_eq!(o, ["session:g", "text:hello", "tool:model_info", "done"]);
        assert!(f);
        let (o, _) = lines(opencode_line, &[r#"{"type":"text","sessionID":"o","part":{"text":"pong"}}"#, r#"{"type":"tool_use","part":{"type":"tool","tool":"brickcraft_model_info","state":{"status":"completed"}}}"#, r#"{"type":"error","error":{"name":"Auth","data":{"message":"no key"}}}"#]);
        assert_eq!(o, ["session:o", "text:pong", "tool:model_info", "fail:no key"]);
    }

    #[test]
    fn web_pages_and_search_results_are_read() {
        assert_eq!(strip_tags("<html><style>p{}</style><body><p>Hello <b>there</b></p><script>x()</script></body></html>"), "Hello there");
        let r = parse_results(r#"{"web":{"results":[{"title":"One","url":"https://a.org/"},{"title":"Two","url":"https://b.org/"}]}}"#);
        assert_eq!(r, vec![("One".to_string(), "https://a.org/".to_string()), ("Two".to_string(), "https://b.org/".to_string())]);
        assert!(parse_results("<html>blocked</html>").is_empty());
        assert_eq!(parse_results(r#"{"query":{"search":[{"title":"Lego Group"}]}}"#)[0].1, "https://en.wikipedia.org/wiki/Lego_Group");
    }

    /// A fake OpenAI-style server that asks for a tool, then answers; the loop must call the
    /// (fake) MCP endpoint in between and end with the model's text.
    #[test]
    fn local_loop_calls_tools_then_answers() {
        use std::net::TcpListener;
        let llm = TcpListener::bind("127.0.0.1:0").unwrap();
        let mcp = TcpListener::bind("127.0.0.1:0").unwrap();
        let (llm_addr, mcp_addr) = (llm.local_addr().unwrap().to_string(), mcp.local_addr().unwrap().to_string());
        let reply = |l: TcpListener, bodies: Vec<String>| {
            std::thread::spawn(move || {
                for b in bodies {
                    let (mut s, _) = l.accept().unwrap();
                    // Read the whole request (the tool list makes it large) before answering.
                    let mut got = Vec::new();
                    let mut buf = [0u8; 65536];
                    loop {
                        let n = s.read(&mut buf).unwrap();
                        got.extend_from_slice(&buf[..n]);
                        if n == 0 {
                            break;
                        }
                        let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                        let head = String::from_utf8_lossy(&got[..at]).to_ascii_lowercase();
                        let len: usize = head.split("content-length:").nth(1).and_then(|x| x.split("\r\n").next()).and_then(|x| x.trim().parse().ok()).unwrap_or(0);
                        if got.len() >= at + 4 + len {
                            break;
                        }
                    }
                    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", b.len(), b);
                }
            })
        };
        let call = json!({ "choices": [{ "message": { "role": "assistant", "content": null, "tool_calls": [{ "id": "c1", "type": "function", "function": { "name": "model_info", "arguments": "{}" } }] } }] }).to_string();
        let fin = json!({ "choices": [{ "message": { "role": "assistant", "content": "All done." } }] }).to_string();
        let t1 = reply(llm, vec![call, fin]);
        let t2 = reply(mcp, vec![json!({ "result": { "content": [{ "type": "text", "text": "0 parts" }] } }).to_string()]);
        let (tx, rx) = mpsc::channel();
        run_local(llm_addr, Turn { url: format!("http://{mcp_addr}/mcp"), ..turn() }, Vec::new(), tx, Arc::new(AtomicBool::new(false)));
        t1.join().unwrap();
        t2.join().unwrap();
        let evs: Vec<Ev> = rx.try_iter().collect();
        assert!(evs.iter().any(|e| matches!(e, Ev::Tool(n) if n == "model_info")));
        assert!(evs.iter().any(|e| matches!(e, Ev::Text(t) if t == "All done.")));
        assert!(matches!(evs.last(), Some(Ev::Done)));
    }

    #[test]
    fn chunked_bodies_are_joined() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n");
        });
        assert_eq!(http(&addr, "GET", "/", None, 5).unwrap(), "hello world");
        t.join().unwrap();
    }

    /// Real programs, run by hand (they make small real requests and need to be installed and
    /// signed in): `cargo test live_ -- --ignored --nocapture`.
    fn live(provider: Kind, model: &str, effort: &str, internet: bool, imgs: Vec<Img>, text: &str) -> Vec<String> {
        use crate::editor::Editor;
        let srv = crate::mcp::http_listen(0, egui::Context::default()).expect("listen");
        let url = srv.url.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let host = std::thread::spawn(move || {
            let mut ed = Editor::new(crate::ldraw::Library::new(None), None, crate::creator::Creator::new(None, None));
            while !stop2.load(Ordering::SeqCst) {
                for (msg, reply) in srv.try_requests() {
                    let _ = reply.send(crate::mcp::handle(&mut ed, &msg));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let t = Turn { text: text.into(), imgs, model: model.into(), effort: effort.into(), internet, url, session: None, recap: String::new() };
        let (tx, rx) = mpsc::channel();
        let pid = Arc::new(AtomicU32::new(0));
        match provider {
            Kind::Cli(Cli::Claude, e) => run_claude(e, t, tx, pid),
            Kind::Cli(Cli::OpenCode, e) => run_opencode(e, t, tx, pid),
            Kind::Cli(Cli::Codex, e) => run_codex(e, t, tx, pid),
            Kind::Cli(Cli::Gemini, e) => run_gemini(e, t, tx, pid),
            Kind::Local(b) => run_local(b, t, Vec::new(), tx, Arc::new(AtomicBool::new(false))),
            Kind::Found => panic!("not usable"),
        }
        stop.store(true, Ordering::SeqCst);
        let _ = host.join();
        let out: Vec<String> = rx
            .try_iter()
            .filter_map(|e| match e {
                Ev::Text(t) => Some(format!("TEXT {t}")),
                Ev::Tool(t) => Some(format!("TOOL {t}")),
                Ev::Fail(t) => Some(format!("FAIL {t}")),
                Ev::Done => Some("DONE".into()),
                _ => None,
            })
            .collect();
        for l in &out {
            println!("{l}");
        }
        out
    }

    const ASK: &str = "Use the model_info tool and tell me, in one short sentence, how many parts the model has.";

    #[test]
    #[ignore]
    fn live_claude_code_with_model_effort_and_a_picture() {
        let img = prepare_image(&red_png(), "red.png").unwrap();
        let out = live(Kind::Cli(Cli::Claude, which("claude").unwrap()), "haiku", "low", false, vec![img], "What single colour fills the attached picture? Then use the model_info tool and say how many parts the model has.");
        assert!(out.iter().any(|l| l == "TOOL model_info"), "{out:?}");
        assert!(out.iter().any(|l| l.to_lowercase().contains("red")), "{out:?}");
        assert_eq!(out.last().unwrap(), "DONE");
    }

    #[test]
    #[ignore]
    fn live_opencode() {
        let out = live(Kind::Cli(Cli::OpenCode, opencode_exe().unwrap()), &std::env::var("OC_MODEL").unwrap_or_default(), "", false, Vec::new(), &std::env::var("OC_ASK").unwrap_or(ASK.into()));
        assert!(out.iter().any(|l| l.starts_with("TOOL")), "{out:?}");
        assert_eq!(out.last().unwrap(), "DONE");
    }

    #[test]
    #[ignore]
    fn live_ollama() {
        let m = std::env::var("OLLAMA_MODEL").unwrap_or("qwen3:1.7b".into());
        let out = live(Kind::Local("127.0.0.1:11434".into()), &m, "", false, Vec::new(), ASK);
        assert!(out.iter().any(|l| l == "TOOL model_info"), "{out:?}");
        assert_eq!(out.last().unwrap(), "DONE");
    }

    #[test]
    #[ignore]
    fn live_web_tools_and_claude_internet_switch() {
        let r = web_search("LEGO Wikipedia");
        println!("SEARCH {}", r.lines().take(4).collect::<Vec<_>>().join(" | "));
        assert!(r.contains("http"), "{r}");
        let page = web_fetch("https://en.wikipedia.org/wiki/Lego");
        println!("FETCH {}", page.chars().take(80).collect::<String>());
        assert!(page.contains("Lego"), "{page}");
        let out = live(Kind::Cli(Cli::Claude, which("claude").unwrap()), "haiku", "low", true, Vec::new(), "Use WebFetch to read https://example.com and tell me its main heading in a few words.");
        assert!(out.iter().any(|l| l.starts_with("TOOL WebFetch")), "{out:?}");
        let off = live(Kind::Cli(Cli::Claude, which("claude").unwrap()), "haiku", "low", false, Vec::new(), "Use WebFetch to read https://example.com and tell me its main heading in a few words.");
        assert!(!off.iter().any(|l| l.starts_with("TOOL WebFetch")), "{off:?}");
    }
}
