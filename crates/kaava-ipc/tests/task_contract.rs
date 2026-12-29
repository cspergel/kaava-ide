//! The task messages' contract ([`kaava_ipc::FEATURE_TASK`]): each entry of `fixtures/task_msgs.json`
//! parses to exactly the value here, and that value serializes to exactly the entry.
use kaava_ipc::{Check, CheckState, Work, ClientMsg, ServerMsg, TaskBrought, TaskChanges, TaskCopy, TaskFile, TaskFileKind};
use serde_json::Value;

const COPY: &str = r"C:\Copies\Shop\add-a-test";

fn client(name: &str) -> ClientMsg {
    let copy = || COPY.to_string();
    match name {
        "spawn_task" => ClientMsg::SpawnTask { agent: "codex".into(), cwd: r"C:\Work\Shop".into(), cols: 60, rows: 30, text: "Add a test.".into() },
        "task_look" => ClientMsg::TaskLook { copy: copy(), diff: false },
        "task_look_diff" => ClientMsg::TaskLook { copy: copy(), diff: true },
        "task_bring" => ClientMsg::TaskBring { copy: copy(), tree: "1f0c".into() },
        "task_remove" => ClientMsg::TaskRemove { copy: copy(), lose: false },
        "task_remove_lose" => ClientMsg::TaskRemove { copy: copy(), lose: true },
        "work" => ClientMsg::Work { session_id: 4, since: None, diff: false },
        "work_diff" => ClientMsg::Work { session_id: 4, since: Some("1f0c".into()), diff: true },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn work(from_commit: bool) -> Work {
    Work { changes: TaskChanges { tree: "2a".into(), ..Default::default() }, from_commit }
}

fn server(name: &str) -> ServerMsg {
    let copy = || COPY.to_string();
    let brought = |brought| ServerMsg::TaskBrought { copy: copy(), brought };
    match name {
        "task_started" => ServerMsg::TaskStarted { session_id: 4, task: TaskCopy { copy: copy(), branch: "kaava/add-a-test".into(), from: r"C:\Work\Shop".into(), left_out: vec!["big.bin".into()] } },
        "task_looked" => {
            let files = vec![
                TaskFile { path: "src/a.rs".into(), added: Some(3), removed: Some(1), ..Default::default() },
                TaskFile { path: "new.png".into(), kind: TaskFileKind::New, ..Default::default() },
                TaskFile { path: "b.rs".into(), old_path: Some("a.rs".into()), added: Some(0), removed: Some(0), kind: TaskFileKind::Renamed },
            ];
            let changes = TaskChanges { tree: "1f0c".into(), files, more: 2, added: 3, removed: 1, diff: Some("diff --git a/src/a.rs b/src/a.rs\n".into()), diff_cut: true };
            ServerMsg::TaskLooked { copy: copy(), changes: Some(Box::new(changes)), why: None, gone: false }
        }
        "task_looked_gone" => ServerMsg::TaskLooked { copy: copy(), changes: None, why: Some("The copy is gone.".into()), gone: true },
        "task_ignored" => ServerMsg::TaskIgnored { copy: copy(), files: vec![".env".into(), "data/".into()], more: 2, unknown: false },
        "task_ignored_unknown" => ServerMsg::TaskIgnored { copy: copy(), files: vec![], more: 0, unknown: true },
        "task_brought" => brought(TaskBrought::Done { files: 3 }),
        "task_brought_conflict" => brought(TaskBrought::Conflict { files: vec!["src/a.rs".into()] }),
        "task_brought_changed" => brought(TaskBrought::Changed),
        "task_removed" => ServerMsg::TaskRemoved { copy: copy(), why: None, unbrought: false },
        "work" => {
            let tests = Check { state: CheckState::Failed, runner: "npm test".into(), command: "npm test".into(), passed: Some(3), failed: Some(1), total: Some(4), session_id: 4, at: 7, stale: true };
            ServerMsg::Work { session_id: 4, since: Some("1f0c".into()), work: Some(Box::new(work(false))), why: None, tests: Some(Box::new(tests)) }
        }
        "work_commit" => ServerMsg::Work { session_id: 4, since: None, work: Some(Box::new(work(true))), why: None, tests: None },
        "work_not" => ServerMsg::Work { session_id: 4, since: None, work: None, why: Some("No repository.".into()), tests: None },
        "task_removed_not" => ServerMsg::TaskRemoved { copy: copy(), why: Some("It has changes you haven't brought in.".into()), unbrought: true },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn every_entry_parses_to_its_value_and_back() {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/task_msgs.json")).unwrap();
    let side = |s: &str| raw[s].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect::<Vec<_>>();
    assert_eq!((side("client").len(), side("server").len()), (8, 13));
    for (name, json) in side("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(json.clone()).unwrap(), client(&name), "{name}");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), json, "{name}");
    }
    for (name, json) in side("server") {
        assert_eq!(serde_json::from_value::<ServerMsg>(json.clone()).unwrap(), server(&name), "{name}");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), json, "{name}");
    }
}

/// [`ServerMsg::Saving`] on the wire; a reason a later build adds is still read.
#[test]
fn saving_is_as_the_windows_read_it() {
    let m = |t| ServerMsg::Saving { trouble: t };
    for (v, json) in [(m(None), r#"{"type":"saving"}"#), (m(Some(kaava_ipc::SaveTrouble::DiskFull)), r#"{"type":"saving","trouble":"disk_full"}"#), (m(Some(kaava_ipc::SaveTrouble::ReadOnly)), r#"{"type":"saving","trouble":"read_only"}"#)] {
        assert_eq!(serde_json::to_string(&v).unwrap(), json);
        assert_eq!(serde_json::from_str::<ServerMsg>(json).unwrap(), v);
    }
    assert_eq!(serde_json::from_str::<ServerMsg>(r#"{"type":"saving","trouble":"melted"}"#).unwrap(), m(Some(kaava_ipc::SaveTrouble::Failed)));
}
