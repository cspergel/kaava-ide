mod common;

use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use common::{Client, Frame, T};
use kaava_ipc::{ClientMsg, HookSignal, Program, ServerMsg, SessionId, hooks::ReportGone};
use kaava_supervisor::{
    server::{MAX_MESSAGE_BYTES, RESYNC_CHECK, RESYNC_QUIET_BYTES, ServerConfig, serve_with},
    engine::Engine,
    hook_scan::Taken,
    session::{Backlog, HiddenPolicy, SessionManager},
};
use serde_json::Value;
use tokio::{net::TcpListener, sync::Notify, task::JoinHandle};
use tokio_tungstenite::tungstenite::{self, Message};

const TOKEN: &str = "secret";
const SCROLLBACK: usize = 1 << 20;
const FLOOD: &str = env!("CARGO_BIN_EXE_kaava-test-flood");
/// The PTY reader's read size: the largest single chunk of output.
const MAX_CHUNK: usize = 64 * 1024;
/// More than a snapshot of a session here holds (G6: about 1.1 MB for 10 000 lines).
const SNAPSHOT_MAX: usize = 3 << 19;

/// A server on an ephemeral loopback port. Kills every session when the test ends, pass or fail,
/// so no shell outlives its test.
struct Server {
    port: u16,
    manager: Arc<SessionManager>,
    task: Option<JoinHandle<anyhow::Result<()>>>,
    /// Each authenticated connection's output backlog, in connection order.
    backlogs: Arc<Mutex<Vec<Arc<Backlog>>>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.manager.kill_all();
    }
}

impl Server {
    fn backlog(&self, nth: usize) -> Arc<Backlog> {
        Arc::clone(&self.backlogs.lock().unwrap()[nth])
    }
}

async fn start_with_config(token: &str, config: ServerConfig) -> Server {
    start_with_manager(token, config, SessionManager::new(SCROLLBACK)).await
}

/// With hidden tabs streamed and held by `policy`, and a scrollback of `scrollback` bytes.
async fn start_with_policy(policy: HiddenPolicy, scrollback: usize) -> Server {
    start_with_manager(TOKEN, ServerConfig::default(), SessionManager::with_policy(scrollback, policy)).await
}

async fn start_with_manager(token: &str, config: ServerConfig, manager: SessionManager) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(manager);
    let backlogs = Arc::default();
    let config = ServerConfig { backlogs: Some(Arc::clone(&backlogs)), ..config };
    let task = tokio::spawn(serve_with(listener, token.into(), Arc::clone(&manager), Arc::new(Notify::new()), config));
    Server { port, manager, task: Some(task), backlogs }
}

async fn start_with(token: &str) -> Server {
    start_with_config(token, ServerConfig::default()).await
}

async fn start() -> Server {
    start_with(TOKEN).await
}

#[tokio::test]
async fn wrong_token_gets_unauthorized_and_is_disconnected() {
    let srv = start().await;
    let mut c = Client::connect_raw(srv.port).await;
    c.send(&ClientMsg::Hello { token: "nope".into(), role: None }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Error { message }) => assert_eq!(message, "unauthorized"),
        other => panic!("expected an unauthorized error, got {other:?}"),
    }
    assert!(matches!(c.next().await, Frame::Closed));
}

#[tokio::test]
async fn commands_before_hello_are_unauthorized() {
    let srv = start().await;
    let mut c = Client::connect_raw(srv.port).await;
    c.send(&ClientMsg::List).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Error { message }) => assert_eq!(message, "unauthorized"),
        other => panic!("expected an unauthorized error, got {other:?}"),
    }
    assert!(matches!(c.next().await, Frame::Closed));
}

/// A missing, empty, near-miss or wrongly framed token never gets as far as a session: the spawn
/// sent after it is not carried out.
#[tokio::test]
async fn missing_or_malformed_tokens_are_rejected_before_any_session_access() {
    let srv = start().await;
    let firsts = [
        Message::Text(r#"{"type":"hello"}"#.into()),
        Message::Text(r#"{"type":"hello","token":""}"#.into()),
        Message::Text(r#"{"type":"hello","token":"secre"}"#.into()),
        Message::Text(r#"{"type":"hello","token":"secret "}"#.into()),
        Message::Text(r#"{"type":"hello","token":"SECRET"}"#.into()),
        Message::Text("not json".into()),
        // The right hello, but as a binary frame.
        Message::Binary(br#"{"type":"hello","token":"secret"}"#.to_vec().into()),
    ];
    for first in firsts {
        let shown = format!("{first:?}");
        let mut c = Client::connect_raw(srv.port).await;
        c.send_raw(first).await;
        c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 80, rows: 24, profile: None, command: None }).await;
        match c.next().await {
            Frame::Msg(ServerMsg::Error { message }) => assert_eq!(message, "unauthorized", "{shown}"),
            other => panic!("{shown}: expected an unauthorized error, got {other:?}"),
        }
        assert!(matches!(c.next().await, Frame::Closed), "{shown}: connection left open");
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(srv.manager.list().is_empty(), "a session was spawned without authentication: {:?}", srv.manager.list());
}

/// The frontend builds its messages from the same fixture (Task 10), so the server must accept
/// every fixture message exactly as written there.
#[tokio::test]
async fn server_understands_every_message_of_the_shared_fixture() {
    let mut srv = start_with("t0k").await; // the fixture's token
    let fixture: Value = serde_json::from_str(include_str!("../../kaava-ipc/fixtures/client_msgs.json")).unwrap();
    let entries: Vec<(String, Value)> =
        fixture.as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_string(), e["json"].clone())).collect();
    let get = |name: &str| entries.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("fixture has no {name}")).1.clone();
    let mut sent = BTreeSet::new();
    let mut c = Client::connect_raw(srv.port).await;
    async fn send(c: &mut Client, sent: &mut BTreeSet<String>, name: &str, json: Value) {
        sent.insert(name.to_string());
        c.send_raw(Message::Text(json.to_string().into())).await;
    }

    send(&mut c, &mut sent, "hello", get("hello")).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { supervisor_version, features }) => {
            assert_eq!(supervisor_version, env!("CARGO_PKG_VERSION"));
            assert_eq!(features, [kaava_ipc::FEATURE_FOCUS, kaava_ipc::FEATURE_KITTY, kaava_ipc::FEATURE_PAUSE, kaava_ipc::FEATURE_SNAPSHOT, kaava_ipc::FEATURE_SIGNALS, kaava_ipc::FEATURE_AGENT_LINK, kaava_ipc::FEATURE_WORKTREE, kaava_ipc::FEATURE_SPY, kaava_ipc::FEATURE_SPY_BATCH, kaava_ipc::FEATURE_REPO, kaava_ipc::FEATURE_COLLISIONS, kaava_ipc::FEATURE_PEEK, kaava_ipc::FEATURE_COMPOSE, kaava_ipc::FEATURE_PLAN, kaava_ipc::FEATURE_INTERRUPT, kaava_ipc::FEATURE_ISOLATE, kaava_ipc::FEATURE_TRIGGERS, kaava_ipc::FEATURE_BRIDGE_ROLE, kaava_ipc::FEATURE_REMOTE_LINK, kaava_ipc::FEATURE_AGENTS, kaava_ipc::FEATURE_CONVERSATIONS, kaava_ipc::FEATURE_RESUME_IN_AGENT, kaava_ipc::FEATURE_HOOKS, kaava_ipc::missions::FEATURE_MISSIONS, "result_cards", "turn_cards", kaava_ipc::FEATURE_PLAN_HISTORY, kaava_ipc::FEATURE_PLAN_FILES, kaava_ipc::FEATURE_PLAN_SOURCE, kaava_ipc::FEATURE_PERMISSION_MODE, kaava_ipc::FEATURE_PLAN_SURVEY, kaava_ipc::FEATURE_PLAN_FIND, kaava_ipc::FEATURE_AGENT_TEAMS, kaava_ipc::FEATURE_SHELL_COMMAND, kaava_ipc::FEATURE_ACP, kaava_ipc::FEATURE_SPAWN_REQ, kaava_ipc::FEATURE_SPAWN_KEY, kaava_ipc::FEATURE_LINKS_TOLD, kaava_ipc::FEATURE_PHONE_REMOTE, kaava_ipc::FEATURE_PHONE_TALK, kaava_ipc::FEATURE_PHONE_SCROLL, kaava_ipc::FEATURE_PHONE_STEPS, kaava_ipc::FEATURE_PHONE_SHELLS, kaava_ipc::FEATURE_PHONE_TASKS, kaava_ipc::FEATURE_PHONE_DUO, kaava_ipc::FEATURE_PHONE_PHOTOS, kaava_ipc::FEATURE_ANSWER_DESK, kaava_ipc::FEATURE_REVIEW_HELPER, kaava_ipc::FEATURE_TASK, kaava_ipc::FEATURE_TALK_DESK, kaava_ipc::FEATURE_SENT_RUNS, kaava_ipc::FEATURE_SPAWN_FIRST]);
        }
        other => panic!("expected welcome, got {other:?}"),
    }
    send(&mut c, &mut sent, "hello", get("hello")).await;
    assert_eq!(c.expect_error().await, "already authenticated");

    send(&mut c, &mut sent, "list", get("list")).await;
    assert_eq!(c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await, ServerMsg::Sessions { sessions: vec![] });

    // The fixture's messages address session 3, which does not exist. Each must reach its handler
    // (not fail to parse); detaching from a session one is not attached to is a no-op.
    for name in ["attach", "detach", "input", "resize", "kill", "pause", "resume"] {
        send(&mut c, &mut sent, name, get(name)).await;
        if name != "detach" {
            assert_eq!(c.expect_error().await, "no session 3", "{name}");
        }
    }

    // `spawn` as written would start Claude in C:\work; point it at a missing directory instead so
    // the test starts nothing, and check the request got as far as validating that directory.
    let mut spawn = get("spawn");
    spawn["cwd"] = Value::String(r"C:\no\such\dir\kaava-fixture".into());
    send(&mut c, &mut sent, "spawn", spawn).await;
    let err = c.expect_error().await;
    assert!(err.contains("does not exist") && err.contains("kaava-fixture"), "{err}");

    send(&mut c, &mut sent, "spawn_no_cwd", get("spawn_no_cwd")).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    assert_eq!((session.program, session.alive), (Program::Shell, true));

    // `focus` gets no reply, not even an error for a session that does not exist: the next
    // message is the reply to the `list` after it.
    send(&mut c, &mut sent, "focus", get("focus")).await;
    c.send(&ClientMsg::List).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Sessions { .. }) => {}
        other => panic!("focus was answered: {other:?}"),
    }

    // `watch_signals` gets no reply either (there are no signals yet).
    send(&mut c, &mut sent, "watch_signals", get("watch_signals")).await;
    c.send(&ClientMsg::List).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Sessions { .. }) => {}
        other => panic!("watch_signals was answered: {other:?}"),
    }
    // Resume, of a session that is no Claude tab: refused, each with its reply.
    for name in ["resume_check", "resume_agent", "resume_agent_folder"] {
        send(&mut c, &mut sent, name, get(name)).await;
        let r = c.expect(|m| matches!(m, ServerMsg::ResumeRefused { .. } | ServerMsg::ResumeReady { .. } | ServerMsg::Resumed { .. } | ServerMsg::Error { .. })).await;
        assert!(matches!(r, ServerMsg::ResumeRefused { session_id: 3, .. }), "{name}: {r:?}");
    }
    // A brief of a session there is not: said so.
    send(&mut c, &mut sent, "brief", get("brief")).await;
    let err = c.expect_error().await;
    assert!(err.contains("no session 3"), "{err}");
    // watch_links, with no Claude tab: that this was all, at once.
    send(&mut c, &mut sent, "watch_links", get("watch_links")).await;
    match c.next().await {
        Frame::Msg(ServerMsg::LinksTold) => {}
        other => panic!("watch_links was answered: {other:?}"),
    }
    // The Spy: watch_spy, with no Claude tab, is answered by nothing; a child nobody knows has no
    // tool calls.
    send(&mut c, &mut sent, "watch_spy", get("watch_spy")).await;
    c.send(&ClientMsg::List).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Sessions { .. }) => {}
        other => panic!("watch_spy was answered: {other:?}"),
    }
    // Its batched form (SM1), on a connection already watching: nothing more.
    send(&mut c, &mut sent, "watch_spy_batched", get("watch_spy_batched")).await;
    c.send(&ClientMsg::List).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Sessions { .. }) => {}
        other => panic!("watch_spy_batched was answered: {other:?}"),
    }
    send(&mut c, &mut sent, "spy_detail", get("spy_detail")).await;
    assert_eq!(c.expect(|m| matches!(m, ServerMsg::SpyDetail { .. })).await, ServerMsg::SpyDetail { session_id: 3, child: "a8f8f27e2f359095d".into(), tools: vec![] });
    // What this client reads (CM-A1): no reply (it watches no plan to send again).
    send(&mut c, &mut sent, "client_features", get("client_features")).await;
    c.send(&ClientMsg::List).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Sessions { .. }) => {}
        other => panic!("client_features was answered: {other:?}"),
    }

    // The hook feed, off by default: `watch_hooks` is answered by nothing, and each question by its
    // own reply. The forwarder's test starts nothing while the feed is off.
    send(&mut c, &mut sent, "watch_hooks", get("watch_hooks")).await;
    c.send(&ClientMsg::List).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Sessions { .. }) => {}
        other => panic!("watch_hooks was answered: {other:?}"),
    }
    send(&mut c, &mut sent, "agent_report", get("agent_report")).await;
    let ServerMsg::AgentReport(r) = c.expect(|m| matches!(m, ServerMsg::AgentReport(_))).await else { unreachable!() };
    assert_eq!((r.session_id, r.agent.as_deref(), r.result, r.gone), (3, Some("a1"), None, Some(ReportGone::Ended)), "no such tab");
    send(&mut c, &mut sent, "ask_detail", get("ask_detail")).await;
    assert_eq!(c.expect(|m| matches!(m, ServerMsg::AskDetail { .. })).await, ServerMsg::AskDetail { session_id: 3, ask: 4, text: None, cut: false });
    send(&mut c, &mut sent, "hooks_status", get("hooks_status")).await;
    let ServerMsg::HooksStatus(s) = c.expect(|m| matches!(m, ServerMsg::HooksStatus(_))).await else { unreachable!() };
    assert_eq!((s.on, s.listening, s.events), (false, false, 0));
    send(&mut c, &mut sent, "hooks_test", get("hooks_test")).await;
    let ServerMsg::HooksTest(t) = c.expect(|m| matches!(m, ServerMsg::HooksTest(_))).await else { unreachable!() };
    assert_eq!((t.ran, t.arrived, t.error.as_deref()), (false, false, Some("agent signals are off")));

    // Missions 1 and 2, of two tabs (titles by rule: no model is asked). The fixture's messages
    // name them: 2 is renamed, then joins 1, which takes the user's title; session 3 gets its own.
    let missions = srv.manager.hooks().missions();
    missions.set_titles(false);
    for tab in [11, 12] {
        for event in ["UserPromptSubmit", "SubagentStart"] {
            let agent_id = (event == "SubagentStart").then(|| "a".to_string());
            missions.event(tab, &Taken { signal: HookSignal { event: event.into(), agent_id, ..Default::default() }, ..Default::default() }, 1_000);
        }
    }
    let next = async |c: &mut Client| match c.expect(|m| matches!(m, ServerMsg::Mission(_) | ServerMsg::MissionGone { .. })).await {
        ServerMsg::Mission(m) => (m.id, Some((m.title, m.leads))),
        ServerMsg::MissionGone { id } => (id, None),
        _ => unreachable!(),
    };
    send(&mut c, &mut sent, "watch_missions", get("watch_missions")).await;
    let mut all = [next(&mut c).await, next(&mut c).await];
    all.sort();
    assert_eq!(all, [(1, Some(("Mission".into(), vec![11]))), (2, Some(("Mission".into(), vec![12])))]);
    send(&mut c, &mut sent, "rename_mission", get("rename_mission")).await;
    assert_eq!(next(&mut c).await, (2, Some(("Mine".into(), vec![12]))));
    send(&mut c, &mut sent, "merge_missions", get("merge_missions")).await;
    let mut all = [next(&mut c).await, next(&mut c).await];
    all.sort();
    assert_eq!(all, [(1, Some(("Mine".into(), vec![11, 12]))), (2, None)]);
    send(&mut c, &mut sent, "split_mission", get("split_mission")).await;
    assert_eq!(next(&mut c).await, (3, Some(("Mission".into(), vec![3]))));

    // Isolated sessions: pointed at a missing folder, the spawn is refused before anything starts;
    // an answer about a repository never asked about is refused, and writes nothing.
    for name in ["spawn_isolated", "spawn_isolated_unnamed"] {
        let mut m = get(name);
        m["cwd"] = Value::String(r"C:\no\such\dir\kaava-fixture".into());
        send(&mut c, &mut sent, name, m).await;
        let err = c.expect_error().await;
        assert!(err.contains("does not exist") && err.contains("kaava-fixture"), "{name}: {err}");
    }
    let mut m = get("ignore_worktrees");
    m["path"] = Value::String(r"C:\no\such\dir\kaava-fixture".into());
    send(&mut c, &mut sent, "ignore_worktrees", m).await;
    assert!(c.expect_error().await.contains("no question"));

    // The persistence messages reach their handlers: this server keeps no state, and says so.
    for name in ["load_state", "save_window", "save_layout", "set_setting", "flush", "set_save_screen", "set_project_save_screens", "clear_saved", "clear_saved_all", "reopen"] {
        send(&mut c, &mut sent, name, get(name)).await;
        let err = c.expect_error().await;
        assert!(err.contains("state database is not open"), "{name}: {err}");
    }

    send(&mut c, &mut sent, "shutdown", get("shutdown")).await;
    let served = tokio::time::timeout(T, srv.task.take().unwrap()).await.expect("serve did not return after shutdown");
    served.unwrap().unwrap();
    let deadline = Instant::now() + T;
    while srv.manager.list().iter().any(|s| s.alive) {
        assert!(Instant::now() < deadline, "shutdown left sessions running: {:?}", srv.manager.list());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let all: BTreeSet<String> = entries.iter().map(|(n, _)| n.clone()).collect();
    assert_eq!(sent, all, "every fixture message must be exercised");
}

