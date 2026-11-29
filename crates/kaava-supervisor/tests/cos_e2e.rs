//! The Chief of Staff's messages through a real supervisor (docs/plans/2026-11-28-chief-of-staff-teams.md,
//! §5): `welcome` lists `cos` with a state database; `watch_cos` sends the folder at once and a
//! report line appended after; `set_cos_folder` moves it and keeps the level; `offer_dismiss`
//! hides an offer; `plan` carries the frontier; `questions_reply` of a tab that is no Claude tab is
//! "none yet". CS2: the project's files are the same bytes after the run. No real Claude runs.
mod common;

use std::sync::Arc;

use common::Client;
use kaava_ipc::{
    ClientMsg, FEATURE_COS, Program, ServerMsg,
    cos::{CosState, Leeway},
};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
    state::Store,
};
use tokio::{net::TcpListener, sync::Notify};

const TOKEN: &str = "secret";

fn write(root: &std::path::Path, rel: &str, text: &str) {
    let p = root.join(rel.replace('/', "\\"));
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

async fn next_cos(c: &mut Client, pred: impl Fn(&CosState) -> bool) -> CosState {
    loop {
        let ServerMsg::Cos { cos } = c.expect(|m| matches!(m, ServerMsg::Cos { .. })).await else { unreachable!() };
        if pred(&cos) {
            return *cos;
        }
    }
}

fn hash(root: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    fn walk(d: &std::path::Path, root: &std::path::Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else {
                out.push((p.strip_prefix(root).unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap()));
            }
        }
    }
    walk(root, root, &mut out);
    out.sort();
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn the_chief_of_staff_messages_through_a_supervisor() {
    let dir = tempfile::tempdir().unwrap();
    let (project, state) = (dir.path().join("proj"), dir.path().join("state"));
    std::fs::create_dir_all(&state).unwrap();
    write(&project, "docs/BUILD-PLAN.md", include_str!("../../kaava-ipc/fixtures/plan_v2_sample.md"));
    write(&project, "docs/cos/offline-reading/spec.md", "# Spec\n");
    let report = project.join("docs").join("cos").join("offline-reading").join("reports").join("kaava-supervisor-lead.jsonl");
    write(&project, "docs/cos/offline-reading/reports/kaava-supervisor-lead.jsonl", "{\"kind\":\"started\",\"ticket\":\"T02\",\"running\":1,\"outcome\":\"MARKER-7f3a-goal-words\"}\n");
    write(&project, "docs/cos/log/retros/2026-11-28-a.md", "```kaava-offer\n{\"id\": \"R3\", \"kind\": \"convention\", \"text\": \"a lint rule\"}\n```\n");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let store = Arc::new(Store::open(&state).unwrap());
    let manager = Arc::new(SessionManager::new(1 << 20).with_store(Arc::clone(&store)).unwrap());
    let _server = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect_raw(port).await;
    c.send(&ClientMsg::Hello { token: TOKEN.into(), role: None }).await;
    let ServerMsg::Welcome { features, .. } = c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await else { unreachable!() };
    assert!(features.iter().any(|f| f == FEATURE_COS), "{features:?}");
    let path = project.to_string_lossy().into_owned();
    let before = hash(&project);

    // The plan's frontier, computed by the supervisor.
    c.send(&ClientMsg::WatchPlan { path: path.clone() }).await;
    let ServerMsg::Plan { frontier, .. } = c.expect(|m| matches!(m, ServerMsg::Plan { .. })).await else { unreachable!() };
    let f = frontier.expect("a frontier");
    assert_eq!((f.ready.as_slice(), f.cycles.len()), (&["T03".to_owned()][..], 1));

    // The folder at the watch; a line appended, seen.
    c.send(&ClientMsg::WatchCos { project: path.clone(), leads: vec![] }).await;
    let s = next_cos(&mut c, |s| s.found).await;
    assert_eq!((s.folder.as_str(), s.goals.len(), s.settings.leeway), ("docs/cos", 1, None));
    assert_eq!(s.goals[0].reports[0].recent.len(), 1);
    assert!(s.offers.iter().any(|o| o.id == "R3"));
    std::fs::OpenOptions::new().append(true).open(&report).map(|mut f| std::io::Write::write_all(&mut f, b"{\"kind\":\"done\",\"ticket\":\"T02\",\"running\":0}\n")).unwrap().unwrap();
    let s = next_cos(&mut c, |s| s.goals.first().is_some_and(|g| g.reports.first().is_some_and(|r| r.recent.len() == 2))).await;
    assert_eq!(s.goals[0].reports[0].running, Some(0));
    let before_append = hash(&project);

    // An offer dismissed: hidden; the level set: kept.
    c.send(&ClientMsg::OfferDismiss { project: path.clone(), id: "R3".into(), never: true }).await;
    next_cos(&mut c, |s| !s.offers.iter().any(|o| o.id == "R3")).await;
    c.send(&ClientMsg::SetCosFolder { project: path.clone(), folder: "docs/cos".into(), leeway: Some(Leeway::Plan), heartbeat_min: Some(15) }).await;
    let s = next_cos(&mut c, |s| s.settings.leeway == Some(Leeway::Plan)).await;
    assert_eq!(s.settings.heartbeat_min, 15);
    // Another folder: nothing there.
    c.send(&ClientMsg::SetCosFolder { project: path.clone(), folder: "notes/cos".into(), leeway: None, heartbeat_min: None }).await;
    let s = next_cos(&mut c, |s| s.folder == "notes/cos").await;
    assert!(!s.found && s.goals.is_empty());
    assert_eq!(s.settings.leeway, Some(Leeway::Plan), "absent: unchanged");
    // A folder out of the project: refused.
    c.send(&ClientMsg::SetCosFolder { project: path.clone(), folder: "../out".into(), leeway: None, heartbeat_min: None }).await;
    assert!(c.expect_error().await.contains("plain"));
    // Once, unwatched: the same reader.
    c.send(&ClientMsg::UnwatchCos { project: path.clone() }).await;
    c.send(&ClientMsg::CosFolder { project: path.clone() }).await;
    let s = next_cos(&mut c, |_| true).await;
    assert_eq!(s.folder, "notes/cos");

    // The questions reader of a shell tab: none yet, nothing typed.
    c.send(&ClientMsg::Spawn { program: Program::Shell, cols: 80, rows: 24, cwd: Some(path.clone()), profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    c.send(&ClientMsg::QuestionsReply { session_id: session.session_id, after: 0 }).await;
    let ServerMsg::QuestionsReply { block, text, .. } = c.expect(|m| matches!(m, ServerMsg::QuestionsReply { .. })).await else { unreachable!() };
    assert!(block.is_none() && text.is_none());

    // CS2: Kaava wrote nothing in the project (the one append was the test's own).
    assert_eq!(hash(&project), before_append);
    assert_ne!(before, before_append);
    // CS12: the report's text is in memory only: not in state.db or its WAL.
    manager.flush().unwrap();
    for e in std::fs::read_dir(&state).unwrap().flatten() {
        let bytes = std::fs::read(e.path()).unwrap_or_default();
        assert!(!bytes.windows(10).any(|w| w == b"MARKER-7f3"), "{} holds a report's text", e.path().display());
    }
    manager.kill_all();
}
