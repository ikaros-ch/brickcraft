//! The in-app assistant chat. Like Craft Anything, it finds the AI services already on this
//! computer (a coding agent such as Claude Code, local model servers such as Ollama or LM Studio)
//! and talks to the one you pick, giving it BrickCraft's own tools over the in-app MCP server.
//! BrickCraft holds no accounts or keys: an agent uses its own sign-in, local servers stay local.

use eframe::egui;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

const SYSTEM: &str = "You are the assistant inside BrickCraft, a brick (LEGO-style) CAD and instruction editor. \
Use the brickcraft tools to look at, build and change the model and its instruction pages; do the task rather than describe how. \
Look at the model first (model_info, list_parts) when it matters. Keep replies short and plain, and say what you changed.";

// ---------------------------------------------------------------- finding services

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A coding agent program (Claude Code), run with its own sign-in.
    Claude(PathBuf),
    /// A local server speaking the OpenAI chat protocol (Ollama, LM Studio) and one of its models.
    Local { base: String, model: String },
    /// Found on this computer but not connected yet.
    Found,
}

#[derive(Clone, Debug)]
pub struct Provider {
    pub label: String,
    pub kind: Kind,
    pub note: String,
}

fn which(name: &str) -> Option<PathBuf> {
    let exts: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat"] } else { &[""] };
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|d| exts.iter().map(|e| d.join(format!("{name}{e}"))).find(|p| p.is_file()))
}

/// Everything usable on this computer. Slow (it asks local servers), so call it from a thread.
pub fn detect() -> Vec<Provider> {
    let mut out = Vec::new();
    if let Some(p) = which("claude") {
        out.push(Provider { label: "Claude Code".into(), kind: Kind::Claude(p), note: "your own Claude Code sign-in; messages go to Anthropic".into() });
    }
    for (name, addr, label) in [("Ollama", "127.0.0.1:11434", "/api/tags"), ("LM Studio", "127.0.0.1:1234", "/v1/models")] {
        let body = http(addr, "GET", label, None, 2).ok().and_then(|b| serde_json::from_str::<Value>(&b).ok());
        let names: Vec<String> = body
            .map(|v| {
                let list = v.get("models").or(v.get("data")).and_then(Value::as_array).cloned().unwrap_or_default();
                list.iter().filter_map(|m| m.get("name").or(m.get("id")).and_then(Value::as_str).map(String::from)).collect()
            })
            .unwrap_or_default();
        for m in &names {
            out.push(Provider { label: format!("{name}: {m}"), kind: Kind::Local { base: addr.into(), model: m.clone() }, note: "runs on this computer; nothing is sent out".into() });
        }
        if names.is_empty() && name == "Ollama" && which("ollama").is_some() {
            out.push(Provider { label: "Ollama".into(), kind: Kind::Found, note: "installed but not running (or no model pulled yet): start Ollama, then Rescan".into() });
        }
    }
    for (exe, label) in [("opencode", "OpenCode"), ("gemini", "Gemini CLI"), ("codex", "Codex"), ("copilot", "GitHub Copilot CLI")] {
        if which(exe).is_some() {
            out.push(Provider { label: label.into(), kind: Kind::Found, note: "found on this computer; BrickCraft can't chat with it yet (use Help > Connect AI Assistants)".into() });
        }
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
    let req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len());
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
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
        return Err(format!("HTTP {status}: {}", text.chars().take(300).collect::<String>()));
    }
    Ok(text)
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

