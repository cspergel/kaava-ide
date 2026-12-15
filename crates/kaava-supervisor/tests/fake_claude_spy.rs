//! The fake Claude's Spy commands (the Spy plan, Task 0a) write what Claude Code 2.1.330 writes, in
//! its order: the records' shapes are the fixtures' (`worktree-subagent-compact-relocated.jsonl`,
//! `subagent.meta.json`, `subagent-sidechain.jsonl`), a meta file only ever appears whole (written
//! to a `.tmp` and renamed), and a subagent's meta says `finished` before the lead's
//! `<task-notification>` does. The fake runs on its own here, in a scratch Claude folder.
use std::{
    collections::BTreeSet,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use kaava_supervisor::agents::claude::folder;
use serde_json::Value;

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");

struct Fake {
    _dir: tempfile::TempDir,
    claude: PathBuf,
    work: PathBuf,
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    id: String,
}

impl Fake {
    fn start(work_name: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (claude, bin, work) = (dir.path().join("claude"), dir.path().join("bin"), dir.path().join(work_name));
        for d in [&claude, &bin, &work] {
            std::fs::create_dir_all(d).unwrap();
        }
        let exe = bin.join("claude.exe");
        std::fs::copy(FAKE, &exe).unwrap();
        std::fs::write(format!("{}.claude-dir", exe.display()), claude.to_string_lossy().as_bytes()).unwrap();
        let mut child = Command::new(&exe).current_dir(&work).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let stdin = child.stdin.take().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for l in out.lines().map_while(Result::ok) {
                if tx.send(l).is_err() {
                    return;
                }
            }
        });
        let mut f = Fake { _dir: dir, claude, work, child, stdin, lines, id: String::new() };
        let ready = f.until("fake-claude ready ");
        f.id = ready.rsplit(' ').next().unwrap().to_owned();
        f
    }

    /// The next line holding `what` (lines before it are dropped).
    fn until(&self, what: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let l = self.lines.recv_timeout(left).unwrap_or_else(|_| panic!("no {what:?} from the fake"));
            if l.contains(what) {
                return l;
            }
        }
    }

    fn send(&mut self, line: &str, done: &str) {
        writeln!(self.stdin, "{line}").unwrap();
        self.stdin.flush().unwrap();
        self.until(done);
    }

    fn project(&self) -> PathBuf {
        self.claude.join("projects").join(folder::encode(&self.work.to_string_lossy()))
    }

    fn lead(&self) -> PathBuf {
        self.project().join(format!("{}.jsonl", self.id))
    }

    fn subagents(&self) -> PathBuf {
        self.project().join(&self.id).join("subagents")
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn fixture(name: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)).unwrap();
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

fn records(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path).unwrap().lines().map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{}: {e}", path.display()))).collect()
}

fn keys(v: &Value) -> BTreeSet<String> {
    v.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default()
}

fn block<'a>(r: &'a Value, kind: &str) -> Option<&'a Value> {
    r["message"]["content"].as_array()?.iter().find(|b| b["type"] == kind)
}

/// The fixture's lead records of a background subagent: the `Agent` call and its async result.
fn fixture_launch() -> (Value, Value) {
    let lead = fixture("worktree-subagent-compact-relocated.jsonl");
    let call = lead.iter().find(|r| block(r, "tool_use").is_some_and(|b| b["name"] == "Agent")).unwrap().clone();
    let result = lead.iter().find(|r| r["toolUseResult"]["status"] == "async_launched").unwrap().clone();
    (call, result)
}

/// Every change Windows reports under `dir` (its whole tree) from the moment `watch_tree` returns
/// until [`TreeChanges::stop`], as (action, path relative to `dir`): what a poll can miss (a file
/// that exists for a moment while the machine is loaded), the system queues for this watch.
struct TreeChanges {
    dir: PathBuf,
    thread: Option<std::thread::JoinHandle<Vec<(u32, String)>>>,
}

/// `FILE_ACTION_ADDED`, `_MODIFIED`, `_RENAMED_OLD_NAME`, `_RENAMED_NEW_NAME`.
const ADDED: u32 = 1;
const MODIFIED: u32 = 3;
const RENAMED_FROM: u32 = 4;
const RENAMED_TO: u32 = 5;
const STOP: &str = "kaava-watch-stop";

