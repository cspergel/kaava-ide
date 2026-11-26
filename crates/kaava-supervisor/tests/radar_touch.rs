//! The radar's touches from the Spy (the radar plan, Task 2): the files a lead's and its
//! subagents' edit calls name, read from the same records the Spy reads, and the touch index they
//! feed. A `Read` (or any call that does not write) adds nothing.
use std::{
    io::Write,
    path::{Path, PathBuf},
};

use kaava_supervisor::{
    agents::claude::{
        folder,
        spy_watch::{Reader, Touched},
        tail,
    },
    radar::Radar,
};

const G: &str = "12defb8e-6b59-489a-a48b-d928938494d6";
const CWD: &str = r"C:\Users\USER\scratch\g\.claude\worktrees\wt1";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)).unwrap()
}

fn rec(kind: &str, cwd: &str, body: &str) -> String {
    let cwd = serde_json::to_string(cwd).unwrap();
    format!("{{\"type\":\"{kind}\",\"sessionId\":\"{G}\",\"isSidechain\":false,\"cwd\":{cwd},\"timestamp\":\"2026-11-25T04:05:00.000Z\",{body}}}\n")
}

fn call(id: &str, name: &str, input: serde_json::Value, cwd: &str) -> String {
    rec("assistant", cwd, &format!("\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"id\":\"{id}\",\"name\":\"{name}\",\"input\":{input}}}]}}"))
}

fn result(id: &str, is_error: bool, cwd: &str) -> String {
    rec("user", cwd, &format!("\"message\":{{\"content\":[{{\"type\":\"tool_result\",\"tool_use_id\":\"{id}\",\"is_error\":{is_error},\"content\":\"x\"}}]}}"))
}

/// The fixture's `Write` (absolute) and its `file-history-delta` (relative, with no `cwd` of its
/// own: the last record's), and nothing for its `Agent` call.
#[test]
fn the_worktree_fixture_names_its_written_file_twice() {
    let edits = tail::file_edits(&fixture("worktree-subagent-compact-relocated.jsonl"), G);
    let got: Vec<(Option<&str>, &str, Option<&str>)> = edits.iter().map(|e| (e.id.as_deref(), e.path.as_str(), e.cwd.as_deref())).collect();
    assert_eq!(
        got,
        [(Some("toolu_01RdNJZf5Rin82NLgqBzFFWA"), r"C:\Users\USER\scratch\g\.claude\worktrees\wt1\notes.txt", Some(CWD)), (None, "notes.txt", Some(CWD))]
    );
    // Read as another conversation's file: its records name nothing, and the file history (which
    // carries no session id: the file's own, as the brief reads it) has no cwd to resolve against.
    let other = tail::file_edits(&fixture("worktree-subagent-compact-relocated.jsonl"), "475f712f-ca6b-429a-b5e9-acf779222fa9");
    assert_eq!(other.iter().map(|e| (e.id.as_deref(), e.path.as_str(), e.cwd.as_deref())).collect::<Vec<_>>(), [(None, "notes.txt", None)]);
}

/// Only the four edit tools write: a `Read`, a `Grep`, a `Glob`, a `Bash`, a `TodoWrite` name no
/// file; a notebook edit names its `notebook_path`; a path is kept whole (not capped at 80).
#[test]
fn only_edit_calls_name_a_written_file() {
    let long = format!(r"C:\w\{}.rs", "x".repeat(200));
    let text = [
        call("r1", "Read", serde_json::json!({"file_path": r"C:\w\read.rs"}), r"C:\w"),
        call("r2", "Grep", serde_json::json!({"pattern": "x", "path": r"C:\w\grep.rs"}), r"C:\w"),
        call("r3", "Glob", serde_json::json!({"pattern": "*.rs"}), r"C:\w"),
        call("r4", "Bash", serde_json::json!({"command": "echo > C:\\w\\bash.rs"}), r"C:\w"),
        call("r5", "TodoWrite", serde_json::json!({"todos": []}), r"C:\w"),
        call("w1", "Write", serde_json::json!({"file_path": r"C:\w\write.rs"}), r"C:\w"),
        call("w2", "Edit", serde_json::json!({"file_path": "src/edit.rs"}), r"C:\w"),
        call("w3", "MultiEdit", serde_json::json!({"file_path": &long}), r"C:\w"),
        call("w4", "NotebookEdit", serde_json::json!({"notebook_path": r"C:\w\n.ipynb"}), r"C:\w"),
    ]
    .concat();
    let edits = tail::file_edits(text.as_bytes(), G);
    let got: Vec<(&str, &str)> = edits.iter().map(|e| (e.id.as_deref().unwrap(), e.path.as_str())).collect();
    assert_eq!(got, [("w1", r"C:\w\write.rs"), ("w2", "src/edit.rs"), ("w3", long.as_str()), ("w4", r"C:\w\n.ipynb")]);
    assert_eq!(edits[1].cwd.as_deref(), Some(r"C:\w"), "a relative path's cwd is its record's");
}

