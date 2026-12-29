//! Kaava Remote, live (docs/design/phone-remote, section 10): a real shell in a supervisor, the PC's
//! client attached to it, and a phone's connection (`role: "bridge"`, sending what `kaava-bridge`
//! forwards). The phone sees the tab, types into it, borrows its size and gives it back; a flood
//! costs it little; switched off, it gets nothing more.
mod common;

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use common::{Client, Frame, guard};
use kaava_ipc::{ClientMsg, Program, RemoteGuard, RemoteInput, RemoteItem, RemoteKey, RemoteRefusal, RemoteView, Role, ServerMsg, SessionId};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify, time::Instant};

const TOKEN: &str = "secret";
const T: Duration = Duration::from_secs(20);

struct Pc {
    port: u16,
    manager: Arc<SessionManager>,
    c: Client,
    tab: SessionId,
    _dir: tempfile::TempDir,
}

impl Drop for Pc {
    fn drop(&mut self) {
        self.manager.kill_all();
    }
}

/// A supervisor with Remote on and one PowerShell tab, 100 x 30, at its prompt on the PC.
async fn pc() -> Pc {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("state")).unwrap();
    let store = Arc::new(kaava_supervisor::state::Store::open(&dir.path().join("state")).unwrap());
    let manager = Arc::new(SessionManager::new(1 << 20).with_store(store).unwrap());
    tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect(port, TOKEN).await;
    manager.set_phone_remote(true);
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(work.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    c.attach(session.session_id).await;
    c.output_until(session.session_id, "work>").await;
    // A short prompt: one longer than the phone is wide leaves scraps on its line when the size
    // changes (the console and the terminal wrap it differently), on the PC as on the phone.
    c.send(&ClientMsg::Input { session_id: session.session_id, data: "function prompt { 'now' + '> ' }\r".into() }).await;
    c.output_until(session.session_id, "now>").await;
    Pc { port, manager, c, tab: session.session_id, _dir: dir }
}

struct Phone {
    c: Client,
    tab: SessionId,
    rows: BTreeMap<u64, String>,
    view: Option<RemoteView>,
    /// Bytes of views, as JSON.
    bytes: usize,
    views: usize,
}

impl Phone {
    async fn new(pc: &Pc) -> Self {
        let mut c = Client::connect_raw(pc.port).await;
        c.send(&ClientMsg::Hello { token: TOKEN.into(), role: Some(Role::Bridge) }).await;
        assert!(matches!(c.next().await, Frame::Msg(ServerMsg::Welcome { features, .. }) if features.iter().any(|f| f == kaava_ipc::FEATURE_PHONE_REMOTE)));
        Phone { c, tab: pc.tab, rows: BTreeMap::new(), view: None, bytes: 0, views: 0 }
    }
    async fn open(&mut self) {
        self.c.send(&ClientMsg::ViewOpen { session_id: self.tab, lines: 200 }).await;
    }
    /// The next message, a view taken (and acknowledged) on the way.
    async fn next(&mut self, until: Instant) -> Option<ServerMsg> {
        let m = match tokio::time::timeout_at(until, self.c.next()).await.ok()? {
            Frame::Msg(m) => m,
            other => panic!("the phone got {other:?}"),
        };
        if let ServerMsg::View(v) = &m {
            self.bytes += serde_json::to_string(&m).unwrap().len();
            self.views += 1;
            if v.full {
                self.rows.clear();
            }
            for r in &v.changed {
                let mut text = String::new();
                for run in &r.runs {
                    text.extend(std::iter::repeat_n(' ', usize::from(run.0).saturating_sub(text.chars().count())));
                    text.push_str(&run.3);
                }
                self.rows.insert(r.at, text);
            }
            self.view = Some((**v).clone());
            self.c.send(&ClientMsg::ViewAck { session_id: self.tab, seq: v.seq }).await;
        }
        Some(m)
    }
    async fn expect(&mut self, what: &str, f: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
        let until = Instant::now() + T;
        loop {
            match self.next(until).await {
                Some(m) if f(&m) => return m,
                Some(_) => {}
                None => panic!("no {what}; the phone shows: {:#?}", self.rows),
            }
        }
    }
    async fn sees(&mut self, what: &str, f: impl Fn(&Phone) -> bool) {
        let until = Instant::now() + T;
        while !f(self) {
            assert!(self.next(until).await.is_some(), "never {what}; the phone shows: {:#?} {:?}", self.rows.iter().rev().take(40).collect::<Vec<_>>(), self.view.as_ref().map(|v| (v.seq, v.top, v.fast)));
        }
    }
    fn shows(&self, line: &str) -> bool {
        self.rows.values().any(|r| r == line)
    }
    async fn run(&mut self, id: &str, text: &str) {
        let r = RemoteInput { session_id: self.tab, id: id.into(), items: vec![RemoteItem::Paste { text: text.into(), enter: true, lines: false }], guard: RemoteGuard { rows: vec![], not_asking: true }, photos: vec![] };
        self.c.send(&ClientMsg::RemoteInput(r)).await;
        self.expect("answer to the typing", |m| matches!(m, ServerMsg::RemoteInputOk { id: i } if i == id)).await;
    }
    fn width(&self) -> (u16, bool) {
        self.view.as_ref().map_or((0, false), |v| (v.cols, v.phone))
    }
}

