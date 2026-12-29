//! The radar's touches from the Spy (the radar plan, Task 2): the files a lead's and its
//! subagents' edit calls name, read from the same records the Spy reads, and the touch index they
//! feed. A `Read` (or any call that does not write) adds nothing.
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use kaava_supervisor::{
    agents::claude::{
        clock, folder,
        spy_watch::{Reader, SpyWatch, Touched},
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

/// The Spy's side of the radar's L2 judgement: how far it has read a session's files.
/// - Caught up (`None`) once its first read is handed over, and while nothing changes: a quiet
///   session holds no judgement, and no read is told.
/// - A change noticed but not yet read: `Some(t)`, `t` before the write.
/// - The read's edit calls reach the touch hook while it still says `Some`: a read counts only
///   once handed over, so the radar never takes it as done before its calls are in. Then the read
///   hook, then `None`.
#[test]
fn the_spy_says_how_far_it_has_read() {
    let w = Scratch::new();
    let wd = w.cwd.clone();
    let child = w.child("c1");
    append(&w.lead(), &call("t0", "Read", serde_json::json!({"file_path": "x.rs"}), &wd));
    let spy = SpyWatch::new(Box::new(|_, _| {}));
    // What the hooks were told, in order: a touch (with how far the Spy said it had read then),
    // or a read handed over.
    type Log = Arc<Mutex<Vec<(&'static str, Option<u64>)>>>;
    let log: Log = Arc::default();
    {
        let (log, me) = (Arc::clone(&log), Arc::downgrade(&spy));
        spy.on_touch(Arc::new(move |id, _| {
            let r = me.upgrade().unwrap().read_through(&[id])[0];
            log.lock().unwrap().push(("touch", r));
        }));
    }
    {
        let log = Arc::clone(&log);
        spy.on_read(Arc::new(move || log.lock().unwrap().push(("read", None))));
    }
    assert_eq!(spy.read_through(&[2]), [None], "a session not followed holds nothing");
    spy.follow(2, &w.claude, G, Some(wd.clone()), None);
    let wait = |what: &str, pred: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !pred() {
            assert!(Instant::now() < deadline, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    wait("caught up", &|| spy.read_through(&[2]) == [None]);
    std::thread::sleep(Duration::from_millis(400));
    let told = log.lock().unwrap().len();
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!((spy.read_through(&[2]), log.lock().unwrap().len()), (vec![None], told), "a quiet session: caught up, nothing told");
    // A subagent's edit call, written now (it is read no sooner than a debounce later).
    let wrote = clock::now_ms();
    append(&child, &call("t1", "Edit", serde_json::json!({"file_path": "src/a.rs"}), &wd));
    wait("the change noticed", &|| spy.read_through(&[2])[0].is_some());
    let t = spy.read_through(&[2])[0].unwrap();
    assert!(t <= wrote, "read through {t}, past the write at {wrote}");
    // Said from the notice on, not only while the read runs: the read comes a debounce (100 ms)
    // after the notice, so 40 ms on it still says so and nothing is told yet.
    std::thread::sleep(Duration::from_millis(40));
    assert!(spy.read_through(&[2])[0].is_some() && !log.lock().unwrap()[told..].iter().any(|(k, _)| *k == "touch"), "behind only while the read ran");
    wait("the edit call told", &|| log.lock().unwrap()[told..].iter().any(|(k, _)| *k == "touch"));
    wait("the read handed over", &|| log.lock().unwrap()[told..].iter().any(|(k, _)| *k == "read"));
    let after: Vec<_> = log.lock().unwrap()[told..].to_vec();
    let touch = after.iter().position(|(k, _)| *k == "touch").unwrap();
    assert!(after[touch].1.is_some(), "caught up before its edit call was handed over: {after:?}");
    assert!(after[touch..].iter().any(|(k, _)| *k == "read"), "the read told before its touches: {after:?}");
    // A second notice of the same write may come after the read: one more read, then caught up.
    wait("caught up again", &|| spy.read_through(&[2]) == [None]);
    spy.stop();
}

/// 2026-12-29, must fail: a panic over one session's file ended the one thread that watches them all, and
/// every tab's card stood still until the next start.
#[test]
fn one_sessions_panic_stops_no_others_watch() {
    let (bad, good) = (Scratch::new(), Scratch::new());
    let spy = SpyWatch::new(Box::new(|_, _| {}));
    let told: Arc<Mutex<Vec<u32>>> = Arc::default();
    {
        let told = Arc::clone(&told);
        spy.on_touch(Arc::new(move |id, _| {
            told.lock().unwrap().push(id);
            assert!(id != 1, "a file no reader can take");
        }));
    }
    let edit = |w: &Scratch, id: &str| append(&w.lead(), &call(id, "Edit", serde_json::json!({"file_path": "src/a.rs"}), &w.cwd));
    let wait = |what: &str, pred: &dyn Fn(&[u32]) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !pred(&told.lock().unwrap()) {
            assert!(Instant::now() < deadline, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let times = |t: &[u32], id: u32| t.iter().filter(|i| **i == id).count();
    edit(&bad, "t1");
    spy.follow(1, &bad.claude, G, Some(bad.cwd.clone()), None);
    wait("the bad one read", &|t| times(t, 1) >= 1);
    edit(&good, "t1");
    spy.follow(2, &good.claude, G, Some(good.cwd.clone()), None);
    wait("the other one read", &|t| times(t, 2) >= 1);
    let before = times(&told.lock().unwrap(), 2);
    edit(&bad, "t2");
    edit(&good, "t2");
    wait("the other one's next edit", &|t| times(t, 2) > before);
    spy.stop();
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
