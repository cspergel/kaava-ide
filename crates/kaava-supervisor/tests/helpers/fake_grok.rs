//! `kaava-test-fake-grok`: a stand-in for xAI's Grok CLI in the Grok tests. **No real Grok runs in a test.**
//! It writes what Grok 2.0.31 writes, as far as its sessions' shape was seen (`src/agents/grok/mod.rs`), with
//! invented words. A test copies it as `grok.exe` beside a sidecar `<exe>.grok-home` naming a scratch folder,
//! and runs it as the supervisor's Grok (`KAAVA_GROK_PATH`).
//!
//! - **At start** it prints `fake-grok argv: [...]` and `fake-grok ready <id>`, and sets the title `grok`. It
//!   says nothing of itself (no OSC 7501), as the real one does not in Kaava. With `--resume <id>` it goes on
//!   with that session; with `-c`, with the last written; with `--fork <id>` it starts a new one. A last
//!   argument with a space in it is a first message: its turn starts at once.
//! - **Its session** is made at the first message: its folder, a half written `meta.json`, then the whole one.
//! - **On stdin lines:** `prompt <text>`, `tool <command>` (a `Shell` call), `again` (its message written once
//!   more, as in a long turn), `edit <path>` (a `StrReplace` call, nothing written), `answer <text>` (the turn's end), `busy`, `approve`, `idle` (titles), `exit`;
//!   `hook <event>`: the program named by `<exe>.hook` is run as Claude's hook, with the event as Grok words
//!   it (both ways); `plainhook <event>`: in Claude's words alone.
use std::{
    io::{BufRead, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::json;

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64
}

fn new_id() -> String {
    let n = u128::from(now_ms()) * 1_000_003 + u128::from(std::process::id());
    let h = format!("{:032x}", n ^ 0x0190_0000_0000_7000_8000_0000_0000_0000);
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

struct Session {
    host: PathBuf,
    cwd: PathBuf,
    id: String,
    made: u64,
}

impl Session {
    fn dir(&self) -> PathBuf {
        self.host.join("sessions").join(&self.id)
    }

    fn meta(&self) {
        let meta = json!({ "schemaVersion": 1, "sessionId": self.id, "title": "Invented", "createdAtMs": self.made, "updatedAtMs": now_ms(), "isArchived": false, "origin": "host-native", "workspacePaths": [self.cwd] });
        // Whole at once, as the real one does it.
        let new = self.dir().join("meta.json.new");
        std::fs::write(&new, meta.to_string()).unwrap();
        std::fs::rename(new, self.dir().join("meta.json")).unwrap();
    }

    fn write(&mut self, role: &str, content: serde_json::Value) {
        if !self.dir().is_dir() {
            self.made = now_ms();
            std::fs::create_dir_all(self.dir()).unwrap();
            std::fs::write(self.dir().join("meta.json"), "{\"schemaVersion\":1,").unwrap();
            std::thread::sleep(Duration::from_millis(400));
            std::fs::write(self.dir().join("grok-session-model"), "model-a").unwrap();
            std::fs::write(self.dir().join("grok-session-effort"), "model-a\nhigh").unwrap();
        }
        self.meta();
        let dir = self.host.join("projects").join("invented-folder").join("agent-transcripts").join(&self.id);
        std::fs::create_dir_all(&dir).unwrap();
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(format!("{}.jsonl", self.id))).unwrap();
        f.write_all(format!("{}\n", json!({ "role": role, "message": { "content": content } })).as_bytes()).unwrap();
    }

    fn ask(&mut self, text: &str) {
        self.write("user", json!([{ "type": "text", "text": format!("<timestamp>Monday, Jan 5, 2026, 3:04 PM (UTC-5)</timestamp>\n<user_query>\n{text}\n</user_query>") }]));
    }
}

/// The session of `cwd` written last.
fn last(host: &Path, cwd: &Path) -> String {
    let mut all: Vec<(u64, String)> = std::fs::read_dir(host.join("sessions")).unwrap().flatten().filter_map(|e| serde_json::from_slice::<serde_json::Value>(&std::fs::read(e.path().join("meta.json")).ok()?).ok()).filter(|m| m["workspacePaths"][0] == json!(cwd)).map(|m| (m["updatedAtMs"].as_u64().unwrap(), m["sessionId"].as_str().unwrap().to_owned())).collect();
    all.sort();
    all.pop().expect("a session to go on with").1
}

fn hook(exe: &Path, s: &Session, event: &str, own_words: bool) {
    let program = std::fs::read_to_string(format!("{}.hook", exe.display())).unwrap();
    let mut j = json!({ "hook_event_name": event, "session_id": s.id, "cwd": s.cwd, "tool_name": "Bash", "tool_input": { "command": "npm test" } });
    if own_words {
        j["hookEventName"] = json!(event);
        j["sessionId"] = json!(s.id);
    }
    let mut child = std::process::Command::new(program.trim()).stdin(std::process::Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(j.to_string().as_bytes()).unwrap();
    child.wait().unwrap();
    println!("fake-grok hooked {event}");
}

fn main() {
    let exe = std::env::current_exe().unwrap();
    let home = PathBuf::from(std::fs::read_to_string(format!("{}.grok-home", exe.display())).unwrap().trim());
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (host, cwd) = (home.join("agent-host"), std::env::current_dir().unwrap());
    let title = |t: &str| {
        print!("\x1b]0;{t}\x07");
        std::io::stdout().flush().unwrap();
    };
    let id = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--resume", id] => id.to_owned(),
        ["-c"] => last(&host, &cwd),
        _ => new_id(),
    };
    // One gone on with keeps the time it was made.
    let was = std::fs::read(host.join("sessions").join(&id).join("meta.json")).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let made = was.and_then(|m| m["createdAtMs"].as_u64()).unwrap_or_else(now_ms);
    let mut s = Session { host, cwd, id, made };
    println!("fake-grok argv: {args:?}");
    println!("fake-grok ready {}", s.id);
    title("grok");
    let mut asked = String::new();
    if let Some(ask) = args.last().filter(|a| a.contains(' ')) {
        asked.clone_from(ask);
        s.ask(ask);
        title("\u{280b} Thinking | grok");
    }
    let mut calls = 0;
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let line = line.trim();
        let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
        match cmd {
            "prompt" => {
                asked = rest.to_owned();
                s.ask(rest);
                println!("fake-grok prompt {rest}");
            }
            "again" => s.ask(&asked),
            "tool" => {
                calls += 1;
                s.write("assistant", json!([{ "type": "text", "text": "A note." }, { "type": "tool_use", "id": format!("call-{calls}"), "name": "Shell", "input": { "command": rest } }]));
                println!("fake-grok tool {rest}");
            }
            "edit" => {
                calls += 1;
                s.write("assistant", json!([{ "type": "tool_use", "id": format!("call-{calls}"), "name": "StrReplace", "input": { "path": rest, "old_string": "a", "new_string": "b\nc" } }]));
                println!("fake-grok edit {rest}");
            }
            "answer" => {
                s.write("assistant", json!([{ "type": "text", "text": rest.replace('|', "\n") }]));
                println!("fake-grok answered");
                title("Invented | grok");
            }
            "model" => {
                for (name, text) in [("grok-session-effort", rest.replace(' ', "\n")), ("grok-session-model", rest.split(' ').next().unwrap().to_owned())] {
                    std::fs::write(s.dir().join(name), text).unwrap();
                }
                println!("fake-grok model {rest}");
            }
            "busy" => title("\u{280b} Thinking | Invented | grok"),
            "approve" => title("Action required | Invented | grok"),
            "idle" => title("Invented | grok"),
            "hook" => hook(&exe, &s, rest, true),
            "plainhook" => hook(&exe, &s, rest, false),
            "exit" => {
                title("");
                return;
            }
            _ => {}
        }
    }
}
