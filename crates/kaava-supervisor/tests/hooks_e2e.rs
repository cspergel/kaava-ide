//! The hook feed, end to end (M8 spike, kaava-native `docs/M8-signal.md`): with the intake on
//! (`KAAVA_HOOKS=1`), a shell tab's environment names the tab and the intake; the fake Claude
//! (no real Claude) typed in it runs the forwarder (`kaava-test-hook`, built from
//! `crates/kaava-hook`) as Claude Code runs an exec-form command hook, with the documented JSON on
//! its stdin. Each event reaches a `watch_links` connection as `hook`, for the right tab, with
//! names and ids only. The same fake outside any tab: the forwarder exits at once, nothing sent.
//!
//! It also prints the spike's measurements (`--nocapture`): the forwarder's time per event as the
//! fake saw it, in a tab and outside one, and a refused connection's time on this machine.
mod common;

use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use common::Client;
use kaava_ipc::{ClientMsg, HookSignal, Program, ServerMsg, SessionId};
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

/// The next `hook` for session `id`.
async fn hook(c: &mut Client, id: SessionId) -> HookSignal {
    let ServerMsg::Hook { hook, .. } = c.expect(|m| matches!(m, ServerMsg::Hook { session_id, .. } if *session_id == id)).await else { unreachable!() };
    hook
}

/// The microseconds a `fake-claude hook <event> exit 0 us <n> ...` line reports.
fn micros(line: &str) -> u64 {
    line.split_whitespace().skip_while(|w| *w != "us").nth(1).and_then(|n| n.parse().ok()).unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_tabs_claude_hooks_reach_the_client_as_that_tab() {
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
        std::env::set_var("KAAVA_HOOKS", "1");
    }
    common::bundled_conpty();
    let (port, manager, server) = serve(&dir.path().join("state")).await;
    let mut c = Client::connect(port, TOKEN).await;
    let mut links = Client::connect(port, TOKEN).await;
    links.send(&ClientMsg::WatchLinks).await;

    // Two shell tabs: the events must name the one the fake runs in.
    let mut ids = Vec::new();
    for _ in 0..2 {
        c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(work.to_string_lossy().into_owned()), cols: 160, rows: 30, profile: None, command: None }).await;
        let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
        c.attach(session.session_id).await;
        ids.push(session.session_id);
    }
    let id = ids[1];
    c.input(id, &format!("& '{}'\r", fake.display())).await;
    c.output_until(id, "fake-claude ready ").await;

    c.input(id, "hook SubagentStart a1 Explore\r").await;
    let s = hook(&mut links, id).await;
    assert_eq!((s.event.as_str(), s.agent_id.as_deref(), s.agent_type.as_deref()), ("SubagentStart", Some("a1"), Some("Explore")));
    assert!(s.claude_session.is_some());

    c.input(id, "hook Notification permission_prompt\r").await;
    let s = hook(&mut links, id).await;
    assert_eq!((s.event.as_str(), s.notification_type.as_deref()), ("Notification", Some("permission_prompt")));

    c.input(id, "hook PermissionRequest Bash\r").await;
    let s = hook(&mut links, id).await;
    assert_eq!((s.event.as_str(), s.tool_name.as_deref()), ("PermissionRequest", Some("Bash")));
    assert!(!format!("{s:?}").contains("secret-arg"), "no tool input reaches a client");

    c.input(id, "hook SubagentStop a1 Explore\r").await;
    let s = hook(&mut links, id).await;
    assert_eq!((s.event.as_str(), s.agent_id.as_deref()), ("SubagentStop", Some("a1")));
    assert!(!format!("{s:?}").contains("made-up report"), "no report text reaches a client");

    // Timing in a tab: 20 events, each through a new forwarder process, as Claude Code runs it.
    let mut times = Vec::new();
    for _ in 0..20 {
        c.input(id, "hook Stop\r").await;
        c.output_until(id, "fake-claude hook Stop exit 0 us ").await;
        c.output_until(id, " out ").await;
        let seen = c.output(id);
        let tail = &seen[seen.rfind("fake-claude hook Stop exit 0 us ").unwrap()..];
        times.push(micros(tail));
        hook(&mut links, id).await;
    }
    times.sort();
    println!("M8 spike: forwarder in a tab, per event (us): p50 {} p90 {} max {}", times[10], times[18], times[19]);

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
    let mut line = String::new();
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
    println!("M8 spike: forwarder outside Kaava, per event (us): p50 {} p90 {} max {}", out_times[10], out_times[18], out_times[19]);
    let quiet = tokio::time::timeout(Duration::from_millis(500), links.expect(|m| matches!(m, ServerMsg::Hook { .. }))).await;
    assert!(quiet.is_err(), "the outside fake sent nothing");
    writeln!(stdin, "exit").unwrap();
    let _ = outside.wait();

    // What an `http` hook costs on this machine when nothing listens (Kaava closed): a refused
    // connection to a loopback port.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let t0 = Instant::now();
    let refused = std::net::TcpStream::connect_timeout(&closed, Duration::from_secs(5));
    println!("M8 spike: refused loopback connect: {:?} ({})", t0.elapsed(), if refused.is_err() { "refused" } else { "connected?" });

    c.input(id, "exit\r").await;
    manager.kill_all();
    server.abort();
}
