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

fn tree(root: &std::path::Path, out: &mut Vec<(String, Vec<u8>)>) {
    for e in std::fs::read_dir(root).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            tree(&p, out);
        } else {
            out.push((p.to_string_lossy().into_owned(), std::fs::read(&p).unwrap()));
        }
    }
}

/// CM2 through the supervisor (the inbox, CM-A4 and CM-A5): `welcome` lists `mockups`; a dropped
/// file is staged in Kaava's data folder; a stand-in lead copies it into the goal's mockups; the
/// next `cos` build confirms it (`inbox_state`: copied) and Kaava's copy is gone; `image_read`
/// reads the copy and refuses a file outside the mockups. Kaava's bytes in the project: none (its
/// files before and after are the same but the stand-in's one copy).
#[tokio::test(flavor = "multi_thread")]
async fn the_inbox_through_a_supervisor_writes_nothing_in_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let (project, state, drop) = (dir.path().join("proj"), dir.path().join("state"), dir.path().join("Drop"));
    std::fs::create_dir_all(&state).unwrap();
    write(&project, "docs/cos/settings-page/spec.md", "# Spec\n");
    write(&project, "src/secret.png", "x");
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x06\0\0\0\x04\0\x08\x06\0\0\0".to_vec();
    png.resize(3000, 9);
    std::fs::create_dir_all(&drop).unwrap();
    std::fs::write(drop.join("themes-v2.png"), &png).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let store = Arc::new(Store::open(&state).unwrap());
    let manager = Arc::new(SessionManager::new(1 << 20).with_store(Arc::clone(&store)).unwrap());
    let _server = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let path = project.to_string_lossy().into_owned();
    let (mut c, features) = hello(port).await;
    assert!(features.iter().any(|f| f == kaava_ipc::FEATURE_MOCKUPS), "{features:?}");
    let mut before = Vec::new();
    tree(&project, &mut before);

    c.send(&ClientMsg::InboxStage { project: path.clone(), from: kaava_ipc::mockups::InboxFrom::Path(drop.join("themes-v2.png").to_string_lossy().into_owned()), name: "themes-v2.png".into() }).await;
    let ServerMsg::InboxStaged { id: Some(id), path: Some(staged), w: Some(1536), h: Some(1024), .. } = c.expect(|m| matches!(m, ServerMsg::InboxStaged { .. })).await else { panic!("not staged") };
    assert!(std::path::Path::new(&staged).starts_with(&state), "{staged}");
    c.send(&ClientMsg::WatchCos { project: path.clone(), leads: vec![] }).await;
    let ServerMsg::InboxState { entries, .. } = c.expect(|m| matches!(m, ServerMsg::InboxState { .. })).await else { unreachable!() };
    assert_eq!((entries.len(), entries[0].state, entries[0].name.as_deref()), (1, kaava_ipc::mockups::InboxEntryState::Staged, Some("themes-v2.png")));

    // The stand-in lead's copy.
    std::fs::create_dir_all(project.join("docs").join("cos").join("mockups")).unwrap();
    std::fs::copy(&staged, project.join("docs").join("cos").join("mockups").join("2026-11-29-themes.png")).unwrap();
    write(&project, "docs/cos/mockups/index.md", "# Mockups\n```kaava-mockups\n{\"v\": 1, \"mockups\": [{\"screen\": \"themes\", \"file\": \"mockups/2026-11-29-themes.png\"}]}\n```\n");
    let copied = loop {
        let ServerMsg::InboxState { entries, .. } = c.expect(|m| matches!(m, ServerMsg::InboxState { .. })).await else { unreachable!() };
        if entries.first().is_some_and(|e| e.state == kaava_ipc::mockups::InboxEntryState::Copied) {
            break entries;
        }
    };
    assert_eq!((copied[0].id.as_str(), copied[0].copied_to.as_deref()), (id.as_str(), Some("docs/cos/mockups/2026-11-29-themes.png")));
    assert!(!std::path::Path::new(&staged).exists(), "Kaava's copy deleted");

    c.send(&ClientMsg::ImageRead { project: path.clone(), path: "docs/cos/mockups/2026-11-29-themes.png".into() }).await;
    let ServerMsg::Image { w: Some(1536), refused: None, .. } = c.expect(|m| matches!(m, ServerMsg::Image { .. })).await else { panic!("not read") };
    c.send(&ClientMsg::ImageRead { project: path.clone(), path: "src/secret.png".into() }).await;
    let ServerMsg::Image { refused, data, .. } = c.expect(|m| matches!(m, ServerMsg::Image { .. })).await else { unreachable!() };
    assert_eq!((refused, data), (Some(kaava_ipc::mockups::ImageRefusal::OutsideRoots), None));
    // A capture of another host starts nothing.
    c.send(&ClientMsg::Capture { project: path.clone(), target: kaava_ipc::mockups::CaptureTarget::Url("http://example.com/".into()), w: 800, h: 600, screen: None }).await;
    let ServerMsg::Captured { refused, .. } = c.expect(|m| matches!(m, ServerMsg::Captured { .. })).await else { unreachable!() };
    assert_eq!(refused, Some(kaava_ipc::mockups::CaptureRefusal::NotLocal));

    // CM2: the project's files are its own and the stand-in's two.
    let mut after = Vec::new();
    tree(&project, &mut after);
    after.retain(|(p, _)| !p.contains("\\docs\\cos\\mockups\\"));
    assert_eq!(after, before, "Kaava wrote in the project");
    manager.kill_all();
}
