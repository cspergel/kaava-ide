//! The Spy live (the Spy plan, Task 4): an in-process supervisor runs the fake Claude
//! (`kaava-test-fake-claude`, no real Claude) in Claude tabs with a scratch Claude folder, and a
//! connection that sent `watch_spy` sees each tab's subagents and tool calls as the fake writes
//! them: S1 (launch to done), S4 (the process ends: lost), S7 (`/clear`: no children), a worktree's
//! exit while watched, A2 (idle: no read, no message), A3 (latency), the coalescing, and A5 (the
//! supervisor writes nothing under Claude's folder).
//!
//! One test, its steps in turn: it sets the supervisor's own environment (`KAAVA_CLAUDE_PATH`,
//! `KAAVA_CLAUDE_CONFIG_DIR`) before anything else runs in this binary.
mod common;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use common::{Client, Frame};
use kaava_ipc::{ChildState, ClientMsg, FEATURE_SPY, Program, ServerMsg, SessionId, SpyState};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const TOKEN: &str = "secret";

/// Every file under `dir`: its path, size and write time.
fn tree(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let m = e.metadata().unwrap();
            if m.is_dir() {
                todo.push(e.path());
            } else {
                out.push((e.path(), m.len(), m.modified().unwrap()));
            }
        }
    }
    out.sort();
    out
}

/// The next `spy` of session `id` that `pred` accepts (others skipped).
async fn spy_until(c: &mut Client, id: SessionId, pred: impl Fn(&SpyState) -> bool) -> SpyState {
    let ServerMsg::Spy { spy, .. } = c.expect(|m| matches!(m, ServerMsg::Spy { session_id, spy } if *session_id == id && pred(spy))).await else { unreachable!() };
    *spy
}

fn child<'a>(s: &'a SpyState, id: &str) -> Option<&'a kaava_ipc::Child> {
    s.children.iter().find(|c| c.id == id)
}

fn has(s: &SpyState, id: &str, state: ChildState) -> bool {
    child(s, id).is_some_and(|c| c.state == state)
}

async fn spawn_claude(c: &mut Client, cwd: &Path) -> SessionId {
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(cwd.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    c.attach(session.session_id).await;
    c.output_until(session.session_id, "fake-claude ready ").await;
    session.session_id
}

/// Types `line` into the fake and waits for its answer `done`.
async fn say(c: &mut Client, id: SessionId, line: &str, done: &str) {
    c.input(id, &format!("{line}\r")).await;
    c.output_until(id, done).await;
}

/// Waits until session `id`'s Spy is quiet: 2 s with no message and no read, within 30 s.
async fn settle(c: &mut Client, id: SessionId, manager: &SessionManager) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let reads = manager.spy_reads();
        if spy_count(c, id, Duration::from_secs(2)).await == 0 && manager.spy_reads() == reads {
            return;
        }
        assert!(Instant::now() < end, "the spy never settled: it reads or sends while nothing changes");
    }
}

/// How many `spy` messages of session `id` come within `d` (nothing else is expected).
async fn spy_count(c: &mut Client, id: SessionId, d: Duration) -> usize {
    let deadline = tokio::time::Instant::now() + d;
    let mut n = 0;
    while let Ok(f) = tokio::time::timeout_at(deadline, c.next()).await {
        if matches!(f, Frame::Msg(ServerMsg::Spy { session_id, .. }) if session_id == id) {
            n += 1;
        }
    }
    n
}