/// Signals (plan Task 13): a client that sent `watch_signals` is told a session's title and bell,
/// settled, whether or not it is attached to the session; a client that did not ask gets none, and
/// no error; a client that starts watching later is told the latest at once.
#[tokio::test]
async fn only_a_client_that_watches_gets_signals_and_a_late_watcher_is_told_the_latest() {
    let srv = start().await;
    let mut watcher = Client::connect(srv.port, TOKEN).await;
    let mut other = Client::connect(srv.port, TOKEN).await;
    watcher.send(&ClientMsg::WatchSignals).await;
    let id = other.spawn_shell().await;
    other.attach(id).await;
    other.run_marker(id, "ready", "-signals").await;
    // A title and a bell, built at run time so the command's own echo holds neither.
    other.input(id, "Write-Host -NoNewline ([char]27 + ']0;kaava ' + 'signals test' + [char]7 + 'x' + [char]7)\r").await;
    let deadline = Instant::now() + T;
    let (mut titled, mut rang) = (false, false);
    while !(titled && rang) {
        assert!(Instant::now() < deadline, "no signals with the title and a bell");
        if let ServerMsg::Signals { session_id, title, bell, .. } = watcher.expect(|m| matches!(m, ServerMsg::Signals { .. })).await {
            assert_eq!(session_id, id);
            titled |= title.as_deref() == Some("kaava signals test");
            rang |= bell;
        }
    }
    // The other connection got the output, but no signals and no error.
    other.run_marker(id, "after", "-signals").await;
    other.send(&ClientMsg::List).await;
    loop {
        match other.next().await {
            Frame::Msg(ServerMsg::Sessions { .. }) => break,
            Frame::Msg(m @ (ServerMsg::Signals { .. } | ServerMsg::Error { .. })) => panic!("not watching, yet got {m:?}"),
            Frame::Output(sid, data) => other.record(sid, &data),
            _ => {}
        }
    }
    // A late watcher (a client that reconnected) is told the latest before anything else.
    let mut late = Client::connect(srv.port, TOKEN).await;
    late.send(&ClientMsg::WatchSignals).await;
    match late.next().await {
        Frame::Msg(ServerMsg::Signals { session_id, title, bell, .. }) => {
            assert_eq!((session_id, title.as_deref(), bell), (id, Some("kaava signals test"), false));
        }
        other => panic!("expected the latest signals, got {other:?}"),
    }
    // Watching twice on one connection is watching once: no second copy of anything.
    late.send(&ClientMsg::WatchSignals).await;
    late.send(&ClientMsg::List).await;
    match late.next().await {
        Frame::Msg(ServerMsg::Sessions { .. }) => {}
        other => panic!("a second watch_signals was answered: {other:?}"),
    }
    srv.manager.kill_all();
}

/// A spinner turn of the title (Claude Code's `◐`/`◑`) is told only for the session a watching
/// client shows: held back while it shows another, and told at once when its `focus` moves there.
///
/// Only the turn is held: a change of state (the cursor shown or hidden, as ConPTY redraws around
/// a command; a bell) is told for every session, with the title as it is then. When that came
/// with the turn, before or after it, there is no turn left to hold, and the turn is made again
/// (the order of the shell's output and ConPTY's redraws varies with the machine's load).
#[tokio::test]
async fn a_spinner_turn_is_told_only_for_the_session_a_watcher_shows() {
    let srv = start().await;
    let mut watcher = Client::connect(srv.port, TOKEN).await;
    let mut other = Client::connect(srv.port, TOKEN).await;
    watcher.send(&ClientMsg::WatchSignals).await;
    let id = other.spawn_shell().await;
    // The watcher shows some other session.
    watcher.send(&ClientMsg::Focus { session_id: id + 100 }).await;
    other.attach(id).await;
    other.run_marker(id, "ready", "-turn").await;
    // Built at run time, so the command's own echo holds no title.
    let title = |glyph: &str| format!("Write-Host -NoNewline ([char]27 + ']0;' + [char]0x{glyph} + ' kaava ' + 'turn' + [char]7)\r");
    other.input(id, &title("25D0")).await;
    let first = watcher.expect(|m| matches!(m, ServerMsg::Signals { title: Some(t), .. } if t == "◐ kaava turn")).await;
    assert!(matches!(first, ServerMsg::Signals { session_id, .. } if session_id == id));
    // What the watcher was last told: the title, the cursor, the progress.
    let facts = |m: &ServerMsg| match m {
        ServerMsg::Signals { title, cursor_hidden, progress, .. } => (title.clone(), *cursor_hidden, *progress),
        _ => unreachable!(),
    };
    let mut told = facts(&first);
    let mut held = None;
    for (code, glyph) in [("25D1", '◑'), ("25D0", '◐'), ("25D1", '◑')] {
        other.input(id, &title(code)).await;
        other.run_marker(id, "turned", "-turn").await;
        // Settled 300 ms later, and held back: no turn told for 1.5 s.
        let quiet = tokio::time::Instant::now() + Duration::from_millis(1500);
        while let Ok(frame) = tokio::time::timeout_at(quiet, watcher.next()).await {
            match frame {
                Frame::Msg(m @ ServerMsg::Signals { .. }) => {
                    let next = facts(&m);
                    let bell = matches!(m, ServerMsg::Signals { bell: true, .. });
                    // Nothing changed but the title (whose glyph alone turns here): the turn itself.
                    assert!(bell || next.0 == told.0 || (next.1, &next.2) != (told.1, &told.2), "told while not shown: {m:?}");
                    told = next;
                }
                Frame::Msg(m @ ServerMsg::Error { .. }) => panic!("told while not shown: {m:?}"),
                _ => {}
            }
        }
        let turned = format!("{glyph} kaava turn");
        if told.0.as_deref() != Some(turned.as_str()) {
            held = Some(turned);
            break;
        }
        println!("the turn to {glyph} came with a change of state, and was told with it: turning again");
    }
    let held = held.expect("each turn came with a change of state: none was held back to tell");
    // Shown: told at once (it has waited over a second).
    watcher.send(&ClientMsg::Focus { session_id: id }).await;
    let shown = tokio::time::Instant::now() + Duration::from_millis(1000);
    match tokio::time::timeout_at(shown, watcher.expect(|m| matches!(m, ServerMsg::Signals { .. }))).await {
        Ok(ServerMsg::Signals { session_id, title, .. }) => assert_eq!((session_id, title.as_deref()), (id, Some(held.as_str()))),
        other => panic!("the held turn was not told once shown: {other:?}"),
    }
    srv.manager.kill_all();
}

#[tokio::test]
async fn spawn_in_missing_directory_reports_an_error() {
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(r"C:\no\such\dir\kaava".into()), cols: 80, rows: 24, profile: None, command: None }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Error { message }) => assert!(message.contains("does not exist"), "{message}"),
        other => panic!("expected an error, got {other:?}"),
    }
}

/// A program this build doesn't know (a newer client's, read as `Program::Unknown`: kaava-ipc's
/// forward compatibility) is refused, and nothing starts: a shell is never run in its place.
/// `codex` is such a word here: Codex's tabs start through `spawn_agent` (AP14: `program` stays
/// `claude | shell` on the wire), never as a `spawn`'s program.
#[tokio::test]
async fn a_spawn_of_a_program_this_build_does_not_know_starts_nothing() {
    let srv = start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut c = Client::connect(srv.port, TOKEN).await;
    let spawn = serde_json::json!({"type": "spawn", "program": "codex", "cwd": dir.path().to_string_lossy(), "cols": 80, "rows": 24});
    c.send_raw(Message::Text(spawn.to_string().into())).await;
    let err = c.expect_error().await;
    assert!(err.contains("unknown program"), "{err}");
    c.send(&ClientMsg::List).await;
    assert_eq!(c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await, ServerMsg::Sessions { sessions: vec![] }, "a session was started");
    // The same connection still spawns a program it knows.
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(dir.path().to_string_lossy().into_owned()), cols: 80, rows: 24, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    assert_eq!(session.program, Program::Shell);
    c.send(&ClientMsg::Kill { session_id: session.session_id }).await;
}

/// The answers to spawns sent together come back in the order they were sent, a refusal in its
/// own place: the client gives each answer to the oldest spawn still owed one (no id to match), so
/// an answer out of order puts a restored tab's shell in another tab (found 2026-12-15: after a
/// restart every project's shell came back in another project). The spawns still run at once.
#[tokio::test(flavor = "multi_thread")]
async fn spawn_answers_come_in_the_order_the_spawns_were_sent() {
    let dirs: Vec<tempfile::TempDir> = (0..11).map(|_| tempfile::tempdir().unwrap()).collect();
    let mut asked: Vec<Option<String>> = dirs.iter().map(|d| Some(d.path().to_string_lossy().into_owned())).collect();
    // Two refused among them: one by its start (no such folder), one by the reader before any
    // start (a Claude tab with a command), each answered in its turn.
    asked.insert(3, None);
    asked.insert(7, None);
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let started = std::time::Instant::now();
    for (i, a) in asked.iter().enumerate() {
        let msg = match a {
            Some(cwd) => ClientMsg::Spawn { program: Program::Shell, cwd: Some(cwd.clone()), cols: 80, rows: 24, profile: None, command: None },
            None if i == 7 => ClientMsg::Spawn { program: Program::Claude, cwd: Some(dirs[0].path().to_string_lossy().into_owned()), cols: 80, rows: 24, profile: None, command: Some(Box::new(kaava_ipc::ShellCommand::new("cmd.exe", &[]))) },
            None => ClientMsg::Spawn { program: Program::Shell, cwd: Some(r"C:\no\such\dir\kaava-order".into()), cols: 80, rows: 24, profile: None, command: None },
        };
        c.send(&msg).await;
    }
    let mut got: Vec<Option<String>> = Vec::new();
    while got.len() < asked.len() {
        match c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::Error { .. })).await {
            ServerMsg::Spawned { session } => got.push(session.cwd.clone()),
            ServerMsg::Error { message } => {
                let expected = if got.len() == 7 { "a command is for a shell tab only" } else { "does not exist" };
                assert!(message.contains(expected), "answer {}: {message}", got.len());
                got.push(None);
            }
            _ => unreachable!(),
        }
    }
    let took = started.elapsed();
    srv.manager.kill_all();
    assert_eq!(got, asked, "answered in the order sent");
    eprintln!("13 spawns answered in {took:?}");
}

