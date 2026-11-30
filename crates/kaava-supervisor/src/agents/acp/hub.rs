//! Every ACP session of this supervisor (the ACP plan, §4): started on the user's act, listed to
//! the connections that asked, its events sent to its watchers (coalesced per [`COALESCE`] while it
//! streams: one timer per watcher, armed only while there is something to send), its rows in
//! `state.db` (ids, the folder and the profile only), and the surfaces it feeds (the collision
//! radar's edits, the review's checks).
//!
//! Made at the first ACP message a client sends (AX12): before that, nothing of it exists.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use kaava_ipc::{
    ServerMsg,
    acp::{AcpActRefusal, AcpAnswerRefusal, AcpConversation, AcpEnded, AcpInfo, AcpStartRefusal, MAX_ACP_EVENTS},
};

use super::session::{Change, ListReply, Open, Params, Reply, Session};
use crate::session::Backlog;

/// How long events are gathered before they are sent to a watcher (AA3: at most 10 a second).
pub const COALESCE: Duration = Duration::from_millis(100);

/// What a hub needs of the supervisor.
pub struct Ports {
    pub store: Option<Arc<crate::state::Store>>,
    pub radar: Weak<crate::radar::Radar>,
    pub checks: Weak<crate::checks::book::Book>,
    pub runtime: tokio::runtime::Handle,
    /// A session id from the terminal sessions' counter (no two the same).
    pub next_id: Arc<dyn Fn() -> u32 + Send + Sync>,
}

struct Watcher {
    conn: Weak<Backlog>,
    id: u32,
    next: u64,
    armed: bool,
}

#[derive(Default)]
struct State {
    sessions: HashMap<u32, Arc<Session>>,
    watchers: Vec<Watcher>,
    listeners: Vec<Weak<Backlog>>,
    stopping: bool,
}

/// Every ACP session.
pub struct Hub {
    ports: Ports,
    state: Mutex<State>,
}