#[tokio::test(flavor = "multi_thread")]
async fn the_spy_live() {
    let dir = tempfile::tempdir().unwrap();
    let (claude, bin, work) = (dir.path().join("claude"), dir.path().join("bin"), dir.path().join("work"));
    // A Claude folder as a used one is: `projects/` and `sessions/` there already (the tab's own
    // project folder not yet).
    for d in [&claude.join("projects"), &claude.join("sessions"), &bin, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake = bin.join("claude.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
    // SAFETY: the only test in this binary, and nothing else runs yet: no thread reads the
    // environment while it is set.
    unsafe {
        std::env::set_var("KAAVA_CLAUDE_PATH", &fake);
        std::env::set_var("KAAVA_CLAUDE_CONFIG_DIR", &claude);
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(SessionManager::new(1 << 20));
    let _server = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect_raw(port).await;
    c.send(&ClientMsg::Hello { token: TOKEN.into(), role: None }).await;
    match c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await {
        ServerMsg::Welcome { features, .. } => assert!(features.iter().any(|f| f == FEATURE_SPY), "{features:?}"),
        _ => unreachable!(),
    }
    let mut spy = Client::connect(port, TOKEN).await;
    spy.send(&ClientMsg::WatchSpy).await;

    // ---- S1, the lead's tool now, A3: a background subagent from its launch to done.
    let a = spawn_claude(&mut c, &work).await;
    say(&mut c, a, "prompt", "fake-claude now ").await;
    let t0 = Instant::now();
    say(&mut c, a, "agent a1 Explore the reader", "fake-claude agent a1").await;
    let written = Instant::now();
    let s = spy_until(&mut spy, a, |s| has(s, "a1", ChildState::Working)).await;
    let latency = written.elapsed();
    // The gate is a p95 of 500 ms (measured in the round); one debug-build sample, with room. It
    // is judged by the supervisor's own clock: from the watch's notice of the fake's files to the
    // pass that sent the message. The files' notice (ReadDirectoryChangesW) and the message's way
    // to this client are the machine's, and a loaded one stretches them.
    let waited = manager.spy_waits(a).into_iter().find(|(_, st)| *st == s).map(|(w, _)| w).expect("the message's wait");
    eprintln!("A3: {waited:?} in the supervisor; the fake's files written to the spy message in {latency:?} (typed to message {:?})", t0.elapsed());
    assert!(waited < Duration::from_millis(1000), "{waited:?}");
    let k = child(&s, "a1").unwrap();
    assert_eq!((k.name.as_str(), k.depth, k.tools), ("Explore the reader", 1, 0));
    say(&mut c, a, "subtool a1 Read C:\\w\\src\\reader.ts", "fake-claude subtool a1").await;
    let s = spy_until(&mut spy, a, |s| child(s, "a1").is_some_and(|k| k.tools == 1)).await;
    assert_eq!(child(&s, "a1").unwrap().last_tool.as_ref().map(|t| (t.name.as_str(), t.target.as_deref())), Some(("Read", Some("C:\\w\\src\\reader.ts"))));
    say(&mut c, a, "tool PowerShell pnpm test", "fake-claude tool").await;
    let s = spy_until(&mut spy, a, |s| s.lead.tool.is_some()).await;
    assert_eq!(s.lead.tool.as_ref().map(|t| (t.name.as_str(), t.target.as_deref())), Some(("PowerShell", Some("pnpm test"))));
    say(&mut c, a, "result", "fake-claude result").await;
    let s = spy_until(&mut spy, a, |s| s.lead.tool.is_none() && s.lead.tools >= 2).await;
    assert_eq!(s.lead.tools, 2, "the Agent call and the PowerShell call");
    say(&mut c, a, "finish a1", "fake-claude finished a1").await;
    spy_until(&mut spy, a, |s| has(s, "a1", ChildState::Done)).await;
    // Its detail: the last tool calls.
    spy.send(&ClientMsg::SpyDetail { session_id: a, child: "a1".into() }).await;
    let ServerMsg::SpyDetail { tools, .. } = spy.expect(|m| matches!(m, ServerMsg::SpyDetail { .. })).await else { unreachable!() };
    assert_eq!(tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Read"]);

    // ---- A2: idle, nothing read and nothing sent (a plugin's churn elsewhere aside). Settled
    // first: 2 s with no message and no read (past the 1 s a minor change is held), not a fixed
    // 600 ms, which a loaded machine's late notice of the last step's files outlasted.
    settle(&mut spy, a, &manager).await;
    let reads = manager.spy_reads();
    assert_eq!(spy_count(&mut spy, a, Duration::from_secs(4)).await, 0, "a spy message while nothing changed");
    assert_eq!(manager.spy_reads(), reads, "a file read while nothing changed");

    // ---- The coalescing: 20 calls in a burst are at most 4 messages a second.
    say(&mut c, a, "agent a2 Many calls", "fake-claude agent a2").await;
    spy_until(&mut spy, a, |s| has(s, "a2", ChildState::Working)).await;
    let burst = Instant::now();
    for i in 0..20 {
        c.input(a, &format!("subtool a2 Read f{i}\r")).await;
    }
    let mut n = 0;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let f = tokio::time::timeout_at(deadline, spy.next()).await.expect("the burst's last call never came");
        if let Frame::Msg(ServerMsg::Spy { session_id, spy: s }) = f
            && session_id == a
        {
            n += 1;
            if child(&s, "a2").is_some_and(|k| k.tools == 20) {
                break;
            }
        }
    }
    let took = burst.elapsed().as_secs_f64();
    assert!(n as f64 <= 4.0 * took + 2.0, "{n} messages in {took:.2} s");

    // ---- S4: the process ends while a subagent runs: lost; the watches stop.
    say(&mut c, a, "agent a3 Still going", "fake-claude agent a3").await;
    spy_until(&mut spy, a, |s| has(s, "a3", ChildState::Working)).await;
    c.input(a, "die\r").await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == a)).await;
    let s = spy_until(&mut spy, a, |s| has(s, "a3", ChildState::Lost)).await;
    assert!(has(&s, "a1", ChildState::Done), "a finished one stays done");
    assert_eq!(s.lead.tool, None);

    // ---- S7: `/clear` while a subagent runs: the new conversation has no children.
    let b = spawn_claude(&mut c, &work).await;
    say(&mut c, b, "prompt", "fake-claude now ").await;
    say(&mut c, b, "agent b1 Before the clear", "fake-claude agent b1").await;
    spy_until(&mut spy, b, |s| has(s, "b1", ChildState::Working)).await;
    say(&mut c, b, "clear", "fake-claude now ").await;
    say(&mut c, b, "prompt", "fake-claude now ").await;
    let s = spy_until(&mut spy, b, |s| s.children.is_empty()).await;
    assert_eq!(s.lead.tools, 0);
    say(&mut c, b, "exit", "fake-claude bye").await;

    // ---- A worktree's exit while watched: the transcript moved, its child lost at the end.
    let wt = dir.path().join("repo").join(".claude").join("worktrees").join("wt1");
    std::fs::create_dir_all(&wt).unwrap();
    let w = spawn_claude(&mut c, &wt).await;
    say(&mut c, w, "prompt", "fake-claude now ").await;
    say(&mut c, w, "agent w1 In the worktree", "fake-claude agent w1").await;
    spy_until(&mut spy, w, |s| has(s, "w1", ChildState::Working)).await;
    say(&mut c, w, "worktree-exit", "fake-claude bye").await;
    let s = spy_until(&mut spy, w, |s| has(s, "w1", ChildState::Lost)).await;
    assert_eq!(s.children.len(), 1);

    // Every tab ended: no watch left armed.
    let deadline = Instant::now() + Duration::from_secs(10);
    while manager.spy_watches() > 0 {
        assert!(Instant::now() < deadline, "{} watches left after every tab ended", manager.spy_watches());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // ---- A5: the supervisor writes nothing under Claude's folder: with the fakes gone, a new
    // watcher (every state sent again), details asked, and a while, leave its tree as it was.
    let before = tree(&claude);
    let mut late = Client::connect(port, TOKEN).await;
    late.send(&ClientMsg::WatchSpy).await;
    let s = spy_until(&mut late, a, |_| true).await;
    assert!(has(&s, "a3", ChildState::Lost), "a late watcher gets the last state");
    late.send(&ClientMsg::SpyDetail { session_id: w, child: "w1".into() }).await;
    late.expect(|m| matches!(m, ServerMsg::SpyDetail { .. })).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(tree(&claude), before, "Claude's folder changed with no Claude running");
    for (p, _, _) in &before {
        let name = p.file_name().unwrap().to_string_lossy();
        assert!(name.ends_with(".json") || name.ends_with(".jsonl"), "a file the fake never writes: {}", p.display());
    }
    late.close().await;
    spy.close().await;
    c.close().await;
    manager.kill_all();
}
