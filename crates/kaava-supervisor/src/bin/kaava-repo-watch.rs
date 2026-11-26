//! The supervisor's repo watcher on its own, for the repo-safety harness (`scripts/repo-safety/`,
//! B2-B5 and S1 with Kaava watching): the same hub (`repo/watch.rs`), the same git calls
//! (`git.rs`), no WebSocket and no sessions.
//!
//! ```text
//! kaava-repo-watch <folder>...    watch each folder, the first one shown
//! ```
//!
//! Stdout, one JSON object a line: `{"t": <Unix ms>, "repo": <the repo message>}` for each message
//! the hub sends, and `{"t": …, "stats": {…}}` after a `stats` command. Commands on stdin, one a
//! line: `stats`, `minimize`, `restore`, `quit`. It ends at `quit` or when stdin closes. It never
//! writes anything else, and nothing anywhere but its stdout.
use std::{
    io::{BufRead, Write},
    path::Path,
    sync::{Arc, atomic::Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use kaava_supervisor::{git, repo::watch::RepoHub, session::Backlog};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn line(v: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

fn stats(hub: &RepoHub) -> Value {
    let s = hub.stats();
    let c = hub.counters();
    let n = |a: &std::sync::atomic::AtomicU64| a.load(Ordering::Relaxed);
    json!({
        "statuses": n(&s.statuses), "resolves": n(&s.resolves), "ignores": n(&s.ignores),
        "polls": n(&s.polls), "polls_skipped": n(&s.polls_skipped), "sent": n(&s.sent),
        "peak_in_flight": n(&s.peak_in_flight), "started": n(&s.started), "stopped": n(&s.stopped), "storms": n(&s.storms),
        "steps": n(&s.steps), "rescans": n(&s.rescans),
        "git_spawns": git::spawns(),
        "events": n(&c.events), "kept": n(&c.kept), "wakes": n(&c.wakes), "overflows": n(&c.overflows),
        "worktrees": hub.worktrees(),
    })
}

fn main() {
    let folders: Vec<String> = std::env::args().skip(1).collect();
    if folders.is_empty() || folders.iter().any(|f| f.starts_with('-')) {
        eprintln!("usage: kaava-repo-watch <folder>...");
        std::process::exit(2);
    }
    let hub = RepoHub::new(Arc::new(|_: &Path| false));
    let backlog = Arc::new(Backlog::new(1 << 20, 1 << 19));
    for f in &folders {
        if let Err(e) = hub.watch(&backlog, f) {
            eprintln!("{e}");
            std::process::exit(2);
        }
    }
    hub.view(&backlog, Some(folders[0].as_str()), false);

    // The messages, as the hub queues them, on a thread of their own.
    let printer = {
        let backlog = Arc::clone(&backlog);
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().expect("a runtime");
            rt.block_on(async {
                while let Some(batch) = backlog.next().await {
                    for m in &batch.messages {
                        if let Message::Text(t) = m
                            && let Ok(v) = serde_json::from_str::<Value>(t.as_str())
                        {
                            line(json!({"t": now_ms(), "repo": v}));
                        }
                    }
                    backlog.release(batch.taken);
                }
            });
        })
    };

    for cmd in std::io::stdin().lock().lines() {
        let Ok(cmd) = cmd else { break };
        match cmd.trim() {
            "stats" => line(json!({"t": now_ms(), "stats": stats(&hub)})),
            "minimize" => hub.view(&backlog, Some(folders[0].as_str()), true),
            "restore" => hub.view(&backlog, Some(folders[0].as_str()), false),
            "quit" => break,
            "" => {}
            other => eprintln!("unknown command {other:?}"),
        }
    }
    hub.forget(&backlog);
    backlog.finish();
    let _ = printer.join();
}
