//! The Codex recording (the adapters plan, Task C0 / H-P1): **the real Codex CLI** through Kaava's
//! own spawn path, driven a step at a time. Ignored: it runs only by hand, with the user's OK (each
//! prompt is on the user's Codex plan), as
//!
//! ```text
//! KAAVA_CODEX_REC=<dir> cargo test -p kaava-supervisor --test codex_record -- --ignored --nocapture
//! ```
//!
//! `<dir>` holds `home\` (the scratch `CODEX_HOME`, made by hand: the user's sign-in copied in, never
//! the user's own `~/.codex`) and `cmd.txt`, read line by line as it grows:
//!
//! - `codex <name> <cwd>`: `spawn_agent codex` (no argument, as typed); `shell <name> <cwd>`: a shell;
//! - `type <name> <text>`: input, with `\r`, `\n`, `\t`, `\e` and `\xHH`; `paste <name> <text>`: the
//!   same in a bracketed paste;
//! - `resume <name> <new name>`: `resume_agent` (mode `resume`); `kill <name>`; `quit`.
//!
//! After every step and every 500 ms it writes, per tab: `raw-<name>.bin` (its output),
//! `screen-<name>.txt` (the engine's canonical dump), `titles-<name>.txt` (each OSC 0/2 title with
//! its time) and `modes-<name>.txt` (each DEC private mode set or reset, with its time); and
//! `events.jsonl` (every message, timed) and `rollouts.txt` (the files under `home\sessions\`).
mod common;

use std::{
    collections::HashMap,
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, Program, ResumeMode, ServerMsg, SessionId};
use kaava_supervisor::{
    engine::{Engine, canonical},
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify};

const TOKEN: &str = "secret";
const COLS: u16 = 120;
const ROWS: u16 = 34;

#[derive(Default)]
struct Tab {
    raw: Vec<u8>,
    titles: String,
    modes: String,
    /// Where the title and mode scan left off.
    scanned: usize,
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('e') => out.push('\x1b'),
            Some('\\') => out.push('\\'),
            Some('x') => {
                let h: String = [it.next(), it.next()].into_iter().flatten().collect();
                if let Ok(b) = u8::from_str_radix(&h, 16) {
                    out.push(b as char);
                }
            }
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// The titles (OSC 0 and 2) and DEC private modes in `tab.raw[tab.scanned..]`, stamped `t`.
fn scan(tab: &mut Tab, t: u128) {
    let b = &tab.raw;
    let mut i = tab.scanned;
    let mut keep = i;
    while i < b.len() {
        if b[i] == 0x1b && i + 1 < b.len() && b[i + 1] == b']' {
            // OSC: up to BEL or ST; an unfinished one waits for more.
            let Some(end) = (i + 2..b.len()).find(|&k| b[k] == 0x07 || (b[k] == 0x1b && b.get(k + 1) == Some(&b'\\'))) else { break };
            let body = String::from_utf8_lossy(&b[i + 2..end]).into_owned();
            if let Some(title) = body.strip_prefix("0;").or_else(|| body.strip_prefix("2;")) {
                let _ = writeln!(tab.titles, "{t}\t{title:?}");
            } else {
                let code = body.split(';').next().unwrap_or("");
                let _ = writeln!(tab.modes, "{t}\tOSC {code} ({} bytes)", body.len());
            }
            i = end + if b[end] == 0x07 { 1 } else { 2 };
            keep = i;
            continue;
        }
        if b[i] == 0x1b && i + 2 < b.len() && b[i + 1] == b'[' && b[i + 2] == b'?' {
            let Some(end) = (i + 3..b.len()).find(|&k| (0x40..=0x7e).contains(&b[k])) else { break };
            if b[end] == b'h' || b[end] == b'l' {
                let _ = writeln!(tab.modes, "{t}\t?{}{}", String::from_utf8_lossy(&b[i + 3..end]), b[end] as char);
            }
            i = end + 1;
            keep = i;
            continue;
        }
        i += 1;
        keep = i;
    }
    tab.scanned = keep;
}

fn rollouts(home: &Path) -> String {
    let mut out = String::new();
    let mut stack = vec![home.join("sessions")];
    let mut files = Vec::new();
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                files.push((p.strip_prefix(home).unwrap_or(&p).display().to_string(), e.metadata().map_or(0, |m| m.len())));
            }
        }
    }
    files.sort();
    for (p, n) in files {
        let _ = writeln!(out, "{p}\t{n}");
    }
    out
}

fn write_all(dir: &Path, home: &Path, tabs: &mut HashMap<String, (SessionId, Tab)>, events: &str, t: u128) {
    for (name, (_, tab)) in tabs.iter_mut() {
        scan(tab, t);
        let _ = std::fs::write(dir.join(format!("raw-{name}.bin")), &tab.raw);
        let mut e = Engine::new(COLS, ROWS);
        for c in tab.raw.chunks(4096) {
            e.feed(c);
        }
        let _ = std::fs::write(dir.join(format!("screen-{name}.txt")), canonical::dump(&e));
        let _ = std::fs::write(dir.join(format!("titles-{name}.txt")), &tab.titles);
        let _ = std::fs::write(dir.join(format!("modes-{name}.txt")), &tab.modes);
    }
    let _ = std::fs::write(dir.join("events.jsonl"), events);
    let _ = std::fs::write(dir.join("rollouts.txt"), rollouts(home));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "runs the real Codex CLI on the user's plan: by hand only (Task C0)"]