/// The phone opens the tab, runs a line and reads its output; a flood is stopped with Ctrl C and
/// costs it little; off, its view ends and nothing is taken any more.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_sees_a_tab_types_into_it_and_stops_a_flood() {
    let mut pc = pc().await;
    let mut p = Phone::new(&pc).await;
    p.open().await;
    p.sees("the prompt", |p| p.rows.values().any(|r| r.starts_with("now>"))).await;
    assert!(p.view.as_ref().unwrap().full);
    p.run("r1", "echo ('phone' + '-says-hi')").await;
    p.sees("the output", |p| p.shows("phone-says-hi")).await;
    pc.c.output_until(pc.tab, "phone-says-hi").await;

    p.run("r2", "$i = 0; while ($true) { $i++; \"flood $i \" + ('x' * 60) }").await;
    p.sees("the flood", |p| p.rows.values().any(|r| r.starts_with("flood "))).await;
    (p.bytes, p.views) = (0, 0);
    let until = Instant::now() + Duration::from_secs(3);
    while p.next(until).await.is_some() {}
    assert!(p.views <= 32, "{} pictures in 3 s", p.views);
    assert!(p.bytes < 700_000, "{} bytes in 3 s", p.bytes);
    p.c.send(&ClientMsg::RemoteInput(RemoteInput { session_id: pc.tab, id: "r3".into(), items: vec![RemoteItem::Key { name: RemoteKey::CtrlC }], guard: RemoteGuard::default(), photos: vec![] })).await;
    p.expect("answer to Ctrl C", |m| matches!(m, ServerMsg::RemoteInputOk { id } if id == "r3")).await;
    // Back at its prompt (what is typed before that, Windows throws away with the Ctrl C), and no
    // longer said to be printing fast.
    p.sees("the prompt back", |p| p.rows.values().rfind(|r| !r.is_empty()).is_some_and(|r| r.starts_with("now>")) && !p.view.as_ref().unwrap().fast).await;
    p.run("r4", "echo ('stopped' + '-now')").await;
    p.sees("the next command's output", |p| p.shows("stopped-now")).await;

    pc.manager.set_phone_remote(false);
    while p.next(Instant::now() + Duration::from_millis(300)).await.is_some() {}
    pc.c.send(&ClientMsg::Input { session_id: pc.tab, data: "echo more\r".into() }).await;
    assert!(p.next(Instant::now() + Duration::from_secs(1)).await.is_none(), "a view after it was switched off");
    p.c.send(&ClientMsg::WatchWorkspace).await;
    p.expect("a word that it is off", |m| matches!(m, ServerMsg::RemoteOff)).await;
    p.open().await;
    p.expect("a refusal", |m| matches!(m, ServerMsg::ViewRefused { reason: RemoteRefusal::Off, .. })).await;
    p.c.send(&ClientMsg::SizeTake { session_id: pc.tab, cols: 49, rows: 30 }).await;
    p.expect("a refusal", |m| matches!(m, ServerMsg::SizeRefused { reason: RemoteRefusal::Off, .. })).await;
}

/// The size: the phone's while it holds it, whatever the PC's window asks for meanwhile; the PC's
/// last wish once it is used there, the phone has gone for the grace, or Remote is switched off. The
/// program (the shell, asked) has it each time, and the PC's client is told in its stream.
#[tokio::test(flavor = "multi_thread")]
async fn the_phone_borrows_a_tabs_size_and_the_pc_always_gets_it_back() {
    async fn told(pc: &mut Pc, cols: u16, phone: bool) {
        pc.c.expect(|m| matches!(m, ServerMsg::Sized { cols: c, phone: p, .. } if (*c, *p) == (cols, phone))).await;
    }
    async fn asked(p: &mut Phone, id: &str, cols: u16) {
        p.run(id, &format!("echo ('{id}=' + $Host.UI.RawUI.WindowSize.Width)")).await;
        let want = format!("{id}={cols}");
        p.sees(&want, |p| p.shows(&want)).await;
    }
    let mut pc = pc().await;
    let tab = pc.tab;
    pc.manager.set_size_grace(Duration::from_secs(1));
    let mut p = Phone::new(&pc).await;
    p.open().await;
    p.sees("the tab at the PC's size", |p| p.view.is_some() && p.width() == (100, false)).await;
    let take = ClientMsg::SizeTake { session_id: tab, cols: 49, rows: 32 };
    p.c.send(&take).await;
    p.expect("the size", |m| matches!(m, ServerMsg::Sized { cols: 49, rows: 32, phone: true, .. })).await;
    told(&mut pc, 49, true).await;
    asked(&mut p, "a", 49).await;
    assert_eq!(p.width(), (49, true));

    // The PC's window changes: kept, not applied, and the PC is told what the size is.
    pc.c.send(&ClientMsg::Resize { session_id: tab, cols: 120, rows: 40 }).await;
    told(&mut pc, 49, true).await;
    asked(&mut p, "b", 49).await;
    // Used at the PC: its last wish at once.
    pc.c.send(&ClientMsg::SizeRelease { session_id: tab }).await;
    told(&mut pc, 120, false).await;
    p.sees("the PC's size", |p| p.width() == (120, false)).await;
    asked(&mut p, "c", 120).await;

    // The phone goes and comes back within the grace: it still holds the size.
    p.c.send(&take).await;
    told(&mut pc, 49, true).await;
    drop(p);
    let mut p = Phone::new(&pc).await;
    p.open().await;
    p.sees("the tab, still fitted", |p| p.view.is_some() && p.width() == (49, true)).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    asked(&mut p, "d", 49).await;
    // Gone for longer: the PC's again.
    drop(p);
    told(&mut pc, 120, false).await;

    // Switched off while a phone holds it: at once.
    let mut p = Phone::new(&pc).await;
    p.open().await;
    p.c.send(&ClientMsg::SizeTake { session_id: tab, cols: 1, rows: 1 }).await;
    p.expect("the least size", |m| matches!(m, ServerMsg::Sized { cols: 20, rows: 5, phone: true, .. })).await;
    pc.manager.set_phone_remote(false);
    told(&mut pc, 120, false).await;
}