/// Found 2026-12-15 (FEATURE_SPAWN_REQ): a spawn sent inside `request` is answered by `answer` with
/// the same id, its `spawned` or its refusal (by its start: no such folder; or by the reader before
/// any start: a Claude tab with a command), so the client never needs the order; a spawn sent
/// alone is answered as before, unwrapped, and neither waits for the other (2026-12-28: the answers
/// came in the order sent, so a copy being made held back every tab opened after it); a request inside a request is refused, and so is the
/// bridge role's.
#[tokio::test(flavor = "multi_thread")]
async fn a_requests_spawn_is_answered_with_its_id() {
    let dirs: Vec<tempfile::TempDir> = (0..4).map(|_| tempfile::tempdir().unwrap()).collect();
    let dir = |i: usize| dirs[i].path().to_string_lossy().into_owned();
    let shell = |cwd: String| ClientMsg::Spawn { program: Program::Shell, cwd: Some(cwd), cols: 80, rows: 24, profile: None, command: None };
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    // Ids out of order, and not counting from 0: the client's own numbers.
    let sent: Vec<(u64, ClientMsg)> = vec![
        (40, shell(dir(0))),
        (7, shell(r"C:\no\such\dir\kaava-req".into())),
        (12, ClientMsg::Spawn { program: Program::Claude, cwd: Some(dir(1)), cols: 80, rows: 24, profile: None, command: Some(Box::new(kaava_ipc::ShellCommand::new("cmd.exe", &[]))) }),
        (99, shell(dir(2))),
    ];
    for (req, m) in &sent {
        c.send(&ClientMsg::Request { req: *req, key: None, msg: Box::new(m.clone()) }).await;
    }
    // One alone, after them: unwrapped.
    c.send(&shell(dir(3))).await;
    let mut answers: Vec<(u64, Result<String, String>)> = Vec::new();
    let mut alone = None;
    while answers.len() < sent.len() || alone.is_none() {
        match c.expect(|m| matches!(m, ServerMsg::Answer { .. } | ServerMsg::Spawned { .. } | ServerMsg::Error { .. })).await {
            ServerMsg::Answer { req, msg } => answers.push((
                req,
                match *msg {
                    ServerMsg::Spawned { session } => Ok(session.cwd.unwrap_or_default()),
                    ServerMsg::Error { message } => Err(message),
                    other => panic!("answer {req}: {other:?}"),
                },
            )),
            ServerMsg::Spawned { session } if alone.is_none() => alone = Some(session),
            other => panic!("neither an id's answer nor the lone spawn's: {other:?}"),
        }
    }
    assert_eq!(alone.unwrap().cwd, Some(dir(3)), "the spawn sent alone is answered unwrapped");
    let by = |req: u64| answers.iter().find(|(r, _)| *r == req).map(|(_, a)| a.clone()).unwrap();
    let mut ids: Vec<u64> = answers.iter().map(|(r, _)| *r).collect();
    ids.sort_unstable();
    assert_eq!(ids, [7, 12, 40, 99], "each once");
    assert_eq!(by(40), Ok(dir(0)));
    assert!(by(7).is_err_and(|e| e.contains("does not exist")), "{:?}", by(7));
    assert!(by(12).is_err_and(|e| e.contains("a command is for a shell tab only")), "{:?}", by(12));
    assert_eq!(by(99), Ok(dir(2)));
    // A request inside a request: refused, plainly.
    let inner = ClientMsg::Request { req: 2, key: None, msg: Box::new(shell(dir(0))) };
    c.send(&ClientMsg::Request { req: 1, key: None, msg: Box::new(inner) }).await;
    let ServerMsg::Error { message } = c.expect(|m| matches!(m, ServerMsg::Error { .. } | ServerMsg::Answer { .. } | ServerMsg::Spawned { .. })).await else { panic!("a nested request is refused unwrapped") };
    assert!(message.contains("a request inside a request"), "{message}");
    srv.manager.kill_all();
}

/// Each session reports the folder it runs in (`SessionInfo.cwd`): the one asked for, or, when the
/// spawn named none, the profile folder its console was started in. A UI that reconnects groups
/// sessions by it.
#[tokio::test]
async fn sessions_report_the_folder_they_run_in() {
    let dir = tempfile::tempdir().unwrap();
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let asked = dir.path().to_string_lossy().into_owned();
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(asked.clone()), cols: 80, rows: 24, profile: None, command: None }).await;
    let ServerMsg::Spawned { session: a } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    assert_eq!(a.cwd.as_deref(), Some(asked.as_str()));

    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 80, rows: 24, profile: None, command: None }).await;
    let ServerMsg::Spawned { session: b } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let home = std::env::var("USERPROFILE").unwrap();
    assert_eq!(b.cwd.as_deref(), Some(home.as_str()), "no folder asked for: the profile folder");

    // The shell really runs there.
    c.attach(a.session_id).await;
    c.input(a.session_id, "Write-Output ('pwd=' + (Get-Location).Path + '=end')\r").await;
    c.output_until(a.session_id, &format!("pwd={asked}=end")).await;

    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    let cwd_of = |id: SessionId| sessions.iter().find(|s| s.session_id == id).and_then(|s| s.cwd.clone());
    assert_eq!(cwd_of(a.session_id), Some(asked.clone()));
    assert_eq!(cwd_of(b.session_id), Some(home));
    srv.manager.kill_all();
}

/// 2026-12-29, must fail: a start asked again after a lost connection ran a second time. With its key
/// it starts nothing: whoever asks, on whatever connection, while it is starting or after, is
/// answered as the first; another key is another start; a key that is none starts nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_asked_again_with_its_key_is_answered_and_not_run_again() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_string_lossy().into_owned();
    let shell = |cwd: &str| Box::new(ClientMsg::Spawn { program: Program::Shell, cwd: Some(cwd.into()), cols: 80, rows: 24, profile: None, command: None });
    let ask = |req: u64, key: &str, cwd: &str| ClientMsg::Request { req, key: Some(key.into()), msg: shell(cwd) };
    async fn answer(c: &mut Client) -> (u64, Result<SessionId, String>) {
        match c.expect(|m| matches!(m, ServerMsg::Answer { .. })).await {
            ServerMsg::Answer { req, msg } => match *msg {
                ServerMsg::Spawned { session } => (req, Ok(session.session_id)),
                ServerMsg::Error { message } => (req, Err(message)),
                m => panic!("{m:?}"),
            },
            _ => unreachable!(),
        }
    }
    let srv = start().await;
    let mut a = Client::connect(srv.port, TOKEN).await;
    let mut b = Client::connect(srv.port, TOKEN).await;
    // The first connection goes before its answer comes.
    let mut gone = Client::connect(srv.port, TOKEN).await;
    gone.send(&ask(1, "start-1", &cwd)).await;
    // Known once it is handled: a message after it is answered.
    gone.send(&ClientMsg::List).await;
    gone.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
    drop(gone);
    a.send(&ask(7, "start-1", &cwd)).await;
    b.send(&ask(8, "start-1", &cwd)).await;
    let (first, second) = (answer(&mut a).await, answer(&mut b).await);
    let id = first.1.clone().unwrap();
    assert_eq!((first, second), ((7, Ok(id)), (8, Ok(id))));
    // Long done: still known.
    a.send(&ask(9, "start-1", &cwd)).await;
    assert_eq!(answer(&mut a).await, (9, Ok(id)));
    assert_eq!(srv.manager.list().len(), 1, "started once");
    // Another key, another start.
    a.send(&ask(10, "start-2", &cwd)).await;
    assert_ne!(answer(&mut a).await.1.unwrap(), id);
    // One refused is answered alike.
    for req in [11, 12] {
        a.send(&ask(req, "start-3", r"C:\no\such\dir\kaava-key")).await;
        let (r, e) = answer(&mut a).await;
        assert!(r == req && e.as_ref().is_err_and(|e| e.contains("does not exist")), "{e:?}");
    }
    // Refused by the reader, before any start: its own words, both times.
    for req in [13, 14] {
        a.send(&ClientMsg::Request { req, key: Some("start-4".into()), msg: Box::new(ClientMsg::Spawn { program: Program::Claude, cwd: Some(cwd.clone()), cols: 80, rows: 24, profile: None, command: Some(Box::new(kaava_ipc::ShellCommand::new("cmd.exe", &[]))) }) }).await;
        let (r, e) = answer(&mut a).await;
        assert!(r == req && e.as_ref().is_err_and(|e| e.contains("a command is for a shell tab only")), "{e:?}");
    }
    for bad in ["", "a b", "ключ", "a_b", &"k".repeat(65)] {
        a.send(&ask(20, bad, &cwd)).await;
        let (r, e) = answer(&mut a).await;
        assert!(r == 20 && e.as_ref().is_err_and(|e| e.contains("a start's key")), "{bad:?}: {e:?}");
    }
    a.send(&ask(21, &"k".repeat(64), &cwd)).await;
    assert!(answer(&mut a).await.1.is_ok());
    assert_eq!(srv.manager.list().len(), 3);
    srv.manager.kill_all();
}

/// A canonical UUID v4 as text: 36 characters, lowercase hex in 8-4-4-4-12 groups, version 4,
/// variant 10.
fn is_uuid_v4(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { *c == b'-' } else { matches!(c, b'0'..=b'9' | b'a'..=b'f') })
        && b[14] == b'4'
        && matches!(b[19], b'8' | b'9' | b'a' | b'b')
}

/// Every session carries a stable key (Phase 1 plan, Task 1): a canonical lowercase UUID v4, the
/// same in `spawned`, `sessions` and `attached`, different for each session, and different again
/// for the first session of another supervisor run, whose `session_id` is the same 1 (a key made
/// from the counter would repeat across runs).
#[tokio::test]
async fn sessions_carry_a_key_no_other_session_or_run_shares() {
    async fn spawned(c: &mut Client) -> kaava_ipc::SessionInfo {
        c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 80, rows: 24, profile: None, command: None }).await;
        let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
        session
    }
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let (a, b) = (spawned(&mut c).await, spawned(&mut c).await);
    let key_a = a.key.clone().expect("spawned carries a key");
    let key_b = b.key.clone().expect("spawned carries a key");
    assert!(is_uuid_v4(&key_a) && is_uuid_v4(&key_b), "{key_a} {key_b}");
    assert_ne!(key_a, key_b, "two sessions share a key");

    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    let listed = |id: SessionId| sessions.iter().find(|s| s.session_id == id).and_then(|s| s.key.clone());
    assert_eq!(listed(a.session_id).as_deref(), Some(key_a.as_str()));
    assert_eq!(listed(b.session_id).as_deref(), Some(key_b.as_str()));

    c.send(&ClientMsg::Attach { session_id: b.session_id }).await;
    let ServerMsg::Attached { session, .. } = c.expect(|m| matches!(m, ServerMsg::Attached { .. })).await else { unreachable!() };
    assert_eq!(session.key.as_deref(), Some(key_b.as_str()), "attached carries the session's key");

    // Another run: its first session has the same id, never the same key.
    let other = start().await;
    let mut d = Client::connect(other.port, TOKEN).await;
    let first = spawned(&mut d).await;
    assert_eq!((a.session_id, first.session_id), (1, 1), "both runs' first sessions are session 1");
    let key_first = first.key.expect("spawned carries a key");
    assert!(is_uuid_v4(&key_first), "{key_first}");
    assert!(key_first != key_a && key_first != key_b, "a key repeated across runs: {key_first}");
    assert_ne!(srv.manager.run_id(), other.manager.run_id());
    srv.manager.kill_all();
    other.manager.kill_all();
}

#[tokio::test]
async fn session_outlives_its_client_and_replays_history_on_reattach() {
    let srv = start().await;

    let mut a = Client::connect(srv.port, TOKEN).await;
    let id = a.spawn_shell().await;
    a.attach(id).await;
    a.run_marker(id, "kaava-", "e2e").await;
    // Native parity: the session sees Kaava's TERM_PROGRAM.
    a.input(id, "Write-Output ('tp=' + $env:TERM_PROGRAM)\r").await;
    a.output_until(id, "tp=kaava").await;
    assert_eq!(srv.manager.subscriber_count(id), 1);
    a.close().await;
    // Only once the server has handled the disconnect does anything below prove survival.
    let deadline = Instant::now() + T;
    while srv.manager.subscriber_count(id) != 0 {
        assert!(Instant::now() < deadline, "the server never handled the client's disconnect");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let mut b = Client::connect(srv.port, TOKEN).await;
    b.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = b.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    assert!(sessions.iter().any(|s| s.session_id == id && s.alive), "{sessions:?}");

    b.send(&ClientMsg::Attach { session_id: id }).await;
    b.expect(|m| matches!(m, ServerMsg::Attached { .. })).await;
    b.output_until(id, "kaava-e2e").await; // replay only: b never sent input
    b.output_until(id, "tp=kaava").await;
    // The replay could come from a dead session's scrollback; a new command proves it is alive.
    b.run_marker(id, "still-", "alive").await;

    b.send(&ClientMsg::Kill { session_id: id }).await;
    let ServerMsg::Exited { session_id, .. } = b.expect(|m| matches!(m, ServerMsg::Exited { .. })).await else { unreachable!() };
    assert_eq!(session_id, id);
}

/// Attach is atomic: `Attached`, then the history as one replay frame, then the live stream, with
/// nothing lost or repeated at the seam.
#[tokio::test]
async fn attach_sends_attached_then_the_replay_then_live_output() {
    let srv = start().await;
    let mut a = Client::connect(srv.port, TOKEN).await;
    let id = a.spawn_shell().await;
    a.attach(id).await;
    a.run_marker(id, "kaava-", "history").await;

    let mut b = Client::connect(srv.port, TOKEN).await;
    b.send(&ClientMsg::Attach { session_id: id }).await;
    match b.next().await {
        Frame::Msg(ServerMsg::Attached { session, .. }) => assert!(session.session_id == id && session.alive, "{session:?}"),
        other => panic!("expected attached first, got {other:?}"),
    }
    let replay = match b.next().await {
        Frame::Output(sid, data) => {
            assert_eq!(sid, id);
            String::from_utf8_lossy(&data).into_owned()
        }
        other => panic!("expected the replay frame right after attached, got {other:?}"),
    };
    assert!(replay.contains("kaava-history"), "replay frame lacks the history: {replay}");
    b.run_marker(id, "kaava-", "live").await;
    a.output_until(id, "kaava-live").await;
    let all = format!("{replay}{}", b.output(id));
    assert_eq!(all.matches("kaava-history").count(), 1, "history repeated after the replay: {all}");
    assert_eq!(all.matches("kaava-live").count(), 1, "live output missing or repeated: {all}");
}

/// `Exited` reaches attached clients; a client attaching afterwards gets the history and the
/// exit too (sent by the server: the session's own `Exited` went out before it attached), and
/// the connection stays usable after a session's stream ends.
#[tokio::test]
async fn exit_is_delivered_live_and_to_clients_attaching_later() {
    let srv = start().await;
    let mut a = Client::connect(srv.port, TOKEN).await;
    let id = a.spawn_shell().await;
    a.attach(id).await;
    a.run_marker(id, "kaava-", "before-exit").await;
    a.input(id, "exit 7\r").await;
    assert_eq!(
        a.expect(|m| matches!(m, ServerMsg::Exited { .. })).await,
        ServerMsg::Exited { session_id: id, exit_code: Some(7), killed: false }
    );

    let mut b = Client::connect(srv.port, TOKEN).await;
    b.send(&ClientMsg::Attach { session_id: id }).await;
    let ServerMsg::Attached { session, .. } = b.expect(|m| matches!(m, ServerMsg::Attached { .. })).await else { unreachable!() };
    assert!(!session.alive && session.exit_code == Some(7), "{session:?}");
    assert_eq!(
        b.expect(|m| matches!(m, ServerMsg::Exited { .. })).await,
        ServerMsg::Exited { session_id: id, exit_code: Some(7), killed: false }
    );
    assert!(b.output(id).contains("kaava-before-exit"), "history was not replayed before the exit");

    // Removing the exited session ends nothing else: both connections still answer.
    b.send(&ClientMsg::Kill { session_id: id }).await;
    b.send(&ClientMsg::List).await;
    assert_eq!(b.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await, ServerMsg::Sessions { sessions: vec![] });
    a.send(&ClientMsg::List).await;
    assert_eq!(a.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await, ServerMsg::Sessions { sessions: vec![] });
}

/// An exit Kaava caused says so (`killed`, the trigger feed's "Kaava ended it"), to every client
/// attached, the one that killed it and one that didn't (the phone's bridge, say), so neither
/// shows a kill as Failed. Its own exit (above, and the other tab here) says nothing of the kind.
#[tokio::test]
async fn an_exit_kaava_caused_is_marked_killed_for_every_client() {
    let srv = start().await;
    let mut a = Client::connect(srv.port, TOKEN).await;
    let (killed, own) = (a.spawn_shell().await, a.spawn_shell().await);
    a.attach(killed).await;
    a.attach(own).await;
    a.run_marker(killed, "kaava-", "up").await;
    a.run_marker(own, "kaava-", "up").await;
    let mut b = Client::connect(srv.port, TOKEN).await;
    b.attach(killed).await;
    a.send(&ClientMsg::Kill { session_id: killed }).await;
    for c in [&mut a, &mut b] {
        let exit = c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == killed)).await;
        assert!(matches!(exit, ServerMsg::Exited { killed: true, .. }), "{exit:?}");
    }
    a.input(own, "exit 3\r").await;
    assert_eq!(a.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == own)).await, ServerMsg::Exited { session_id: own, exit_code: Some(3), killed: false });
}

