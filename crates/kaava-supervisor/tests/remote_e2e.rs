//! Kaava Remote, live (docs/design/phone-remote, section 10): a real shell in a supervisor, the PC's
//! client attached to it, and a phone's connection (`role: "bridge"`, sending what `kaava-bridge`
//! forwards). The phone sees the tab, types into it, borrows its size and gives it back; a flood
//! costs it little; switched off, it gets nothing more.
mod common;

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use common::{Client, Frame};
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
    let manager = Arc::new(SessionManager::new(1 << 20));
    tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    let mut c = Client::connect(port, TOKEN).await;
    manager.set_phone_remote(true);
    let dir = tempfile::tempdir().unwrap();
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
        let r = RemoteInput { session_id: self.tab, id: id.into(), items: vec![RemoteItem::Paste { text: text.into(), enter: true, lines: false }], guard: RemoteGuard { rows: vec![], not_asking: true } };
        self.c.send(&ClientMsg::RemoteInput(r)).await;
        self.expect("answer to the typing", |m| matches!(m, ServerMsg::RemoteInputOk { id: i } if i == id)).await;
    }
    fn width(&self) -> (u16, bool) {
        self.view.as_ref().map(|v| (v.cols, v.phone)).unwrap()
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
    p.c.send(&ClientMsg::RemoteInput(RemoteInput { session_id: pc.tab, id: "r3".into(), items: vec![RemoteItem::Key { name: RemoteKey::CtrlC }], guard: RemoteGuard::default() })).await;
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
