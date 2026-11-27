//! Project binders' messages' contract ([`FEATURE_BINDERS`]; docs/plans/2026-11-27-project-binders.md,
//! §4), shared with the frontend through `fixtures/binders_msgs.json`: each entry parses to exactly
//! the value here, and that value serializes to exactly the entry. In a file of its own, so the
//! other fixture files' counts stay as they are.
use kaava_ipc::{
    BinderInfo, BinderRefusal, BinderRootInfo, BinderVia, ClientMsg, FEATURE_BINDERS, MAX_BINDER_ROOTS, MAX_BINDERS, MAX_WORKTREES, MemberWorktree, MembershipEntry, Program, Restored, RootRepo, SavedScreen, ServerMsg, SessionInfo, TabRecord, WorktreeEntry,
    WorktreeRepo,
};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/binders_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

const SHOP: &str = "6f1c2d3e-4b5a-4c6d-8e7f-0a1b2c3d4e5f";
const NOTES: &str = "0c9b8a7d-6e5f-4a3b-9c2d-1e0f9a8b7c6d";
const OLD: &str = "1d2e3f4a-5b6c-4d7e-8f9a-0b1c2d3e4f5a";
const API: &str = r"C:\Work\Shop\api";
const WEB: &str = r"C:\Work\Shop\web";
const KEY_1: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";
const KEY_2: &str = "f47ac10b-58cc-4372-a567-0e02b2c3d479";

