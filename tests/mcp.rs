//! Drives `brickcraft --mcp` over its pipes, as an MCP client would: place a brick, design a part
//! in the Brick Creator, export it, place it, save an .io, reopen it and render it. Every line on
//! stdout must be a JSON-RPC message.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Kills the server even when an assert fails, so it never keeps the exe locked.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Client {
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    next: u64,
}

impl Client {
    fn send(&mut self, v: Value) {
        writeln!(self.stdin, "{v}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params }));
        let line = self.lines.recv_timeout(Duration::from_secs(120)).expect("no reply from the server");
        let v: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("stdout line is not JSON ({e}): {line}"));
        assert_eq!(v["jsonrpc"], "2.0", "{line}");
        assert_eq!(v["id"], self.next, "{line}");
        v
    }

    fn tool(&mut self, name: &str, args: Value) -> Value {
        let r = self.request("tools/call", json!({ "name": name, "arguments": args }));
        let res = &r["result"];
        assert_eq!(res["isError"], false, "{name} failed: {}", res["content"]);
        res.clone()
    }

    fn tool_json(&mut self, name: &str, args: Value) -> Value {
        let r = self.tool(name, args);
        let text = r["content"].as_array().unwrap().iter().find(|c| c["type"] == "text").unwrap()["text"].as_str().unwrap().to_string();
        serde_json::from_str(&text).unwrap()
    }
}

#[test]
fn mcp_session_builds_designs_saves_and_renders() {
    let dir = std::env::temp_dir().join(format!("brickcraft-mcp-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_brickcraft"))
        .arg("--mcp")
        .env("BRICKCRAFT_DATA_DIR", &dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut server = Server(child);
    let stdout = server.0.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(l) = line else { break };
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    let mut c = Client { stdin: server.0.stdin.take().unwrap(), lines: rx, next: 0 };

    let init = c.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }));
    assert_eq!(init["result"]["serverInfo"]["name"], "brickcraft");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    c.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let tools = c.request("tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    for n in ["place_part", "creator_add_brick", "creator_export", "render_view", "run_command", "save_model"] {
        assert!(names.contains(&n), "{n} missing from tools/list");
    }

    // A red 2 x 4 brick on the ground.
    let placed = c.tool_json("place_part", json!({ "part": "3001", "color": "Red", "x": 0, "y": 0, "z": 0 }));
    assert_eq!(placed["part"], "3001.dat");
    assert_eq!(placed["position"]["y"], 0.0);

    // Design a 2 x 2 brick in the Brick Creator and export it.
    c.tool("creator_new", json!({}));
    let b = c.tool_json("creator_add_brick", json!({ "w": 2, "d": 2, "h_plates": 3 }));
    assert_eq!(b["size"]["w_studs"], 2.0);
    assert_eq!(b["size"]["d_studs"], 2.0);
    let exp = c.tool_json("creator_export", json!({ "file": "mcp-test-brick", "name": "MCP test brick" }));
    let part = exp["part"].as_str().unwrap().to_string();
    assert!(dir.join("CustomParts").join("parts").join(&part).is_file(), "exported part not in the data folder");

    // Place it beside the first brick.
    let second = c.tool_json("place_part", json!({ "part": part, "color": 1, "x": 5, "y": 0, "z": 0 }));
    assert_eq!(second["part"], part);

    // Save as .io, open it again, and count.
    let io = dir.join("mcp-test.io");
    c.tool("save_model", json!({ "path": io }));
    // The part travels with Studio's connection and collider files beside it.
    let names: Vec<String> = {
        let z = zip::ZipArchive::new(std::fs::File::open(&io).unwrap()).unwrap();
        z.file_names().filter_map(|n| n.ok()).map(|n| n.to_string()).collect()
    };
    let stem = part.trim_end_matches(".dat");
    for side in [format!("CustomParts/connectivity/{stem}.conn"), format!("CustomParts/collider/{stem}.col")] {
        assert!(names.contains(&side), "{side} missing from {names:?}");
    }
    c.tool("new_model", json!({}));
    c.tool("open_model", json!({ "path": io }));
    let info = c.tool_json("model_info", json!({}));
    assert_eq!(info["parts"], 2, "{info}");

    // A picture with no window: a PNG that decodes and isn't just background.
    let png_path = dir.join("view.png");
    let r = c.tool("render_view", json!({ "width": 320, "height": 240, "view": "iso", "path": png_path }));
    let img = r["content"].as_array().unwrap().iter().find(|c| c["type"] == "image").expect("no image content");
    assert_eq!(img["mimeType"], "image/png");
    let pic = image::open(&png_path).expect("PNG does not decode").to_rgba8();
    assert_eq!(pic.dimensions(), (320, 240));
    let bg = *pic.get_pixel(0, 0);
    let drawn = pic.pixels().filter(|p| **p != bg).count();
    assert!(drawn > 2000, "only {drawn} pixels differ from the background");

    // Instruction pages: both steps on one page, a text on it, saved in the .io, and the PDF.
    let pages = c.tool_json("page_list", json!({}));
    let n0 = pages["pages"].as_array().unwrap().len();
    assert!(n0 >= 3, "{pages}");
    c.tool("page_template", json!({ "page": 2, "template": "OneByTwo" }));
    let t = c.tool_json("add_text", json!({ "page": 2, "text": "Hello from MCP", "x": 30, "y": 20 }));
    assert!(t["id"].is_string());
    c.tool("save_model", json!({ "path": io }));
    c.tool("open_model", json!({ "path": io }));
    let back = c.tool_json("page_list", json!({}));
    assert!(back["pages"].as_array().unwrap().iter().any(|p| p["items"].as_array().unwrap().iter().any(|i| i["content"] == "Hello from MCP")), "{back}");
    let pdf = dir.join("instructions.pdf");
    c.tool("export_instructions", json!({ "format": "pdf", "path": pdf }));
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));

    // A bad call is an error result, never a crash.
    let bad = c.request("tools/call", json!({ "name": "place_part", "arguments": { "part": "no-such-part-xyz" } }));
    assert_eq!(bad["result"]["isError"], true);
    let alive = c.request("ping", json!({}));
    assert!(alive["result"].is_object());

    drop(c);
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}
