//! Change requests and mockups through a real supervisor (docs/plans/2026-11-29-change-requests-and-mockups.md,
//! §5): today's clients are sent the plan as before (CM-A0's hazard: an older `checkPlan` refuses a
//! whole plan with `reopened` or `cancelled`), a client that says it reads `cos_changes` gets the
//! states, the fields and the frontier's cancelled rules. No real Claude runs, no window opens.
mod common;

use std::sync::Arc;

use common::Client;
use kaava_ipc::{
    ClientMsg, FEATURE_COS_CHANGES, ServerMsg,
    plan::{BuildPlan, PlanFrontier, TaskState},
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

async fn hello(port: u16) -> (Client, Vec<String>) {
    let mut c = Client::connect_raw(port).await;
    c.send(&ClientMsg::Hello { token: TOKEN.into(), role: None }).await;
    let ServerMsg::Welcome { features, .. } = c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await else { unreachable!() };
    (c, features)
}

async fn next_plan(c: &mut Client) -> (BuildPlan, PlanFrontier) {
    let ServerMsg::Plan { plan, frontier, .. } = c.expect(|m| matches!(m, ServerMsg::Plan { plan: Some(_), .. })).await else { unreachable!() };
    (*plan.unwrap(), *frontier.unwrap())
}

fn states(p: &BuildPlan) -> Vec<(&str, TaskState)> {
    p.tasks.iter().filter(|t| ["T04", "T05", "T07"].contains(&t.id.as_str())).map(|t| (t.id.as_str(), t.state)).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_gets_the_change_states_only_once_it_says_it_reads_them() {
    let dir = tempfile::tempdir().unwrap();
    let (project, state) = (dir.path().join("proj"), dir.path().join("state"));
    std::fs::create_dir_all(&state).unwrap();
    write(&project, "docs/BUILD-PLAN.md", include_str!("../../kaava-ipc/fixtures/plan_v2_changes_sample.md"));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let store = Arc::new(Store::open(&state).unwrap());
    let manager = Arc::new(SessionManager::new(1 << 20).with_store(Arc::clone(&store)).unwrap());
    let _server = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let path = project.to_string_lossy().into_owned();

    // Today's client: the plan as an older supervisor sent it.
    let (mut old, features) = hello(port).await;
    old.send(&ClientMsg::WatchPlan { path: path.clone() }).await;
    let (p, f) = next_plan(&mut old).await;
    assert_eq!(states(&p), [("T04", TaskState::Unknown), ("T05", TaskState::Unknown), ("T07", TaskState::Unknown)]);
    assert!(p.changes.is_empty() && p.tasks.iter().all(|t| t.changes.is_empty()));
    assert!(f.cancelled.is_empty() && f.waits_on_cancelled.is_empty() && !f.ready.contains(&"T05".to_owned()));

    // A client that says it reads them: the states and the cancelled rules, at once (its watch
    // sent again) and from then on.
    let (mut new, _) = hello(port).await;
    new.send(&ClientMsg::WatchPlan { path: path.clone() }).await;
    let (p, _) = next_plan(&mut new).await;
    assert_eq!(states(&p)[1].1, TaskState::Unknown, "before it said so");
    new.send(&ClientMsg::ClientFeatures { features: vec!["no-such-feature".into(), FEATURE_COS_CHANGES.into()] }).await;
    let (p, f) = next_plan(&mut new).await;
    assert_eq!(states(&p), [("T04", TaskState::Cancelled), ("T05", TaskState::Reopened), ("T07", TaskState::Cancelled)]);
    assert_eq!((p.changes.len(), f.cancelled.as_slice()), (2, &["T04".to_owned(), "T07".to_owned()][..]));
    assert!(f.ready.contains(&"T05".to_owned()));

    // A change to the file: each client gets it as it reads it.
    let text = include_str!("../../kaava-ipc/fixtures/plan_v2_changes_sample.md").replace(r#""name": "Font preview", "state": "not_started""#, r#""name": "Font preview", "state": "cancelled""#);
    write(&project, "docs/BUILD-PLAN.md", &text);
    let (p, _) = next_plan(&mut new).await;
    assert_eq!(p.tasks.iter().find(|t| t.id == "T08").unwrap().state, TaskState::Cancelled);
    let (p, _) = next_plan(&mut old).await;
    assert_eq!(p.tasks.iter().find(|t| t.id == "T08").unwrap().state, TaskState::Unknown);
    assert!(features.iter().any(|f| f == FEATURE_COS_CHANGES), "{features:?}");
    manager.kill_all();
}
