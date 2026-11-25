//! `kaava-test-fake-claude`: a stand-in for Claude Code in the linking tests (Phase 1 plan, Task
//! 10). No real Claude runs in a test. A test copies it into a scratch folder beside a sidecar
//! `<exe>.claude-dir` naming a scratch Claude folder (a session's environment is the user's own, so
//! there is no other way to tell it), and runs it as the supervisor's Claude (`KAAVA_CLAUDE_PATH`).
//!
//! - **At start** it writes `sessions/<pid>.json` in that folder, as Claude does: its own pid and
//!   creation time (`procStart`, FILETIME ticks), a `sessionId` (the one after `--resume`, a new one
//!   with `--fork-session` or without `--resume`), its cwd, `status: idle`. It sets a title and
//!   shows its cursor, as Claude at its prompt.
//! - **It prints** `fake-claude argv: [...]` and `fake-claude env: <hash>` (the environment's
//!   names and values, sorted, hashed), then `fake-claude ready <id>`.
//! - **On stdin lines:** `busy`, `waiting`, `idle` (the status); `clear` (a new id); `prompt` (a
//!   transcript in the encoded project folder); `torn` (half a file, then the whole one 300 ms
//!   later); `exit` (deletes its file, exits 0); `die` (exits 1, the file left behind).
//! - **Sidecars** `<exe>.stale-first` (a stale file of another process first, L14) and
//!   `<exe>.torn-first` (half a file first, L15).
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    io::{BufRead, Write},
    path::{Path, PathBuf},
};

fn main() {
    let exe = std::env::current_exe().unwrap();
    let sidecar = PathBuf::from(format!("{}.claude-dir", exe.display()));
    let claude = PathBuf::from(std::fs::read_to_string(&sidecar).unwrap_or_else(|e| panic!("{}: {e}", sidecar.display())).trim());
    let args: Vec<String> = std::env::args().collect();
    let resume = args.iter().position(|a| a == "--resume").and_then(|i| args.get(i + 1)).filter(|a| !a.starts_with("--")).cloned();
    let fork = args.iter().any(|a| a == "--fork-session");
    let mut id = match (resume, fork) {
        (Some(id), false) => id,
        _ => kaava_supervisor::session::new_key(),
    };
    let pid = std::process::id();
    let proc_start = kaava_ipc::endpoint::process_started(pid).expect("its own creation time");
    let cwd = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let mut env: Vec<(String, String)> = std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect();
    env.sort();
    let mut h = DefaultHasher::new();
    env.hash(&mut h);
    let sessions = claude.join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let file = sessions.join(format!("{pid}.json"));
    let write = |id: &str, status: &str| write_atomic(&file, &body(pid, proc_start, id, &cwd, status));
    // L14: a stale file of a dead process that had this PID (another creation time, another id)
    // first; L15: half a file first. Each asked for by a sidecar beside the exe.
    if Path::new(&format!("{}.stale-first", exe.display())).exists() {
        write_atomic(&file, &body(pid, proc_start - 1, &kaava_supervisor::session::new_key(), &cwd, "idle"));
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }
    if Path::new(&format!("{}.torn-first", exe.display())).exists() {
        let whole = body(pid, proc_start, &id, &cwd, "idle");
        std::fs::write(&file, &whole[..whole.len() / 2]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    write(&id, "idle");
    // A title and the cursor shown: Claude at its prompt.
    print!("\x1b]2;\u{2733} Claude Code\x07\x1b[?25h");
    println!("fake-claude argv: {:?}", args);
    println!("fake-claude env: {:016x}", h.finish());
    println!("fake-claude cwd: {cwd}|");
    println!("fake-claude ready {id}");
    std::io::stdout().flush().unwrap();
    let mut status = "idle".to_string();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        match line.trim() {
            s @ ("busy" | "waiting" | "idle") => status = s.to_string(),
            "clear" => id = kaava_supervisor::session::new_key(),
            "prompt" => {
                let dir = claude.join("projects").join(kaava_supervisor::agents::claude::folder::encode(&cwd));
                std::fs::create_dir_all(&dir).unwrap();
                let record = format!("{{\"type\":\"user\",\"sessionId\":\"{id}\",\"cwd\":{},\"message\":{{\"role\":\"user\",\"content\":\"hello\"}}}}\n", serde_json::to_string(&cwd).unwrap());
                std::fs::OpenOptions::new().create(true).append(true).open(dir.join(format!("{id}.jsonl"))).unwrap().write_all(record.as_bytes()).unwrap();
            }
            "torn" => {
                let whole = body(pid, proc_start, &id, &cwd, &status);
                std::fs::write(&file, &whole[..whole.len() / 2]).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            "exit" => {
                let _ = std::fs::remove_file(&file);
                println!("fake-claude bye");
                std::process::exit(0);
            }
            "die" => std::process::exit(1),
            _ => continue,
        }
        write(&id, &status);
        println!("fake-claude now {id} {status}");
        std::io::stdout().flush().unwrap();
    }
}

fn body(pid: u32, proc_start: u64, id: &str, cwd: &str, status: &str) -> Vec<u8> {
    format!(
        "{{\"pid\":{pid},\"sessionId\":\"{id}\",\"cwd\":{},\"startedAt\":0,\"procStart\":\"{proc_start}\",\"version\":\"fake\",\"kind\":\"interactive\",\"entrypoint\":\"cli\",\"status\":\"{status}\"}}",
        serde_json::to_string(cwd).unwrap()
    )
    .into_bytes()
}

fn write_atomic(path: &Path, bytes: &[u8]) {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes).unwrap();
    std::fs::rename(&tmp, path).unwrap();
}
