//! New project's contract ([`FEATURE_PROJECT_CREATE`]; docs/plans/2026-11-29-new-project.md),
//! shared with the desktop through `fixtures/new_project_msgs.json`: each entry parses to exactly
//! the value here, and that value serializes to exactly the entry. The request's parts stay strict:
//! a kind, a refusal or a source no build names fails the message (nothing half-understood is
//! made on disk).
use kaava_ipc::{
    ClientMsg, FEATURE_PROJECT_CREATE, ServerMsg,
    mockups::InboxFrom,
    new_project::{CreateRefusal, NewFile, NewFileKind},
};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/new_project_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

fn client(name: &str) -> ClientMsg {
    match name {
        "project_create" => ClientMsg::ProjectCreate {
            parent: r"C:\Work".into(),
            name: "new-app".into(),
            init_git: true,
            files: vec![
                NewFile { name: "plan.md".into(), from: InboxFrom::Path(r"C:\Drop\plan.md".into()), kind: NewFileKind::Plan, screen: None },
                NewFile { name: "home.png".into(), from: InboxFrom::Bytes(PNG.into()), kind: NewFileKind::Mockup, screen: Some("home".into()) },
            ],
        },
        "project_create_plain" => ClientMsg::ProjectCreate { parent: r"D:\Projects".into(), name: "Shop 2".into(), init_git: false, files: vec![] },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "project_created" => ServerMsg::ProjectCreated {
            path: r"C:\Work\new-app".into(),
            git: true,
            binder_id: Some("b-1".into()),
            files: vec!["docs/plans/plan.md".into(), "docs/cos/mockups/2026-11-29-home.png".into(), "docs/cos/mockups/index.md".into()],
        },
        "project_created_plain" => ServerMsg::ProjectCreated { path: r"D:\Projects\Shop 2".into(), git: false, binder_id: None, files: vec![] },
        "project_create_refused" => ServerMsg::ProjectCreateRefused { reason: CreateRefusal::Exists, path: Some(r"C:\Work\new-app".into()), detail: None },
        "project_create_refused_git" => ServerMsg::ProjectCreateRefused { reason: CreateRefusal::GitFailed, path: Some(r"C:\Work\new-app".into()), detail: Some("the folder holds more than .git".into()) },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn every_client_entry_parses_to_its_value_and_back() {
    let e = entries("client");
    assert_eq!(e.len(), 2);
    for (name, j) in e {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap(), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
}

#[test]
fn every_server_entry_parses_to_its_value_and_back() {
    let e = entries("server");
    assert_eq!(e.len(), 4);
    for (name, j) in e {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap(), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// What a client sends and the refusals are strict: a word no build names fails the message, and
/// `init_git` must be said (never a default that runs git).
#[test]
fn the_request_and_its_refusals_are_strict() {
    assert_eq!(FEATURE_PROJECT_CREATE, "project_create");
    let create = |v: Value| serde_json::from_value::<ClientMsg>(v);
    assert!(create(json!({"type": "project_create", "parent": "C:\\W", "name": "x"})).is_err(), "init_git is required");
    assert!(create(json!({"type": "project_create", "parent": "C:\\W", "name": "x", "init_git": "yes"})).is_err());
    assert!(create(json!({"type": "project_create", "parent": "C:\\W", "name": "x", "init_git": false, "files": [{"name": "a.md", "from": {"path": "C:\\a.md"}, "kind": "notes"}]})).is_err());
    assert!(create(json!({"type": "project_create", "parent": "C:\\W", "name": "x", "init_git": false, "files": [{"name": "a.md", "from": {"url": "https://x"}, "kind": "plan"}]})).is_err(), "Kaava never fetches a URL");
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "project_create_refused", "reason": "added_in_a_later_build"})).is_err());
}