/// Re-attaching right after `Exited` replays the history and the exit again; it is never refused
/// as a duplicate because the previous attachment's stream had not wound down yet. A re-attach
/// supersedes what the previous attachment still had queued, so the client sees whole
/// `Attached`, replay, `Exited` sequences and ends on the latest.
#[tokio::test]
async fn reattach_right_after_exit_is_never_refused() {
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let id = c.spawn_shell().await;
    c.attach(id).await;
    c.run_marker(id, "kaava-", "pre-exit").await;
    c.input(id, "exit 3\r").await;
    let exited = ServerMsg::Exited { session_id: id, exit_code: Some(3), killed: false };
    assert_eq!(c.expect(|m| matches!(m, ServerMsg::Exited { .. })).await, exited);
    for round in 0..10 {
        // Back to back: the server reads both before the first attachment's stream has ended.
        c.send(&ClientMsg::Attach { session_id: id }).await;
        c.send(&ClientMsg::Attach { session_id: id }).await;
        c.send(&ClientMsg::List).await;
        let mut seen = Vec::new(); // 'A' attached, 'R' replay, 'E' exited
        loop {
            match c.next().await {
                Frame::Msg(ServerMsg::Attached { session, .. }) => {
                    assert!(!session.alive && session.exit_code == Some(3), "{session:?}");
                    seen.push('A');
                }
                Frame::Output(sid, data) => {
                    assert_eq!(sid, id);
                    assert!(String::from_utf8_lossy(&data).contains("kaava-pre-exit"), "not the replay");
                    seen.push('R');
                }
                Frame::Msg(m) if m == exited => seen.push('E'),
                Frame::Msg(ServerMsg::Sessions { .. }) => break,
                other => panic!("round {round}: unexpected {other:?}"),
            }
        }
        let seen: String = seen.into_iter().collect();
        assert!(matches!(seen.as_str(), "ARE" | "AREARE"), "round {round}: {seen}");
    }
}

/// Typing sends one message per keystroke; they must reach the program in order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn keystrokes_sent_one_message_each_arrive_in_order() {
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let id = c.spawn_shell().await;
    c.attach(id).await;
    c.run_marker(id, "kaava-", "ready").await;
    let tail = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    for ch in format!("Write-Output ('ord-' + '{tail}')\r").chars() {
        c.input(id, &ch.to_string()).await;
    }
    c.output_until(id, &format!("ord-{tail}")).await;
}

#[tokio::test]
async fn several_clients_share_a_session_and_detach_independently() {
    let srv = start().await;
    let mut a = Client::connect(srv.port, TOKEN).await;
    let mut b = Client::connect(srv.port, TOKEN).await;
    let id = a.spawn_shell().await;
    a.attach(id).await;
    b.attach(id).await;

    // Input from either client reaches the session; output reaches both.
    a.run_marker(id, "from-", "a").await;
    b.output_until(id, "from-a").await;
    b.run_marker(id, "from-", "b").await;
    a.output_until(id, "from-b").await;

    // A second attach on the same connection is refused instead of doubling the stream.
    b.send(&ClientMsg::Attach { session_id: id }).await;
    assert_eq!(b.expect_error().await, format!("already attached to session {id}"));

    // After a detaches, b still gets output and a gets none.
    a.send(&ClientMsg::Detach { session_id: id }).await;
    a.send(&ClientMsg::List).await;
    a.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await; // the detach has been handled
    let before = a.output(id).len();
    b.run_marker(id, "after-", "detach").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    a.send(&ClientMsg::List).await;
    a.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
    assert_eq!(a.output(id).len(), before, "a detached client still receives output: {:?}", &a.output(id)[before..]);

    // A client disconnecting does not disturb the others.
    a.close().await;
    b.run_marker(id, "after-", "close").await;
    b.send(&ClientMsg::Kill { session_id: id }).await;
    let ServerMsg::Exited { session_id, .. } = b.expect(|m| matches!(m, ServerMsg::Exited { .. })).await else { unreachable!() };
    assert_eq!(session_id, id);
}

/// ConPTY takes input at about 1 MB/s, so an 8 MiB paste keeps a write busy for 8 s or more. That
/// must not hold up this connection's other requests or another session's input and output.
/// The bounds are relative to how long the same requests take on this machine right now (a
/// loaded machine is slower at both), and stay far below what waiting for the paste would take.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_huge_paste_stalls_neither_the_connection_nor_other_sessions() {
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let busy = c.spawn_shell().await;
    let other = c.spawn_shell().await;
    c.attach(other).await;
    c.run_marker(other, "kaava-", "warm").await;

    /// A `list` and a command in the other session: how long until each is answered.
    async fn requests(c: &mut Client, other: SessionId, marker: &str) -> (Duration, Duration) {
        let t0 = Instant::now();
        c.input(other, &format!("Write-Output ('kaava-' + '{marker}')\r")).await;
        c.send(&ClientMsg::List).await;
        c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
        let listed = t0.elapsed();
        c.output_until(other, &format!("kaava-{marker}")).await;
        (listed, t0.elapsed())
    }
    // The same requests with nothing else under way, three times: the slowest is the baseline.
    let mut base = (Duration::ZERO, Duration::ZERO);
    for i in 0..3 {
        let (listed, echoed) = requests(&mut c, other, &format!("calibrated{i}")).await;
        base = (base.0.max(listed), base.1.max(echoed));
    }

    let paste = "a".repeat(8 << 20);
    c.input(busy, &paste).await;
    let (listed, echoed) = requests(&mut c, other, "responsive").await;
    // Stalled behind the paste, either would take as long as ConPTY takes the paste (8 s or more).
    let (list_bound, echo_bound) = (Duration::from_millis(1500).max(base.0 * 10), Duration::from_secs(3).max(base.1 * 10));
    if list_bound.max(echo_bound) > Duration::from_secs(6) {
        println!("baseline {base:?}: too slow right now to tell a stall from load; not judged");
        return;
    }
    assert!(listed < list_bound, "list answered {listed:?} after the paste (baseline {:?})", base.0);
    assert!(echoed < echo_bound, "other session answered {echoed:?} after the paste (baseline {:?})", base.1);
}

/// Reads `c` on a task of its own (so it keeps up while the test does other things) until
/// session `id` exits, recording its output. Returns the client and how many `Attached` for `id`
/// it saw meanwhile.
fn record_until_exit(mut c: Client, id: SessionId) -> JoinHandle<(Client, usize)> {
    tokio::spawn(async move {
        let mut attached = 0;
        loop {
            match c.next().await {
                Frame::Output(sid, data) => c.record(sid, &data),
                Frame::Msg(ServerMsg::Attached { session, .. }) if session.session_id == id => attached += 1,
                Frame::Msg(ServerMsg::Exited { session_id, .. }) if session_id == id => return (c, attached),
                Frame::Msg(ServerMsg::Error { message }) => panic!("supervisor error: {message}"),
                Frame::Msg(_) => {}
                Frame::Closed => panic!("closed before session {id} exited"),
            }
        }
    })
}

/// The terminal state `bytes` leave in a terminal just reset at the size `spawn_shell` gives
/// (100x30, never resized here), as a snapshot: what a client's terminal shows after them.
fn screen(bytes: &[u8]) -> Vec<u8> {
    let mut e = Engine::new(100, 30);
    e.feed(bytes);
    let mut out = Vec::new();
    e.snapshot(&mut out);
    out
}

/// Whether a client that drew `snapshot` (taken when it attached) and then got `live` is exactly
/// where a client that got the whole `stream` was at the same point: `live` is one contiguous run
/// of the stream (flood lines are numbered, so it occurs once), and the snapshot plus it leave the
/// terminal (screen, history, modes) as the stream up to there does. A seam that lost or repeated
/// output would leave other lines in the history.
fn seam_is_exact(stream: &[u8], snapshot: &[u8], live: &[u8]) -> bool {
    let Some(start) = stream.windows(live.len()).position(|w| w == live) else { return false };
    screen(&[snapshot, live].concat()) == screen(&stream[..start + live.len()])
}

/// A client's terminal (a `View`) holds what one that got the whole `stream` holds: since its last
/// snapshot it got exactly the end of the stream, byte for byte, and its terminal state is the
/// stream's.
fn assert_same_terminal(view: &View, stream: &[u8]) {
    let since = &view.bytes[view.replay_len..];
    let same = since.iter().rev().zip(stream.iter().rev()).take_while(|(a, b)| a == b).count();
    assert!(stream.ends_with(since), "after its last snapshot the tab got {} bytes, of which only the last {same} end the stream", since.len());
    assert!(screen(&view.bytes) == screen(stream), "the tab's terminal differs from the stream's");
}