fn client(name: &str) -> ClientMsg {
    match name {
        "watch_binders" => ClientMsg::WatchBinders,
        "save_binder_new" => ClientMsg::SaveBinder { id: None, name: Some("Shop".into()), roots: vec![API.into(), WEB.into()], primary: None, take: false },
        "save_binder_add" => ClientMsg::SaveBinder { id: Some(SHOP.into()), name: None, roots: vec![API.into(), WEB.into(), r"C:\Work\Shop\infra".into()], primary: Some(WEB.into()), take: false },
        "save_binder_move" => ClientMsg::SaveBinder { id: Some(SHOP.into()), name: Some(String::new()), roots: vec![API.into(), r"C:\Notes".into()], primary: None, take: true },
        "set_binder_open" => ClientMsg::SetBinderOpen { id: SHOP.into(), open: true },
        "set_binder_closed" => ClientMsg::SetBinderOpen { id: SHOP.into(), open: false },
        "move_tab" => ClientMsg::MoveTab { session_id: 4, binder_id: NOTES.into() },
        "forget_binder" => ClientMsg::ForgetBinder { id: NOTES.into() },
        "watch_worktrees" => ClientMsg::WatchWorktrees { binder_id: SHOP.into() },
        "unwatch_worktrees" => ClientMsg::UnwatchWorktrees { binder_id: SHOP.into() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn root(path: &str) -> BinderRootInfo {
    BinderRootInfo { path: path.into(), repo: None, missing: false }
}

fn member(session_id: u32, binder_id: &str, via: BinderVia, worktree: Option<MemberWorktree>) -> MembershipEntry {
    MembershipEntry { session_id, binder_id: binder_id.into(), via, worktree }
}

fn refused(id: Option<&str>, reason: BinderRefusal, path: Option<&str>, by: Option<&str>) -> ServerMsg {
    ServerMsg::BinderRefused { id: id.map(Into::into), reason, path: path.map(Into::into), by: by.map(Into::into) }
}

fn restored(session_id: u32, title: &str, program: Program, exit_code: Option<u32>, cwd: &str, key: &str, r: Restored) -> SessionInfo {
    SessionInfo { session_id, title: title.into(), program, alive: false, exit_code, cwd: Some(cwd.into()), key: Some(key.into()), restored: Some(r), save_screen: None, worktree: None, held: None, profile: None, started_from: None, agent: None }
}

fn server(name: &str) -> ServerMsg {
    let s03 = r"C:\Work\Shop\api\.claude\worktrees\kaava-s03";
    match name {
        "binders" => ServerMsg::Binders {
            binders: vec![
                BinderInfo {
                    id: SHOP.into(),
                    name: Some("Shop".into()),
                    explicit: true,
                    open: true,
                    position: Some(0),
                    roots: vec![
                        BinderRootInfo { repo: Some(RootRepo { common_dir: r"C:\Work\Shop\api\.git".into(), main: true }), ..root(API) },
                        root(WEB),
                        BinderRootInfo { missing: true, ..root(r"C:\Work\Shop\infra") },
                    ],
                    last_opened_at: Some(1_795_700_000_000),
                },
                BinderInfo { id: NOTES.into(), name: None, explicit: false, open: true, position: Some(1), roots: vec![root(r"C:\Notes")], last_opened_at: Some(1_795_600_000_000) },
                BinderInfo { id: OLD.into(), name: Some("Old".into()), explicit: true, open: false, position: None, roots: vec![root(r"D:\Old")], last_opened_at: None },
            ],
        },
        "binders_empty" => ServerMsg::Binders { binders: vec![] },
        "membership" => ServerMsg::Membership {
            entries: vec![
                member(1, SHOP, BinderVia::Root, None),
                member(2, SHOP, BinderVia::Worktree, Some(MemberWorktree { path: s03.into(), branch: Some("worktree-kaava-s03".into()) })),
                member(3, SHOP, BinderVia::Worktree, Some(MemberWorktree { path: r"C:\Work\Shop\api\.claude\worktrees\kaava-s05".into(), branch: None })),
                member(4, NOTES, BinderVia::Tab, None),
                member(u32::MAX, NOTES, BinderVia::Own, None),
            ],
        },
        "membership_none" => ServerMsg::Membership { entries: vec![] },
        "binder_saved" => ServerMsg::BinderSaved { id: SHOP.into() },
        "binder_refused_taken" => refused(Some(SHOP), BinderRefusal::Taken, Some(r"C:\Notes"), Some(NOTES)),
        "binder_refused_missing" => refused(None, BinderRefusal::Missing, Some(r"C:\gone"), None),
        "binder_refused_not_a_folder" => refused(None, BinderRefusal::NotAFolder, Some(r"C:\Work\notes.txt"), None),
        "binder_refused_too_many" => refused(None, BinderRefusal::TooMany, None, None),
        "binder_refused_empty" => refused(None, BinderRefusal::Empty, None, None),
        "binder_refused_live_tab" => refused(Some(NOTES), BinderRefusal::LiveTab, None, None),
        "binder_refused_live_tab_folder" => refused(Some(SHOP), BinderRefusal::LiveTab, Some(WEB), None),
        "binder_refused_unknown" => refused(Some("9f8e7d6c-5b4a-4392-8170-6f5e4d3c2b1a"), BinderRefusal::Unknown, None, None),
        "binder_state" => ServerMsg::BinderState {
            id: SHOP.into(),
            tabs: vec![TabRecord { position: 0, session_key: KEY_1.into(), project: Some(API.into()) }, TabRecord { position: 1, session_key: KEY_2.into(), project: Some(WEB.into()) }],
            sessions: vec![
                restored(7, "S07 · Claude Code", Program::Claude, None, API, KEY_1, Restored { saved_at: Some(1_795_700_000_000), screen: SavedScreen::Saved, lost: false }),
                restored(8, "S08 · Shell", Program::Shell, Some(0), WEB, KEY_2, Restored { saved_at: None, screen: SavedScreen::None, lost: true }),
            ],
        },
        "binder_state_empty" => ServerMsg::BinderState { id: OLD.into(), tabs: vec![], sessions: vec![] },
        "binder_closed" => ServerMsg::BinderClosed { id: SHOP.into() },
        "binder_forgotten" => ServerMsg::BinderForgotten { id: OLD.into() },
        "worktrees" => ServerMsg::Worktrees {
            binder_id: SHOP.into(),
            repos: vec![WorktreeRepo {
                root: API.into(),
                common_dir: r"C:\Work\Shop\api\.git".into(),
                worktrees: vec![
                    WorktreeEntry { path: s03.into(), branch: Some("worktree-kaava-s03".into()), head: "refs/heads/worktree-kaava-s03".into(), detached: false, locked: false, missing: false, by_agent: Some("claude-code".into()) },
                    WorktreeEntry { path: r"C:\wt\api-fix".into(), branch: Some("fix".into()), head: "refs/heads/fix".into(), detached: false, locked: true, missing: false, by_agent: None },
                    WorktreeEntry { path: r"C:\wt\api-old".into(), branch: None, head: "4b825dc642cb6eb9a060e54bf8d69288fbee4904".into(), detached: true, locked: false, missing: true, by_agent: None },
                ],
                more: 12,
                unreadable: 1,
            }],
        },
        "worktrees_none" => ServerMsg::Worktrees { binder_id: NOTES.into(), repos: vec![] },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_binders_messages_match_the_shared_fixture_both_ways() {
    assert_eq!(FEATURE_BINDERS, "binders");
    assert_eq!((MAX_BINDERS, MAX_BINDER_ROOTS, MAX_WORKTREES), (64, 16, 200));
    let (c, s) = (entries("client"), entries("server"));
    assert_eq!((c.len(), s.len()), (10, 19));
    for (name, j) in c {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in s {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// Every word has its name, and another refusal is refused: a client never guesses why a binder
/// change was refused. How a tab was placed, in a word this build doesn't know, reads as `unknown`
/// (the forward compatibility, crate docs: that assertion was `is_err`).
#[test]
fn every_word_has_its_name_and_an_unknown_one_is_refused() {
    for (v, j) in [(BinderVia::Tab, "tab"), (BinderVia::Root, "root"), (BinderVia::Worktree, "worktree"), (BinderVia::Own, "own")] {
        assert_eq!(serde_json::to_value(v).unwrap(), json!(j));
    }
    assert_eq!(serde_json::from_value::<BinderVia>(json!("folder")).unwrap(), BinderVia::Unknown);
    for (r, j) in [
        (BinderRefusal::Missing, "missing"),
        (BinderRefusal::NotAFolder, "not_a_folder"),
        (BinderRefusal::Taken, "taken"),
        (BinderRefusal::TooMany, "too_many"),
        (BinderRefusal::Empty, "empty"),
        (BinderRefusal::LiveTab, "live_tab"),
        (BinderRefusal::Unknown, "unknown"),
    ] {
        assert_eq!(serde_json::to_value(r).unwrap(), json!(j));
    }
    assert!(serde_json::from_value::<BinderRefusal>(json!("busy")).is_err());
}

/// The required fields are required, and the optional ones are left out rather than sent as null.
#[test]
fn a_bad_binders_message_is_refused_and_absent_fields_are_left_out() {
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "save_binder"})).is_err(), "roots are required");
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "set_binder_open", "id": SHOP})).is_err(), "open is required");
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "move_tab", "session_id": -1, "binder_id": SHOP})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "move_tab", "session_id": 4_294_967_296u64, "binder_id": SHOP})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "watch_worktrees"})).is_err());
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "binder_refused"})).is_err(), "reason is required");
    let repo = |extra: Value| {
        let mut r = json!({"root": API, "common_dir": "x", "worktrees": []});
        r.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        serde_json::from_value::<ServerMsg>(json!({"type": "worktrees", "binder_id": SHOP, "repos": [r]}))
    };
    assert!(repo(json!({"more": 0, "unreadable": 0})).is_ok());
    assert!(repo(json!({"unreadable": 0})).is_err(), "more is required");
    assert!(repo(json!({"more": 0})).is_err(), "unreadable is required");
    // `move` absent is false, and false is left out.
    let ClientMsg::SaveBinder { take, .. } = serde_json::from_value(json!({"type": "save_binder", "roots": [API]})).unwrap() else { panic!("not save_binder") };
    assert!(!take);
    let sent = serde_json::to_value(ClientMsg::SaveBinder { id: None, name: None, roots: vec![API.into()], primary: None, take: false }).unwrap();
    assert_eq!(sent, json!({"type": "save_binder", "roots": [API]}));
    let r = serde_json::to_value(root(API)).unwrap();
    assert_eq!(r, json!({"path": API}), "a root's absent repo and missing: false are left out");
}

/// A client that knows nothing of binders (protocol-v1, kaava-native M1) still reads the tabs it is
/// sent: `TabRecord` is unchanged, and a binder's tabs are plain tab records.
#[test]
fn a_protocol_v1_client_reads_a_binders_tabs() {
    #[derive(Debug, PartialEq, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct V1Tab {
        position: u32,
        session_key: String,
        #[serde(default)]
        project: Option<String>,
    }
    let (_, j) = entries("server").into_iter().find(|(n, _)| n == "binder_state").unwrap();
    let tabs: Vec<V1Tab> = serde_json::from_value(j["tabs"].clone()).unwrap();
    assert_eq!(tabs[0], V1Tab { position: 0, session_key: KEY_1.into(), project: Some(API.into()) });
}
