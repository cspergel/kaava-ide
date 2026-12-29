//! The hook feed's hub (M8, kaava-native `docs/M8-signal.md`): the `agent_hooks` setting, the
//! intake's start and stop, the chain check (D8), the rate cap, the book, and the connections that
//! watch it, each told a tab's state at most 4 times a second.
//!
//! - **Off** (the default, D5): until it is first turned on, no listener, no thread, no variables
//!   in a tab, and every message still understood (`hooks_status` says off). Turned off after that,
//!   the port stays this run's and refuses every request (a tab that kept the variables never posts
//!   to another program on a freed port), each watcher is sent an empty newer state, and the book
//!   is emptied.
//! - **The chain check guards against accidents, not malice:** the forwarder reports its own pid,
//!   which a program with the token could fake. It keeps a VS Code or another terminal started from
//!   a tab from posting as the tab.
//! - **On:** the intake listens; each tab spawned from now on gets `KAAVA_SESSION_ID`,
//!   `KAAVA_HOOK_PORT` and `KAAVA_HOOK_TOKEN`. A later "on" in the same run keeps the token and
//!   the port when it is still free, so tabs that kept the old variables work again.
//! - **The chain check (D8):** a program started from a tab inherits its variables, so its Claude
//!   would post as the tab. At the first event of each (tab, conversation) the forwarder's parents
//!   are walked once: the event counts only if they reach the tab's own first process; one that
//!   reaches it through the Claude the tab already follows, two or more steps up, is a Claude run
//!   by a tool (Nested); else Foreign. Both are dropped and counted.
//! - **Pacing:** a tab's state goes out at once if its last went 250 ms ago or more, else when the
//!   250 ms are up, the newest then (one thread, asleep while nothing waits).
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Condvar, Mutex, OnceLock, Weak},
    time::{Duration, Instant},
};

use kaava_ipc::{
    ServerMsg, SessionId,
    hooks::{HooksStatus, HooksTest, PluginSeen},
};

use crate::{
    backlog::Backlog,
    hook_intake::{self, HookIntake, Request},
    hook_scan::{self, Taken},
    hook_state::{Effect, HookBook},
};

/// The plugin version this supervisor ships (kaava-hook's `VERSION`, `plugin.json`'s).
pub const SHIPPED: &str = "0.1.1";
/// A tab's states go out at most this often.
pub const PACE: Duration = Duration::from_millis(250);
/// The rate cap, per tab: past [`SOFT`] events a second the ones that change no state are
/// dropped; past [`HARD`], every one.
pub const SOFT: u32 = 200;
pub const HARD: u32 = 1000;
/// (tab, conversation) verdicts kept per tab.
const VETS_PER_TAB: usize = 16;

/// The forwarder shipped beside the supervisor (`claude-plugin\kaava-events\bin\kaava-hook.exe`),
/// or `KAAVA_HOOK_EXE` (a test's).
pub fn forwarder_exe() -> std::path::PathBuf {
    if let Some(p) = std::env::var_os("KAAVA_HOOK_EXE") {
        return p.into();
    }
    let dir = std::env::current_exe().ok().and_then(|e| e.parent().map(std::path::Path::to_path_buf)).unwrap_or_default();
    dir.join("claude-plugin").join("kaava-events").join("bin").join("kaava-hook.exe")
}

/// What the hub asks of the session manager.
pub trait Sessions: Send + Sync {
    /// Tab `id`'s own first process (pid, creation time) and the Claude it follows now, if any.
    fn processes(&self, id: SessionId) -> Option<crate::agents::claude::shell_claude::TabProcesses>;
    /// Tab `id`'s own Claude named its conversation `conv`, working in `cwd`.
    fn conversation(&self, id: SessionId, conv: &str, cwd: Option<String>);
    /// Tab `id`'s agents changed: its Spy state is to be sent again.
    fn spy_changed(&self, id: SessionId);
    /// The live tabs now.
    fn live(&self) -> Vec<SessionId>;
}