/// The desktop says its projects and names; a phone is told them without the folders, starts a shell
/// in one (in its folder, at the phone's size) and closes it. The desktop hears of both. A project
/// nobody named starts nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_finds_the_desktops_tabs_starts_one_and_closes_it() {
    use kaava_ipc::{RemoteKind, RemoteProject, RemoteTab, RemoteWorkspace};
    let mut pc = pc().await;
    let folder = pc._dir.path().join("work").to_string_lossy().into_owned();
    let shop = |name: &str| RemoteWorkspace { projects: vec![RemoteProject { id: "p1".into(), name: "shop".into(), folder: Some(folder.clone()), color: None, tabs: vec![RemoteTab { session_id: pc.tab, name: name.into(), gives: vec![], critic: None }] }], ..RemoteWorkspace::default() };
    let (first, renamed) = (shop("Checkout"), shop("Checkout form"));
    pc.c.send(&ClientMsg::Workspace(first)).await;
    pc.c.send(&ClientMsg::List).await;
    pc.c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;

    let mut p = Phone::new(&pc).await;
    p.c.send(&ClientMsg::WatchWorkspace).await;
    let named = |want: &'static str| move |m: &ServerMsg| matches!(m, ServerMsg::Workspace(w) if w.projects[0].tabs[0].name == want && w.projects[0].folder.is_none());
    p.expect("the names, no folder", named("Checkout")).await;
    pc.c.send(&ClientMsg::Workspace(renamed)).await;
    p.expect("the new name", named("Checkout form")).await;

    let start = |id: &str, project: &str| ClientMsg::RemoteStart { id: id.into(), project: project.into(), kind: RemoteKind::Shell, cols: 49, rows: 30 };
    p.c.send(&start("s1", "nowhere")).await;
    p.expect("a refusal", |m| matches!(m, ServerMsg::RemoteStartRefused { id, reason: RemoteRefusal::NoProject } if id == "s1")).await;
    p.c.send(&start("s2", "p1")).await;
    let ServerMsg::RemoteStarted { session, .. } = p.expect("the new tab", |m| matches!(m, ServerMsg::RemoteStarted { id, .. } if id == "s2")).await else { unreachable!() };
    let new = session.session_id;
    pc.c.expect(|m| matches!(m, ServerMsg::RemoteStarted { project, session, .. } if project == "p1" && session.session_id == new)).await;
    p.tab = new;
    p.open().await;
    p.sees("its folder", |p| p.width().0 == 49 && p.rows.values().cloned().collect::<String>().contains(r"\work>")).await;

    p.c.send(&ClientMsg::RemoteClose { session_id: new }).await;
    p.expect("its end", |m| matches!(m, ServerMsg::RemoteClosed { session_id } if *session_id == new)).await;
    pc.c.expect(|m| matches!(m, ServerMsg::RemoteClosed { session_id } if *session_id == new)).await;
    pc.c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = pc.c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    assert_eq!(sessions.iter().map(|s| s.session_id).collect::<Vec<_>>(), [pc.tab], "gone from the list");
}

/// What a phone does is in the PC's record: when, which phone, which tab; never what it typed. A refused
/// line is not in it, and the record is not a phone's to read.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_phone_does_is_recorded_and_never_what_it_typed() {
    use kaava_ipc::{PhoneDevice, RemoteAct, RemoteProject, RemoteTab, RemoteWorkspace};
    let mut pc = pc().await;
    let tabs = vec![RemoteTab { session_id: pc.tab, name: "server".into(), gives: vec![], critic: None }];
    pc.c.send(&ClientMsg::Workspace(RemoteWorkspace { projects: vec![RemoteProject { id: "p".into(), name: "shop".into(), folder: None, color: None, tabs }], ..RemoteWorkspace::default() })).await;
    let mut p = Phone::new(&pc).await;
    p.c.send(&ClientMsg::RemoteDevice { device: PhoneDevice { id: "a".into(), name: "iPhone".into() } }).await;
    p.expect("let in", |m| matches!(m, ServerMsg::RemoteUnlocked { .. })).await;
    p.run("r1", "echo very-secret").await;
    let first = pc.c.expect(|m| matches!(m, ServerMsg::RemoteDid(_))).await;
    p.run("r2", "echo again").await;
    let second = pc.c.expect(|m| matches!(m, ServerMsg::RemoteDid(_))).await;
    let (ServerMsg::RemoteDid(a), ServerMsg::RemoteDid(b)) = (first, second) else { unreachable!() };
    assert_eq!((a.act, a.phone.as_str(), a.tab.as_str(), a.session_id, a.count), (RemoteAct::Typed, "iPhone", "server", Some(pc.tab), 1));
    assert_eq!((b.id, b.at, b.count), (a.id, a.at, 2), "typed together: one entry");
    // Refused: the screen it answers is not there.
    let guard = RemoteGuard { rows: vec![kaava_ipc::GuardRow { row: 0, text: "not on the screen".into() }], not_asking: false };
    p.c.send(&ClientMsg::RemoteInput(RemoteInput { session_id: pc.tab, id: "r3".into(), items: vec![RemoteItem::Key { name: RemoteKey::Enter }], guard, photos: vec![] })).await;
    p.expect("a refusal", |m| matches!(m, ServerMsg::RemoteInputRefused { .. })).await;
    p.c.send(&ClientMsg::RemoteLog { clear: true }).await;
    p.expect("not for a phone", |m| matches!(m, ServerMsg::Error { .. })).await;
    p.c.send(&ClientMsg::RemoteClose { session_id: pc.tab }).await;
    pc.c.expect(|m| matches!(m, ServerMsg::RemoteClosed { .. })).await;
    pc.c.send(&ClientMsg::RemoteLog { clear: false }).await;
    let ServerMsg::RemoteLog { entries } = pc.c.expect(|m| matches!(m, ServerMsg::RemoteLog { .. })).await else { unreachable!() };
    assert_eq!(entries.iter().map(|d| (d.act, d.count)).collect::<Vec<_>>(), [(RemoteAct::Closed, 1), (RemoteAct::Typed, 2)], "the newest first");
    assert!(!serde_json::to_string(&entries).unwrap().contains("secret"));
}