/// Claude Code, run with its own sign-in and only BrickCraft's tools (no files, no shell).
fn run_claude(exe: PathBuf, url: String, message: String, session: Option<String>, tx: Sender<Ev>, pid: Arc<AtomicU32>) {
    let cfg = std::env::temp_dir().join("brickcraft-chat-mcp.json");
    let _ = std::fs::write(&cfg, json!({ "mcpServers": { "brickcraft": { "type": "http", "url": url } } }).to_string());
    let mut cmd = Command::new(exe);
    cmd.args(["-p", "--output-format", "stream-json", "--verbose", "--tools", "", "--allowedTools", "mcp__brickcraft__*", "--strict-mcp-config", "--mcp-config"])
        .arg(&cfg)
        .args(["--append-system-prompt", SYSTEM]);
    if let Some(s) = &session {
        cmd.args(["--resume", s]);
    }
    cmd.current_dir(std::env::temp_dir()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return drop(tx.send(Ev::Fail(format!("could not start Claude Code: {e}")))),
    };
    pid.store(child.id(), Ordering::SeqCst);
    if let Some(mut si) = child.stdin.take() {
        let _ = si.write_all(message.as_bytes());
    }
    let mut finished = false;
    for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        match v["type"].as_str() {
            Some("assistant") => {
                for c in v["message"]["content"].as_array().into_iter().flatten() {
                    match c["type"].as_str() {
                        Some("text") => drop(tx.send(Ev::Text(c["text"].as_str().unwrap_or("").to_string()))),
                        Some("tool_use") => drop(tx.send(Ev::Tool(c["name"].as_str().unwrap_or("").trim_start_matches("mcp__brickcraft__").to_string()))),
                        _ => {}
                    }
                }
            }
            Some("result") => {
                if let Some(s) = v["session_id"].as_str() {
                    let _ = tx.send(Ev::Session(s.to_string()));
                }
                let _ = tx.send(if v["is_error"].as_bool() == Some(true) { Ev::Fail(v["result"].as_str().unwrap_or("Claude Code reported an error").to_string()) } else { Ev::Done });
                finished = true;
            }
            _ => {}
        }
    }
    let _ = child.wait();
    pid.store(0, Ordering::SeqCst);
    if !finished {
        let _ = tx.send(Ev::Fail("Claude Code stopped without an answer (is it signed in? run `claude` once in a terminal)".into()));
    }
}