/// An agent as the hooks know it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookAgent {
    pub id: String,
    pub agent_type: Option<String>,
    pub started: u64,
    pub stopped: Option<u64>,
    pub has_result: bool,
    pub files: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vet {
    Own,
    Nested,
    Foreign,
}

#[derive(Default)]
struct Bucket {
    second: Option<Instant>,
    n: u32,
}

#[derive(Default)]
struct Inner {
    on: bool,
    intake: Option<HookIntake>,
    port: Option<u16>,
    token: Option<String>,
    error: Option<String>,
    plugin: Option<PluginSeen>,
    events: u64,
    refused: u64,
    dropped: u64,
    foreign: u64,
    /// Tabs given the variables this run.
    with_env: HashSet<SessionId>,
    vets: HashMap<SessionId, Vec<(String, Vet)>>,
    buckets: HashMap<SessionId, Bucket>,
    /// The `watch_hooks` connections.
    watchers: Vec<Arc<Backlog>>,
    /// When each tab's state last went out, and the tabs waiting for their 250 ms.
    sent: HashMap<SessionId, Instant>,
    pending: HashMap<SessionId, Instant>,
    pacer: bool,
    /// The event `judge` took, for `apply` (requests are served one at a time).
    next: Option<(SessionId, Taken)>,
    /// `hooks_test`: its event arrived.
    test_arrived: bool,
}

pub struct HookHub {
    me: Weak<HookHub>,
    inner: Mutex<Inner>,
    wake: Condvar,
    book: Mutex<HookBook>,
    sessions: OnceLock<Weak<dyn Sessions>>,
    /// Files each agent's edit calls named, from the Spy's own records (no plugin needed), by
    /// (tab, agent id): [`FILES_SEEN`] at most each.
    touched: Mutex<HashMap<(SessionId, String), HashSet<String>>>,
    /// Each agent's tokens, by its id, then by message (a message is written as several records:
    /// counted once, its largest); the agents in the order they were first counted (the oldest is
    /// forgotten past [`AGENTS_COUNTED`]).
    tokens: Mutex<HashMap<String, HashMap<String, u64>>>,
    tokens_order: Mutex<std::collections::VecDeque<String>>,
    /// Missions (kaava-native docs/PLAN-next-stretch.md, Step 2), fed from the same events.
    missions: Arc<crate::mission_hub::MissionHub>,
}

/// Files counted per agent from the Spy's records.
const FILES_SEEN: usize = 256;
/// Messages counted per agent (its tokens stop growing past it: a very long agent).
const MESSAGES_SEEN: usize = 4096;
/// Agents whose tokens are counted.
const AGENTS_COUNTED: usize = 1024;