/// A phone's task reaches the desktop only with words the desktop's own dialog would take, from a tab
/// that gives one, while Remote is on and the window is there; what was given is in the PC's record,
/// without its words. The desktop's own messages are not a phone's to send.
#[tokio::test(flavor = "multi_thread")]
async fn a_phones_task_is_checked_then_opened_by_the_desktop() {
    use kaava_ipc::{PhoneDevice, RemoteAct, RemoteProject, RemoteTab, RemoteWorkspace};
    async fn answer(p: &mut Phone, m: ClientMsg) -> (String, Option<u64>, Option<RemoteRefusal>) {
        p.c.send(&m).await;
        let ServerMsg::TaskGiven { id, task, refused } = p.expect("an answer", |m| matches!(m, ServerMsg::TaskGiven { .. })).await else { unreachable!() };
        (id, task, refused)
    }
    let mut pc = pc().await;
    let give = |id: &str, tab: SessionId, agent: &str, text: &str| ClientMsg::TaskGive { id: id.into(), session_id: tab, agent: agent.into(), text: text.into() };
    let mut p = Phone::new(&pc).await;
    p.c.send(&ClientMsg::RemoteDevice { device: PhoneDevice { id: "a".into(), name: "iPhone".into() } }).await;
    p.expect("let in", |m| matches!(m, ServerMsg::RemoteUnlocked { .. })).await;
    assert_eq!(answer(&mut p, give("w", pc.tab, "codex", "Add tests")).await, ("w".into(), None, Some(RemoteRefusal::NoWindow)));

    let tabs = vec![RemoteTab { session_id: pc.tab, name: "server".into(), gives: vec!["codex".into()], critic: None }];
    pc.c.send(&ClientMsg::Workspace(RemoteWorkspace { projects: vec![RemoteProject { id: "p".into(), name: "shop".into(), folder: None, color: None, tabs }], ..RemoteWorkspace::default() })).await;
    pc.c.send(&ClientMsg::List).await;
    pc.c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
    let long = "x".repeat(100_000);
    for (what, m, want) in [
        ("no words", give("b1", pc.tab, "codex", "  "), ("b1", RemoteRefusal::Bad)),
        ("a flag", give("b2", pc.tab, "codex", "--yolo"), ("b2", RemoteRefusal::Bad)),
        ("a control character", give("b3", pc.tab, "codex", "a\u{1b}[2J"), ("b3", RemoteRefusal::Bad)),
        ("too long", give("b4", pc.tab, "codex", &long), ("b4", RemoteRefusal::Bad)),
        ("no id", give("", pc.tab, "codex", "Add tests"), ("", RemoteRefusal::Bad)),
        ("an id of other characters", give("a b\n", pc.tab, "codex", "Add tests"), ("", RemoteRefusal::Bad)),
        ("a session that is no tab", give("b5", 9999, "codex", "Add tests"), ("b5", RemoteRefusal::NoSession)),
        ("an agent not offered", give("b6", pc.tab, "claude", "Add tests"), ("b6", RemoteRefusal::NoTask)),
        ("no agent at all", give("b7", pc.tab, "cmd /c x", "Add tests"), ("b7", RemoteRefusal::NoTask)),
    ] {
        assert_eq!(answer(&mut p, m).await, (want.0.into(), None, Some(want.1)), "{what}");
    }
    // Only its number names a task, and only the desktop may do the rest.
    p.c.send(&ClientMsg::TaskSee { task: 77 }).await;
    p.expect("no such task", |m| matches!(m, ServerMsg::TaskSeen { task: 77, changes: None, why: Some(_), .. })).await;
    for m in [
        ClientMsg::SpawnTask { agent: "codex".into(), cwd: "C:\\".into(), cols: 80, rows: 24, text: "x y".into() },
        ClientMsg::TaskLook { copy: "C:\\".into(), diff: true },
        ClientMsg::TaskBring { copy: "C:\\".into(), tree: "0".into() },
        ClientMsg::TaskRemove { copy: "C:\\".into(), lose: true },
        ClientMsg::TaskTaken { ask: 1, task: Some(1) },
    ] {
        p.c.send(&m).await;
        p.expect("not for a phone", |m| matches!(m, ServerMsg::Error { .. })).await;
    }

    p.c.send(&give("t1", pc.tab, "codex", "Add very-secret tests")).await;
    // The first thing the desktop is asked: nothing refused above reached it.
    let ServerMsg::TaskAsked { ask, session_id, agent, text } = pc.c.expect(|m| matches!(m, ServerMsg::TaskAsked { .. })).await else { unreachable!() };
    assert_eq!((session_id, agent.as_str(), text.as_str()), (pc.tab, "codex", "Add very-secret tests"));
    pc.c.send(&ClientMsg::TaskTaken { ask, task: Some(5) }).await;
    let ServerMsg::TaskGiven { id, task, refused } = p.expect("given", |m| matches!(m, ServerMsg::TaskGiven { .. })).await else { unreachable!() };
    assert_eq!((id.as_str(), task, refused), ("t1", Some(5), None));
    let ServerMsg::RemoteDid(d) = pc.c.expect(|m| matches!(m, ServerMsg::RemoteDid(_))).await else { unreachable!() };
    assert_eq!((d.act, d.phone.as_str(), d.tab.as_str()), (RemoteAct::Started, "iPhone", "a task from server"));

    pc.manager.set_phone_remote(false);
    assert_eq!(answer(&mut p, give("off", pc.tab, "codex", "Add tests")).await.2, Some(RemoteRefusal::Off));
}

