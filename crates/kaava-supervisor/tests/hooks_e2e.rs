//! The hook feed, end to end (M8, kaava-native `docs/M8-signal.md`): the fake Claude (no real
//! Claude) typed in a shell tab runs the forwarder (`kaava-test-hook`, built from
//! `crates/kaava-hook`) as Claude Code runs an exec-form command hook, with the documented JSON on
//! its stdin.
//!
//! - **Off** (the default): a tab's environment has no variables and nothing listens.
//! - **On** (the `agent_hooks` setting, from a client): tabs spawned from then on name themselves;
//!   a `watch_hooks` connection is told each tab's state, for the right tab of two, with labels
//!   only. The whole command and the result come only by asking, to the one who asked.
//! - **Foreign (D8):** the same fake started by the test itself with a tab's three variables (not
//!   in the tab's process tree) changes nothing, and is counted.
//! - **Outside any tab:** the forwarder exits at once and sends nothing.
//!
//! It also prints the forwarder's time per event (`--nocapture`), in a tab and outside one.
mod common;

use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    sync::Arc,
    time::Duration,
};

use common::Client;
use kaava_ipc::{
    ClientMsg, Program, ServerMsg, SessionId,
    hooks::{AskKind, HookState, Turn},
};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
    state::Store,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const HOOK: &str = env!("CARGO_BIN_EXE_kaava-test-hook");
const TOKEN: &str = "secret";

