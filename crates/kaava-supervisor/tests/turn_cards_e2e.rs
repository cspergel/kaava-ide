//! The result card of a tab's own agent (`kaava_ipc::cards::FEATURE_TURN_CARDS`), end to end: an in-process
//! supervisor and the three stand-ins (no real agent runs), each writing its records as the real one does.
//! After each turn its card, in the last one's place; and all of them for a desktop that comes later.
//!
//! One test: it sets the supervisor's own environment before anything else runs in this binary.
mod common;

use std::{sync::Arc, time::Duration};

use common::{Client, Frame};
use kaava_ipc::{
    CheckState, ClientMsg, ServerMsg, SessionId,
    cards::{Badge, FEATURE_TURN_CARDS, ResultCard, Why},
};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use serde_json::json;
use tokio::{net::TcpListener, sync::Notify};

const TOKEN: &str = "secret";

/// Tab `id`'s next own card that is not of the turn `not`.
async fn card(c: &mut Client, id: SessionId, not: Option<&str>) -> ResultCard {
    let ServerMsg::Card(r) = c.expect(|m| matches!(m, ServerMsg::Card(r) if r.session_id == id && r.agent.is_empty() && (not.is_none() || r.report.as_deref() != not))).await else { unreachable!() };
    *r
}

/// No card of a tab's own comes for a while.
async fn quiet(c: &mut Client) {
    let end = tokio::time::Instant::now() + Duration::from_millis(700);
    while let Ok(f) = tokio::time::timeout_at(end, c.next()).await {
        assert!(!matches!(&f, Frame::Msg(ServerMsg::Card(_))), "{f:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn each_agents_own_turn_gets_its_card_and_the_next_replaces_it() {
    let dir = tempfile::tempdir().unwrap();
    let (homes, bin, work) = (dir.path().join("homes"), dir.path().join("bin"), dir.path().join("work"));
    for d in [&homes.join("projects"), &homes.join("sessions"), &bin, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    let turns = dir.path().join("turns.json");
    // As long as a real one takes at the least: a shorter one is never seen to work.
    let play = json!([
        { "when": "Fix it", "do": [{ "wait": 1500 }, { "edit": "a.rs", "text": "a\nb\n" }, { "ran": "cargo test", "out": "fine" }, { "said": "Fixed it." }] },
        { "when": "And this", "do": [{ "wait": 1500 }, { "edit": "b.rs", "text": "c\n" }, { "ran": "cargo test", "out": "Exit code 101", "failed": true }, { "said": "That works too." }] },
        { "when": "Explain", "do": [{ "wait": 1500 }, { "said": "It adds." }] },
    ]);
    std::fs::write(&turns, play.to_string()).unwrap();
    let fake = |from: &str, name: &str, sidecar: &str| {
        let exe = bin.join(name);
        std::fs::copy(from, &exe).unwrap();
        std::fs::write(format!("{}.{sidecar}", exe.display()), homes.to_string_lossy().as_bytes()).unwrap();
        std::fs::write(format!("{}.turns", exe.display()), turns.to_string_lossy().as_bytes()).unwrap();
        exe
    };
    let claude = fake(env!("CARGO_BIN_EXE_kaava-test-fake-claude"), "claude.exe", "claude-dir");
    let codex = fake(env!("CARGO_BIN_EXE_kaava-test-fake-codex"), "codex.exe", "codex-home");
    let grok = fake(env!("CARGO_BIN_EXE_kaava-test-fake-grok"), "grok.exe", "grok-home");
    // SAFETY: the only test in this binary, and nothing else runs yet.
    unsafe {
        for (exe, home, path) in [("KAAVA_CLAUDE_PATH", "KAAVA_CLAUDE_CONFIG_DIR", &claude), ("KAAVA_CODEX_PATH", "KAAVA_CODEX_HOME", &codex), ("KAAVA_GROK_PATH", "KAAVA_GROK_HOME", &grok)] {
            std::env::set_var(exe, path);
            std::env::set_var(home, &homes);
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(SessionManager::new(1 << 20));
    let _server = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect_raw(port).await;
    c.send(&ClientMsg::Hello { token: TOKEN.into(), role: None }).await;
    let ServerMsg::Welcome { features, .. } = c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await else { unreachable!() };
    assert!(features.iter().any(|f| f == FEATURE_TURN_CARDS), "{features:?}");
    // Told of cards alone.
    let mut desk = Client::connect(port, TOKEN).await;
    desk.send(&ClientMsg::WatchCards).await;

    let mut tabs = Vec::new();
    for agent in ["claude", "codex", "grok"] {
        let own = work.join(agent);
        std::fs::create_dir(&own).unwrap();
        c.send(&ClientMsg::SpawnAgent { agent: agent.into(), cwd: Some(own.to_string_lossy().into_owned()), cols: 160, rows: 30, profile: None, text: None, model: None }).await;
        let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
        let id = session.session_id;
        c.attach(id).await;
        c.output_until(id, &format!("fake-{agent} ready")).await;
        tabs.push(id);
    }
    let names = |r: &ResultCard| r.files.iter().map(|f| f.path.rsplit(['\\', '/']).next().unwrap().to_owned()).collect::<Vec<_>>();
    for id in &tabs[..2] {
        c.input(*id, "\x1b[200~Fix it\x1b[201~\r").await;
        let r = card(&mut desk, *id, None).await;
        // These files are in the temporary folder, so scratch: no badge (each badge: `agents::cards`' own tests).
        assert_eq!((r.badge, &r.why, r.report.as_deref(), r.failed, r.name.as_str()), (Badge::None, &Why::OnlyNotes, Some("Fixed it."), false, ""));
        assert_eq!((r.checks[0].command.as_str(), r.checks[0].state), ("cargo test", CheckState::Passed));
        assert_eq!((names(&r), r.added, r.tests_n, r.tests_failed), (vec!["a.rs".to_owned()], 2, 1, 0));
        assert!(r.started_at > 0 && r.finished_at >= r.started_at);
        let first = r.finished_at;

        c.input(*id, "\x1b[200~And this\x1b[201~\r").await;
        let r = card(&mut desk, *id, Some("Fixed it.")).await;
        assert_eq!((r.badge, &r.why, r.report.as_deref()), (Badge::Contradicted, &Why::LastFailed { said: false }, Some("That works too.")));
        assert_eq!((names(&r), r.tests_n, r.tests_failed), (vec!["b.rs".to_owned()], 1, 1), "none of the first's");
        assert!(r.started_at >= first);

        c.input(*id, "\x1b[200~Explain\x1b[201~\r").await;
        let r = card(&mut desk, *id, Some("That works too.")).await;
        assert_eq!((r.badge, &r.why, r.report.as_deref(), r.files_n, r.checks.len()), (Badge::None, &Why::NoChanges, Some("It adds."), 0, 0));
    }

    let id = tabs[2];
    for (line, done) in [("busy", ""), ("prompt fix the lint", "fake-grok prompt"), ("edit src/a.rs", "fake-grok edit"), ("tool cargo test", "fake-grok tool")] {
        c.input(id, &format!("{line}\r")).await;
        c.output_until(id, done).await;
    }
    quiet(&mut desk).await;
    c.input(id, "answer All tests pass.\r").await;
    let r = card(&mut desk, id, None).await;
    assert_eq!((r.badge, &r.why, r.report.as_deref()), (Badge::Unverified, &Why::Unclear, Some("All tests pass.")), "its records give no outcome");
    assert_eq!((names(&r), r.checks[0].state, r.tests_failed), (vec!["a.rs".to_owned()], CheckState::Finished, 0));
    for line in ["busy", "prompt explain", "answer It adds."] {
        c.input(id, &format!("{line}\r")).await;
        tokio::time::sleep(Duration::from_millis(1000)).await;
    }
    let r = card(&mut desk, id, Some("All tests pass.")).await;
    assert_eq!((r.badge, r.report.as_deref(), r.files_n, r.checks.len()), (Badge::None, Some("It adds."), 0, 0));

    let mut late = Client::connect(port, TOKEN).await;
    late.send(&ClientMsg::WatchCards).await;
    for id in tabs {
        assert_eq!(card(&mut late, id, None).await.report.as_deref(), Some("It adds."), "the last turn's, at once");
    }
}