/// A lock that a panic elsewhere never poisons for good: the book and the hub's state stay usable
/// (every rule leaves them whole between statements).
fn lk<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Unix ms now.
fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl HookHub {
    pub fn new() -> Arc<Self> {
        Arc::new_cyclic(|me| HookHub { me: me.clone(), inner: Mutex::default(), wake: Condvar::new(), book: Mutex::new(HookBook::new()), sessions: OnceLock::new(), touched: Mutex::default(), tokens: Mutex::default(), tokens_order: Mutex::default(), missions: crate::mission_hub::MissionHub::new(true, crate::mission_hub::claude_runner()) })
    }

    /// The missions formed from this feed.
    pub fn missions(&self) -> &Arc<crate::mission_hub::MissionHub> {
        &self.missions
    }

    /// The session manager it asks (once).
    pub fn wire(&self, s: Weak<dyn Sessions>) {
        let _ = self.sessions.set(s);
    }

    fn sessions(&self) -> Option<Arc<dyn Sessions>> {
        self.sessions.get()?.upgrade()
    }

    pub fn is_on(&self) -> bool {
        lk(&self.inner).on
    }

    /// The setting: on starts the intake (keeping this run's token and port when it can), off
    /// stops it and empties the book. Every watcher is told the new status.
    pub fn set_on(&self, on: bool) {
        let mut st = lk(&self.inner);
        if st.on == on {
            return;
        }
        st.on = on;
        if on {
            // The run's intake, made once and kept: on again takes requests on the same port.
            match &st.intake {
                Some(i) => i.set_accepting(true),
                None => {
                    let token = st.token.get_or_insert_with(hook_intake::new_token).clone();
                    let handler: Arc<dyn hook_intake::Handler> = Arc::new(Taker(self.me.clone()));
                    match HookIntake::start(st.port, token, handler) {
                        Ok(i) => {
                            st.port = Some(i.port());
                            st.intake = Some(i);
                            st.error = None;
                        }
                        Err(e) => st.error = Some(e.to_string()),
                    }
                }
            }
            drop(st);
        } else {
            // Off: the port stays this run's and refuses every request (a tab that kept the
            // variables never reaches another program on a freed port).
            if let Some(i) = &st.intake {
                i.set_accepting(false);
            }
            st.vets.clear();
            st.buckets.clear();
            st.pending.clear();
            st.watchers.retain(|b| !b.is_finished());
            let watchers = st.watchers.clone();
            drop(st);
            // Each tab's last word: an empty, newer state, so a client drops what it held.
            let emptied = {
                let mut b = lk(&self.book);
                let e = b.emptied();
                b.clear();
                e
            };
            for (id, state) in emptied {
                for w in &watchers {
                    w.send(ServerMsg::Hook { session_id: id, hook: state.clone() });
                }
            }
        }
        self.status_to_watchers();
    }

    /// The variables tab `id`'s environment gets, while on.
    pub fn env_for(&self, id: SessionId) -> Option<[(std::ffi::OsString, std::ffi::OsString); 3]> {
        let mut st = lk(&self.inner);
        let vars = st.intake.as_ref().filter(|i| st.on && i.accepting())?.env_for(id);
        st.with_env.insert(id);
        Some(vars)
    }

    /// Tab `id`'s folder, for paths shown relative to it.
    pub fn folder(&self, id: SessionId, folder: Option<String>) {
        lk(&self.book).folder(id, folder);
    }

    /// Tab `id` is gone: its state, results and verdicts are dropped.
    pub fn ended(&self, id: SessionId) {
        lk(&self.touched).retain(|(t, _), _| *t != id);
        {
            let mut st = lk(&self.inner);
            st.vets.remove(&id);
            st.buckets.remove(&id);
            st.sent.remove(&id);
            st.pending.remove(&id);
            st.with_env.remove(&id);
        }
        lk(&self.book).ended(id);
        self.missions.tab_gone(id);
    }

    /// Tab `id`'s Claude process ended (its link undone): its asks close, its turn is Ended.
    pub fn claude_ended(&self, id: SessionId) {
        if lk(&self.book).claude_ended(id, now_ms()) {
            self.publish(id);
        }
        lk(&self.inner).vets.remove(&id);
    }

    /// Tab `id`'s pid file says what it waits for (`None`: nothing). Empty after an ask opened:
    /// every ask closes.
    pub fn waiting(&self, id: SessionId, what: Option<&str>) {
        if lk(&self.book).waiting(id, what, now_ms()) {
            self.publish(id);
        }
    }

    /// A `watch_hooks` connection: told each tab's state at once, then each change.
    pub fn watch(&self, backlog: &Arc<Backlog>) {
        // Listed first, then told what is known: a change in between reaches it twice at worst
        // (the newer replaces the older by `seq`), never not at all.
        lk(&self.inner).watchers.push(Arc::clone(backlog));
        let book = lk(&self.book);
        for id in book.tabs() {
            if let Some(s) = book.state(id) {
                backlog.send(ServerMsg::Hook { session_id: id, hook: s });
            }
        }
    }

    pub fn status(&self) -> HooksStatus {
        let live = self.sessions().map(|s| s.live()).unwrap_or_default();
        let st = lk(&self.inner);
        let listening = st.on && st.intake.as_ref().is_some_and(HookIntake::accepting);
        let tabs_without = if listening { live.iter().filter(|id| !st.with_env.contains(id)).count() } else { 0 };
        HooksStatus {
            on: st.on,
            listening,
            error: st.error.clone(),
            plugin: st.plugin.clone(),
            shipped: SHIPPED.to_owned(),
            events: st.events,
            refused: st.refused,
            dropped: st.dropped,
            foreign: st.foreign,
            tabs_without: u32::try_from(tabs_without).unwrap_or(u32::MAX),
        }
    }

    fn status_to_watchers(&self) {
        let status = self.status();
        let mut st = lk(&self.inner);
        st.watchers.retain(|b| !b.is_finished());
        for b in &st.watchers {
            b.send(ServerMsg::HooksStatus(status.clone()));
        }
    }

    /// The answer to `agent_report`.
    pub fn report(&self, id: SessionId, agent: Option<&str>) -> kaava_ipc::hooks::AgentReport {
        lk(&self.book).report(id, agent)
    }

    /// The answer to `ask_detail`.
    pub fn ask_detail(&self, id: SessionId, ask: u64) -> ServerMsg {
        let (text, cut) = lk(&self.book).ask_detail(id, ask).map_or((None, false), |(t, c)| (Some(t), c));
        ServerMsg::AskDetail { session_id: id, ask, text, cut }
    }

    /// Tab `id`'s agents' facts from the hooks, for the Spy's rows.
    pub fn agents(&self, id: SessionId) -> Vec<HookAgent> {
        lk(&self.book).agents_now(id).into_iter().map(|(a, h)| HookAgent { id: a, agent_type: h.agent_type.clone(), started: h.started_at, stopped: h.stopped_at, has_result: h.has_result(), files: h.files_n() }).collect()
    }

    /// The files tab `id`'s agents' edit calls named, as the Spy read them (works without the
    /// plugin).
    pub fn touched(&self, id: SessionId, touches: &[crate::agents::claude::spy_watch::Touched]) {
        let mut t = lk(&self.touched);
        for x in touches {
            if let crate::agents::claude::spy_watch::Touched::Edit { child: Some(c), path, .. } = x {
                let set = t.entry((id, c.clone())).or_default();
                if set.len() < FILES_SEEN {
                    set.insert(path.to_ascii_lowercase().replace('\\', "/"));
                }
            }
        }
    }

    /// The usage records the Spy read: each subagent transcript's (`agent-<id>.jsonl`) tokens.
    pub fn usage(&self, batches: &[crate::usage::reader::SpyUsage]) {
        let mut tok = lk(&self.tokens);
        for b in batches {
            let Some(agent) = b.path.file_stem().and_then(|s| s.to_str()).and_then(|s| s.strip_prefix("agent-")) else { continue };
            if !tok.contains_key(agent) {
                let mut order = lk(&self.tokens_order);
                while tok.len() >= AGENTS_COUNTED {
                    let Some(old) = order.pop_front() else { break };
                    tok.remove(&old);
                }
                order.push_back(agent.to_owned());
            }
            let msgs = tok.entry(agent.to_owned()).or_default();
            for r in &b.records {
                if let crate::usage::record::Record::Usage(u) = r {
                    let n = u.tokens.input + u.tokens.output + u.tokens.cache_write();
                    if msgs.len() < MESSAGES_SEEN || msgs.contains_key(&u.message_id) {
                        let e = msgs.entry(u.message_id.clone()).or_insert(0);
                        *e = (*e).max(n);
                    }
                }
            }
        }
    }

    /// Tab `id`'s Spy state with the hooks' facts added: a row for an agent the hooks saw start
    /// and the Spy has not found yet; each row's result held, files and tokens. `None`: nothing
    /// to add.
    pub fn decorate(&self, id: SessionId, s: &kaava_ipc::SpyState) -> Option<kaava_ipc::SpyState> {
        let agents = self.agents(id);
        let touched = lk(&self.touched);
        let tokens = lk(&self.tokens);
        if agents.is_empty() && touched.is_empty() && tokens.is_empty() {
            return None;
        }
        let mut out = s.clone();
        for c in &mut out.children {
            let hooked = agents.iter().find(|a| a.id == c.id);
            c.has_result = hooked.is_some_and(|a| a.has_result);
            let seen = touched.get(&(id, c.id.clone())).map_or(0, |f| u32::try_from(f.len()).unwrap_or(u32::MAX));
            let files = hooked.map_or(0, |a| a.files).max(seen);
            c.files_n = (files > 0 || hooked.is_some()).then_some(files);
            c.tokens = tokens.get(&c.id).map(|m| m.values().sum());
        }
        // Rows at once: an agent the hooks saw start, not in the Spy's list (nor folded) yet.
        for a in &agents {
            if a.stopped.is_none() && !out.children.iter().any(|c| c.id == a.id) {
                out.children.push(kaava_ipc::Child {
                    id: a.id.clone(),
                    kind: kaava_ipc::ChildKind::Subagent,
                    name: a.agent_type.clone().unwrap_or_else(|| "a subagent".to_owned()),
                    agent_type: a.agent_type.clone(),
                    model: None,
                    effort: None,
                    goal: None,
                    state: kaava_ipc::ChildState::Working,
                    started_at: a.started,
                    finished_at: None,
                    tools: 0,
                    last_tool: None,
                    depth: 1,
                    parent: None,
                    branch: None,
                    has_result: a.has_result,
                    tokens: None,
                    files_n: Some(a.files),
                });
            }
        }
        (out != *s).then_some(out)
    }

    /// Bytes of results held (R-G22's note).
    pub fn result_bytes(&self) -> usize {
        lk(&self.book).result_bytes()
    }

    /// `hooks_test`: runs the forwarder `exe` once with a made-up event for session 0 (no tab's),
    /// and says whether it ran and its event arrived. Blocking (a process start): call it off the
    /// server's runtime.
    pub fn test(&self, exe: &std::path::Path) -> HooksTest {
        let Some(vars) = lk(&self.inner).intake.as_ref().map(|i| i.env_for(0)) else {
            return HooksTest { error: Some("agent signals are off".into()), ..Default::default() };
        };
        lk(&self.inner).test_arrived = false;
        let t = Instant::now();
        let mut c = std::process::Command::new(exe);
        c.envs(vars).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let run = c.spawn().and_then(|mut child| {
            if let Some(mut input) = child.stdin.take() {
                use std::io::Write;
                let _ = input.write_all(br#"{"hook_event_name":"KaavaTest","session_id":"kaava-test"}"#);
            }
            child.wait()
        });
        let ms = u32::try_from(t.elapsed().as_millis()).unwrap_or(u32::MAX);
        match run {
            Ok(status) => HooksTest { ran: true, exit: status.code(), ms, arrived: lk(&self.inner).test_arrived, error: None },
            Err(e) => HooksTest { ran: false, exit: None, ms, arrived: false, error: Some(e.to_string()) },
        }
    }

    // ---- The intake's side ----

    /// The rate cap: whether tab `id`'s event `event` may go on.
    fn admit(st: &mut Inner, id: SessionId, event: &str) -> bool {
        let now = Instant::now();
        let b = st.buckets.entry(id).or_default();
        if b.second.is_none_or(|s| now.duration_since(s) >= Duration::from_secs(1)) {
            *b = Bucket { second: Some(now), n: 0 };
        }
        b.n += 1;
        let changes_state = !matches!(event, "PostToolUse" | "Notification" | "SubagentStart");
        b.n <= HARD && (b.n <= SOFT || changes_state)
    }

    fn vet(&self, req: &Request, conv: &str) -> Option<Vet> {
        if let Some(v) = lk(&self.inner).vets.get(&req.session).and_then(|l| l.iter().find(|(c, _)| c == conv)).map(|(_, v)| *v) {
            return Some(v);
        }
        let sessions = self.sessions()?;
        let (root, followed) = sessions.processes(req.session)?;
        let pid = req.pid?;
        let start = crate::agents::claude::shell_claude::process::started(pid)?;
        let table = crate::agents::claude::shell_claude::process::table();
        let parents = table.iter().map(|(pid, (parent, _))| (*pid, *parent)).collect();
        let chain = crate::agents::claude::shell_claude::chain(pid, start, &parents, &crate::agents::claude::shell_claude::process::started);
        let at = |p: (u32, u64)| chain.iter().position(|c| *c == p);
        // From the tab's own process down: another agent there runs Claude's hooks as its own (Grok), or runs
        // a Claude of its own.
        let own = &chain[..at(root).map_or(chain.len(), |i| i + 1)];
        let others = own.iter().filter_map(|(pid, _)| table.get(pid)).any(|(_, name)| crate::agents::ADAPTERS.iter().filter_map(|a| a.process()).any(|p| p.eq_ignore_ascii_case(name)));
        let v = match (followed.and_then(at), at(root)) {
            _ if others => Vet::Foreign,
            // Through the Claude this tab follows, two or more steps up: a Claude run by a tool.
            (Some(i), _) if i >= 2 => Vet::Nested,
            (_, Some(_)) => Vet::Own,
            (Some(_), None) => Vet::Own,
            (None, None) => Vet::Foreign,
        };
        let mut st = lk(&self.inner);
        let l = st.vets.entry(req.session).or_default();
        if l.len() >= VETS_PER_TAB {
            l.remove(0);
        }
        l.push((conv.to_owned(), v));
        Some(v)
    }

    fn judge(&self, req: &Request) -> bool {
        let Some(taken) = hook_scan::scan(&req.body) else {
            lk(&self.inner).refused += 1;
            return false;
        };
        {
            let mut st = lk(&self.inner);
            st.plugin = Some(PluginSeen { version: req.plugin.clone().unwrap_or_default(), protocol: req.protocol, at: now_ms() });
            if req.session == 0 {
                // `hooks_test`'s made-up event: it arrived; it is no tab's.
                st.test_arrived = true;
                return false;
            }
        }
        if taken.others {
            lk(&self.inner).foreign += 1;
            return false;
        }
        let conv = taken.signal.claude_session.clone().unwrap_or_default();
        match self.vet(req, &conv) {
            // The rate cap counts the tab's own events only (a foreign flood never eats its bucket,
            // and an id no tab has makes no bucket).
            Some(Vet::Own) if !Self::admit(&mut lk(&self.inner), req.session, &taken.signal.event) => {
                lk(&self.inner).dropped += 1;
                lk(&self.book).dropped(req.session);
                false
            }
            Some(Vet::Own) => {
                let mut taken = taken;
                taken.cut |= req.cut;
                lk(&self.inner).next = Some((req.session, taken));
                true
            }
            Some(Vet::Nested | Vet::Foreign) => {
                lk(&self.inner).foreign += 1;
                false
            }
            // Not judged (the forwarder is gone, or the tab is): this event is dropped and the
            // conversation's next one is looked at again.
            None => false,
        }
    }

    fn apply(&self, req: &Request) {
        let Some((id, taken)) = lk(&self.inner).next.take().filter(|(id, _)| *id == req.session) else { return };
        let first_plugin = {
            let mut st = lk(&self.inner);
            st.events += 1;
            st.events == 1
        };
        let now = now_ms();
        let effects = lk(&self.book).apply(id, &taken, now);
        self.missions.event(id, &taken, now);
        drop(taken);
        let sessions = self.sessions();
        for e in effects {
            match e {
                Effect::Publish(tab) => self.publish(tab),
                Effect::Conversation { tab, id: conv, cwd } => {
                    if let Some(s) = &sessions {
                        s.conversation(tab, &conv, cwd);
                    }
                }
                Effect::SpyChanged(tab) => {
                    if let Some(s) = &sessions {
                        s.spy_changed(tab);
                    }
                }
            }
        }
        if first_plugin {
            // The plugin is heard from: Settings' status line turns to "reporting".
            self.status_to_watchers();
        }
    }

    /// Tab `id`'s state to the watchers: now if its last went [`PACE`] ago, else when it is due.
    fn publish(&self, id: SessionId) {
        let now = Instant::now();
        let mut st = lk(&self.inner);
        let due = st.sent.get(&id).map(|t| *t + PACE);
        match due {
            Some(due) if due > now => {
                st.pending.entry(id).or_insert(due);
                if !st.pacer {
                    st.pacer = true;
                    let me = self.me.clone();
                    let _ = std::thread::Builder::new().name("hook-pacer".into()).spawn(move || pace(me));
                }
                drop(st);
                self.wake.notify_one();
            }
            _ => {
                st.sent.insert(id, now);
                st.pending.remove(&id);
                drop(st);
                self.send_state(id);
            }
        }
    }

    fn send_state(&self, id: SessionId) {
        let Some(state) = lk(&self.book).state(id) else { return };
        let mut st = lk(&self.inner);
        st.watchers.retain(|b| !b.is_finished());
        for b in &st.watchers {
            b.send(ServerMsg::Hook { session_id: id, hook: state.clone() });
        }
    }
}

/// The pacer: asleep while nothing waits; sends each waiting tab's newest state when it is due.
fn pace(me: Weak<HookHub>) {
    loop {
        let Some(hub) = me.upgrade() else { return };
        let mut st = lk(&hub.inner);
        let now = Instant::now();
        let due: Vec<SessionId> = st.pending.iter().filter(|(_, t)| **t <= now).map(|(id, _)| *id).collect();
        for id in &due {
            st.pending.remove(id);
            st.sent.insert(*id, now);
        }
        let next = st.pending.values().min().copied();
        if due.is_empty() {
            let st = match next {
                Some(t) => hub.wake.wait_timeout(st, t.saturating_duration_since(now)).unwrap_or_else(|e| e.into_inner()).0,
                None => hub.wake.wait(st).unwrap_or_else(|e| e.into_inner()),
            };
            drop(st);
            continue;
        }
        drop(st);
        for id in due {
            hub.send_state(id);
        }
    }
}

/// The intake's handler (weak: the hub owns the intake).
struct Taker(Weak<HookHub>);

impl hook_intake::Handler for Taker {
    fn judge(&self, req: &Request) -> bool {
        self.0.upgrade().is_some_and(|h| h.judge(req))
    }
    fn apply(&self, req: Request) {
        if let Some(h) = self.0.upgrade() {
            h.apply(&req);
        }
    }
    fn refused(&self) {
        if let Some(h) = self.0.upgrade() {
            lk(&h.inner).refused += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn over_the_cap_post_tool_use_is_dropped_and_a_permission_request_is_not() {
        let mut st = Inner::default();
        for _ in 0..SOFT {
            assert!(HookHub::admit(&mut st, 1, "PostToolUse"));
        }
        assert!(!HookHub::admit(&mut st, 1, "PostToolUse"));
        assert!(HookHub::admit(&mut st, 1, "PermissionRequest"));
        assert!(HookHub::admit(&mut st, 2, "PostToolUse"), "another tab has its own bucket");
        for _ in 0..HARD {
            HookHub::admit(&mut st, 1, "PermissionRequest");
        }
        assert!(!HookHub::admit(&mut st, 1, "PermissionRequest"), "past the hard cap, every one");
    }

    fn ev(event: &str, agent: Option<&str>) -> Taken {
        let mut t = Taken::default();
        t.signal.event = event.into();
        t.signal.claude_session = Some("c1".into());
        t.signal.agent_id = agent.map(str::to_owned);
        t.signal.agent_type = agent.map(|_| "Explore".to_owned());
        t
    }

    #[test]
    fn a_started_agent_has_a_row_before_its_meta_file_exists_and_the_spys_facts_replace_it() {
        let hub = HookHub::new();
        lk(&hub.book).apply(1, &ev("SubagentStart", Some("a1")), 10);
        let empty = kaava_ipc::SpyState::default();
        let d = hub.decorate(1, &empty).expect("a row to add");
        assert_eq!(d.children.len(), 1);
        assert_eq!((d.children[0].id.as_str(), d.children[0].state, d.children[0].name.as_str()), ("a1", kaava_ipc::ChildState::Working, "Explore"));
        // The Spy found it (its meta file): its facts stay, no second row; the hooks add a result.
        let mut spy = empty.clone();
        spy.children.push(kaava_ipc::Child { name: "Check the volatile tables".into(), ..d.children[0].clone() });
        let mut stop = ev("SubagentStop", Some("a1"));
        stop.result = Some("Found 4.".into());
        stop.result_bytes = 8;
        lk(&hub.book).apply(1, &stop, 20);
        let d = hub.decorate(1, &spy).expect("a result to show");
        assert_eq!(d.children.len(), 1);
        assert_eq!(d.children[0].name, "Check the volatile tables");
        assert!(d.children[0].has_result);
        assert!(!format!("{d:?}").contains("Found 4"), "the result's text never rides in a Spy state");
        // Another tab: nothing.
        assert_eq!(hub.decorate(2, &empty), None);
    }

    #[test]
    fn files_count_without_the_plugin_from_the_spys_own_records() {
        let hub = HookHub::new();
        let edit = |p: &str| crate::agents::claude::spy_watch::Touched::Edit { child: Some("a1".into()), id: None, path: p.into(), cwd: None, at: None };
        hub.touched(1, &[edit(r"C:\w\a.rs"), edit("C:/w/a.rs"), edit(r"C:\w\b.rs")]);
        let mut spy = kaava_ipc::SpyState::default();
        spy.children.push(kaava_ipc::Child { id: "a1".into(), kind: kaava_ipc::ChildKind::Subagent, name: "x".into(), agent_type: None, model: None, effort: None, goal: None, state: kaava_ipc::ChildState::Working, started_at: 0, finished_at: None, tools: 0, last_tool: None, depth: 1, parent: None, branch: None, has_result: false, tokens: None, files_n: None });
        let d = hub.decorate(1, &spy).unwrap();
        assert_eq!(d.children[0].files_n, Some(2));
    }

    #[test]
    fn turned_off_it_stops_listening_and_forgets() {
        let hub = HookHub::new();
        hub.set_on(true);
        let s = hub.status();
        assert!(s.on && s.listening);
        let port = lk(&hub.inner).port.unwrap();
        assert!(hub.env_for(3).is_some());
        hub.set_on(false);
        let s = hub.status();
        assert!(!s.on && !s.listening);
        assert!(hub.env_for(4).is_none(), "no variables while off");
        // The port stays this run's (no other program can take it) and refuses unread.
        let token = lk(&hub.inner).token.clone().unwrap();
        let mut c = std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(300)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        use std::io::{Read, Write};
        let _ = write!(c, "POST /hook/3 HTTP/1.1\r\nX-Kaava-Token: {token}\r\nX-Kaava-Hook: 1\r\nContent-Length: 2\r\n\r\n{{}}");
        let mut out = String::new();
        let _ = c.read_to_string(&mut out);
        assert!(out.is_empty(), "refused while off: {out:?}");
        assert!(lk(&hub.book).tabs().is_empty());
        // On again: the same port.
        hub.set_on(true);
        assert_eq!(lk(&hub.inner).port, Some(port));
        assert!(hub.status().listening);
    }
}