/// A scratch Claude folder with conversation `G`'s transcript in the project folder of `cwd`.
struct Scratch {
    _dir: tempfile::TempDir,
    claude: PathBuf,
    cwd: String,
}

impl Scratch {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let claude = dir.path().join("claude");
        let cwd = dir.path().join("work").to_string_lossy().into_owned();
        std::fs::create_dir_all(claude.join("projects").join(folder::encode(&cwd))).unwrap();
        Scratch { _dir: dir, claude, cwd }
    }

    fn lead(&self) -> PathBuf {
        self.claude.join("projects").join(folder::encode(&self.cwd)).join(format!("{G}.jsonl"))
    }

    fn child(&self, agent: &str) -> PathBuf {
        let d = self.claude.join("projects").join(folder::encode(&self.cwd)).join(G).join("subagents");
        std::fs::create_dir_all(&d).unwrap();
        d.join(format!("agent-{agent}.jsonl"))
    }
}

fn append(path: &Path, text: &str) {
    std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap().write_all(text.as_bytes()).unwrap();
}

/// The Reader's touches: the lead's and a subagent's edit calls, each result of one, nothing for a
/// read or another call's result; a transcript read again from its start says so first.
#[test]
fn the_reader_tells_the_lead_and_child_edits_and_their_results() {
    let w = Scratch::new();
    let wd = w.cwd.clone();
    append(&w.lead(), &[call("t1", "Edit", serde_json::json!({"file_path": "src/a.rs"}), &wd), call("t2", "Read", serde_json::json!({"file_path": "src/b.rs"}), &wd), result("t2", false, &wd)].concat());
    let mut r = Reader::new(&w.claude, G, Some(wd.clone()), None);
    r.refresh();
    assert_eq!(r.take_touches(), [Touched::Edit { child: None, id: Some("t1".into()), path: "src/a.rs".into(), cwd: Some(wd.clone()), at: Some(1_795_579_500_000) }]);
    append(&w.lead(), &result("t1", false, &wd));
    // The subagent works in a folder of its own (its record's cwd): its relative path is to that.
    let sub = format!(r"{wd}\sub");
    append(&w.child("c1"), &[call("t3", "Write", serde_json::json!({"file_path": "src/a.rs"}), &sub), result("t3", true, &sub)].concat());
    r.refresh();
    let got = r.take_touches();
    assert_eq!(
        got,
        [
            Touched::Done { child: None, id: "t1".into(), at: Some(1_795_579_500_000), failed: false },
            Touched::Edit { child: Some("c1".into()), id: Some("t3".into()), path: "src/a.rs".into(), cwd: Some(sub.clone()), at: Some(1_795_579_500_000) },
            Touched::Done { child: Some("c1".into()), id: "t3".into(), at: Some(1_795_579_500_000), failed: true },
        ]
    );
    r.refresh();
    assert!(r.take_touches().is_empty(), "read twice");
    // Rewritten shorter: read again from its start, which is said first.
    std::fs::write(w.lead(), call("t9", "Write", serde_json::json!({"file_path": "x.rs"}), &wd)).unwrap();
    r.refresh();
    let got = r.take_touches();
    assert_eq!(got[0], Touched::Restarted { child: None });
    assert!(matches!(&got[1], Touched::Edit { id: Some(id), .. } if id == "t9"));
}

/// The radar's index from those touches: one file, both agents of the session, keyed in the
/// session's folder; a relative path resolved against the record's own `cwd`.
#[test]
fn the_radar_keeps_what_the_spy_tells_it() {
    let radar = Radar::new();
    let wd = r"C:\work\App";
    let touches = [
        Touched::Edit { child: None, id: Some("t1".into()), path: "src/a.rs".into(), cwd: Some(wd.into()), at: Some(1_000) },
        Touched::Edit { child: Some("c1".into()), id: Some("t2".into()), path: r"C:\WORK\app\src\A.rs".into(), cwd: None, at: Some(2_000) },
        Touched::Edit { child: None, id: Some("t3".into()), path: "relative-with-no-cwd.rs".into(), cwd: None, at: Some(3_000) },
        Touched::Done { child: None, id: "t1".into(), at: Some(1_500), failed: false },
    ];
    radar.touched(2, &touches, 9_999);
    radar.touched(3, &[Touched::Edit { child: None, id: None, path: r"c:\work\app\src\a.rs".into(), cwd: None, at: None }], 9_999);
    let f = radar.touched_files(2);
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!((f[0].path.as_str(), f[0].at, f[0].edits, f[0].also_by.as_slice()), (r"C:\work\App\src\a.rs", 2_000, 2, &[3][..]));
    assert_eq!(radar.touched_files(3)[0].at, 9_999, "a record with no time takes now");
    // A clean status of the worktree takes the settled touches; the subagent's call awaits its
    // result.
    radar.status(wd, r"C:\work\App\.git", 10_000, Some("# branch.head main\n"));
    let f = radar.touched_files(2);
    assert_eq!((f.len(), f[0].edits, f[0].dirty), (1, 1, Some(false)));
    assert!(radar.touched_files(3).is_empty());
    radar.removed(2);
    assert!(radar.touched_files(2).is_empty());
}