/// What an [`Hub::start`] starts.
pub struct Start {
    pub agent: String,
    pub label: String,
    pub cwd: String,
    pub profile: Option<String>,
    pub row: Option<i64>,
    pub open: Open,
    pub spec: super::process::Spec,
    pub secrets: Vec<crate::environment::SecretValue>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl Hub {
    pub fn new(ports: Ports) -> Arc<Self> {
        Arc::new(Self { ports, state: Mutex::default() })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn session(&self, id: u32) -> Option<Arc<Session>> {
        self.lock().sessions.get(&id).cloned()
    }

    /// The live sessions (and those ended in this run).
    pub fn list(&self) -> Vec<AcpInfo> {
        let mut v: Vec<_> = self.lock().sessions.values().map(|s| s.info()).collect();
        v.sort_by_key(|i| i.id);
        v
    }

    /// The rows of `state.db` no session of this run holds.
    pub fn ended(&self) -> Vec<AcpEnded> {
        let Some(store) = &self.ports.store else { return vec![] };
        let held: Vec<i64> = self.lock().sessions.values().filter_map(|s| s.row()).collect();
        store.exec(crate::state::acp::list).map(|rows| rows.into_iter().filter(|r| !held.contains(&r.row)).collect()).unwrap_or_default()
    }

    /// Row `row` of `state.db`.
    pub fn row(&self, row: i64) -> Option<AcpEnded> {
        let store = self.ports.store.as_ref()?;
        store.exec(move |db| crate::state::acp::get(db, row)).ok().flatten()
    }

    /// The row is held by a live session of this run.
    pub fn row_live(&self, row: i64) -> bool {
        self.lock().sessions.values().any(|s| s.row() == Some(row) && !s.is_gone())
    }

    /// `conn` is sent [`ServerMsg::AcpSession`] at each change from now on.
    pub fn listen(&self, conn: &Arc<Backlog>) {
        let mut st = self.lock();
        st.listeners.retain(|l| l.strong_count() > 0);
        if !st.listeners.iter().any(|l| std::ptr::eq(l.as_ptr(), Arc::as_ptr(conn))) {
            st.listeners.push(Arc::downgrade(conn));
        }
    }

    /// Starts a session (the user's act): its info, or why not.
    pub fn start(self: &Arc<Self>, s: Start) -> Result<AcpInfo, (AcpStartRefusal, String)> {
        if self.lock().stopping {
            return Err((AcpStartRefusal::Stopping, "the supervisor is stopping".into()));
        }
        let id = (self.ports.next_id)();
        let hub = Arc::downgrade(self);
        let on: super::session::OnChange = Arc::new(move |id, c| {
            if let Some(h) = hub.upgrade() {
                h.changed(id, c);
            }
        });
        let p = Params { id, agent: s.agent, label: s.label, cwd: s.cwd, profile: s.profile, row: s.row, open: s.open, secrets: s.secrets, on, now: now_ms };
        let session = Session::start(p, &s.spec).map_err(|e| (AcpStartRefusal::Failed, format!("could not start {}: {e}", s.spec.exe.display())))?;
        let info = session.info();
        self.lock().sessions.insert(id, session);
        self.broadcast(&info);
        Ok(info)
    }

    /// Starts agent `spec` only to list its conversations for its folder, then stops it.
    /// `false`: it could not start (`reply` is dropped unanswered: the caller answers).
    pub fn probe_list(&self, label: String, cwd: String, spec: &super::process::Spec, reply: ListReply) -> bool {
        let on: super::session::OnChange = Arc::new(|_, _| {});
        let p = Params { id: 0, agent: String::new(), label, cwd, profile: None, row: None, open: Open::List(reply), secrets: vec![], on, now: now_ms };
        Session::start(p, spec).is_ok()
    }

    fn broadcast(&self, info: &AcpInfo) {
        let mut st = self.lock();
        st.listeners.retain(|l| l.strong_count() > 0);
        for l in st.listeners.iter().filter_map(Weak::upgrade) {
            l.send(ServerMsg::AcpSession { info: info.clone() });
        }
    }

    fn changed(self: &Arc<Self>, id: u32, c: Change) {
        match c {
            Change::Events => self.arm(id),
            // As it is now (its row, kept a moment ago, included).
            Change::Info(info) => self.broadcast(&self.session(id).map_or(*info, |s| s.info())),
            Change::Opened { conv, resume } => {
                let (Some(store), Some(s)) = (self.ports.store.clone(), self.session(id)) else { return };
                let (agent, label, cwd, profile, row) = (s.agent.clone(), s.label.clone(), s.cwd.clone(), s.profile.clone(), s.row());
                let started = now_ms() as i64;
                let r = store.exec(move |db| match row {
                    Some(row) => crate::state::acp::reopened(db, row, &conv, resume).map(|()| row),
                    None => crate::state::acp::insert(db, &agent, &label, &conv, &cwd, profile.as_deref(), resume, started),
                });
                if let Ok(row) = r {
                    s.set_row(row);
                }
            }
            // Its row (a closed session is no longer in the list).
            Change::Ended { at, row } => {
                let (Some(store), Some(row)) = (self.ports.store.clone(), row) else { return };
                store.submit(move |db| {
                    let _ = crate::state::acp::ended(db, row, at as i64);
                });
            }
            Change::Touched(t) => {
                if let Some(r) = self.ports.radar.upgrade() {
                    r.touched(id, &t, now_ms());
                }
            }
            Change::Checks(runs) => {
                if let Some(b) = self.ports.checks.upgrade() {
                    b.record(id, &runs);
                }
            }
        }
    }

    /// Session `id` has new events: each of its watchers not already waiting gets them a
    /// [`COALESCE`] from now.
    fn arm(self: &Arc<Self>, id: u32) {
        let mut st = self.lock();
        st.watchers.retain(|w| w.conn.strong_count() > 0);
        let mut due = Vec::new();
        for (i, w) in st.watchers.iter_mut().enumerate() {
            if w.id == id && !w.armed {
                w.armed = true;
                due.push(i);
            }
        }
        drop(st);
        if !due.is_empty() {
            let me = Arc::downgrade(self);
            self.ports.runtime.spawn(async move {
                tokio::time::sleep(COALESCE).await;
                if let Some(h) = me.upgrade() {
                    h.flush(id);
                }
            });
        }
    }

    /// Sends session `id`'s armed watchers what they haven't had (at most [`MAX_ACP_EVENTS`] each:
    /// the rest a [`COALESCE`] later).
    fn flush(self: &Arc<Self>, id: u32) {
        let Some(s) = self.session(id) else { return };
        let mut more = false;
        {
            let mut st = self.lock();
            for w in st.watchers.iter_mut().filter(|w| w.id == id && w.armed) {
                w.armed = false;
                let Some(conn) = w.conn.upgrade() else { continue };
                let (seq, events, truncated_before, next) = s.events_since(w.next, MAX_ACP_EVENTS);
                if !events.is_empty() || truncated_before.is_some() {
                    let sent = seq + events.len() as u64;
                    conn.send(ServerMsg::AcpEvents { id, seq, events, truncated_before });
                    w.next = sent;
                    if sent < next {
                        more = true;
                    }
                }
            }
        }
        if more {
            self.arm(id);
        }
    }

    /// `conn` watches session `id` from `from`: what is held now at once, then each change.
    pub fn watch(self: &Arc<Self>, conn: &Arc<Backlog>, id: u32, from: u64) -> bool {
        let Some(s) = self.session(id) else { return false };
        let (seq, events, truncated_before, _) = s.events_since(from, MAX_ACP_EVENTS);
        let next = seq + events.len() as u64;
        conn.send(ServerMsg::AcpEvents { id, seq, events, truncated_before });
        let mut st = self.lock();
        st.watchers.retain(|w| w.conn.strong_count() > 0 && !(w.id == id && std::ptr::eq(w.conn.as_ptr(), Arc::as_ptr(conn))));
        st.watchers.push(Watcher { conn: Arc::downgrade(conn), id, next, armed: false });
        drop(st);
        // Anything past the first batch comes with the next flush.
        if s.events_since(next, 1).1.len() == 1 {
            self.arm(id);
        }
        true
    }

    pub fn unwatch(&self, conn: &Arc<Backlog>, id: u32) {
        self.lock().watchers.retain(|w| w.conn.strong_count() > 0 && !(w.id == id && std::ptr::eq(w.conn.as_ptr(), Arc::as_ptr(conn))));
    }

    /// A connection gone: its watches and its listening go.
    pub fn forget(&self, conn: &Arc<Backlog>) {
        let mut st = self.lock();
        st.watchers.retain(|w| w.conn.strong_count() > 0 && !std::ptr::eq(w.conn.as_ptr(), Arc::as_ptr(conn)));
        st.listeners.retain(|l| l.strong_count() > 0 && !std::ptr::eq(l.as_ptr(), Arc::as_ptr(conn)));
    }

    pub fn prompt(&self, id: u32, prompt_id: String, text: String, reply: Reply) {
        match self.session(id) {
            Some(s) => s.prompt(prompt_id, text, reply),
            None => reply(ServerMsg::AcpReceipt { id, prompt_id, state: kaava_ipc::acp::AcpReceiptState::Refused, reason: Some(AcpActRefusal::UnknownSession) }),
        }
    }

    pub fn answer(&self, id: u32, request_id: &str, option_id: &str, who: super::answer::Who) -> Result<(), AcpAnswerRefusal> {
        self.session(id).ok_or(AcpAnswerRefusal::Stale)?.answer(request_id, option_id, who)
    }

    /// The user closed session `id`'s tab: it stops, and is forgotten from this run's list.
    pub fn close(&self, id: u32) -> bool {
        let Some(s) = self.lock().sessions.remove(&id) else { return false };
        s.close();
        self.lock().watchers.retain(|w| w.id != id);
        true
    }

    /// A live session of `agent` in folder `cwd`, if one lists.
    pub fn live_of(&self, agent: &str, cwd: &str) -> Option<Arc<Session>> {
        let f = super::fold(cwd);
        self.lock().sessions.values().find(|s| s.agent == agent && super::fold(&s.cwd) == f && !s.is_gone() && s.info().list).cloned()
    }

    /// Kaava shuts down: every live session's open requests answered `cancelled`, and its agent
    /// stopped.
    pub fn shutdown(&self) {
        let sessions: Vec<_> = {
            let mut st = self.lock();
            st.stopping = true;
            st.sessions.values().cloned().collect()
        };
        // Side by side: each waits at most its grace.
        std::thread::scope(|sc| {
            for s in &sessions {
                sc.spawn(|| s.shutdown());
            }
        });
    }

    /// A list's conversations to `conn`.
    pub fn conversations(conn: &Arc<Backlog>, agent: String, cwd: String, r: Result<Vec<AcpConversation>, AcpActRefusal>) {
        let (list, refused) = match r {
            Ok(l) => (l, None),
            Err(e) => (vec![], Some(e)),
        };
        conn.send(ServerMsg::AcpConversations { agent, cwd, list, refused });
    }
}