/// A session's output so far (`SessionManager::output_bytes`, what the quiet rule of a hidden
/// overrun session judges), sampled every millisecond or two on a thread of its own until dropped.
/// The rule resyncs such a session once it has written no more than [`RESYNC_QUIET_BYTES`] over a
/// whole [`RESYNC_CHECK`]: a flood is many times that, but a loaded machine can slow ConPTY enough
/// for a window to pass the rule, and the resync is then right. With this, a test judges a resync
/// by what the session actually wrote before it on this machine, not by the rate it meant to write.
struct OutputTimeline {
    samples: Arc<Mutex<Vec<(Instant, u64)>>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl OutputTimeline {
    /// How much shorter than a whole window a sampled one may be, for the samples' own spacing.
    const SLACK: Duration = Duration::from_millis(25);

    fn start(manager: &Arc<SessionManager>, id: SessionId) -> Self {
        let (samples, stop) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
        let (m, out, halt) = (Arc::clone(manager), Arc::clone(&samples), Arc::clone(&stop));
        let thread = std::thread::spawn(move || {
            while !halt.load(Ordering::Relaxed) {
                let at = Instant::now();
                let Some(n) = m.output_bytes(id) else { return };
                out.lock().unwrap().push((at, n));
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        Self { samples, stop, thread: Some(thread) }
    }

    /// Each window between `from` and `to` that is about a whole check window long (from each
    /// sample to the first one at least that far after it), with what the session wrote in it as a
    /// multiple of what the rule lets a quiet one write (counting the slack in the window's favour).
    fn windows(&self, from: Instant, to: Instant) -> Vec<(Instant, Duration, f64)> {
        let samples = self.samples.lock().unwrap();
        let s: Vec<(Instant, u64)> = samples.iter().copied().filter(|&(t, _)| t >= from && t <= to).collect();
        let mut out = Vec::new();
        let mut j = 0;
        for i in 0..s.len() {
            while j < s.len() && s[j].0 - s[i].0 < RESYNC_CHECK - Self::SLACK {
                j += 1;
            }
            if j == s.len() {
                break;
            }
            let len = s[j].0 - s[i].0;
            let allowed = RESYNC_QUIET_BYTES as f64 * (len + Self::SLACK).as_secs_f64() / RESYNC_CHECK.as_secs_f64();
            out.push((s[i].0, len, (s[j].1 - s[i].1) as f64 / allowed));
        }
        out
    }

    /// Whether the rule could have found the session quiet over some whole window between `from`
    /// and `to`; else a resync at `to` is wrong. The least loud window, for the message.
    fn quiet_before(&self, from: Instant, to: Instant) -> Result<(), String> {
        let windows = self.windows(from, to);
        let least = windows.iter().map(|w| w.2).fold(f64::INFINITY, f64::min);
        if least <= 1.0 {
            return Ok(());
        }
        if windows.is_empty() {
            return Err("less than a whole window after the overrun".into());
        }
        Err(format!("over each of its {} whole windows since the overrun it wrote at least {least:.1} times what a quiet session may", windows.len()))
    }

    /// Whether the session could have been light by `policy` (no more than its rate, and a burst,
    /// over a whole hold-off) at some point between `from` and `to`: counted over each whole
    /// hold-off-long window, which is generous to the session (a spike inside one is not seen).
    fn light_for(&self, policy: &HiddenPolicy, from: Instant, to: Instant) -> Result<(), String> {
        let samples = self.samples.lock().unwrap();
        let s: Vec<(Instant, u64)> = samples.iter().copied().filter(|&(t, _)| t >= from && t <= to).collect();
        let (mut j, mut least) = (0, f64::INFINITY);
        for i in 0..s.len() {
            while j < s.len() && s[j].0 - s[i].0 < policy.hold_off - Self::SLACK {
                j += 1;
            }
            if j == s.len() {
                break;
            }
            let allowed = policy.burst as f64 + policy.rate as f64 * (s[j].0 - s[i].0 + Self::SLACK).as_secs_f64();
            least = least.min((s[j].1 - s[i].1) as f64 / allowed);
        }
        if least <= 1.0 {
            return Ok(());
        }
        Err(format!("over every hold-off since its burst began it wrote at least {least:.1} times what a light session may"))
    }
}

impl Drop for OutputTimeline {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Waits until `done`. A guard against a hang, not a budget: it gives up once the server's
/// sessions have written nothing for `T` (what these waits are for is a session's output or what
/// it causes), or after `10 * T` in all. A loaded machine (many of these tests at once, each with
/// its floods) slows the output down without stopping it, and 30 s of a slowed flood was not
/// always enough.
async fn wait_until(srv: &Server, what: &str, mut done: impl FnMut() -> bool) {
    let written = || srv.manager.list().iter().filter_map(|s| srv.manager.output_bytes(s.session_id)).sum::<u64>();
    let started = Instant::now();
    let (mut seen, mut moved) = (written(), Instant::now());
    while !done() {
        let now = written();
        if now != seen {
            (seen, moved) = (now, Instant::now());
        }
        assert!(moved.elapsed() < T && started.elapsed() < 10 * T, "timed out waiting until {what} ({:?} without output, {:?} in all)", moved.elapsed(), started.elapsed());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A client that stops reading while its session floods: what the supervisor queues for it stays
/// within the cap (the session is overrun, not buffered), the PTY and the other client carry on,
/// and once it reads again it gets `Attached` with the screen's size, a snapshot, and a live stream
/// that continues it exactly.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stalled_client_is_bounded_then_resynced_and_other_clients_are_unaffected() {
    const CAP: usize = 4 << 20;
    let config = ServerConfig { max_queued_output: CAP, resync_below: 1 << 20, ..ServerConfig::default() };
    let srv = start_with_config(TOKEN, config).await;
    let mut fast = Client::connect(srv.port, TOKEN).await;
    let mut slow = Client::connect(srv.port, TOKEN).await;
    let (fast_backlog, slow_backlog) = (srv.backlog(0), srv.backlog(1));
    let id = fast.spawn_shell().await;
    fast.attach(id).await;
    slow.attach(id).await;
    fast.run_marker(id, "kaava-", "ready").await;
    slow.output_until(id, "kaava-ready").await;
    let fast = record_until_exit(fast, id);

    // From here on `slow` sends but does not read.
    slow.input(id, &format!("& '{FLOOD}'\r")).await;
    wait_until(&srv, "the stalled client is overrun", || slow_backlog.overruns() > 0).await;
    tokio::time::sleep(Duration::from_secs(1)).await; // the flood goes on; nothing more may queue
    // Live output is held to the cap; a resync's snapshot may sit on top of it.
    let peak = slow_backlog.peak();
    assert!(peak <= CAP + SNAPSHOT_MAX + MAX_CHUNK, "{peak} bytes queued for a stalled client (cap {CAP})");

    // Reading again. Segment 0: what was sent before the overrun; then one per `Attached`, each
    // starting with its replay.
    let mut segments: Vec<(Vec<u8>, Vec<u8>)> = vec![(Vec::new(), slow.raw(id).to_vec())];
    let mut killed = false;
    loop {
        match slow.next().await {
            Frame::Output(sid, data) => {
                assert_eq!(sid, id);
                let resynced = segments.len() > 1;
                let (replay, live) = segments.last_mut().unwrap();
                if resynced && replay.is_empty() {
                    *replay = data; // the first frame after `Attached`
                } else {
                    live.extend_from_slice(&data);
                }
            }
            Frame::Msg(ServerMsg::Attached { session, catch_up, cols, rows, .. }) => {
                assert!(session.session_id == id && session.alive, "{session:?}");
                assert_eq!((catch_up, cols, rows), (false, Some(100), Some(30)), "a resync is not a snapshot at the session's size");
                segments.push((Vec::new(), Vec::new()));
            }
            Frame::Msg(ServerMsg::Exited { session_id, .. }) if session_id == id => break,
            Frame::Msg(ServerMsg::Error { message }) => panic!("supervisor error: {message}"),
            Frame::Msg(_) => {}
            Frame::Closed => panic!("closed before the session exited"),
        }
        if !killed && segments.len() > 1 && segments.last().unwrap().1.len() > 1 << 20 {
            slow.send(&ClientMsg::Kill { session_id: id }).await;
            killed = true;
        }
    }
    let (fast, fast_resyncs) = fast.await.unwrap();
    let stream = fast.raw(id);

    assert!(segments.len() >= 2, "no resync after the overrun");
    assert!(stream.starts_with(&segments[0].1), "output sent before the overrun is not the start of the stream");
    for (i, (replay, live)) in segments.iter().enumerate().skip(1) {
        assert!(!replay.is_empty() && replay.len() <= SNAPSHOT_MAX, "resync {i}: a snapshot of {} bytes", replay.len());
        assert!(seam_is_exact(stream, replay, live), "resync {i}: the snapshot + live output is not the stream up to there");
    }
    let (replay, live) = segments.last().unwrap();
    assert!(stream.ends_with(live), "after the last resync the stream did not continue byte for byte to the exit");
    assert!(screen(&[&replay[..], live].concat()) == screen(stream), "after the last resync the terminal is not the stream's");

    assert_eq!((fast_resyncs, fast_backlog.overruns()), (0, 0), "the client that kept up was disturbed");
    wait_until(&srv, "every queued byte is released", || slow_backlog.queued() == 0 && fast_backlog.queued() == 0).await;
}

/// A client that says which tab it shows falls behind a hidden flood: the flood is overrun, not
/// the visible session, and it is not resynced while it keeps flooding (each resync would send its
/// whole scrollback ahead of the visible session's echo, only to be overrun again). Once the
/// client shows it, it is resynced at once. "Flooding" is judged by what the flood wrote on this
/// machine ([`OutputTimeline`]): a resync after a whole window in which a loaded machine let it
/// write only what a quiet session may is the rule working, not a failure.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_flood_is_resynced_once_shown_not_while_it_floods() {
    let config = ServerConfig { max_queued_output: 1 << 20, resync_below: 256 << 10, max_queue_age: Duration::from_millis(200), ..ServerConfig::default() };
    let srv = start_with_config(TOKEN, config).await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let backlog = srv.backlog(0);
    let (visible, flood) = (c.spawn_shell().await, c.spawn_shell().await);
    c.attach(visible).await;
    c.attach(flood).await;
    c.send(&ClientMsg::Focus { session_id: visible }).await;
    c.run_marker(visible, "kaava-", "visible").await;
    c.run_marker(flood, "kaava-", "flood").await;

    // From here until the overrun the client does not read.
    c.input(flood, &format!("& '{FLOOD}'\r")).await;
    let timeline = OutputTimeline::start(&srv.manager, flood);
    wait_until(&srv, "the hidden flood is overrun", || backlog.overruns() > 0).await;
    let overrun_at = Instant::now() - Duration::from_millis(20); // `wait_until` polls every 20 ms

    // Reading again, for a while: the flood goes on, and its tab must not be reset meanwhile. The
    // visible session answers meanwhile (read here, so that no `Attached` goes unseen).
    c.input(visible, "Write-Output ('kaava-' + 'still-live')\r").await;
    let answered = |c: &Client| String::from_utf8_lossy(c.raw(visible)).contains("kaava-still-live");
    let (mut others, mut quiet_resync) = (Vec::new(), None);
    let until = tokio::time::Instant::now() + Duration::from_millis(1500);
    let deadline = until + T;
    while tokio::time::Instant::now() < until || !answered(&c) {
        let Ok(frame) = tokio::time::timeout_at(if answered(&c) { until } else { deadline }, c.next()).await else {
            assert!(tokio::time::Instant::now() < deadline, "the visible session did not answer");
            continue;
        };
        match frame {
            Frame::Output(sid, data) => c.record(sid, &data),
            Frame::Msg(ServerMsg::Attached { session, .. }) if session.session_id == flood => {
                if let Err(loud) = timeline.quiet_before(overrun_at, Instant::now()) {
                    panic!("resynced while it was hidden and flooding: {loud}");
                }
                println!("the flood was resynced after a window in which this machine let it write only what a quiet session may");
                quiet_resync = Some(backlog.overruns());
            }
            Frame::Msg(ServerMsg::Attached { session, .. }) => others.push(session.session_id),
            Frame::Msg(ServerMsg::Error { message }) => panic!("supervisor error: {message}"),
            Frame::Closed => panic!("closed"),
            _ => {}
        }
    }
    assert!(srv.manager.is_alive(flood), "the flood ended: the test did not exercise a flood");
    assert_eq!(others, Vec::<SessionId>::new(), "another session was resynced");
    if let Some(overruns) = quiet_resync {
        // It streams again since: overrun once more (the client does not read), so that it waits.
        wait_until(&srv, "the flood is overrun again", || backlog.overruns() > overruns).await;
    }

    // Shown: resynced at once.
    c.send(&ClientMsg::Focus { session_id: flood }).await;
    c.expect(|m| matches!(m, ServerMsg::Attached { session, .. } if session.session_id == flood)).await;
    c.send(&ClientMsg::Kill { session_id: flood }).await;
}

/// A busy tab, overrun while hidden behind a slow client, is shown. It is resynced, and its
/// replay (a whole scrollback) takes about a second to write at the client's 1 MiB/s, while the
/// session writes half as much again. That output waits behind the replay longer than the age
/// bound, but the tab must then stream: exactly one resync, not one every time a replay drains.
/// It is read for 6 s, and on until 1 MiB of live output has followed the replay (at most 30 s):
/// a loaded machine can let the session write less than it means to, and then 6 s hold less.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_busy_tab_shown_after_an_overrun_streams_after_one_replay_behind_a_slow_client() {
    const RATE: f64 = 1024.0 * 1024.0; // the client reads 1 MiB/s
    let config = ServerConfig { max_queued_output: 4 << 20, resync_below: 256 << 10, max_queue_age: Duration::from_millis(100), ..ServerConfig::default() };
    let srv = start_with_config(TOKEN, config).await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let backlog = srv.backlog(0);
    let (visible, busy) = (c.spawn_shell().await, c.spawn_shell().await);
    c.attach(visible).await;
    c.attach(busy).await;
    c.send(&ClientMsg::Focus { session_id: visible }).await;
    c.run_marker(visible, "kaava-", "visible").await;
    c.run_marker(busy, "kaava-", "busy").await;

    // 512 KiB/s: more than a hidden session may write and be resynced (it is not quiet), half
    // what the client reads. The client does not read until the session is overrun and its
    // scrollback is full.
    c.input(busy, &format!("& '{FLOOD}' --kibps 512\r")).await;
    wait_until(&srv, "the hidden busy session is overrun", || backlog.overruns() > 0).await;
    wait_until(&srv, "its scrollback is full", || srv.manager.output_bytes(busy).unwrap() > 2 * SCROLLBACK as u64).await;
    let overruns = backlog.overruns();

    // Shown, and read at 1 MiB/s from here on.
    c.send(&ClientMsg::Focus { session_id: busy }).await;
    let start = tokio::time::Instant::now();
    let (until, limit) = (start + Duration::from_secs(6), start + Duration::from_secs(30));
    let (mut read, mut resyncs, mut replay, mut live) = (0usize, 0, 0usize, 0usize);
    // (`timeout_at` alone never fires while a frame is always ready, as it is for a client behind.)
    while (tokio::time::Instant::now() < until || live <= 1 << 20)
        && tokio::time::Instant::now() < limit
        && let Ok(frame) = tokio::time::timeout_at(limit, c.next()).await
    {
        match frame {
            Frame::Output(sid, data) => {
                read += data.len();
                if sid == busy && resyncs > 0 {
                    if replay == 0 { replay = data.len() } else { live += data.len() }
                }
            }
            Frame::Msg(ServerMsg::Attached { session, .. }) if session.session_id == busy => {
                resyncs += 1;
                (replay, live) = (0, 0);
            }
            Frame::Msg(ServerMsg::Error { message }) => panic!("supervisor error: {message}"),
            Frame::Closed => panic!("closed"),
            Frame::Msg(_) => {}
        }
        tokio::time::sleep_until(start + Duration::from_secs_f64(read as f64 / RATE)).await;
    }
    assert!(srv.manager.is_alive(busy), "the session ended: the test did not exercise a busy session");
    assert_eq!((resyncs, backlog.overruns() - overruns), (1, 0), "resyncs, and overruns after it was shown");
    assert!(replay > SCROLLBACK / 2, "the resync's replay was {replay} bytes: the scrollback was not full");
    assert!(live > 1 << 20, "only {live} bytes of live output after the replay: the tab is not streaming");
    c.send(&ClientMsg::Kill { session_id: busy }).await;
}

/// The quiet rule judges a hidden overrun session over a whole check window: a session that
/// writes nothing for a moment right after its overrun, but a lot over any window, is not quiet
/// and is not resynced while it is hidden. The sessions are looked at every 10 ms here, so a rule
/// that judged a session before a whole window had passed would see the pause, judge it quiet,
/// and resync it within it. What the session wrote is judged as it came on this machine
/// ([`OutputTimeline`]): a resync is wrong only if no whole window before it was quiet.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_session_is_judged_quiet_only_over_a_whole_check_window() {
    let config = ServerConfig {
        max_queued_output: 256 << 10,
        resync_below: 64 << 10,
        resync_check_every: Duration::from_millis(10),
        ..ServerConfig::default()
    };
    let srv = start_with_config(TOKEN, config).await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let backlog = srv.backlog(0);
    let (visible, busy) = (c.spawn_shell().await, c.spawn_shell().await);
    c.attach(visible).await;
    c.attach(busy).await;
    c.send(&ClientMsg::Focus { session_id: visible }).await;
    c.run_marker(visible, "kaava-", "visible").await;
    c.run_marker(busy, "kaava-", "busy").await;

    // A 3 MiB burst (overrun while the client does not read), 100 ms of nothing, then 128 KiB
    // every 100 ms: over any 250 ms window, several times what a quiet session may write.
    c.input(busy, &format!("& '{FLOOD}' --burst-kib 3072 --pause-ms 100 --pulse-kib 128 --every-ms 100\r")).await;
    let timeline = OutputTimeline::start(&srv.manager, busy);
    wait_until(&srv, "the hidden session is overrun", || backlog.overruns() > 0).await;
    let overrun_at = Instant::now() - Duration::from_millis(20); // `wait_until` polls every 20 ms
    let mut first_resync = None;
    let until = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < until
        && let Ok(frame) = tokio::time::timeout_at(until, c.next()).await
    {
        match frame {
            Frame::Msg(ServerMsg::Attached { session, .. }) if session.session_id == busy => {
                let at = Instant::now();
                if let Err(loud) = timeline.quiet_before(overrun_at, at) {
                    panic!("resynced while it was hidden and writing hundreds of KiB a second: {loud}");
                }
                first_resync.get_or_insert(at);
            }
            Frame::Msg(ServerMsg::Error { message }) => panic!("supervisor error: {message}"),
            Frame::Closed => panic!("closed"),
            _ => {}
        }
    }
    let end = first_resync.unwrap_or_else(Instant::now);
    assert!(srv.manager.is_alive(busy), "the session ended: the test did not exercise it");
    // The trap is a stretch with no output after the overrun (the pause), with output after it: a
    // rule that judged over less than a whole window would have resynced the session there. On a
    // loaded machine ConPTY may smear the burst into the pause; then the run says so.
    let samples: Vec<(Instant, u64)> = timeline.samples.lock().unwrap().iter().copied().filter(|&(t, _)| t >= overrun_at && t <= end).collect();
    let last = samples.last().map_or(0, |&(_, n)| n);
    let paused = samples.iter().any(|&(t, n)| n < last && samples.iter().any(|&(u, m)| m == n && u >= t + Duration::from_millis(50)));
    if !paused {
        println!("no pause after the overrun came through ConPTY this time: the rule was not put to the test");
    }
    if first_resync.is_some() {
        println!("resynced after a window in which this machine let it write only what a quiet session may");
    }
    c.send(&ClientMsg::Kill { session_id: busy }).await;
}

/// Attaching while a session floods: `Attached` comes first (with the screen's size), then the
/// snapshot, then live output, and the seam between them is exact (nothing lost, repeated, or
/// reordered: the terminal is the stream's up to there). Several attaches, each at a different
/// point of the flood.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attaching_during_a_flood_replays_then_streams_with_a_byte_exact_seam() {
    let srv = start().await;
    let mut recorder = Client::connect(srv.port, TOKEN).await;
    let id = recorder.spawn_shell().await;
    recorder.attach(id).await;
    recorder.run_marker(id, "kaava-", "ready").await;
    let recorder = record_until_exit(recorder, id);
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    ctl.input(id, &format!("& '{FLOOD}'\r")).await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    let mut seams = Vec::new();
    for i in 0..6 {
        let mut b = Client::connect(srv.port, TOKEN).await;
        b.send(&ClientMsg::Attach { session_id: id }).await;
        match b.next().await {
            Frame::Msg(ServerMsg::Attached { session, cols, rows, .. }) => {
                assert!(session.session_id == id && session.alive, "{session:?}");
                assert_eq!((cols, rows), (Some(100), Some(30)), "attach {i}: no snapshot size");
            }
            other => panic!("attach {i}: expected Attached before any output, got {other:?}"),
        }
        let replay = match b.next().await {
            Frame::Output(sid, data) if sid == id => data,
            other => panic!("attach {i}: expected the replay right after Attached, got {other:?}"),
        };
        let mut live = Vec::new();
        while live.len() < 256 << 10 {
            match b.next().await {
                Frame::Output(sid, data) if sid == id => live.extend_from_slice(&data),
                other => panic!("attach {i}: expected live output, got {other:?}"),
            }
        }
        seams.push((replay, live));
        b.close().await;
    }
    ctl.send(&ClientMsg::Kill { session_id: id }).await;
    let (recorder, _) = recorder.await.unwrap();
    let stream = recorder.raw(id);
    for (i, (replay, live)) in seams.iter().enumerate() {
        assert!(seam_is_exact(stream, replay, live), "attach {i}: the snapshot + live output is not the stream up to there");
    }
}

/// What a client's terminal holds of one session, rebuilt from the frames as the UI handles them
/// (session.ts): every `Attached` starts over with the replay after it, except a catch-up, whose
/// frame is appended; live output is appended.
struct View {
    id: SessionId,
    bytes: Vec<u8>,
    /// An `Attached` came: whether the next frame is a catch-up.
    next_is_catch_up: Option<bool>,
    replays: usize,
    /// The length of the last replay (a snapshot): `bytes` starts with it.
    replay_len: usize,
    catch_ups: usize,
    /// Each catch-up's length.
    caught_up: Vec<usize>,
    activity: usize,
    exited: bool,
    /// Output frames for the session since the last `clear_counts`.
    frames: usize,
    /// Where in `bytes` live output went (the client's to answer), apart from replays and
    /// catch-ups.
    live: Vec<std::ops::Range<usize>>,
    /// Waits this long after each frame: a client slower than the stream, so that output queues
    /// up toward it and goes out merged.
    per_frame: Duration,
}

impl View {
    fn new(id: SessionId) -> Self {
        Self {
            id,
            bytes: Vec::new(),
            next_is_catch_up: None,
            replays: 0,
            replay_len: 0,
            catch_ups: 0,
            caught_up: Vec::new(),
            activity: 0,
            exited: false,
            frames: 0,
            live: Vec::new(),
            per_frame: Duration::ZERO,
        }
    }

    /// How many of `needle`'s occurrences in `bytes` end in live output.
    fn live_ends(&self, needle: &[u8], from: usize) -> usize {
        self.bytes
            .windows(needle.len())
            .enumerate()
            .filter(|&(at, w)| at >= from && w == needle && self.live.iter().any(|r| r.contains(&(at + needle.len() - 1))))
            .count()
    }

    fn take(&mut self, frame: Frame) {
        match frame {
            Frame::Output(sid, data) if sid == self.id => {
                self.frames += 1;
                match self.next_is_catch_up.take() {
                    Some(true) => {
                        self.catch_ups += 1;
                        self.caught_up.push(data.len());
                        self.bytes.extend_from_slice(&data);
                    }
                    Some(false) => {
                        self.replays += 1;
                        self.replay_len = data.len();
                        self.bytes = data;
                        self.live.clear();
                    }
                    None => {
                        self.live.push(self.bytes.len()..self.bytes.len() + data.len());
                        self.bytes.extend_from_slice(&data);
                    }
                }
            }
            Frame::Msg(ServerMsg::Attached { session, catch_up, .. }) if session.session_id == self.id => self.next_is_catch_up = Some(catch_up),
            Frame::Msg(ServerMsg::Activity { session_id }) if session_id == self.id => self.activity += 1,
            Frame::Msg(ServerMsg::Exited { session_id, .. }) if session_id == self.id => self.exited = true,
            Frame::Msg(ServerMsg::Error { message }) => panic!("supervisor error: {message}"),
            Frame::Closed => panic!("closed"),
            _ => {}
        }
    }

    /// Takes every frame `c` gets for `dur`.
    async fn read_for(&mut self, c: &mut Client, dur: Duration) {
        let deadline = tokio::time::Instant::now() + dur;
        // `timeout_at` returns a frame that is ready even past the deadline: a reader that always
        // has one waiting (a slow one) must look at the clock itself.
        while tokio::time::Instant::now() < deadline
            && let Ok(frame) = tokio::time::timeout_at(deadline, c.next()).await
        {
            self.take(frame);
            if !self.per_frame.is_zero() {
                tokio::time::sleep(self.per_frame).await;
            }
        }
    }
}

/// The seed of a test's pseudo-random choices: `KAAVA_TEST_SEED` if set (to run a failure again),
/// else a new one each run. Printed either way (cargo test shows it with a failure).
fn seed(test: &str) -> u64 {
    let seed = std::env::var("KAAVA_TEST_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or_else(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        now.as_nanos() as u64
    }) | 1;
    println!("{test}: seed {seed} (KAAVA_TEST_SEED={seed} runs it again)");
    seed
}

/// xorshift64: the same "random" choices for the same seed.
struct Rng(u64);

impl Rng {
    /// Up to `n` ms.
    fn ms(&mut self, n: u64) -> Duration {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        Duration::from_millis(self.0 % n)
    }
}

/// Reads `c` into `view` until session `id` has written `bytes` more than `since`: the program
/// typed into the shell is running. On a loaded machine the shell can take a second or more to
/// start it, and a test that only waited a fixed time would flick a tab that had nothing to show.
/// It gives up once the session has written nothing for `T` (before the program starts, or a
/// hang), or after `10 * T` in all, not after `T` of output that a loaded machine slowed down.
async fn read_until_written(view: &mut View, c: &mut Client, srv: &Server, id: SessionId, since: u64, bytes: u64) {
    let started = Instant::now();
    let (mut seen, mut moved) = (srv.manager.output_bytes(id).unwrap(), Instant::now());
    while seen < since + bytes {
        assert!(moved.elapsed() < T && started.elapsed() < 10 * T, "timed out waiting for {bytes} bytes of output ({} so far)", seen - since);
        view.read_for(c, Duration::from_millis(20)).await;
        let now = srv.manager.output_bytes(id).unwrap();
        if now != seen {
            (seen, moved) = (now, Instant::now());
        }
    }
}

const DA1: &[u8] = b"\x1b[c";
const DA1_REPLY_LEN: u64 = b"\x1b[?1;2c".len() as u64;

/// A tab paused and resumed again and again while its session streams (as a user flicking between
/// tabs), each pause holding it (`HiddenPolicy::ALWAYS_HOLD`): after the snapshot it attached
/// with, its terminal gets the session's stream exactly, byte for byte, with nothing lost or
/// repeated across any pause, whatever was in flight when it came. Resumes are catch-ups, but for
/// the few that missed more than `CATCH_UP_MAX`. The tab reads slower than the session writes, so output
/// queues up toward it and goes out merged (the position must follow the last chunk of each
/// merged frame). The pause lengths come from a seed, printed. A resume whose catch-up the next
/// pause drops unsent shows nothing, and the slower this machine reads right now, the more do: the
/// tab is flicked until it has seen at least `ROUNDS / 3` catch-ups (at most four times as long),
/// and the counts are judged against the rounds it took.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pausing_and_resuming_a_streaming_tab_loses_and_repeats_nothing() {
    let mut rng = Rng(seed("pausing_and_resuming_a_streaming_tab_loses_and_repeats_nothing"));
    let srv = start_with_policy(HiddenPolicy::ALWAYS_HOLD, 64 << 20).await;
    let mut recorder = Client::connect(srv.port, TOKEN).await;
    let id = recorder.spawn_shell().await;
    recorder.attach(id).await;
    recorder.run_marker(id, "kaava-", "ready").await;
    let recorder = record_until_exit(recorder, id);
    let mut tab = Client::connect(srv.port, TOKEN).await;
    let mut view = View::new(id);
    view.per_frame = Duration::from_millis(4);
    tab.send(&ClientMsg::Focus { session_id: id }).await; // never overrun for age
    tab.send(&ClientMsg::Attach { session_id: id }).await;
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    let before = srv.manager.output_bytes(id).unwrap();
    ctl.input(id, &format!("& '{FLOOD}' --kibps 1024\r")).await;
    read_until_written(&mut view, &mut tab, &srv, id, before, 256 << 10).await; // a quarter of a second of it
    const ROUNDS: usize = 25;
    let mut rounds = 0;
    while rounds < ROUNDS || (view.catch_ups < ROUNDS / 3 && rounds < 4 * ROUNDS) {
        tab.send(&ClientMsg::Pause { session_id: id }).await;
        view.read_for(&mut tab, rng.ms(80)).await; // what was in flight, then nothing
        tab.send(&ClientMsg::Resume { session_id: id }).await;
        view.read_for(&mut tab, rng.ms(80) + Duration::from_millis(1)).await;
        rounds += 1;
    }
    if rounds > ROUNDS {
        println!("{rounds} rounds for {} catch-ups: this machine reads slowly right now", view.catch_ups);
    }
    // The tab reads slower than the session means to write (4 ms a frame), so output queues toward
    // it and goes out merged. On a loaded machine the session can write slower than that, and then
    // nothing queues: the tab, shown, stops reading for a moment, until frames merge (a focused
    // tab's lane is never overrun for age, and what queues is far from its size cap).
    let stalled = Instant::now();
    while srv.backlog(1).merged_frames() == 0 && stalled.elapsed() < Duration::from_secs(20) {
        tokio::time::sleep(Duration::from_millis(250)).await;
        view.read_for(&mut tab, Duration::from_millis(50)).await;
    }
    ctl.send(&ClientMsg::Kill { session_id: id }).await;
    view.per_frame = Duration::ZERO;
    while !view.exited {
        view.take(tab.next().await);
    }
    let (recorder, _) = recorder.await.unwrap();
    assert_same_terminal(&view, recorder.raw(id));
    // A pause that comes before the writer has taken a resume's catch-up drops it unsent (the
    // client's terminal is still where the previous pause left it), so behind a slow reader not
    // every resume shows one. A resume after the pause dropped a long queue toward the slow reader
    // (more than `CATCH_UP_MAX` missed) is a snapshot: a few of them at most.
    assert!(view.replays <= 1 + rounds / 5, "{} snapshots for {rounds} resumes", view.replays - 1);
    assert!((ROUNDS / 3..=rounds).contains(&view.catch_ups), "{} catch-ups for {rounds} resumes", view.catch_ups);
    assert!(view.caught_up.iter().filter(|&&n| n > 0).count() >= view.catch_ups / 2, "the catch-ups were mostly empty: {:?}", view.caught_up);
    assert!(view.activity > 0 && view.activity <= rounds, "{} activity notices for {rounds} pauses", view.activity);
    assert!(srv.backlog(1).merged_frames() > 0, "no frame was merged: the slow reader did not make output queue up");
}

