//! The bridge's role (docs/plans/2026-11-27-phone-companion.md, §2.9; gate PH8), through a real
//! supervisor connection: every `ClientMsg` variant (`kaava-ipc/fixtures/bridge_allow.json`, held
//! to the enum by `kaava-ipc/tests/bridge_contract.rs`) sent under `role: "bridge"`. Only §2.9's
//! subset is taken; everything else is answered `error` "not allowed for this role" and nothing
//! happens: no session started, killed, typed into or attached, no setting written, no shutdown.
//! Then the role's own rules on the actions (one recipient, `hold`, no leading `/ ! #`, `seen_to`,
//! the desktop's tabs only), and a connection without the role unchanged.
mod common;

use std::sync::Arc;

use common::{Client, Frame, T};
use kaava_ipc::{ClientMsg, NOT_ALLOWED_FOR_ROLE, Program, Role, Rule, ServerMsg, SessionId};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use serde_json::Value;
use tokio::{net::TcpListener, sync::Notify};

const TOKEN: &str = "secret";

struct Server {
    port: u16,
    manager: Arc<SessionManager>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.manager.kill_all();
    }
}

async fn start() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(SessionManager::new(1 << 20));
    tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    Server { port, manager }
}

async fn bridge(port: u16) -> Client {
    let mut c = Client::connect_raw(port).await;
    c.send(&ClientMsg::Hello { token: TOKEN.into(), role: Some(Role::Bridge) }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { features, .. }) => {
            assert!(features.iter().any(|f| f == kaava_ipc::FEATURE_BRIDGE_ROLE), "{features:?}");
            assert!(features.iter().any(|f| f == kaava_ipc::FEATURE_REMOTE_LINK), "{features:?}");
        }
        other => panic!("expected welcome, got {other:?}"),
    }
    c
}

/// Sends `m`, then a sentinel answered at once in order (`touched_files` of `mark`); returns the
/// `error` texts that came before the sentinel's answer, the other messages, and whether an output frame did.
async fn send_and_settle(c: &mut Client, m: &Value, mark: SessionId) -> (Vec<String>, Vec<ServerMsg>, bool) {
    c.send_raw(tokio_tungstenite::tungstenite::Message::Text(m.to_string().into())).await;
    c.send(&ClientMsg::TouchedFiles { session_id: mark }).await;
    let (mut errors, mut others, mut output) = (Vec::new(), Vec::new(), false);
    let deadline = tokio::time::Instant::now() + T;
    loop {
        match tokio::time::timeout_at(deadline, c.next()).await.expect("no sentinel answer in time") {
            Frame::Msg(ServerMsg::TouchedFiles { session_id, .. }) if session_id == mark => return (errors, others, output),
            Frame::Msg(ServerMsg::Error { message }) => errors.push(message),
            Frame::Msg(m) => others.push(m),
            Frame::Output(..) => output = true,
            Frame::Closed => panic!("the supervisor closed the bridge's connection after {m}"),
        }
    }
}

fn allow_list() -> Vec<(Value, Rule)> {
    let raw: Value = serde_json::from_str(include_str!("../../kaava-ipc/fixtures/bridge_allow.json")).unwrap();
    raw["messages"].as_array().unwrap().iter().map(|e| (e["json"].clone(), serde_json::from_value(e["rule"].clone()).unwrap())).collect()
}

