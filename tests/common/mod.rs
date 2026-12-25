//! A headless BrickCraft (`--mcp`) driven over its pipes, for the end-to-end tests.

#![allow(dead_code)]

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Kills the server even when an assert fails, so it never keeps the exe locked.
pub struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub struct Client {
    _server: Server,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    next: u64,
    pub dir: PathBuf,
}

/// A fresh data folder for one test (custom parts land in it).
pub fn data_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("brickcraft-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// BrickCraft, to be started. The tests' data folder names no parts library: without Studio's they use
/// the one Setup downloads, unless `LDRAWDIR` says otherwise.
pub fn program() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_brickcraft"));
    let studio = std::env::var_os("BRICKCRAFT_NO_STUDIO").is_none() && Path::new("C:/Program Files/Studio 2.0/ldraw/parts/3001.dat").is_file();
    let own = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("BrickCraft").join("ldraw")).filter(|d| d.join("parts/3001.dat").is_file());
    if let (None, false, Some(own)) = (std::env::var_os("LDRAWDIR"), studio, own) {
        c.env("LDRAWDIR", own);
    }
    c
}

/// Starts a server on `dir` and does the MCP handshake.
pub fn start(dir: &Path) -> Client {
    let child = program()
        .arg("--mcp")
        .env("BRICKCRAFT_DATA_DIR", dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut server = Server(child);
    let stdout = server.0.stdout.take().unwrap();
    let stdin = server.0.stdin.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(l) = line else { break };
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    let mut c = Client { _server: server, stdin, lines: rx, next: 0, dir: dir.to_path_buf() };
    c.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }));
    c.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    c
}

impl Client {
    pub fn send(&mut self, v: Value) {
        writeln!(self.stdin, "{v}").unwrap();
        self.stdin.flush().unwrap();
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params }));
        let line = self.lines.recv_timeout(Duration::from_secs(120)).expect("no reply from the server");
        let v: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("stdout line is not JSON ({e}): {line}"));
        assert_eq!(v["id"], self.next, "{line}");
        v
    }

    /// A tool's reply as JSON; panics when the tool fails.
    pub fn call(&mut self, name: &str, args: Value) -> Value {
        let r = self.try_call(name, args);
        r.unwrap_or_else(|e| panic!("{name} failed: {e}"))
    }

    /// A tool's reply as JSON, or its error text.
    pub fn try_call(&mut self, name: &str, args: Value) -> Result<Value, String> {
        let r = self.request("tools/call", json!({ "name": name, "arguments": args }));
        let res = &r["result"];
        let text = res["content"].as_array().and_then(|a| a.iter().find(|c| c["type"] == "text")).and_then(|c| c["text"].as_str()).unwrap_or("").to_string();
        if res["isError"] == true {
            return Err(text);
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }
}
