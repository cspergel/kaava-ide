//! The repo messages' contract ([`FEATURE_REPO`]), shared with the frontend
//! (`apps/desktop/src/repo.test.ts`) through `fixtures/repo_msgs.json`: each entry parses to exactly
//! the value here, and that value serializes to exactly the entry. In a file of their own, so the
//! other fixture files' counts stay as they are.
use kaava_ipc::{Check, CheckState, Checks, ClientMsg, Dirty, FEATURE_REPO, RepoOp, RepoState, ServerMsg};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/repo_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    match name {
        "watch_repo" => ClientMsg::WatchRepo { path: r"C:\work\App".into() },
        "unwatch_repo" => ClientMsg::UnwatchRepo { path: r"C:\work\App\.claude\worktrees\kaava-s02".into() },
        "repo_view" => ClientMsg::RepoView { shown: Some(r"C:\work\App".into()), minimized: false },
        "repo_view_minimized" => ClientMsg::RepoView { shown: Some(r"C:\work\App".into()), minimized: true },
        "repo_view_none" => ClientMsg::RepoView { shown: None, minimized: false },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn state(root: &str) -> RepoState {
    RepoState { root: root.into(), head: Some("9e6ccc4".into()), checked_at: 1_764_100_005_000, ..Default::default() }
}

fn server(name: &str) -> ServerMsg {
    let repo = |path: &str, s: RepoState| ServerMsg::Repo { path: path.into(), repo: Some(Box::new(s)) };
    let main = || RepoState { branch: Some("main".into()), upstream: Some("origin/main".into()), ..state(r"C:\work\App") };
    match name {
        "repo_in_sync" => repo(r"C:\work\App\src", RepoState { ahead: Some(0), behind: Some(0), fetched_at: Some(1_764_100_000_000), ..main() }),
        "repo_conflict" => repo(
            r"C:\work\App",
            RepoState { ahead: Some(2), behind: Some(1), dirty: Dirty { changed: 4, staged: 1, modified: 2, untracked: 1, conflicted: 1 }, op: Some(RepoOp::Merge), ..main() },
        ),
        "repo_detached" => {
            let root = r"C:\work\App\.claude\worktrees\kaava-s02";
            repo(root, RepoState { head: Some("ab12cd3".into()), op: Some(RepoOp::Rebase), checked_at: 4_294_967_296_000, ..state(root) })
        }
        "repo_checks" => repo(
            r"C:\work\App",
            RepoState {
                branch: Some("worktree-kaava-s02-fix-the-lint".into()),
                dirty: Dirty { changed: 3, modified: 3, ..Default::default() },
                checks: Checks {
                    build: Some(Check { state: CheckState::Passed, runner: "cargo build".into(), command: "cargo build -p kaava-supervisor".into(), passed: None, failed: None, total: None, session_id: 2, at: 1_764_100_000_000, stale: true }),
                    tests: Some(Check { state: CheckState::Failed, runner: "vitest".into(), command: "pnpm test".into(), passed: Some(875), failed: Some(2), total: Some(877), session_id: 1, at: 1_764_100_001_000, stale: false }),
                },
                ..state(r"C:\work\App")
            },
        ),
        "repo_running" => repo(
            r"C:\work\App",
            RepoState {
                branch: Some("main".into()),
                checks: Checks {
                    build: None,
                    tests: Some(Check { state: CheckState::Running, runner: "cargo test".into(), command: "cargo test --workspace".into(), passed: None, failed: None, total: None, session_id: u32::MAX, at: 0, stale: false }),
                },
                ..state(r"C:\work\App")
            },
        ),
        "repo_outside" => ServerMsg::Repo { path: r"C:\Users\me\notes".into(), repo: None },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn repo_client_messages_match_the_fixture_both_ways() {
    let fx = entries("client");
    assert_eq!(fx.len(), 5);
    for (name, json) in fx {
        let want = client(&name);
        assert_eq!(serde_json::from_value::<ClientMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

#[test]
fn repo_server_messages_match_the_fixture_both_ways() {
    let fx = entries("server");
    assert_eq!(fx.len(), 6);
    for (name, json) in fx {
        let want = server(&name);
        assert_eq!(serde_json::from_value::<ServerMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

/// Outside a repository the state is `null`, said, not left out: a client tells "no repository"
/// from "not known yet" (no message).
#[test]
fn outside_a_repository_the_state_is_null_not_absent() {
    let v = serde_json::to_value(ServerMsg::Repo { path: "C:\\x".into(), repo: None }).unwrap();
    assert_eq!(v, json!({"type": "repo", "path": "C:\\x", "repo": null}));
}

/// Bad values never parse: a negative count, a text time, no root. A check state or an op this
/// build doesn't know reads as `unknown` (the forward compatibility, crate docs: both were `is_err`).
#[test]
fn a_bad_repo_state_is_rejected() {
    let good = entries("server").into_iter().find(|(n, _)| n == "repo_checks").unwrap().1;
    assert!(serde_json::from_value::<ServerMsg>(good.clone()).is_ok());
    for (ptr, bad) in [("/repo/dirty/changed", json!(-1)), ("/repo/checked_at", json!("now")), ("/repo/root", json!(null))] {
        let mut m = good.clone();
        *m.pointer_mut(ptr).unwrap() = bad.clone();
        assert!(serde_json::from_value::<ServerMsg>(m).is_err(), "{ptr}: {bad}");
    }
    let mut m = good;
    m["repo"]["op"] = json!("bisect");
    m["repo"]["checks"]["tests"]["state"] = json!("green");
    let ServerMsg::Repo { repo: Some(repo), .. } = serde_json::from_value::<ServerMsg>(m).unwrap() else { panic!("not a repo") };
    assert_eq!((repo.op, repo.checks.tests.as_ref().map(|c| c.state)), (Some(kaava_ipc::RepoOp::Unknown), Some(kaava_ipc::CheckState::Unknown)));
}

/// The feature's name, as `welcome` lists it.
#[test]
fn the_feature_is_called_repo() {
    assert_eq!(FEATURE_REPO, "repo");
}
