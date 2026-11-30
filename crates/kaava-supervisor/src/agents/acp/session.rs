//! One ACP session (the ACP plan, AX5-AX8 and X3-X4): its agent's process, its state machine, its
//! event ring, its permission requests ([`super::answer`]) and its held prompts.
//!
//! **State, from the protocol only** (AX5): Working while a `session/prompt` is outstanding, Needs
//! you while a permission request is open, Done after `end_turn`, Stopped after `cancelled`, Failed
//! after `refusal`, `max_tokens`, `max_turn_requests`, an error answer, an exit not 0 or a line that
//! isn't ACP, Idle otherwise. No settle time and no timer: a state changes when a message comes.
//!
//! **Threads:** two per live session, made at its start and gone with its process: one blocked in
//! the agent's stdout (every message is handled there, at once), one in its stderr (kept in a
//! 64 KiB ring, shown only if the agent fails, redacted). Nothing is armed while it is idle.
//!
//! **Memory only:** the events (a ring of [`RING_BYTES`]), stderr, the open requests, the held
//! prompts. `state.db` gets only the ids, the folder and the profile (the hub's `acp_sessions`).

use std::{
    collections::{HashMap, HashSet, VecDeque},
    io::{BufReader, Read},
    process::Child,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use kaava_ipc::{
    ServerMsg,
    acp::{AcpActRefusal, AcpAnswerRefusal, AcpAuthMethod, AcpEvent, AcpInfo, AcpMode, AcpReceiptState, AcpResumeHow, AcpState, AcpStopReason, AcpToolKind, AcpToolStatus, MAX_ACP_HELD, MAX_ACP_PROMPT},
};
use serde_json::Value;

use super::{
    answer::{self, Answers, CancelWhy, Who},
    client::{self, AgentCaps, InitRefused},
    events::{self, Tools, Update},
    process::{self, Job},
    rpc::{self, Incoming, Line, LineReader, METHOD_NOT_FOUND, Peer, RpcError},
};

/// The most one session's events take in memory (AX7).
pub const RING_BYTES: usize = 4 << 20;
/// The most of the agent's stderr kept (AX6).
pub const STDERR_BYTES: usize = 64 * 1024;
/// How long a closed agent is given to exit before it is killed.
const CLOSE_GRACE: Duration = Duration::from_millis(1500);
/// How long an agent is given to read its last answers and exit when Kaava shuts down.
const SHUTDOWN_GRACE: Duration = Duration::from_millis(500);

/// Where a reply to one client act goes (its connection).
pub type Reply = Arc<dyn Fn(ServerMsg) + Send + Sync>;

/// What a session tells its hub.
pub enum Change {
    /// New events are in its ring.
    Events,
    /// It is now this.
    Info(Box<AcpInfo>),
    /// Its conversation is open (its id is known): kept in `state.db`.
    Opened { conv: String, resume: Option<AcpResumeHow> },
    /// Its process is gone, at this time (Unix ms).
    Ended { at: u64, row: Option<i64> },
    /// Files its edit calls name (the collision radar's).
    Touched(Vec<crate::agents::claude::spy_watch::Touched>),
    /// The build and test runs its `execute` calls are (the review's Checks).
    Checks(Vec<crate::checks::Run>),
}

/// Where a session's changes go: its id, and the change.
pub type OnChange = Arc<dyn Fn(u32, Change) + Send + Sync>;

/// A `session/list` answer's taker.
pub type ListReply = Box<dyn FnOnce(Result<Vec<kaava_ipc::acp::AcpConversation>, AcpActRefusal>) + Send>;

/// What a session opens once its agent answers `initialize`.
pub enum Open {
    /// `session/new`.
    New,
    /// Conversation `conv`, by its id: `session/load` if advertised, else `session/resume`, else
    /// refused. Never "the latest one" (ACP has no such form).
    Continue(String),
    /// No session: `session/list` for the folder, answered to `reply`, then the agent is stopped.
    List(ListReply),
}

/// What a session is started with.
pub struct Params {
    pub id: u32,
    pub agent: String,
    pub label: String,
    pub cwd: String,
    pub profile: Option<String>,
    pub row: Option<i64>,
    pub open: Open,
    /// The keys the tab's profile holds (masked in stderr and error text, AP11).
    pub secrets: Vec<crate::environment::SecretValue>,
    pub on: OnChange,
    pub now: fn() -> u64,
}

/// What one of Kaava's requests is for.
enum Purpose {
    Initialize,
    Open,
    Prompt(String, Reply),
    SetMode(String, Reply),
    Authenticate(Reply),
    List,
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Starting,
    SignIn,
    Ready,
    Gone,
}

/// The events of one session, numbered from 1, capped at [`RING_BYTES`] (the oldest go first).
pub struct Ring {
    events: VecDeque<(u64, AcpEvent, usize)>,
    next: u64,
    bytes: usize,
    cap: usize,
}

impl Ring {
    pub fn new(cap: usize) -> Self {
        Self { events: VecDeque::new(), next: 1, bytes: 0, cap }
    }

    pub fn push(&mut self, ev: AcpEvent) -> u64 {
        let size = serde_json::to_vec(&ev).map_or(64, |v| v.len()) + 16;
        while self.bytes + size > self.cap {
            let Some((_, _, s)) = self.events.pop_front() else { break };
            self.bytes -= s;
        }
        let seq = self.next;
        self.next += 1;
        self.events.push_back((seq, ev, size));
        self.bytes += size;
        seq
    }

    /// The events from `from` on (at most `max`): the first one's number, them, and the first
    /// number still held when an earlier one asked for is gone.
    pub fn since(&self, from: u64, max: usize) -> (u64, Vec<AcpEvent>, Option<u64>) {
        let first = self.events.front().map_or(self.next, |(s, _, _)| *s);
        let start = from.max(first);
        let truncated = (from < first && first > 1).then_some(first);
        let evs: Vec<AcpEvent> = self.events.iter().filter(|(s, _, _)| *s >= start).take(max).map(|(_, e, _)| e.clone()).collect();
        (start, evs, truncated)
    }

    /// The next event's number.
    pub fn next_seq(&self) -> u64 {
        self.next
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

struct Inner {
    stage: Stage,
    open: Option<Open>,
    /// How the last turn ended.
    last: Option<(AcpState, Option<AcpStopReason>)>,
    /// The state last published.
    shown: AcpState,
    conv: Option<String>,
    modes: Vec<AcpMode>,
    current_mode: Option<String>,
    caps: AgentCaps,
    prompt: Option<i64>,
    held: VecDeque<(String, String, Reply)>,
    answers: Answers,
    ring: Ring,
    tools: Tools,
    /// Updates and messages of a kind this build doesn't know, counted and ignored (AA12).
    ignored: u32,
    detail: Option<String>,
    ended: Option<u64>,
    row: Option<i64>,
    /// The modes the user picked (and the one it started in): another needs `confirmed`.
    picked: HashSet<String>,
    /// The user closed it, or Kaava shuts down: its exit is an end, not a failure.
    closing: bool,
    /// The edit calls already told to the radar (and those done), and the checks started.
    touched: HashSet<(String, String)>,
    touched_done: HashSet<String>,
    checks: HashMap<String, u64>,
    list_reply: Option<ListReply>,
}

/// One ACP session.
pub struct Session {
    pub id: u32,
    pub agent: String,
    pub label: String,
    pub cwd: String,
    pub profile: Option<String>,
    inner: Mutex<Inner>,
    peer: Peer<Purpose>,
    child: Mutex<Option<Child>>,
    job: Option<Job>,
    stderr: Mutex<VecDeque<u8>>,
    secrets: Vec<crate::environment::SecretValue>,
    on: OnChange,
    now: fn() -> u64,
}

/// What a locked act leaves to do once the lock is let go.
#[derive(Default)]
struct Out {
    changes: Vec<Change>,
    replies: Vec<(Reply, ServerMsg)>,
    list: Option<(ListReply, Result<Vec<kaava_ipc::acp::AcpConversation>, AcpActRefusal>)>,
    kill: bool,
}

impl Session {
    /// Starts the agent of `spec` and sends it `initialize` (v1, no file system, no terminal).
    pub fn start(p: Params, spec: &process::Spec) -> std::io::Result<Arc<Session>> {
        let started = process::start(spec)?;
        let picked = HashSet::new();
        let s = Arc::new(Session {
            id: p.id,
            agent: p.agent,
            label: p.label,
            cwd: p.cwd.clone(),
            profile: p.profile,
            inner: Mutex::new(Inner {
                stage: Stage::Starting,
                open: Some(p.open),
                last: None,
                shown: AcpState::Starting,
                conv: None,
                modes: vec![],
                current_mode: None,
                caps: AgentCaps::default(),
                prompt: None,
                held: VecDeque::new(),
                answers: Answers::default(),
                ring: Ring::new(RING_BYTES),
                tools: Tools::new(&p.cwd),
                ignored: 0,
                detail: None,
                ended: None,
                row: p.row,
                picked,
                closing: false,
                touched: HashSet::new(),
                touched_done: HashSet::new(),
                checks: HashMap::new(),
                list_reply: None,
            }),
            peer: Peer::new(Box::new(started.stdin)),
            child: Mutex::new(Some(started.child)),
            job: started.job,
            stderr: Mutex::new(VecDeque::new()),
            secrets: p.secrets,
            on: p.on,
            now: p.now,
        });
        let (out, err) = (started.stdout, started.stderr);
        let me = Arc::clone(&s);
        std::thread::Builder::new().name("acp-err".into()).spawn(move || me.read_stderr(err))?;
        let me = Arc::clone(&s);
        if let Err(e) = std::thread::Builder::new().name("acp-out".into()).spawn(move || me.read_stdout(out)) {
            s.kill();
            return Err(e);
        }
        s.peer.request("initialize", client::initialize(), Purpose::Initialize);
        Ok(s)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What it is now.
    pub fn info(&self) -> AcpInfo {
        let st = self.lock();
        self.info_of(&st)
    }

    fn info_of(&self, st: &Inner) -> AcpInfo {
        AcpInfo {
            id: self.id,
            agent: self.agent.clone(),
            label: self.label.clone(),
            cwd: self.cwd.clone(),
            profile: self.profile.clone(),
            state: st.shown,
            conv_id: st.conv.clone(),
            modes: st.modes.iter().map(|m| AcpMode { asks_less: m.asks_less || !st.picked.contains(&m.id), ..m.clone() }).collect(),
            current_mode: st.current_mode.clone(),
            auth_methods: if st.stage == Stage::SignIn { st.caps.auth_methods.clone() } else { vec![] },
            resume: st.conv.as_ref().and(st.caps.resume_how()),
            list: st.caps.list,
            row: st.row,
            ended: st.ended,
            detail: st.detail.clone(),
        }
    }

    /// Its events from `from` on (see [`Ring::since`]), and the next number.
    pub fn events_since(&self, from: u64, max: usize) -> (u64, Vec<AcpEvent>, Option<u64>, u64) {
        let st = self.lock();
        let (seq, evs, trunc) = st.ring.since(from, max);
        (seq, evs, trunc, st.ring.next_seq())
    }

    /// The bytes its ring holds.
    pub fn ring_bytes(&self) -> usize {
        self.lock().ring.bytes()
    }

    /// Updates and messages ignored as unknown.
    pub fn ignored(&self) -> u32 {
        self.lock().ignored
    }

    /// Responses to an id Kaava never sent.
    pub fn stray(&self) -> u32 {
        self.peer.stray()
    }

    /// The permission requests open now.
    pub fn open_requests(&self) -> Vec<String> {
        self.lock().answers.open_ids()
    }

    pub fn is_gone(&self) -> bool {
        self.lock().stage == Stage::Gone
    }

    pub fn set_row(&self, row: i64) {
        self.lock().row = Some(row);
    }

    pub fn row(&self) -> Option<i64> {
        self.lock().row
    }

    pub fn conv(&self) -> Option<String> {
        self.lock().conv.clone()
    }

    fn flush(&self, st: MutexGuard<'_, Inner>, out: Out) {
        drop(st);
        for c in out.changes {
            (self.on)(self.id, c);
        }
        for (r, m) in out.replies {
            r(m);
        }
        if let Some((r, v)) = out.list {
            r(v);
        }
        if out.kill {
            self.kill();
        }
    }

    fn push(&self, st: &mut Inner, out: &mut Out, ev: AcpEvent) {
        st.ring.push(ev);
        if !out.changes.iter().any(|c| matches!(c, Change::Events)) {
            out.changes.push(Change::Events);
        }
    }

    /// The state the protocol says now (AX5).
    fn state_of(st: &Inner) -> AcpState {
        match st.stage {
            Stage::Starting => AcpState::Starting,
            Stage::SignIn => AcpState::SignIn,
            Stage::Gone => st.last.map_or(AcpState::Ended, |(s, _)| s),
            Stage::Ready if st.answers.any_open() => AcpState::NeedsYou,
            Stage::Ready if st.prompt.is_some() => AcpState::Working,
            Stage::Ready => st.last.map_or(AcpState::Idle, |(s, _)| s),
        }
    }

    /// Publishes the state if it changed (a `turn` event), and the info.
    fn settle(&self, st: &mut Inner, out: &mut Out) {
        let now = Self::state_of(st);
        if now != st.shown {
            st.shown = now;
            let stop = st.last.and_then(|(s, r)| (s == now).then_some(r).flatten());
            self.push(st, out, AcpEvent::Turn { state: now, stop_reason: stop });
        }
        out.changes.retain(|c| !matches!(c, Change::Info(_)));
        out.changes.push(Change::Info(Box::new(self.info_of(st))));
    }

    // ---- The user's acts ----

    /// The user's prompt `text` (MC2: the user's own text only), sent now, or held while a turn runs
    /// (MC3). Its receipts go to `reply`.
    pub fn prompt(&self, prompt_id: String, text: String, reply: Reply) {
        let mut st = self.lock();
        let mut out = Out::default();
        let refuse = |why| ServerMsg::AcpReceipt { id: self.id, prompt_id: prompt_id.clone(), state: AcpReceiptState::Refused, reason: Some(why) };
        if st.stage != Stage::Ready {
            out.replies.push((reply, refuse(AcpActRefusal::NotReady)));
        } else if text.trim().is_empty() || text.len() > MAX_ACP_PROMPT {
            out.replies.push((reply, refuse(AcpActRefusal::BadPrompt)));
        } else if st.prompt.is_some() {
            if st.held.len() >= MAX_ACP_HELD {
                out.replies.push((reply, refuse(AcpActRefusal::TooManyHeld)));
            } else {
                out.replies.push((Arc::clone(&reply), ServerMsg::AcpReceipt { id: self.id, prompt_id: prompt_id.clone(), state: AcpReceiptState::Held, reason: None }));
                st.held.push_back((prompt_id, text, reply));
            }
        } else {
            self.send_prompt(&mut st, &mut out, prompt_id, text, reply);
            self.settle(&mut st, &mut out);
        }
        self.flush(st, out);
    }

    fn send_prompt(&self, st: &mut Inner, out: &mut Out, prompt_id: String, text: String, reply: Reply) {
        let Some(conv) = st.conv.clone() else { return };
        self.push(st, out, AcpEvent::Message { role: kaava_ipc::acp::AcpRole::User, message_id: None, text: text.clone() });
        match self.peer.request("session/prompt", client::prompt(&conv, &text), Purpose::Prompt(prompt_id.clone(), Arc::clone(&reply))) {
            Some(id) => {
                st.prompt = Some(id);
                st.last = None;
                out.replies.push((reply, ServerMsg::AcpReceipt { id: self.id, prompt_id, state: AcpReceiptState::Sent, reason: None }));
            }
            None => out.replies.push((reply, ServerMsg::AcpReceipt { id: self.id, prompt_id, state: AcpReceiptState::Refused, reason: Some(AcpActRefusal::NotReady) })),
        }
    }

    /// The user's Stop: `session/cancel` while a turn runs, then `cancelled` for every open request
    /// (and nothing else); a held prompt is dropped.
    pub fn cancel(&self) {
        let mut st = self.lock();
        let mut out = Out::default();
        self.stop_turn(&mut st, &mut out, CancelWhy::Stop);
        self.settle(&mut st, &mut out);
        self.flush(st, out);
    }

    fn stop_turn(&self, st: &mut Inner, out: &mut Out, why: CancelWhy) {
        if st.stage == Stage::Gone {
            return;
        }
        if let (Some(_), Some(conv)) = (st.prompt, st.conv.clone()) {
            self.peer.notify("session/cancel", client::cancel(&conv));
        }
        for ev in st.answers.cancel_all(&self.peer, why) {
            self.push(st, out, ev);
        }
        for (pid, _, reply) in st.held.drain(..) {
            out.replies.push((reply, ServerMsg::AcpReceipt { id: self.id, prompt_id: pid, state: AcpReceiptState::Refused, reason: Some(AcpActRefusal::Stopped) }));
        }
    }

    /// The user closed the tab: as Stop, then `session/close` if advertised, the agent's stdin
    /// closed, and the agent stopped.
    pub fn close(self: &Arc<Self>) {
        let mut st = self.lock();
        let mut out = Out::default();
        st.closing = true;
        self.stop_turn(&mut st, &mut out, CancelWhy::Close);
        if let (true, Some(conv)) = (st.caps.close && st.stage == Stage::Ready, st.conv.clone()) {
            self.peer.request("session/close", client::close_session(&conv), Purpose::Close);
        }
        self.peer.close();
        self.settle(&mut st, &mut out);
        self.flush(st, out);
        // Killed if it hasn't exited a little after its stdin closed (its stdout thread sees the exit).
        let me = Arc::clone(self);
        let _ = std::thread::Builder::new().name("acp-close".into()).spawn(move || {
            std::thread::sleep(CLOSE_GRACE);
            if !me.is_gone() {
                me.kill();
            }
        });
    }

    /// Kaava shuts down: every open request answered `cancelled` (the spec's internal
    /// cancellation), its stdin closed, and the agent given [`SHUTDOWN_GRACE`] to read it and exit
    /// before it is killed. Blocks for at most that long.
    pub fn shutdown(&self) {
        let mut st = self.lock();
        let mut out = Out::default();
        st.closing = true;
        self.stop_turn(&mut st, &mut out, CancelWhy::Shutdown);
        self.peer.close();
        self.flush(st, out);
        let until = std::time::Instant::now() + SHUTDOWN_GRACE;
        while !self.is_gone() && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        if !self.is_gone() {
            self.kill();
        }
    }

    /// The user's click on mode `mode`: only one of the agent's own; one that asks less (or that
    /// the user has not picked before) only `confirmed`, after its sheet. Kaava never picks one.
    pub fn set_mode(&self, mode: String, confirmed: bool, reply: Reply) -> Result<(), AcpActRefusal> {
        let st = self.lock();
        if st.stage != Stage::Ready {
            return Err(AcpActRefusal::NotReady);
        }
        let Some(m) = st.modes.iter().find(|m| m.id == mode) else { return Err(AcpActRefusal::Unknown) };
        if (m.asks_less || !st.picked.contains(&mode)) && !confirmed {
            return Err(AcpActRefusal::Confirm);
        }
        let conv = st.conv.clone().unwrap_or_default();
        self.peer.request("session/set_mode", client::set_mode(&conv, &mode), Purpose::SetMode(mode, reply)).map(|_| ()).ok_or(AcpActRefusal::NotReady)
    }

    /// The user's click on sign-in method `method` (one of the agent's own), then the session is
    /// opened again.
    pub fn authenticate(&self, method: String, reply: Reply) -> Result<(), AcpActRefusal> {
        let st = self.lock();
        if st.stage != Stage::SignIn {
            return Err(AcpActRefusal::NotReady);
        }
        if !st.caps.auth_methods.iter().any(|m| m.id == method) {
            return Err(AcpActRefusal::Unknown);
        }
        self.peer.request("authenticate", client::authenticate(&method), Purpose::Authenticate(reply)).map(|_| ()).ok_or(AcpActRefusal::NotReady)
    }

    /// The user's click on option `option_id` of request `request_id`: the only `selected` answer.
    pub fn answer(&self, request_id: &str, option_id: &str, who: Who) -> Result<(), AcpAnswerRefusal> {
        let mut st = self.lock();
        let mut out = Out::default();
        let ev = st.answers.answer(&self.peer, request_id, option_id, who)?;
        self.push(&mut st, &mut out, ev);
        self.settle(&mut st, &mut out);
        self.flush(st, out);
        Ok(())
    }

    /// `session/list` for this session's folder, through its live agent.
    pub fn list(&self, reply: ListReply) {
        let mut st = self.lock();
        if !st.caps.list || st.stage == Stage::Gone || st.list_reply.is_some() {
            drop(st);
            return reply(Err(AcpActRefusal::NotOffered));
        }
        st.list_reply = Some(reply);
        if self.peer.request("session/list", client::list_sessions(&self.cwd), Purpose::List).is_none()
            && let Some(r) = st.list_reply.take()
        {
            drop(st);
            r(Err(AcpActRefusal::Failed));
        }
    }

    fn kill(&self) {
        match &self.job {
            Some(j) => j.kill(),
            None => {
                if let Some(c) = self.child.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    let _ = c.kill();
                }
            }
        }
    }

    // ---- The agent's side ----

    fn read_stderr(&self, mut err: std::process::ChildStderr) {
        let mut buf = [0u8; 4096];
        loop {
            match err.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    let mut ring = self.stderr.lock().unwrap_or_else(|e| e.into_inner());
                    ring.extend(&buf[..n]);
                    let over = ring.len().saturating_sub(STDERR_BYTES);
                    ring.drain(..over);
                }
            }
        }
    }

    fn read_stdout(self: Arc<Self>, out: std::process::ChildStdout) {
        let mut r = LineReader::new(BufReader::with_capacity(64 * 1024, out));
        let end = loop {
            match r.next_line() {
                Ok(Line::Whole(line)) => match rpc::parse(&line) {
                    Ok(Some(msg)) => self.incoming(msg),
                    Ok(None) => {}
                    Err(_) => break Some(format!("{} wrote something that isn't ACP", self.label)),
                },
                Ok(Line::TooLong) => break Some(format!("{} wrote a line longer than 8 MiB", self.label)),
                // A torn last line: the agent is going anyway.
                Ok(Line::Torn(_) | Line::End) | Err(_) => break None,
            }
        };
        if end.is_some() {
            self.kill();
        }
        // The process: its exit code (it is closing its stdout), killed if it lingers.
        let mut code = None;
        for i in 0..150 {
            let waited = {
                let mut c = self.child.lock().unwrap_or_else(|e| e.into_inner());
                let w = c.as_mut().map(Child::try_wait);
                if !matches!(w, Some(Ok(None))) {
                    c.take();
                }
                w
            };
            match waited {
                Some(Ok(Some(status))) => {
                    code = status.code();
                    break;
                }
                Some(Ok(None)) if i == 100 => self.kill(),
                Some(Ok(None)) => {}
                _ => break,
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        self.ended(code, end);
    }

    fn redact(&self, s: &str) -> String {
        let scrubbed = crate::state::redact::global().scrub_with(s.as_bytes(), &self.secrets);
        String::from_utf8_lossy(&scrubbed).into_owned()
    }

    fn ended(&self, code: Option<i32>, not_acp: Option<String>) {
        let mut st = self.lock();
        let mut out = Out::default();
        let at = (self.now)();
        for ev in st.answers.gone() {
            self.push(&mut st, &mut out, ev);
        }
        for (pid, _, reply) in st.held.drain(..) {
            out.replies.push((reply, ServerMsg::AcpReceipt { id: self.id, prompt_id: pid, state: AcpReceiptState::Refused, reason: Some(AcpActRefusal::NotReady) }));
        }
        for (_, p) in self.peer.take_pending() {
            match p {
                Purpose::SetMode(_, r) | Purpose::Authenticate(r) => out.replies.push((r, ServerMsg::AcpActRefused { id: self.id, op: "acp_session".into(), reason: AcpActRefusal::Failed })),
                _ => {}
            }
        }
        if let Some(r) = st.list_reply.take() {
            out.list = Some((r, Err(AcpActRefusal::Failed)));
        }
        if let Some(Open::List(r)) = st.open.take() {
            out.list = Some((r, Err(AcpActRefusal::Failed)));
        }
        let failed = not_acp.is_some() || st.detail.is_some() || (!st.closing && code != Some(0));
        let detail = not_acp.or_else(|| st.detail.clone()).or_else(|| (failed && !st.closing).then(|| match code {
            Some(c) => format!("{} exited with code {c}", self.label),
            None => format!("{} stopped", self.label),
        }));
        st.prompt = None;
        st.stage = Stage::Gone;
        st.ended = Some(at);
        if failed {
            let text = {
                let ring = self.stderr.lock().unwrap_or_else(|e| e.into_inner());
                let (a, b) = ring.as_slices();
                String::from_utf8_lossy(&[a, b].concat()).into_owned()
            };
            if !text.trim().is_empty() {
                let text = self.redact(&text);
                self.push(&mut st, &mut out, AcpEvent::Stderr { text });
            }
            st.detail = detail.map(|d| self.redact(&d));
            st.last = Some((AcpState::Failed, Some(AcpStopReason::Error)));
        } else {
            st.last = Some((AcpState::Ended, None));
        }
        let d = st.detail.clone();
        self.push(&mut st, &mut out, AcpEvent::Ended { exit_code: code, detail: d });
        out.changes.push(Change::Ended { at, row: st.row });
        self.settle(&mut st, &mut out);
        self.flush(st, out);
    }

    fn fail(&self, st: &mut Inner, out: &mut Out, detail: String) {
        st.detail = Some(detail);
        out.kill = true;
        let _ = st;
    }

    fn incoming(&self, msg: Incoming) {
        let mut st = self.lock();
        let mut out = Out::default();
        match msg {
            Incoming::Response { id, result } => match self.peer.answered(&id) {
                Some(p) => self.response(&mut st, &mut out, p, result),
                None => st.ignored += 1,
            },
            Incoming::Request { id, method, params } => match method.as_str() {
                "session/request_permission" => {
                    let tool = params.get("toolCall").and_then(|t| st.tools.merge(t));
                    let tool = tool.unwrap_or_else(|| serde_json::from_value(serde_json::json!({"tool_call_id": ""})).expect("a tool"));
                    let options = answer::options(&params);
                    if options.is_empty() {
                        self.peer.respond_error(&id, rpc::INVALID_PARAMS, "a permission request needs options");
                    } else if let Some(ev) = st.answers.ask(&self.peer, id, tool, options) {
                        self.push(&mut st, &mut out, ev);
                    }
                }
                // Not advertised (AX3), so a compliant agent never asks: refused all the same.
                _ => {
                    self.peer.respond_error(&id, METHOD_NOT_FOUND, "method not found");
                }
            },
            Incoming::Notification { method, params } => match method.as_str() {
                "session/update" => match events::update(&params, &mut st.tools) {
                    Update::Events(evs) => {
                        for ev in evs {
                            if let AcpEvent::Tool { tool } = &ev {
                                self.neutral(&mut st, &mut out, tool);
                            }
                            self.push(&mut st, &mut out, ev);
                        }
                    }
                    Update::Skipped => {}
                    Update::Unknown => st.ignored += 1,
                },
                "$/cancel_request" => {
                    if let Some(ev) = params.get("requestId").and_then(|r| st.answers.withdraw(&self.peer, r)) {
                        self.push(&mut st, &mut out, ev);
                    }
                }
                _ => st.ignored += 1,
            },
        }
        self.settle(&mut st, &mut out);
        self.flush(st, out);
    }

    /// A tool call's neutral facts: its edits for the radar, its `execute` command's checks.
    fn neutral(&self, st: &mut Inner, out: &mut Out, tool: &kaava_ipc::acp::AcpTool) {
        use crate::agents::claude::spy_watch::Touched;
        let done = matches!(tool.status, Some(AcpToolStatus::Completed | AcpToolStatus::Failed));
        let failed = tool.status == Some(AcpToolStatus::Failed);
        let mut touches = Vec::new();
        for p in events::edited(tool) {
            if st.touched.insert((tool.tool_call_id.clone(), p.clone())) {
                touches.push(Touched::Edit { child: None, id: Some(tool.tool_call_id.clone()), path: p.clone(), cwd: Some(self.cwd.clone()), at: None });
            }
        }
        if done && !events::edited(tool).is_empty() && st.touched_done.insert(tool.tool_call_id.clone()) {
            touches.push(Touched::Done { child: None, id: tool.tool_call_id.clone(), at: None, failed });
        }
        if !touches.is_empty() {
            out.changes.push(Change::Touched(touches));
        }
        if let (Some(AcpToolKind::Execute), Some(cmd)) = (tool.kind, tool.command.as_deref()) {
            let now = (self.now)();
            let first = !st.checks.contains_key(&tool.tool_call_id);
            let started = *st.checks.entry(tool.tool_call_id.clone()).or_insert(now);
            if first || done {
                let exit = match tool.status {
                    Some(AcpToolStatus::Completed) => crate::checks::Exit::Success,
                    Some(AcpToolStatus::Failed) => crate::checks::Exit::Failure(None),
                    _ => crate::checks::Exit::Unknown,
                };
                let runs: Vec<_> = crate::checks::classify(cmd)
                    .into_iter()
                    .map(|f| crate::checks::Run {
                        call: tool.tool_call_id.clone(),
                        kind: f.kind,
                        runner: f.runner.clone(),
                        command: crate::agents::record::cap_line(cmd),
                        cwd: Some(self.cwd.clone()),
                        started: Some(started),
                        ended: done.then_some(now),
                        outcome: if done { crate::checks::outcome(&f, exit, tool.output.as_deref().unwrap_or("")) } else { crate::checks::Outcome { state: kaava_ipc::CheckState::Running, passed: None, failed: None, total: None } },
                    })
                    .collect();
                if !runs.is_empty() {
                    out.changes.push(Change::Checks(runs));
                }
            }
        }
    }

    fn open_session(&self, st: &mut Inner, out: &mut Out) {
        let open = st.open.take();
        match open {
            Some(Open::New) => {
                st.open = Some(Open::New);
                self.peer.request("session/new", client::new_session(&self.cwd), Purpose::Open);
            }
            Some(Open::Continue(conv)) => {
                let req = if st.caps.load {
                    Some(("session/load", client::load_session(&conv, &self.cwd)))
                } else if st.caps.resume {
                    Some(("session/resume", client::resume_session(&conv, &self.cwd)))
                } else {
                    None
                };
                match req {
                    Some((m, p)) => {
                        st.conv = Some(conv.clone());
                        st.open = Some(Open::Continue(conv));
                        self.peer.request(m, p, Purpose::Open);
                    }
                    None => self.fail(st, out, format!("{} can't resume a conversation (it offers neither session/load nor session/resume)", self.label)),
                }
            }
            Some(Open::List(reply)) => {
                if st.caps.list {
                    st.list_reply = Some(reply);
                    self.peer.request("session/list", client::list_sessions(&self.cwd), Purpose::List);
                } else {
                    st.closing = true;
                    out.list = Some((reply, Err(AcpActRefusal::NotOffered)));
                    self.peer.close();
                    out.kill = true;
                }
            }
            None => {}
        }
    }

    fn response(&self, st: &mut Inner, out: &mut Out, p: Purpose, result: Result<Value, RpcError>) {
        match p {
            Purpose::Initialize => match result.as_ref().map_err(|e| e.message.clone()).and_then(|r| client::initialized(r).map_err(|InitRefused::Version(v)| format!("version {v:?}"))) {
                Ok(caps) => {
                    st.caps = caps;
                    self.open_session(st, out);
                }
                Err(_) if matches!(&result, Ok(r) if client::initialized(r).is_err()) => {
                    let v = result.as_ref().ok().and_then(|r| r.get("protocolVersion")).and_then(Value::as_i64);
                    let words = match v {
                        Some(v) => format!("This agent speaks ACP {v} only."),
                        None => "This agent doesn't say which ACP version it speaks.".to_owned(),
                    };
                    st.closing = true;
                    self.fail(st, out, words);
                }
                Err(e) => self.fail(st, out, format!("{} refused to start: {}", self.label, self.redact(&e))),
            },
            Purpose::Open => match result {
                Ok(r) => {
                    let opened = client::session_opened(&r);
                    if let Some(c) = opened.conv {
                        st.conv = Some(c);
                    }
                    st.modes = opened.modes;
                    st.current_mode = opened.current_mode;
                    if let Some(m) = &st.current_mode {
                        st.picked.insert(m.clone());
                    }
                    st.open = None;
                    match st.conv.clone() {
                        Some(conv) => {
                            st.stage = Stage::Ready;
                            out.changes.push(Change::Opened { conv, resume: st.caps.resume_how() });
                        }
                        None => self.fail(st, out, format!("{} opened no session", self.label)),
                    }
                }
                Err(e) if client::auth_required(e.code, &e.message) => {
                    st.stage = Stage::SignIn;
                }
                Err(e) => {
                    let what = if matches!(st.open, Some(Open::Continue(_))) { "resume the conversation" } else { "open a session" };
                    self.fail(st, out, format!("{} refused to {what}: {}", self.label, self.redact(&events::cap(&e.message, 512))));
                }
            },
            Purpose::Prompt(_pid, _reply) => {
                st.prompt = None;
                st.last = Some(match result {
                    Ok(r) => match client::stop_reason(&r) {
                        AcpStopReason::EndTurn => (AcpState::Done, Some(AcpStopReason::EndTurn)),
                        AcpStopReason::Cancelled => (AcpState::Stopped, Some(AcpStopReason::Cancelled)),
                        r @ (AcpStopReason::Refusal | AcpStopReason::MaxTokens | AcpStopReason::MaxTurnRequests) => (AcpState::Failed, Some(r)),
                        _ => (AcpState::Idle, Some(AcpStopReason::Unknown)),
                    },
                    Err(_) => (AcpState::Failed, Some(AcpStopReason::Error)),
                });
                // The turn is over: the next held prompt goes (MC3).
                self.settle(st, out);
                if let Some((pid, text, reply)) = st.held.pop_front() {
                    self.send_prompt(st, out, pid, text, reply);
                }
            }
            Purpose::SetMode(mode, reply) => match result {
                Ok(_) => {
                    st.picked.insert(mode.clone());
                    st.current_mode = Some(mode.clone());
                    self.push(st, out, AcpEvent::Mode { current: mode });
                }
                Err(_) => out.replies.push((reply, ServerMsg::AcpActRefused { id: self.id, op: "acp_set_mode".into(), reason: AcpActRefusal::Failed })),
            },
            Purpose::Authenticate(reply) => match result {
                Ok(_) => {
                    st.stage = Stage::Starting;
                    if st.open.is_none() {
                        st.open = Some(match st.conv.clone() {
                            Some(c) => Open::Continue(c),
                            None => Open::New,
                        });
                    }
                    self.open_session(st, out);
                }
                Err(_) => out.replies.push((reply, ServerMsg::AcpActRefused { id: self.id, op: "acp_authenticate".into(), reason: AcpActRefusal::Failed })),
            },
            Purpose::List => {
                let v = match &result {
                    Ok(r) => Ok(client::conversations(r, &self.cwd)),
                    Err(_) => Err(AcpActRefusal::Failed),
                };
                if let Some(r) = st.list_reply.take() {
                    out.list = Some((r, v));
                }
                // A session started only to list is stopped.
                if st.conv.is_none() {
                    st.closing = true;
                    self.peer.close();
                    out.kill = true;
                }
            }
            Purpose::Close => {}
        }
    }
}

/// Every auth method's id (the tab's buttons).
pub fn method_ids(m: &[AcpAuthMethod]) -> Vec<&str> {
    m.iter().map(|m| m.id.as_str()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_is_capped_and_says_what_it_dropped() {
        let mut r = Ring::new(400);
        for i in 0..20 {
            r.push(AcpEvent::Mode { current: format!("m{i}") });
        }
        assert!(r.bytes() <= 400);
        let (first, evs, trunc) = r.since(0, 1000);
        assert!(first > 1 && trunc == Some(first), "{first} {trunc:?}");
        assert_eq!(evs.last(), Some(&AcpEvent::Mode { current: "m19".into() }));
        let (s, evs, trunc) = r.since(20, 1000);
        assert_eq!((s, evs.len(), trunc), (20, 1, None));
        assert_eq!(r.since(21, 10).1.len(), 0);
        let mut fresh = Ring::new(1 << 20);
        fresh.push(AcpEvent::Mode { current: "a".into() });
        assert_eq!(fresh.since(0, 10), (1, vec![AcpEvent::Mode { current: "a".into() }], None));
    }
}
