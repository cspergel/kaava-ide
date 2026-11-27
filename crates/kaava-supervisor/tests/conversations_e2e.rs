//! Kaava's conversation picker live (the resume-ux lane): the real supervisor, the fake Claude
//! (`kaava-test-fake-claude`, no real Claude) and a scratch Claude folder (`KAAVA_CLAUDE_CONFIG_DIR`)
//! holding synthetic transcripts. A folder's conversations are listed newest first, read-only; a
//! pick on an ended tab runs exactly `claude --resume <id>` through Phase 1's Resume and its checks,
//! linked to that id from the start; a pick in a folder with no tab does the same in a new tab, and
//! its refusals (session 0) name why. The supervisor is stopped even when an assertion fails.
mod common;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, Endpoint, FEATURE_CONVERSATIONS, LinkState, Program, ResumeMode, ResumeRefusal, ServerMsg, SessionId, endpoint};
use kaava_supervisor::agents::claude::folder;

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const START: Duration = Duration::from_secs(15);
const OLD: &str = "475f712f-ca6b-429a-b5e9-acf779222fa9";
const NEW: &str = "2488c0af-87b6-4c99-9c91-69d76b18fc88";

/// Stops the world's supervisor even when an assertion fails (its sessions, the fakes, end with it).
struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", &self.0).env("KAAVA_TEST", "1").stdin(Stdio::null()).output();
    }
}

struct World {
    _dir: tempfile::TempDir,
    state: PathBuf,
    claude: PathBuf,
    fake: PathBuf,
    work: PathBuf,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (state, claude, bin, work) = (dir.path().join("state"), dir.path().join("claude"), dir.path().join("bin"), dir.path().join("work"));
        for d in [&state, &claude, &bin, &work] {
            std::fs::create_dir_all(d).unwrap();
        }
        let fake = bin.join("claude.exe");
        std::fs::copy(FAKE, &fake).unwrap();
        std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
        World { _dir: dir, state, claude, fake, work }
    }

    fn start(&self) -> (Child, Endpoint) {
        let mut child = Command::new(EXE)
            .arg("run")
            .env("KAAVA_STATE_DIR", &self.state)
            .env("KAAVA_TEST", "1")
            .env("KAAVA_CLAUDE_PATH", &self.fake)
            .env("KAAVA_CLAUDE_CONFIG_DIR", &self.claude)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + START;
        loop {
            if let Some(ep) = endpoint::read_live(&self.state)
                && ep.pid == child.id()
            {
                return (child, ep);
            }
            assert!(child.try_wait().unwrap().is_none(), "the supervisor exited at start");
            assert!(Instant::now() < deadline, "no endpoint within {START:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn stop(&self, mut child: Child) {
        let out = Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", &self.state).env("KAAVA_TEST", "1").stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success());
        let deadline = Instant::now() + START;
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "the supervisor did not exit");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// A synthetic transcript of conversation `id` in the work folder's project folder.
    fn transcript(&self, id: &str, at: &str, prompt: &str) {
        let d = self.claude.join("projects").join(folder::encode(&self.work.to_string_lossy()));
        std::fs::create_dir_all(&d).unwrap();
        let rec = serde_json::json!({ "type": "user", "sessionId": id, "timestamp": at, "isSidechain": false, "gitBranch": "main", "cwd": self.work.to_string_lossy(), "message": { "role": "user", "content": prompt } });
        std::fs::write(d.join(format!("{id}.jsonl")), format!("{rec}\n")).unwrap();
    }
}

/// Every file under `dir`: its path, size and write time.
fn tree(dir: &Path) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let m = e.metadata().unwrap();
            if m.is_dir() {
                todo.push(e.path());
            } else {
                out.push((e.path(), m.len(), m.modified().unwrap()));
            }
        }
    }
    out.sort();
    out
}

async fn connect(ep: &Endpoint) -> Client {
    let mut c = Client::connect_raw(ep.port).await;
    c.send(&ClientMsg::Hello { token: ep.token.clone(), role: None }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { features, .. }) => assert!(features.iter().any(|f| f == FEATURE_CONVERSATIONS), "{features:?}"),
        other => panic!("expected welcome, got {other:?}"),
    }
    c
}

/// The rest of the line of session `id`'s output after the last `prefix` (to the line's end).
async fn line_after(c: &mut Client, id: SessionId, prefix: &str) -> String {
    if !c.output(id).contains(prefix) {
        c.output_until(id, prefix).await;
    }
    while !c.output(id).rsplit(prefix).next().is_some_and(|rest| rest.contains('\n')) {
        c.output_until(id, "\n").await;
    }
    let out = c.output(id).to_owned();
    let at = out.rfind(prefix).unwrap() + prefix.len();
    out[at..].split(['\r', '\n']).next().unwrap().to_owned()
}

