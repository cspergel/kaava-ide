//! `kaava-test-fake-codex`: a stand-in for OpenAI's Codex CLI in the Codex tests (the adapters
//! plan, Task C1). **No real Codex runs in a test**, and none was run to write this: it follows
//! Codex's public source (openai/codex `57b493a`, `tests/fixtures/codex/README.md`), to be checked
//! against the recording H-P1. A test copies it as `codex.exe` beside a sidecar `<exe>.codex-home`
//! naming a scratch Codex home, and runs it as the supervisor's Codex (`KAAVA_CODEX_PATH`).
//!
//! - **At start** it prints `fake-codex argv: [...]` (its arguments after its own path) and
//!   `fake-codex ready <id>`, and sets the title Codex's TUI sets at its prompt (its folder's name:
//!   the default title with no spinner and an unnamed thread). With `resume <id>` it continues that
//!   session; with `fork <id>` it starts a new one, forked from it.
//! - **Its rollout** is made only at the first prompt, as Codex makes it (`deferred_creation`):
//!   `<home>\sessions\YYYY\MM\DD\rollout-<time>-<id>.jsonl`, its first line `session_meta` (the id,
//!   the start time, the folder, `source: cli`). Its day folder and time are **UTC** here (Codex's
//!   are local; nothing in Kaava reads them). A resume appends to the session's own rollout.
//! - **On stdin lines:** `prompt <text>` (a `user_message`, the rollout made if it is not yet),
//!   `busy` (a spinner title, `⠋ <folder>`), `approve` (`[ ! ] Action Required | <folder>`), `idle`
//!   (the folder's name), `tool <command>` (an `exec_command` call and its output), `new` (`/new`: a
//!   new session, its rollout at its next prompt), `answer <text>` (its turn's last answer,
//!   `|` a line break, the turn over), `exit` (exits 0). A first message on its command line (after
//!   `--sandbox …`, or alone, a task's) starts a turn at once, as Codex's does.
//! - **It changes files** on `write <path>|<text>` (a file in its own folder, its folders made; `\n`
//!   in the text is a line break: `fake-codex wrote <path>`) and `delete <path>` (`fake-codex deleted
//!   <path>`), as an agent at work does.
//! - **Its own state report**, as Codex CLI 0.179 sends it (recorded H-P1, 2026-12-20): OSC 7501
//!   `state=idle:app=codex` at start and at `idle`, `working` at `busy`, `blocked` (`kind=permission`)
//!   at `approve`, and `state=clear` as it exits.
//! - **Sidecar `<exe>.turns`:** turns it plays by itself when a prompt holds their words (`play.rs`). Its
//!   input is raw then, with bracketed paste on, as the real one's is: a line that is no command is a prompt.
#[path = "play.rs"]
mod play;

use std::{
    io::{BufRead, Write},
    path::PathBuf,
    sync::{Arc, atomic::{AtomicBool, Ordering::SeqCst}},
    time::{SystemTime, UNIX_EPOCH},
};

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64
}

/// `ms` as `YYYY-MM-DDTHH:MM:SS.fffZ` (UTC), and its folder and file-name forms.
fn civil(ms: u64) -> (i64, u32, u32, u32, u32, u32, u32) {
    let (secs, milli) = ((ms / 1000) as i64, (ms % 1000) as u32);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, (rem / 3600) as u32, (rem % 3600 / 60) as u32, (rem % 60) as u32, milli)
}

fn iso(ms: u64) -> String {
    let (y, m, d, hh, mm, ss, f) = civil(ms);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}.{f:03}Z")
}