/// Who answers each query while a tab is flicked between shown and held, when no other client
/// streams the session (the recorder is held too): the tab, for the queries in the output it is
/// written live; the supervisor, for every other one (at delivery while the tab is held, or when a
/// hold drops output queued for it unwritten). Each query exactly one reply: the queries in the
/// stream are those the tab got live plus those the supervisor answered, counted by where each
/// ends (a catch-up is guarded: its queries were answered before).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_every_client_held_or_flicked_each_query_gets_exactly_one_reply() {
    let mut rng = Rng(seed("with_every_client_held_or_flicked_each_query_gets_exactly_one_reply"));
    let srv = start_with_policy(HiddenPolicy::ALWAYS_HOLD, 64 << 20).await;
    let mut recorder = Client::connect(srv.port, TOKEN).await;
    let id = recorder.spawn_shell().await;
    recorder.attach(id).await;
    recorder.run_marker(id, "kaava-", "ready").await;
    recorder.send(&ClientMsg::Pause { session_id: id }).await;
    let mut recorded = View::new(id);
    recorded.read_for(&mut recorder, Duration::from_millis(200)).await;
    let mut tab = Client::connect(srv.port, TOKEN).await;
    let mut view = View::new(id);
    tab.send(&ClientMsg::Attach { session_id: id }).await;
    view.read_for(&mut tab, Duration::from_millis(200)).await;
    let answered = srv.manager.answered_bytes(id).unwrap();
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    let before = srv.manager.output_bytes(id).unwrap();
    ctl.input(id, &format!("& '{FLOOD}' --kibps 192 --query-every 7\r")).await;
    read_until_written(&mut view, &mut tab, &srv, id, before, 48 << 10).await; // a quarter of a second of it
    const ROUNDS: usize = 25;
    for _ in 0..ROUNDS {
        tab.send(&ClientMsg::Pause { session_id: id }).await;
        view.read_for(&mut tab, rng.ms(80)).await;
        tab.send(&ClientMsg::Resume { session_id: id }).await;
        view.read_for(&mut tab, rng.ms(80) + Duration::from_millis(1)).await;
    }
    ctl.send(&ClientMsg::Kill { session_id: id }).await;
    while !view.exited {
        view.take(tab.next().await);
    }
    while !recorded.exited {
        recorded.take(recorder.next().await);
    }
    // The whole stream, with its queries: the raw scrollback (64 MiB) of the ended session.
    let attachment = srv.manager.attach(id).unwrap();
    let stream = attachment.snapshot();
    assert_same_terminal(&view, stream);
    let flood = |b: &[u8]| b.windows(23).position(|w| w == b"kaava-flood 0000000000 ").expect("the flood never started");
    let asked = stream[flood(stream)..].windows(DA1.len()).filter(|w| *w == DA1).count();
    let by_tab = view.live_ends(DA1, flood(&view.bytes));
    let by_supervisor = (srv.manager.answered_bytes(id).unwrap() - answered) / DA1_REPLY_LEN;
    assert!(asked > 100 && by_tab > 0 && by_supervisor > 0, "asked {asked}, the tab {by_tab}, the supervisor {by_supervisor}");
    assert_eq!(by_tab + by_supervisor as usize, asked, "the tab got {by_tab} live, the supervisor answered {by_supervisor}");
}