/// The argv the fake printed, as its exact list of arguments after the program.
async fn args(c: &mut Client, id: SessionId) -> String {
    let argv = line_after(c, id, "fake-claude argv: ").await;
    argv.split_once(", ").map_or(String::new(), |(_, rest)| rest.trim_end_matches(']').to_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_picker_lists_a_folders_conversations_and_a_pick_resumes_exactly_that_one() {
    let w = World::new();
    w.transcript(OLD, "2026-11-20T10:00:00.000Z", "Fix the lint\nerrors");
    w.transcript(NEW, "2026-11-25T10:00:00.000Z", "Plan the release");
    let _stop = StopOnDrop(w.state.clone());
    let (child, ep) = w.start();
    let mut c = connect(&ep).await;
    let mut lw = connect(&ep).await;
    lw.send(&ClientMsg::WatchLinks).await;
    let work = w.work.to_string_lossy().into_owned();

    // Listed newest first, each its first prompt on one line; Claude's folder untouched.
    let before = tree(&w.claude);
    c.send(&ClientMsg::Conversations { cwd: work.clone() }).await;
    let ServerMsg::Conversations { cwd, conversations } = c.expect(|m| matches!(m, ServerMsg::Conversations { .. })).await else { unreachable!() };
    assert_eq!(cwd, work);
    assert_eq!(conversations.iter().map(|x| (x.id.as_str(), x.prompt.as_str(), x.branch.as_deref())).collect::<Vec<_>>(), [(NEW, "Plan the release", Some("main")), (OLD, "Fix the lint errors", Some("main"))]);
    assert_eq!(tree(&w.claude), before, "listing changed Claude's folder");
    c.send(&ClientMsg::Conversations { cwd: format!("{work}\\nothing-here") }).await;
    let ServerMsg::Conversations { conversations, .. } = c.expect(|m| matches!(m, ServerMsg::Conversations { .. })).await else { unreachable!() };
    assert!(conversations.is_empty(), "another folder's");

    // An ended Claude tab: the conversation picked, not its own, exactly `--resume <id>` in its folder.
    c.send(&ClientMsg::Spawn { program: Program::Claude, cwd: Some(work.clone()), cols: 100, rows: 30, profile: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let tab = session.session_id;
    c.attach(tab).await;
    c.output_until(tab, "fake-claude ready ").await;
    c.input(tab, "exit\r").await;
    c.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == tab)).await;
    c.send(&ClientMsg::ResumeAgent { session_id: tab, mode: ResumeMode::Resume, folder: None, profile: None, conversation: Some(OLD.into()) }).await;
    let ServerMsg::Resumed { from, session } = c.expect(|m| matches!(m, ServerMsg::Resumed { .. } | ServerMsg::ResumeRefused { .. })).await else { panic!("refused") };
    assert_eq!(from, tab);
    let resumed = session.session_id;
    c.attach(resumed).await;
    assert_eq!(args(&mut c, resumed).await, format!(r#""--resume", "{OLD}""#), "not exactly claude --resume <id>");
    assert_eq!(line_after(&mut c, resumed, "fake-claude cwd: ").await, format!("{work}|"));
    let ServerMsg::Link { link, .. } = lw.expect(|m| matches!(m, ServerMsg::Link { session_id, .. } if *session_id == resumed)).await else { unreachable!() };
    assert_eq!((link.state, link.conversation_id.as_deref()), (LinkState::Linked, Some(OLD)), "linked to the pick from the start");

    // A folder with no tab: a new tab, exactly `--resume <id>`.
    c.send(&ClientMsg::ResumeIn { cwd: work.clone(), conversation: NEW.into(), mode: ResumeMode::Resume, cols: 100, rows: 30 }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::ResumeRefused { .. } | ServerMsg::Error { .. })).await else { panic!("not resumed") };
    let fresh = session.session_id;
    c.attach(fresh).await;
    assert_eq!(args(&mut c, fresh).await, format!(r#""--resume", "{NEW}""#));
    assert_eq!(line_after(&mut c, fresh, "fake-claude cwd: ").await, format!("{work}|"));

    // The checks run for it as for a tab's: held by that tab now (never a second writer), an id
    // with no transcript, one that is not a UUID; and Choose is no pick.
    let refused = |reason, live_session| ServerMsg::ResumeRefused { session_id: 0, reason, live_session, folder: None };
    for (conv, want) in [(NEW, refused(ResumeRefusal::LiveHere, Some(fresh))), ("8c2a7c2e-1d3b-4b8e-9b1e-3f0a2b9c4d5e", refused(ResumeRefusal::NoTranscript, None)), ("..\\x", refused(ResumeRefusal::NotLinked, None))] {
        c.send(&ClientMsg::ResumeIn { cwd: work.clone(), conversation: conv.into(), mode: ResumeMode::Resume, cols: 100, rows: 30 }).await;
        let got = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::ResumeRefused { .. } | ServerMsg::Error { .. })).await;
        assert_eq!(got, want, "{conv}");
    }
    c.send(&ClientMsg::ResumeIn { cwd: work.clone(), conversation: OLD.into(), mode: ResumeMode::Choose, cols: 100, rows: 30 }).await;
    let got = c.expect(|m| matches!(m, ServerMsg::Spawned { .. } | ServerMsg::ResumeRefused { .. } | ServerMsg::Error { .. })).await;
    assert!(matches!(got, ServerMsg::Error { .. }), "{got:?}");

    for t in [resumed, fresh] {
        c.input(t, "exit\r").await;
    }
    lw.close().await;
    c.close().await;
    w.stop(child);
}