/// A local model through the OpenAI chat protocol, with BrickCraft's tools as functions.
fn run_local(base: String, model: String, mut history: Vec<Value>, url: String, tx: Sender<Ev>, stop: Arc<AtomicBool>) {
    let mcp_addr = url.trim_start_matches("http://").split('/').next().unwrap_or("").to_string();
    let tools: Vec<Value> = crate::mcp::tool_list()
        .into_iter()
        .map(|t| {
            let d: String = t["description"].as_str().unwrap_or("").chars().take(300).collect();
            json!({ "type": "function", "function": { "name": t["name"], "description": d, "parameters": t["inputSchema"] } })
        })
        .collect();
    for _ in 0..12 {
        if stop.load(Ordering::SeqCst) {
            return drop(tx.send(Ev::Done));
        }
        let mut msgs = vec![json!({ "role": "system", "content": SYSTEM })];
        msgs.extend(history.iter().cloned());
        let body = json!({ "model": model, "messages": msgs, "tools": tools, "stream": false });
        let reply = match http(&base, "POST", "/v1/chat/completions", Some(&body.to_string()), 900).and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string())) {
            Ok(v) => v,
            Err(e) => return drop(tx.send(Ev::Fail(e))),
        };
        let m = reply["choices"][0]["message"].clone();
        if let Some(t) = m["content"].as_str().filter(|t| !t.trim().is_empty()) {
            let _ = tx.send(Ev::Text(t.to_string()));
        }
        history.push(json!({ "role": "assistant", "content": m["content"], "tool_calls": m["tool_calls"] }));
        let calls = m["tool_calls"].as_array().cloned().unwrap_or_default();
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
            let rpc = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } });
            let out = match http(&mcp_addr, "POST", "/mcp", Some(&rpc.to_string()), 600).and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string())) {
                Ok(v) => {
                    let text: Vec<&str> = v["result"]["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
                    let t = if text.is_empty() { v["error"]["message"].as_str().unwrap_or("done").to_string() } else { text.join("\n") };
                    t.chars().take(6000).collect::<String>()
                }
                Err(e) => format!("tool call failed: {e}"),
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

struct Run {
    rx: Receiver<Ev>,
    stop: Arc<AtomicBool>,
    pid: Arc<AtomicU32>,
}

pub struct Chat {
    pub open: bool,
    providers: Vec<Provider>,
    scan: Option<Receiver<Vec<Provider>>>,
    sel: usize,
    log: Vec<(Who, String)>,
    input: String,
    run: Option<Run>,
    session: Option<String>,
    history: Vec<Value>,
}

impl Default for Chat {
    fn default() -> Chat {
        Chat { open: false, providers: Vec::new(), scan: None, sel: 0, log: Vec::new(), input: String::new(), run: None, session: None, history: Vec::new() }
    }
}

impl Chat {
    fn rescan(&mut self) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(detect());
        });
        self.scan = Some(rx);
    }

    fn stop(&mut self) {
        if let Some(r) = &self.run {
            r.stop.store(true, Ordering::SeqCst);
            let pid = r.pid.load(Ordering::SeqCst);
            if pid != 0 {
                #[cfg(windows)]
                let _ = Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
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

    fn send(&mut self, url: &str) {
        let text = self.input.trim().to_string();
        let Some(p) = self.providers.get(self.sel).cloned() else { return };
        if text.is_empty() || self.run.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (stop, pid, url) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)), url.to_string());
        match p.kind {
            Kind::Claude(exe) => {
                let (session, pid2) = (self.session.clone(), pid.clone());
                let t = text.clone();
                std::thread::spawn(move || run_claude(exe, url, t, session, tx, pid2));
            }
            Kind::Local { base, model } => {
                let mut h = self.history.clone();
                h.push(json!({ "role": "user", "content": text }));
                self.history = h.clone();
                let stop2 = stop.clone();
                std::thread::spawn(move || run_local(base, model, h, url, tx, stop2));
            }
            Kind::Found => return,
        }
        self.log.push((Who::You, text));
        self.input.clear();
        self.run = Some(Run { rx, stop, pid });
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.scan {
            if let Ok(list) = rx.try_recv() {
                let keep = self.providers.get(self.sel).map(|p| p.label.clone());
                self.sel = keep.and_then(|k| list.iter().position(|p| p.label == k)).or_else(|| list.iter().position(|p| p.kind != Kind::Found)).unwrap_or(0);
                self.providers = list;
                self.scan = None;
            }
        }
        let Some(run) = &self.run else { return };
        let mut done = false;
        let mut hist = None;
        for ev in run.rx.try_iter().collect::<Vec<_>>() {
            match ev {
                Ev::Text(t) => self.log.push((Who::Bot, t)),
                Ev::Tool(t) => self.log.push((Who::Tool, t)),
                Ev::Session(s) => self.session = Some(s),
                Ev::History(h) => hist = Some(h),
                Ev::Done => done = true,
                Ev::Fail(e) => {
                    self.log.push((Who::Err, e));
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
        if self.providers.is_empty() && self.scan.is_none() {
            self.rescan();
        }
        self.poll();
        if self.run.is_some() || self.scan.is_some() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        let mut open = true;
        let (mut send, mut stop, mut fresh, mut rescan) = (false, false, false, false);
        egui::Window::new("Assistant").open(&mut open).default_size([460.0, 560.0]).resizable(true).show(ctx, |ui| {
            ui.horizontal(|ui| {
                let label = self.providers.get(self.sel).map_or("No assistant found".to_string(), |p| p.label.clone());
                egui::ComboBox::from_id_salt("chat-provider").width(250.0).selected_text(label).show_ui(ui, |ui| {
                    for (i, p) in self.providers.iter().enumerate() {
                        ui.selectable_value(&mut self.sel, i, &p.label).on_hover_text(&p.note);
                    }
                });
                rescan = ui.button("Rescan").on_hover_text("Look again for AI programs and local model servers on this computer").clicked();
                fresh = ui.button("New chat").clicked();
            });
            match self.providers.get(self.sel) {
                Some(p) => ui.weak(&p.note),
                None if self.scan.is_some() => ui.weak("Looking for AI programs on this computer…"),
                None => ui.weak("Install Claude Code, or start Ollama or LM Studio with a model, then press Rescan."),
            };
            ui.separator();
            let h = (ui.available_height() - 78.0).max(80.0);
            egui::ScrollArea::vertical().max_height(h).min_scrolled_height(h).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                if self.log.is_empty() {
                    ui.weak("Ask for something to build or change, or try:");
                    for s in ["Build a small red house with a door and a roof", "Check my model for loose or colliding parts", "Make instruction pages for this model"] {
                        if ui.button(s).clicked() {
                            self.input = s.to_string();
                        }
                    }
                }
                for (who, text) in &self.log {
                    match who {
                        Who::You => {
                            ui.add_space(4.0);
                            ui.label(egui::RichText::new("You").strong().color(egui::Color32::from_rgb(110, 170, 255)));
                            ui.add(egui::Label::new(text).wrap().selectable(true));
                        }
                        Who::Bot => {
                            ui.add_space(4.0);
                            ui.label(egui::RichText::new("Assistant").strong().color(egui::Color32::from_rgb(240, 190, 90)));
                            ui.add(egui::Label::new(text).wrap().selectable(true));
                        }
                        Who::Tool => {
                            ui.weak(format!("› {text}"));
                        }
                        Who::Err => {
                            ui.colored_label(egui::Color32::from_rgb(235, 100, 100), text);
                        }
                    }
                }
                if self.run.is_some() {
                    ui.weak("Working…");
                }
            });
            ui.separator();
            let enter = ui.add(egui::TextEdit::multiline(&mut self.input).desired_rows(2).desired_width(f32::INFINITY).hint_text("Message (Enter sends, Shift+Enter for a new line)"));
            if enter.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift) {
                self.input = self.input.trim_end_matches('\n').to_string();
                send = true;
            }
            ui.horizontal(|ui| {
                let can = self.providers.get(self.sel).is_some_and(|p| p.kind != Kind::Found) && url.is_some() && !self.input.trim().is_empty();
                if self.run.is_some() {
                    stop = ui.button("Stop").clicked();
                } else {
                    send |= ui.add_enabled(can, egui::Button::new("Send")).clicked();
                }
                if url.is_none() {
                    ui.weak("starting the tool server…");
                }
            });
        });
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
                    let mut buf = [0u8; 65536];
                    let _ = s.read(&mut buf);
                    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", b.len(), b);
                }
            })
        };
        let call = json!({ "choices": [{ "message": { "role": "assistant", "content": null, "tool_calls": [{ "id": "c1", "type": "function", "function": { "name": "model_info", "arguments": "{}" } }] } }] }).to_string();
        let fin = json!({ "choices": [{ "message": { "role": "assistant", "content": "All done." } }] }).to_string();
        let t1 = reply(llm, vec![call, fin]);
        let t2 = reply(mcp, vec![json!({ "result": { "content": [{ "type": "text", "text": "0 parts" }] } }).to_string()]);
        let (tx, rx) = mpsc::channel();
        run_local(llm_addr, "m".into(), vec![json!({ "role": "user", "content": "hi" })], format!("http://{mcp_addr}/mcp"), tx, Arc::new(AtomicBool::new(false)));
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

    /// Needs Claude Code installed and signed in (it makes one small real request), so it is
    /// run by hand: `cargo test claude_code_builds_through_the_tool_server -- --ignored`.
    #[test]
    #[ignore]
    fn claude_code_builds_through_the_tool_server() {
        use crate::editor::Editor;
        let srv = crate::mcp::http_listen(0, egui::Context::default()).expect("listen");
        let url = srv.url.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let host = std::thread::spawn(move || {
            let mut ed = Editor::new(crate::ldraw::Library::new(None), None, crate::creator::Creator::new(None, None));
            let mut ed = ed;
            while !stop2.load(Ordering::SeqCst) {
                for (msg, reply) in srv.try_requests() {
                    let _ = reply.send(crate::mcp::handle(&mut ed, &msg));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let exe = which("claude").expect("claude is not installed");
        let (tx, rx) = mpsc::channel();
        run_claude(exe, url, "Use the model_info tool and tell me, in one short sentence, how many parts the model has.".into(), None, tx, Arc::new(AtomicU32::new(0)));
        stop.store(true, Ordering::SeqCst);
        let _ = host.join();
        let evs: Vec<Ev> = rx.try_iter().collect();
        for e in &evs {
            match e {
                Ev::Text(t) => println!("TEXT {t}"),
                Ev::Tool(t) => println!("TOOL {t}"),
                Ev::Fail(t) => println!("FAIL {t}"),
                _ => {}
            }
        }
        assert!(evs.iter().any(|e| matches!(e, Ev::Tool(n) if n == "model_info")), "no tool call");
        assert!(matches!(evs.last(), Some(Ev::Done)));
    }
}