/// The default policy (without the startup grace): a hidden tab whose session bursts is held
/// through the burst (told once that output came), and once the session has been light for the
/// hold-off it streams again by itself, while still hidden: it missed 4 MiB, more than
/// `CATCH_UP_MAX`, so it comes back with a snapshot (an `Attached` with the screen's size it did
/// not ask for), then live output. Shown again, it is answered with an empty catch-up. Its
/// terminal is the stream's, and since the snapshot it got the stream byte for byte.
///
/// A loaded machine can stall ConPTY in the middle of the burst for longer than the hold-off: the
/// session is then light, and the tab rightly comes back early. Such a run is judged by what the
/// session wrote ([`OutputTimeline::light_for`]) and tried again, at most three times.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_tab_is_held_through_a_burst_and_streams_again_by_itself_once_light() {
    let policy = HiddenPolicy { grace: Duration::ZERO, ..HiddenPolicy::default() };
    let srv = start_with_policy(policy, 64 << 20).await;
    for attempt in 1..=3 {
        if held_through_a_burst(&srv, &policy).await {
            return;
        }
        println!("attempt {attempt}: this machine stalled the burst for longer than the hold-off");
    }
    println!("every burst was stalled for longer than the hold-off: not judged");
}

/// One run of the test above; false if the session went light during its burst (measured) and
/// the tab came back then, which is right.
async fn held_through_a_burst(srv: &Server, policy: &HiddenPolicy) -> bool {
    let mut recorder = Client::connect(srv.port, TOKEN).await;
    let id = recorder.spawn_shell().await;
    recorder.attach(id).await;
    recorder.run_marker(id, "kaava-", "ready").await;
    let recorder = record_until_exit(recorder, id);
    let mut tab = Client::connect(srv.port, TOKEN).await;
    let mut view = View::new(id);
    tab.send(&ClientMsg::Attach { session_id: id }).await;
    view.read_for(&mut tab, Duration::from_millis(300)).await;
    tab.send(&ClientMsg::Pause { session_id: id }).await;
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    let timeline = OutputTimeline::start(&srv.manager, id);
    let started = Instant::now();
    ctl.input(id, &format!("& '{FLOOD}' --burst-kib 4096 --pause-ms 1500 --pulse-kib 2 --every-ms 100\r")).await;
    // The burst (4 MiB as fast as the console takes it), then quiet: still held.
    wait_until(srv, "the burst has been written", || srv.manager.output_bytes(id).unwrap() > 4 << 20).await;
    view.read_for(&mut tab, Duration::from_millis(500)).await;
    if view.replays > 1 || view.catch_ups > 0 {
        // Back (with a snapshot, or a catch-up if it was held only briefly) before the pause had
        // lasted the hold-off: right only if ConPTY stalled the burst for that long.
        if let Err(heavy) = timeline.light_for(policy, started, Instant::now()) {
            panic!("the hidden tab streamed again while its session was heavy: {heavy}");
        }
        ctl.send(&ClientMsg::Kill { session_id: id }).await;
        return false;
    }
    let during = view.bytes.len();
    assert!(during < 1 << 20, "the hidden tab was sent {during} bytes of a 4 MiB burst");
    assert_eq!((view.activity, view.catch_ups, view.replays), (1, 0, 1));
    // The pulses (20 KiB/s) after the hold-off: a snapshot by itself, then live, still hidden.
    view.read_for(&mut tab, Duration::from_millis(2500)).await;
    assert_eq!((view.replays, view.catch_ups), (2, 0), "not sent a snapshot once the session was light");
    let live_after = view.live.len();
    assert!(live_after >= 3, "{live_after} live frames while hidden after the snapshot");
    tab.send(&ClientMsg::Resume { session_id: id }).await;
    view.read_for(&mut tab, Duration::from_millis(300)).await;
    assert_eq!((view.catch_ups, view.caught_up.last().copied()), (1, Some(0)), "shown: not an empty catch-up");
    ctl.send(&ClientMsg::Kill { session_id: id }).await;
    while !view.exited {
        view.take(tab.next().await);
    }
    let (recorder, _) = recorder.await.unwrap();
    assert_same_terminal(&view, recorder.raw(id));
    assert_eq!(view.replays, 2, "not the attach's snapshot and the comeback's");
    true
}

/// A tab paused and held until its scrollback has wrapped past where the client left it cannot
/// be caught up: it gets a snapshot, from a reset, and from there streams on byte for byte.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resume_past_the_ring_is_a_snapshot() {
    let srv = start_with_policy(HiddenPolicy::ALWAYS_HOLD, SCROLLBACK).await;
    let mut recorder = Client::connect(srv.port, TOKEN).await;
    let id = recorder.spawn_shell().await;
    recorder.attach(id).await;
    recorder.run_marker(id, "kaava-", "ready").await;
    let recorder = record_until_exit(recorder, id);
    let mut tab = Client::connect(srv.port, TOKEN).await;
    let mut view = View::new(id);
    tab.send(&ClientMsg::Attach { session_id: id }).await;
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    ctl.input(id, &format!("& '{FLOOD}'\r")).await;
    view.read_for(&mut tab, Duration::from_millis(200)).await;
    tab.send(&ClientMsg::Pause { session_id: id }).await;
    let at = srv.manager.output_bytes(id).unwrap();
    wait_until(&srv, "the scrollback has wrapped past the pause", || srv.manager.output_bytes(id).unwrap() > at + 2 * SCROLLBACK as u64).await;
    tab.send(&ClientMsg::Resume { session_id: id }).await;
    view.read_for(&mut tab, Duration::from_millis(300)).await;
    ctl.send(&ClientMsg::Kill { session_id: id }).await;
    while !view.exited {
        view.take(tab.next().await);
    }
    let (recorder, _) = recorder.await.unwrap();
    assert_eq!(view.catch_ups, 0, "caught up from a position the scrollback no longer holds");
    assert!(view.replays >= 2, "the resume sent no snapshot");
    assert_same_terminal(&view, recorder.raw(id));
}

/// A held tab gets none of its session's output: it is told once that output came, and when the
/// session ends. A connection can pause a session it is not attached to (a tab restored hidden):
/// held, that sends nothing at all until it is resumed, which replays everything.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_tab_is_told_of_new_output_once_and_of_its_end_and_sent_none_of_it() {
    let srv = start_with_policy(HiddenPolicy::ALWAYS_HOLD, SCROLLBACK).await;
    let mut tab = Client::connect(srv.port, TOKEN).await;
    let id = tab.spawn_shell().await;
    tab.attach(id).await;
    tab.run_marker(id, "kaava-", "ready").await;
    let mut view = View::new(id);
    view.read_for(&mut tab, Duration::from_millis(300)).await; // the prompt has settled
    tab.send(&ClientMsg::Pause { session_id: id }).await;
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    ctl.input(id, "echo kaava-one\r").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    ctl.input(id, "echo kaava-two\r").await;
    view.frames = 0;
    view.read_for(&mut tab, Duration::from_millis(800)).await;
    assert_eq!((view.frames, view.activity), (0, 1), "a held tab was sent output, or not told once");
    // Pausing it again changes nothing: still the one pause, told once.
    tab.send(&ClientMsg::Pause { session_id: id }).await;
    ctl.input(id, "echo kaava-three\r").await;
    view.read_for(&mut tab, Duration::from_millis(500)).await;
    assert_eq!((view.frames, view.activity), (0, 1), "a second pause started another");

    let mut restored = Client::connect(srv.port, TOKEN).await;
    let mut hidden = View::new(id);
    restored.send(&ClientMsg::Pause { session_id: id }).await;
    hidden.read_for(&mut restored, Duration::from_millis(300)).await;
    assert_eq!((hidden.frames, hidden.replays), (0, 0), "pausing an unattached session sent it");
    restored.send(&ClientMsg::Attach { session_id: id }).await;
    assert_eq!(restored.expect_error().await, format!("already attached to session {id}"));
    restored.send(&ClientMsg::Resume { session_id: id }).await;
    hidden.read_for(&mut restored, Duration::from_millis(300)).await;
    assert_eq!((hidden.replays, hidden.catch_ups), (1, 0));
    assert!(String::from_utf8_lossy(&hidden.bytes).contains("kaava-two"), "the replay lacks what was written meanwhile");

    ctl.send(&ClientMsg::Kill { session_id: id }).await;
    while !view.exited {
        view.take(tab.next().await);
    }
    assert_eq!(view.frames, 0, "the held tab was sent output");
}

/// The default policy (without the startup grace): a hidden tab whose session writes little
/// streams on, live (its terminal answers the queries in it; the supervisor answers none), and is
/// told once that output came. A tab restored hidden (paused without being attached) gets nothing
/// while the session is quiet, and at its next output the whole scrollback, then live output.
/// Either, shown, is answered with an empty catch-up.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_quiet_hidden_tab_streams_on_and_one_restored_hidden_is_replayed_at_its_next_output() {
    let policy = HiddenPolicy { grace: Duration::ZERO, ..HiddenPolicy::default() };
    let srv = start_with_policy(policy, SCROLLBACK).await;
    let mut tab = Client::connect(srv.port, TOKEN).await;
    let id = tab.spawn_shell().await;
    tab.attach(id).await;
    tab.run_marker(id, "kaava-", "ready").await;
    let mut view = View::new(id);
    view.read_for(&mut tab, Duration::from_millis(300)).await;
    tab.send(&ClientMsg::Pause { session_id: id }).await;
    let mut restored = Client::connect(srv.port, TOKEN).await;
    let mut hidden = View::new(id);
    restored.send(&ClientMsg::Pause { session_id: id }).await;
    hidden.read_for(&mut restored, Duration::from_millis(300)).await;
    assert_eq!(hidden.frames, 0, "a tab restored hidden was sent output while its session was quiet");
    let answered = srv.manager.answered_bytes(id).unwrap();
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    ctl.input(id, "echo kaava-one\r").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    ctl.input(id, "echo kaava-two\r").await;
    view.frames = 0;
    // Read until the second echo is in, not for a fixed 800 ms and 100 ms (a loaded machine's
    // shell can take longer to echo); then a moment more, for anything that should not come.
    for (c, v) in [(&mut tab, &mut view), (&mut restored, &mut hidden)] {
        let deadline = Instant::now() + T;
        while !String::from_utf8_lossy(&v.bytes).contains("kaava-two") {
            assert!(Instant::now() < deadline, "no kaava-two: {}", String::from_utf8_lossy(&v.bytes));
            v.read_for(c, Duration::from_millis(50)).await;
        }
    }
    view.read_for(&mut tab, Duration::from_millis(100)).await;
    assert!(view.frames > 0 && view.activity == 1, "{} frames, {} activity notices for a quiet hidden tab", view.frames, view.activity);
    assert!(String::from_utf8_lossy(&view.bytes).contains("kaava-two"));
    assert_eq!(srv.manager.answered_bytes(id), Some(answered), "the supervisor answered for a client that streams");
    assert_eq!((hidden.replays, hidden.catch_ups), (1, 0), "a tab restored hidden was not replayed at the next output");
    assert!(String::from_utf8_lossy(&hidden.bytes).contains("kaava-two"));
    for (c, v) in [(&mut tab, &mut view), (&mut restored, &mut hidden)] {
        c.send(&ClientMsg::Resume { session_id: id }).await;
        v.read_for(c, Duration::from_millis(200)).await;
        assert_eq!(v.caught_up.last(), Some(&0), "shown: not an empty catch-up");
    }
    ctl.send(&ClientMsg::Kill { session_id: id }).await;
    while !view.exited {
        view.take(tab.next().await);
    }
}

#[tokio::test]
async fn browser_pages_other_than_the_kaava_webview_are_refused() {
    let srv = start().await;
    for origin in ["https://evil.example", "http://tauri.localhost.evil.example", "null"] {
        match Client::try_connect(srv.port, Some(origin)).await {
            Err(tungstenite::Error::Http(resp)) => assert_eq!(resp.status(), 403, "{origin}"),
            Err(e) => panic!("{origin}: expected a 403, got {e}"),
            Ok(_) => panic!("{origin}: a foreign page was let in"),
        }
    }
    for origin in [Some("http://tauri.localhost"), Some("https://tauri.localhost"), Some("tauri://localhost"), None] {
        let mut c = Client::try_connect(srv.port, origin).await.unwrap_or_else(|e| panic!("{origin:?}: {e}"));
        c.send(&ClientMsg::Hello { token: TOKEN.into(), role: None }).await;
        c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await;
    }
}

#[tokio::test]
async fn a_message_over_the_size_limit_ends_the_connection() {
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    // Just under the limit (a huge paste) is read and handled.
    c.send(&ClientMsg::Input { session_id: 999, data: "a".repeat(MAX_MESSAGE_BYTES - 100) }).await;
    assert_eq!(c.expect_error().await, "no session 999");
    c.send(&ClientMsg::Input { session_id: 999, data: "a".repeat(MAX_MESSAGE_BYTES + 1) }).await;
    assert!(matches!(c.next().await, Frame::Closed), "an oversized message was accepted");
}

/// The loopback check is wired into `serve`, not just available. Without binding outside
/// loopback (which makes Windows Defender Firewall ask about every rebuilt test binary): the
/// listener is on 127.0.0.1, and the test hook hands `serve` the unspecified address to check, as
/// if the listener were bound there. `check_loopback` itself is tested with literal addresses
/// (src/server.rs).
#[tokio::test]
async fn serving_on_a_non_loopback_address_is_refused() {
    for unspecified in ["0.0.0.0:0", "[::]:0", "192.168.1.5:0"] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let manager = Arc::new(SessionManager::new(SCROLLBACK));
        let config = ServerConfig { checked_addr: Some(unspecified.parse().unwrap()), ..ServerConfig::default() };
        let served = tokio::time::timeout(T, serve_with(listener, TOKEN.into(), manager, Arc::new(Notify::new()), config))
            .await
            .expect("serve ran on");
        let err = served.expect_err(unspecified).to_string();
        assert!(err.contains("non-loopback") && err.contains(unspecified), "{err}");
    }
}