/// "Build, then critique" from a phone reaches the desktop once, with its answer and its own reason
/// passed back; the end is told in the desktop's words without a folder; Stop names the one it stops.
/// Nothing of it is a phone's to say itself, and with Remote off nothing reaches the desktop.
#[tokio::test(flavor = "multi_thread")]
async fn a_critique_from_a_phone_is_the_desktops_to_begin_and_begins_once() {
    use kaava_ipc::{DuoKind, PhoneDevice, RemoteAct, RemoteDuo, RemoteProject, RemoteTab, RemoteWorkspace};
    let mut pc = pc().await;
    let me = |id: &str| ClientMsg::RemoteDevice { device: PhoneDevice { id: id.into(), name: "iPhone".into() } };
    let start = |id: &str, tab: SessionId, text: &str| ClientMsg::DuoStart { id: id.into(), session_id: tab, with: None, kind: DuoKind::Critique, text: text.into() };
    async fn answer(p: &mut Phone) -> (String, Option<RemoteRefusal>, Option<String>) {
        let ServerMsg::DuoStarted { id, refused, why } = p.expect("an answer", |m| matches!(m, ServerMsg::DuoStarted { .. })).await else { unreachable!() };
        (id, refused, why)
    }
    let mut p = Phone::new(&pc).await;
    p.c.send(&me("a")).await;
    p.expect("let in", |m| matches!(m, ServerMsg::RemoteUnlocked { .. })).await;
    p.c.send(&start("w", pc.tab, "x")).await;
    assert_eq!(answer(&mut p).await, ("w".into(), Some(RemoteRefusal::NoWindow), None));

    let tab = pc.tab;
    let window = |duos| {
        let tabs = vec![RemoteTab { session_id: tab, name: "server".into(), gives: vec![], critic: Some("codex".into()) }];
        ClientMsg::Workspace(RemoteWorkspace { projects: vec![RemoteProject { id: "p".into(), name: "shop".into(), folder: None, color: None, tabs }], duo: true, duos, ..RemoteWorkspace::default() })
    };
    pc.c.send(&window(vec![])).await;
    pc.c.send(&ClientMsg::List).await;
    pc.c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
    for (m, want) in [(start("b1", tab, " "), RemoteRefusal::Bad), (start("b2", tab, "a\u{1b}[2J"), RemoteRefusal::Bad), (start("b3", 9999, "x"), RemoteRefusal::NoSession)] {
        p.c.send(&m).await;
        assert_eq!(answer(&mut p).await.1, Some(want));
    }
    p.c.send(&ClientMsg::DuoTaken { ask: 1, why: None }).await;
    p.expect("not for a phone", |m| matches!(m, ServerMsg::Error { .. })).await;

    // The connection drops after asking; the same phone asks again on a new one.
    p.c.send(&start("d1", tab, "Add a very-secret limit")).await;
    let ServerMsg::DuoAsked { ask, session_id, with, kind, text } = pc.c.expect(|m| matches!(m, ServerMsg::DuoAsked { .. })).await else { unreachable!() };
    assert_eq!((session_id, with, kind, text.as_str()), (tab, None, DuoKind::Critique, "Add a very-secret limit"), "the first the desktop is asked");
    drop(p);
    let mut p = Phone::new(&pc).await;
    p.c.send(&me("a")).await;
    p.expect("let in", |m| matches!(m, ServerMsg::RemoteUnlocked { .. })).await;
    p.c.send(&start("d1", tab, "Add a very-secret limit")).await;
    p.c.send(&ClientMsg::WatchWorkspace).await;
    p.expect("the workspace", |m| matches!(m, ServerMsg::Workspace(w) if w.duo && w.open && w.projects[0].tabs[0].critic.as_deref() == Some("codex"))).await;
    pc.c.send(&ClientMsg::DuoTaken { ask, why: None }).await;
    assert_eq!(answer(&mut p).await, ("d1".into(), None, None));
    let asked_again = std::cell::Cell::new(false);
    let did = pc.c.expect(|m| { asked_again.set(asked_again.get() || matches!(m, ServerMsg::DuoAsked { .. })); matches!(m, ServerMsg::RemoteDid(_)) }).await;
    assert!(!asked_again.get(), "asked twice, begun once");
    let ServerMsg::RemoteDid(d) = did else { unreachable!() };
    assert_eq!((d.act, d.phone.as_str(), d.tab.as_str()), (RemoteAct::Started, "iPhone", "a critique in server"));

    p.c.send(&ClientMsg::DuoStop { run: 7 }).await;
    // The next the desktop hears of this: the Stop, so the second ask never reached it.
    let ServerMsg::DuoStopAsked { run } = pc.c.expect(|m| { assert!(!matches!(m, ServerMsg::DuoAsked { .. })); matches!(m, ServerMsg::DuoStopAsked { .. }) }).await else { unreachable!() };
    assert_eq!(run, 7);
    pc.c.send(&window(vec![RemoteDuo { run: 7, tabs: vec![tab], on: false, words: "Stopped".into(), more: Some("C:\\work\\shop is gone".into()), at: Some(1) }])).await;
    p.expect("the end", |m| matches!(m, ServerMsg::Workspace(w) if w.duos.len() == 1 && w.duos[0].words == "Stopped" && w.duos[0].more.is_none())).await;

    // The desktop's own refusal, in its words.
    p.c.send(&start("d2", tab, "Another")).await;
    let ServerMsg::DuoAsked { ask, .. } = pc.c.expect(|m| matches!(m, ServerMsg::DuoAsked { .. })).await else { unreachable!() };
    pc.c.send(&ClientMsg::DuoTaken { ask, why: Some("Claude is still working. Start this once it is done.".into()) }).await;
    assert_eq!(answer(&mut p).await, ("d2".into(), Some(RemoteRefusal::Failed), Some("Claude is still working. Start this once it is done.".into())));

    pc.manager.set_phone_remote(false);
    p.c.send(&start("off", tab, "x")).await;
    assert_eq!(answer(&mut p).await.1, Some(RemoteRefusal::Off));
    p.c.send(&ClientMsg::DuoStop { run: 7 }).await;
    p.expect("off", |m| matches!(m, ServerMsg::RemoteOff)).await;
}

