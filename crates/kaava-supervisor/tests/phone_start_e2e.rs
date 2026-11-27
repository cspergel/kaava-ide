//! Start from phone, live (docs/plans/2026-11-27-phone-companion.md, "Decided 2026-11-27: start
//! from phone"): the real supervisor runs the fake Claude (`kaava-test-fake-claude`, no real
//! Claude), a desktop client, and a connection with `role: "bridge"` sending what `kaava-bridge`
//! sends (its relay is tested on its own, `kaava-bridge/src/relay.rs`). The security tests:
//!
//! - **Off by default:** a start and a Resume are refused `off`, nothing spawns (no session, no
//!   `claude.exe` under the supervisor), nothing is recorded; the bridge's role can't turn it on.
//! - **No smuggling:** a start with any field it doesn't name (a folder, a command, arguments, an
//!   environment) is no message; look-alike ids are unknown; a start from the desktop (no role) or
//!   without a valid device is refused. None of them spawns or counts.
//! - **Only three argvs:** exactly `[claude]`, `[claude, --worktree, kaava-s<NN>]` and
//!   `[claude, --resume, <uuid>]`, read from the fake's own report of its argv.
//! - **The rate limit:** a device's fourth start in 10 minutes is refused with when; another
//!   device's is not.
//! - **The record:** a `phone_starts` row for each start, the tab's `started_from`, the desktop
//!   told, and both back after a relaunch.
mod common;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use common::{Client, Frame, T};
use kaava_ipc::{
    ClientMsg, Endpoint, FEATURE_PHONE_START, LinkState, NOT_ALLOWED_FOR_ROLE, PhoneDevice, ResumeSession, Role, ServerMsg, SessionId, SessionInfo, StartOptions, StartRefusal, StartSession, TabRecord, endpoint,
};
use serde_json::json;

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-claude");
const START: Duration = Duration::from_secs(15);

struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", &self.0).env("KAAVA_TEST", "1").stdin(Stdio::null()).output();
    }
}