#[tokio::test]
async fn a_client_that_never_says_hello_is_dropped_after_the_hello_timeout() {
    let srv = start_with_config(TOKEN, ServerConfig { hello_timeout: Duration::from_millis(300), ..ServerConfig::default() }).await;
    let mut c = Client::connect_raw(srv.port).await;
    let t0 = Instant::now();
    assert!(matches!(c.next().await, Frame::Closed));
    let waited = t0.elapsed();
    assert!(waited >= Duration::from_millis(250) && waited < Duration::from_secs(5), "dropped after {waited:?}");
}

/// Connections that have not authenticated yet are capped; past the cap a new one is dropped,
/// and a slot frees up when one of them goes away.
#[tokio::test]
async fn only_so_many_clients_may_be_waiting_to_authenticate() {
    let srv = start_with_config(TOKEN, ServerConfig { max_unauthenticated: 2, ..ServerConfig::default() }).await;
    let mut idle = Vec::new();
    for _ in 0..2 {
        idle.push(tokio::net::TcpStream::connect(("127.0.0.1", srv.port)).await.unwrap());
    }
    assert!(Client::try_connect(srv.port, None).await.is_err(), "a third unauthenticated client was let in");
    drop(idle);
    let deadline = Instant::now() + T;
    loop {
        if let Ok(mut c) = Client::try_connect(srv.port, None).await {
            c.send(&ClientMsg::Hello { token: TOKEN.into(), role: None }).await;
            c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await;
            break;
        }
        assert!(Instant::now() < deadline, "no slot freed up");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The limitation the headless VT closes: a tab held while hidden (here every hidden tab is held,
/// `ALWAYS_HOLD`) gets its program's CPR answered by the supervisor, from the session's own
/// terminal state, at once: `kaava-test-cpr` asks every 200 ms and prints each reply's delay. None
/// times out, the supervisor answered each within 100 ms of the query reaching it, and nothing is
/// answered twice (the shell gets no stray reply once the program is done and the tab is shown).
///
/// The 100 ms is the supervisor's own: from the reader handing over the query to the reply leaving
/// for the program (`reply_waits`, the supervisor's clock). What the helper prints adds ConPTY's
/// transit both ways and the helper's own wake-up, which a loaded machine stretches past 100 ms
/// (64-185 ms seen) with the supervisor answering in a millisecond; it is printed, and bounded only
/// by the helper's 5 s timeout.
#[tokio::test]
async fn a_hidden_tabs_cpr_is_answered_within_100_ms() {
    const CPR: &str = env!("CARGO_BIN_EXE_kaava-test-cpr");
    let srv = start_with_policy(HiddenPolicy::ALWAYS_HOLD, SCROLLBACK).await;
    let mut tab = Client::connect(srv.port, TOKEN).await;
    let id = tab.spawn_shell().await;
    tab.attach(id).await;
    tab.run_marker(id, "kaava-", "ready").await;
    tab.send(&ClientMsg::Pause { session_id: id }).await;
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    let answered = srv.manager.answered_bytes(id).unwrap();
    let (waits_before, _) = srv.manager.reply_waits(id).unwrap();
    ctl.input(id, &format!("& '{CPR}' --every-ms 200 --count 5; Write-Output ('kaava-' + 'done')\r")).await;
    // Watched without attaching: an attachment is a live client while it lasts, and a query the
    // helper sends then is left to it, unanswered (on a loaded machine a poll held across one made
    // this test fail with `cpr timeout`).
    let raw = || String::from_utf8_lossy(&srv.manager.raw_scrollback(id).unwrap()).into_owned();
    wait_until(&srv, "the helper to finish", || raw().contains("kaava-done")).await;
    let text = raw();
    assert!(!text.contains("cpr timeout"), "a reply timed out: {text}");
    let delays: Vec<u64> = text
        .split("cpr ")
        .skip(1)
        .filter_map(|rest| rest.split(" ms").next()?.parse().ok())
        .collect();
    let (waits, longest) = srv.manager.reply_waits(id).unwrap();
    println!("CPR answered after {delays:?} ms end to end; the supervisor's longest wait {longest:?}");
    assert_eq!(delays.len(), 5, "not five replies: {text}");
    assert!(waits - waits_before >= 5, "only {} replies answered as their output was delivered", waits - waits_before);
    assert!(longest < Duration::from_millis(100), "a reply waited {longest:?} in the supervisor (end to end {delays:?} ms)");
    let replies = srv.manager.answered_bytes(id).unwrap() - answered;
    assert!(replies >= 5 * "\x1b[1;1R".len() as u64, "the supervisor sent {replies} reply bytes");
    // Shown again: the tab writes nothing, and the shell got no stray reply as input.
    tab.send(&ClientMsg::Resume { session_id: id }).await;
    tab.run_marker(id, "kaava-", "after").await;
    let shown = tab.output(id);
    assert!(!shown.contains(";1R") && !shown.contains("R'"), "a reply reached the shell: {shown}");
}

/// The limitation the headless VT closes: modes set once at a session's start are gone from its
/// raw scrollback once it has wrapped, and a replay of it lost them. OpenConsole opens every
/// session with focus reports and win32-input-mode (`ESC[?1004h ESC[?9001h`); after more output
/// than the ring holds, an attach gets a snapshot that still sets both, drawn at the size the
/// session was last resized to (`attached.cols` / `rows`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attach_sends_a_snapshot_that_rebuilds_the_modes_after_the_ring_wrapped() {
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let id = c.spawn_shell().await;
    c.attach(id).await;
    c.run_marker(id, "kaava-", "ready").await;
    c.send(&ClientMsg::Detach { session_id: id }).await;
    let start = srv.manager.attach(id).unwrap();
    let raw_start = String::from_utf8_lossy(start.snapshot()).into_owned();
    assert!(raw_start.contains("\x1b[?1004h") && raw_start.contains("\x1b[?9001h"), "OpenConsole did not open with them: {raw_start:?}");
    srv.manager.detach(id, start.subscriber);
    // 2 MiB of output, twice the ring, then a resize.
    let mut ctl = Client::connect(srv.port, TOKEN).await;
    let raw_has = |needle: &str| {
        let a = srv.manager.attach(id).unwrap();
        let found = String::from_utf8_lossy(a.snapshot()).contains(needle);
        srv.manager.detach(id, a.subscriber);
        found
    };
    ctl.input(id, &format!("& '{FLOOD}' 32000; Write-Output ('kaava-' + 'flooded')\r")).await;
    wait_until(&srv, "the flood is over", || raw_has("kaava-flooded")).await;
    assert!(srv.manager.output_bytes(id).unwrap() > 2 * SCROLLBACK as u64);
    ctl.send(&ClientMsg::Resize { session_id: id, cols: 90, rows: 25 }).await;
    ctl.input(id, "Write-Output ('kaava-' + 'resized')\r").await;
    wait_until(&srv, "the shell answers after the resize", || raw_has("kaava-resized")).await;
    let wrapped = srv.manager.attach(id).unwrap();
    let raw = String::from_utf8_lossy(wrapped.snapshot()).into_owned();
    srv.manager.detach(id, wrapped.subscriber);
    assert!(!raw.contains("\x1b[?1004h"), "the raw scrollback still holds the session's first bytes");

    let mut b = Client::connect(srv.port, TOKEN).await;
    b.send(&ClientMsg::Attach { session_id: id }).await;
    let ServerMsg::Attached { cols, rows, catch_up, .. } = b.expect(|m| matches!(m, ServerMsg::Attached { .. })).await else { unreachable!() };
    assert_eq!((cols, rows, catch_up), (Some(90), Some(25), false), "not a snapshot at the session's size");
    let snapshot = match b.next().await {
        Frame::Output(sid, data) if sid == id => String::from_utf8(data).unwrap(),
        other => panic!("expected the snapshot right after Attached, got {other:?}"),
    };
    assert!(snapshot.contains("\x1b[?1004h") && snapshot.contains("\x1b[?9001h"), "the snapshot lost the modes");
    assert!(snapshot.contains("kaava-flood 0000031999") && snapshot.contains("kaava-resized"), "the snapshot lacks the latest output");
}

/// Through the real path (ConPTY, the reader, the coalescer, the backlog, the socket): a flood of
/// characters whose middle byte is 0x80 (… and ’, three bytes each), which ConPTY's reads cut
/// anywhere. Every frame the client gets holds whole characters only, so xterm.js 6.0.0's decoder
/// (which drops such a character split between two writes) loses none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_output_frame_ends_inside_a_character() {
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let id = c.spawn_shell().await;
    c.attach(id).await;
    c.run_marker(id, "kaava-", "ready").await;
    c.input(id, "1..20000 | % { [string]::new([char]0x2026, 97) + [char]0x2019 + $_ }; Write-Output ('kaava-' + 'done')\r").await;
    let (mut frames, mut split, mut chars) = (0, Vec::new(), 0usize);
    loop {
        match c.next().await {
            Frame::Output(sid, data) if sid == id => {
                frames += 1;
                match std::str::from_utf8(&data) {
                    Ok(text) => chars += text.matches('…').count(),
                    Err(e) if e.error_len().is_none() => split.push(data[data.len().saturating_sub(4)..].to_vec()),
                    Err(_) => {}
                }
                c.record(sid, &data);
                if String::from_utf8_lossy(c.raw(id)).contains("kaava-done") {
                    break;
                }
            }
            Frame::Msg(ServerMsg::Error { message }) => panic!("supervisor error: {message}"),
            Frame::Closed => panic!("closed"),
            _ => {}
        }
    }
    assert!(split.is_empty(), "{} of {frames} frames end inside a character, e.g. ...{:02x?}", split.len(), split.first());
    assert!(chars >= 20000 * 97, "only {chars} of {} … reached the client in {frames} frames", 20000 * 97);
}

/// No client can give a session a size it cannot hold (`session::session_size`). A `resize` or a
/// `spawn` of 65 535 x 65 535 is clamped to `MAX_COLS` x `MAX_ROWS`, for the engine and the console
/// alike: before the clamp, the engine's allocation failed, which aborts the supervisor and every
/// session in it. An empty size is refused with an error and changes nothing. The other session
/// carries on throughout.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_huge_size_is_clamped_an_empty_one_refused_and_every_session_lives_on() {
    let srv = start().await;
    let mut c = Client::connect(srv.port, TOKEN).await;
    let (other, big) = (c.spawn_shell().await, c.spawn_shell().await);
    c.attach(other).await;
    c.attach(big).await;
    c.run_marker(big, "kaava-", "ready").await;
    let console_size = "Write-Output ('kaava-' + [Console]::WindowWidth + 'x' + [Console]::WindowHeight)\r";

    c.send(&ClientMsg::Resize { session_id: big, cols: u16::MAX, rows: u16::MAX }).await;
    c.input(big, console_size).await;
    c.output_until(big, "kaava-1000x500").await;
    c.run_marker(other, "kaava-", "alive").await;
    // A snapshot is taken at the engine's size: the same.
    let mut d = Client::connect(srv.port, TOKEN).await;
    d.send(&ClientMsg::Attach { session_id: big }).await;
    let ServerMsg::Attached { cols, rows, .. } = d.expect(|m| matches!(m, ServerMsg::Attached { .. })).await else { unreachable!() };
    assert_eq!((cols, rows), (Some(1000), Some(500)), "the engine's size");

    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: u16::MAX, rows: u16::MAX, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    c.attach(session.session_id).await;
    c.input(session.session_id, console_size).await;
    c.output_until(session.session_id, "kaava-1000x500").await;

    for (cols, rows) in [(0, 30), (120, 0)] {
        c.send(&ClientMsg::Resize { session_id: big, cols, rows }).await;
        let ServerMsg::Error { message } = c.expect(|m| matches!(m, ServerMsg::Error { .. })).await else { unreachable!() };
        assert!(message.starts_with(&format!("bad size {cols}x{rows}")), "{message}");
        c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols, rows, profile: None, command: None }).await;
        let ServerMsg::Error { message } = c.expect(|m| matches!(m, ServerMsg::Error { .. })).await else { unreachable!() };
        assert!(message.starts_with(&format!("bad size {cols}x{rows}")), "{message}");
    }
    c.input(big, console_size).await;
    c.output_until(big, "kaava-1000x500").await;
    c.run_marker(other, "kaava-", "still-alive").await;
    assert!(srv.manager.is_alive(other) && srv.manager.is_alive(big));
    assert_eq!(srv.manager.list().len(), 3, "a session was spawned at an empty size");
}

/// The quota forecaster (its plan, Task 5): `usage` is listed only while its service runs, and its
/// three messages are served: a `usage` at once (and again on a second `watch_usage`), a setting
/// out of range refused as an error with the connection kept, the status-line line.
#[tokio::test]
async fn the_usage_messages_are_served_while_the_usage_service_runs() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("claude").join("projects")).unwrap();
    let manager = SessionManager::new(SCROLLBACK);
    manager.start_usage(kaava_supervisor::usage::service::Config::system(Some(dir.path().join("claude")), Some(dir.path().join("statusline")), None));
    let srv = start_with_manager(TOKEN, ServerConfig::default(), manager).await;
    let mut c = Client::connect_raw(srv.port).await;
    c.send(&ClientMsg::Hello { token: TOKEN.into(), role: None }).await;
    let ServerMsg::Welcome { features, .. } = c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await else { unreachable!() };
    assert_eq!(features.last().map(String::as_str), Some(kaava_ipc::FEATURE_USAGE), "appended after the last entry: {features:?}");
    c.send(&ClientMsg::WatchUsage).await;
    let ServerMsg::Usage { usage } = c.expect(|m| matches!(m, ServerMsg::Usage { .. })).await else { unreachable!() };
    assert_eq!((usage.five_hour.level_tokens, usage.exact.on), (0, false), "nothing on this PC yet");
    c.send(&ClientMsg::WatchUsage).await;
    c.expect(|m| matches!(m, ServerMsg::Usage { .. })).await;
    c.send(&ClientMsg::SetUsageSetting { key: "warn_pct".into(), value: "250".into() }).await;
    // A usage update paced after the second watch may still be on its way: skip it, not the error.
    let ServerMsg::Error { message } = c.expect(|m| matches!(m, ServerMsg::Error { .. })).await else { unreachable!() };
    assert!(message.contains("warn_pct"), "{message}");
    c.send(&ClientMsg::SetUsageSetting { key: "warn_minutes_soon".into(), value: "45".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::Usage { usage } if usage.settings.warn_minutes_soon == 45)).await;
    c.send(&ClientMsg::StatuslineSnippet).await;
    let ServerMsg::StatuslineSnippet { snippet } = c.expect(|m| matches!(m, ServerMsg::StatuslineSnippet { .. })).await else { unreachable!() };
    assert!(snippet.installed_path.ends_with("kaava-statusline.exe"), "{snippet:?}");
    assert!(!snippet.installed_path.contains('\\'), "forward slashes, as Claude's shell takes them");
    srv.manager.usage().unwrap().stop();
}