fn watch_tree(dir: &Path) -> TreeChanges {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
        ReadDirectoryChangesW,
    };
    let handle = std::fs::OpenOptions::new().access_mode(FILE_LIST_DIRECTORY).share_mode(7).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(dir).unwrap();
    let (armed_tx, armed) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let mut buf = vec![0u32; 16 * 1024];
        let mut seen = Vec::new();
        loop {
            let mut n = 0u32;
            let filter = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE;
            // SAFETY: a directory handle opened for listing, a u32-aligned buffer of the size given,
            // a synchronous call (no OVERLAPPED).
            let ok = unsafe { ReadDirectoryChangesW(handle.as_raw_handle(), buf.as_mut_ptr().cast(), (buf.len() * 4) as u32, 1, filter, &mut n, std::ptr::null_mut(), None) };
            assert!(ok != 0 && n > 0, "the change buffer overflowed or the watch failed: {}", std::io::Error::last_os_error());
            let all: Vec<u8> = buf.iter().flat_map(|w| w.to_le_bytes()).collect();
            let bytes = &all[..n as usize];
            let mut at = 0;
            loop {
                let word = |k: usize| u32::from_le_bytes(bytes[at + k..at + k + 4].try_into().unwrap());
                let (next, action, len) = (word(0) as usize, word(4), word(8) as usize);
                let name: Vec<u16> = bytes[at + 12..at + 12 + len].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                let name = String::from_utf16_lossy(&name);
                if name == STOP {
                    return seen;
                }
                if name.starts_with("kaava-watch-armed") {
                    let _ = armed_tx.send(());
                } else {
                    seen.push((action, name));
                }
                if next == 0 {
                    break;
                }
                at += next;
            }
        }
    });
    // Armed once a change made from here is seen: until then, write markers.
    for i in 0.. {
        std::fs::write(dir.join(format!("kaava-watch-armed-{i}")), "").unwrap();
        if armed.recv_timeout(Duration::from_millis(50)).is_ok() {
            break;
        }
        assert!(i < 200, "the watch never saw a change");
    }
    TreeChanges { dir: dir.to_owned(), thread: Some(thread) }
}

impl TreeChanges {
    /// Everything seen until now (a marker written and seen ends the watch).
    fn stop(mut self) -> Vec<(u32, String)> {
        std::fs::write(self.dir.join(STOP), "").unwrap();
        self.thread.take().unwrap().join().unwrap()
    }
}