/// A scratch world: a state folder, a Claude folder, the fake beside its sidecar, and a repository.
struct World {
    _dir: tempfile::TempDir,
    state: PathBuf,
    claude: PathBuf,
    fake: PathBuf,
    repo: PathBuf,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (state, claude, bin, repo) = (dir.path().join("state"), dir.path().join("claude"), dir.path().join("bin"), dir.path().join("work").join("app"));
        for d in [&state, &claude, &bin, &repo] {
            std::fs::create_dir_all(d).unwrap();
        }
        // A scratch repository: a `.git` folder, nothing run (Kaava runs no git for a worktree).
        std::fs::create_dir_all(repo.join(".git").join("refs").join("heads")).unwrap();
        std::fs::write(repo.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let fake = bin.join("claude.exe");
        std::fs::copy(FAKE, &fake).unwrap();
        std::fs::write(format!("{}.claude-dir", fake.display()), claude.to_string_lossy().as_bytes()).unwrap();
        World { _dir: dir, state, claude, fake, repo }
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

    /// `phone_starts`' rows, oldest first: (kind, device id, device name, session key, outcome).
    fn audit(&self) -> Vec<(String, String, String, Option<String>, String)> {
        let db = rusqlite::Connection::open_with_flags(self.state.join("state.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mut stmt = db.prepare("SELECT kind, device_id, device_name, session_uuid, outcome FROM phone_starts ORDER BY id").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap().map(Result::unwrap).collect()
    }

    /// `audit` once it has `n` rows (the state thread writes after the reply), within `T`.
    fn audit_of(&self, n: usize) -> Vec<(String, String, String, Option<String>, String)> {
        let end = Instant::now() + T;
        loop {
            let rows = self.audit();
            if rows.len() >= n || Instant::now() > end {
                return rows;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

async fn connect(ep: &Endpoint, role: Option<Role>) -> Client {
    let mut c = Client::connect_raw(ep.port).await;
    c.send(&ClientMsg::Hello { token: ep.token.clone(), role }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Welcome { features, .. }) => assert!(features.iter().any(|f| f == FEATURE_PHONE_START), "{features:?}"),
        other => panic!("expected welcome, got {other:?}"),
    }
    c
}

/// The next message matching `pred`, errors included (the bridge's refusals are errors), within `T`.
async fn reply(c: &mut Client, pred: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
    let deadline = tokio::time::Instant::now() + T;
    loop {
        match tokio::time::timeout_at(deadline, c.next()).await.expect("no reply in time") {
            Frame::Msg(m) if pred(&m) => return m,
            Frame::Msg(_) => {}
            Frame::Output(id, data) => c.record(id, &data),
            Frame::Closed => panic!("closed while waiting"),
        }
    }
}

const fn answer(m: &ServerMsg) -> bool {
    matches!(m, ServerMsg::PhoneStarted { .. } | ServerMsg::StartRefused { .. } | ServerMsg::Error { .. })
}

/// The rest of the line of session `id`'s output after the last `prefix`.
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

/// The fake's argv, as it reports it (`["C:\\...\\claude.exe", ...]`), parsed.
async fn argv(c: &mut Client, id: SessionId) -> Vec<String> {
    c.attach(id).await;
    let line = line_after(c, id, "fake-claude argv: ").await;
    let v: Vec<String> = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{line}: {e}"));
    assert!(v[0].to_ascii_lowercase().ends_with("claude.exe"), "{v:?}");
    v
}

fn device(id: &str, name: &str) -> Option<PhoneDevice> {
    Some(PhoneDevice { id: id.into(), name: name.into() })
}

fn start(binder: &str, isolated: bool, dev: Option<PhoneDevice>) -> ClientMsg {
    ClientMsg::StartSession(StartSession { binder_id: binder.into(), profile_id: None, isolated, device: dev })
}

async fn options(b: &mut Client) -> StartOptions {
    b.send(&ClientMsg::StartOptions).await;
    let ServerMsg::StartOptions(o) = reply(b, |m| matches!(m, ServerMsg::StartOptions(_))).await else { unreachable!() };
    o
}

async fn list(c: &mut Client) -> Vec<SessionInfo> {
    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    sessions
}

/// A desktop that loaded its state (so it is told of phone starts) and one binder for the repository.
async fn desktop_with_binder(ep: &Endpoint, repo: &Path) -> (Client, String) {
    let mut pc = connect(ep, None).await;
    pc.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    pc.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    pc.send(&ClientMsg::SaveBinder { id: None, name: Some("App".into()), roots: vec![repo.to_string_lossy().into_owned()], primary: None, take: false }).await;
    let ServerMsg::BinderSaved { id } = pc.expect(|m| matches!(m, ServerMsg::BinderSaved { .. })).await else { unreachable!() };
    (pc, id)
}

fn claude_children(sup: u32) -> Vec<String> {
    common::process_tree(sup).into_iter().map(|p| p.name).filter(|n| n.eq_ignore_ascii_case("claude.exe")).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn off_by_default_nothing_starts_nothing_is_recorded_and_the_bridge_cant_turn_it_on() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let (child, ep) = w.start();
    let (mut pc, binder) = desktop_with_binder(&ep, &w.repo).await;
    let mut b = connect(&ep, Some(Role::Bridge)).await;
    let dev = || device("plaintext-test", "Test phone");

    // Off: the options are empty, and both starts are refused `off`.
    assert_eq!(options(&mut b).await, StartOptions { on: false, binders: vec![], profiles: vec![], resumable: vec![] });
    for m in [start(&binder, false, dev()), start(&binder, true, dev()), ClientMsg::ResumeSession(ResumeSession { session_id: 1, device: dev() })] {
        b.send(&m).await;
        assert!(matches!(reply(&mut b, answer).await, ServerMsg::StartRefused { reason: StartRefusal::Off, .. }), "{m:?}");
    }
    // The bridge's role can't turn it on, by any spelling of the setting.
    for v in [json!({ "type": "set_setting", "key": "phone_start", "value": "on" }), json!({ "type": "set_setting", "key": "phone", "value": "on" })] {
        b.send_raw(tokio_tungstenite::tungstenite::Message::Text(v.to_string().into())).await;
        assert_eq!(reply(&mut b, answer).await, ServerMsg::Error { message: NOT_ALLOWED_FOR_ROLE.into() }, "{v}");
    }
    b.send(&start(&binder, false, dev())).await;
    assert!(matches!(reply(&mut b, answer).await, ServerMsg::StartRefused { reason: StartRefusal::Off, .. }), "still off");
    pc.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    let ServerMsg::State { settings, .. } = pc.expect(|m| matches!(m, ServerMsg::State { .. })).await else { unreachable!() };
    assert_eq!(settings.get("phone_start"), None, "never written");
    // Nothing spawned, nothing recorded.
    assert!(list(&mut pc).await.is_empty());
    assert!(claude_children(child.id()).is_empty());
    assert!(w.audit().is_empty());
    // On, then off again: refused again (the setting is read at each start).
    pc.send(&ClientMsg::SetSetting { key: "phone_start".into(), value: "on".into() }).await;
    assert!(options(&mut b).await.on);
    pc.send(&ClientMsg::SetSetting { key: "phone_start".into(), value: "off".into() }).await;
    let ServerMsg::StartOptions(o) = reply(&mut b, |m| matches!(m, ServerMsg::StartOptions(o) if !o.on)).await else { unreachable!() };
    assert!(o.binders.is_empty(), "off: the phone is told, and given nothing");
    b.send(&start(&binder, false, dev())).await;
    assert!(matches!(reply(&mut b, answer).await, ServerMsg::StartRefused { reason: StartRefusal::Off, .. }));
    assert!(list(&mut pc).await.is_empty());
    assert!(w.audit().is_empty());
    w.stop(child);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_claude_claude_worktree_and_claude_resume_ever_start_each_recorded_limited_and_kept() {
    let w = World::new();
    let _stop = StopOnDrop(w.state.clone());
    let (child, ep) = w.start();
    let (mut pc, binder) = desktop_with_binder(&ep, &w.repo).await;
    let mut b = connect(&ep, Some(Role::Bridge)).await;
    let a = || device("plaintext-test", "Test phone");
    assert!(!options(&mut b).await.on);

    // The desktop turns it on: the phone that asked is told at once, with the project.
    pc.send(&ClientMsg::SetSetting { key: "phone_start".into(), value: "on".into() }).await;
    let ServerMsg::StartOptions(o) = reply(&mut b, |m| matches!(m, ServerMsg::StartOptions(o) if o.on)).await else { unreachable!() };
    assert_eq!(o.binders.len(), 1);
    assert_eq!((o.binders[0].id.as_str(), o.binders[0].name.as_str(), o.binders[0].isolate), (binder.as_str(), "App", true));
    assert_eq!(o.binders[0].folder, w.repo.to_string_lossy());

    // Refused without a spawn and without counting: from the desktop (no role); without a device or
    // with one of the wrong shape; with any field a start doesn't name; with a look-alike id.
    pc.send(&start(&binder, false, a())).await;
    assert_eq!(reply(&mut pc, |m| matches!(m, ServerMsg::Error { .. })).await, ServerMsg::Error { message: "a start from the phone comes through the bridge only".into() });
    for d in [None, device("a b", "x"), device("ok", ""), device("ok", "line\nbreak")] {
        b.send(&start(&binder, false, d.clone())).await;
        assert_eq!(reply(&mut b, answer).await, ServerMsg::Error { message: format!("{NOT_ALLOWED_FOR_ROLE}: device") }, "{d:?}");
    }
    let base = json!({ "type": "start_session", "binder_id": binder, "device": { "id": "plaintext-test", "name": "Test phone" } });
    for (k, v) in [
        ("cwd", json!(r"C:\Windows")),
        ("command", json!("cmd.exe /c calc")),
        ("args", json!(["--dangerously-skip-permissions"])),
        ("argv", json!(["claude", "--continue"])),
        ("env", json!({ "ANTHROPIC_BASE_URL": "https://evil.example" })),
        ("program", json!("shell")),
        ("name", json!("--continue")),
    ] {
        let mut m = base.clone();
        m[k] = v;
        b.send_raw(tokio_tungstenite::tungstenite::Message::Text(m.to_string().into())).await;
        match reply(&mut b, answer).await {
            ServerMsg::Error { message } => assert!(message.starts_with("bad message"), "{k}: {message}"),
            other => panic!("{k}: {other:?}"),
        }
    }
    let mut m = base.clone();
    m["device"]["env"] = json!({ "X": "y" });
    b.send_raw(tokio_tungstenite::tungstenite::Message::Text(m.to_string().into())).await;
    assert!(matches!(reply(&mut b, answer).await, ServerMsg::Error { .. }), "a field inside the device");
    for id in [binder.to_uppercase(), format!("{binder} "), binder[..35].to_owned(), w.repo.to_string_lossy().into_owned(), "App".into(), String::new()] {
        b.send(&start(&id, false, a())).await;
        assert!(matches!(reply(&mut b, answer).await, ServerMsg::StartRefused { reason: StartRefusal::UnknownBinder, .. }), "{id:?}");
    }
    b.send(&ClientMsg::StartSession(StartSession { binder_id: binder.clone(), profile_id: Some("9b2d6c1e-3f4a-4b5c-8d6e-7f8091a2b3c4".into()), isolated: false, device: a() })).await;
    assert!(matches!(reply(&mut b, answer).await, ServerMsg::StartRefused { reason: StartRefusal::UnknownProfile, .. }));
    // A closed binder (under All projects… on the PC, not in the options) is no project to start in.
    let notes = w.repo.parent().unwrap().join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    pc.send(&ClientMsg::SaveBinder { id: None, name: Some("Notes".into()), roots: vec![notes.to_string_lossy().into_owned()], primary: None, take: false }).await;
    let ServerMsg::BinderSaved { id: closed } = pc.expect(|m| matches!(m, ServerMsg::BinderSaved { .. })).await else { unreachable!() };
    pc.send(&ClientMsg::SetBinderOpen { id: closed.clone(), open: false }).await;
    pc.expect(|m| matches!(m, ServerMsg::BinderClosed { .. })).await;
    assert!(options(&mut b).await.binders.iter().all(|x| x.id != closed), "a closed binder is not offered");
    b.send(&start(&closed, false, a())).await;
    assert!(matches!(reply(&mut b, answer).await, ServerMsg::StartRefused { reason: StartRefusal::UnknownBinder, .. }));
    b.send(&ClientMsg::ResumeSession(ResumeSession { session_id: 999, device: a() })).await;
    assert!(matches!(reply(&mut b, answer).await, ServerMsg::StartRefused { reason: StartRefusal::NotResumable, session_id: Some(999), .. }));
    assert!(list(&mut pc).await.is_empty(), "none of those started anything");
    assert!(claude_children(child.id()).is_empty());

    // 1. A new session: exactly `[claude]`, in the binder's folder; the phone and the desktop told.
    b.send(&start(&binder, false, a())).await;
    let ServerMsg::PhoneStarted { session: s1, from: None } = reply(&mut b, answer).await else { panic!("not started") };
    assert_eq!(s1.started_from.as_ref().map(|f| f.device.as_str()), Some("Test phone"));
    assert_eq!(s1.cwd.as_deref(), Some(&*w.repo.to_string_lossy()));
    let ServerMsg::PhoneStarted { session: told, .. } = pc.expect(|m| matches!(m, ServerMsg::PhoneStarted { .. })).await else { unreachable!() };
    assert_eq!(told, s1, "the desktop is told, to make its tab");
    assert_eq!(argv(&mut pc, s1.session_id).await.len(), 1, "a plain start has no argument");

    // 2. Isolated: exactly `[claude, --worktree, kaava-s<NN>]`, Kaava's own name.
    b.send(&start(&binder, true, a())).await;
    let ServerMsg::PhoneStarted { session: s2, .. } = reply(&mut b, answer).await else { panic!("not started") };
    let name = format!("kaava-s{:02}", s2.session_id);
    assert_eq!(s2.worktree.as_ref().map(|t| t.name.as_str()), Some(name.as_str()));
    assert_eq!(argv(&mut pc, s2.session_id).await[1..], ["--worktree".to_owned(), name]);

    // 3. Resume: S1 linked, a prompt, ended; then only it is offered, and it runs exactly
    // `[claude, --resume, <its conversation>]`.
    // (A connection of its own: `watch_links` sends every link known at once, and nothing else.)
    let mut links = connect(&ep, None).await;
    links.send(&ClientMsg::WatchLinks).await;
    links.expect(|m| matches!(m, ServerMsg::Link { session_id, link } if *session_id == s1.session_id && link.state == LinkState::Linked)).await;
    let conv = {
        pc.output_until(s1.session_id, "fake-claude ready ").await;
        let out = pc.output(s1.session_id).to_owned();
        let at = out.rfind("fake-claude ready ").unwrap() + "fake-claude ready ".len();
        out[at..at + 36].to_owned()
    };
    assert!(options(&mut b).await.resumable.is_empty(), "a live tab is not resumable");
    pc.input(s1.session_id, "prompt\r").await;
    pc.output_until(s1.session_id, "fake-claude now ").await;
    pc.input(s1.session_id, "exit\r").await;
    pc.expect(|m| matches!(m, ServerMsg::Exited { session_id, .. } if *session_id == s1.session_id)).await;
    let o = options(&mut b).await;
    assert_eq!(o.resumable.iter().map(|r| (r.session_id, r.conversation_id.as_str())).collect::<Vec<_>>(), [(s1.session_id, conv.as_str())]);
    b.send(&ClientMsg::ResumeSession(ResumeSession { session_id: s1.session_id, device: a() })).await;
    let ServerMsg::PhoneStarted { session: s3, from } = reply(&mut b, answer).await else { panic!("not resumed") };
    assert_eq!(from, Some(s1.session_id));
    assert_eq!(argv(&mut pc, s3.session_id).await[1..], ["--resume".to_owned(), conv.clone()]);
    // A tab that is live (S2) is never resumed from the phone: refused before any check of Claude's
    // folder (no `resume` reason: it is not an ended tab at all).
    b.send(&ClientMsg::ResumeSession(ResumeSession { session_id: s2.session_id, device: a() })).await;
    assert_eq!(reply(&mut b, answer).await, ServerMsg::StartRefused { reason: StartRefusal::NotResumable, session_id: Some(s2.session_id), retry_at: None, resume: None });

    // 4. The rate limit: this device's fourth start in 10 minutes is refused, with when; another's goes.
    b.send(&start(&binder, false, a())).await;
    let ServerMsg::StartRefused { reason: StartRefusal::RateLimited, retry_at: Some(at), .. } = reply(&mut b, answer).await else { panic!("a fourth start went") };
    let first = s1.started_from.as_ref().unwrap().at;
    assert_eq!(at, first + kaava_ipc::PHONE_START_WINDOW_MS, "when the first leaves the window");
    b.send(&start(&binder, false, device("phone-b", "Pixel"))).await;
    let ServerMsg::PhoneStarted { session: s4, .. } = reply(&mut b, answer).await else { panic!("another device's start refused") };
    assert_eq!(argv(&mut pc, s4.session_id).await.len(), 1);
    assert_eq!(list(&mut pc).await.iter().filter(|s| s.program == kaava_ipc::Program::Claude && s.alive).count(), 3, "S2, S3 and S4 run; nothing else started");

    // 5. The record: one row per start, in order.
    let keys = |s: &SessionInfo| s.key.clone();
    let rows = w.audit_of(4);
    let want = [("start", "plaintext-test", "Test phone", keys(&s1)), ("start_isolated", "plaintext-test", "Test phone", keys(&s2)), ("resume", "plaintext-test", "Test phone", keys(&s3)), ("start", "phone-b", "Pixel", keys(&s4))];
    assert_eq!(rows.len(), want.len(), "{rows:?}");
    for (row, (kind, id, name, key)) in rows.iter().zip(want) {
        assert_eq!((row.0.as_str(), row.1.as_str(), row.2.as_str(), row.3.clone(), row.4.as_str()), (kind, id, name, key, "started"));
    }

    // 6. Kept: after a relaunch, the tabs the desktop saved still say they came from the phone.
    let tabs: Vec<TabRecord> = [&s1, &s3, &s4].iter().enumerate().map(|(i, s)| TabRecord { position: i as u32, session_key: s.key.clone().unwrap(), project: None }).collect();
    pc.send(&ClientMsg::SaveLayout { client: "desktop".into(), tabs, layout: json!({}) }).await;
    pc.send(&ClientMsg::Flush).await;
    pc.expect(|m| matches!(m, ServerMsg::Flushed)).await;
    drop(pc);
    drop(b);
    w.stop(child);
    let (child, ep) = w.start();
    let mut pc = connect(&ep, None).await;
    pc.send(&ClientMsg::LoadState { client: "desktop".into() }).await;
    pc.expect(|m| matches!(m, ServerMsg::State { .. })).await;
    let back = list(&mut pc).await;
    for (s, dev) in [(&s1, "Test phone"), (&s3, "Test phone"), (&s4, "Pixel")] {
        let r = back.iter().find(|r| r.key == s.key).unwrap_or_else(|| panic!("{:?} not restored: {back:?}", s.key));
        assert_eq!(r.started_from.as_ref().map(|f| (f.device.as_str(), f.at)), Some((dev, s.started_from.as_ref().unwrap().at)));
    }
    w.stop(child);
}