fn new_id() -> String {
    // A UUID's shape from the clock and the pid (unique enough for a test's few sessions).
    let n = now_ms() as u128 * 1_000_003 + u128::from(std::process::id());
    let h = format!("{:032x}", n ^ 0x0190_0000_0000_7000_8000_0000_0000_0000);
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

struct Session {
    id: String,
    started: u64,
    file: Option<PathBuf>,
    forked_from: Option<String>,
}

fn json(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}

fn append(path: &PathBuf, line: &str) {
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
    f.write_all(format!("{line}\n").as_bytes()).unwrap();
}

fn main() {
    let exe = std::env::current_exe().unwrap();
    let sidecar = PathBuf::from(format!("{}.codex-home", exe.display()));
    let home = PathBuf::from(std::fs::read_to_string(&sidecar).unwrap_or_else(|e| panic!("{}: {e}", sidecar.display())).trim());
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cwd = std::env::current_dir().unwrap();
    let folder = cwd.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let title = |t: &str| {
        print!("\x1b]0;{t}\x07");
        std::io::stdout().flush().unwrap();
    };
    let report = |state: &str| {
        print!("\x1b]7501;{state}\x07");
        std::io::stdout().flush().unwrap();
    };
    let fresh = |forked_from: Option<String>| Session { id: new_id(), started: now_ms(), file: None, forked_from };
    let mut s = match args.as_slice() {
        [cmd, last @ ..] if cmd == "resume" && (last.is_empty() || last == ["--last"]) => {
            // The folder's last written one: `--last`, and what the user picks in its picker here.
            let here = json(&cwd.to_string_lossy());
            let mut found: Vec<_> = walk(&home.join("sessions")).into_iter().filter(|p| std::fs::read_to_string(p).is_ok_and(|t| t.lines().next().unwrap_or("").contains(&here))).collect();
            found.sort_by_key(|p| std::fs::metadata(p).unwrap().modified().unwrap());
            let file = found.pop().expect("a session to resume");
            let name = file.file_stem().unwrap().to_string_lossy().into_owned();
            Session { id: name[name.len() - 36..].to_owned(), started: now_ms(), file: Some(file), forked_from: None }
        }
        [cmd, id] if cmd == "resume" => {
            let found = walk(&home.join("sessions")).into_iter().find(|p| p.to_string_lossy().contains(id.as_str()));
            Session { id: id.clone(), started: now_ms(), file: found, forked_from: None }
        }
        [cmd, id] if cmd == "fork" => fresh(Some(id.clone())),
        _ => fresh(None),
    };
    println!("fake-codex argv: {args:?}");
    println!("fake-codex ready {}", s.id);
    title(&folder);
    report("state=idle:app=codex");
    // A first message (a review's, a task's): its turn starts at once, as Codex's own `[PROMPT]` does.
    let first = match if args.first().is_some_and(|a| a == "-m") { &args[2..] } else { &args[..] } {
        [flag, _, _, _, ask] if flag == "--sandbox" => Some(ask),
        [ask] if ask != "resume" && !ask.starts_with('-') => Some(ask),
        _ => None,
    };
    if let Some(ask) = first {
        let path = rollout(&home, &cwd, &mut s);
        append(&path, &format!(r#"{{"timestamp":"{}","type":"event_msg","payload":{{"type":"user_message","message":{},"local_images":[],"text_elements":[]}}}}"#, iso(now_ms()), json(ask)));
        title(&format!("\u{280b} {folder}"));
        report("state=working:app=codex");
    }
    let asking = Arc::new(AtomicBool::new(false));
    let mut turns = play::Turns::of(&exe);
    let mut lines: Box<dyn Iterator<Item = String>> = if turns.is_some() {
        play::raw_console_input();
        print!("\x1b[?2004h");
        std::io::stdout().flush().unwrap();
        Box::new(play::input_lines(false, Arc::clone(&asking)))
    } else {
        Box::new(std::io::stdin().lock().lines().map_while(Result::ok))
    };
    let mut calls = 0;
    while let Some(line) = lines.next() {
        let line = line.trim().to_owned();
        let (cmd, rest) = line.split_once(' ').unwrap_or((line.as_str(), ""));
        match cmd {
            "prompt" => {
                let path = rollout(&home, &cwd, &mut s);
                append(&path, &format!(r#"{{"timestamp":"{}","type":"event_msg","payload":{{"type":"user_message","message":{},"local_images":[],"text_elements":[]}}}}"#, iso(now_ms()), json(rest)));
                println!("fake-codex prompt {rest}");
            }
            // The turn ends with this answer (`|` for a line break).
            "answer" => {
                let path = rollout(&home, &cwd, &mut s);
                append(&path, &format!(r#"{{"timestamp":"{}","type":"event_msg","payload":{{"type":"task_complete","turn_id":"t1","last_agent_message":{}}}}}"#, iso(now_ms()), json(&rest.replace('|', "\n"))));
                println!("fake-codex answered");
                title(&folder);
                report("state=done:app=codex");
            }
            "tool" => {
                let path = rollout(&home, &cwd, &mut s);
                let args = serde_json::json!({ "cmd": rest }).to_string();
                append(&path, &format!(r#"{{"timestamp":"{}","type":"response_item","payload":{{"type":"function_call","name":"exec_command","arguments":{},"call_id":"call_{}"}}}}"#, iso(now_ms()), json(&args), now_ms()));
                println!("fake-codex tool {rest}");
            }
            "write" => {
                let (path, text) = rest.split_once('|').unwrap_or((rest, ""));
                let file = cwd.join(path);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(&file, text.replace("\\n", "\n")).unwrap();
                println!("fake-codex wrote {path}");
            }
            "delete" => {
                std::fs::remove_file(cwd.join(rest)).unwrap();
                println!("fake-codex deleted {rest}");
            }
            "busy" => {
                title(&format!("\u{280b} {folder}"));
                report("state=working:app=codex");
            }
            "approve" => {
                title(&format!("[ ! ] Action Required | {folder}"));
                report("state=blocked:app=codex:kind=permission");
            }
            "idle" => {
                title(&folder);
                report("state=idle:app=codex");
            }
            "new" => {
                s = fresh(None);
                println!("fake-codex ready {}", s.id);
            }
            "exit" => {
                report("state=clear");
                title("");
                return;
            }
            _ if turns.is_some() && !line.is_empty() && line != play::ESC_KEY => {
                let path = rollout(&home, &cwd, &mut s);
                let event = |payload: serde_json::Value| append(&path, &serde_json::json!({"timestamp": iso(now_ms()), "type": "event_msg", "payload": payload}).to_string());
                event(serde_json::json!({"type": "task_started", "turn_id": "t1"}));
                event(serde_json::json!({"type": "user_message", "message": line, "local_images": [], "text_elements": []}));
                print!("\r\n\u{203a} {}\r\n\u{203a} \r\n", line.replace('\n', "\r\n  "));
                let Some(steps) = turns.as_mut().and_then(|t| t.next(&line)) else { continue };
                let busy = || {
                    title(&format!("\u{280b} {folder}"));
                    report("state=working:app=codex");
                };
                busy();
                let (mut stays, mut last) = (false, String::new());
                for s in &steps {
                    let words = |k: &str| s[k].as_str().unwrap_or_default().to_owned();
                    calls += 1;
                    let id = format!("exec-{calls}");
                    let ran = |cmd: &str, out: &str, failed: bool| event(serde_json::json!({"type": "item_completed", "item": {"type": "CommandExecution", "id": id, "command": ["powershell.exe", "-Command", cmd], "aggregated_output": out, "exit_code": i32::from(failed), "status": if failed { "failed" } else { "completed" }}}));
                    if let Some(ms) = s["wait"].as_u64() {
                        std::thread::sleep(std::time::Duration::from_millis(ms));
                    } else if s["said"].is_string() {
                        last = words("said");
                        event(serde_json::json!({"type": "agent_message", "message": last}));
                        println!("{}", last.replace('\n', "\r\n"));
                    } else if s["read"].is_string() {
                        ran(&format!("Get-Content {}", words("read")), "[the file]", false);
                    } else if s["ran"].is_string() {
                        ran(&words("ran"), &words("out"), s["failed"] == true);
                    } else if s["edit"].is_string() {
                        let file = cwd.join(words("edit"));
                        let diff = format!("@@ -1 +1 @@\n{}", play::edit(&file, &words("text")).join("\n"));
                        event(serde_json::json!({"type": "item_completed", "item": {"type": "FileChange", "id": id, "status": "completed", "changes": {file.to_string_lossy(): {"type": "update", "unified_diff": diff}}}}));
                    } else if s["ask"].is_array() {
                        asking.store(true, SeqCst);
                        play::draw(&s["ask"]);
                        title(&format!("[ ! ] Action Required | {folder}"));
                        report("state=blocked:app=codex:kind=permission");
                        let key = play::answer(&s["ask"], &mut lines);
                        asking.store(false, SeqCst);
                        print!("\x1b[2J\x1b[H\x1b[?25h");
                        println!("fake-codex answered {key}");
                        busy();
                    } else if s["stay"] == true {
                        stays = true;
                    }
                    std::io::stdout().flush().unwrap();
                }
                if !stays {
                    event(serde_json::json!({"type": "task_complete", "turn_id": "t1", "last_agent_message": last}));
                    print!("\u{203a} \r\n");
                    title(&folder);
                    report("state=done:app=codex");
                }
            }
            _ => {}
        }
    }
}

/// The session's rollout, made with its `session_meta` if it is not yet.
fn rollout(home: &std::path::Path, cwd: &std::path::Path, s: &mut Session) -> PathBuf {
    if let Some(p) = &s.file {
        return p.clone();
    }
    let (y, m, d, hh, mm, ss, _) = civil(s.started);
    let day = home.join("sessions").join(format!("{y:04}")).join(format!("{m:02}")).join(format!("{d:02}"));
    std::fs::create_dir_all(&day).unwrap();
    let path = day.join(format!("rollout-{y:04}-{m:02}-{d:02}T{hh:02}-{mm:02}-{ss:02}-{}.jsonl", s.id));
    let fork = s.forked_from.as_ref().map(|f| format!(r#","forked_from_id":"{f}""#)).unwrap_or_default();
    let meta = format!(
        r#"{{"timestamp":"{t}","type":"session_meta","payload":{{"session_id":"{id}","id":"{id}"{fork},"timestamp":"{st}","cwd":{cwd},"originator":"codex_cli_rs","cli_version":"0.170.0","source":"cli","model_provider":"openai","base_instructions":{{"text":"(fake)"}}}}}}"#,
        t = iso(now_ms()),
        id = s.id,
        st = iso(s.started),
        cwd = json(&cwd.to_string_lossy())
    );
    append(&path, &meta);
    s.file = Some(path.clone());
    path
}

fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}
