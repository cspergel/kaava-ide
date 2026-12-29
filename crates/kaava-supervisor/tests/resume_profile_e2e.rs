//! Resume with a launch profile that names the agent's folder (`CODEX_HOME`, `CLAUDE_CONFIG_DIR`; found
//! 2026-12-29): the conversation is looked for where the tab ran, not only in the usual folder, by a
//! tab's Resume, by `resume_in` (the project's default profile) and by the picker's list. With the fake
//! Codex (no real one runs) and scratch folders.
//!
//! One test: it sets the supervisor's own environment before anything else runs in this binary.
mod common;

use std::{sync::Arc, time::Duration};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, LinkState, Profile, ProfileVar, ResumeMode, ServerMsg};
use kaava_supervisor::{
    agents::claude::folder,
    server::{ServerConfig, serve_with},
    session::SessionManager,
    state::Store,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-codex");
const TOKEN: &str = "secret";

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_is_resumed_from_the_folder_its_profile_names() {
    let dir = tempfile::tempdir().unwrap();
    let at = |n: &str| dir.path().join(n);
    let (home, claude, bin, work) = (at("codex-work"), at("claude-work"), at("bin"), at("work"));
    for d in [&home, &claude, &bin, &work, &at("state")] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fake = bin.join("codex.exe");
    std::fs::copy(FAKE, &fake).unwrap();
    std::fs::write(format!("{}.codex-home", fake.display()), home.to_string_lossy().as_bytes()).unwrap();
    // SAFETY: the only test in this binary, and nothing else runs yet.
    unsafe {
        // The user's own folders are never read.
        std::env::set_var("KAAVA_TEST", "1");
        std::env::set_var("KAAVA_CODEX_PATH", &fake);
        std::env::remove_var("KAAVA_CODEX_HOME");
        std::env::remove_var("KAAVA_CLAUDE_CONFIG_DIR");
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let store = Arc::new(Store::open(&at("state")).unwrap());
    let manager = Arc::new(SessionManager::new(1 << 20).with_store(store).unwrap());
    let _server = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect(port, TOKEN).await;
    c.send(&ClientMsg::WatchLinks).await;
    let cwd = work.to_string_lossy().into_owned();

    let set = vec![ProfileVar::plain("CODEX_HOME", &home.to_string_lossy()), ProfileVar::plain("CLAUDE_CONFIG_DIR", &claude.to_string_lossy())];
    c.send(&ClientMsg::ProfileSave { profile: Profile { id: String::new(), name: "Work".into(), agent: "codex".into(), set, unset: vec![], used_by: 0, overridden: vec![], shell: None } }).await;
    let ServerMsg::ProfileSaved { id: profile } = c.expect(|m| matches!(m, ServerMsg::ProfileSaved { .. } | ServerMsg::ProfileRefused { .. })).await else { panic!("the profile was refused") };

    c.send(&ClientMsg::SpawnAgent { agent: "codex".into(), cwd: Some(cwd.clone()), cols: 100, rows: 30, profile: Some(profile.clone()), text: None, model: None }).await;
    let ServerMsg::Spawned { session: tab } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::Error { .. })).await else { panic!("not started") };
    let a = tab.session_id;
    c.attach(a).await;
    c.output_until(a, "fake-codex ready ").await;
    c.send(&ClientMsg::Input { session_id: a, data: "prompt fix the lint\r".into() }).await;
    let conv = loop {
        match tokio::time::timeout(Duration::from_secs(20), c.next()).await.expect("linked") {
            Frame::Msg(ServerMsg::Link { session_id, link }) if session_id == a && link.state == LinkState::Linked => break link.conversation_id.unwrap(),
            Frame::Output(sid, data) => c.record(sid, &data),
            _ => {}
        }
    };
    c.send(&ClientMsg::Input { session_id: a, data: "exit\r".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == a)).await;

    // The tab's own profile.
    c.send(&ClientMsg::ResumeCheck { session_id: a }).await;
    let m = c.expect(|m| matches!(m, ServerMsg::ResumeRefused { .. } | ServerMsg::ResumeReady { .. })).await;
    assert!(matches!(m, ServerMsg::ResumeReady { .. }), "{m:?}");
    c.send(&ClientMsg::ResumeAgent { session_id: a, mode: ResumeMode::Resume, folder: None, profile: None, conversation: None }).await;
    let m = c.expect(|m| matches!(m, ServerMsg::Resumed { .. } | ServerMsg::ResumeRefused { .. } | ServerMsg::Error { .. })).await;
    let ServerMsg::Resumed { session: b, .. } = m else { panic!("{m:?}") };
    c.attach(b.session_id).await;
    c.output_until(b.session_id, &format!("fake-codex argv: [\"resume\", \"{conv}\"]")).await;
    c.send(&ClientMsg::Input { session_id: b.session_id, data: "exit\r".into() }).await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == b.session_id)).await;

    // With no tab: the project's default. None yet: not in the usual folder.
    let resume_in = ClientMsg::ResumeIn { cwd: cwd.clone(), conversation: conv.clone(), mode: ResumeMode::Resume, cols: 100, rows: 30, agent: Some("codex".into()) };
    let list = |m: Arc<SessionManager>, cwd: String| tokio::task::spawn_blocking(move || m.conversations(&cwd).len());
    let said = "0e0f8a52-3f5c-4a7e-9d55-6b1f0a3c2d11";
    let records = claude.join("projects").join(folder::encode(&cwd));
    std::fs::create_dir_all(&records).unwrap();
    let rec = serde_json::json!({ "type": "user", "sessionId": said, "timestamp": "2026-12-29T01:00:00.000Z", "isSidechain": false, "cwd": cwd, "message": { "role": "user", "content": "hello" } });
    std::fs::write(records.join(format!("{said}.jsonl")), format!("{rec}\n")).unwrap();
    c.send(&resume_in).await;
    let m = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::ResumeRefused { .. } | ServerMsg::Error { .. })).await;
    assert!(matches!(m, ServerMsg::ResumeRefused { .. }), "{m:?}");
    assert_eq!(list(Arc::clone(&manager), cwd.clone()).await.unwrap(), 0);
    c.send(&ClientMsg::ProjectProfile { project: cwd.clone(), profile_id: Some(profile) }).await;
    c.expect(|m| matches!(m, ServerMsg::Profiles { .. })).await;
    c.send(&resume_in).await;
    let m = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::ResumeRefused { .. } | ServerMsg::Error { .. })).await;
    assert!(matches!(m, ServerMsg::Spawned { .. }), "{m:?}");
    assert_eq!(list(Arc::clone(&manager), cwd).await.unwrap(), 1);
    manager.kill_all();
}