/// With a PIN set, a phone is answered nothing but that it is locked, reads included, until it says
/// the PIN; back within five minutes it is not asked. The desktop is told which phones are there.
#[tokio::test(flavor = "multi_thread")]
async fn a_locked_phone_sees_and_types_nothing() {
    use kaava_ipc::{PhoneDevice, RemoteWorkspace};
    let mut pc = pc().await;
    pc.c.send(&ClientMsg::Workspace(RemoteWorkspace::default())).await;
    let device = |id: &str| ClientMsg::RemoteDevice { device: PhoneDevice { id: id.into(), name: "iPhone".into() } };
    let mut p = Phone::new(&pc).await;
    p.c.send(&device("a")).await;
    p.expect("let in, no PIN", |m| matches!(m, ServerMsg::RemoteUnlocked { pin: false })).await;
    pc.c.expect(|m| matches!(m, ServerMsg::RemotePhones { names, pin: false } if *names == ["iPhone"])).await;
    p.c.send(&ClientMsg::RemotePin { pin: Some("481516".into()), old: None }).await;
    p.expect("the PIN set", |m| matches!(m, ServerMsg::RemoteUnlocked { pin: true })).await;
    drop(p);
    pc.c.expect(|m| matches!(m, ServerMsg::RemotePhones { names, pin: true } if names.is_empty())).await;
    // The same phone, back at once: not asked.
    let mut p = Phone::new(&pc).await;
    p.c.send(&device("a")).await;
    p.expect("let in again", |m| matches!(m, ServerMsg::RemoteUnlocked { pin: true })).await;

    // Another phone: locked, whatever it sends, even before it has said who it is.
    let mut q = Phone::new(&pc).await;
    let typing = ClientMsg::RemoteInput(RemoteInput { session_id: pc.tab, id: "q".into(), items: vec![RemoteItem::Text { text: "never".into() }], guard: RemoteGuard::default(), photos: vec![] });
    q.c.send(&ClientMsg::List).await;
    q.c.send(&typing).await;
    q.c.send(&device("b")).await;
    q.expect("the first word: locked", |m| if matches!(m, ServerMsg::RemoteLocked { tries: 5 }) { true } else { panic!("{m:?}") }).await;
    for m in [ClientMsg::List, ClientMsg::WatchSignals, ClientMsg::WatchWorkspace, ClientMsg::ViewOpen { session_id: pc.tab, lines: 10 }, typing, ClientMsg::TaskSee { task: 1 }, ClientMsg::TaskGive { id: "t".into(), session_id: pc.tab, agent: "codex".into(), text: "never".into() }, ClientMsg::DuoStart { id: "d".into(), session_id: pc.tab, with: None, kind: kaava_ipc::DuoKind::Critique, text: "never".into() }, ClientMsg::DuoStop { run: 1 }, ClientMsg::RemoteClose { session_id: pc.tab }, ClientMsg::RemotePin { pin: None, old: None }] {
        q.c.send(&m).await;
        q.expect("locked still", |m| if matches!(m, ServerMsg::RemoteLocked { tries: 5 }) { true } else { panic!("{m:?}") }).await;
    }
    q.c.send(&ClientMsg::RemoteUnlock { pin: "000000".into() }).await;
    q.expect("a try less", |m| matches!(m, ServerMsg::RemoteLocked { tries: 4 })).await;
    q.c.send(&ClientMsg::RemoteUnlock { pin: "481516".into() }).await;
    q.expect("let in", |m| matches!(m, ServerMsg::RemoteUnlocked { pin: true })).await;
    q.open().await;
    q.sees("the prompt", |p| p.rows.values().any(|r| r.starts_with("now>"))).await;
    assert!(!q.rows.values().any(|r| r.contains("never")), "typed while locked: {:?}", q.rows);
}

/// 2026-12-29, must fail: whoever held an unlocked phone could set another PIN, or none; and a PIN that
/// could not be saved was told as set, and gone at the next start. A phone says the PIN there is; a
/// wrong one is a try, the last of them shuts it out; the desktop says none, and lets it in again.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_changes_the_pin_only_by_the_one_there_is_and_once_it_is_saved() {
    use kaava_ipc::{PhoneDevice, PinRefusal};
    let mut pc = pc().await;
    let mut p = Phone::new(&pc).await;
    p.c.send(&ClientMsg::RemoteDevice { device: PhoneDevice { id: "a".into(), name: "iPhone".into() } }).await;
    p.expect("let in, no PIN", |m| matches!(m, ServerMsg::RemoteUnlocked { pin: false })).await;
    async fn set(p: &mut Phone, pin: Option<&str>, old: Option<&str>) -> Result<bool, (PinRefusal, u8)> {
        p.c.send(&ClientMsg::RemotePin { pin: pin.map(Into::into), old: old.map(Into::into) }).await;
        match p.expect("the PIN's answer", |m| matches!(m, ServerMsg::RemoteUnlocked { .. } | ServerMsg::RemotePinRefused { .. } | ServerMsg::RemoteLocked { .. } | ServerMsg::Error { .. })).await {
            ServerMsg::RemoteUnlocked { pin } => Ok(pin),
            ServerMsg::RemotePinRefused { reason, tries } => Err((reason, tries)),
            m => panic!("{m:?}"),
        }
    }
    assert_eq!(set(&mut p, Some("481516"), None).await, Ok(true), "the first needs no other");
    assert_eq!(set(&mut p, Some("12345"), Some("481516")).await, Err((PinRefusal::Bad, 5)));
    assert_eq!(set(&mut p, None, None).await, Err((PinRefusal::Wrong, 5)), "not said: refused, and no guess");
    assert_eq!(set(&mut p, None, Some("000000")).await, Err((PinRefusal::Wrong, 4)));
    assert_eq!(set(&mut p, Some("234234"), Some("481516")).await, Ok(true), "the right one, and its tries are whole again");
    // Not saved: the old one stays, here and there.
    let sql = |q: &'static str| pc.manager.store().unwrap().exec(move |db| Ok(db.conn().execute_batch(q)?)).unwrap();
    sql("PRAGMA query_only=ON");
    assert_eq!(set(&mut p, None, Some("234234")).await, Err((PinRefusal::NotSaved, 5)));
    sql("PRAGMA query_only=OFF");
    for left in (0..5).rev() {
        assert_eq!(set(&mut p, None, Some("481516")).await, Err((PinRefusal::Wrong, left)));
    }
    p.c.send(&ClientMsg::List).await;
    p.expect("out", |m| if matches!(m, ServerMsg::RemoteLocked { tries: 0 }) { true } else { panic!("{m:?}") }).await;
    p.c.send(&ClientMsg::RemoteUnlock { pin: "234234".into() }).await;
    p.expect("still out", |m| matches!(m, ServerMsg::RemoteLocked { tries: 0 })).await;
    pc.c.send(&ClientMsg::RemotePin { pin: Some("342342".into()), old: None }).await;
    pc.c.expect(|m| matches!(m, ServerMsg::RemoteUnlocked { pin: true })).await;
    p.c.send(&ClientMsg::RemoteUnlock { pin: "342342".into() }).await;
    p.expect("in again", |m| matches!(m, ServerMsg::RemoteUnlocked { pin: true })).await;
}

