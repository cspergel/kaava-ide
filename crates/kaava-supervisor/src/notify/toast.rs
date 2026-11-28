//! The Windows notification, shown by the supervisor (the review cards plan, Task 9, "Decided
//! 2026-11-28": option B, the `windows` crate's WinRT toast), so it shows while Kaava's window is
//! closed. The desktop's switch (`os_notify`, off unless set) turns it on.
//!
//! - **What raises one:** the trigger feed's Done, Needs you (after its minute) and Failed
//!   ([`super::triggers`]), only while the switch is on: off, [`Toasts`] adds no sink.
//! - **Words:** [`super::words::minimal`] ("App · S02 Done"), title "Kaava", both escaped into the
//!   toast's XML ([`toast_xml`]). The session id travels only in the toast's `launch` argument
//!   (`kaava-card:<id>`), which Windows doesn't show.
//! - **Not while Kaava is in the foreground:** the foreground window's process against the
//!   processes at the other end of the desktop's connections ([`Os::peer_pid`]). Suppressed ones
//!   don't count against the rate.
//! - **Rate:** [`super::channels::Rate`], as every channel: one per project per 2 minutes, 30 an hour.
//! - **Idle is nothing:** the notifier is made on the first toast (making it starts COM's pool
//!   threads) and dropped once no toast it showed is still on screen; with nothing pending, nothing
//!   of it is held.
//! - **A click while it is on screen** (`Activated`): a connected desktop is let come to the front
//!   (`AllowSetForegroundWindow`: only what Windows granted the click) and told to open that tab
//!   ([`kaava_ipc::ServerMsg::NotifyOpen`]); with none connected, the desktop exe beside the
//!   supervisor is started with `--open-session <id>`. A click from the notification centre reaches
//!   no process (that needs a registry entry Kaava doesn't write).
//! - **Failure:** a notifier or a toast Windows refuses is logged once and dropped; nothing retries.

use std::{
    any::Any,
    net::SocketAddr,
    sync::{Arc, Mutex, Weak},
};

use kaava_ipc::{ServerMsg, SessionId, TriggerKind, push::Trigger};

use super::{Host, channels::Rate, words};
use crate::{backlog::Backlog, state::Store};

/// The title every toast has.
pub const TITLE: &str = "Kaava";
/// The `launch` argument's prefix; the session id follows.
pub const LAUNCH: &str = "kaava-card:";
/// The desktop's start argument that opens a tab (the desktop's lib.rs reads it).
pub const OPEN_ARG: &str = "--open-session";
/// Toasts held at once (their handlers): a toast Windows never reports back on is let go after this many.
pub const MAX_SHOWN: usize = 8;

/// What a shown toast reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastEvent {
    /// Clicked while on screen; its `launch` argument.
    Activated(String),
    /// Gone from the screen (timed out into the notification centre, or closed).
    Dismissed,
    /// Windows refused it (its error).
    Failed(String),
}

/// A notifier, made for one AppUserModelID.
pub trait Notifier: Send + Sync {
    /// Shows `xml`; `events` hears what becomes of it. The returned handle keeps its handlers.
    fn show(&self, xml: &str, events: Box<dyn Fn(ToastEvent) + Send + Sync>) -> Result<Box<dyn Any + Send>, String>;
}

/// What the toasts need of Windows (tests: a fake).
pub trait Os: Send + Sync + 'static {
    /// The process that owns the foreground window.
    fn foreground_pid(&self) -> Option<u32>;
    /// The process at the other end of the loopback connection from `peer` to our `local`.
    fn peer_pid(&self, peer: SocketAddr, local: SocketAddr) -> Option<u32>;
    /// A notifier for `app_id` (made only when a toast is to be shown).
    fn notifier(&self, app_id: &str) -> Result<Arc<dyn Notifier>, String>;
    /// Lets process `pid` take the foreground (passes on what the click granted).
    fn allow_foreground(&self, pid: u32);
    /// Starts the desktop with `--open-session <session>`.
    fn start_desktop(&self, session: SessionId) -> Result<(), String>;
}

/// Text for the toast's XML: `&`, `<`, `>`, `"` and `'` escaped, control characters dropped (XML
/// 1.0 refuses most of them), so a project's name can't add markup.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// The toast for session `session`: the title and `body` as text, the session only in `launch`.
pub fn toast_xml(body: &str, session: SessionId) -> String {
    format!(
        "<toast launch=\"{LAUNCH}{session}\"><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        escape(TITLE),
        escape(body)
    )
}

