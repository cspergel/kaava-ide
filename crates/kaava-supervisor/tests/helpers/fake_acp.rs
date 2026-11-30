//! A fake ACP agent (the ACP plan, §5): plays a script, records every line the client sends, and
//! can misbehave (AA12). No real agent is ever started by a test.
//!
//! - `KAAVA_FAKE_ACP_SCRIPT`: a JSON file, an array of steps (below).
//! - `KAAVA_FAKE_ACP_LOG`: a file it appends to: first `{"argv": [...], "env": [names]}`, then each
//!   line received from the client as it came (one JSON value a line), then `{"eof": true}`.
//!
//! Steps: `{"init": {agentCapabilities…}}` (waits for `initialize`, answers v1 with them; `"version"`
//! in it answers that version), `{"new": "<id>"}` (waits for `session/new`, answers its id;
//! `{"new": {...result}}` answers that), `{"recv": "<method>"}` (waits for a message with that
//! method), `{"reply": result}` / `{"reply_error": {code, message}}` (to the last request
//! received), `{"recv_response": id}` (waits for the client's answer to request `id`), `{"update":
//! {...}}` (a `session/update`), `{"ask": {"id", "toolCall", "options"}}` (a permission request),
//! `{"request": {"id", "method", "params"}}`, `{"notify": {"method", "params"}}`, `{"raw": "text"}`
//! (a line as given), `{"raw_no_nl": "text"}`, `{"big": n}` (a line of n bytes), `{"stderr": "text"}`,
//! `{"sleep_ms": n}`, `{"flood": {"count", "per_sec"}}` (agent message chunks), `{"exit": code}`.
//! After the last step it reads until its stdin closes, then exits 0.

use std::{
    io::{BufRead, Write},
    sync::mpsc,
    time::Duration,
};

use serde_json::{Value, json};