/// The fixture's message aimed at session `id` (working in `folder`), and its actions in the form
/// the role takes (their refusals have tests of their own below).
fn aimed(mut m: Value, id: SessionId, folder: &str) -> Value {
    if m.get("session_id").is_some() {
        m["session_id"] = id.into();
    }
    match m["type"].as_str().unwrap() {
        "review_approve" => m["seen_to"] = 1.into(),
        "compose" => {
            m["to"] = serde_json::json!([id]);
            m["hold"] = true.into();
            m["text"] = "a plain message".into();
        }
        "load_state" => m["client"] = "desktop".into(),
        // The Build Map's summary: a plan only for a folder a session works in.
        "watch_plan" | "unwatch_plan" => m["path"] = folder.into(),
        // Start from phone: as the bridge sends them, with its device (refused here by the setting,
        // off without a state database: nothing starts).
        "start_session" | "resume_session" => m["device"] = serde_json::json!({ "id": "plaintext-test", "name": "Test phone" }),
        // Web Push (Task 10): as the bridge sends it, with its device (no state database here: the
        // supervisor answers it can't, but the role took it).
        "phone_push" => m["device"] = serde_json::json!({ "id": "plaintext-test", "name": "Test phone" }),
        _ => {}
    }
    m
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_plans_subset_is_taken_from_the_bridge_and_a_refusal_does_nothing() {
    let s = start().await;
    let mut pc = Client::connect(s.port, TOKEN).await;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().to_string_lossy().into_owned();
    let id = shell_in(&mut pc, &folder).await;
    let mut b = bridge(s.port).await;
    let list = allow_list();
    assert_eq!(list.len(), 198, "the fixture holds every variant (bridge_contract.rs)");
    let (mut taken, mut refused) = (0, 0);
    for (k, (m, rule)) in list.into_iter().enumerate() {
        let m = aimed(m, id, &folder);
        let (errors, _, output) = send_and_settle(&mut b, &m, 10_000 + k as SessionId).await;
        if m["type"] == "watch_missions" {
            assert_eq!(errors, [format!("{NOT_ALLOWED_FOR_ROLE}: off")], "missions while Remote is off");
            continue;
        }
        let role_refused = errors.iter().filter(|e| e.starts_with(NOT_ALLOWED_FOR_ROLE)).count();
        assert!(!output, "{m}: an output frame reached the bridge");
        match rule {
            Rule::Refused => {
                assert_eq!(errors, [NOT_ALLOWED_FOR_ROLE], "{m}: refused, with that error alone");
                refused += 1;
            }
            Rule::Read | Rule::Act | Rule::Own | Rule::Drive => {
                assert_eq!(role_refused, 0, "{m}: taken ({errors:?})");
                taken += 1;
            }
        }
    }
    // The playbook and run messages (the controller plan, M2.2): ten more, every one refused.
    // A project folder's planning files (planning presets for an existing project): one more, refused;
    // the conversation picker's two (the resume-ux lane): refused too; and Studio's Describe reader
    // (`playbook_reply`, M2.5): one more, refused.
    // A project's model and effort and the approved settings write: four more, every one refused.
    // Pairing and the device list (Task 6): six more, every one refused (the desktop's alone).
    // The Build Map's summary (Task 8): `watch_plan` and `unwatch_plan` taken, read-only.
    // Team Builder's Describe reader (`team_reply`): one more, refused.
    // Web Push (Task 10): `phone_push` taken (the role's own, with its device), Send test refused.
    // A team's agent files ("Decided 2026-11-28"): three more, every one refused (an approval is the PC's).
    // The Windows notification's status and shortcut (Task 9, "Decided 2026-11-28"): two more, refused.
    // The Chief of Staff (its plan, §5): six more, every one refused by default.
    // Smart mode (its Part S): `spawn_facts`, refused.
    // Agent teams (the controller plan, M3.1): `watch_agent_teams` and `unwatch_agent_teams`, refused.
    // The Spy's batched states (SM1): `watch_spy_batched`, refused (the bridge watches as `watch_spy`).
    // Change requests and mockups (their plan, §5): six more (the inbox, image reads, Capture),
    // every one refused. Shell profiles' suggestions (the PC's Windows Terminal settings): refused.
    // ACP agents (the ACP plan, §4): twelve more, every one refused until Task X8.
    // New project's `project_create` (a folder and `git init` on the PC): refused.
    // Run plan…'s `plan_find` (a PC folder's plan files): refused.
    // The hook feed: `watch_hooks` read, its four others refused. Missions: four, and `request`:
    // refused. Kaava Remote: `remote_input` and its others taken (and answered
    // `off`: the setting is off here), but `watch_missions`, refused by the switch itself, and the
    // desktop's own `workspace`, refused.
    // `spawn_review` (a reviewer started on the PC): refused.
    // A task in its own copy: four, every one refused.
    // Tasks on a phone: `task_see` and `task_give` taken, the desktop's own `task_taken` refused.
    // A critique or a discussion: `duo_start` and `duo_stop` taken, the desktop's own `duo_taken` refused.
    // A picture for a message (`photo_put`): taken.
    assert_eq!((taken, refused), (50, 147));
    // Nothing a refusal named happened: the one session is still there, alive, not renamed by a
    // second spawn; the supervisor still answers (no shutdown), and the PC's client is unchanged.
    pc.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = pc.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    let seen: Vec<_> = sessions.iter().map(|i| (i.session_id, i.alive, i.program)).collect();
    assert_eq!(seen, [(id, true, Program::Shell)]);
}

async fn shell_in(pc: &mut Client, folder: &str) -> SessionId {
    pc.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(folder.into()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = pc.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    session.session_id
}

/// Kaava Remote's typing (docs/design/phone-remote), into a real shell through the bridge's role:
/// off, nothing is typed and the bridge can't turn it on; on, a line runs once however often its id
/// comes; a wrong guard types nothing; plain `input` is refused either way.
#[tokio::test(flavor = "multi_thread")]
async fn the_bridge_types_only_through_remote_input_and_only_while_it_is_on() {
    async fn ask(b: &mut Client, id: SessionId, req: &str, text: &str, guard: Value) -> Value {
        let m = serde_json::json!({ "type": "remote_input", "session_id": id, "id": req, "items": [{ "kind": "paste", "text": text, "enter": true }], "guard": guard });
        let (errors, others, _) = send_and_settle(b, &m, 20_000).await;
        assert!(errors.is_empty(), "{errors:?}");
        let mut got: Vec<Value> = others.iter().map(|m| serde_json::to_value(m).unwrap()).filter(|m| m["type"].as_str().unwrap().starts_with("remote_input")).collect();
        assert_eq!(got.len(), 1, "one answer: {got:?}");
        got.remove(0)
    }
    let s = start().await;
    let mut pc = Client::connect(s.port, TOKEN).await;
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let id = shell_in(&mut pc, &work.to_string_lossy()).await;
    pc.attach(id).await;
    pc.output_until(id, "work>").await;
    let mut b = bridge(s.port).await;
    let refused = |req: &str, why: &str| serde_json::json!({ "type": "remote_input_refused", "id": req, "reason": why });

    let run = "Add-Content ran.txt one";
    let not_asking = serde_json::json!({ "not_asking": true });
    assert_eq!(ask(&mut b, id, "r1", run, not_asking.clone()).await, refused("r1", "off"));
    let set = serde_json::json!({ "type": "set_setting", "key": "phone_remote", "value": "on" });
    assert_eq!(send_and_settle(&mut b, &set, 20_001).await.0, [NOT_ALLOWED_FOR_ROLE]);
    assert_eq!(ask(&mut b, id, "r1", run, not_asking.clone()).await, refused("r1", "off"), "the bridge turned it on");

    s.manager.set_phone_remote(true);
    let input = serde_json::json!({ "type": "input", "session_id": id, "data": "Add-Content ran.txt input\r" });
    assert_eq!(send_and_settle(&mut b, &input, 20_002).await.0, [NOT_ALLOWED_FOR_ROLE]);
    assert_eq!(ask(&mut b, id, "r2", run, serde_json::json!({ "rows": [{ "row": 0, "text": "never on this screen" }] })).await, refused("r2", "changed"));
    let ok = serde_json::json!({ "type": "remote_input_ok", "id": "r3" });
    assert_eq!(ask(&mut b, id, "r3", run, not_asking.clone()).await, ok);
    assert_eq!(ask(&mut b, id, "r3", run, not_asking.clone()).await, ok, "the same id again");
    ask(&mut b, id, "r4", "echo all-done", not_asking).await;
    pc.output_until(id, "all-done\r\n").await;
    let ran = std::fs::read_to_string(work.join("ran.txt")).unwrap();
    assert_eq!(ran.lines().collect::<Vec<_>>(), ["one"], "exactly the one line that was allowed, once");
}

/// The Build Map's summary (Task 8): the role watches a plan only for a folder some session works
/// in, as Windows compares paths; any other folder is refused, named, and nothing is watched.
#[tokio::test(flavor = "multi_thread")]
async fn the_role_watches_a_plan_only_for_a_sessions_folder() {
    let s = start().await;
    let mut pc = Client::connect(s.port, TOKEN).await;
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("App");
    std::fs::create_dir_all(app.join("docs")).unwrap();
    let folder = app.to_string_lossy().into_owned();
    shell_in(&mut pc, &folder).await;
    let mut b = bridge(s.port).await;
    let watch = |p: &str| serde_json::to_value(ClientMsg::WatchPlan { path: p.into() }).unwrap();
    let others = [dir.path().to_string_lossy().into_owned(), app.join("docs").to_string_lossy().into_owned(), format!("{folder}s"), String::new()];
    for (k, other) in others.iter().enumerate() {
        let (errors, got, _) = send_and_settle(&mut b, &watch(other), 30_000 + k as SessionId).await;
        assert_eq!(errors, [format!("{NOT_ALLOWED_FOR_ROLE}: folder")], "{other:?}");
        assert!(!got.iter().any(|m| matches!(m, ServerMsg::Plan { .. })), "{other:?}: {got:?}");
    }
    // The boundary: the same folder in another case, with a trailing separator, is taken.
    for (k, same) in [folder.clone(), format!("{}\\", folder.to_uppercase())].iter().enumerate() {
        let (errors, _, _) = send_and_settle(&mut b, &watch(same), 30_100 + k as SessionId).await;
        assert!(errors.iter().all(|e| !e.starts_with(NOT_ALLOWED_FOR_ROLE)), "{same}: {errors:?}");
    }
    // An ordinary client watches any folder, as before.
    let (errors, _, _) = send_and_settle(&mut pc, &watch(&others[0]), 30_200).await;
    assert!(errors.is_empty(), "{errors:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_roles_rules_on_the_actions_refuse_and_name_what_the_pc_alone_may_do() {
    let s = start().await;
    let mut pc = Client::connect(s.port, TOKEN).await;
    let (a, z) = (pc.spawn_shell().await, pc.spawn_shell().await);
    let mut b = bridge(s.port).await;
    let compose = |to: Vec<SessionId>, text: &str, hold: bool| serde_json::to_value(ClientMsg::Compose { id: "phone-1".into(), to, text: text.into(), hold }).unwrap();
    let refused = [
        (compose(vec![a, z], "hi", true), "one_recipient"),
        (compose(vec![], "hi", true), "one_recipient"),
        (compose(vec![a], "hi", false), "must_hold"),
        (compose(vec![a], "/clear", true), "command"),
        (compose(vec![a], "!dir", true), "command"),
        (compose(vec![a], " #note", true), "command"),
        (serde_json::to_value(ClientMsg::ReviewApprove { session_id: a, seen_to: None }).unwrap(), "seen_to"),
        (serde_json::to_value(ClientMsg::LoadState { client: "native".into() }).unwrap(), "desktop"),
    ];
    for (k, (m, why)) in refused.into_iter().enumerate() {
        let (errors, _, _) = send_and_settle(&mut b, &m, 20_000 + k as SessionId).await;
        assert_eq!(errors, [format!("{NOT_ALLOWED_FOR_ROLE}: {why}")], "{m}");
    }
    // The boundary: one recipient, held, a `/` that isn't first: taken by the role, then the
    // composer's own checks answer (a shell is never a recipient: its receipt says so).
    let (errors, others, _) = send_and_settle(&mut b, &compose(vec![a], "see a/b and #3!", true), 20_100).await;
    assert!(errors.iter().all(|e| !e.starts_with(NOT_ALLOWED_FOR_ROLE)), "{errors:?}");
    assert!(others.iter().any(|m| matches!(m, ServerMsg::Receipt { session_id, .. } if *session_id == a)), "{others:?}");
    // Not the bridge: the same messages are as before (a v1 client sends Send now freely).
    let (errors, _, _) = send_and_settle(&mut pc, &compose(vec![a, z], "/clear", false), 20_200).await;
    assert!(errors.iter().all(|e| !e.starts_with(NOT_ALLOWED_FOR_ROLE)), "{errors:?}");
    let (errors, _, _) = send_and_settle(&mut pc, &serde_json::to_value(ClientMsg::Kill { session_id: z }).unwrap(), 20_201).await;
    assert!(errors.is_empty(), "{errors:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_role_needs_the_token_as_any_client_does() {
    let s = start().await;
    let mut c = Client::connect_raw(s.port).await;
    c.send(&ClientMsg::Hello { token: "nope".into(), role: Some(Role::Bridge) }).await;
    assert_eq!(c.expect_error().await, "unauthorized");
    // A role this build doesn't know is no hello at all.
    let mut c = Client::connect_raw(s.port).await;
    c.send_raw(tokio_tungstenite::tungstenite::Message::Text(format!(r#"{{"type":"hello","token":"{TOKEN}","role":"admin"}}"#).into())).await;
    assert_eq!(c.expect_error().await, "unauthorized");
}