async fn serve(state: &Path) -> (u16, Arc<SessionManager>, tokio::task::JoinHandle<anyhow::Result<()>>) {
    std::fs::create_dir_all(state).unwrap();
    let store = Arc::new(Store::open(state).unwrap());
    let manager = Arc::new(SessionManager::new(1 << 20).with_store(store).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    (port, manager, task)
}

/// Every state the watcher was handed, as text (searched for what must never be in one).
static SEEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// The next `hook` for session `id` that satisfies `f`.
async fn state_where(c: &mut Client, id: SessionId, f: impl Fn(&HookState) -> bool) -> HookState {
    loop {
        let ServerMsg::Hook { hook, .. } = c.expect(|m| matches!(m, ServerMsg::Hook { session_id, .. } if *session_id == id)).await else { unreachable!() };
        SEEN.lock().unwrap().push(format!("{hook:?}"));
        if f(&hook) {
            return hook;
        }
    }
}

/// The microseconds a `fake-claude hook <event> exit 0 us <n> ...` line reports.
fn micros(line: &str) -> u64 {
    line.split_whitespace().skip_while(|w| *w != "us").nth(1).and_then(|n| n.parse().ok()).unwrap_or(0)
}

async fn spawn_shell(c: &mut Client, work: &Path) -> SessionId {
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(work.to_string_lossy().into_owned()), cols: 200, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    c.attach(session.session_id).await;
    session.session_id
}

/// The tab's three variables, as its shell has them (`None` each when empty).
async fn vars(c: &mut Client, id: SessionId) -> [String; 3] {
    // The marker is made of two parts, so the typed line's echo never matches it.
    c.input(id, "Write-Output ('VA' + 'RS=[' + $env:KAAVA_SESSION_ID + '|' + $env:KAAVA_HOOK_PORT + '|' + $env:KAAVA_HOOK_TOKEN + ']')\r").await;
    c.output_until(id, "VARS=[").await;
    c.output_until(id, "]").await;
    let seen = c.output(id);
    let at = seen.rfind("VARS=[").unwrap() + 6;
    let inner = &seen[at..at + seen[at..].find(']').unwrap()];
    let p: Vec<String> = inner.split('|').map(str::to_owned).collect();
    [p[0].clone(), p[1].clone(), p[2].clone()]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_tabs_claude_hooks_reach_the_client_as_that_tabs_state() {
    let dir = tempfile::tempdir().unwrap();
    let (claude, bin, work) = (dir.path().join("claude"), dir.path().join("bin"), dir.path().join("work"));
    for d in [&claude.join("projects"), &claude.join("sessions"), &bin, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake = bin.join("claude.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
    std::fs::write(format!("{}.hook", fake.display()), HOOK.as_bytes()).unwrap();
    // SAFETY: the only test in this binary, and nothing else runs yet.
    unsafe {
        std::env::set_var("KAAVA_CLAUDE_CONFIG_DIR", &claude);
        std::env::remove_var("KAAVA_HOOKS");
    }
    common::bundled_conpty();
    let (port, manager, server) = serve(&dir.path().join("state")).await;
    let mut c = Client::connect(port, TOKEN).await;
    let mut watcher = Client::connect(port, TOKEN).await;
    watcher.send(&ClientMsg::WatchHooks).await;

    // Off: no variables in a tab, nothing listens.
    let before = spawn_shell(&mut c, &work).await;
    assert_eq!(vars(&mut c, before).await, [String::new(), String::new(), String::new()], "hooks off: no variable in a tab");
    c.send(&ClientMsg::HooksStatus).await;
    let ServerMsg::HooksStatus(s) = c.expect(|m| matches!(m, ServerMsg::HooksStatus(_))).await else { unreachable!() };
    assert!(!s.on && !s.listening);

    // On, from a client.
    c.send(&ClientMsg::SetSetting { key: "agent_hooks".into(), value: "on".into() }).await;
    let ServerMsg::HooksStatus(s) = watcher.expect(|m| matches!(m, ServerMsg::HooksStatus(_))).await else { unreachable!() };
    assert!(s.on && s.listening, "{s:?}");
    assert_eq!(s.tabs_without, 1, "the tab opened before it was on");

    // Two shell tabs: the states must name the one the fake runs in.
    let other = spawn_shell(&mut c, &work).await;
    let id = spawn_shell(&mut c, &work).await;
    let v = vars(&mut c, id).await;
    assert_eq!(v[0], id.to_string());
    assert!(!v[1].is_empty() && !v[2].is_empty());
    c.input(id, &format!("& '{}'\r", fake.display())).await;
    c.output_until(id, "fake-claude ready ").await;

    c.input(id, "hook UserPromptSubmit\r").await;
    let s = state_where(&mut watcher, id, |s| s.turn == Turn::Working).await;
    assert!(s.conversation.is_some());

    c.input(id, "hook SubagentStart a1 Explore\r").await;
    c.input(id, "hook PermissionRequest Bash\r").await;
    let s = state_where(&mut watcher, id, |s| !s.asks.is_empty()).await;
    assert_eq!(s.turn, Turn::NeedsYou);
    let ask = &s.asks[0];
    assert_eq!((ask.kind, ask.tool.as_str(), ask.label.as_deref(), ask.more, ask.detail), (AskKind::Permission, "Bash", Some("made-up"), 1, true));
    let ask_id = ask.id;

    // An agent's ask names the agent.
    c.input(id, "hook-as a1 Explore PermissionRequest Edit\r").await;
    let s = state_where(&mut watcher, id, |s| s.asks.len() == 2).await;
    assert_eq!((s.asks[1].agent_id.as_deref(), s.asks[1].label.as_deref()), (Some("a1"), Some("made-up.rs")));

    // The whole command: only by asking, to the one who asked.
    c.send(&ClientMsg::AskDetail { session_id: id, ask: ask_id }).await;
    let ServerMsg::AskDetail { text, .. } = c.expect(|m| matches!(m, ServerMsg::AskDetail { .. })).await else { unreachable!() };
    assert_eq!(text.as_deref(), Some("made-up --secret-arg && tail"));

    // The lead's next event closes its ask; then the detail is gone.
    c.input(id, "hook Stop\r").await;
    let s = state_where(&mut watcher, id, |s| s.asks.len() == 1).await;
    assert_eq!(s.asks[0].agent_id.as_deref(), Some("a1"));
    c.send(&ClientMsg::AskDetail { session_id: id, ask: ask_id }).await;
    let ServerMsg::AskDetail { text, .. } = c.expect(|m| matches!(m, ServerMsg::AskDetail { .. })).await else { unreachable!() };
    assert_eq!(text, None, "closed: no text");

    // The agent finishes: its ask closes, its result is held, sent only when asked.
    c.input(id, "hook-as a1 Explore PostToolUse Edit src/a.rs\r").await;
    c.input(id, "hook SubagentStop a1 Explore\r").await;
    let s = state_where(&mut watcher, id, |s| s.asks.is_empty()).await;
    assert_eq!(s.turn, Turn::Done);
    c.send(&ClientMsg::AgentReport { session_id: id, agent: Some("a1".into()) }).await;
    let ServerMsg::AgentReport(r) = c.expect(|m| matches!(m, ServerMsg::AgentReport(_))).await else { unreachable!() };
    assert_eq!(r.result.as_deref(), Some("A made-up report."));
    assert_eq!(r.files, ["src/a.rs"]);
    // No argument and no report text in anything the watcher was sent.
    let seen = format!("{:?} {:?}", SEEN.lock().unwrap(), watcher.take_passed());
    assert!(!seen.contains("secret-arg"), "no argument in a state");
    assert!(!seen.contains("made-up report"), "no report text in a state");

    // The plugin is reporting.
    c.send(&ClientMsg::HooksStatus).await;
    let ServerMsg::HooksStatus(s) = c.expect(|m| matches!(m, ServerMsg::HooksStatus(_))).await else { unreachable!() };
    assert_eq!(s.plugin.as_ref().map(|p| p.version.as_str()), Some("0.1.1"));
    assert!(s.events >= 6);

    // Timing in a tab: 20 events, each through a new forwarder process, as Claude Code runs it.
    let mut times = Vec::new();
    for _ in 0..20 {
        c.input(id, "hook Stop\r").await;
        c.output_until(id, "fake-claude hook Stop exit 0 us ").await;
        c.output_until(id, " out ").await;
        let seen = c.output(id);
        let tail = &seen[seen.rfind("fake-claude hook Stop exit 0 us ").unwrap()..];
        times.push(micros(tail));
    }
    times.sort();
    println!("M8: forwarder in a tab, per event (us): p50 {} p90 {} max {}", times[10], times[18], times[19]);

    // Foreign (must fail without the chain check): the fake started by the test itself with the
    // tab's three variables. Nothing changes; it is counted.
    let foreign_before = s.foreign;
    let mut outsider = std::process::Command::new(&fake)
        .current_dir(&work)
        .env("KAAVA_SESSION_ID", &v[0])
        .env("KAAVA_HOOK_PORT", &v[1])
        .env("KAAVA_HOOK_TOKEN", &v[2])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(outsider.stdout.take().unwrap());
    let mut line = String::new();
    while !line.contains("fake-claude ready") {
        line.clear();
        assert!(out.read_line(&mut line).unwrap() > 0);
    }
    let mut stdin = outsider.stdin.take().unwrap();
    watcher.take_passed();
    writeln!(stdin, "hook PermissionRequest Bash").unwrap();
    loop {
        line.clear();
        assert!(out.read_line(&mut line).unwrap() > 0);
        if line.contains("fake-claude hook PermissionRequest") {
            break;
        }
    }
    // (A late, paced state of the timing run above may still come: only an ask would be the
    // outsider's.)
    let quiet = tokio::time::timeout(Duration::from_millis(700), watcher.expect(|m| matches!(m, ServerMsg::Hook { hook, .. } if !hook.asks.is_empty()))).await;
    assert!(quiet.is_err(), "a program outside the tab's process tree changes nothing");
    c.send(&ClientMsg::HooksStatus).await;
    let ServerMsg::HooksStatus(s) = c.expect(|m| matches!(m, ServerMsg::HooksStatus(_))).await else { unreachable!() };
    assert_eq!(s.foreign, foreign_before + 1, "counted as foreign");
    writeln!(stdin, "exit").unwrap();
    let _ = outsider.wait();

    // Outside any tab (no KAAVA_* variables): the forwarder exits at once and sends nothing.
    let mut outside = std::process::Command::new(&fake)
        .current_dir(&work)
        .env_remove("KAAVA_SESSION_ID")
        .env_remove("KAAVA_HOOK_PORT")
        .env_remove("KAAVA_HOOK_TOKEN")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(outside.stdout.take().unwrap());
    line.clear();
    while !line.contains("fake-claude ready") {
        line.clear();
        assert!(out.read_line(&mut line).unwrap() > 0);
    }
    let mut stdin = outside.stdin.take().unwrap();
    let mut out_times = Vec::new();
    for _ in 0..20 {
        writeln!(stdin, "hook Stop").unwrap();
        loop {
            line.clear();
            assert!(out.read_line(&mut line).unwrap() > 0);
            if line.contains("fake-claude hook Stop") {
                break;
            }
        }
        assert!(line.contains("exit 0") && line.contains("out 0 err 0"), "{line}");
        out_times.push(micros(&line));
    }
    out_times.sort();
    println!("M8: forwarder outside Kaava, per event (us): p50 {} p90 {} max {}", out_times[10], out_times[18], out_times[19]);
    let quiet = tokio::time::timeout(Duration::from_millis(500), watcher.expect(|m| matches!(m, ServerMsg::Hook { .. }))).await;
    assert!(quiet.is_err(), "the outside fake sent nothing");
    writeln!(stdin, "exit").unwrap();
    let _ = outside.wait();
    let _ = other;

    // Off again: it stops listening and forgets; each tab's watchers get an empty, newer state
    // first (must fail without it: a client would keep showing the last asks).
    watcher.take_passed();
    c.input(id, "hook PermissionRequest Bash\r").await;
    let held = state_where(&mut watcher, id, |s| !s.asks.is_empty()).await;
    c.send(&ClientMsg::SetSetting { key: "agent_hooks".into(), value: "off".into() }).await;
    let emptied = state_where(&mut watcher, id, |s| s.seq > held.seq).await;
    assert!(emptied.asks.is_empty() && emptied.conversation.is_none(), "{emptied:?}");
    let ServerMsg::HooksStatus(s) = watcher.expect(|m| matches!(m, ServerMsg::HooksStatus(_))).await else { unreachable!() };
    assert!(!s.on && !s.listening);
    c.send(&ClientMsg::AgentReport { session_id: id, agent: Some("a1".into()) }).await;
    let ServerMsg::AgentReport(r) = c.expect(|m| matches!(m, ServerMsg::AgentReport(_))).await else { unreachable!() };
    assert_eq!(r.result, None, "off forgets the results");

    c.input(id, "exit\r").await;
    manager.kill_all();
    server.abort();
}