fn main() {
    // Under the supervisor the agent gets the user's own environment: then its script and log are in
    // its folder's `.kaava-fake-acp\`.
    let here = std::env::current_dir().unwrap_or_default().join(".kaava-fake-acp");
    let script_path = std::env::var_os("KAAVA_FAKE_ACP_SCRIPT").map(std::path::PathBuf::from).unwrap_or_else(|| here.join("script.json"));
    let script: Vec<Value> = std::fs::read(script_path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let log_path = std::env::var_os("KAAVA_FAKE_ACP_LOG").map(std::path::PathBuf::from).or_else(|| here.is_dir().then(|| here.join("log.jsonl")));
    let log = std::sync::Arc::new(std::sync::Mutex::new(log_path.and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok())));
    let write_log = {
        let log = std::sync::Arc::clone(&log);
        move |v: &Value| {
            if let Some(f) = log.lock().unwrap().as_mut() {
                let _ = writeln!(f, "{v}");
                let _ = f.flush();
            }
        }
    };
    let mut env: Vec<String> = std::env::vars_os().map(|(k, _)| k.to_string_lossy().into_owned()).collect();
    env.sort();
    write_log(&json!({"argv": std::env::args().collect::<Vec<_>>(), "env": env}));

    let (tx, rx) = mpsc::channel::<Option<Value>>();
    {
        let write_log = write_log.clone();
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            for line in stdin.lock().lines() {
                let Ok(line) = line else { break };
                let v: Value = serde_json::from_str(&line).unwrap_or(json!({"unparsed": line}));
                write_log(&v);
                if tx.send(Some(v)).is_err() {
                    return;
                }
            }
            write_log(&json!({"eof": true}));
            let _ = tx.send(None);
        });
    }
    let out = std::io::stdout();
    let mut out = out.lock();
    let mut send = |v: &Value| {
        let _ = writeln!(out, "{v}");
        let _ = out.flush();
    };
    let mut last_id = Value::Null;
    let recv = |want: &dyn Fn(&Value) -> bool, last_id: &mut Value| -> Option<Value> {
        loop {
            match rx.recv() {
                Ok(Some(v)) if want(&v) => {
                    if let Some(id) = v.get("id").filter(|_| v.get("method").is_some()) {
                        *last_id = id.clone();
                    }
                    return Some(v);
                }
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => return None,
            }
        }
    };
    for step in &script {
        let (k, a) = step.as_object().and_then(|o| o.iter().next()).map(|(k, v)| (k.as_str(), v.clone())).unwrap_or(("", Value::Null));
        match k {
            "init" => {
                if recv(&|v| v["method"] == "initialize", &mut last_id).is_none() {
                    std::process::exit(0);
                }
                let version = a.get("version").cloned().unwrap_or(json!(1));
                let mut result = json!({"protocolVersion": version, "agentCapabilities": a.get("agentCapabilities").cloned().unwrap_or(json!({})), "agentInfo": {"name": "fake", "version": "0"}});
                if let Some(m) = a.get("authMethods") {
                    result["authMethods"] = m.clone();
                }
                send(&json!({"jsonrpc": "2.0", "id": last_id, "result": result}));
            }
            "new" => {
                if recv(&|v| v["method"] == "session/new", &mut last_id).is_none() {
                    std::process::exit(0);
                }
                let result = if a.is_string() { json!({"sessionId": a}) } else { a };
                send(&json!({"jsonrpc": "2.0", "id": last_id, "result": result}));
            }
            "recv" => {
                let m = a.as_str().unwrap_or("").to_owned();
                if recv(&|v| v["method"] == m.as_str(), &mut last_id).is_none() {
                    std::process::exit(0);
                }
            }
            "recv_response" => {
                if recv(&|v| v.get("method").is_none() && v["id"] == a, &mut last_id).is_none() {
                    std::process::exit(0);
                }
            }
            "reply" => send(&json!({"jsonrpc": "2.0", "id": last_id, "result": a})),
            "reply_error" => send(&json!({"jsonrpc": "2.0", "id": last_id, "error": a})),
            "update" => send(&json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s", "update": a}})),
            "ask" => send(&json!({"jsonrpc": "2.0", "id": a["id"], "method": "session/request_permission", "params": {"sessionId": "s", "toolCall": a["toolCall"], "options": a["options"]}})),
            "request" => send(&json!({"jsonrpc": "2.0", "id": a["id"], "method": a["method"], "params": a["params"]})),
            "notify" => send(&json!({"jsonrpc": "2.0", "method": a["method"], "params": a["params"]})),
            "send" => send(&a),
            "raw" => {
                let mut o = std::io::stdout().lock();
                let _ = writeln!(o, "{}", a.as_str().unwrap_or(""));
                let _ = o.flush();
            }
            "raw_no_nl" => {
                let mut o = std::io::stdout().lock();
                let _ = write!(o, "{}", a.as_str().unwrap_or(""));
                let _ = o.flush();
            }
            "big" => {
                let n = a.as_u64().unwrap_or(0) as usize;
                let mut o = std::io::stdout().lock();
                let _ = o.write_all(&vec![b'x'; n]);
                let _ = o.write_all(b"\n");
                let _ = o.flush();
            }
            "stderr" => {
                let _ = writeln!(std::io::stderr(), "{}", a.as_str().unwrap_or(""));
            }
            "sleep_ms" => std::thread::sleep(Duration::from_millis(a.as_u64().unwrap_or(0))),
            "flood" => {
                let (count, per_sec) = (a["count"].as_u64().unwrap_or(0), a["per_sec"].as_u64().unwrap_or(100).max(1));
                let gap = Duration::from_micros(1_000_000 / per_sec);
                for i in 0..count {
                    send(&json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": format!("chunk {i} ")}}}}));
                    std::thread::sleep(gap);
                }
            }
            "exit" => std::process::exit(a.as_i64().unwrap_or(0) as i32),
            _ => {}
        }
    }
    // Read until stdin closes.
    while let Ok(Some(_)) = rx.recv() {}
    std::process::exit(0);
}