async fn record_the_real_codex() {
    let Some(dir) = std::env::var_os("KAAVA_CODEX_REC").map(PathBuf::from) else { panic!("set KAAVA_CODEX_REC") };
    let home = dir.join("home");
    assert!(home.join("auth.json").is_file(), "the scratch home needs the sign-in copied in");
    let real = std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".codex"));
    assert!(real.as_deref().is_none_or(|r| !home.starts_with(r)), "never the user's own Codex home");
    // SAFETY: the only test in this binary, and nothing else runs yet.
    unsafe {
        std::env::set_var("CODEX_HOME", &home);
        std::env::set_var("KAAVA_CODEX_HOME", &home);
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(SessionManager::new(1 << 22));
    let _server = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect(port, TOKEN).await;
    c.send(&ClientMsg::WatchLinks).await;
    c.send(&ClientMsg::Agents).await;

    let start = Instant::now();
    let mut tabs: HashMap<String, (SessionId, Tab)> = HashMap::new();
    let mut by_id: HashMap<SessionId, String> = HashMap::new();
    // A spawn's or resume's name, until its `spawned` / `resumed` comes.
    let mut naming: Vec<String> = Vec::new();
    let mut events = String::new();
    let mut done = 0usize;
    let mut last_write = Instant::now();
    let limit = Duration::from_secs(45 * 60);
    'run: while start.elapsed() < limit {
        // Frames for up to 100 ms.
        if let Ok(f) = tokio::time::timeout(Duration::from_millis(100), c.next()).await {
            let t = start.elapsed().as_millis();
            match f {
                Frame::Output(id, data) => {
                    if let Some(name) = by_id.get(&id)
                        && let Some((_, tab)) = tabs.get_mut(name)
                    {
                        tab.raw.extend_from_slice(&data);
                    }
                }
                Frame::Msg(m) => {
                    let new_tab = match &m {
                        ServerMsg::Spawned { session } => Some(session.session_id),
                        ServerMsg::Resumed { session, .. } => Some(session.session_id),
                        _ => None,
                    };
                    if let Some(id) = new_tab
                        && !naming.is_empty()
                    {
                        let name = naming.remove(0);
                        by_id.insert(id, name.clone());
                        tabs.insert(name, (id, Tab::default()));
                        c.send(&ClientMsg::Attach { session_id: id }).await;
                    }
                    let _ = writeln!(events, "{{\"t\":{t},\"msg\":{}}}", serde_json::to_string(&m).unwrap_or_default());
                }
                Frame::Closed => break 'run,
            }
        }
        let cmds = std::fs::read_to_string(dir.join("cmd.txt")).unwrap_or_default();
        let lines: Vec<&str> = cmds.lines().collect();
        let mut stepped = false;
        while done < lines.len() {
            let line = lines[done].trim();
            done += 1;
            stepped = true;
            let t = start.elapsed().as_millis();
            let _ = writeln!(events, "{{\"t\":{t},\"step\":{}}}", serde_json::to_string(line).unwrap());
            let mut w = line.splitn(3, ' ');
            let (verb, a, rest) = (w.next().unwrap_or(""), w.next().unwrap_or(""), w.next().unwrap_or(""));
            let id = |n: &str| tabs.get(n).map(|(id, _)| *id);
            match verb {
                "codex" => {
                    naming.push(a.to_string());
                    c.send(&ClientMsg::SpawnAgent { agent: "codex".into(), cwd: Some(rest.to_string()), cols: COLS, rows: ROWS, profile: None, text: None, model: None }).await;
                }
                "shell" => {
                    naming.push(a.to_string());
                    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(rest.to_string()), cols: COLS, rows: ROWS, profile: None, command: None }).await;
                }
                "type" | "paste" => {
                    if let Some(session_id) = id(a) {
                        let text = unescape(rest);
                        let data = if verb == "paste" { format!("\x1b[200~{text}\x1b[201~") } else { text };
                        c.send(&ClientMsg::Input { session_id, data }).await;
                    }
                }
                "resume" => {
                    if let Some(session_id) = id(a) {
                        naming.push(rest.to_string());
                        c.send(&ClientMsg::ResumeAgent { session_id, mode: ResumeMode::Resume, folder: None, profile: None, conversation: None }).await;
                    }
                }
                "kill" => {
                    if let Some(session_id) = id(a) {
                        c.send(&ClientMsg::Kill { session_id }).await;
                    }
                }
                "quit" => break 'run,
                _ => {}
            }
        }
        if stepped || last_write.elapsed() > Duration::from_millis(500) {
            write_all(&dir, &home, &mut tabs, &events, start.elapsed().as_millis());
            last_write = Instant::now();
        }
    }
    for (id, _) in tabs.values() {
        c.send(&ClientMsg::Kill { session_id: *id }).await;
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    write_all(&dir, &home, &mut tabs, &events, start.elapsed().as_millis());
}