/// `agent`: the lead's `Agent` call and its async result in the fixture's shapes, then a meta file
/// with the fixture's fields that is never seen half written (a `.tmp` first, renamed), then the
/// subagent's own first record.
#[test]
fn agent_writes_the_launch_in_claudes_shapes_and_the_meta_whole() {
    let mut f = Fake::start("work");
    let subagents = f.subagents();
    let meta = subagents.join("agent-a1.meta.json");
    // The `.tmp` exists for 50 ms: a poll on a loaded machine can sleep through all of it, so the
    // file system's own record of the changes says how the meta came to be. A poll still reads
    // the meta file under its own name meanwhile, and must never find it half written.
    let changes = watch_tree(&f.claude); // the project's folder is made as it is first written
    let stop = Arc::new(AtomicBool::new(false));
    let torn = Arc::new(AtomicBool::new(false));
    let poll = {
        let (stop, torn, meta) = (stop.clone(), torn.clone(), meta.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                if let Ok(bytes) = std::fs::read(&meta)
                    && serde_json::from_slice::<Value>(&bytes).is_err()
                {
                    torn.store(true, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };
    f.send("agent a1 Explore the reader", "fake-claude agent a1");
    stop.store(true, Ordering::SeqCst);
    poll.join().unwrap();
    let seen = changes.stop();
    let rel = |p: &Path| p.strip_prefix(&f.claude).unwrap().to_string_lossy().into_owned();
    let (tmp_name, meta_name) = (rel(&subagents.join("agent-a1.meta.json.tmp")), rel(&meta));
    let of = |name: &str| seen.iter().filter(|(_, n)| n == name).map(|(a, _)| *a).collect::<Vec<_>>();
    let renamed = seen.windows(2).any(|w| w[0] == (RENAMED_FROM, tmp_name.clone()) && w[1] == (RENAMED_TO, meta_name.clone()));
    assert!(of(&tmp_name).contains(&ADDED) && renamed, "the meta file was written in place, not through a .tmp: {seen:?}");
    assert!(!of(&meta_name).iter().any(|a| [ADDED, MODIFIED].contains(a)), "the meta file was written under its own name: {seen:?}");
    assert!(!torn.load(Ordering::SeqCst), "a half-written meta file was seen under its own name");

    let (fx_call, fx_result) = fixture_launch();
    let lead = records(&f.lead());
    let call = lead.iter().find(|r| block(r, "tool_use").is_some_and(|b| b["name"] == "Agent")).expect("an Agent call");
    assert_eq!(keys(call), keys(&fx_call), "the call's envelope");
    let (use_, fx_use) = (block(call, "tool_use").unwrap(), block(&fx_call, "tool_use").unwrap());
    assert_eq!(keys(&use_["input"]), keys(&fx_use["input"]));
    assert_eq!(use_["input"]["description"], "Explore the reader");
    let result = lead.iter().find(|r| block(r, "tool_result").is_some()).expect("its result");
    assert_eq!(block(result, "tool_result").unwrap()["tool_use_id"], use_["id"]);
    assert_eq!(keys(&result["toolUseResult"]), keys(&fx_result["toolUseResult"]));
    assert_eq!((result["toolUseResult"]["status"].as_str(), result["toolUseResult"]["agentId"].as_str()), (Some("async_launched"), Some("a1")));
    assert!(lead.iter().position(|r| std::ptr::eq(r, call)) < lead.iter().position(|r| std::ptr::eq(r, result)), "the result before the call");

    let m: Value = serde_json::from_slice(&std::fs::read(&meta).unwrap()).unwrap();
    let fx_meta: Value = serde_json::from_slice(&std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions/subagent.meta.json")).unwrap()).unwrap();
    // Its other shape: an agent launched with a model and an effort named.
    let fx_effort: Value = serde_json::from_slice(&std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions/subagent-effort.meta.json")).unwrap()).unwrap();
    for k in ["agentType", "description", "toolUseId", "spawnDepth", "model"] {
        assert!(fx_meta.get(k).is_some() && m.get(k).is_some(), "{k}");
    }
    assert!(fx_effort.get("effort").is_some() && m.get("effort").is_some(), "effort");
    let claudes = &keys(&fx_meta) | &keys(&fx_effort);
    assert!(keys(&m).is_subset(&claudes), "a field Claude's meta has not: {:?}", keys(&m));
    assert_eq!(m["toolUseId"], use_["id"]);
    assert_ne!(m["finished"], true, "finished at its launch");
    let sub = records(&subagents.join("agent-a1.jsonl"));
    let fx_sub = fixture("subagent-sidechain.jsonl");
    assert_eq!(keys(&sub[0]), keys(&fx_sub[0]), "the subagent's first record");
    assert_eq!((sub[0]["isSidechain"].as_bool(), sub[0]["agentId"].as_str()), (Some(true), Some("a1")));
}

/// `finish`: the meta says `finished` before the lead's `<task-notification>` exists, as Claude
/// orders them; `failed` says so in the notification.
#[test]
fn finish_marks_the_meta_before_the_notification() {
    for (how, status) in [("", "completed"), (" failed", "failed")] {
        let mut f = Fake::start("work");
        f.send("agent a2 Run the tests", "fake-claude agent a2");
        let (lead, meta) = (f.lead(), f.subagents().join("agent-a2.meta.json"));
        let stop = Arc::new(AtomicBool::new(false));
        let poll = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    if std::fs::read_to_string(&lead).unwrap().contains("<task-notification>") {
                        let m: Value = serde_json::from_slice(&std::fs::read(&meta).unwrap()).unwrap();
                        return Some(m["finished"] == true);
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                None
            })
        };
        f.send(&format!("finish a2{how}"), "fake-claude finished a2");
        let at_notification = poll.join().unwrap();
        stop.store(true, Ordering::SeqCst);
        assert_eq!(at_notification, Some(true), "{status}: the notification came before the meta said finished");
        let note = records(&f.lead()).into_iter().rev().find(|r| r["message"]["content"].as_str().is_some_and(|c| c.starts_with("<task-notification>"))).unwrap();
        let text = note["message"]["content"].as_str().unwrap();
        assert!(text.contains("<task-id>a2</task-id>") && text.contains(&format!("<status>{status}</status>")), "{text}");
        assert_eq!(note["type"], "user");
    }
}

/// `subtool`, `tool`, `result` and `blob`: tool calls in the subagent's and the lead's transcripts
/// (a call, then its result with the same id), and a 300 KB `api-request-blob` line.
#[test]
fn tool_calls_results_and_a_blob() {
    let mut f = Fake::start("work");
    f.send("agent a3 Look around", "fake-claude agent a3");
    f.send("subtool a3 Read C:\\w\\src\\main.ts", "fake-claude subtool a3");
    let sub = records(&f.subagents().join("agent-a3.jsonl"));
    let call = sub.iter().find_map(|r| block(r, "tool_use")).expect("a call");
    assert_eq!((call["name"].as_str(), call["input"]["file_path"].as_str()), (Some("Read"), Some("C:\\w\\src\\main.ts")));
    let res = sub.iter().find_map(|r| block(r, "tool_result")).expect("a result");
    assert_eq!(res["tool_use_id"], call["id"]);
    assert!(sub.iter().all(|r| r["isSidechain"] == true && r["agentId"] == "a3"));

    let before = records(&f.lead()).len();
    f.send("tool PowerShell cargo test -p kaava-ipc", "fake-claude tool");
    let lead = records(&f.lead());
    let call = block(&lead[before], "tool_use").unwrap().clone();
    assert_eq!((call["name"].as_str(), call["input"]["command"].as_str()), (Some("PowerShell"), Some("cargo test -p kaava-ipc")));
    f.send("result failed", "fake-claude result");
    let lead = records(&f.lead());
    let res = block(lead.last().unwrap(), "tool_result").unwrap();
    assert_eq!((&res["tool_use_id"], res["is_error"].as_bool()), (&call["id"], Some(true)));

    f.send("blob", "fake-claude blob");
    let text = std::fs::read_to_string(f.lead()).unwrap();
    let blob = text.lines().last().unwrap();
    assert!(blob.len() >= 300 * 1024, "{}", blob.len());
    assert_eq!(serde_json::from_str::<Value>(blob).unwrap()["type"], "api-request-blob");
}

/// `bg` and `bgdone`: a background shell's launch and its end, in the shapes the Spy reads as
/// Claude Code's: a job from the launch, none after the notification.
#[test]
fn bg_and_bgdone_are_a_job_the_spy_reads() {
    let mut f = Fake::start("work");
    f.send("bg bk7q2 Build the installer", "fake-claude bg bk7q2");
    let lead = records(&f.lead());
    let call = lead.iter().find_map(|r| block(r, "tool_use")).expect("a call").clone();
    assert_eq!((call["name"].as_str(), call["input"]["run_in_background"].as_bool()), (Some("Bash"), Some(true)));
    let session = lead[0]["sessionId"].as_str().unwrap().to_string();
    let read = |path: &Path| kaava_supervisor::agents::claude::tail::events(&std::fs::read(path).unwrap(), &session);
    let mut spy = kaava_supervisor::agents::claude::spy::Spy::new(None);
    spy.lead(&read(&f.lead()));
    let jobs: Vec<(String, String)> = spy.state().jobs.iter().map(|j| (j.id.clone(), j.label.clone())).collect();
    assert_eq!(jobs, [("bk7q2".to_string(), "Build the installer".to_string())]);
    f.send("bgdone bk7q2", "fake-claude bgdone bk7q2");
    let last = records(&f.lead()).last().unwrap().clone();
    assert_eq!((last["type"].as_str(), last["operation"].as_str()), (Some("queue-operation"), Some("enqueue")));
    let mut again = kaava_supervisor::agents::claude::spy::Spy::new(None);
    again.lead(&read(&f.lead()));
    assert!(again.state().jobs.is_empty(), "{:?}", again.state().jobs);
}

/// `worktree-exit`: the transcript and its folder move to the main checkout's project folder (the
/// same file: what was written stays), `relocated` and `worktree-state: null` are appended, and the
/// pid file is gone.
#[test]
fn worktree_exit_moves_the_transcript_as_claude_does() {
    let mut f = Fake::start("repo\\.claude\\worktrees\\wt1");
    f.send("agent a4 Check", "fake-claude agent a4");
    let (old, old_dir) = (f.lead(), f.project().join(&f.id));
    let written = std::fs::read(&old).unwrap();
    writeln!(f.stdin, "worktree-exit").unwrap();
    f.stdin.flush().unwrap();
    f.until("fake-claude bye");
    let status = f.child.wait().unwrap();
    assert!(status.success());
    let main = f.work.parent().unwrap().parent().unwrap().parent().unwrap();
    let moved = f.claude.join("projects").join(folder::encode(&main.to_string_lossy()));
    let new = moved.join(format!("{}.jsonl", f.id));
    assert!(!old.exists() && !old_dir.exists(), "left behind");
    assert!(new.exists() && moved.join(&f.id).join("subagents").join("agent-a4.meta.json").exists());
    let now = std::fs::read(&new).unwrap();
    assert!(now.starts_with(&written));
    let tail = records(&new);
    let n = tail.len();
    assert_eq!((tail[n - 2]["type"].as_str(), tail[n - 2]["relocatedCwd"].as_str()), (Some("relocated"), Some(main.to_string_lossy().as_ref())));
    assert_eq!((tail[n - 1]["type"].as_str(), &tail[n - 1]["worktreeSession"]), (Some("worktree-state"), &Value::Null));
    let pid = f.child.id();
    assert!(!f.claude.join("sessions").join(format!("{pid}.json")).exists(), "the pid file outlived the exit");
}