/// The switch and the PIN outlast the supervisor (a real one, killed and run again on the same state);
/// the desktop is never told the PIN's hash, no client can set it as a setting, and the desktop can
/// take it away.
#[tokio::test(flavor = "multi_thread")]
async fn the_switch_and_the_pin_are_kept_across_a_restart() {
    use kaava_ipc::{Endpoint, PhoneDevice, endpoint};
    async fn run(state: &std::path::Path) -> (std::process::Child, Endpoint) {
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_kaava-supervisor"))
            .arg("run")
            .env("KAAVA_STATE_DIR", state)
            .env("KAAVA_TEST", "1")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        guard::started(state, child.id());
        let until = Instant::now() + T;
        loop {
            if let Some(e) = endpoint::read_live(state)
                && e.pid == child.id()
            {
                return (child, e);
            }
            assert!(child.try_wait().unwrap().is_none() && Instant::now() < until, "the supervisor did not start");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    async fn phone(e: &Endpoint) -> ServerMsg {
        let mut c = Client::connect_raw(e.port).await;
        c.send(&ClientMsg::Hello { token: e.token.clone(), role: Some(Role::Bridge) }).await;
        c.next().await;
        c.send(&ClientMsg::RemoteDevice { device: PhoneDevice { id: "a".into(), name: "iPhone".into() } }).await;
        c.expect(|m| matches!(m, ServerMsg::RemoteUnlocked { .. } | ServerMsg::RemoteLocked { .. })).await
    }
    let dir = tempfile::tempdir().unwrap();
    let _stop = guard::StopOnDrop(dir.path().to_path_buf());
    let (mut first, e) = run(dir.path()).await;
    let mut pc = Client::connect(e.port, &e.token).await;
    pc.send(&ClientMsg::SetSetting { key: "phone_remote".into(), value: "on".into() }).await;
    pc.send(&ClientMsg::RemotePin { pin: Some("481516".into()), old: None }).await;
    pc.expect(|m| matches!(m, ServerMsg::RemoteUnlocked { pin: true })).await;
    // Answered by the state thread, after what was written before it.
    pc.send(&ClientMsg::LoadState { client: "native".into() }).await;
    let ServerMsg::State { settings, .. } = pc.expect(|m| matches!(m, ServerMsg::State { .. })).await else { unreachable!() };
    assert!(settings.contains_key("phone_remote") && !settings.contains_key("phone_pin"), "{:?}", settings.keys());
    // Two wrong tries: they are kept too (2026-12-29, must fail: ending the supervisor gave five new ones).
    let mut guess = Client::connect_raw(e.port).await;
    guess.send(&ClientMsg::Hello { token: e.token.clone(), role: Some(Role::Bridge) }).await;
    guess.next().await;
    guess.send(&ClientMsg::RemoteDevice { device: PhoneDevice { id: "a".into(), name: "iPhone".into() } }).await;
    for left in [4, 3] {
        guess.send(&ClientMsg::RemoteUnlock { pin: "000000".into() }).await;
        guess.expect(|m| matches!(m, ServerMsg::RemoteLocked { tries } if *tries == left)).await;
    }
    first.kill().unwrap();
    first.wait().unwrap();

    let (mut second, e) = run(dir.path()).await;
    assert!(matches!(phone(&e).await, ServerMsg::RemoteLocked { tries: 3 }), "the PIN or its tries were forgotten");
    let mut pc = Client::connect(e.port, &e.token).await;
    pc.send(&ClientMsg::SetSetting { key: "phone_pin".into(), value: "x$y".into() }).await;
    assert!(pc.expect_error().await.contains("unknown setting"));
    pc.send(&ClientMsg::RemotePin { pin: None, old: None }).await;
    pc.expect(|m| matches!(m, ServerMsg::RemoteUnlocked { pin: false })).await;
    assert!(matches!(phone(&e).await, ServerMsg::RemoteUnlocked { pin: false }));
    second.kill().unwrap();
    second.wait().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shells_commands_come_with_known_keys_masked_and_only_while_remote_is_on() {
    const KEY: &str = "kaava-test-key-0123456789";
    async fn asked(p: &mut Phone) -> Option<Box<kaava_ipc::RemoteShell>> {
        p.c.send(&ClientMsg::ShellCommands { session_id: p.tab, run: None, after: 0, most: 10 }).await;
        match p.expect("the commands", |m| matches!(m, ServerMsg::ShellCommands { .. })).await {
            ServerMsg::ShellCommands { shell, .. } => shell,
            _ => unreachable!(),
        }
    }
    let mut pc = pc().await;
    let mut p = Phone::new(&pc).await;
    assert!(asked(&mut p).await.is_none(), "a prompt that says nothing has no commands");

    let held = kaava_supervisor::state::redact::global().hold(&[kaava_supervisor::environment::SecretValue::new(KEY.into())]).unwrap();
    // The hook's marks, by hand.
    let line = format!("$e=[char]27; $b=[char]7; [Console]::Write(\"$e]633;E;show it$b$e]133;C$b\"); [Console]::WriteLine('it is {KEY} there'); [Console]::Write(\"$e]133;D;3$b\"); 'mar' + 'ked'\r");
    pc.c.send(&ClientMsg::Input { session_id: pc.tab, data: line }).await;
    pc.c.output_until(pc.tab, "marked").await;
    let shell = asked(&mut p).await.expect("its commands");
    let c = &shell.commands[0];
    let text: String = c.rows.iter().flat_map(|r| &r.runs).map(|r| r.3.as_str()).collect();
    assert_eq!((c.line.as_deref(), c.code), (Some("show it"), Some(3)));
    assert_eq!(text, format!("it is {} there", "\u{2022}".repeat(KEY.len())));

    pc.manager.set_phone_remote(false);
    // Switched off, it is told nothing, or cut off.
    p.c.send(&ClientMsg::ShellCommands { session_id: p.tab, run: None, after: 0, most: 10 }).await;
    let until = Instant::now() + Duration::from_secs(3);
    while let Ok(Frame::Msg(m)) = tokio::time::timeout_at(until, p.c.next()).await {
        assert!(!matches!(m, ServerMsg::ShellCommands { shell: Some(_), .. }), "told with Remote off");
    }
    kaava_supervisor::state::redact::global().release(held);
}

/// What changed in a project may hold a key a tab was started with: it is masked before it goes to another
/// agent.
#[tokio::test(flavor = "multi_thread")]
async fn the_work_between_agents_comes_with_known_keys_masked() {
    const KEY: &str = "kaava-work-key-0123456789";
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let init = std::process::Command::new("git").args(["init", "-q"]).current_dir(&work).status().unwrap();
    assert!(init.success());
    std::fs::write(work.join("config.ts"), format!("const key = '{KEY}'\n")).unwrap();
    common::bundled_conpty();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let store = Arc::new(kaava_supervisor::state::Store::open(&state).unwrap());
    let manager = Arc::new(SessionManager::new(1 << 20).with_store(store).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect(port, TOKEN).await;
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(work.to_string_lossy().into_owned()), cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let held = kaava_supervisor::state::redact::global().hold(&[kaava_supervisor::environment::SecretValue::new(KEY.into())]).unwrap();
    c.send(&ClientMsg::Work { session_id: session.session_id, since: None, diff: true }).await;
    let ServerMsg::Work { work: Some(w), .. } = c.expect(|m| matches!(m, ServerMsg::Work { .. })).await else { panic!("no work") };
    let diff = w.changes.diff.unwrap();
    assert!(diff.contains(&format!("+const key = '{}'", "\u{2022}".repeat(KEY.len()))) && !diff.contains(KEY), "{diff}");
    kaava_supervisor::state::redact::global().release(held);
    manager.kill_all();
}

/// Pictures from a phone: kept in Kaava's folder under names that are no path, then given to an agent
/// (Codex's stand-in, which attaches a pasted path a moment later) before the words and Enter, each once.
/// One that is gone, or a phone with Remote off, and nothing is typed.
#[tokio::test(flavor = "multi_thread")]
async fn a_phones_pictures_are_attached_before_its_words_are_sent() {
    use base64::Engine as _;
    async fn put(p: &mut Phone, id: &str, bytes: &[u8]) -> Result<String, RemoteRefusal> {
        p.c.send(&ClientMsg::PhotoPut { id: id.into(), data: base64::engine::general_purpose::STANDARD.encode(bytes) }).await;
        match p.expect("the picture's answer", |m| matches!(m, ServerMsg::PhotoKept { id: i, .. } if i == id)).await {
            ServerMsg::PhotoKept { photo: Some(n), refused: None, .. } => Ok(n),
            ServerMsg::PhotoKept { photo: None, refused: Some(r), .. } => Err(r),
            other => panic!("{other:?}"),
        }
    }
    async fn say(p: &mut Phone, id: &str, text: &str, photos: &[&String]) -> Result<(), RemoteRefusal> {
        let r = RemoteInput { session_id: p.tab, id: id.into(), items: vec![RemoteItem::Paste { text: text.into(), enter: true, lines: false }], guard: RemoteGuard { rows: vec![], not_asking: true }, photos: photos.iter().map(|n| (*n).clone()).collect() };
        p.c.send(&ClientMsg::RemoteInput(r)).await;
        match p.expect("the message's answer", |m| matches!(m, ServerMsg::RemoteInputOk { id: i } | ServerMsg::RemoteInputRefused { id: i, .. } if i == id)).await {
            ServerMsg::RemoteInputRefused { reason, .. } => Err(reason),
            _ => Ok(()),
        }
    }
    let mut pc = pc().await;
    let root = pc._dir.path().to_path_buf();
    let fake = root.join("codex.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_kaava-test-fake-codex"), &fake).unwrap();
    std::fs::write(root.join("turns.json"), "[]").unwrap();
    std::fs::write(root.join("codex.exe.turns"), root.join("turns.json").to_string_lossy().as_bytes()).unwrap();
    std::fs::write(root.join("codex.exe.codex-home"), root.join("codex").to_string_lossy().as_bytes()).unwrap();
    pc.c.send(&ClientMsg::Input { session_id: pc.tab, data: format!("& '{}'\r", fake.display()) }).await;
    pc.c.output_until(pc.tab, "fake-codex ready").await;

    let mut p = Phone::new(&pc).await;
    let jpeg = |n: u8| [&[0xff, 0xd8, 0xff, n][..], &[n; 900], &[0xff, 0xd9]].concat();
    let (a, b) = (put(&mut p, "p1", &jpeg(1)).await.unwrap(), put(&mut p, "p2", &jpeg(2)).await.unwrap());
    assert_eq!(put(&mut p, "p3", b"not a picture").await, Err(RemoteRefusal::NoPhoto));
    let kept = root.join("state").join("photos");
    assert_eq!(std::fs::read(kept.join(&b)).unwrap(), jpeg(2));

    p.open().await;
    assert_eq!(say(&mut p, "m1", "What is wrong here?", &[&a, &b]).await, Ok(()));
    p.sees("both pictures with the words", |p| p.shows("\u{203a} [Image #1] [Image #2] What is wrong here?")).await;
    // The same message again (its answer was lost): not typed again.
    assert_eq!(say(&mut p, "m1", "What is wrong here?", &[&a, &b]).await, Ok(()));
    // One is gone: none is typed, nor the words.
    std::fs::remove_file(kept.join(&b)).unwrap();
    assert_eq!(say(&mut p, "m2", "And here?", &[&a, &b]).await, Err(RemoteRefusal::NoPhoto));
    assert_eq!(say(&mut p, "m3", "And here?", &[&"..\\work\\a.jpg".to_string()]).await, Err(RemoteRefusal::Bad));
    assert_eq!(say(&mut p, "m4", "One more", &[&a]).await, Ok(()));
    p.sees("the next message", |p| p.shows("\u{203a} [Image #1] One more")).await;
    let said: Vec<_> = p.rows.values().filter(|r| r.starts_with('\u{203a}') && r.contains("Image")).cloned().collect();
    assert_eq!(said, ["\u{203a} [Image #1] [Image #2] What is wrong here?", "\u{203a} [Image #1] One more"]);

    pc.manager.set_phone_remote(false);
    assert!(std::fs::read_dir(&kept).unwrap().count() == 1);
}