/// The session a toast's `launch` argument names: exactly `kaava-card:` and a session id.
pub fn launch_session(arg: &str) -> Option<SessionId> {
    let digits = arg.strip_prefix(LAUNCH)?;
    if digits.is_empty() || digits.len() > 10 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// A desktop connection: where to tell it, and its two ends (for its process).
struct Desk {
    backlog: Weak<Backlog>,
    peer: SocketAddr,
    local: SocketAddr,
    /// Its process, once looked up.
    pid: Option<u32>,
}

struct St {
    on: bool,
    app_id: Option<String>,
    sink: Option<u64>,
    rate: Rate,
    notifier: Option<Arc<dyn Notifier>>,
    shown: Vec<(u64, Box<dyn Any + Send>)>,
    seq: u64,
    desks: Vec<Desk>,
    logged: bool,
    rt: Option<tokio::runtime::Handle>,
}

/// The supervisor's Windows notifications.
pub struct Toasts {
    host: Arc<dyn Host>,
    store: Option<Arc<Store>>,
    os: Arc<dyn Os>,
    st: Mutex<St>,
    me: Weak<Toasts>,
}

/// Why a trigger showed no toast (tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Shown,
    Off,
    Foreground,
    Rate,
    NoTab,
    Failed,
}

impl Toasts {
    /// Off, with no AppUserModelID yet. Called inside the runtime (its clicks are handled there).
    pub fn new(host: Arc<dyn Host>, store: Option<Arc<Store>>, os: Arc<dyn Os>) -> Arc<Toasts> {
        Arc::new_cyclic(|me| Toasts {
            host,
            store,
            os,
            st: Mutex::new(St { on: false, app_id: None, sink: None, rate: Rate::default(), notifier: None, shown: Vec::new(), seq: 0, desks: Vec::new(), logged: false, rt: tokio::runtime::Handle::try_current().ok() }),
            me: me.clone(),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, St> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The switch (the `os_notify` setting): on listens to the trigger feed, off stops listening.
    pub fn set_on(&self, on: bool) {
        let mut st = self.lock();
        st.on = on;
        if on && st.sink.is_none() {
            drop(st);
            let me = self.me.clone();
            let token = self.host.watch_triggers(Arc::new(move |t| match me.upgrade() {
                Some(m) => {
                    m.spawn_trigger(t);
                    true
                }
                None => false,
            }));
            let mut st = self.lock();
            if st.on && st.sink.is_none() {
                st.sink = Some(token);
                return;
            }
            drop(st);
            self.host.unwatch_triggers(token);
        } else if !on {
            let token = st.sink.take();
            drop(st);
            if let Some(t) = token {
                self.host.unwatch_triggers(t);
            }
        }
    }

    pub fn on(&self) -> bool {
        self.lock().on
    }

    /// The desktop's identifier, its toasts' AppUserModelID.
    pub fn set_app_id(&self, id: Option<String>) {
        self.lock().app_id = id;
    }

    pub fn app_id(&self) -> Option<String> {
        self.lock().app_id.clone()
    }

    /// Whether the trigger feed is listened to (tests).
    pub fn listening(&self) -> bool {
        self.lock().sink.is_some()
    }

    /// Whether a notifier is held (tests: none while nothing is on screen).
    pub fn holds_notifier(&self) -> bool {
        self.lock().notifier.is_some()
    }

    /// A desktop connected (`load_state` with client `desktop`), from `peer` to our `local`.
    pub fn desktop(&self, backlog: &Arc<Backlog>, peer: SocketAddr, local: SocketAddr) {
        let mut st = self.lock();
        st.desks.retain(|d| d.backlog.strong_count() > 0 && !std::ptr::eq(d.backlog.as_ptr(), Arc::as_ptr(backlog)));
        st.desks.push(Desk { backlog: Arc::downgrade(backlog), peer, local, pid: None });
    }

    /// A connection closed.
    pub fn forget(&self, backlog: &Arc<Backlog>) {
        self.lock().desks.retain(|d| d.backlog.strong_count() > 0 && !std::ptr::eq(d.backlog.as_ptr(), Arc::as_ptr(backlog)));
    }

    /// The connected desktops' processes, looked up once each.
    fn desktop_pids(&self) -> Vec<u32> {
        let mut st = self.lock();
        st.desks.retain(|d| d.backlog.strong_count() > 0);
        let os = Arc::clone(&self.os);
        st.desks
            .iter_mut()
            .filter_map(|d| {
                if d.pid.is_none() {
                    d.pid = os.peer_pid(d.peer, d.local);
                }
                d.pid
            })
            .collect()
    }

    fn spawn_trigger(&self, t: Trigger) {
        let Some(me) = self.me.upgrade() else { return };
        let Some(rt) = self.lock().rt.clone() else { return };
        rt.spawn(async move {
            let words = me.words(&t).await;
            let _ = tokio::task::spawn_blocking(move || words.map(|w| me.raise(&t, &w.0, &w.1))).await;
        });
    }

    /// Tab `t`'s project and words, or `None` if it is gone or the trigger is none of ours.
    pub async fn words(&self, t: &Trigger) -> Option<(String, String)> {
        if !matches!(t.kind, TriggerKind::Done | TriggerKind::NeedsYou | TriggerKind::Failed) {
            return None;
        }
        let tab = self.host.push_facts(t.session_id)?;
        let project = words::folder_name(tab.cwd.as_deref());
        let chip = match &self.store {
            Some(s) => super::chip(s, tab.key).await,
            None => None,
        };
        let body = words::minimal(&project, chip, t.kind);
        Some((project, body))
    }

    /// One toast for trigger `t` (project `project`, words `body`), unless the switch is off, Kaava
    /// is in the foreground or the rate holds it. Blocking (Windows calls): off the runtime.
    pub fn raise(&self, t: &Trigger, project: &str, body: &str) -> Outcome {
        let app_id = {
            let st = self.lock();
            match (&st.app_id, st.on) {
                (Some(id), true) => id.clone(),
                _ => return Outcome::Off,
            }
        };
        if let Some(fg) = self.os.foreground_pid()
            && self.desktop_pids().contains(&fg)
        {
            return Outcome::Foreground;
        }
        let notifier = {
            let mut st = self.lock();
            if !st.rate.take(Some(project), t.at) {
                return Outcome::Rate;
            }
            st.seq += 1;
            st.notifier.clone()
        };
        let notifier = match notifier {
            Some(n) => n,
            None => match self.os.notifier(&app_id) {
                Ok(n) => {
                    self.lock().notifier = Some(Arc::clone(&n));
                    n
                }
                Err(e) => {
                    self.log_once(&format!("Windows notifications are off for this run: no notifier ({e})"));
                    return Outcome::Failed;
                }
            },
        };
        let seq = self.lock().seq;
        let me = self.me.clone();
        let shown = notifier.show(
            &toast_xml(body, t.session_id),
            Box::new(move |ev| {
                if let Some(m) = me.upgrade() {
                    m.spawn_event(seq, ev);
                }
            }),
        );
        let mut st = self.lock();
        match shown {
            Ok(handle) => {
                st.shown.push((seq, handle));
                // A toast Windows never reports back on is let go after MAX_SHOWN more.
                while st.shown.len() > MAX_SHOWN {
                    st.shown.remove(0);
                }
                Outcome::Shown
            }
            Err(e) => {
                if st.shown.is_empty() {
                    st.notifier = None;
                }
                drop(st);
                self.log_once(&format!("a Windows notification was not shown ({e})"));
                Outcome::Failed
            }
        }
    }

    fn log_once(&self, what: &str) {
        let mut st = self.lock();
        if !st.logged {
            st.logged = true;
            eprintln!("{what}");
        }
    }

    /// An event from Windows' thread: handled on the runtime (the toast it came from is let go there).
    fn spawn_event(&self, seq: u64, ev: ToastEvent) {
        let Some(me) = self.me.upgrade() else { return };
        // Bound first: the lock must not be held into `event` (a match keeps its scrutinee's guard).
        let rt = self.lock().rt.clone();
        match rt {
            Some(rt) => drop(rt.spawn(async move { me.event(seq, ev) })),
            None => me.event(seq, ev),
        }
    }

    /// Toast `seq` reported `ev`: it is let go (and the notifier with the last one); a click opens its tab.
    pub fn event(&self, seq: u64, ev: ToastEvent) {
        let gone = {
            let mut st = self.lock();
            let gone = st.shown.iter().position(|(s, _)| *s == seq).map(|i| st.shown.remove(i));
            if st.shown.is_empty() {
                st.notifier = None;
            }
            gone
        };
        drop(gone);
        match ev {
            ToastEvent::Activated(arg) => {
                if let Some(id) = launch_session(&arg) {
                    self.clicked(id);
                }
            }
            ToastEvent::Failed(e) => self.log_once(&format!("Windows refused a notification ({e}); is the Start-menu shortcut there?")),
            ToastEvent::Dismissed => {}
        }
    }

    /// A click on session `id`'s toast: the most recent desktop opens it, or a desktop is started.
    pub fn clicked(&self, id: SessionId) {
        let desk = {
            let mut st = self.lock();
            st.desks.retain(|d| d.backlog.strong_count() > 0);
            st.desks.last().and_then(|d| Some((d.backlog.upgrade()?, d.peer, d.local, d.pid)))
        };
        match desk {
            Some((backlog, peer, local, pid)) => {
                if let Some(pid) = pid.or_else(|| self.os.peer_pid(peer, local)) {
                    self.os.allow_foreground(pid);
                }
                backlog.send(ServerMsg::NotifyOpen { session_id: id });
            }
            None => {
                if let Err(e) = self.os.start_desktop(id) {
                    eprintln!("a notification was clicked, but Kaava's window could not be started ({e})");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        sync::atomic::{AtomicU32, AtomicUsize, Ordering},
    };

    use super::*;
    use crate::notify::{TabFacts, triggers::Sink};

    const T0: u64 = 1_795_700_000_000;

    #[derive(Default)]
    struct FakeHost {
        sinks: Mutex<HashMap<u64, Sink>>,
        next: AtomicUsize,
    }

    impl Host for FakeHost {
        fn watch_triggers(&self, sink: Sink) -> u64 {
            let t = self.next.fetch_add(1, Ordering::SeqCst) as u64 + 1;
            self.sinks.lock().unwrap().insert(t, sink);
            t
        }
        fn unwatch_triggers(&self, token: u64) {
            self.sinks.lock().unwrap().remove(&token);
        }
        fn push_facts(&self, id: SessionId) -> Option<TabFacts> {
            (id != 99).then(|| TabFacts { cwd: Some(format!(r"C:\Work\App{}", id / 10)), key: None, ..TabFacts::default() })
        }
    }

    /// A shown toast's event handler, as the fake keeps it.
    type Handler = Box<dyn Fn(ToastEvent) + Send + Sync>;

    /// Windows, faked: the foreground's process, each connection's, and what was shown.
    #[derive(Default)]
    struct FakeOs {
        foreground: AtomicU32,
        peers: Mutex<HashMap<u16, u32>>,
        notifiers: AtomicUsize,
        refuse: std::sync::atomic::AtomicBool,
        shown: Arc<Mutex<Vec<String>>>,
        events: Arc<Mutex<Vec<Handler>>>,
        allowed: Mutex<Vec<u32>>,
        started: Mutex<Vec<SessionId>>,
        live: Arc<AtomicUsize>,
    }

    struct FakeNotifier {
        shown: Arc<Mutex<Vec<String>>>,
        events: Arc<Mutex<Vec<Handler>>>,
        live: Arc<AtomicUsize>,
    }

    impl Drop for FakeNotifier {
        fn drop(&mut self) {
            self.live.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl Notifier for FakeNotifier {
        fn show(&self, xml: &str, events: Box<dyn Fn(ToastEvent) + Send + Sync>) -> Result<Box<dyn Any + Send>, String> {
            self.shown.lock().unwrap().push(xml.to_owned());
            self.events.lock().unwrap().push(events);
            Ok(Box::new(()))
        }
    }

    impl Os for FakeOs {
        fn foreground_pid(&self) -> Option<u32> {
            Some(self.foreground.load(Ordering::SeqCst)).filter(|p| *p != 0)
        }
        fn peer_pid(&self, peer: SocketAddr, _local: SocketAddr) -> Option<u32> {
            self.peers.lock().unwrap().get(&peer.port()).copied()
        }
        fn notifier(&self, _app_id: &str) -> Result<Arc<dyn Notifier>, String> {
            if self.refuse.load(Ordering::SeqCst) {
                return Err("refused".into());
            }
            self.notifiers.fetch_add(1, Ordering::SeqCst);
            self.live.fetch_add(1, Ordering::SeqCst);
            Ok(Arc::new(FakeNotifier { shown: Arc::clone(&self.shown), events: Arc::clone(&self.events), live: Arc::clone(&self.live) }))
        }
        fn allow_foreground(&self, pid: u32) {
            self.allowed.lock().unwrap().push(pid);
        }
        fn start_desktop(&self, session: SessionId) -> Result<(), String> {
            self.started.lock().unwrap().push(session);
            Ok(())
        }
    }

    fn setup() -> (Arc<FakeHost>, Arc<FakeOs>, Arc<Toasts>) {
        let host = Arc::new(FakeHost::default());
        let os = Arc::new(FakeOs::default());
        let toasts = Toasts::new(Arc::clone(&host) as Arc<dyn Host>, None, Arc::clone(&os) as Arc<dyn Os>);
        toasts.set_app_id(Some("ai.kaava.desktop".into()));
        (host, os, toasts)
    }

    fn done(session: SessionId, at: u64) -> Trigger {
        Trigger { session_id: session, kind: TriggerKind::Done, at }
    }

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    #[test]
    fn the_words_are_escaped_and_the_session_is_only_in_the_launch_argument() {
        let xml = toast_xml("<App> & \"Q's\" · S02 Done\u{7}", 42);
        assert_eq!(
            xml,
            "<toast launch=\"kaava-card:42\"><visual><binding template=\"ToastGeneric\"><text>Kaava</text><text>&lt;App&gt; &amp; &quot;Q&apos;s&quot; · S02 Done</text></binding></visual></toast>"
        );
        assert_eq!(xml.matches("42").count(), 1, "the id only in launch");
        assert_eq!(escape("a<b>c&d"), "a&lt;b&gt;c&amp;d");
        // The launch argument comes back as the session it was made for, and nothing else is taken.
        for id in [0, 7, 42, u32::MAX] {
            let x = toast_xml("App · S01 Done", id);
            let launch = x.split('"').nth(1).unwrap();
            assert_eq!(launch_session(launch), Some(id), "{launch}");
        }
        for bad in ["", "kaava-card:", "kaava-card:-1", "kaava-card:1x", "kaava-card: 1", "kaava-card:4294967296", "kaava-card:12345678901", "card:1", "KAAVA-CARD:1", "kaava-card:1 "] {
            assert_eq!(launch_session(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn off_listens_to_nothing_and_on_listens_until_off() {
        let (host, _os, toasts) = setup();
        assert!(!toasts.listening());
        assert!(host.sinks.lock().unwrap().is_empty());
        toasts.set_on(true);
        toasts.set_on(true);
        assert_eq!(host.sinks.lock().unwrap().len(), 1);
        toasts.set_on(false);
        assert!(host.sinks.lock().unwrap().is_empty());
        assert!(!toasts.listening());
        // Off (or with no app id yet), a trigger shows nothing.
        assert_eq!(toasts.raise(&done(1, T0), "App0", "App0 · a tab Done"), Outcome::Off);
        toasts.set_on(true);
        toasts.set_app_id(None);
        assert_eq!(toasts.raise(&done(1, T0), "App0", "App0 · a tab Done"), Outcome::Off);
    }

    #[test]
    fn idle_holds_no_notifier_one_is_made_for_a_toast_and_let_go_when_it_leaves_the_screen() {
        let (_host, os, toasts) = setup();
        toasts.set_on(true);
        assert_eq!(os.notifiers.load(Ordering::SeqCst), 0, "nothing pending: no notifier");
        assert!(!toasts.holds_notifier());
        assert_eq!(toasts.raise(&done(1, T0), "App0", "App0 · a tab Done"), Outcome::Shown);
        assert_eq!(toasts.raise(&done(11, T0), "App1", "App1 · a tab Done"), Outcome::Shown);
        assert_eq!(os.notifiers.load(Ordering::SeqCst), 1, "one notifier for both");
        assert!(toasts.holds_notifier());
        toasts.event(1, ToastEvent::Dismissed);
        assert!(toasts.holds_notifier(), "the second is still on screen");
        toasts.event(2, ToastEvent::Dismissed);
        assert!(!toasts.holds_notifier());
        assert_eq!(os.live.load(Ordering::SeqCst), 0, "the notifier itself is gone");
        // The next toast makes a new one.
        assert_eq!(toasts.raise(&done(21, T0), "App2", "App2 · a tab Done"), Outcome::Shown);
        assert_eq!(os.notifiers.load(Ordering::SeqCst), 2);
        assert_eq!(os.shown.lock().unwrap().len(), 3);
    }

    #[test]
    fn nothing_is_shown_while_a_desktop_has_the_foreground() {
        let (_host, os, toasts) = setup();
        toasts.set_on(true);
        let desk = Arc::new(Backlog::new(1 << 20, 1 << 10));
        os.peers.lock().unwrap().insert(50_001, 4242);
        toasts.desktop(&desk, addr(50_001), addr(7000));
        os.foreground.store(4242, Ordering::SeqCst);
        assert_eq!(toasts.raise(&done(1, T0), "App0", "App0 · a tab Done"), Outcome::Foreground);
        assert_eq!(os.notifiers.load(Ordering::SeqCst), 0);
        // Another program in front: shown; and the suppressed one did not count against the rate.
        os.foreground.store(777, Ordering::SeqCst);
        assert_eq!(toasts.raise(&done(1, T0 + 1), "App0", "App0 · a tab Done"), Outcome::Shown);
        // The desktop gone: its process no longer counts.
        os.foreground.store(4242, Ordering::SeqCst);
        toasts.forget(&desk);
        assert_eq!(toasts.raise(&done(11, T0 + 2), "App1", "App1 · a tab Done"), Outcome::Shown);
    }

    #[test]
    fn the_rate_still_holds_one_per_project_per_two_minutes() {
        let (_host, os, toasts) = setup();
        toasts.set_on(true);
        let gap = crate::notify::channels::PROJECT_GAP_MS;
        assert_eq!(toasts.raise(&done(1, T0), "App0", "b"), Outcome::Shown);
        assert_eq!(toasts.raise(&done(2, T0 + gap - 1), "App0", "b"), Outcome::Rate);
        assert_eq!(toasts.raise(&done(11, T0 + 1), "App1", "b"), Outcome::Shown, "another project");
        assert_eq!(toasts.raise(&done(3, T0 + gap), "App0", "b"), Outcome::Shown);
        assert_eq!(os.shown.lock().unwrap().len(), 3);
    }

    #[test]
    fn a_refused_notifier_is_logged_and_nothing_is_held() {
        let (_host, os, toasts) = setup();
        toasts.set_on(true);
        os.refuse.store(true, Ordering::SeqCst);
        assert_eq!(toasts.raise(&done(1, T0), "App0", "b"), Outcome::Failed);
        assert!(!toasts.holds_notifier());
        assert!(toasts.lock().logged);
    }

    #[test]
    fn a_click_tells_the_latest_desktop_and_lets_it_to_the_front_or_starts_one() {
        let (_host, os, toasts) = setup();
        toasts.set_on(true);
        let old = Arc::new(Backlog::new(1 << 20, 1 << 10));
        let desk = Arc::new(Backlog::new(1 << 20, 1 << 10));
        os.peers.lock().unwrap().insert(50_002, 5151);
        toasts.desktop(&old, addr(50_001), addr(7000));
        toasts.desktop(&desk, addr(50_002), addr(7000));
        assert_eq!(toasts.raise(&done(3, T0), "App0", "App0 · S03 Done"), Outcome::Shown);
        // The toast's own handler hears the click, with its launch argument.
        let launch = os.shown.lock().unwrap()[0].split('"').nth(1).unwrap().to_owned();
        (os.events.lock().unwrap()[0])(ToastEvent::Activated(launch));
        assert_eq!(desk.take_control(), [serde_json::to_string(&ServerMsg::NotifyOpen { session_id: 3 }).unwrap()]);
        assert!(old.take_control().is_empty());
        assert_eq!(*os.allowed.lock().unwrap(), [5151]);
        assert!(os.started.lock().unwrap().is_empty());
        assert!(!toasts.holds_notifier(), "the clicked toast is let go");
        // A click whose argument isn't a card's opens nothing.
        toasts.event(9, ToastEvent::Activated("kaava-card:x".into()));
        assert!(desk.take_control().is_empty());
        // No desktop connected: one is started at that tab.
        toasts.forget(&old);
        toasts.forget(&desk);
        toasts.clicked(5);
        assert_eq!(*os.started.lock().unwrap(), [5]);
    }

    #[test]
    fn only_done_needs_you_and_failed_raise_one_and_a_gone_tab_raises_none() {
        let (_host, _os, toasts) = setup();
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        rt.block_on(async {
            let w = |kind| Trigger { session_id: 12, kind, at: T0 };
            assert_eq!(toasts.words(&w(TriggerKind::Done)).await, Some(("App1".into(), "App1 · a tab Done".into())));
            assert_eq!(toasts.words(&w(TriggerKind::NeedsYou)).await.unwrap().1, "App1 · a tab needs you");
            assert_eq!(toasts.words(&w(TriggerKind::Failed)).await.unwrap().1, "App1 · a tab failed");
            assert_eq!(toasts.words(&w(TriggerKind::Unknown)).await, None);
            assert_eq!(toasts.words(&Trigger { session_id: 99, kind: TriggerKind::Done, at: T0 }).await, None);
        });
    }
}
